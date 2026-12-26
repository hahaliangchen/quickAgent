//! Reusable WGPU 27 Modern PBR Rendering Pipeline:
//! 1. 2048×2048 Shadow Map (blocker search and contact-hardening PCF)
//! 2. G-Buffer Prepass (world-pos/depth + world-normal)
//! 3. Dual-Radius World-Space SSAO + 5×5 Edge-Preserving Bilateral Blur
//! 4. 4× MSAA PBR (Procedural Bump Normals, Indoor Window IBL, Subsurface Foliage, Imported GLB Image Textures)
//! 5. Linear HDR resolve, tone mapping and edge filtering

use crate::sampling::Sample;
use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
#[path = "temporal.rs"]
mod temporal;
use qa_3d_core::{LightKind, Scene3D, ShadingMode, Vertex3D};
use wgpu::util::DeviceExt;

const SHADOW_MAP_SIZE: u32 = 2048;
const MSAA_SAMPLES: u32 = 4;
/// Internal raster scale. MSAA coverage samples are not independent shading samples.
const SSAA_SCALE_NUM: u32 = 3;
const SSAA_SCALE_DEN: u32 = 2;
const SCENE_MSAA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const GBUF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sky_top: [f32; 4],
    sky_horizon: [f32; 4],
    render_flags: [f32; 4],
    light_pos_dir: [[f32; 4]; 8],
    light_color_int: [[f32; 4]; 8],
    shadow_params: [f32; 4],
    inv_vp: [[f32; 4]; 4],
    env: [f32; 4],
    irradiance: [[f32; 4]; 9],
    panel: crate::lighting::Panel,
    photo_flags: [f32; 4],
    catcher: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ObjectUniforms {
    model: [[f32; 4]; 4],
    normal_mat: [[f32; 4]; 4],
    base_color: [f32; 4],
    pbr_params: [f32; 4],
    emissive_sel: [f32; 4],
    map_params: [f32; 4],
    surface_params: [f32; 4],
    uv_xform: [f32; 4],
    sheen_aniso: [f32; 4],
    coat_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FxaaParams {
    target_is_srgb: f32,
    inv_output_w: f32,
    inv_output_h: f32,
    sample_weight: f32,
    gi: [f32; 4],
    vp: [[f32; 4]; 4],
    prev_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    prev_eye: [f32; 4],
    photo: [f32; 4],
    dof: [f32; 4],
    atmo: [f32; 4],
    fog_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

struct GpuMesh {
    vb: wgpu::Buffer,
    tb: wgpu::Buffer,
    uv1b: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
}

struct PreparedDraw {
    node_id: u64,
    obj_index: u32,
    cast_shadow: bool,
    double_sided: bool,
    transparent: bool,
    clear_glass: bool,
    camera_dist_sq: f32,
    material: wgpu::BindGroup,
}

struct History {
    size: (u32, u32),
    view: wgpu::TextureView,
    present: wgpu::BindGroup,
    key: (u64, u32),
    completed: std::sync::atomic::AtomicU32,
}

/// Optional zero-copy per-frame overrides for 60 FPS animated playback and interactive orbit.
#[derive(Default)]
pub struct FrameRenderOverrides<'a> {
    pub pose: Option<&'a qa_3d_core::FrameEval>,
    pub camera: Option<&'a qa_3d_core::Camera3D>,
    pub texture_key: Option<u64>,
    pub playing: bool,
}

pub struct Studio3DPipeline {
    motion_pipeline: wgpu::RenderPipeline,
    motion: Option<temporal::Motion>,
    maps: crate::lighting::Maps,
    panel_buf: wgpu::Buffer,
    panel_bg: wgpu::BindGroup,
    panel_shadows: bool,
    sky_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_pipeline_culled: wgpu::RenderPipeline,
    gbuf_pipeline: wgpu::RenderPipeline,
    gbuf_pipeline_culled: wgpu::RenderPipeline,
    ssao_pipeline: wgpu::RenderPipeline,
    ssao_blur_pipeline: wgpu::RenderPipeline,
    main_pipeline: wgpu::RenderPipeline,
    main_pipeline_culled: wgpu::RenderPipeline,
    transparent_pipeline: wgpu::RenderPipeline,
    transparent_pipeline_culled: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    fxaa_pipeline: wgpu::RenderPipeline,
    accumulate_pipeline: wgpu::RenderPipeline,
    present_pipeline: wgpu::RenderPipeline,
    history: Option<History>,
    sample: Sample,
    sample_limit: u32,
    motion_active: bool,
    present_only: bool,

    bind_group_layout: wgpu::BindGroupLayout,
    shadow_bind_group_layout: wgpu::BindGroupLayout,
    ssao_gbuf_bgl: wgpu::BindGroupLayout,
    ssao_blur_bgl: wgpu::BindGroupLayout,
    tex_bind_group_layout: wgpu::BindGroupLayout,
    fxaa_bind_group_layout: wgpu::BindGroupLayout,

    frame_buf: wgpu::Buffer,
    fxaa_buf: wgpu::Buffer,
    object_buf: wgpu::Buffer,
    object_capacity: usize,

    bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    ssao_gbuf_bg: wgpu::BindGroup,
    ssao_blur_bg: wgpu::BindGroup,
    fxaa_bind_group: wgpu::BindGroup,

    shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    linear_clamp_sampler: wgpu::Sampler,
    albedo_sampler: wgpu::Sampler,
    materials: crate::material::Materials,
    last_texture_key: Option<u64>,

    vp_size: (u32, u32),
    gbuf_pos_view: wgpu::TextureView,
    gbuf_norm_view: wgpu::TextureView,
    gbuf_spec_view: wgpu::TextureView,
    gbuf_depth_view: wgpu::TextureView,
    ssao_raw_view: wgpu::TextureView,
    ssao_blur_view: wgpu::TextureView,
    msaa_color_view: wgpu::TextureView,
    msaa_depth_view: wgpu::TextureView,
    resolve_color_view: wgpu::TextureView,

    meshes: HashMap<u64, GpuMesh>,
    cached_revision: u64,
    shadow_enabled: bool,
    draws: Vec<PreparedDraw>,
    line_buf: Option<wgpu::Buffer>,
    line_vertex_count: u32,
    target_is_srgb: bool,
}

impl Studio3DPipeline {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qa_3d_studio_shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let ssao_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qa_3d_ssao_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ssao.wgsl").into()),
        });
        let fxaa_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qa_3d_fxaa_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fxaa.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let tex_bind_group_layout = crate::material::layout(device);

        let sky_line_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_sky_line_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_main_layout"),
            bind_group_layouts: &[&bind_group_layout, &tex_bind_group_layout],
            push_constant_ranges: &[],
        });

        let shadow_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("qa_3d_shadow_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_shadow_pipeline_layout"),
            bind_group_layouts: &[&shadow_bind_group_layout],
            push_constant_ranges: &[],
        });

        let ssao_gbuf_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_ssao_gbuf_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ssao_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_ssao_layout"),
            bind_group_layouts: &[&shadow_bind_group_layout, &ssao_gbuf_bgl],
            push_constant_ranges: &[],
        });

        let ssao_blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_ssao_blur_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ssao_blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_ssao_blur_layout"),
            bind_group_layouts: &[&shadow_bind_group_layout, &ssao_blur_bgl],
            push_constant_ranges: &[],
        });

        let fxaa_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("qa_3d_fxaa_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let fxaa_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_fxaa_pipeline_layout"),
            bind_group_layouts: &[&fxaa_bind_group_layout, &ssao_gbuf_bgl],
            push_constant_ranges: &[],
        });

        let mesh_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex3D>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        };
        let tangent_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 4]>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                offset: 0,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32x4,
            }],
        };
        let uv1_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                offset: 0,
                shader_location: 4,
                format: wgpu::VertexFormat::Float32x2,
            }],
        };

        let msaa_state = wgpu::MultisampleState {
            count: MSAA_SAMPLES,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_sky_pipeline_msaa"),
            layout: Some(&sky_line_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_MSAA_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            multiview: None,
            cache: None,
        });

        let make_shadow = |cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("qa_3d_shadow_pipeline"),
                layout: Some(&shadow_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_shadow"),
                    compilation_options: Default::default(),
                    buffers: &[mesh_vb_layout.clone()],
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 0.75,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let shadow_pipeline = make_shadow(None);
        let shadow_pipeline_culled = make_shadow(Some(wgpu::Face::Back));

        let geometry_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_geometry_layout"),
            bind_group_layouts: &[&shadow_bind_group_layout, &tex_bind_group_layout],
            push_constant_ranges: &[],
        });
        let make_gbuf = |cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("qa_3d_gbuf_pipeline"),
                layout: Some(&geometry_layout),
                vertex: wgpu::VertexState {
                    module: &ssao_shader,
                    entry_point: Some("vs_gbuf"),
                    compilation_options: Default::default(),
                    buffers: &[mesh_vb_layout.clone()],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &ssao_shader,
                    entry_point: Some("fs_gbuf"),
                    compilation_options: Default::default(),
                    targets: &[
                        Some(wgpu::ColorTargetState {
                            format: GBUF_FORMAT,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                        Some(wgpu::ColorTargetState {
                            format: GBUF_FORMAT,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                        Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                    ],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let gbuf_pipeline = make_gbuf(None);
        let gbuf_pipeline_culled = make_gbuf(Some(wgpu::Face::Back));

        let ssao_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_ssao_pipeline"),
            layout: Some(&ssao_layout),
            vertex: wgpu::VertexState {
                module: &ssao_shader,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ssao_shader,
                entry_point: Some("fs_ssao"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let ssao_blur_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_ssao_blur_pipeline"),
            layout: Some(&ssao_blur_layout),
            vertex: wgpu::VertexState {
                module: &ssao_shader,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ssao_shader,
                entry_point: Some("fs_ssao_blur"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let make_main = |cull_mode, depth_write_enabled, depth_compare| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("qa_3d_main_pipeline_msaa"),
                layout: Some(&main_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[
                        mesh_vb_layout.clone(),
                        tangent_vb_layout.clone(),
                        uv1_vb_layout.clone(),
                    ],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_MSAA_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled,
                    depth_compare,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: msaa_state,
                multiview: None,
                cache: None,
            })
        };
        let main_pipeline = make_main(None, true, wgpu::CompareFunction::Less);
        let main_pipeline_culled =
            make_main(Some(wgpu::Face::Back), true, wgpu::CompareFunction::Less);
        let transparent_pipeline = make_main(None, false, wgpu::CompareFunction::LessEqual);
        let transparent_pipeline_culled = make_main(
            Some(wgpu::Face::Back),
            false,
            wgpu::CompareFunction::LessEqual,
        );

        let line_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_line_pipeline_msaa"),
            layout: Some(&sky_line_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &[line_vb_layout],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_MSAA_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            multiview: None,
            cache: None,
        });


        let composite = |entry: &str, format, blend| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_fxaa_composite_pipeline"),
            layout: Some(&fxaa_layout),
            vertex: wgpu::VertexState {
                module: &fxaa_shader,
                entry_point: Some("vs_fxaa"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fxaa_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let fxaa_pipeline = composite("fs_fxaa", target_format, wgpu::BlendState::REPLACE);
        let accumulate_pipeline = composite(
            "fs_accumulate", SCENE_MSAA_FORMAT, wgpu::BlendState::ALPHA_BLENDING,
        );
        let present_pipeline = composite("fs_present", target_format, wgpu::BlendState::REPLACE);
        let motion_pipeline = composite("fs_motion", SCENE_MSAA_FORMAT, wgpu::BlendState::REPLACE);

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("qa_3d_shadow_map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("qa_3d_shadow_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let linear_clamp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("qa_3d_linear_clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let albedo_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("qa_3d_albedo_sampler"),
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 8,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });


        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qa_3d_frame_uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let fxaa_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qa_3d_fxaa_uniforms"),
            size: std::mem::size_of::<FxaaParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let object_capacity = 64usize;
        let object_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qa_3d_object_uniforms"),
            size: (object_capacity * std::mem::size_of::<ObjectUniforms>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let targets = Self::create_viewport_targets(device, 64, 64);
        let maps = crate::lighting::Maps::new(device);
        let panel_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rect_shadow_uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let panel_bg = Self::create_shadow_bind_group(device, &shadow_bind_group_layout, &panel_buf, &object_buf);

        let bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &frame_buf,
            &object_buf,
            &shadow_view,
            &shadow_sampler,
            &targets.ssao_blur_view,
            &linear_clamp_sampler,
            &maps,
        );
        let shadow_bind_group = Self::create_shadow_bind_group(
            device,
            &shadow_bind_group_layout,
            &frame_buf,
            &object_buf,
        );
        let ssao_gbuf_bg = Self::create_ssao_gbuf_bg(
            device,
            &ssao_gbuf_bgl,
            &targets.gbuf_pos_view,
            &targets.gbuf_norm_view,
            &targets.gbuf_spec_view,
            &linear_clamp_sampler,
        );
        let ssao_blur_bg = Self::create_ssao_blur_bg(
            device,
            &ssao_blur_bgl,
            &targets.gbuf_pos_view,
            &targets.gbuf_norm_view,
            &linear_clamp_sampler,
            &targets.ssao_raw_view,
        );
        let fxaa_bind_group = Self::create_fxaa_bind_group(
            device,
            &fxaa_bind_group_layout,
            &fxaa_buf,
            &targets.resolve_color_view,
            &linear_clamp_sampler,
        );

        // We'll upload the 1x1 white texel on the first `prepare()` call using `queue`
        Self {
            sky_pipeline,
            maps,
            panel_buf,
            panel_bg,
            panel_shadows: false,
            shadow_pipeline,
            shadow_pipeline_culled,
            gbuf_pipeline,
            gbuf_pipeline_culled,
            ssao_pipeline,
            ssao_blur_pipeline,
            main_pipeline,
            main_pipeline_culled,
            transparent_pipeline,
            transparent_pipeline_culled,
            line_pipeline,
            fxaa_pipeline,
            motion_pipeline,
            motion: None,
            accumulate_pipeline,
            present_pipeline,
            history: None,
            sample: Sample::default(),
            sample_limit: 0,
            motion_active: false,
            present_only: false,
            bind_group_layout,
            shadow_bind_group_layout,
            ssao_gbuf_bgl,
            ssao_blur_bgl,
            tex_bind_group_layout,
            fxaa_bind_group_layout,
            frame_buf,
            fxaa_buf,
            object_buf,
            object_capacity,
            bind_group,
            shadow_bind_group,
            ssao_gbuf_bg,
            ssao_blur_bg,
            fxaa_bind_group,
            shadow_view,
            shadow_sampler,
            linear_clamp_sampler,
            albedo_sampler,
            materials: Default::default(),
            last_texture_key: None,
            vp_size: (64, 64),
            gbuf_pos_view: targets.gbuf_pos_view,
            gbuf_norm_view: targets.gbuf_norm_view,
            gbuf_spec_view: targets.gbuf_spec_view,
            gbuf_depth_view: targets.gbuf_depth_view,
            ssao_raw_view: targets.ssao_raw_view,
            ssao_blur_view: targets.ssao_blur_view,
            msaa_color_view: targets.msaa_color_view,
            msaa_depth_view: targets.msaa_depth_view,
            resolve_color_view: targets.resolve_color_view,
            meshes: HashMap::new(),
            cached_revision: 0,
            shadow_enabled: false,
            draws: Vec::new(),
            line_buf: None,
            line_vertex_count: 0,
            target_is_srgb: target_format.is_srgb(),
        }
    }


    #[allow(clippy::too_many_arguments)]
    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame_buf: &wgpu::Buffer,
        object_buf: &wgpu::Buffer,
        shadow_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
        ssao_view: &wgpu::TextureView,
        ssao_sampler: &wgpu::Sampler,
        maps: &crate::lighting::Maps,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: object_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(ssao_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(ssao_sampler),
                },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&maps.environment) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(&maps.sampler) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&maps.rect_depth) },
            ],
        })
    }

    fn create_shadow_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame_buf: &wgpu::Buffer,
        object_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_shadow_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: object_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn create_ssao_gbuf_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        pos_view: &wgpu::TextureView,
        norm_view: &wgpu::TextureView,
        spec_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_ssao_gbuf_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(pos_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(norm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(spec_view),
                },
            ],
        })
    }

    fn create_ssao_blur_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        pos_view: &wgpu::TextureView,
        norm_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        raw_ssao_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_ssao_blur_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(pos_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(norm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(raw_ssao_view),
                },
            ],
        })
    }

    fn create_fxaa_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        fxaa_buf: &wgpu::Buffer,
        resolve_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        Self::create_motion_group(device, layout, fxaa_buf, resolve_view, sampler, resolve_view)
    }

    fn create_motion_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        fxaa_buf: &wgpu::Buffer,
        resolve_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        previous: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_fxaa_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: fxaa_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(resolve_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(previous),
                },
            ],
        })
    }

    fn create_viewport_targets(device: &wgpu::Device, w: u32, h: u32) -> ViewportTargets {
        let size = wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        };
        let mk_2d = |label, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let rt_tex = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        ViewportTargets {
            gbuf_pos_view: mk_2d("qa_3d_gbuf_pos", GBUF_FORMAT, 1, rt_tex),
            gbuf_norm_view: mk_2d("qa_3d_gbuf_norm", GBUF_FORMAT, 1, rt_tex),
            gbuf_spec_view: mk_2d("qa_3d_reflectance", wgpu::TextureFormat::Rgba8Unorm, 1, rt_tex),
            gbuf_depth_view: mk_2d(
                "qa_3d_gbuf_depth",
                wgpu::TextureFormat::Depth32Float,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            ),
            ssao_raw_view: mk_2d("qa_3d_ssao_raw", wgpu::TextureFormat::Rgba8Unorm, 1, rt_tex),
            ssao_blur_view: mk_2d("qa_3d_ssao_blur", wgpu::TextureFormat::Rgba8Unorm, 1, rt_tex),
            msaa_color_view: mk_2d(
                "qa_3d_msaa_color",
                SCENE_MSAA_FORMAT,
                MSAA_SAMPLES,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            ),
            msaa_depth_view: mk_2d(
                "qa_3d_msaa_depth",
                wgpu::TextureFormat::Depth32Float,
                MSAA_SAMPLES,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            ),
            resolve_color_view: mk_2d("qa_3d_resolve_color", SCENE_MSAA_FORMAT, 1, rt_tex),
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene3D,
        viewport_w: u32,
        viewport_h: u32,
        viewport_aspect: f32,
    ) {
        self.prepare_sample(device, queue, scene, viewport_w, viewport_h, viewport_aspect, 0, 0);
    }

    /// `signature` must change for every visible edit, including non-mesh edits.
    /// The returned count is valid once `render` has encoded this frame.
    pub fn prepare_progressive(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        size: (u32, u32), aspect: f32, signature: u64,
    ) -> u32 {
        self.prepare_preview(device, queue, scene, size, aspect, signature, crate::PREVIEW_SAMPLES)
    }

    /// Like `prepare_progressive`, with a configurable stationary preview budget.
    /// The caller includes the budget in its signature so a quality change resets history.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_preview(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        size: (u32, u32), aspect: f32, signature: u64, samples: u32,
    ) -> u32 {
        self.prepare_preview_posed(device, queue, scene, size, aspect, signature, samples, FrameRenderOverrides::default())
    }

    /// Stationary progressive preview with zero-copy pose/camera/texture-key overrides.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_preview_posed(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        size: (u32, u32), aspect: f32, signature: u64, samples: u32,
        overrides: FrameRenderOverrides<'_>,
    ) -> u32 {
        self.prepare_frame(device, queue, scene, size.0, size.1, aspect, signature, samples, None, overrides);
        self.sample.index
    }

    pub(crate) fn prepare_sample(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        viewport_w: u32, viewport_h: u32, viewport_aspect: f32, signature: u64, limit: u32,
    ) {
        self.prepare_frame(
            device, queue, scene, viewport_w, viewport_h, viewport_aspect, signature, limit, None,
            FrameRenderOverrides::default(),
        );
    }

    /// The key covers everything except camera pose. Never mix motion history
    /// with progressive samples, exports, or model/lighting edits.
    pub fn prepare_interactive(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        size: (u32,u32), aspect: f32, content_key: u64,
    ) {
        self.prepare_interactive_posed(device, queue, scene, size, aspect, content_key, FrameRenderOverrides::default());
    }

    /// Interactive / 60 FPS animation playback path with zero-copy pose overrides and texture hash bypass.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_interactive_posed(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        size: (u32, u32), aspect: f32, content_key: u64,
        overrides: FrameRenderOverrides<'_>,
    ) {
        // Disable camera-only temporal reprojection while objects are animating to prevent tram/prop ghosting.
        let temporal = (!overrides.playing && scene.shading == ShadingMode::Rendered).then_some(content_key);
        self.prepare_frame(device, queue, scene, size.0, size.1, aspect, 0, 0, temporal, overrides);
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_frame(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3D,
        viewport_w: u32, viewport_h: u32, viewport_aspect: f32, signature: u64, limit: u32,
        motion_key: Option<u64>, overrides: FrameRenderOverrides<'_>,
    ) {
        let size = (viewport_w.max(1), viewport_h.max(1));
        self.motion_active = motion_key.is_some();
        self.sample_limit = limit;
        if motion_key.is_none() {
            // Keep a valid encoded interactive frame only as a steady display buffer while
            // progressive samples 1..limit accumulate quietly in the background (zero shadow wobble).
            if limit == 0 || !self.motion.as_ref().is_some_and(|m| m.size() == size && m.is_encoded()) {
                self.motion = None;
            }
        } else {
            self.history = None;
        }
        let key = (signature, viewport_aspect.to_bits());
        self.present_only = false;
        self.sample = Sample::default();
        if self.history.as_ref().is_some_and(|h| h.size != size) {
            self.history = None;
        }
        if limit == 0 {
            self.reset_samples();
        } else {
            if self.history.is_none() {
                let view = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("qa_3d_linear_history"),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SCENE_MSAA_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                }).create_view(&Default::default());
                let present = Self::create_fxaa_bind_group(
                    device, &self.fxaa_bind_group_layout, &self.fxaa_buf, &view, &self.linear_clamp_sampler,
                );
                self.history = Some(History { size, view, present, key, completed: Default::default() });
            }
            let h = self.history.as_mut().unwrap();
            if h.key != key {
                h.key = key;
                *h.completed.get_mut() = 0;
            }
            let count = *h.completed.get_mut();
            self.sample = Sample::new((count + 1).min(limit));
            if count >= limit {
                self.motion = None;
                self.present_only = true;
                return;
            }
        }
        // Use 1:1 native raster during live animation playback / interactive orbit (still 4x MSAA)
        // or at 1440p+/4K to hit smooth 60 FPS; stationary preview/export uses 1.5x SSAA.
        let fast_native = overrides.playing || motion_key.is_some() || viewport_w >= 2560 || viewport_h >= 1440;
        let (vw, vh) = if fast_native {
            (viewport_w.clamp(1, 3840), viewport_h.clamp(1, 2160))
        } else {
            (
                ((viewport_w.max(1) * SSAA_SCALE_NUM) / SSAA_SCALE_DEN).clamp(1, 3840),
                ((viewport_h.max(1) * SSAA_SCALE_NUM) / SSAA_SCALE_DEN).clamp(1, 2880),
            )
        };
        if self.vp_size != (vw, vh) {
            let t = Self::create_viewport_targets(device, vw, vh);
            self.gbuf_pos_view = t.gbuf_pos_view;
            self.gbuf_norm_view = t.gbuf_norm_view;
            self.gbuf_spec_view = t.gbuf_spec_view;
            self.gbuf_depth_view = t.gbuf_depth_view;
            self.ssao_raw_view = t.ssao_raw_view;
            self.ssao_blur_view = t.ssao_blur_view;
            self.msaa_color_view = t.msaa_color_view;
            self.msaa_depth_view = t.msaa_depth_view;
            self.resolve_color_view = t.resolve_color_view;

            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.frame_buf,
                &self.object_buf,
                &self.shadow_view,
                &self.shadow_sampler,
                &self.ssao_blur_view,
                &self.linear_clamp_sampler,
                &self.maps,
            );
            self.ssao_gbuf_bg = Self::create_ssao_gbuf_bg(
                device,
                &self.ssao_gbuf_bgl,
                &self.gbuf_pos_view,
                &self.gbuf_norm_view,
                &self.gbuf_spec_view,
                &self.linear_clamp_sampler,
            );
            self.ssao_blur_bg = Self::create_ssao_blur_bg(
                device,
                &self.ssao_blur_bgl,
                &self.gbuf_pos_view,
                &self.gbuf_norm_view,
                &self.linear_clamp_sampler,
                &self.ssao_raw_view,
            );
            self.fxaa_bind_group = Self::create_fxaa_bind_group(
                device,
                &self.fxaa_bind_group_layout,
                &self.fxaa_buf,
                &self.resolve_color_view,
                &self.linear_clamp_sampler,
            );
            self.vp_size = (vw, vh);
        }
        // Iced exposes two groups. Bind history together with the current
        // resolve texture, after both have been resized to the new viewport.
        if motion_key.is_some() && self.motion.as_ref().is_none_or(|h| h.size() != size) {
            self.motion = Some(temporal::Motion::new(self, device, size));
        }

        if self.cached_revision != scene.revision {

            self.meshes
                .retain(|id, _| scene.nodes.iter().any(|n| n.id == *id));
            for node in &scene.nodes {
                if node.mesh.vertices.is_empty() || node.mesh.indices.is_empty() {
                    continue;
                }
                let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("qa_3d_vb"),
                    contents: bytemuck::cast_slice(&node.mesh.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let zero_tangents;
                let tangent_slice: &[[f32; 4]] = if node.mesh.tangents.len() == node.mesh.vertices.len() {
                    &node.mesh.tangents
                } else {
                    zero_tangents = vec![[0.0f32; 4]; node.mesh.vertices.len()];
                    &zero_tangents
                };
                let tb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("qa_3d_tb"),
                    contents: bytemuck::cast_slice(tangent_slice),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let zero_uv1;
                let uv1_slice: &[[f32; 2]] = if node.mesh.uv1.len() == node.mesh.vertices.len() {
                    &node.mesh.uv1
                } else {
                    zero_uv1 = vec![[0.0f32; 2]; node.mesh.vertices.len()];
                    &zero_uv1
                };
                let uv1b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("qa_3d_uv1b"),
                    contents: bytemuck::cast_slice(uv1_slice),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("qa_3d_ib"),
                    contents: bytemuck::cast_slice(&node.mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                self.meshes.insert(
                    node.id,
                    GpuMesh {
                        vb,
                        tb,
                        uv1b,
                        ib,
                        index_count: node.mesh.indices.len() as u32,
                    },
                );
            }
            self.cached_revision = scene.revision;
        }

        let mut obj_uniforms = Vec::with_capacity(scene.nodes.len().max(1));
        self.draws.clear();
        // An unchanged texture key or viewport content key guarantees identical texture bytes.
        // Avoid hashing every imported image again on every camera drag or 60 FPS animation tick.
        let reuse_maps = self.motion.as_mut().zip(motion_key)
            .is_some_and(|(motion, key)| motion.matches(key));
        let tex_unchanged = match overrides.texture_key {
            Some(tk) => self.last_texture_key == Some(tk),
            None => false,
        };
        self.last_texture_key = overrides.texture_key;
        self.materials.begin(!reuse_maps && !tex_unchanged && self.sample.index <= 1);
        let active_camera = {
            let base_cam = overrides.camera.unwrap_or(&scene.camera);
            if let Some(pose) = overrides.pose {
                if pose.camera.is_some() {
                    pose.apply_camera(base_cam)
                } else {
                    *base_cam
                }
            } else {
                *base_cam
            }
        };
        let eye = active_camera.eye();
        for row in scene.tree_rows() {
            let node = row.node;
            if !row.visible || node.is_group || !self.meshes.contains_key(&node.id) {
                continue;
            }
            let transform = overrides
                .pose
                .and_then(|p| p.node_transforms.get(&node.id))
                .copied()
                .unwrap_or(node.transform);
            let model = transform.matrix();
            let normal_mat = model.inverse().transpose();
            let obj_index = obj_uniforms.len() as u32;
            let selected = if row.selected_root.is_some() { 1.0 } else { 0.0 };
            let (material, mut map_params) = self.materials.bind(
                device, queue, &self.tex_bind_group_layout, &self.albedo_sampler,
                &scene.textures, &node.material,
            );
            map_params[3] = node.material.alpha_cutoff.clamp(0.0, 0.99);
            let (uv_sin, uv_cos) = node.material.uv_rotation_deg.to_radians().sin_cos();
            let transparent = node.material.is_transparent();
            let clear_glass = node.material.transmission > 0.55;
            let world_center = model.transform_point3(node.mesh.aabb.center());
            let camera_dist_sq = world_center.distance_squared(eye);
            obj_uniforms.push(ObjectUniforms {
                map_params,
                model: model.to_cols_array_2d(),
                normal_mat: normal_mat.to_cols_array_2d(),
                base_color: node.material.base_color,
                pbr_params: [
                    node.material.metallic,
                    node.material.roughness,
                    node.material.tex.id() as f32,
                    node.material.uv_scale,
                ],
                emissive_sel: [
                    node.material.emissive[0],
                    node.material.emissive[1],
                    node.material.emissive[2],
                    selected,
                ],
                surface_params: [
                    node.material.transmission.clamp(0.0, 1.0),
                    node.material.ior.clamp(1.0, 2.5),
                    node.material.anisotropy.clamp(-1.0, 1.0),
                    node.material.sheen.clamp(0.0, 1.0),
                ],
                uv_xform: [
                    node.material.uv_offset[0],
                    node.material.uv_offset[1],
                    uv_cos,
                    uv_sin,
                ],
                sheen_aniso: [
                    node.material.sheen_tint[0],
                    node.material.sheen_tint[1],
                    node.material.sheen_tint[2],
                    node.material.anisotropy_rotation_deg.to_radians(),
                ],
                coat_params: [
                    node.material.clearcoat.clamp(0.0, 1.0),
                    node.material.clearcoat_roughness.clamp(0.02, 1.0),
                    if node.material.occlusion_uv_set == 1
                        && node.mesh.uv1.len() == node.mesh.vertices.len()
                    {
                        1.0
                    } else {
                        0.0
                    },
                    if transparent { 1.0 } else { 0.0 },
                ],
            });
            self.draws.push(PreparedDraw {
                node_id: node.id,
                obj_index,
                cast_shadow: node.cast_shadow,
                double_sided: node.material.double_sided,
                transparent,
                clear_glass,
                camera_dist_sq,
                material,
            });
        }
        // Opaque first, then transparent sorted far-to-near for accurate glass/alpha compositing.
        self.draws.sort_by(|a, b| {
            a.transparent.cmp(&b.transparent).then_with(|| {
                if a.transparent {
                    b.camera_dist_sq.total_cmp(&a.camera_dist_sq)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        self.materials.finish();
        if obj_uniforms.is_empty() {
            obj_uniforms.push(ObjectUniforms::zeroed());
        }
        if obj_uniforms.len() > self.object_capacity {
            self.object_capacity = obj_uniforms.len().next_power_of_two();
            self.object_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("qa_3d_object_uniforms"),
                size: (self.object_capacity * std::mem::size_of::<ObjectUniforms>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.panel_bg = Self::create_shadow_bind_group(
                device, &self.shadow_bind_group_layout, &self.panel_buf, &self.object_buf,
            );
            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.frame_buf,
                &self.object_buf,
                &self.shadow_view,
                &self.shadow_sampler,
                &self.ssao_blur_view,
                &self.linear_clamp_sampler,
                &self.maps,
            );
            self.shadow_bind_group = Self::create_shadow_bind_group(
                device,
                &self.shadow_bind_group_layout,
                &self.frame_buf,
                &self.object_buf,
            );
        }
        queue.write_buffer(&self.object_buf, 0, bytemuck::cast_slice(&obj_uniforms));

        let view_proj = self.sample.jitter(vw, vh) * active_camera.view_proj(viewport_aspect.max(0.1));
        let mut previous = (view_proj, active_camera.eye(), false);
        if let (Some(history), Some(key)) = (&mut self.motion, motion_key) {
            previous = history.begin(key, &active_camera);
            history.vp = view_proj;
            history.eye = active_camera.eye();
        }
        let (light_view_proj, shadow_params) =
            crate::shadow::projection(scene, SHADOW_MAP_SIZE, self.sample, overrides.pose)
                .unwrap_or((Mat4::IDENTITY, [0.0; 4]));

        let lighting_ov = overrides.pose.and_then(|p| p.lighting.as_ref());
        let active_ambient = lighting_ov.map_or(scene.ambient_intensity, |lk| lk.ambient_intensity);
        let active_exposure = lighting_ov.map_or(scene.exposure_ev, |lk| lk.exposure_ev);
        let active_sky_top = lighting_ov.map_or(scene.sky_top, |lk| lk.sky_top);
        let active_sky_horizon = lighting_ov.map_or(scene.sky_horizon, |lk| lk.sky_horizon);
        let active_rect_light = if let Some(lk) = lighting_ov {
            if lk.rect_light_radiance > 0.05 {
                let mut rect = scene.rect_light.unwrap_or_else(|| qa_3d_core::RectLight {
                    position: [-1.15, 2.05, 1.35],
                    target: [0.0, 0.72, 0.0],
                    size: [1.35, 0.95],
                    color: [1.0, 0.98, 0.95],
                    radiance: lk.rect_light_radiance,
                    shadows: true,
                });
                rect.radiance = lk.rect_light_radiance;
                Some(rect)
            } else {
                None
            }
        } else {
            scene.rect_light
        };

        self.shadow_enabled = shadow_params[0] != 0.0;
        let mut light_pos_dir = [[0.0f32; 4]; 8];
        let mut light_color_int = [[0.0f32; 4]; 8];
        let light_count = scene.lights.len().min(8);
        let primary = scene.lights.iter().take(8).enumerate().find_map(|(i, l)| {
            let (raw_pos, raw_int) = if i == 0
                && let Some(lk) = lighting_ov
            {
                (lk.sun_dir, lk.sun_intensity)
            } else {
                (l.position_or_dir, l.intensity)
            };
            (l.kind == LightKind::Directional && raw_int > 0.0 && l.cast_shadows
                && Vec3::from_array(raw_pos).try_normalize().is_some())
            .then_some(i)
        }).or_else(|| scene.lights.iter().take(8).position(|l| l.kind == LightKind::Directional));
        for (i, l) in scene.lights.iter().take(8).enumerate() {
            let kind_f = match l.kind {
                LightKind::Directional => 0.0,
                LightKind::Point => 1.0,
            };
            let (raw_pos, raw_int) = if i == 0
                && let Some(lk) = lighting_ov
            {
                (lk.sun_dir, lk.sun_intensity)
            } else {
                (l.position_or_dir, l.intensity)
            };
            let mut pos = Vec3::from_array(raw_pos);
            if Some(i) == primary {
                pos = self.sample.sun(pos, scene.sun_diameter_deg);
            }
            light_pos_dir[i] = pos.extend(kind_f).to_array();
            light_color_int[i] = [l.color[0], l.color[1], l.color[2], raw_int];
        }
        let env = scene.environment.as_deref();
        if self.maps.update(device, queue, env) {
            self.bind_group = Self::create_bind_group(
                device, &self.bind_group_layout, &self.frame_buf, &self.object_buf,
                &self.shadow_view, &self.shadow_sampler, &self.ssao_blur_view,
                &self.linear_clamp_sampler, &self.maps,
            );
        }
        let (sin, cos) = scene.environment_yaw.to_radians().sin_cos();
        let panel = crate::lighting::Panel::sample(active_rect_light, self.sample.index);
        self.panel_shadows = panel.normal_shadow[3] > 0.0;
        let bounce = if scene.shading == ShadingMode::Rendered { scene.bounce_strength.clamp(0.0, 2.0) } else { 0.0 };
        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            light_view_proj: light_view_proj.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, scene.shading.as_u32() as f32],
            sky_top: [
                active_sky_top[0],
                active_sky_top[1],
                active_sky_top[2],
                active_ambient,
            ],
            sky_horizon: [
                active_sky_horizon[0],
                active_sky_horizon[1],
                active_sky_horizon[2],
                light_count as f32,
            ],
            render_flags: [
                if self.target_is_srgb { 1.0 } else { 0.0 },
                1.0 / (vw as f32),
                1.0 / (vh as f32),
                {
                    let sun_rad = (scene.sun_diameter_deg.clamp(0.0, 12.0).to_radians() * 0.5).tan();
                    if self.sample.index == 0 {
                        sun_rad
                    } else if sun_rad > 0.0 {
                        -(sun_rad / (limit.max(1) as f32).sqrt())
                    } else {
                        0.0
                    }
                },
            ],
            light_pos_dir,
            light_color_int,
            shadow_params,
            inv_vp: view_proj.inverse().to_cols_array_2d(),
            env: [cos, sin, env.map_or(-1.0, |e| (e.levels - 1) as f32), bounce],
            irradiance: env.map_or([[0.0; 4]; 9], |e| e.diffuse),
            panel,
            photo_flags: [
                if scene.transparent_background { 1.0 } else { 0.0 },
                2.0_f32.powf(active_exposure.clamp(-6.0, 6.0)),
                scene.tone_mapping.as_u32() as f32,
                if scene.shadow_catcher && !scene.transparent_background { 1.0 } else { 0.0 },
            ],
            catcher: {
                let b = crate::shadow::posed_scene_aabb(scene, overrides.pose);
                if b.is_valid() {
                    let radius = (b.max - b.min).length() * 0.55;
                    [b.min.y - 0.002, radius.max(0.5), 0.0, 0.0]
                } else {
                    [0.0, 2.0, 0.0, 0.0]
                }
            },
        };
        if self.panel_shadows {
            let shadow_frame = FrameUniforms { light_view_proj: panel.vp, ..frame_u };
            queue.write_buffer(&self.panel_buf, 0, bytemuck::bytes_of(&shadow_frame));
        }
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame_u));
        let dof_coc_scale = if scene.shading == ShadingMode::Rendered
            && !active_camera.orthographic
            && active_camera.f_stop >= 1.4
        {
            let focal_m = active_camera.focal_length_mm.clamp(12.0, 200.0) * 0.001;
            let sensor_h_m = 0.024_f32;
            let focus = active_camera.focus_distance.max(0.1);
            let f_stop = active_camera.f_stop.clamp(1.4, 22.0);
            ((focal_m * focal_m) / (f_stop * sensor_h_m * focus)) * (viewport_h.max(1) as f32) * 3.0
        } else {
            0.0
        };
        let fxaa_u = FxaaParams {
            target_is_srgb: if self.target_is_srgb { 1.0 } else { 0.0 },
            inv_output_w: 1.0 / viewport_w.max(1) as f32,
            inv_output_h: 1.0 / viewport_h.max(1) as f32,
            sample_weight: 1.0 / self.sample.index.max(1) as f32,
            gi: [bounce, self.sample.index as f32 * 2.399963, 0.0, 0.0],
            vp: frame_u.view_proj,
            prev_vp: previous.0.to_cols_array_2d(),
            eye: eye.extend(if scene.shading == ShadingMode::Rendered && !active_camera.orthographic {
                scene.reflection_strength.clamp(0.0, 1.0)
            } else { 0.0 }).to_array(),
            prev_eye: previous.1.extend(if previous.2 { 1.0 } else { 0.0 }).to_array(),
            photo: [
                2.0_f32.powf(active_exposure.clamp(-6.0, 6.0)),
                scene.tone_mapping.as_u32() as f32,
                if scene.transparent_background { 1.0 } else { 0.0 },
                if scene.shading == ShadingMode::Rendered { 1.0 } else { 0.0 },
            ],
            dof: [active_camera.focus_distance.max(0.05), dof_coc_scale, 14.0, 0.0],
            atmo: [
                scene.fog_density.clamp(0.0, 2.0),
                scene.vignette.clamp(0.0, 1.0),
                scene.bloom_strength.clamp(0.0, 4.0),
                scene.color_temp.clamp(-1.0, 1.0),
            ],
            fog_color: [scene.fog_color[0], scene.fog_color[1], scene.fog_color[2], 0.0],
        };
        queue.write_buffer(&self.fxaa_buf, 0, bytemuck::bytes_of(&fxaa_u));

        let lines = build_overlay_lines(scene);
        self.line_vertex_count = lines.len() as u32;
        if !lines.is_empty() {
            self.line_buf = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_lines"),
                contents: bytemuck::cast_slice(&lines),
                usage: wgpu::BufferUsages::VERTEX,
            }));
        } else {
            self.line_buf = None;
        }
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_x: u32,
        clip_y: u32,
        clip_w: u32,
        clip_h: u32,
    ) {
        if clip_w == 0 || clip_h == 0 {
            return;
        }

        if !self.present_only {
            self.render_scene(encoder);
            if self.motion_active
                && let Some(motion) = &self.motion
            {
                motion.resolve(self, encoder);
            } else if self.sample.index > 0 {
                self.accumulate(encoder);
            }
        }
        self.present(encoder, target, clip_x, clip_y, clip_w, clip_h);
    }

    pub(crate) fn reset_samples(&mut self) {
        if let Some(h) = self.history.as_mut() {
            *h.completed.get_mut() = 0;
        }
    }

    pub(crate) fn render_scene(&self, encoder: &mut wgpu::CommandEncoder) {
        // 1. Directional shadow pass
        for (enabled, view, group) in [
            (self.shadow_enabled, &self.shadow_view, &self.shadow_bind_group),
            (self.panel_shadows, &self.maps.rect_depth, &self.panel_bg),
        ] {
            if !enabled { continue; }
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let mut shadow_culled: Option<bool> = None;
            spass.set_bind_group(0, group, &[]);
            for draw in &self.draws {
                if !draw.cast_shadow || draw.clear_glass {
                    continue;
                }
                if let Some(m) = self.meshes.get(&draw.node_id) {
                    let want_culled = !draw.double_sided;
                    if shadow_culled != Some(want_culled) {
                        spass.set_pipeline(if want_culled {
                            &self.shadow_pipeline_culled
                        } else {
                            &self.shadow_pipeline
                        });
                        shadow_culled = Some(want_culled);
                    }
                    spass.set_vertex_buffer(0, m.vb.slice(..));
                    spass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                    spass.draw_indexed(0..m.index_count, 0, draw.obj_index..(draw.obj_index + 1));
                }
            }
        }

        // 2. G-Buffer Prepass (world-pos/depth + world-normal for SSAO)
        {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_gbuffer_pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.gbuf_pos_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.gbuf_norm_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.gbuf_spec_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.gbuf_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let mut gbuf_culled: Option<bool> = None;
            gpass.set_bind_group(0, &self.shadow_bind_group, &[]);
            for draw in self.draws.iter().filter(|d| !d.transparent) {
                if let Some(m) = self.meshes.get(&draw.node_id) {
                    let want_culled = !draw.double_sided;
                    if gbuf_culled != Some(want_culled) {
                        gpass.set_pipeline(if want_culled {
                            &self.gbuf_pipeline_culled
                        } else {
                            &self.gbuf_pipeline
                        });
                        gbuf_culled = Some(want_culled);
                    }
                    gpass.set_bind_group(1, &draw.material, &[]);
                    gpass.set_vertex_buffer(0, m.vb.slice(..));
                    gpass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..m.index_count, 0, draw.obj_index..(draw.obj_index + 1));
                }
            }
        }

        // 3a. Dual-Radius World-Space SSAO Pass
        {
            let mut ao_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_ssao_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.ssao_raw_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            ao_pass.set_pipeline(&self.ssao_pipeline);
            ao_pass.set_bind_group(0, &self.shadow_bind_group, &[]);
            ao_pass.set_bind_group(1, &self.ssao_gbuf_bg, &[]);
            ao_pass.draw(0..3, 0..1);
        }

        // 3b. Edge-Preserving 5×5 Bilateral SSAO Blur Pass
        {
            let mut blur_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_ssao_blur_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.ssao_blur_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            blur_pass.set_pipeline(&self.ssao_blur_pipeline);
            blur_pass.set_bind_group(0, &self.shadow_bind_group, &[]);
            blur_pass.set_bind_group(1, &self.ssao_blur_bg, &[]);
            blur_pass.draw(0..3, 0..1);
        }

        // 4. Main 4× MSAA PBR + Sky + Gizmo Pass -> Hardware Resolve to `resolve_color_view`
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_main_msaa_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.msaa_color_view,
                    depth_slice: None,
                    resolve_target: Some(&self.resolve_color_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.msaa_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            rpass.set_pipeline(&self.sky_pipeline);
            rpass.set_bind_group(0, &self.bind_group, &[]);
            rpass.draw(0..3, 0..1);

            let mut main_culled: Option<bool> = None;
            rpass.set_bind_group(0, &self.bind_group, &[]);
            for draw in self.draws.iter().filter(|d| !d.transparent) {
                if let Some(m) = self.meshes.get(&draw.node_id) {
                    let want_culled = !draw.double_sided;
                    if main_culled != Some(want_culled) {
                        rpass.set_pipeline(if want_culled {
                            &self.main_pipeline_culled
                        } else {
                            &self.main_pipeline
                        });
                        main_culled = Some(want_culled);
                    }
                    rpass.set_bind_group(1, &draw.material, &[]);
                    rpass.set_vertex_buffer(0, m.vb.slice(..));
                    rpass.set_vertex_buffer(1, m.tb.slice(..));
                    rpass.set_vertex_buffer(2, m.uv1b.slice(..));
                    rpass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..m.index_count, 0, draw.obj_index..(draw.obj_index + 1));
                }
            }

            if self.draws.iter().any(|d| d.transparent) {
                let mut trans_culled: Option<bool> = None;
                rpass.set_bind_group(0, &self.bind_group, &[]);
                for draw in self.draws.iter().filter(|d| d.transparent) {
                    if let Some(m) = self.meshes.get(&draw.node_id) {
                        let want_culled = !draw.double_sided;
                        if trans_culled != Some(want_culled) {
                            rpass.set_pipeline(if want_culled {
                                &self.transparent_pipeline_culled
                            } else {
                                &self.transparent_pipeline
                            });
                            trans_culled = Some(want_culled);
                        }
                        rpass.set_bind_group(1, &draw.material, &[]);
                        rpass.set_vertex_buffer(0, m.vb.slice(..));
                        rpass.set_vertex_buffer(1, m.tb.slice(..));
                        rpass.set_vertex_buffer(2, m.uv1b.slice(..));
                        rpass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..m.index_count, 0, draw.obj_index..(draw.obj_index + 1));
                    }
                }
            }

            if self.line_vertex_count > 0
                && let Some(ref lb) = self.line_buf
            {
                rpass.set_pipeline(&self.line_pipeline);
                rpass.set_bind_group(0, &self.bind_group, &[]);
                rpass.set_vertex_buffer(0, lb.slice(..));
                rpass.draw(0..self.line_vertex_count, 0..1);
            }
        }

    }

    pub(crate) fn accumulate(&self, encoder: &mut wgpu::CommandEncoder) {
        let h = self.history.as_ref().expect("prepare an accumulation sample first");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("qa_3d_accumulate"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &h.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if self.sample.index == 1 {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.accumulate_pipeline);
        pass.set_bind_group(0, &self.fxaa_bind_group, &[]);
        pass.set_bind_group(1, &self.ssao_gbuf_bg, &[]);
        pass.draw(0..3, 0..1);
        h.completed.store(self.sample.index, std::sync::atomic::Ordering::Relaxed);
    }

    fn present(
        &self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView,
        clip_x: u32, clip_y: u32, clip_w: u32, clip_h: u32,
    ) {
        {
            let mut cpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_fxaa_composite_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            cpass.set_viewport(
                clip_x as f32,
                clip_y as f32,
                clip_w as f32,
                clip_h as f32,
                0.0,
                1.0,
            );
            cpass.set_scissor_rect(clip_x, clip_y, clip_w, clip_h);
            let hold_motion = self.sample.index > 0
                && self.sample.index < self.sample_limit
                && self.motion.as_ref().is_some_and(temporal::Motion::is_encoded);
            if (self.motion_active || hold_motion)
                && let Some(motion) = &self.motion
            {
                cpass.set_pipeline(&self.present_pipeline);
                cpass.set_bind_group(0, motion.present(), &[]);
            } else if self.sample.index > 0 {
                cpass.set_pipeline(&self.present_pipeline);
                cpass.set_bind_group(0, &self.history.as_ref().unwrap().present, &[]);
            } else {
                cpass.set_pipeline(&self.fxaa_pipeline);
                cpass.set_bind_group(0, &self.fxaa_bind_group, &[]);
            }
            cpass.set_bind_group(1, &self.ssao_gbuf_bg, &[]);
            cpass.draw(0..3, 0..1);
        }
    }
}

struct ViewportTargets {
    gbuf_pos_view: wgpu::TextureView,
    gbuf_norm_view: wgpu::TextureView,
    gbuf_spec_view: wgpu::TextureView,
    gbuf_depth_view: wgpu::TextureView,
    ssao_raw_view: wgpu::TextureView,
    ssao_blur_view: wgpu::TextureView,
    msaa_color_view: wgpu::TextureView,
    msaa_depth_view: wgpu::TextureView,
    resolve_color_view: wgpu::TextureView,
}

fn build_overlay_lines(scene: &Scene3D) -> Vec<LineVertex> {
    let mut lines = Vec::new();
    let push_seg = |lines: &mut Vec<LineVertex>, a: [f32; 3], b: [f32; 3], color: [f32; 4]| {
        lines.push(LineVertex { pos: a, color });
        lines.push(LineVertex { pos: b, color });
    };

    if scene.show_grid || scene.shading == ShadingMode::Wireframe {
        let extent = 6i32;
        let minor = [0.46, 0.50, 0.56, 0.35];
        for i in -extent..=extent {
            let f = i as f32 * 0.5;
            if i == 0 {
                push_seg(&mut lines, [-3.0, 0.002, 0.0], [3.0, 0.002, 0.0], [0.92, 0.28, 0.28, 0.85]);
                push_seg(&mut lines, [0.0, 0.002, -3.0], [0.0, 0.002, 3.0], [0.26, 0.54, 0.94, 0.85]);
            } else {
                push_seg(&mut lines, [-3.0, 0.002, f], [3.0, 0.002, f], minor);
                push_seg(&mut lines, [f, 0.002, -3.0], [f, 0.002, 3.0], minor);
            }
        }
    }

    if scene.shading == ShadingMode::Wireframe {
        for row in scene.tree_rows() {
            let node = row.node;
            if !row.visible || node.is_group {
                continue;
            }
            let model = node.transform.matrix();
            let col = if row.selected_root.is_some() {
                [1.0, 0.62, 0.14, 0.95]
            } else {
                [0.45, 0.82, 0.95, 0.55]
            };
            let step = (node.mesh.indices.len() / 3 / 4000).max(1);
            for (ti, tri) in node.mesh.indices.chunks_exact(3).enumerate() {
                if ti % step != 0 {
                    continue;
                }
                let p0 = model
                    .transform_point3(Vec3::from_array(node.mesh.vertices[tri[0] as usize].pos))
                    .to_array();
                let p1 = model
                    .transform_point3(Vec3::from_array(node.mesh.vertices[tri[1] as usize].pos))
                    .to_array();
                let p2 = model
                    .transform_point3(Vec3::from_array(node.mesh.vertices[tri[2] as usize].pos))
                    .to_array();
                push_seg(&mut lines, p0, p1, col);
                push_seg(&mut lines, p1, p2, col);
                push_seg(&mut lines, p2, p0, col);
            }
        }
    }

    if scene.show_gizmo
        && let Some(sel) = scene.selected_node()
    {
        let c = sel.mesh.aabb.transformed(sel.transform.matrix()).center();
        let len = 0.42f32;
        push_seg(&mut lines, c.to_array(), (c + Vec3::X * len).to_array(), [0.96, 0.24, 0.24, 1.0]);
        push_seg(&mut lines, c.to_array(), (c + Vec3::Y * len).to_array(), [0.22, 0.86, 0.36, 1.0]);
        push_seg(&mut lines, c.to_array(), (c + Vec3::Z * len).to_array(), [0.24, 0.56, 0.98, 1.0]);
    }

    lines
}

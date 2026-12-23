//! Reusable WGPU 27 Modern PBR Rendering Pipeline:
//! 1. 2048×2048 Shadow Map (16-tap rotated Poisson PCF soft shadows)
//! 2. G-Buffer Prepass (world-pos/depth + world-normal)
//! 3. Dual-Radius World-Space SSAO + 5×5 Edge-Preserving Bilateral Blur
//! 4. 4× MSAA PBR (Procedural Bump Normals, Indoor Window IBL, Subsurface Foliage, Imported GLB Image Textures)
//! 5. FXAA 3.11 + Soft Daylight Bloom + Filmic Vignette Composite

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use qa_3d_core::{LightKind, Scene3D, ShadingMode, Vertex3D};
use wgpu::util::DeviceExt;

const SHADOW_MAP_SIZE: u32 = 2048;
const MSAA_SAMPLES: u32 = 4;
/// 1.5× internal supersampling (SSAA) stacked on top of 4× hardware MSAA = 9× effective samples/px,
/// eliminating shallow-angle desk/monitor edge staircases and 1× G-Buffer SSAO edge steps.
const SSAA_SCALE_NUM: u32 = 3;
const SSAA_SCALE_DEN: u32 = 2;
const SCENE_MSAA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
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
    light_pos_dir: [[f32; 4]; 4],
    light_color_int: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ObjectUniforms {
    model: [[f32; 4]; 4],
    normal_mat: [[f32; 4]; 4],
    base_color: [f32; 4],
    pbr_params: [f32; 4],
    emissive_sel: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FxaaParams {
    target_is_srgb: f32,
    inv_w: f32,
    inv_h: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

struct GpuMesh {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
}

struct PreparedDraw {
    node_id: u64,
    obj_index: u32,
    cast_shadow: bool,
    tex_slot: Option<usize>,
}

pub struct Studio3DPipeline {
    sky_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    gbuf_pipeline: wgpu::RenderPipeline,
    ssao_pipeline: wgpu::RenderPipeline,
    ssao_blur_pipeline: wgpu::RenderPipeline,
    main_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    fxaa_pipeline: wgpu::RenderPipeline,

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
    default_white_tex_bg: wgpu::BindGroup,
    scene_tex_bgs: Vec<wgpu::BindGroup>,

    vp_size: (u32, u32),
    gbuf_pos_view: wgpu::TextureView,
    gbuf_norm_view: wgpu::TextureView,
    gbuf_depth_view: wgpu::TextureView,
    ssao_raw_view: wgpu::TextureView,
    ssao_blur_view: wgpu::TextureView,
    msaa_color_view: wgpu::TextureView,
    msaa_depth_view: wgpu::TextureView,
    resolve_color_view: wgpu::TextureView,

    meshes: HashMap<u64, GpuMesh>,
    cached_revision: u64,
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
            ],
        });

        let tex_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("qa_3d_tex_bgl"),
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
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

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
                        visibility: wgpu::ShaderStages::VERTEX,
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
                ],
            });
        let fxaa_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_fxaa_pipeline_layout"),
            bind_group_layouts: &[&fxaa_bind_group_layout],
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

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let gbuf_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_gbuf_pipeline"),
            layout: Some(&shadow_layout),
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
                ],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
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
        });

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

        let main_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_main_pipeline_msaa"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[mesh_vb_layout],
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
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            multiview: None,
            cache: None,
        });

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

        let fxaa_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                entry_point: Some("fs_fxaa"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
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
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });

        // 1×1 white fallback texture for materials without imported GLB images
        let white_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("qa_3d_white_fallback"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let white_view = white_tex.create_view(&Default::default());
        let default_white_tex_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_white_tex_bg"),
            layout: &tex_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&albedo_sampler),
                },
            ],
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

        let bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &frame_buf,
            &object_buf,
            &shadow_view,
            &shadow_sampler,
            &targets.ssao_blur_view,
            &linear_clamp_sampler,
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
            shadow_pipeline,
            gbuf_pipeline,
            ssao_pipeline,
            ssao_blur_pipeline,
            main_pipeline,
            line_pipeline,
            fxaa_pipeline,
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
            default_white_tex_bg,
            scene_tex_bgs: Vec::new(),
            vp_size: (64, 64),
            gbuf_pos_view: targets.gbuf_pos_view,
            gbuf_norm_view: targets.gbuf_norm_view,
            gbuf_depth_view: targets.gbuf_depth_view,
            ssao_raw_view: targets.ssao_raw_view,
            ssao_blur_view: targets.ssao_blur_view,
            msaa_color_view: targets.msaa_color_view,
            msaa_depth_view: targets.msaa_depth_view,
            resolve_color_view: targets.resolve_color_view,
            meshes: HashMap::new(),
            cached_revision: 0,
            draws: Vec::new(),
            line_buf: None,
            line_vertex_count: 0,
            target_is_srgb: target_format.is_srgb(),
        }
    }

    fn upload_rgba_tex_bg(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> wgpu::BindGroup {
        let tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("qa_3d_imported_albedo"),
                size: wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        );
        let view = tex.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_imported_tex_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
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
        let vw = ((viewport_w.max(1) * SSAA_SCALE_NUM) / SSAA_SCALE_DEN).clamp(1, 3840);
        let vh = ((viewport_h.max(1) * SSAA_SCALE_NUM) / SSAA_SCALE_DEN).clamp(1, 2880);
        if self.vp_size != (vw, vh) {
            let t = Self::create_viewport_targets(device, vw, vh);
            self.gbuf_pos_view = t.gbuf_pos_view;
            self.gbuf_norm_view = t.gbuf_norm_view;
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
            );
            self.ssao_gbuf_bg = Self::create_ssao_gbuf_bg(
                device,
                &self.ssao_gbuf_bgl,
                &self.gbuf_pos_view,
                &self.gbuf_norm_view,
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

        if self.cached_revision != scene.revision {
            // Ensure 1×1 pure-white fallback texture has exact [255,255,255,255] texel
            self.default_white_tex_bg = Self::upload_rgba_tex_bg(
                device,
                queue,
                &self.tex_bind_group_layout,
                &self.albedo_sampler,
                1,
                1,
                &[255, 255, 255, 255],
            );

            // Upload imported GLB textures
            self.scene_tex_bgs.clear();
            for tex in &scene.textures {
                if tex.width > 0
                    && tex.height > 0
                    && tex.rgba.len() == (tex.width as usize) * (tex.height as usize) * 4
                {
                    self.scene_tex_bgs.push(Self::upload_rgba_tex_bg(
                        device,
                        queue,
                        &self.tex_bind_group_layout,
                        &self.albedo_sampler,
                        tex.width,
                        tex.height,
                        &tex.rgba,
                    ));
                } else {
                    self.scene_tex_bgs.push(Self::upload_rgba_tex_bg(
                        device,
                        queue,
                        &self.tex_bind_group_layout,
                        &self.albedo_sampler,
                        1,
                        1,
                        &[255, 255, 255, 255],
                    ));
                }
            }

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
                let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("qa_3d_ib"),
                    contents: bytemuck::cast_slice(&node.mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                self.meshes.insert(
                    node.id,
                    GpuMesh {
                        vb,
                        ib,
                        index_count: node.mesh.indices.len() as u32,
                    },
                );
            }
            self.cached_revision = scene.revision;
        }

        let mut obj_uniforms = Vec::with_capacity(scene.nodes.len().max(1));
        self.draws.clear();
        for node in &scene.nodes {
            if !node.visible || !self.meshes.contains_key(&node.id) {
                continue;
            }
            let model = node.transform.matrix();
            let normal_mat = model.inverse().transpose();
            let obj_index = obj_uniforms.len() as u32;
            let selected = if scene.selected_id == Some(node.id) { 1.0 } else { 0.0 };
            obj_uniforms.push(ObjectUniforms {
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
            });
            self.draws.push(PreparedDraw {
                node_id: node.id,
                obj_index,
                cast_shadow: node.cast_shadow,
                tex_slot: node.material.base_color_tex.map(|s| s as usize),
            });
        }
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
            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.frame_buf,
                &self.object_buf,
                &self.shadow_view,
                &self.shadow_sampler,
                &self.ssao_blur_view,
                &self.linear_clamp_sampler,
            );
            self.shadow_bind_group = Self::create_shadow_bind_group(
                device,
                &self.shadow_bind_group_layout,
                &self.frame_buf,
                &self.object_buf,
            );
        }
        queue.write_buffer(&self.object_buf, 0, bytemuck::cast_slice(&obj_uniforms));

        let view_proj = scene.camera.view_proj(viewport_aspect.max(0.1));
        let key_dir = scene
            .lights
            .first()
            .map(|l| Vec3::from_array(l.position_or_dir).normalize_or_zero())
            .filter(|v| v.length_squared() > 0.01)
            .unwrap_or_else(|| Vec3::new(-0.7, 0.6, 0.4).normalize());
        let shadow_eye = key_dir * 6.5;
        let light_view = Mat4::look_at_rh(shadow_eye, Vec3::new(0.0, 0.45, 0.0), Vec3::Y);
        let light_proj = Mat4::orthographic_rh(-3.2, 3.2, -2.6, 2.6, 0.2, 16.0);
        let light_view_proj = light_proj * light_view;

        let mut light_pos_dir = [[0.0f32; 4]; 4];
        let mut light_color_int = [[0.0f32; 4]; 4];
        let light_count = scene.lights.len().min(4);
        for (i, l) in scene.lights.iter().take(4).enumerate() {
            let kind_f = match l.kind {
                LightKind::Directional => 0.0,
                LightKind::Point => 1.0,
            };
            light_pos_dir[i] = [
                l.position_or_dir[0],
                l.position_or_dir[1],
                l.position_or_dir[2],
                kind_f,
            ];
            light_color_int[i] = [l.color[0], l.color[1], l.color[2], l.intensity];
        }
        let eye = scene.camera.eye();
        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            light_view_proj: light_view_proj.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, scene.shading.as_u32() as f32],
            sky_top: [
                scene.sky_top[0],
                scene.sky_top[1],
                scene.sky_top[2],
                scene.ambient_intensity,
            ],
            sky_horizon: [
                scene.sky_horizon[0],
                scene.sky_horizon[1],
                scene.sky_horizon[2],
                light_count as f32,
            ],
            render_flags: [
                if self.target_is_srgb { 1.0 } else { 0.0 },
                1.0 / (vw as f32),
                1.0 / (vh as f32),
                0.0,
            ],
            light_pos_dir,
            light_color_int,
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame_u));
        let fxaa_u = FxaaParams {
            target_is_srgb: if self.target_is_srgb { 1.0 } else { 0.0 },
            inv_w: 1.0 / (vw as f32),
            inv_h: 1.0 / (vh as f32),
            _pad: 0.0,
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

        // 1. Directional Sun Shadow Map Pass (2048×2048)
        {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("qa_3d_shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            spass.set_pipeline(&self.shadow_pipeline);
            spass.set_bind_group(0, &self.shadow_bind_group, &[]);
            for draw in &self.draws {
                if !draw.cast_shadow {
                    continue;
                }
                if let Some(m) = self.meshes.get(&draw.node_id) {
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
            gpass.set_pipeline(&self.gbuf_pipeline);
            gpass.set_bind_group(0, &self.shadow_bind_group, &[]);
            for draw in &self.draws {
                if let Some(m) = self.meshes.get(&draw.node_id) {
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
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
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

            rpass.set_pipeline(&self.main_pipeline);
            rpass.set_bind_group(0, &self.bind_group, &[]);
            for draw in &self.draws {
                if let Some(m) = self.meshes.get(&draw.node_id) {
                    let tex_bg = draw
                        .tex_slot
                        .and_then(|s| self.scene_tex_bgs.get(s))
                        .unwrap_or(&self.default_white_tex_bg);
                    rpass.set_bind_group(1, tex_bg, &[]);
                    rpass.set_vertex_buffer(0, m.vb.slice(..));
                    rpass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..m.index_count, 0, draw.obj_index..(draw.obj_index + 1));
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

        // 5. FXAA 3.11 + Soft Daylight Bloom + Vignette Composite onto target within clip_bounds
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
            cpass.set_pipeline(&self.fxaa_pipeline);
            cpass.set_bind_group(0, &self.fxaa_bind_group, &[]);
            cpass.draw(0..3, 0..1);
        }
    }
}

struct ViewportTargets {
    gbuf_pos_view: wgpu::TextureView,
    gbuf_norm_view: wgpu::TextureView,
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
        for node in &scene.nodes {
            if !node.visible {
                continue;
            }
            let model = node.transform.matrix();
            let col = if scene.selected_id == Some(node.id) {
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

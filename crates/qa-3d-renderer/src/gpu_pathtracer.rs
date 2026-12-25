//! WGPU Compute Shader Multi-Bounce BVH Path Tracer + GPU À-Trous Denoiser.
//!
//! Automatically runs on Intel/AMD integrated GPUs, discrete GPUs, and Apple Silicon via standard
//! Vulkan/DX12/Metal compute shaders. Uses chunked sample dispatch (2–4 spp per submit) to avoid
//! OS GPU TDR timeouts and support instant cooperative cancellation, falling back cleanly to the
//! multi-threaded CPU path tracer when only a software adapter is present.

use std::future::Future;
use std::pin::pin;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use qa_3d_core::pathtracer::{
    PathTraceOptions, PathTraceOutput, TraceScene, render_pathtrace, tonemap_linear_to_rgba8,
};
use qa_3d_core::{ExportBackground, LightKind, Scene3D};
use wgpu::util::DeviceExt;

const READBACK_TIMEOUT: Duration = Duration::from_secs(60);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuTri {
    pub v0_mat: [f32; 4],
    pub e1_u0: [f32; 4],
    pub e2_v0: [f32; 4],
    pub n0_u1: [f32; 4],
    pub n1_v1: [f32; 4],
    pub n2_u2: [f32; 4],
    pub gn_v2: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuBvhNode {
    pub min_first: [f32; 4],
    pub max_count: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuMaterial {
    pub base_color: [f32; 4],
    pub pbr: [f32; 4],
    pub emissive_shadow: [f32; 4],
    pub surface: [f32; 4],
    pub uv_xform: [f32; 4],
    pub sheen_tint: [f32; 4],
    pub tex_maps: [f32; 4],   // .x = normal, .y = mr, .z = occlusion, .w = emissive (-1 if absent)
    pub tex_scales: [f32; 4], // .x = normal_scale, .y = occlusion_strength
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuTexDesc {
    pub offset: u32,
    pub width: u32,
    pub height: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuLight {
    pub pos_dir_kind: [f32; 4],
    pub color_int: [f32; 4],
    pub flags: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct TraceParams {
    pub dims: [u32; 4],
    pub batch: [u32; 4],
    pub counts: [u32; 4],
    pub cam_eye: [f32; 4],
    pub cam_fwd: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
    pub sky_top: [f32; 4],
    pub sky_hor: [f32; 4],
    pub rect_pos: [f32; 4],
    pub rect_norm: [f32; 4],
    pub rect_col: [f32; 4],
    pub env_info: [f32; 4], // .x = tex_pixels offset (-1 if none), .y = w, .z = h, .w = yaw_rad
    pub env_cdf: [f32; 4],  // .x = cdf offset (-1 if none), .y = cdf_w, .z = cdf_h, .w = total_weight
    pub lights: [GpuLight; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct DenoiseParams {
    pub width: u32,
    pub height: u32,
    pub step: i32,
    pub pass_idx: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuGuideAov {
    pub albedo_depth: [f32; 4],
    pub normal_hits: [f32; 4],
}

pub(crate) struct PackedGpuScene {
    pub tris: Vec<GpuTri>,
    pub nodes: Vec<GpuBvhNode>,
    pub mats: Vec<GpuMaterial>,
    pub tex_descs: Vec<GpuTexDesc>,
    pub tex_pixels: Vec<u32>,
    pub node_count: u32,
    pub env_info: [f32; 4],
    pub env_cdf: [f32; 4],
}

pub(crate) fn pack_trace_scene_with_env(
    trace_scene: &TraceScene,
    env: Option<&qa_3d_core::Environment>,
    env_yaw_deg: f32,
) -> PackedGpuScene {
    let ordered_tris = trace_scene.ordered_tris();
    let mut tris: Vec<GpuTri> = ordered_tris
        .iter()
        .map(|tr| GpuTri {
            v0_mat: [tr.v0.x, tr.v0.y, tr.v0.z, f32::from_bits(tr.mat_idx)],
            e1_u0: [tr.e1.x, tr.e1.y, tr.e1.z, tr.uv0.x],
            e2_v0: [tr.e2.x, tr.e2.y, tr.e2.z, tr.uv0.y],
            n0_u1: [tr.n0.x, tr.n0.y, tr.n0.z, tr.uv1.x],
            n1_v1: [tr.n1.x, tr.n1.y, tr.n1.z, tr.uv1.y],
            n2_u2: [tr.n2.x, tr.n2.y, tr.n2.z, tr.uv2.x],
            gn_v2: [tr.geom_n.x, tr.geom_n.y, tr.geom_n.z, tr.uv2.y],
        })
        .collect();
    if tris.is_empty() {
        tris.push(GpuTri::zeroed());
    }

    let mut nodes: Vec<GpuBvhNode> = trace_scene
        .nodes
        .iter()
        .map(|n| GpuBvhNode {
            min_first: [n.min.x, n.min.y, n.min.z, f32::from_bits(n.first)],
            max_count: [n.max.x, n.max.y, n.max.z, f32::from_bits(n.count)],
        })
        .collect();
    let node_count = trace_scene.nodes.len() as u32;
    if nodes.is_empty() {
        nodes.push(GpuBvhNode::zeroed());
    }

    let mut mats: Vec<GpuMaterial> = trace_scene
        .materials
        .iter()
        .zip(trace_scene.cast_shadows.iter())
        .map(|(m, &cs)| {
            let (sn, cs_rot) = m.uv_rotation_deg.to_radians().sin_cos();
            GpuMaterial {
                base_color: m.base_color,
                pbr: [m.metallic, m.roughness, m.tex.id() as f32, m.uv_scale],
                emissive_shadow: [
                    m.emissive[0],
                    m.emissive[1],
                    m.emissive[2],
                    if cs { 1.0 } else { 0.0 },
                ],
                surface: [
                    m.transmission,
                    m.ior,
                    m.sheen,
                    m.base_color_tex.map(|i| i as f32).unwrap_or(-1.0),
                ],
                uv_xform: [m.uv_offset[0], m.uv_offset[1], cs_rot, sn],
                sheen_tint: [m.sheen_tint[0], m.sheen_tint[1], m.sheen_tint[2], 0.0],
                tex_maps: [
                    m.normal_tex.map(|i| i as f32).unwrap_or(-1.0),
                    m.metallic_roughness_tex.map(|i| i as f32).unwrap_or(-1.0),
                    m.occlusion_tex.map(|i| i as f32).unwrap_or(-1.0),
                    m.emissive_tex.map(|i| i as f32).unwrap_or(-1.0),
                ],
                tex_scales: [m.normal_scale, m.occlusion_strength.clamp(0.0, 1.0), 0.0, 0.0],
            }
        })
        .collect();
    if mats.is_empty() {
        mats.push(GpuMaterial::zeroed());
    }

    let mut tex_descs = Vec::with_capacity(trace_scene.textures.len().max(1));
    let mut tex_pixels: Vec<u32> = Vec::new();
    for tex in &trace_scene.textures {
        let offset = tex_pixels.len() as u32;
        tex_descs.push(GpuTexDesc {
            offset,
            width: tex.width,
            height: tex.height,
            _pad: 0,
        });
        tex_pixels.reserve((tex.width as usize) * (tex.height as usize));
        for px in tex.rgba.chunks_exact(4) {
            tex_pixels.push(u32::from_le_bytes([px[0], px[1], px[2], px[3]]));
        }
    }
    let (env_info, env_cdf) = if let Some(e) = env {
        let (ew, eh, rgbe) = e.pack_rgbe_u32(512);
        let ei = if ew > 0 && eh > 0 && !rgbe.is_empty() {
            let offset = tex_pixels.len() as f32;
            tex_pixels.extend_from_slice(&rgbe);
            [offset, ew as f32, eh as f32, env_yaw_deg.to_radians()]
        } else {
            [-1.0, 0.0, 0.0, 0.0]
        };
        let cdf = e.build_cdf(128);
        let ec = if cdf.total_weight > 1e-6 && !cdf.row_cdf.is_empty() && !cdf.col_cdf.is_empty() {
            let offset = tex_pixels.len() as f32;
            for &v in &cdf.row_cdf {
                tex_pixels.push(v.to_bits());
            }
            for &v in &cdf.col_cdf {
                tex_pixels.push(v.to_bits());
            }
            [offset, cdf.width as f32, cdf.height as f32, cdf.total_weight]
        } else {
            [-1.0, 0.0, 0.0, 0.0]
        };
        (ei, ec)
    } else {
        ([-1.0, 0.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0])
    };
    if tex_descs.is_empty() {
        tex_descs.push(GpuTexDesc::zeroed());
    }
    if tex_pixels.is_empty() {
        tex_pixels.push(0xFFFF_FFFF);
    }

    PackedGpuScene {
        tris,
        nodes,
        mats,
        tex_descs,
        tex_pixels,
        node_count,
        env_info,
        env_cdf,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_trace_params(
    scene: &Scene3D,
    width: u32,
    height: u32,
    aspect: f32,
    total_samples: u32,
    max_bounces: u32,
    sample_offset: u32,
    sample_count: u32,
    seed: u32,
    transparent_bg: bool,
    progressive_avg: bool,
    node_count: u32,
) -> TraceParams {
    let cam = scene.camera;
    let eye = cam.eye();
    let target = Vec3::from_array(cam.target);
    let forward = (target - eye).normalize_or_zero();
    let world_up = if cam.pitch_deg == 90.0 {
        -Vec3::Z
    } else if cam.pitch_deg == -90.0 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(world_up).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();
    let half_h = if cam.orthographic {
        (cam.distance * 0.42).max(0.2)
    } else {
        (cam.fov_y_deg.to_radians() * 0.5).tan()
    };
    let half_w = half_h * aspect.max(0.1);
    let lens_radius = if !cam.orthographic && cam.f_stop >= 1.4 {
        let focal_m = cam.focal_length_mm.clamp(12.0, 200.0) * 0.001;
        0.5 * focal_m / cam.f_stop.clamp(1.4, 22.0)
    } else {
        0.0
    };
    let focus_dist = cam.focus_distance.max(0.05);

    let mut lights = [GpuLight::zeroed(); 8];
    let light_count = scene.lights.len().min(8);
    for (i, l) in scene.lights.iter().take(8).enumerate() {
        lights[i] = GpuLight {
            pos_dir_kind: [
                l.position_or_dir[0],
                l.position_or_dir[1],
                l.position_or_dir[2],
                match l.kind {
                    LightKind::Directional => 0.0,
                    LightKind::Point => 1.0,
                },
            ],
            color_int: [l.color[0], l.color[1], l.color[2], l.intensity],
            flags: [if l.cast_shadows { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        };
    }

    let (has_rect, rect_shadows, rect_pos, rect_norm, rect_col) = match scene.rect_light {
        Some(r) if r.radiance > 0.0 => {
            let center = Vec3::from_array(r.position);
            let tgt = Vec3::from_array(r.target);
            let pnorm = (tgt - center).try_normalize().unwrap_or(-Vec3::Y);
            (
                1u32,
                u32::from(r.shadows),
                [center.x, center.y, center.z, r.size[0]],
                [pnorm.x, pnorm.y, pnorm.z, r.size[1]],
                [r.color[0], r.color[1], r.color[2], r.radiance],
            )
        }
        _ => (0, 0, [0.0; 4], [0.0; 4], [0.0; 4]),
    };

    let sun_half_rad = (scene.sun_diameter_deg.clamp(0.0, 12.0).to_radians() * 0.5).tan();
    let mode_flags = u32::from(transparent_bg)
        | (u32::from(cam.orthographic) << 1)
        | (u32::from(progressive_avg) << 2);

    TraceParams {
        dims: [width, height, total_samples, max_bounces],
        batch: [sample_offset, sample_count, seed, mode_flags],
        counts: [node_count, light_count as u32, has_rect, rect_shadows],
        cam_eye: [eye.x, eye.y, eye.z, lens_radius],
        cam_fwd: [forward.x, forward.y, forward.z, focus_dist],
        cam_right: [right.x, right.y, right.z, half_w],
        cam_up: [up.x, up.y, up.z, half_h],
        sky_top: [
            scene.sky_top[0],
            scene.sky_top[1],
            scene.sky_top[2],
            scene.ambient_intensity,
        ],
        sky_hor: [
            scene.sky_horizon[0],
            scene.sky_horizon[1],
            scene.sky_horizon[2],
            sun_half_rad,
        ],
        rect_pos,
        rect_norm,
        rect_col,
        env_info: [-1.0, 0.0, 0.0, 0.0],
        env_cdf: [-1.0, 0.0, 0.0, 0.0],
        lights,
    }
}

pub(crate) struct ComputePipelines {
    pub trace_pipeline: wgpu::ComputePipeline,
    pub trace_bgl0: wgpu::BindGroupLayout,
    pub trace_bgl1: wgpu::BindGroupLayout,
    pub denoise_pipeline: wgpu::ComputePipeline,
    pub denoise_bgl0: wgpu::BindGroupLayout,
}

impl ComputePipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let trace_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qa_3d_pathtrace_compute"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace.wgsl").into()),
        });
        let denoise_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qa_3d_pathtrace_denoise"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace_denoise.wgsl").into()),
        });

        let ro_storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let rw_storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: false },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniform_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };

        let trace_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_pt_bgl0"),
            entries: &[
                uniform_entry(0),
                ro_storage(1),
                ro_storage(2),
                ro_storage(3),
                ro_storage(4),
                ro_storage(5),
            ],
        });
        let trace_bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_pt_bgl1"),
            entries: &[rw_storage(0), rw_storage(1)],
        });
        let trace_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_pt_layout"),
            bind_group_layouts: &[&trace_bgl0, &trace_bgl1],
            push_constant_ranges: &[],
        });
        let trace_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("qa_3d_pt_pipeline"),
            layout: Some(&trace_layout),
            module: &trace_shader,
            entry_point: Some("cs_trace"),
            compilation_options: Default::default(),
            cache: None,
        });

        let denoise_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_pt_denoise_bgl0"),
            entries: &[uniform_entry(0), ro_storage(1), ro_storage(2), rw_storage(3)],
        });
        let denoise_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_pt_denoise_layout"),
            bind_group_layouts: &[&denoise_bgl0],
            push_constant_ranges: &[],
        });
        let denoise_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("qa_3d_pt_denoise_pipeline"),
            layout: Some(&denoise_layout),
            module: &denoise_shader,
            entry_point: Some("cs_denoise"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            trace_pipeline,
            trace_bgl0,
            trace_bgl1,
            denoise_pipeline,
            denoise_bgl0,
        }
    }
}

struct ThreadWaker(Thread);
impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on_simple<F: Future>(fut: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::park(),
        }
    }
}

struct ComputeContext {
    _instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    is_hardware_gpu: bool,
    trace_pipeline: wgpu::ComputePipeline,
    trace_bgl0: wgpu::BindGroupLayout,
    trace_bgl1: wgpu::BindGroupLayout,
    denoise_pipeline: wgpu::ComputePipeline,
    denoise_bgl0: wgpu::BindGroupLayout,
}

impl ComputeContext {
    fn create() -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = block_on_simple(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|_| {
            block_on_simple(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            }))
        })
        .map_err(|e| anyhow!("未找到可用的 WGPU 计算适配器：{e}"))?;

        let info = adapter.get_info();
        let is_hardware_gpu = matches!(
            info.device_type,
            wgpu::DeviceType::DiscreteGpu
                | wgpu::DeviceType::IntegratedGpu
                | wgpu::DeviceType::VirtualGpu
        );
        let adapter_name = info.name.clone();

        let limits = wgpu::Limits::default().using_resolution(adapter.limits());
        let (device, queue) = block_on_simple(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("qa_3d_compute_pathtracer_device"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))
        .context("创建 WGPU 计算路径追踪设备失败")?;

        let pipelines = ComputePipelines::new(&device);
        Ok(Self {
            _instance: instance,
            device,
            queue,
            adapter_name,
            is_hardware_gpu,
            trace_pipeline: pipelines.trace_pipeline,
            trace_bgl0: pipelines.trace_bgl0,
            trace_bgl1: pipelines.trace_bgl1,
            denoise_pipeline: pipelines.denoise_pipeline,
            denoise_bgl0: pipelines.denoise_bgl0,
        })
    }
}

static COMPUTE_CTX: OnceLock<Result<Mutex<ComputeContext>, String>> = OnceLock::new();

fn compute_ctx() -> Result<&'static Mutex<ComputeContext>> {
    match COMPUTE_CTX.get_or_init(|| ComputeContext::create().map(Mutex::new).map_err(|e| format!("{e:#}"))) {
        Ok(ctx) => Ok(ctx),
        Err(msg) => bail!("{msg}"),
    }
}

/// Report describing which backend executed the offline path trace.
#[derive(Debug, Clone)]
pub struct PathTraceExecution {
    pub output: PathTraceOutput,
    pub engine: &'static str,
    pub device_name: String,
}

/// Prefer WGPU Compute path tracing on hardware GPUs (integrated Intel/AMD/Apple or discrete GPUs),
/// automatically falling back to the multi-threaded CPU path tracer when only a software adapter is available.
pub fn render_scene_pathtraced_gpu_or_cpu(
    scene: &Scene3D,
    opts: PathTraceOptions,
    cancel: Option<&AtomicBool>,
) -> Result<PathTraceExecution> {
    if let Ok(lock) = compute_ctx() {
        let has_hw_gpu = lock.lock().map(|c| c.is_hardware_gpu).unwrap_or(false);
        if has_hw_gpu {
            match render_scene_pathtraced_gpu(scene, opts, cancel) {
                Ok(exec) => return Ok(exec),
                Err(err) => {
                    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                        return Err(err);
                    }
                    // Graceful fallback to CPU if GPU allocation or compute fails unexpectedly.
                }
            }
        }
    }
    let output = render_pathtrace(scene, opts, cancel)?;
    Ok(PathTraceExecution {
        output,
        engine: "cpu_pathtracer_v1",
        device_name: "CPU (Multi-Threaded)".into(),
    })
}

/// Explicitly run the WGPU Compute shader path tracer + GPU À-Trous denoiser (works on hardware GPUs
/// as well as Vulkan software adapters for deterministic testing).
pub fn render_scene_pathtraced_gpu(
    scene: &Scene3D,
    opts: PathTraceOptions,
    cancel: Option<&AtomicBool>,
) -> Result<PathTraceExecution> {
    let t_total = Instant::now();
    ensure!(
        (64..=3840).contains(&opts.width) && (64..=2160).contains(&opts.height),
        "路径追踪分辨率需在 64×64 到 3840×2160 之间"
    );
    ensure!((1..=256).contains(&opts.samples), "采样数需在 1 到 256 之间");
    ensure!((1..=12).contains(&opts.max_bounces), "反弹次数需在 1 到 12 之间");
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        bail!("离线路径追踪已取消");
    }

    let t_bvh = Instant::now();
    let eval_scene = scene.export_geometry()?;
    let trace_scene = TraceScene::build(&eval_scene);
    let packed = pack_trace_scene_with_env(
        &trace_scene,
        eval_scene.environment.as_deref(),
        eval_scene.environment_yaw,
    );
    let bvh_build_ms = t_bvh.elapsed().as_secs_f64() * 1000.0;

    let w = opts.width;
    let h = opts.height;
    let mut base_params = build_trace_params(
        &eval_scene,
        w,
        h,
        w as f32 / h as f32,
        opts.samples,
        opts.max_bounces,
        0,
        1,
        opts.seed as u32,
        opts.background == ExportBackground::Transparent,
        false,
        packed.node_count,
    );
    base_params.env_info = packed.env_info;
    base_params.env_cdf = packed.env_cdf;

    let ctx = compute_ctx()?
        .lock()
        .map_err(|_| anyhow!("WGPU 计算设备锁已损坏"))?;
    let device = &ctx.device;
    let queue = &ctx.queue;
    let adapter_name = ctx.adapter_name.clone();

    let npix = (w as usize) * (h as usize);
    let hdr_bytes = (npix * std::mem::size_of::<[f32; 4]>()) as u64;
    let guide_bytes = (npix * std::mem::size_of::<GpuGuideAov>()) as u64;

    let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("qa_3d_pt_params"),
        contents: bytemuck::bytes_of(&base_params),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let tri_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("qa_3d_pt_tris"),
        contents: bytemuck::cast_slice(&packed.tris),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let node_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("qa_3d_pt_nodes"),
        contents: bytemuck::cast_slice(&packed.nodes),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let mat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("qa_3d_pt_mats"),
        contents: bytemuck::cast_slice(&packed.mats),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let tex_desc_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("qa_3d_pt_tex_descs"),
        contents: bytemuck::cast_slice(&packed.tex_descs),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let tex_pix_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("qa_3d_pt_tex_pixels"),
        contents: bytemuck::cast_slice(&packed.tex_pixels),
        usage: wgpu::BufferUsages::STORAGE,
    });

    let accum_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("qa_3d_pt_accum"),
        size: hdr_bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let guide_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("qa_3d_pt_guides"),
        size: guide_bytes,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });

    let bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("qa_3d_pt_bg0"),
        layout: &ctx.trace_bgl0,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: params_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: tri_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: node_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: mat_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: tex_desc_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: tex_pix_buf.as_entire_binding() },
        ],
    });
    let bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("qa_3d_pt_bg1"),
        layout: &ctx.trace_bgl1,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: accum_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: guide_buf.as_entire_binding() },
        ],
    });

    let wg_x = w.div_ceil(8);
    let wg_y = h.div_ceil(8);
    // Chunk samples per submit (keeps each GPU kick well under Windows 2s WDDM TDR even on integrated GPUs)
    let chunk_size = if npix >= 1920 * 1080 { 2u32 } else { 4u32 };

    let t_trace = Instant::now();
    let mut done_samples = 0u32;
    while done_samples < opts.samples {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            bail!("离线路径追踪已取消");
        }
        let batch_n = (opts.samples - done_samples).min(chunk_size);
        base_params.batch[0] = done_samples;
        base_params.batch[1] = batch_n;
        queue.write_buffer(&params_buf, 0, bytemuck::bytes_of(&base_params));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("qa_3d_pt_trace_enc"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("qa_3d_pt_trace_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&ctx.trace_pipeline);
            pass.set_bind_group(0, &bg0, &[]);
            pass.set_bind_group(1, &bg1, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }
        let sub_idx = queue.submit(Some(encoder.finish()));
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: Some(sub_idx),
            timeout: Some(READBACK_TIMEOUT),
        });
        done_samples += batch_n;
    }
    let trace_ms = t_trace.elapsed().as_secs_f64() * 1000.0;

    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        bail!("离线路径追踪已取消");
    }

    // Optional GPU 3-pass À-Trous edge-preserving wavelet denoiser
    let t_denoise = Instant::now();
    let final_src_buf;
    let scratch_buf = if opts.denoise {
        let scratch = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qa_3d_pt_denoise_scratch"),
            size: hdr_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let dparam_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("qa_3d_pt_denoise_params"),
            contents: bytemuck::bytes_of(&DenoiseParams {
                width: w,
                height: h,
                step: 1,
                pass_idx: 0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bg_a_to_b = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_pt_denoise_ab"),
            layout: &ctx.denoise_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: dparam_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: accum_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: guide_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: scratch.as_entire_binding() },
            ],
        });
        let bg_b_to_a = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("qa_3d_pt_denoise_ba"),
            layout: &ctx.denoise_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: dparam_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: scratch.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: guide_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: accum_buf.as_entire_binding() },
            ],
        });
        for pass_idx in 0..3u32 {
            let dp = DenoiseParams {
                width: w,
                height: h,
                step: 1i32 << pass_idx,
                pass_idx,
            };
            queue.write_buffer(&dparam_buf, 0, bytemuck::bytes_of(&dp));
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("qa_3d_pt_denoise_enc"),
            });
            {
                let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("qa_3d_pt_denoise_pass"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(&ctx.denoise_pipeline);
                cpass.set_bind_group(0, if pass_idx % 2 == 0 { &bg_a_to_b } else { &bg_b_to_a }, &[]);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
            let sub_idx = queue.submit(Some(enc.finish()));
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: Some(sub_idx),
                timeout: Some(READBACK_TIMEOUT),
            });
        }
        // Pass 0: accum -> scratch, Pass 1: scratch -> accum, Pass 2: accum -> scratch
        final_src_buf = Some(scratch);
        true
    } else {
        final_src_buf = None;
        false
    };
    let denoise_ms = if scratch_buf {
        t_denoise.elapsed().as_secs_f64() * 1000.0
    } else {
        0.0
    };

    // Readback final linear HDR buffer from GPU
    let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("qa_3d_pt_readback"),
        size: hdr_bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut copy_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("qa_3d_pt_copy_enc"),
    });
    let src_ref = final_src_buf.as_ref().unwrap_or(&accum_buf);
    copy_enc.copy_buffer_to_buffer(src_ref, 0, &readback_buf, 0, hdr_bytes);
    let copy_sub = queue.submit(Some(copy_enc.finish()));

    let slice = readback_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: Some(copy_sub),
        timeout: Some(READBACK_TIMEOUT),
    });
    rx.recv_timeout(READBACK_TIMEOUT)
        .context("GPU 路径追踪回读超时")?
        .context("GPU 路径追踪缓冲区映射失败")?;

    let mapped = slice.get_mapped_range();
    let linear_hdr: Vec<[f32; 4]> = bytemuck::cast_slice(&mapped).to_vec();
    drop(mapped);
    readback_buf.unmap();

    let display_rgba = tonemap_linear_to_rgba8(&linear_hdr, eval_scene.exposure_ev, eval_scene.tone_mapping);
    // Estimate rays traced (primary + average bounce + shadow rays)
    let rays_traced = (npix as u64) * (opts.samples as u64) * (opts.max_bounces as u64 + 2);

    Ok(PathTraceExecution {
        output: PathTraceOutput {
            width: w,
            height: h,
            samples: opts.samples,
            max_bounces: opts.max_bounces,
            seed: opts.seed,
            denoised: opts.denoise,
            triangles: trace_scene.tris.len(),
            rays_traced,
            linear_hdr,
            display_rgba,
            bvh_build_ms,
            trace_ms,
            denoise_ms,
            total_ms: t_total.elapsed().as_secs_f64() * 1000.0,
        },
        engine: "wgpu_compute_pathtracer_v1",
        device_name: adapter_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::{Edit, LightingPreset, PrimitiveKind, ProceduralTex};

    #[test]
    fn gpu_compute_pathtracer_is_deterministic_denoises_and_cancels() {
        let mut s = Scene3D::new("gpu_pt_test");
        s.apply_lighting_preset(LightingPreset::Daylight);
        for cmd in [
            Edit::Add { kind: PrimitiveKind::Plane, position: Some([0.0, 0.0, 0.0]) },
            Edit::SetTexture { texture: ProceduralTex::Plaster },
            Edit::AddLathe { profile: None, segments: Some(24), position: Some([0.0, 0.0, 0.0]) },
            Edit::SetTexture { texture: ProceduralTex::Marble },
            Edit::Add { kind: PrimitiveKind::Sphere, position: Some([0.4, 0.5, 0.0]) },
            Edit::UpdateMaterial {
                uv_scale: None, uv_offset: None, uv_rotation_deg: None,
                transmission: Some(0.85), ior: Some(1.5), anisotropy: None,
                anisotropy_rotation_deg: None, sheen: None, sheen_tint: None,
                emissive: Some([2.0, 1.5, 0.8]),
            },
        ] {
            cmd.apply_to_draft(&mut s, false).unwrap();
        }
        let opts = PathTraceOptions {
            width: 128,
            height: 96,
            samples: 4,
            max_bounces: 4,
            seed: 42,
            denoise: true,
            background: ExportBackground::Sky,
        };
        let a = render_scene_pathtraced_gpu(&s, opts, None).unwrap();
        let b = render_scene_pathtraced_gpu(&s, opts, None).unwrap();
        assert_eq!(a.engine, "wgpu_compute_pathtracer_v1");
        assert_eq!(a.output.display_rgba, b.output.display_rgba, "fixed seed GPU path trace must be deterministic");
        assert_eq!(a.output.display_rgba.len(), 128 * 96 * 4);
        assert!(a.output.display_rgba.chunks_exact(4).any(|p| p[0] > 40 && p[1] > 40));

        // Pre-tripped cancellation aborts immediately
        let cancel = AtomicBool::new(true);
        let err = render_scene_pathtraced_gpu(&s, opts, Some(&cancel)).unwrap_err();
        assert!(err.to_string().contains("取消"));
    }

    #[test]
    fn gpu_pathtracer_matches_cpu_on_workstation_scene() {
        let scene = qa_3d_core::workstation_lab_scene();
        let dump_dir = std::env::var("QA_3D_DUMP_PT_DIR").ok();
        let (w, h, samples) = if dump_dir.is_some() {
            (640, 360, 24)
        } else {
            (192, 108, 8)
        };
        let opts = PathTraceOptions {
            width: w,
            height: h,
            samples,
            max_bounces: 5,
            seed: 42,
            denoise: true,
            background: ExportBackground::Sky,
        };
        let gpu_auto = render_scene_pathtraced_gpu_or_cpu(&scene, opts, None).unwrap();
        let gpu = render_scene_pathtraced_gpu(&scene, opts, None).unwrap();
        let cpu = render_pathtrace(&scene, opts, None).unwrap();

        let mean_rgb = |rgba: &[u8]| -> [f64; 3] {
            let mut sum = [0.0f64; 3];
            let n = (rgba.len() / 4).max(1) as f64;
            for px in rgba.chunks_exact(4) {
                sum[0] += px[0] as f64;
                sum[1] += px[1] as f64;
                sum[2] += px[2] as f64;
            }
            [sum[0] / n, sum[1] / n, sum[2] / n]
        };
        let mg = mean_rgb(&gpu.output.display_rgba);
        let mc = mean_rgb(&cpu.display_rgba);
        let max_ch_diff = (mg[0] - mc[0])
            .abs()
            .max((mg[1] - mc[1]).abs())
            .max((mg[2] - mc[2]).abs());

        eprintln!(
            "[GPU-PT] auto_engine={} device={:?} | GPU({}x{} {}spp): total={:.1}ms (bvh={:.1} trace={:.1} denoise={:.1}) | CPU: total={:.1}ms (trace={:.1} denoise={:.1}) | mean_gpu=({:.1},{:.1},{:.1}) mean_cpu=({:.1},{:.1},{:.1}) diff={:.1}",
            gpu_auto.engine,
            gpu_auto.device_name,
            w,
            h,
            samples,
            gpu.output.total_ms,
            gpu.output.bvh_build_ms,
            gpu.output.trace_ms,
            gpu.output.denoise_ms,
            cpu.total_ms,
            cpu.trace_ms,
            cpu.denoise_ms,
            mg[0],
            mg[1],
            mg[2],
            mc[0],
            mc[1],
            mc[2],
            max_ch_diff,
        );

        assert!(
            max_ch_diff < 24.0,
            "GPU and CPU path tracer mean RGB diverged too much: gpu={mg:?}, cpu={mc:?}"
        );

        if let Some(dir) = dump_dir {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            gpu.output.write_png(&dir.join("workstation_gpu_pt.png")).unwrap();
            cpu.write_png(&dir.join("workstation_cpu_pt.png")).unwrap();
        }
    }
}

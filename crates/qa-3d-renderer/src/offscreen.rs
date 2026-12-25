//! Headless / offscreen WGPU renderer producing tight RGBA8888 pixel buffers (for `--headless`
//! verification, software-mode fallback, and PNG export without opening any OS window).

use std::future::Future;
use std::pin::pin;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use qa_3d_core::{ExportBackground, Scene3D};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportRenderOptions {
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub background: ExportBackground,
}

impl Default for ExportRenderOptions {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            samples: crate::EXPORT_SAMPLES,
            background: ExportBackground::Sky,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportRenderReport {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub degraded_reason: Option<String>,
    pub prepare_ms: f64,
    pub render_ms: f64,
    pub readback_ms: f64,
    pub total_ms: f64,
}

use crate::pipeline::Studio3DPipeline;

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const READBACK_TIMEOUT: Duration = Duration::from_secs(60);

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Minimal zero-dependency single-thread `block_on` for synchronous WGPU adapter/device init.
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

struct SharedOffscreenDevice {
    _instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn create_offscreen_device() -> Result<SharedOffscreenDevice> {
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
    .map_err(|e| anyhow!("未找到可用的 WGPU 渲染适配器：{e}"))?;

    let (device, queue) = block_on_simple(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("qa_3d_offscreen_device"),
        required_features: wgpu::Features::empty(),
        // Match Iced's two-group device while allowing compute path tracing (7 storage buffers).
        required_limits: wgpu::Limits {
            max_bind_groups: 2,
            max_storage_buffers_per_shader_stage: 8
                .min(adapter.limits().max_storage_buffers_per_shader_stage),
            ..wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits())
        },
        ..Default::default()
    }))
    .context("创建 WGPU 离屏设备失败")?;

    Ok(SharedOffscreenDevice {
        _instance: instance,
        device,
        queue,
    })
}

/// Share one WGPU instance/device/queue across all offscreen renderers in this process.
/// Creating and dropping multiple DX12/Vulkan instances/devices concurrently across threads
/// races Windows driver handles (`STATUS_INVALID_HANDLE`) and stalls GPU readback fences,
/// while each `Offscreen3DRenderer` still owns an isolated `Studio3DPipeline`.
fn shared_offscreen_device() -> Result<(wgpu::Device, wgpu::Queue)> {
    static DEVICE: OnceLock<Result<SharedOffscreenDevice, String>> = OnceLock::new();
    let shared = DEVICE.get_or_init(|| create_offscreen_device().map_err(|e| format!("{e:#}")));
    match shared {
        Ok(d) => Ok((d.device.clone(), d.queue.clone())),
        Err(msg) => Err(anyhow!("{msg}")),
    }
}

pub struct Offscreen3DRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: Studio3DPipeline,
}

impl Offscreen3DRenderer {
    pub fn new() -> Result<Self> {
        let (device, queue) = shared_offscreen_device()?;
        let pipeline = Studio3DPipeline::new(&device, OFFSCREEN_FORMAT);
        Ok(Self {
            device,
            queue,
            pipeline,
        })
    }

    pub fn render_rgba(&mut self, scene: &Scene3D, width: u32, height: u32) -> Result<Vec<u8>> {
        self.render_samples(scene, width, height, 1)
    }

    /// Independent frames: never blend across export calls or software previews.
    pub fn render_samples(
        &mut self, scene: &Scene3D, width: u32, height: u32, samples: u32,
    ) -> Result<Vec<u8>> {
        self.render_frame(scene, width, height, samples, None)
    }

    /// Render a camera trajectory with the native viewport's temporal resolve.
    /// Change content_key whenever anything other than camera pose changes.
    pub fn render_interactive(
        &mut self, scene: &Scene3D, width: u32, height: u32, content_key: u64,
    ) -> Result<Vec<u8>> {
        self.render_frame(scene, width, height, 1, Some(content_key))
    }

    /// Configurable high-resolution export with cooperative cancellation, hardware texture limit
    /// fallback, transparent background support, and stage timing breakdown.
    pub fn render_export(
        &mut self,
        scene: &Scene3D,
        opts: ExportRenderOptions,
        cancel: Option<&AtomicBool>,
    ) -> Result<ExportRenderReport> {
        let t_total = Instant::now();
        let max_dim = self.device.limits().max_texture_dimension_2d.min(3840);
        let req_w = opts.width.clamp(64, 3840);
        let req_h = opts.height.clamp(64, 2160);
        let mut degraded_reason = None;
        let (w, h) = if req_w > max_dim || req_h > max_dim {
            let scale = (max_dim as f32 / req_w as f32).min(max_dim as f32 / req_h as f32);
            let sw = ((req_w as f32 * scale).floor() as u32).max(64);
            let sh = ((req_h as f32 * scale).floor() as u32).max(64);
            degraded_reason = Some(format!(
                "GPU 最大纹理边长 {max_dim}，已自动由 {req_w}×{req_h} 等比降级至 {sw}×{sh}"
            ));
            (sw, sh)
        } else {
            (req_w, req_h)
        };
        let samples = opts.samples.clamp(1, 64);
        let mut render_scene = scene.clone();
        render_scene.transparent_background = opts.background == ExportBackground::Transparent;
        let (rgba, prepare_ms, render_ms, readback_ms) =
            self.render_frame_timed(&render_scene, w, h, samples, None, cancel)?;
        Ok(ExportRenderReport {
            rgba,
            width: w,
            height: h,
            samples,
            degraded_reason,
            prepare_ms,
            render_ms,
            readback_ms,
            total_ms: t_total.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn render_frame(
        &mut self, scene: &Scene3D, width: u32, height: u32, samples: u32, motion: Option<u64>,
    ) -> Result<Vec<u8>> {
        let (rgba, _, _, _) = self.render_frame_timed(scene, width, height, samples, motion, None)?;
        Ok(rgba)
    }

    fn render_frame_timed(
        &mut self,
        scene: &Scene3D,
        width: u32,
        height: u32,
        samples: u32,
        motion: Option<u64>,
        cancel: Option<&AtomicBool>,
    ) -> Result<(Vec<u8>, f64, f64, f64)> {
        let samples = samples.clamp(1, 64);
        self.pipeline.reset_samples();
        let w = width.clamp(64, 3840);
        let h = height.clamp(64, 2160);
        let t_prep = Instant::now();
        let color_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("qa_3d_offscreen_color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());
        let prepare_ms = t_prep.elapsed().as_secs_f64() * 1000.0;

        let t_render = Instant::now();
        let aspect = w as f32 / h as f32;
        let is_pt = scene.shading == qa_3d_core::ShadingMode::PathTraced
            && self.pipeline.has_viewport_pathtracer();
        let mut encoder = if is_pt {
            let pt_target = if motion.is_some() { 0 } else { samples.max(4) };
            loop {
                if cancel.is_some_and(|f| f.load(Ordering::Acquire)) {
                    bail!("出图已取消");
                }
                let done = self
                    .pipeline
                    .prepare_preview(&self.device, &self.queue, scene, (w, h), aspect, 0, pt_target);
                let mut enc = self
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("qa_3d_offscreen_pt_encoder"),
                    });
                self.pipeline.render(&mut enc, &color_view, 0, 0, w, h);
                if pt_target == 0 || done >= pt_target {
                    break enc;
                }
                self.queue.submit(Some(enc.finish()));
            }
        } else {
            let limit = if samples == 1 { 0 } else { samples };
            // A submit separates uniform writes. A single combined command buffer
            // would make every pass see the last jitter. Only read back the final image.
            for _ in 1..samples {
                if cancel.is_some_and(|f| f.load(Ordering::Acquire)) {
                    bail!("出图已取消");
                }
                self.pipeline
                    .prepare_sample(&self.device, &self.queue, scene, w, h, aspect, 0, limit);
                let mut encoder = self.device.create_command_encoder(&Default::default());
                self.pipeline.render_scene(&mut encoder);
                self.pipeline.accumulate(&mut encoder);
                self.queue.submit(Some(encoder.finish()));
            }
            if cancel.is_some_and(|f| f.load(Ordering::Acquire)) {
                bail!("出图已取消");
            }
            if let Some(key) = motion {
                self.pipeline
                    .prepare_interactive(&self.device, &self.queue, scene, (w, h), aspect, key);
            } else {
                self.pipeline
                    .prepare_sample(&self.device, &self.queue, scene, w, h, aspect, 0, limit);
            }

            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("qa_3d_offscreen_encoder"),
                });
            self.pipeline.render(&mut enc, &color_view, 0, 0, w, h);
            enc
        };
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;

        let t_read = Instant::now();
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded = w * 4;
        let padded = unpadded.div_ceil(align) * align;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qa_3d_offscreen_readback"),
            size: (padded as u64) * (h as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let deadline = Instant::now() + READBACK_TIMEOUT;
        let mut target_submission = Some(submission);
        let map_result = loop {
            match rx.try_recv() {
                Ok(res) => break res,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(anyhow!("WGPU readback channel closed before buffer map completed"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            if cancel.is_some_and(|f| f.load(Ordering::Acquire)) {
                bail!("出图已取消");
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(anyhow!(
                    "WGPU readback timed out after {}s",
                    READBACK_TIMEOUT.as_secs()
                ));
            };
            let poll_type = match target_submission.take() {
                Some(idx) => wgpu::PollType::Wait {
                    submission_index: Some(idx),
                    timeout: Some(remaining),
                },
                None => wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(remaining.min(Duration::from_millis(250))),
                },
            };
            self.device
                .poll(poll_type)
                .map_err(|e| anyhow!("WGPU readback poll failed: {e:?}"))?;
        };
        map_result.map_err(|e| anyhow!("WGPU buffer map failed: {e}"))?;

        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for y in 0..(h as usize) {
            let start = y * (padded as usize);
            rgba.extend_from_slice(&mapped[start..start + (unpadded as usize)]);
        }
        drop(mapped);
        staging.unmap();
        let readback_ms = t_read.elapsed().as_secs_f64() * 1000.0;
        Ok((rgba, prepare_ms, render_ms, readback_ms))
    }
}

/// Shared singleton offscreen WGPU renderer so repeated headless / software renders reuse
/// the compiled pipelines and GPU mesh cache without reinitializing DX12/Vulkan each frame.
pub fn render_scene_offscreen_rgba(scene: &Scene3D, width: u32, height: u32) -> Result<Vec<u8>> {
    static RENDERER: OnceLock<Mutex<Result<Offscreen3DRenderer, String>>> = OnceLock::new();
    let lock = RENDERER.get_or_init(|| Mutex::new(Offscreen3DRenderer::new().map_err(|e| format!("{e:#}"))));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Ok(r) => r.render_rgba(scene, width, height),
        Err(msg) => Err(anyhow!("{msg}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::workstation_lab_scene;

    #[test]
    fn reflection_requires_visible_geometry_and_a_smooth_receiver() {
        use qa_3d_core::{PbrMaterial, Transform3D, mesh::{box_mesh, plane_mesh}};
        let mut gpu = Offscreen3DRenderer::new().unwrap();
        let mut scene = Scene3D::new("mirror");
        scene.lights.clear();
        scene.ambient_intensity = 0.0;
        scene.show_gizmo = false;
        scene.camera.target = [0.0, 0.12, 0.0];
        scene.camera.yaw_deg = 0.0;
        scene.camera.pitch_deg = 19.0;
        let floor = PbrMaterial { base_color: [1.0; 4], metallic: 1.0, roughness: 0.1, ..Default::default() };
        scene.add_node("mirror", "test", Transform3D::from_pos(0.0,0.0,0.0), floor, plane_mesh(8.0,8.0,1.0));
        let light = PbrMaterial { emissive: [1.0,0.0,0.0], ..Default::default() };
        scene.add_node("source", "test", Transform3D::from_pos(0.0,0.45,0.0), light, box_mesh(0.7,0.8,0.4));
        scene.selected_id = None;
        let mut reds = |s: &Scene3D| gpu.render_rgba(s,320,180).unwrap().chunks_exact(4)
            .skip(120*320).filter(|c| c[0] > 50 && c[1] < 5).count();
        scene.reflection_strength = 0.0;
        assert_eq!(reds(&scene), 0);
        scene.reflection_strength = 1.0;
        let reflected = reds(&scene);
        assert!(reflected > 100, "missing projected red source: {reflected}");
        scene.nodes[0].material.roughness = 0.96;
        assert_eq!(reds(&scene), 0);
        scene.nodes[0].material.roughness = 0.1;
        scene.nodes[1].visible = false;
        assert_eq!(reds(&scene), 0);
    }

    #[test]
    fn motion_reprojects_but_resets_on_edits_cuts_resize_and_export() {
        let mut gpu = Offscreen3DRenderer::new().unwrap();
        let mut s = workstation_lab_scene();
        let mut reference = Offscreen3DRenderer::new().unwrap();
        gpu.render_interactive(&s, 256, 144, 1).unwrap();
        s.camera.yaw_deg += 0.15;
        let moving = gpu.render_interactive(&s, 256, 144, 1).unwrap();
        let first = reference.render_interactive(&s, 256, 144, 1).unwrap();
        assert!(moving != first);
        assert!(gpu.render_interactive(&s, 256, 144, 2).unwrap() == first);
        s.camera.yaw_deg += 75.0;
        let cut = gpu.render_interactive(&s, 256, 144, 2).unwrap();
        assert!(cut == reference.render_interactive(&s, 256, 144, 3).unwrap());
        let resized = gpu.render_interactive(&s, 320, 180, 2).unwrap();
        assert!(resized == reference.render_interactive(&s, 320, 180, 4).unwrap());
        let export = gpu.render_samples(&s, 320, 180, 4).unwrap();
        assert!(export == reference.render_samples(&s, 320, 180, 4).unwrap());
        assert!(resized == gpu.render_interactive(&s, 320, 180, 2).unwrap());
    }

    #[test]
    fn panel_shadow_environment_and_bounce_are_independent() {
        use qa_3d_core::{Environment, RectLight};
        use std::sync::Arc;
        let mut gpu = Offscreen3DRenderer::new().unwrap();
        let mut scene = workstation_lab_scene();
        scene.bounce_strength = 0.0;
        let mut render = |s: &Scene3D| gpu.render_samples(s, 384, 216, 4).unwrap();
        let changed = |a: &[u8], b: &[u8]| a.chunks_exact(4).zip(b.chunks_exact(4))
            .filter(|(x,y)| x[0].abs_diff(y[0]) > 1).count();
        let base = render(&scene);
        scene.bounce_strength = 1.5;
        assert!(changed(&base, &render(&scene)) > 50);
        scene.bounce_strength = 0.0;
        scene.rect_light = Some(RectLight::default());
        let lit = render(&scene);
        assert!(changed(&base, &lit) > 500);
        scene.rect_light.as_mut().unwrap().shadows = false;
        assert!(changed(&lit, &render(&scene)) > 50);
        scene.rect_light = None;
        let mut rgb = vec![0.0; 64*32*3];
        for row in rgb.chunks_exact_mut(64*3) { row[..32*3].fill(3.0); }
        scene.environment = Some(Arc::new(Environment::bake("test".into(),64,32,&rgb).unwrap()));
        let first = render(&scene);
        scene.environment_yaw = 180.0;
        assert!(changed(&first, &render(&scene)) > 1000);
        scene.environment = None;
        assert!(base == render(&scene));
    }

    #[test]
    fn material_maps_match_scalar_factors_and_refresh_without_mesh_changes() {
        use qa_3d_core::{PbrMaterial, Transform3D, mesh::plane_mesh, scene::TextureImage};
        let mut gpu = Offscreen3DRenderer::new().unwrap();
        let mut scene = Scene3D::new("material maps");
        scene.camera.target = [0.0; 3];
        scene.camera.pitch_deg = 40.0;
        scene.show_gizmo = false;
        let plain = PbrMaterial {
            base_color: [1.0; 4], metallic: 1.0, roughness: 0.9,
            ..Default::default()
        };
        scene.add_node("plane", "test", Transform3D::from_pos(0.0, 0.0, 0.0), plain, plane_mesh(12.0, 12.0, 1.0));
        scene.selected_id = None;
        let mut draw = |s: &mut Scene3D, mat| {
            s.nodes[0].material = mat;
            let frame = gpu.render_rgba(s, 96, 96).unwrap();
            let i = (48 * 96 + 48) * 4;
            [frame[i], frame[i + 1], frame[i + 2]]
        };
        let close = |a: [u8; 3], b: [u8; 3]| {
            assert!(a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 3), "{a:?} vs {b:?}");
        };
        for rgba in [[128, 64, 192, 255], [0, 128, 32, 255], [255, 128, 144, 255]] {
            scene.textures.push(TextureImage { width: 1, height: 1, rgba: rgba.to_vec() });
        }
        let mapped = PbrMaterial {
            base_color_tex: Some(0), metallic_roughness_tex: Some(1), ..plain
        };
        let expected = PbrMaterial {
            base_color: [128.0/255.0, 64.0/255.0, 192.0/255.0, 1.0],
            metallic: 32.0/255.0, roughness: 0.9 * 128.0/255.0, ..plain
        };
        let lit = draw(&mut scene, mapped);
        close(lit, draw(&mut scene, expected));
        let normal = PbrMaterial { normal_tex: Some(2), normal_scale: 1.0, ..mapped };
        assert_ne!(lit, draw(&mut scene, normal));
        assert_eq!(lit, draw(&mut scene, PbrMaterial { normal_scale: 0.0, ..normal }));
        scene.lights.clear();
        let ao = PbrMaterial { occlusion_tex: Some(1), occlusion_strength: 1.0, ..mapped };
        close(draw(&mut scene, ao), [0; 3]);
        let ambient = draw(&mut scene, mapped);
        assert!(ambient[2] > 10);
        close(ambient, draw(&mut scene, PbrMaterial { occlusion_strength: 0.0, ..ao }));
        // Same image in a color slot and a data slot: emission is sRGB-decoded,
        // its factor is linear, and AO must not attenuate it.
        let glow = PbrMaterial { emissive_tex: Some(1), emissive: [0.5; 3], ..ao };
        scene.ambient_intensity = 0.0;
        close(draw(&mut scene, glow), draw(&mut scene, PbrMaterial {
            emissive: [0.0, 0.10793, 0.00722], ..plain
        }));
        scene.textures[1].rgba.copy_from_slice(&[255, 0, 0, 255]);
        let red = draw(&mut scene, glow);
        assert!(red[0] > 100 && red[1] <= 1);
        scene.textures[1].rgba.clear();
        close(draw(&mut scene, glow), draw(&mut scene, PbrMaterial {
            emissive: [0.5; 3], normal_tex: Some(999), ..plain
        }));
    }

    #[test]
    fn minified_checker_is_stable_during_slow_orbit() {
        use qa_3d_core::{PbrMaterial, Transform3D, ShadingMode, mesh::plane_mesh, scene::TextureImage};
        let mut gpu = Offscreen3DRenderer::new().unwrap();
        let mut s = Scene3D::new("moving grid");
        s.shading = ShadingMode::Material;
        s.camera.target = [0.0;3];
        s.camera.pitch_deg = 24.0;
        let mut rgba = Vec::new();
        for i in 0..256*256 {
            let c = if (i%256 + i/256)%2 == 0 { 16 } else { 232 };
            rgba.extend_from_slice(&[c,c,c,255]);
        }
        s.textures.push(TextureImage { width: 256, height: 256, rgba });
        let mat = PbrMaterial { base_color_tex: Some(0), ..Default::default() };
        s.add_node("grid", "test", Transform3D::from_pos(0.0,0.0,0.0), mat, plane_mesh(8.0,8.0,24.0));
        let mut previous = None;
        for _ in 0..12 {
            let pixels = gpu.render_rgba(&s, 320, 180).unwrap();
            let center = pixels.chunks_exact(320*4).skip(80).take(20)
                .flat_map(|row| row[120*4..200*4].chunks_exact(4).map(|p| p[0])).collect::<Vec<_>>();
            assert!(center.iter().all(|&c| c > 50 && c < 220));
            if let Some(old) = previous {
                let delta: u32 = center.iter().zip(old).map(|(&a,b)| a.abs_diff(b) as u32).sum();
                assert!(delta < center.len() as u32 * 2, "unexpected shimmer: {delta}");
            }
            previous = Some(center);
            s.camera.yaw_deg += 0.15;
        }
    }

    #[test]
    fn progressive_history_stops_resets_and_does_not_leak_into_exports() {
        use crate::PREVIEW_SAMPLES;
        let mut r = Offscreen3DRenderer::new().unwrap();
        let mut s = workstation_lab_scene();
        let (w, h) = (256, 144);
        let aspect = w as f32 / h as f32;
        let single = r.render_rgba(&s, w, h).unwrap();
        let refined = r.render_samples(&s, w, h, 8).unwrap();
        assert!(refined != single);
        s.camera.orbit(24.0, 6.0);
        let other = r.render_samples(&s, w, h, 4).unwrap();
        assert!(other != refined);
        s = workstation_lab_scene();
        assert!(refined == r.render_samples(&s, w, h, 8).unwrap());
        assert!(single == r.render_rgba(&s, w, h).unwrap());

        let p = &mut r.pipeline;
        for i in 1..=PREVIEW_SAMPLES {
            let n = p.prepare_progressive(&r.device, &r.queue, &s, (w, h), aspect, 123);
            assert_eq!(n, i);
            let mut encoder = r.device.create_command_encoder(&Default::default());
            p.render_scene(&mut encoder);
            p.accumulate(&mut encoder);
            r.queue.submit(Some(encoder.finish()));
        }
        assert_eq!(p.prepare_progressive(&r.device, &r.queue, &s, (w, h), aspect, 123), PREVIEW_SAMPLES);
        assert_eq!(p.prepare_progressive(&r.device, &r.queue, &s, (w, h), aspect, 124), 1);
        let mut encoder = r.device.create_command_encoder(&Default::default());
        p.render_scene(&mut encoder);
        p.accumulate(&mut encoder);
        r.queue.submit(Some(encoder.finish()));
        assert_eq!(p.prepare_progressive(&r.device, &r.queue, &s, (w * 2, h * 2), aspect, 124), 1);
    }

    #[test]
    fn sun_aperture_changes_penumbra_but_not_disabled_light() {
        let mut r = Offscreen3DRenderer::new().unwrap();
        let mut s = workstation_lab_scene();
        s.lights.truncate(1);
        let mut frame = |scene: &mut Scene3D, diameter| {
            scene.sun_diameter_deg = diameter;
            r.render_samples(scene, 320, 180, 8).unwrap()
        };
        let hard = frame(&mut s, 0.0);
        let soft = frame(&mut s, 8.0);
        let changed = hard.chunks_exact(4).zip(soft.chunks_exact(4))
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 8).count();
        assert!(changed > 100, "only {changed} pixels changed");
        s.lights[0].intensity = 0.0;
        assert!(frame(&mut s, 0.0) == frame(&mut s, 8.0));
    }

    #[test]
    fn shallow_silhouette_keeps_subpixel_coverage() {
        let mut scene = workstation_lab_scene();
        scene.show_gizmo = false;
        scene.shading = qa_3d_core::ShadingMode::Material;
        scene.sky_top = [1.0; 3];
        scene.sky_horizon = [1.0; 3];
        for n in &mut scene.nodes {
            n.visible = n.name == "原木桌面";
            n.material.base_color = [0.0, 0.0, 0.0, 1.0];
            n.material.tex = qa_3d_core::ProceduralTex::None;
        }
        let frame = render_scene_offscreen_rgba(&scene, 1600, 900).unwrap();
        // Fit the 50% transition along the straight span, excluding corners.
        let mut edge = Vec::new();
        for x in 566..1010 {
            let value = |y: usize| frame[(y * 1600 + x) * 4] as f64;
            let y = (350..530).rev().find(|&y| value(y) < 128.0).unwrap();
            assert!(value(y - 3) < 8.0 && value(y + 4) > 247.0, "blur at {x}");
            edge.push(y as f64 + (128.0 - value(y)) / (value(y + 1) - value(y)));
        }
        let count = edge.len() as f64;
        let mean = edge.iter().sum::<f64>() / count;
        let centered = |i: usize| i as f64 - (count - 1.0) * 0.5;
        let slope = edge.iter().enumerate().map(|(i, y)| centered(i) * (y - mean)).sum::<f64>()
            / (0..edge.len()).map(|i| centered(i).powi(2)).sum::<f64>();
        let variance = edge.iter().enumerate()
            .map(|(i, y)| (y - mean - slope * centered(i)).powi(2))
            .sum::<f64>() / count;
        assert!(variance.sqrt() < 0.09, "edge RMS: {} px", variance.sqrt());
    }

    #[test]
    fn thin_pad_casts_a_shadow_and_switches_remove_it() {
        let mut scene = workstation_lab_scene();
        for node in &mut scene.nodes {
            node.visible = matches!(node.name.as_str(), "原木桌面" | "浅灰棕桌垫");
            node.cast_shadow = node.name == "浅灰棕桌垫";
        }
        let render = |s: &Scene3D| render_scene_offscreen_rgba(s, 960, 540).unwrap();
        let on = render(&scene);
        scene.lights[0].cast_shadows = false;
        let off = render(&scene);
        let pixels = off.chunks_exact(4).zip(on.chunks_exact(4))
            .filter(|(a, b)| a[0].saturating_sub(b[0]) > 3).count();
        assert!(pixels > 20, "5 mm pad shadow only darkened {pixels} pixels");
        scene.lights[0].cast_shadows = true;
        for node in &mut scene.nodes {
            node.cast_shadow = false;
        }
        assert!(render(&scene) == off, "disabled casters must leave no stale shadow");
    }

    #[test]
    fn no_light_or_emission_means_no_surface_radiance() {
        let mut scene = workstation_lab_scene();
        scene.lights.clear();
        scene.ambient_intensity = 0.0;
        scene.sky_top = [0.0; 3];
        scene.sky_horizon = [0.0; 3];
        scene.show_grid = false;
        scene.show_gizmo = false;
        scene.selected_id = None;
        for node in &mut scene.nodes {
            node.material.emissive = [0.0; 3];
        }
        let frame = render_scene_offscreen_rgba(&scene, 480, 270).unwrap();
        let peak = frame.chunks_exact(4).flat_map(|px| &px[..3]).max().unwrap();
        assert!(*peak <= 1, "unexpected light source: peak {peak}");
    }

    #[test]
    fn offscreen_wgpu_renders_workstation_lab_scene_with_rich_pbr_colors() {
        let scene = workstation_lab_scene();
        let rgba = render_scene_offscreen_rgba(&scene, 640, 360).expect("render offscreen WGPU 3D");
        assert_eq!(rgba.len(), 640 * 360 * 4);
        if let Ok(path) = std::env::var("QA_3D_DUMP_PPM") {
            let hi = render_scene_offscreen_rgba(&scene, 1280, 720).expect("render 720p preview");
            let mut ppm = format!("P6\n1280 720\n255\n").into_bytes();
            for px in hi.chunks_exact(4) {
                ppm.extend_from_slice(&px[..3]);
            }
            let _ = std::fs::write(path, ppm);
        }
        // Verify non-blank rich scene with varied brightness (sunlit window, wood desk, dark chair, green plant)
        let bright = rgba.chunks_exact(4).filter(|p| p[0] > 200 && p[1] > 200).count();
        let dark = rgba.chunks_exact(4).filter(|p| p[0] < 80 && p[1] < 80 && p[2] < 80).count();
        let green = rgba.chunks_exact(4).filter(|p| p[1] > p[0].saturating_add(15) && p[1] > p[2].saturating_add(15)).count();
        assert!(bright > 5000, "expected sunlit walls/window, got only {bright} bright px");
        assert!(dark > 2000, "expected dark carpet/chair/monitor, got only {dark} dark px");
        assert!(green > 1000, "expected green potted plant/forest screen, got only {green} green px");
    }

    #[test]
    fn concurrent_offscreen_renderers_produce_identical_frames() {
        let scene = Arc::new(workstation_lab_scene());
        let expected = Offscreen3DRenderer::new()
            .unwrap()
            .render_samples(&scene, 256, 144, 2)
            .unwrap();
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let scene = Arc::clone(&scene);
                std::thread::spawn(move || {
                    let mut r = Offscreen3DRenderer::new().unwrap();
                    let a = r.render_samples(&scene, 256, 144, 2).unwrap();
                    let b = if i % 2 == 0 {
                        render_scene_offscreen_rgba(&scene, 160, 90).unwrap()
                    } else {
                        r.render_interactive(&scene, 160, 90, (i as u64) + 1).unwrap()
                    };
                    (a, b)
                })
            })
            .collect();
        for handle in handles {
            let (frame, aux) = handle.join().expect("worker render thread panicked");
            assert_eq!(frame, expected);
            assert_eq!(aux.len(), 160 * 90 * 4);
        }
    }

    #[test]
    fn glass_transmission_agx_exposure_and_transparent_export_work() {
        use qa_3d_core::{
            ExportBackground, LightingPreset, PbrMaterial, ToneMapping, Transform3D,
            mesh::{box_mesh, sphere_mesh},
        };
        let mut gpu = Offscreen3DRenderer::new().unwrap();
        let mut scene = Scene3D::new("photo_test");
        scene.apply_lighting_preset(LightingPreset::Studio);
        scene.show_gizmo = false;
        scene.camera.target = [0.0, 0.0, 0.0];
        scene.camera.yaw_deg = 0.0;
        scene.camera.pitch_deg = 0.0;
        scene.camera.distance = 2.6;

        // Bright red opaque backdrop panel behind glass sphere
        scene.add_node(
            "背景板",
            "",
            Transform3D::from_pos(0.0, 0.0, -0.6),
            PbrMaterial::solid(0.92, 0.14, 0.12, 0.0, 0.6),
            box_mesh(1.8, 1.4, 0.05),
        );
        let mut glass = PbrMaterial::solid(0.96, 0.99, 1.0, 0.0, 0.06);
        glass.transmission = 0.92;
        glass.ior = 1.50;
        scene.add_node(
            "玻璃球",
            "",
            Transform3D::from_pos(0.0, 0.0, 0.25),
            glass,
            sphere_mesh(0.32, 24, 16),
        );

        let aces = gpu.render_samples(&scene, 160, 120, 2).unwrap();
        let center = ((60 * 160) + 80) * 4;
        // Red backdrop must shine right through the front transmissive glass sphere
        assert!(
            aces[center] > aces[center + 2].saturating_add(30),
            "expected red backdrop visible through glass, got {:?}",
            &aces[center..center + 4]
        );

        // AgX + +1.0 EV exposure shifts pixel radiance distinctly
        scene.tone_mapping = ToneMapping::Agx;
        scene.exposure_ev = 1.0;
        let agx_bright = gpu.render_samples(&scene, 160, 120, 2).unwrap();
        assert_ne!(aces, agx_bright);

        // Transparent background export clears sky corners to alpha=0 while keeping objects opaque
        let mut empty_bg = scene.clone();
        empty_bg.nodes.remove(0); // remove backdrop so corners show sky
        let report = gpu
            .render_export(
                &empty_bg,
                ExportRenderOptions {
                    width: 160,
                    height: 120,
                    samples: 2,
                    background: ExportBackground::Transparent,
                },
                None,
            )
            .unwrap();
        assert_eq!((report.width, report.height), (160, 120));
        assert_eq!(report.rgba[3], 0, "top-left sky pixel should be transparent");
        assert!(report.rgba[center + 3] > 20, "glass center should be visible");
        assert!(report.total_ms >= 0.0);

        // Pre-set cancellation flag aborts cleanly
        let cancel = AtomicBool::new(true);
        let err = gpu
            .render_export(&empty_bg, ExportRenderOptions::default(), Some(&cancel))
            .unwrap_err();
        assert!(err.to_string().contains("已取消"), "{err}");
    }

    #[test]
    fn stationary_preview_holds_interactive_frame_until_converged_to_prevent_shadow_wobble() {
        let mut r = Offscreen3DRenderer::new().unwrap();
        let s = workstation_lab_scene();
        let (w, h) = (192, 108);
        let aspect = w as f32 / h as f32;
        let tex = r.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wobble_test_target"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let read = |r: &mut Offscreen3DRenderer| -> Vec<u8> {
            let mut enc = r.device.create_command_encoder(&Default::default());
            r.pipeline.render(&mut enc, &view, 0, 0, w, h);
            let padded = (w * 4).div_ceil(256) * 256;
            let buf = r.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (padded * h) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            enc.copy_texture_to_buffer(
                tex.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            r.queue.submit(Some(enc.finish()));
            let slice = buf.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| { let _ = tx.send(res); });
            let _ = r.device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().unwrap().unwrap();
            let mapped = slice.get_mapped_range();
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize {
                let start = row * padded as usize;
                out.extend_from_slice(&mapped[start..start + (w * 4) as usize]);
            }
            drop(mapped);
            buf.unmap();
            out
        };

        // 1. Render interactive frame (simulates end of user drag)
        r.pipeline.prepare_interactive(&r.device, &r.queue, &s, (w, h), aspect, 777);
        let interactive = read(&mut r);

        // 2. Progressive preview samples 1..4 must hold the exact steady interactive frame (zero wobble)
        for step in 1..4 {
            let n = r.pipeline.prepare_preview(&r.device, &r.queue, &s, (w, h), aspect, 999, 4);
            assert_eq!(n, step);
            let frame = read(&mut r);
            assert_eq!(frame, interactive, "intermediate sample {step} must not flash unconverged shadow wobble");
        }
        // 3. Final sample (4/4) swaps cleanly to converged multi-sample history
        let n = r.pipeline.prepare_preview(&r.device, &r.queue, &s, (w, h), aspect, 999, 4);
        assert_eq!(n, 4);
        let converged = read(&mut r);
        assert_ne!(converged, interactive, "final converged sample should present accumulated history");
    }

    #[test]
    fn renders_new_materials_emissive_bloom_lathe_deformers_and_eight_lights() {
        use qa_3d_core::{Axis, Edit, Light3D, LightKind, Modifier, PrimitiveKind, ProceduralTex, Scene3D};
        let mut s = Scene3D::new("realism_upgrade_test");
        let cmds = vec![
            Edit::Add { kind: PrimitiveKind::Plane, position: Some([0.0, 0.0, 0.0]) },
            Edit::SetTexture { texture: ProceduralTex::Plaster },
            Edit::AddLathe { profile: None, segments: Some(32), position: Some([-0.4, 0.0, 0.0]) },
            Edit::SetTexture { texture: ProceduralTex::Marble },
            Edit::Add { kind: PrimitiveKind::Cube, position: Some([0.4, 0.35, 0.0]) },
            Edit::AddModifier { modifier: Modifier::Subdivision { levels: 2 } },
            Edit::AddModifier { modifier: Modifier::Bend { axis: Axis::Y, angle_deg: 30.0 } },
            Edit::AddModifier { modifier: Modifier::Taper { axis: Axis::Y, factor: 0.7 } },
            Edit::SetTexture { texture: ProceduralTex::LinenWeave },
            Edit::Add { kind: PrimitiveKind::Sphere, position: Some([0.0, 0.8, -0.2]) },
            Edit::SetTexture { texture: ProceduralTex::Leather },
            Edit::UpdateMaterial {
                uv_scale: None, uv_offset: None, uv_rotation_deg: None,
                transmission: None, ior: None, anisotropy: None,
                anisotropy_rotation_deg: None, sheen: Some(0.35), sheen_tint: None,
                emissive: Some([4.0, 3.2, 1.8]),
            },
            Edit::AddLight {
                light: Light3D {
                    name: "暖点光1".into(),
                    kind: LightKind::Point,
                    position_or_dir: [0.0, 1.2, 0.4],
                    color: [1.0, 0.85, 0.65],
                    intensity: 3.0,
                    cast_shadows: false,
                },
            },
            Edit::AddLight {
                light: Light3D {
                    name: "冷补光2".into(),
                    kind: LightKind::Point,
                    position_or_dir: [-1.2, 1.0, 0.6],
                    color: [0.75, 0.88, 1.0],
                    intensity: 1.5,
                    cast_shadows: false,
                },
            },
        ];
        for c in cmds {
            c.apply_to_draft(&mut s, false).unwrap();
        }
        let rgba = render_scene_offscreen_rgba(&s, 256, 160).expect("WGPU render should succeed");
        assert_eq!(rgba.len(), 256 * 160 * 4);
        let bright = rgba.chunks_exact(4).filter(|p| p[0] > 235 && p[1] > 200).count();
        assert!(bright > 20, "emissive orb + point lights should produce bright lit pixels");
    }

    #[test]
    fn viewport_pathtraced_mode_caches_bvh_converges_and_renders() {
        let mut r = Offscreen3DRenderer::new().unwrap();
        assert!(
            r.pipeline.has_viewport_pathtracer(),
            "offscreen renderer should enable GPU viewport path tracer"
        );
        let mut s = qa_3d_core::workstation_lab_scene();
        s.shading = qa_3d_core::ShadingMode::PathTraced;

        let dump_dir = std::env::var("QA_3D_DUMP_PT_DIR").ok();
        let (w, h, target_spp) = if dump_dir.is_some() {
            (640, 360, 24)
        } else {
            (256, 144, 8)
        };
        let aspect = w as f32 / h as f32;
        let tex = r.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pt_vp_test_tex"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());

        // Interactive drag frames should build BVH once and NEVER rebuild across camera orbit
        let t_drag = Instant::now();
        for yaw_delta in [0.0f32, 6.0, 12.0, 18.0] {
            s.camera.yaw_deg = 32.0 + yaw_delta;
            r.pipeline.prepare_interactive(&r.device, &r.queue, &s, (w, h), aspect, 1);
            let mut enc = r.device.create_command_encoder(&Default::default());
            r.pipeline.render(&mut enc, &view, 0, 0, w, h);
            r.queue.submit(Some(enc.finish()));
        }
        let _ = r.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(READBACK_TIMEOUT) });
        let drag_4frames_ms = t_drag.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(
            r.pipeline.pt_bvh_build_count(),
            1,
            "orbiting camera in PathTraced mode must reuse cached GPU BVH without rebuilding"
        );

        // Stationary progressive accumulation converges 2 spp per tick until target_spp
        s.camera.yaw_deg = qa_3d_core::workstation_lab_scene().camera.yaw_deg;
        let t_conv = Instant::now();
        let mut ticks = 0u32;
        let mut last_done = 0u32;
        while last_done < target_spp {
            let done = r
                .pipeline
                .prepare_preview(&r.device, &r.queue, &s, (w, h), aspect, 10, target_spp);
            assert!(done > last_done, "progressive path trace must advance samples");
            last_done = done;
            let mut enc = r.device.create_command_encoder(&Default::default());
            r.pipeline.render(&mut enc, &view, 0, 0, w, h);
            r.queue.submit(Some(enc.finish()));
            ticks += 1;
        }
        let _ = r.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(READBACK_TIMEOUT) });
        let conv_ms = t_conv.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(last_done, target_spp);
        assert_eq!(r.pipeline.pt_bvh_build_count(), 1);

        // Next call after convergence stays at target_spp with zero rebuild
        let settled = r
            .pipeline
            .prepare_preview(&r.device, &r.queue, &s, (w, h), aspect, 10, target_spp);
        assert_eq!(settled, target_spp);

        // Render full RGBA via Offscreen3DRenderer to verify ForestWallpaper + GPU tonemap presentation
        let rgba = r.render_samples(&s, w, h, target_spp).unwrap();
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let green_pixels = rgba
            .chunks_exact(4)
            .filter(|p| p[1] > p[0].saturating_add(20) && p[1] > 70)
            .count();
        assert!(
            green_pixels > 50,
            "PathTraced viewport should render plant foliage and forest monitor wallpaper"
        );

        // Geometry edit triggers a single BVH rebuild
        s.nodes[0].transform.position[1] += 0.01;
        r.pipeline.prepare_interactive(&r.device, &r.queue, &s, (w, h), aspect, 2);
        assert_eq!(r.pipeline.pt_bvh_build_count(), 2);

        eprintln!(
            "[VP-PT] {}x{} | 4 interactive drag frames: {:.1}ms ({:.1}ms/frame) | progressive {}spp ({} ticks): {:.1}ms ({:.1}ms/tick) | bvh_builds=1->2",
            w, h, drag_4frames_ms, drag_4frames_ms / 4.0, target_spp, ticks, conv_ms, conv_ms / ticks.max(1) as f64
        );

        if let Some(dir) = dump_dir {
            let out = std::path::PathBuf::from(dir).join("viewport_pt_preview.png");
            let pt_out = qa_3d_core::PathTraceOutput {
                width: w,
                height: h,
                samples: target_spp,
                max_bounces: 5,
                seed: 42,
                denoised: true,
                triangles: 0,
                rays_traced: 0,
                linear_hdr: Vec::new(),
                display_rgba: rgba,
                bvh_build_ms: 0.0,
                trace_ms: 0.0,
                denoise_ms: 0.0,
                total_ms: 0.0,
            };
            pt_out.write_png(&out).unwrap();
        }
    }
}

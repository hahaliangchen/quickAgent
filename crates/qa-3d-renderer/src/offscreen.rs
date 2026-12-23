//! Headless / offscreen WGPU renderer producing tight RGBA8888 pixel buffers (for `--headless`
//! verification, software-mode fallback, and PNG export without opening any OS window).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, OnceLock};
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use anyhow::{Context as _, Result, anyhow};
use qa_3d_core::Scene3D;

use crate::pipeline::Studio3DPipeline;

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Minimal zero-dependency single-thread `block_on` for synchronous WGPU adapter/device init.
fn block_on_simple<F: Future>(mut fut: F) -> F::Output {
    fn raw_waker() -> RawWaker {
        fn clone(_: *const ()) -> RawWaker { raw_waker() }
        fn noop(_: *const ()) {}
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    let waker = unsafe { Waker::from_raw(raw_waker()) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = unsafe { Pin::new_unchecked(&mut fut) };
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

pub struct Offscreen3DRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: Studio3DPipeline,
}

impl Offscreen3DRenderer {
    pub fn new() -> Result<Self> {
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
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .context("创建 WGPU 离屏设备失败")?;

        let pipeline = Studio3DPipeline::new(&device, OFFSCREEN_FORMAT);
        Ok(Self {
            device,
            queue,
            pipeline,
        })
    }

    pub fn render_rgba(&mut self, scene: &Scene3D, width: u32, height: u32) -> Result<Vec<u8>> {
        let w = width.clamp(64, 3840);
        let h = height.clamp(64, 2160);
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

        self.pipeline
            .prepare(&self.device, &self.queue, scene, w, h, w as f32 / h as f32);

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("qa_3d_offscreen_encoder"),
            });
        self.pipeline.render(&mut encoder, &color_view, 0, 0, w, h);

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
        self.queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| anyhow!("WGPU readback channel closed: {e}"))?
            .map_err(|e| anyhow!("WGPU buffer map failed: {e}"))?;

        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for y in 0..(h as usize) {
            let start = y * (padded as usize);
            rgba.extend_from_slice(&mapped[start..start + (unpadded as usize)]);
        }
        drop(mapped);
        staging.unmap();
        Ok(rgba)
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
}

//! Two linear HDR history surfaces. Alpha holds the eye distance of the
//! current sample, not accumulated opacity. Never reuse an unencoded frame.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

struct Surface {
    view: wgpu::TextureView,
    sampled: wgpu::BindGroup,
    inputs: wgpu::BindGroup,
}

pub(super) struct Motion {
    size: (u32, u32),
    slots: [Surface; 2],
    write: usize,
    encoded: AtomicBool,
    signature: u64,
    pub vp: Mat4,
    pub eye: Vec3,
}

impl Motion {
    pub fn new(p: &Studio3DPipeline, device: &wgpu::Device, size: (u32, u32)) -> Self {
        let slots = std::array::from_fn(|_| {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("qa_3d_motion_history"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SCENE_MSAA_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let sampled = Studio3DPipeline::create_fxaa_bind_group(
                device,
                &p.fxaa_bind_group_layout,
                &p.fxaa_buf,
                &view,
                &p.linear_clamp_sampler,
            );
            let inputs = Studio3DPipeline::create_motion_group(
                device,
                &p.fxaa_bind_group_layout,
                &p.fxaa_buf,
                &p.resolve_color_view,
                &p.linear_clamp_sampler,
                &view,
            );
            Surface { view, sampled, inputs }
        });
        Self {
            size,
            slots,
            write: 0,
            encoded: AtomicBool::new(false),
            signature: 0,
            vp: Mat4::IDENTITY,
            eye: Vec3::ZERO,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn begin(&mut self, key: u64, camera: &qa_3d_core::Camera3D) -> (Mat4, Vec3, bool) {
        let valid = *self.encoded.get_mut()
            && self.signature == key
            && self.eye.distance(camera.eye()) < camera.distance * 0.25;
        *self.encoded.get_mut() = false;
        self.write ^= 1;
        self.signature = key;
        (self.vp, self.eye, valid)
    }

    pub fn matches(&mut self, key: u64) -> bool {
        *self.encoded.get_mut() && self.signature == key
    }

    pub fn is_encoded(&self) -> bool {
        self.encoded.load(Ordering::Relaxed)
    }

    pub fn present(&self) -> &wgpu::BindGroup {
        &self.slots[self.write].sampled
    }

    pub fn resolve(&self, p: &Studio3DPipeline, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("qa_3d_motion_resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.slots[self.write].view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&p.motion_pipeline);
        pass.set_bind_group(0, &self.slots[1 - self.write].inputs, &[]);
        pass.set_bind_group(1, &p.ssao_gbuf_bg, &[]);
        pass.draw(0..3, 0..1);
        self.encoded.store(true, Ordering::Relaxed);
    }
}

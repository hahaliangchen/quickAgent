//! Real-time GPU-resident progressive viewport path tracer (`ShadingMode::PathTraced`).
//!
//! Runs directly on the host viewport's `wgpu::Device` & `wgpu::Queue` with zero CPU readback:
//! - Caches the BVH, triangles, materials, and texture atlas across camera & lighting moves.
//! - Uses half-resolution 1-spp denoised raytracing during active camera interaction for smooth orbit.
//! - Incrementally accumulates 2 spp per frame + 3-pass GPU À-Trous denoise into VRAM once stationary,
//!   presenting via a fullscreen bilinear AgX/ACES/Neutral tone-mapped shader pass.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};

use bytemuck::{Pod, Zeroable};
use qa_3d_core::Scene3D;
use qa_3d_core::pathtracer::TraceScene;
use wgpu::util::DeviceExt;

use crate::gpu_pathtracer::{
    ComputePipelines, DenoiseParams, GpuGuideAov, TraceParams, build_trace_params, pack_trace_scene,
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PresentParams {
    dims: [u32; 4],     // width, height, tone_mapping, target_is_srgb
    exposure: [f32; 4], // exposure_mult, 0, 0, 0
}

struct CachedGeom {
    geom_key: u64,
    node_count: u32,
    _tri_buf: wgpu::Buffer,
    _node_buf: wgpu::Buffer,
    _mat_buf: wgpu::Buffer,
    _tex_desc_buf: wgpu::Buffer,
    _tex_pix_buf: wgpu::Buffer,
    bg0: wgpu::BindGroup,
}

struct FrameTargets {
    size: (u32, u32),
    _accum_buf: wgpu::Buffer,
    _guide_buf: wgpu::Buffer,
    _denoise_a: wgpu::Buffer,
    _denoise_b: wgpu::Buffer,
    bg1_trace: wgpu::BindGroup,
    bg_denoise: [wgpu::BindGroup; 3],
    bg_present: wgpu::BindGroup,
}

pub(crate) struct ViewportPathTracer {
    pipelines: ComputePipelines,
    present_pipeline: wgpu::RenderPipeline,
    present_bgl: wgpu::BindGroupLayout,
    trace_params_buf: wgpu::Buffer,
    present_params_buf: wgpu::Buffer,
    dparam_bufs: [wgpu::Buffer; 3],
    target_is_srgb: bool,
    geom: Option<CachedGeom>,
    targets: Option<FrameTargets>,
    accum_key: (u64, u64, u32, u32, u32),
    completed_samples: AtomicU32,
    pending_done: u32,
    present_only: bool,
    bvh_builds: u64,
}

impl ViewportPathTracer {
    /// Returns `None` on downlevel devices exposing fewer than 7 compute storage buffers per stage,
    /// allowing `Studio3DPipeline` to fall back gracefully to raster PBR without panicking.
    pub(crate) fn try_new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Option<Self> {
        if device.limits().max_storage_buffers_per_shader_stage < 7 {
            return None;
        }
        let pipelines = ComputePipelines::new(device);

        let present_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("qa_3d_pt_present_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace_present.wgsl").into()),
        });
        let present_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qa_3d_pt_present_bgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let present_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("qa_3d_pt_present_layout"),
            bind_group_layouts: &[&present_bgl],
            push_constant_ranges: &[],
        });
        let present_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qa_3d_pt_present_pipeline"),
            layout: Some(&present_layout),
            vertex: wgpu::VertexState {
                module: &present_shader,
                entry_point: Some("vs_present"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &present_shader,
                entry_point: Some("fs_present"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let trace_params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("qa_3d_vp_pt_trace_params"),
            contents: bytemuck::bytes_of(&TraceParams::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let present_params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("qa_3d_vp_pt_present_params"),
            contents: bytemuck::bytes_of(&PresentParams::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let mk_dparam = |idx: u32| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_vp_pt_dparam"),
                contents: bytemuck::bytes_of(&DenoiseParams {
                    width: 64,
                    height: 64,
                    step: 1i32 << idx,
                    pass_idx: idx,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };

        Some(Self {
            pipelines,
            present_pipeline,
            present_bgl,
            trace_params_buf,
            present_params_buf,
            dparam_bufs: [mk_dparam(0), mk_dparam(1), mk_dparam(2)],
            target_is_srgb: target_format.is_srgb(),
            geom: None,
            targets: None,
            accum_key: (0, 0, 0, 0, 0),
            completed_samples: AtomicU32::new(0),
            pending_done: 0,
            present_only: false,
            bvh_builds: 0,
        })
    }

    pub(crate) fn reset(&mut self) {
        *self.completed_samples.get_mut() = 0;
        self.pending_done = 0;
        self.present_only = false;
    }

    #[cfg(test)]
    pub(crate) fn bvh_build_count(&self) -> u64 {
        self.bvh_builds
    }

    /// Prepare one progressive (or interactive half-res) GPU path-tracing step.
    /// Returns the total sample count that will be completed once `encode_and_present` executes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene3D,
        viewport_w: u32,
        viewport_h: u32,
        viewport_aspect: f32,
        limit: u32,
    ) -> u32 {
        let interactive = limit == 0;
        let vp_w = viewport_w.max(64);
        let vp_h = viewport_h.max(64);
        let (rw, rh) = if interactive {
            let scale = (640.0 / vp_w as f32).min(360.0 / vp_h as f32).min(0.5);
            (
                ((vp_w as f32 * scale).round() as u32).clamp(96, 640),
                ((vp_h as f32 * scale).round() as u32).clamp(64, 360),
            )
        } else {
            let scale = (1280.0 / vp_w as f32).min(720.0 / vp_h as f32).min(1.0);
            (
                ((vp_w as f32 * scale).round() as u32).clamp(64, 1280),
                ((vp_h as f32 * scale).round() as u32).clamp(64, 720),
            )
        };

        let geom_key = scene_geom_fingerprint(scene);
        if self.geom.as_ref().is_none_or(|g| g.geom_key != geom_key) {
            let eval_scene = scene.export_geometry().unwrap_or_else(|_| scene.clone());
            let trace_scene = TraceScene::build(&eval_scene);
            let packed = pack_trace_scene(&trace_scene);
            let tri_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_vp_pt_tris"),
                contents: bytemuck::cast_slice(&packed.tris),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let node_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_vp_pt_nodes"),
                contents: bytemuck::cast_slice(&packed.nodes),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let mat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_vp_pt_mats"),
                contents: bytemuck::cast_slice(&packed.mats),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let tex_desc_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_vp_pt_tex_descs"),
                contents: bytemuck::cast_slice(&packed.tex_descs),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let tex_pix_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("qa_3d_vp_pt_tex_pixels"),
                contents: bytemuck::cast_slice(&packed.tex_pixels),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("qa_3d_vp_pt_bg0"),
                layout: &self.pipelines.trace_bgl0,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.trace_params_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: tri_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: node_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: mat_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: tex_desc_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: tex_pix_buf.as_entire_binding() },
                ],
            });
            self.geom = Some(CachedGeom {
                geom_key,
                node_count: packed.node_count,
                _tri_buf: tri_buf,
                _node_buf: node_buf,
                _mat_buf: mat_buf,
                _tex_desc_buf: tex_desc_buf,
                _tex_pix_buf: tex_pix_buf,
                bg0,
            });
            self.bvh_builds += 1;
        }

        if self.targets.as_ref().is_none_or(|t| t.size != (rw, rh)) {
            let npix = (rw as usize) * (rh as usize);
            let hdr_bytes = (npix * std::mem::size_of::<[f32; 4]>()) as u64;
            let guide_bytes = (npix * std::mem::size_of::<GpuGuideAov>()) as u64;
            let mk_hdr = |label| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: hdr_bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            };
            let accum_buf = mk_hdr("qa_3d_vp_pt_accum");
            let denoise_a = mk_hdr("qa_3d_vp_pt_denoise_a");
            let denoise_b = mk_hdr("qa_3d_vp_pt_denoise_b");
            let guide_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("qa_3d_vp_pt_guide"),
                size: guide_bytes,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            let bg1_trace = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("qa_3d_vp_pt_bg1"),
                layout: &self.pipelines.trace_bgl1,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: accum_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: guide_buf.as_entire_binding() },
                ],
            });
            let mk_denoise_bg = |pass_idx: usize, src: &wgpu::Buffer, dst: &wgpu::Buffer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("qa_3d_vp_pt_denoise_bg"),
                    layout: &self.pipelines.denoise_bgl0,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.dparam_bufs[pass_idx].as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: src.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: guide_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: dst.as_entire_binding() },
                    ],
                })
            };
            let bg_denoise = [
                mk_denoise_bg(0, &accum_buf, &denoise_a),
                mk_denoise_bg(1, &denoise_a, &denoise_b),
                mk_denoise_bg(2, &denoise_b, &denoise_a),
            ];
            let bg_present = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("qa_3d_vp_pt_present_bg"),
                layout: &self.present_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.present_params_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: denoise_a.as_entire_binding() },
                ],
            });
            for pass_idx in 0..3u32 {
                let dp = DenoiseParams {
                    width: rw,
                    height: rh,
                    step: 1i32 << pass_idx,
                    pass_idx,
                };
                queue.write_buffer(&self.dparam_bufs[pass_idx as usize], 0, bytemuck::bytes_of(&dp));
            }
            self.targets = Some(FrameTargets {
                size: (rw, rh),
                _accum_buf: accum_buf,
                _guide_buf: guide_buf,
                _denoise_a: denoise_a,
                _denoise_b: denoise_b,
                bg1_trace,
                bg_denoise,
                bg_present,
            });
        }

        // Always refresh presentation exposure/tone-mapping (zero raytrace cost when converged).
        let present_u = PresentParams {
            dims: [
                rw,
                rh,
                scene.tone_mapping.as_u32(),
                u32::from(self.target_is_srgb),
            ],
            exposure: [2.0_f32.powf(scene.exposure_ev.clamp(-6.0, 6.0)), 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&self.present_params_buf, 0, bytemuck::bytes_of(&present_u));

        let max_bounces = if interactive { 3u32 } else { 5u32 };
        let view_key = scene_view_fingerprint(scene, viewport_aspect);
        let key = (geom_key, view_key, rw, rh, max_bounces);
        if self.accum_key != key {
            self.accum_key = key;
            *self.completed_samples.get_mut() = 0;
        }

        let done = *self.completed_samples.get_mut();
        if !interactive && done >= limit {
            self.present_only = true;
            self.pending_done = done;
            return done;
        }

        self.present_only = false;
        let sample_offset = if interactive { 0 } else { done };
        let batch_n = if interactive { 1 } else { (limit - done).min(2) };
        let next_done = if interactive { 1 } else { (done + batch_n).min(limit) };
        let node_count = self.geom.as_ref().map(|g| g.node_count).unwrap_or(0);
        let trace_u = build_trace_params(
            scene,
            rw,
            rh,
            viewport_aspect,
            if interactive { 1 } else { limit },
            max_bounces,
            sample_offset,
            batch_n,
            42,
            scene.transparent_background,
            true,
            node_count,
        );
        queue.write_buffer(&self.trace_params_buf, 0, bytemuck::bytes_of(&trace_u));
        self.pending_done = next_done;
        next_done
    }

    pub(crate) fn encode_and_present(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_x: u32,
        clip_y: u32,
        clip_w: u32,
        clip_h: u32,
    ) {
        let (Some(geom), Some(targets)) = (&self.geom, &self.targets) else {
            return;
        };
        if !self.present_only {
            let wg_x = targets.size.0.div_ceil(8);
            let wg_y = targets.size.1.div_ceil(8);
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("qa_3d_vp_pt_trace"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(&self.pipelines.trace_pipeline);
                cpass.set_bind_group(0, &geom.bg0, &[]);
                cpass.set_bind_group(1, &targets.bg1_trace, &[]);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
            for pass_idx in 0..3 {
                let mut dpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("qa_3d_vp_pt_denoise"),
                    timestamp_writes: None,
                });
                dpass.set_pipeline(&self.pipelines.denoise_pipeline);
                dpass.set_bind_group(0, &targets.bg_denoise[pass_idx], &[]);
                dpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
            self.completed_samples.store(self.pending_done, Ordering::Relaxed);
        }

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("qa_3d_vp_pt_present"),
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
        rpass.set_viewport(
            clip_x as f32,
            clip_y as f32,
            clip_w as f32,
            clip_h as f32,
            0.0,
            1.0,
        );
        rpass.set_scissor_rect(clip_x, clip_y, clip_w, clip_h);
        rpass.set_pipeline(&self.present_pipeline);
        rpass.set_bind_group(0, &targets.bg_present, &[]);
        rpass.draw(0..3, 0..1);
    }
}

fn hash_f32(h: &mut DefaultHasher, v: f32) {
    v.to_bits().hash(h);
}

fn scene_geom_fingerprint(scene: &Scene3D) -> u64 {
    let mut h = DefaultHasher::new();
    scene.revision.hash(&mut h);
    scene.nodes.len().hash(&mut h);
    scene.textures.len().hash(&mut h);
    for t in &scene.textures {
        t.width.hash(&mut h);
        t.height.hash(&mut h);
        t.rgba.len().hash(&mut h);
        if let Some(first) = t.rgba.first() {
            first.hash(&mut h);
        }
        if let Some(last) = t.rgba.last() {
            last.hash(&mut h);
        }
    }
    for n in &scene.nodes {
        n.id.hash(&mut h);
        n.visible.hash(&mut h);
        if !n.visible {
            continue;
        }
        n.cast_shadow.hash(&mut h);
        for v in n
            .transform
            .position
            .into_iter()
            .chain(n.transform.rotation_deg)
            .chain(n.transform.scale)
        {
            hash_f32(&mut h, v);
        }
        n.mesh.vertices.len().hash(&mut h);
        n.mesh.indices.len().hash(&mut h);
        if let Some(v) = n.mesh.vertices.first() {
            for f in v.pos {
                hash_f32(&mut h, f);
            }
        }
        if let Some(v) = n.mesh.vertices.last() {
            for f in v.pos {
                hash_f32(&mut h, f);
            }
        }
        let m = &n.material;
        for f in m
            .base_color
            .into_iter()
            .chain(m.emissive)
            .chain(m.uv_offset)
            .chain(m.sheen_tint)
            .chain([
                m.metallic,
                m.roughness,
                m.uv_scale,
                m.uv_rotation_deg,
                m.transmission,
                m.ior,
                m.sheen,
            ])
        {
            hash_f32(&mut h, f);
        }
        m.tex.id().hash(&mut h);
        m.base_color_tex.hash(&mut h);
    }
    h.finish()
}

fn scene_view_fingerprint(scene: &Scene3D, aspect: f32) -> u64 {
    let mut h = DefaultHasher::new();
    hash_f32(&mut h, aspect);
    scene.transparent_background.hash(&mut h);
    scene.camera.orthographic.hash(&mut h);
    for f in scene.camera.target.into_iter().chain([
        scene.camera.yaw_deg,
        scene.camera.pitch_deg,
        scene.camera.distance,
        scene.camera.fov_y_deg,
        scene.camera.focal_length_mm,
        scene.camera.f_stop,
        scene.camera.focus_distance,
    ]) {
        hash_f32(&mut h, f);
    }
    for f in scene
        .sky_top
        .into_iter()
        .chain(scene.sky_horizon)
        .chain([scene.ambient_intensity, scene.sun_diameter_deg])
    {
        hash_f32(&mut h, f);
    }
    scene.lights.len().hash(&mut h);
    for l in scene.lights.iter().take(8) {
        std::mem::discriminant(&l.kind).hash(&mut h);
        l.cast_shadows.hash(&mut h);
        for f in l
            .position_or_dir
            .into_iter()
            .chain(l.color)
            .chain([l.intensity])
        {
            hash_f32(&mut h, f);
        }
    }
    if let Some(r) = scene.rect_light {
        1u8.hash(&mut h);
        r.shadows.hash(&mut h);
        for f in r
            .position
            .into_iter()
            .chain(r.target)
            .chain(r.size)
            .chain(r.color)
            .chain([r.radiance])
        {
            hash_f32(&mut h, f);
        }
    } else {
        0u8.hash(&mut h);
    }
    h.finish()
}

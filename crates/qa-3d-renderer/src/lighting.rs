use glam::{Mat4, Vec3};
use qa_3d_core::{Environment, RectLight};
use wgpu::util::DeviceExt;

pub(super) struct Maps {
    pub id: u64,
    pub environment: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub rect_depth: wgpu::TextureView,
}

impl Maps {
    pub fn new(device: &wgpu::Device) -> Self {
        let view = |label, format, width, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    format,
                    size: wgpu::Extent3d {
                        width,
                        height: width,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let sampled = wgpu::TextureUsages::TEXTURE_BINDING;
        Self {
            id: 0,
            environment: view("empty_env", wgpu::TextureFormat::Rgba16Float, 1, sampled),
            rect_depth: view(
                "rect_depth",
                wgpu::TextureFormat::Depth32Float,
                1536,
                sampled | wgpu::TextureUsages::RENDER_ATTACHMENT,
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("longitude_wrap"),
                address_mode_u: wgpu::AddressMode::Repeat,
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        env: Option<&Environment>,
    ) -> bool {
        let Some(env) = env else { return false };
        if env.id == self.id {
            return false;
        }
        let tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("hdr_ggx"),
                size: wgpu::Extent3d {
                    width: env.width,
                    height: env.width / 2,
                    depth_or_array_layers: 1,
                },
                mip_level_count: env.levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&env.rgba16),
        );
        self.environment = tex.create_view(&Default::default());
        self.id = env.id;
        true
    }
}

#[derive(Default, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct Panel {
    pub vp: [[f32; 4]; 4],
    pub center_area: [f32; 4],
    pub normal_shadow: [f32; 4],
    pub emission: [f32; 4],
}

impl Panel {
    pub fn sample(light: Option<RectLight>, index: u32) -> Self {
        let Some(l) = light else {
            return Self::default();
        };
        let center = Vec3::from_array(l.position);
        let Some(n) = (Vec3::from_array(l.target) - center).try_normalize() else {
            return Self::default();
        };
        if l.radiance <= 0.0 || l.size.iter().any(|&s| s <= 0.0) {
            return Self::default();
        }
        let up = if n.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let right = n.cross(up).normalize();
        let vertical = right.cross(n);
        // Symmetric low-discrepancy points on the rectangle. The shadow camera
        // and the light integral must use exactly the same emitter position.
        let mut pos = center;
        if index != 0 {
            let k = index.div_ceil(2) as f32;
            let sign = if index % 2 == 1 { 1.0 } else { -1.0 };
            pos += sign
                * (right * l.size[0] * ((k * 0.7548777).fract() - 0.5)
                    + vertical * l.size[1] * ((k * 0.5698403).fract() - 0.5));
        }
        let proj = Mat4::perspective_rh(135f32.to_radians(), 1.0, 0.02, 100.0);
        let vp = proj * Mat4::look_to_rh(pos, n, vertical);
        Self {
            vp: vp.to_cols_array_2d(),
            center_area: pos.extend(l.size[0] * l.size[1]).to_array(),
            normal_shadow: n.extend(if l.shadows { 1.0 } else { 0.0 }).to_array(),
            emission: (Vec3::from_array(l.color) * l.radiance)
                .extend(0.0)
                .to_array(),
        }
    }
}

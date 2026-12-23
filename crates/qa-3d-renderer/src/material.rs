//! Cache GPU images separately from material combinations. A scene revision is
//! neither a unique asset ID nor evidence that image pixels have changed.
use crate::mips::{Kind, chain};
use qa_3d_core::{PbrMaterial, scene::TextureImage};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};
use wgpu::util::DeviceExt;

type ImageKey = (u64, Kind);
type Maps = [Option<ImageKey>; 5];

#[derive(Default)]
pub(super) struct Materials {
    white: Option<wgpu::TextureView>,
    images: HashMap<ImageKey, (wgpu::TextureView, bool)>,
    groups: HashMap<Maps, (wgpu::BindGroup, bool)>,
    // Slot -> (pixel fingerprint, opaque), shared between draws and ORM channels.
    slots: HashMap<u32, (u64, bool)>,
}

pub(super) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entries: [_; 6] = std::array::from_fn(|i| wgpu::BindGroupLayoutEntry {
        binding: i as u32,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: if i == 5 {
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
        } else {
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            }
        },
        count: None,
    });
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("qa_3d_material_layout"),
        entries: &entries,
    })
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &TextureImage,
    kind: Kind,
) -> wgpu::TextureView {
    let (width, height) = (image.width, image.height);
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("qa_3d_material_image"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: width.max(height).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if kind == Kind::Data {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                wgpu::TextureFormat::Rgba8UnormSrgb
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &chain(width, height, &image.rgba, kind),
    );
    tex.create_view(&Default::default())
}

impl Materials {
    pub fn begin(&mut self, first_sample: bool) {
        // Subsequent samples in one accumulation share the same scene signature.
        if first_sample {
            self.slots.clear();
        }
        for (_, used) in self.images.values_mut() {
            *used = false;
        }
        for (_, used) in self.groups.values_mut() {
            *used = false;
        }
    }

    pub fn finish(&mut self) {
        self.groups.retain(|_, (_, used)| *used);
        self.images.retain(|_, (_, used)| *used);
    }

    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        textures: &[TextureImage],
        mat: &PbrMaterial,
    ) -> (wgpu::BindGroup, [f32; 4]) {
        let maps = [
            (mat.base_color_tex, Kind::Albedo),
            (mat.normal_tex, Kind::Data),
            (mat.metallic_roughness_tex, Kind::Data),
            (mat.occlusion_tex, Kind::Data),
            (mat.emissive_tex, Kind::Srgb),
        ]
        .map(|(slot, kind)| {
            let slot = slot?;
            let image = textures.get(slot as usize)?;
            let (w, h) = (image.width, image.height);
            if w == 0
                || h == 0
                || w.max(h) > device.limits().max_texture_dimension_2d
                || image.rgba.len() as u64 != u64::from(w) * u64::from(h) * 4
            {
                return None;
            }
            let (hash, opaque) = *self.slots.entry(slot).or_insert_with(|| {
                let mut hasher = DefaultHasher::new();
                (w, h, &image.rgba).hash(&mut hasher);
                (
                    hasher.finish(),
                    image.rgba.chunks_exact(4).all(|p| p[3] == 255),
                )
            });
            let kind = if opaque && kind == Kind::Albedo {
                Kind::Srgb
            } else {
                kind
            };
            let key = (hash, kind);
            self.images
                .entry(key)
                .or_insert_with(|| (upload(device, queue, image, kind), true))
                .1 = true;
            Some(key)
        });
        let white: &wgpu::TextureView = self.white.get_or_insert_with(|| {
            upload(
                device,
                queue,
                &TextureImage {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                },
                Kind::Data,
            )
        });
        let (group, used) = self.groups.entry(maps).or_insert_with(|| {
            let entries: [_; 6] = std::array::from_fn(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: if i == 5 {
                    wgpu::BindingResource::Sampler(sampler)
                } else {
                    let view = maps[i].map(|k| &self.images[&k].0).unwrap_or(white);
                    wgpu::BindingResource::TextureView(view)
                },
            });
            (
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("qa_3d_material"),
                    layout,
                    entries: &entries,
                }),
                true,
            )
        });
        *used = true;
        let scale = if maps[1].is_some() {
            mat.normal_scale
        } else {
            0.0
        };
        let mask = maps
            .iter()
            .enumerate()
            .fold(0u32, |bits, (i, map)| bits | ((map.is_some() as u32) << i));
        (
            group.clone(),
            [
                scale,
                mat.occlusion_strength.clamp(0.0, 1.0),
                mask as f32,
                0.0,
            ],
        )
    }
}

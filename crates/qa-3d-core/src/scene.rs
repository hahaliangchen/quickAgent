//! Scene graph, PBR materials, lights, orbit camera, ray picking, and undo/redo history.

use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::math::{Aabb3, Ray3, Transform3D};
use crate::mesh::{
    MeshData, box_mesh, cone_mesh, cylinder_mesh, plane_mesh, sphere_mesh, torus_mesh,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadingMode {
    Wireframe,
    Clay,
    Material,
    Rendered,
}

impl Default for ShadingMode {
    fn default() -> Self {
        Self::Rendered
    }
}

impl ShadingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wireframe => "线框",
            Self::Clay => "白模",
            Self::Material => "材质",
            Self::Rendered => "写实光影",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            Self::Wireframe => 0,
            Self::Clay => 1,
            Self::Material => 2,
            Self::Rendered => 3,
        }
    }
}

/// Built-in procedural PBR material patterns evaluated directly in WGSL at 60 FPS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProceduralTex {
    None = 0,
    WoodOak = 1,
    OfficeCarpet = 2,
    Terracotta = 3,
    LeafVein = 4,
    ForestWallpaper = 5,
    FrostedWindow = 6,
    BrushedMetal = 7,
    Checkerboard = 8,
    MeshFabric = 9,
    Plaster = 10,
    Marble = 11,
    Leather = 12,
    LinenWeave = 13,
}

impl Default for ProceduralTex {
    fn default() -> Self {
        Self::None
    }
}

impl ProceduralTex {
    pub const ALL: [Self; 14] = [
        Self::None,
        Self::WoodOak,
        Self::OfficeCarpet,
        Self::Terracotta,
        Self::LeafVein,
        Self::ForestWallpaper,
        Self::FrostedWindow,
        Self::BrushedMetal,
        Self::Checkerboard,
        Self::MeshFabric,
        Self::Plaster,
        Self::Marble,
        Self::Leather,
        Self::LinenWeave,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "纯色",
            Self::WoodOak => "原木纹",
            Self::OfficeCarpet => "颗粒地毯",
            Self::Terracotta => "红陶土",
            Self::LeafVein => "植物叶脉",
            Self::ForestWallpaper => "森林壁纸",
            Self::FrostedWindow => "磨砂日光窗",
            Self::BrushedMetal => "拉丝金属",
            Self::Checkerboard => "棋盘格",
            Self::MeshFabric => "透气网布",
            Self::Plaster => "微水泥墙",
            Self::Marble => "洞石大理石",
            Self::Leather => "荔枝纹皮",
            Self::LinenWeave => "细织亚麻",
        }
    }

    pub fn id(self) -> u32 {
        self as u32
    }
}

/// Decoded RGBA8 texture image stored in a `Scene3D` (e.g. embedded in imported `.glb` assets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureImage {
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureChannel {
    BaseColor,
    Normal,
    MetallicRoughness,
    Occlusion,
    Emissive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneMapping {
    #[default]
    Aces,
    Agx,
    Neutral,
}

impl ToneMapping {
    pub fn label(self) -> &'static str {
        match self {
            Self::Aces => "ACES",
            Self::Agx => "AgX",
            Self::Neutral => "中性",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            Self::Aces => 0,
            Self::Agx => 1,
            Self::Neutral => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightingPreset {
    Daylight,
    Studio,
}

impl LightingPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Daylight => "日光工位",
            Self::Studio => "棚拍柔光",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportBackground {
    #[default]
    Sky,
    Transparent,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PbrMaterial {
    /// sRGB base color with linear alpha, in 0.0..=1.0.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Linear emissive multiplier.
    pub emissive: [f32; 3],
    pub tex: ProceduralTex,
    pub uv_scale: f32,
    pub uv_offset: [f32; 2],
    pub uv_rotation_deg: f32,
    /// Glass/dielectric optical transmission (0 = opaque, 1 = clear transmissive).
    pub transmission: f32,
    /// Index of refraction for transmissive surfaces and dielectric Fresnel (default 1.5).
    pub ior: f32,
    /// Brushed metal specular anisotropy (-1..=1, 0 = isotropic).
    pub anisotropy: f32,
    /// Tangent rotation for brushed anisotropy in degrees.
    pub anisotropy_rotation_deg: f32,
    /// Fabric/velvet grazing sheen strength (0..=1).
    pub sheen: f32,
    /// Fabric sheen tint in sRGB 0..=1.
    pub sheen_tint: [f32; 3],
    /// Optional index into `Scene3D::textures` for real imported image textures (`.glb`).
    pub base_color_tex: Option<u32>,
    pub normal_tex: Option<u32>,
    pub metallic_roughness_tex: Option<u32>,
    pub occlusion_tex: Option<u32>,
    pub emissive_tex: Option<u32>,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    /// Optional alpha cutout threshold (glTF `alphaMode: "MASK"`). `0.0` disables masking.
    pub alpha_cutoff: f32,
    /// Independent dielectric clearcoat layer intensity (0..=1, glTF `KHR_materials_clearcoat`).
    pub clearcoat: f32,
    /// Clearcoat layer surface roughness (0.02..=1.0).
    pub clearcoat_roughness: f32,
    /// Render both triangle faces (`true` by default for procedural/legacy scenes; glTF `doubleSided: false` enables back-face culling).
    #[serde(default = "default_true")]
    pub double_sided: bool,
    /// UV channel index (`0` = `TEXCOORD_0`, `1` = `TEXCOORD_1` / `mesh.uv1`) used to sample `occlusion_tex`.
    #[serde(default)]
    pub occlusion_uv_set: u8,
    /// Explicit alpha blending flag (glTF `alphaMode: "BLEND"`, including texture-alpha glass where `base_color[3] == 1.0`).
    #[serde(default)]
    pub alpha_blend: bool,
}

fn default_true() -> bool {
    true
}

impl Default for PbrMaterial {
    fn default() -> Self {
        Self {
            base_color: [0.76, 0.78, 0.80, 1.0],
            metallic: 0.0,
            roughness: 0.55,
            emissive: [0.0, 0.0, 0.0],
            tex: ProceduralTex::None,
            uv_scale: 1.0,
            uv_offset: [0.0, 0.0],
            uv_rotation_deg: 0.0,
            transmission: 0.0,
            ior: 1.5,
            anisotropy: 0.0,
            anisotropy_rotation_deg: 0.0,
            sheen: 0.0,
            sheen_tint: [0.95, 0.95, 0.97],
            base_color_tex: None,
            normal_tex: None,
            metallic_roughness_tex: None,
            occlusion_tex: None,
            emissive_tex: None,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
            alpha_cutoff: 0.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.08,
            double_sided: true,
            occlusion_uv_set: 0,
            alpha_blend: false,
        }
    }
}

impl PbrMaterial {
    /// Whether this material requires the alpha-blended transparent render pass.
    pub fn is_transparent(&self) -> bool {
        self.alpha_cutoff <= 0.0
            && (self.alpha_blend || self.transmission > 0.01 || self.base_color[3] < 0.995)
    }

    pub fn set_texture_slot(&mut self, channel: TextureChannel, slot: Option<u32>) {
        match channel {
            TextureChannel::BaseColor => self.base_color_tex = slot,
            TextureChannel::Normal => self.normal_tex = slot,
            TextureChannel::MetallicRoughness => self.metallic_roughness_tex = slot,
            TextureChannel::Occlusion => self.occlusion_tex = slot,
            TextureChannel::Emissive => self.emissive_tex = slot,
        }
    }

    /// Move asset-local texture indices into the destination scene's texture table.
    pub fn relocate_textures(&mut self, base: usize, count: usize) {
        for slot in [
            &mut self.base_color_tex,
            &mut self.normal_tex,
            &mut self.metallic_roughness_tex,
            &mut self.occlusion_tex,
            &mut self.emissive_tex,
        ] {
            *slot = slot
                .filter(|&i| (i as usize) < count)
                .and_then(|i| u32::try_from(base.checked_add(i as usize)?).ok());
        }
    }

    /// Remap asset-local texture indices using an explicit destination slot lookup table.
    pub fn remap_textures(&mut self, remap: &[u32]) {
        for slot in [
            &mut self.base_color_tex,
            &mut self.normal_tex,
            &mut self.metallic_roughness_tex,
            &mut self.occlusion_tex,
            &mut self.emissive_tex,
        ] {
            *slot = slot.and_then(|i| remap.get(i as usize).copied());
        }
    }

    pub fn solid(r: f32, g: f32, b: f32, metallic: f32, roughness: f32) -> Self {
        Self {
            base_color: [r, g, b, 1.0],
            metallic,
            roughness,
            ..Self::default()
        }
    }

    pub fn with_tex(mut self, tex: ProceduralTex, uv_scale: f32) -> Self {
        self.tex = tex;
        self.uv_scale = uv_scale;
        self
    }

    /// Transform raw mesh UV using the exact same pivot-centered rotation, scale, and offset
    /// formula used by both the WGPU fragment shader (`xform_uv`) and CPU path tracer (`eval_surface`).
    #[inline]
    pub fn transform_uv(&self, uv_in: [f32; 2]) -> [f32; 2] {
        let (sn, cs) = self.uv_rotation_deg.to_radians().sin_cos();
        let cx = uv_in[0] - 0.5;
        let cy = uv_in[1] - 0.5;
        let rx = cx * cs - cy * sn + 0.5;
        let ry = cx * sn + cy * cs + 0.5;
        [
            (rx * self.uv_scale + self.uv_offset[0]).rem_euclid(1.0),
            (ry * self.uv_scale + self.uv_offset[1]).rem_euclid(1.0),
        ]
    }

    pub fn with_emissive(mut self, r: f32, g: f32, b: f32) -> Self {
        self.emissive = [r, g, b];
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightKind {
    Directional,
    Point,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Light3D {
    pub name: String,
    pub kind: LightKind,
    /// For Directional: unit direction TOWARD the light source. For Point: world position.
    pub position_or_dir: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub cast_shadows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandardView {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
    Iso,
}

impl StandardView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Front => "前视",
            Self::Back => "后视",
            Self::Right => "右视",
            Self::Left => "左视",
            Self::Top => "顶视",
            Self::Bottom => "底视",
            Self::Iso => "等轴测",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera3D {
    pub target: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    pub fov_y_deg: f32,
    pub orthographic: bool,
    /// Equivalent 35mm full-frame focal length (24 mm sensor height).
    pub focal_length_mm: f32,
    /// Focus plane distance in meters for thin-lens depth of field.
    pub focus_distance: f32,
    /// Aperture f-number (0.0 disables depth of field for backward compatibility; 1.4..=22.0 enables DoF).
    pub f_stop: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            target: [0.05, 0.72, 0.05],
            yaw_deg: -36.0,
            pitch_deg: 21.0,
            distance: 3.75,
            fov_y_deg: 36.0,
            orthographic: false,
            focal_length_mm: 36.93,
            focus_distance: 3.75,
            f_stop: 0.0,
        }
    }
}

impl Camera3D {
    /// Synchronize vertical FOV from a 35mm full-frame focal length (24 mm sensor height).
    pub fn set_focal_length_mm(&mut self, mm: f32) {
        let clamped = mm.clamp(12.0, 200.0);
        self.focal_length_mm = clamped;
        self.fov_y_deg = (2.0 * (12.0 / clamped).atan()).to_degrees().clamp(6.8, 90.0);
    }

    pub fn sync_focal_from_fov(&mut self) {
        let half = (self.fov_y_deg.clamp(6.8, 90.0).to_radians() * 0.5).tan();
        if half > 1e-4 {
            self.focal_length_mm = (12.0 / half).clamp(12.0, 200.0);
        }
    }
    pub fn set_standard_view(&mut self, view: StandardView, orthographic: Option<bool>) {
        match view {
            StandardView::Front => {
                self.yaw_deg = 0.0;
                self.pitch_deg = 0.0;
                self.orthographic = orthographic.unwrap_or(true);
            }
            StandardView::Back => {
                self.yaw_deg = 180.0;
                self.pitch_deg = 0.0;
                self.orthographic = orthographic.unwrap_or(true);
            }
            StandardView::Right => {
                self.yaw_deg = 90.0;
                self.pitch_deg = 0.0;
                self.orthographic = orthographic.unwrap_or(true);
            }
            StandardView::Left => {
                self.yaw_deg = -90.0;
                self.pitch_deg = 0.0;
                self.orthographic = orthographic.unwrap_or(true);
            }
            StandardView::Top => {
                self.yaw_deg = 0.0;
                self.pitch_deg = 90.0;
                self.orthographic = orthographic.unwrap_or(true);
            }
            StandardView::Bottom => {
                self.yaw_deg = 0.0;
                self.pitch_deg = -90.0;
                self.orthographic = orthographic.unwrap_or(true);
            }
            StandardView::Iso => {
                self.yaw_deg = -36.0;
                self.pitch_deg = 21.0;
                self.orthographic = orthographic.unwrap_or(false);
            }
        }
    }

    pub fn eye(&self) -> Vec3 {
        if self.pitch_deg == 90.0 {
            return Vec3::from_array(self.target) + Vec3::Y * self.distance;
        }
        if self.pitch_deg == -90.0 {
            return Vec3::from_array(self.target) - Vec3::Y * self.distance;
        }
        let yaw = self.yaw_deg.to_radians();
        let pitch = self.pitch_deg.clamp(-85.0, 85.0).to_radians();
        let cp = pitch.cos();
        let offset = Vec3::new(
            self.distance * cp * yaw.sin(),
            self.distance * pitch.sin(),
            self.distance * cp * yaw.cos(),
        );
        Vec3::from_array(self.target) + offset
    }

    pub fn view_matrix(&self) -> Mat4 {
        let up = if self.pitch_deg == 90.0 {
            -Vec3::Z
        } else if self.pitch_deg == -90.0 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        Mat4::look_at_rh(self.eye(), Vec3::from_array(self.target), up)
    }

    pub fn proj_matrix(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(0.1);
        let near = (self.distance * 0.002).clamp(0.02, 2.0);
        let far = (self.distance * 15.0).max(120.0);
        if self.orthographic {
            let half_h = self.target_half_height();
            let half_w = half_h * aspect;
            Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, near, far)
        } else {
            Mat4::perspective_rh(self.fov_y_deg.to_radians(), aspect, near, far)
        }
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj_matrix(aspect) * self.view_matrix()
    }

    pub fn orbit(&mut self, dx_px: f32, dy_px: f32) {
        self.yaw_deg = (self.yaw_deg - dx_px * 0.42) % 360.0;
        self.pitch_deg = (self.pitch_deg + dy_px * 0.35).clamp(-85.0, 85.0);
    }

    pub fn pan(&mut self, dx_px: f32, dy_px: f32) {
        let eye = self.eye();
        let tgt = Vec3::from_array(self.target);
        let forward = (tgt - eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let scale = self.distance * 0.0016;
        let next = tgt - right * (dx_px * scale) + up * (dy_px * scale);
        self.target = next.to_array();
    }

    /// Visible half-height on the plane through the orbit target, in world units.
    fn target_half_height(&self) -> f32 {
        if self.orthographic {
            (self.distance * 0.42).max(0.2)
        } else {
            self.distance * (0.5 * self.fov_y_deg.to_radians()).tan()
        }
    }

    /// Move the target plane by the actual pointer displacement in logical pixels.
    pub fn pan_viewport(&mut self, dx: f32, dy: f32, height: f32) {
        let scale = 2.0 * self.target_half_height() / height.max(1.0);
        let delta = self
            .view_matrix()
            .transpose()
            .transform_vector3(Vec3::new(-dx, dy, 0.0));
        self.target = (Vec3::from_array(self.target) + delta * scale).to_array();
    }

    /// Keep the point under the cursor on the target plane fixed, including at zoom limits.
    pub fn zoom_at(&mut self, lines: f32, nx: f32, ny: f32, aspect: f32) {
        let before = self.target_half_height();
        self.zoom(lines);
        let shift = before - self.target_half_height();
        let ndc = Vec3::new((2.0 * nx - 1.0) * aspect.max(0.1), 1.0 - 2.0 * ny, 0.0);
        let offset = self.view_matrix().transpose().transform_vector3(ndc);
        self.target = (Vec3::from_array(self.target) + offset * shift).to_array();
    }

    /// Translate both the camera target and eye in camera-local space (forward / right / up).
    pub fn fly(&mut self, forward_units: f32, right_units: f32, up_units: f32) {
        let eye = self.eye();
        let tgt = Vec3::from_array(self.target);
        let forward = (tgt - eye).normalize_or_zero();
        let world_up = if self.pitch_deg == 90.0 {
            -Vec3::Z
        } else if self.pitch_deg == -90.0 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let right = forward.cross(world_up).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let step = (self.distance * 0.12).clamp(0.05, 4.0);
        let delta = (forward * forward_units + right * right_units + up * up_units) * step;
        self.target = (tgt + delta).to_array();
    }

    pub fn frame_bounds(&mut self, bounds: Aabb3, aspect: f32) {
        if !bounds.is_valid() || !bounds.min.is_finite() || !bounds.max.is_finite() {
            return;
        }
        let radius = (bounds.max - bounds.min).length() * 0.55;
        let narrow = aspect.clamp(0.1, 1.0);
        let fit = if self.orthographic {
            0.42 * narrow
        } else {
            let half_angle = (self.fov_y_deg.to_radians() * 0.5).tan() * narrow;
            half_angle.atan().sin()
        };
        self.target = bounds.center().to_array();
        self.distance = (radius / fit).clamp(0.15, 2500.0);
    }

    pub fn zoom(&mut self, wheel_delta: f32) {
        let factor = (1.0 - wheel_delta * 0.11).clamp(0.75, 1.32);
        self.distance = (self.distance * factor).clamp(0.15, 2500.0);
    }

    /// Build a world-space picking ray from normalized screen coords `nx, ny` in `0.0..=1.0`
    /// (`ny = 0` at top of viewport).
    pub fn screen_ray(&self, nx: f32, ny: f32, aspect: f32) -> Ray3 {
        let ndc_x = nx * 2.0 - 1.0;
        let ndc_y = 1.0 - ny * 2.0;
        let inv_vp = self.view_proj(aspect).inverse();
        let p_near = inv_vp * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
        let p_far = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        let near = p_near.truncate() / p_near.w.max(1e-6);
        let far = p_far.truncate() / p_far.w.max(1e-6);
        Ray3::new(near, far - near)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimitiveKind {
    Cube,
    Sphere,
    Cylinder,
    Cone,
    Torus,
    Plane,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneNode {
    pub id: u64,
    pub name: String,
    pub group: String,
    #[serde(default)]
    pub parent_id: Option<u64>,
    #[serde(default)]
    pub is_group: bool,
    pub transform: Transform3D,
    pub material: PbrMaterial,
    /// Optional shared material slot name in `Scene3D::shared_materials`; per-node `material` allows instance overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_slot: Option<String>,
    /// Optional procedural MaterialGraph reference in `Scene3D::material_graphs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_graph: Option<String>,
    /// Optional parametric GeometryGraph reference in `Scene3D::geometry_graphs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry_graph: Option<String>,
    /// Optional local AssetLibrary provenance (shared linked instance vs independent copy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_source: Option<crate::AssetLink>,
    /// Optional skeletal rig for non-destructive Linear Blend Skinning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skeleton: Option<crate::Skeleton>,
    /// Optional rigid-body simulation parameters (rest transform stays untouched by preview).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigid_body: Option<crate::RigidBody>,
    /// Evaluated mesh for every renderer, exporter and spatial query.
    pub mesh: MeshData,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<crate::StackItem>,
    #[serde(default, skip_serializing_if = "crate::model::Model::empty")]
    pub model: crate::model::Model,
    #[serde(skip)]
    pub(crate) uncut: Option<std::sync::Arc<MeshData>>,
    #[serde(skip)]
    pub(crate) source_mesh: Option<std::sync::Arc<MeshData>>,
    pub visible: bool,
    pub selectable: bool,
    pub cast_shadow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene3D {
    pub title: String,
    pub nodes: Vec<SceneNode>,
    #[serde(default)]
    pub pivot: crate::Pivot,
    #[serde(default)]
    pub snap_step: f32,
    #[serde(default)]
    pub snap_target: crate::SnapTarget,
    pub lights: Vec<Light3D>,
    #[serde(default)]
    pub textures: Vec<TextureImage>,
    pub camera: Camera3D,
    pub shading: ShadingMode,
    pub show_grid: bool,
    pub show_gizmo: bool,
    pub sky_top: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub ambient_intensity: f32,
    /// Apparent diameter of the primary directional light, in degrees.
    /// Zero selects a hard source. Older scenes keep the legacy ~0.018 rad radius.
    #[serde(default = "default_sun_diameter")]
    pub sun_diameter_deg: f32,
    #[serde(skip)]
    pub environment: Option<std::sync::Arc<crate::Environment>>,
    #[serde(default)]
    pub environment_yaw: f32,
    #[serde(default)]
    pub rect_light: Option<crate::RectLight>,
    #[serde(default)]
    pub bounce_strength: f32,
    /// Screen-space specular reflections, 0 disables the ray march.
    #[serde(default)]
    pub reflection_strength: f32,
    /// Exposure compensation in photographic stops (EV, 0.0 = 1.0x legacy brightness).
    #[serde(default)]
    pub exposure_ev: f32,
    /// Display tone mapping curve (defaults to ACES for legacy project compatibility).
    #[serde(default)]
    pub tone_mapping: ToneMapping,
    /// Exponential atmospheric distance fog density (0 = disabled).
    #[serde(default)]
    pub fog_density: f32,
    /// Linear-safe sRGB fog tint color.
    #[serde(default = "default_fog_color")]
    pub fog_color: [f32; 3],
    /// Render an infinite soft shadow-catching studio floor beneath the scene bounds.
    #[serde(default)]
    pub shadow_catcher: bool,
    /// Subtle photographic edge vignette intensity (0..=1).
    #[serde(default)]
    pub vignette: f32,
    /// Wide multi-ring bloom strength multiplier (0 = disabled, 1 = default).
    #[serde(default = "default_bloom_strength")]
    pub bloom_strength: f32,
    /// Warm/cool color temperature shift (-1 = cool blue, +1 = warm golden).
    #[serde(default)]
    pub color_temp: f32,
    /// Transparent background flag used during offscreen PNG exports (never serialized as persistent state).
    #[serde(skip)]
    pub transparent_background: bool,
    /// Reusable named PBR materials shared across instances (nodes may still override locally).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub shared_materials: std::collections::BTreeMap<String, PbrMaterial>,
    /// Reusable procedural material node graphs shared across linked instances.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub material_graphs: std::collections::BTreeMap<String, crate::MaterialGraph>,
    /// Reusable parametric geometry node graphs shared across linked instances.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub geometry_graphs: std::collections::BTreeMap<String, crate::GeometryGraph>,
    /// Shared animation timeline (node transforms, camera, lighting keyframes).
    #[serde(default, skip_serializing_if = "crate::Timeline::is_default_empty")]
    pub timeline: crate::Timeline,
    /// Deterministic rigid-body simulation settings.
    #[serde(default, skip_serializing_if = "crate::PhysicsConfig::is_default")]
    pub physics: crate::PhysicsConfig,
    #[serde(skip)]
    pub mesh_edit: Option<crate::MeshSelection>,
    pub selected_id: Option<u64>,
    #[serde(default)]
    pub secondary_ids: Vec<u64>,
    pub next_id: u64,
    pub revision: u64,
}

fn default_sun_diameter() -> f32 {
    0.95
}

fn default_fog_color() -> [f32; 3] {
    [0.76, 0.84, 0.92]
}

fn default_bloom_strength() -> f32 {
    1.0
}

impl Scene3D {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            nodes: Vec::new(),
            pivot: Default::default(),
            snap_step: 0.0,
            snap_target: Default::default(),
            textures: Vec::new(),
            lights: vec![
                Light3D {
                    name: "主日光 (Sun)".into(),
                    kind: LightKind::Directional,
                    position_or_dir: [-0.72, 0.58, 0.38],
                    color: [1.0, 0.97, 0.92],
                    intensity: 2.35,
                    cast_shadows: true,
                },
                Light3D {
                    name: "室内补光".into(),
                    kind: LightKind::Directional,
                    position_or_dir: [0.55, 0.65, 0.52],
                    color: [0.86, 0.91, 0.98],
                    intensity: 0.68,
                    cast_shadows: false,
                },
            ],
            camera: Camera3D::default(),
            shading: ShadingMode::Rendered,
            show_grid: false,
            show_gizmo: true,
            sky_top: [0.85, 0.90, 0.96],
            sky_horizon: [0.95, 0.95, 0.93],
            ambient_intensity: 0.42,
            sun_diameter_deg: default_sun_diameter(),
            environment: None,
            environment_yaw: 0.0,
            rect_light: None,
            bounce_strength: 0.0,
            reflection_strength: 0.8,
            exposure_ev: 0.0,
            tone_mapping: ToneMapping::default(),
            fog_density: 0.0,
            fog_color: default_fog_color(),
            shadow_catcher: false,
            vignette: 0.0,
            bloom_strength: default_bloom_strength(),
            color_temp: 0.0,
            transparent_background: false,
            shared_materials: std::collections::BTreeMap::new(),
            material_graphs: std::collections::BTreeMap::new(),
            geometry_graphs: std::collections::BTreeMap::new(),
            timeline: crate::Timeline::default(),
            physics: crate::PhysicsConfig::default(),
            mesh_edit: None,
            selected_id: None,
            secondary_ids: Vec::new(),
            next_id: 1,
            revision: 1,
        }
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn apply_lighting_preset(&mut self, preset: LightingPreset) {
        match preset {
            LightingPreset::Daylight => {
                self.lights = vec![
                    Light3D {
                        name: "主日光 (Sun)".into(),
                        kind: LightKind::Directional,
                        position_or_dir: [-0.72, 0.58, 0.38],
                        color: [1.0, 0.96, 0.90],
                        intensity: 2.60,
                        cast_shadows: true,
                    },
                    Light3D {
                        name: "天光补光".into(),
                        kind: LightKind::Directional,
                        position_or_dir: [0.55, 0.65, 0.52],
                        color: [0.84, 0.91, 1.0],
                        intensity: 0.62,
                        cast_shadows: false,
                    },
                    Light3D {
                        name: "背侧轮廓补光".into(),
                        kind: LightKind::Directional,
                        position_or_dir: [0.25, 0.35, -0.85],
                        color: [0.92, 0.94, 0.98],
                        intensity: 0.28,
                        cast_shadows: false,
                    },
                ];
                self.sun_diameter_deg = 0.95;
                self.ambient_intensity = 0.44;
                self.bounce_strength = 0.35;
                self.reflection_strength = 0.85;
                self.rect_light = None;
                self.sky_top = [0.82, 0.89, 0.97];
                self.sky_horizon = [0.96, 0.95, 0.92];
            }
            LightingPreset::Studio => {
                self.lights = vec![
                    Light3D {
                        name: "棚拍主柔光".into(),
                        kind: LightKind::Directional,
                        position_or_dir: [-0.45, 0.72, 0.52],
                        color: [0.98, 0.97, 0.96],
                        intensity: 1.15,
                        cast_shadows: true,
                    },
                    Light3D {
                        name: "棚拍冷色轮廓光".into(),
                        kind: LightKind::Directional,
                        position_or_dir: [0.75, 0.58, -0.68],
                        color: [0.82, 0.90, 1.0],
                        intensity: 1.05,
                        cast_shadows: false,
                    },
                    Light3D {
                        name: "棚拍柔和辅光".into(),
                        kind: LightKind::Directional,
                        position_or_dir: [0.65, 0.32, 0.72],
                        color: [0.95, 0.94, 0.92],
                        intensity: 0.42,
                        cast_shadows: false,
                    },
                ];
                self.sun_diameter_deg = 6.5;
                self.ambient_intensity = 0.24;
                self.bounce_strength = 0.40;
                self.reflection_strength = 0.92;
                self.rect_light = Some(crate::RectLight {
                    position: [-1.15, 2.05, 1.35],
                    target: [0.0, 0.72, 0.0],
                    size: [1.35, 0.95],
                    color: [1.0, 0.98, 0.95],
                    radiance: 14.5,
                    shadows: true,
                });
                self.sky_top = [0.16, 0.17, 0.20];
                self.sky_horizon = [0.28, 0.30, 0.34];
            }
        }
        self.bump_revision();
    }

    pub fn add_node(
        &mut self,
        name: impl Into<String>,
        group: impl Into<String>,
        transform: Transform3D,
        material: PbrMaterial,
        mesh: MeshData,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.nodes.push(SceneNode {
            id,
            name: name.into(),
            group: group.into(),
            is_group: false,
            parent_id: None,
            transform,
            material,
            material_slot: None,
            material_graph: None,
            geometry_graph: None,
            asset_source: None,
            skeleton: None,
            rigid_body: None,
            mesh,
            modifiers: Vec::new(),
            model: Default::default(),
            uncut: None,
            source_mesh: None,
            visible: true,
            selectable: true,
            cast_shadow: true,
        });
        self.bump_revision();
        id
    }

    pub fn add_primitive(&mut self, kind: PrimitiveKind) -> u64 {
        let (name, mesh, pos_y, mat) = match kind {
            PrimitiveKind::Cube => (
                "立方体",
                box_mesh(0.6, 0.6, 0.6),
                0.3,
                PbrMaterial::solid(0.76, 0.78, 0.82, 0.0, 0.45),
            ),
            PrimitiveKind::Sphere => (
                "球体",
                sphere_mesh(0.35, 32, 20),
                0.35,
                PbrMaterial::solid(0.86, 0.42, 0.28, 0.05, 0.32),
            ),
            PrimitiveKind::Cylinder => (
                "圆柱体",
                cylinder_mesh(0.28, 0.28, 0.7, 28),
                0.35,
                PbrMaterial::solid(0.32, 0.56, 0.72, 0.15, 0.35),
            ),
            PrimitiveKind::Cone => (
                "圆锥体",
                cone_mesh(0.32, 0.72, 28),
                0.36,
                PbrMaterial::solid(0.88, 0.66, 0.26, 0.0, 0.42),
            ),
            PrimitiveKind::Torus => (
                "圆环",
                torus_mesh(0.34, 0.11, 32, 18),
                0.35,
                PbrMaterial::solid(0.30, 0.68, 0.48, 0.2, 0.28),
            ),
            PrimitiveKind::Plane => (
                "平面",
                plane_mesh(2.4, 2.4, 4.0),
                0.01,
                PbrMaterial::solid(0.82, 0.82, 0.82, 0.0, 0.75)
                    .with_tex(ProceduralTex::Checkerboard, 4.0),
            ),
        };
        let n = self.nodes.len() + 1;
        let id = self.add_node(
            format!("{name} #{n}"),
            "新建物体",
            Transform3D::from_pos(0.0, pos_y, 0.0),
            mat,
            mesh,
        );
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.model.primitive = Some(crate::ParametricPrimitive::from_kind(kind));
        }
        self.select_one(Some(id));
        id
    }

    /// Add a revolved lathe vessel from 2D `(radius, y)` profile points.
    pub fn add_lathe(
        &mut self,
        profile: Vec<[f32; 2]>,
        segments: u32,
        position: Option<[f32; 3]>,
    ) -> anyhow::Result<u64> {
        let prim = crate::ParametricPrimitive::Lathe { profile, segments };
        let mesh = prim.build_mesh()?;
        let n = self.nodes.len() + 1;
        let transform = match position {
            Some([x, y, z]) => Transform3D::from_pos(x, y, z),
            None => Transform3D::from_pos(0.0, 0.0, 0.0),
        };
        let id = self.add_node(
            format!("旋压器皿 #{n}"),
            "新建物体",
            transform,
            PbrMaterial::solid(0.90, 0.87, 0.82, 0.0, 0.42),
            mesh,
        );
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.model.primitive = Some(prim);
        }
        self.select_one(Some(id));
        Ok(id)
    }

    /// Append imported or asset-library textures into `self.textures`, reusing existing
    /// identical `(width, height, rgba)` slots so repeated imports/instances never duplicate RAM.
    /// Returns a mapping from incoming texture index to destination `self.textures` slot index.
    pub fn append_dedup_textures(&mut self, incoming: Vec<TextureImage>) -> Vec<u32> {
        let mut remap = Vec::with_capacity(incoming.len());
        for tex in incoming {
            if let Some(existing) = self.textures.iter().position(|t| {
                t.width == tex.width && t.height == tex.height && t.rgba == tex.rgba
            }) {
                remap.push(existing as u32);
            } else {
                let slot = self.textures.len() as u32;
                self.textures.push(tex);
                remap.push(slot);
            }
        }
        remap
    }

    /// Decode a local PNG/JPEG/WebP image into `self.textures` (clamped to 2048px max dim,
    /// deduplicated against identical existing textures) and return its texture slot index.
    pub fn load_image_texture_from_path(&mut self, path: &std::path::Path) -> anyhow::Result<u32> {
        use anyhow::{Context, ensure};
        let meta = std::fs::metadata(path)
            .with_context(|| format!("无法读取贴图文件：{}", path.display()))?;
        ensure!(meta.is_file(), "贴图路径不是常规文件");
        ensure!(meta.len() <= 32 * 1024 * 1024, "贴图文件超过 32 MB 上限");
        let img = image::open(path)
            .with_context(|| format!("解码贴图失败（支持 PNG/JPEG/WebP）：{}", path.display()))?;
        let max_dim = 2048u32;
        let img = if img.width() > max_dim || img.height() > max_dim {
            img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let bytes = rgba.into_raw();
        if let Some(existing) = self.textures.iter().position(|t| {
            t.width == width && t.height == height && t.rgba == bytes
        }) {
            return Ok(existing as u32);
        }
        ensure!(self.textures.len() < 128, "场景贴图数量已达上限（128 张）");
        let slot = self.textures.len() as u32;
        self.textures.push(TextureImage {
            width,
            height,
            rgba: bytes,
        });
        Ok(slot)
    }

    /// Selection order is stable; the last item is the active inspector target.
    pub fn selected_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.secondary_ids.iter().copied().chain(self.selected_id)
    }

    pub fn is_selected(&self, id: u64) -> bool {
        self.selected_id == Some(id) || self.secondary_ids.contains(&id)
    }

    pub fn select_one(&mut self, id: Option<u64>) {
        self.mesh_edit = None;
        self.secondary_ids.clear();
        self.selected_id = id;
    }

    pub fn toggle_selection(&mut self, id: u64) {
        self.mesh_edit = None;
        if self.selected_id == Some(id) {
            self.selected_id = self.secondary_ids.pop();
        } else if let Some(i) = self.secondary_ids.iter().position(|&other| other == id) {
            self.secondary_ids.remove(i);
        } else if let Some(old) = self.selected_id.replace(id) {
            self.secondary_ids.push(old);
        }
    }

    pub fn select_matching(&mut self, extend: bool, test: impl Fn(&SceneNode) -> bool) {
        self.mesh_edit = None;
        let mut ids = if extend {
            self.selected_ids().collect()
        } else {
            Vec::new()
        };
        for n in self.visible_meshes().filter(|n| n.selectable && test(n)) {
            if !extend || !self.is_selected(n.id) {
                ids.push(n.id);
            }
        }
        self.selected_id = ids.pop();
        self.secondary_ids = ids;
    }

    pub fn selection_bounds(&self) -> Option<Aabb3> {
        let mut bounds = Aabb3::empty();
        for row in self.tree_rows() {
            let n = row.node;
            if row.visible && row.selected_root.is_some() && !n.is_group {
                bounds.merge(&n.mesh.aabb.transformed(n.transform.matrix()));
            }
        }
        bounds.is_valid().then_some(bounds)
    }

    pub fn selected_node(&self) -> Option<&SceneNode> {
        let id = self.selected_id?;
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn selected_node_mut(&mut self) -> Option<&mut SceneNode> {
        let id = self.selected_id?;
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn pick_node(&self, nx: f32, ny: f32, aspect: f32) -> Option<u64> {
        self.pick_surface_uv(nx, ny, aspect).map(|(id, _)| id)
    }

    /// Pick the nearest visible mesh surface under normalized viewport `(nx, ny)` and return
    /// `(node_id, [u, v])` in the material's transformed texture UV space (matching `shaders.wgsl::xform_uv`).
    pub fn pick_surface_uv(&self, nx: f32, ny: f32, aspect: f32) -> Option<(u64, [f32; 2])> {
        self.pick_surface_uv_island(nx, ny, aspect)
            .map(|(id, uv, _)| (id, uv))
    }

    /// Pick the nearest visible mesh surface returning `(node_id, transformed_uv, uv_island_id)`.
    /// The UV island ID is derived topologically from connected `(pos, uv)` mesh edges so 3D brush
    /// strokes never bleed across distinct UV islands or break during fast same-island drags.
    pub fn pick_surface_uv_island(&self, nx: f32, ny: f32, aspect: f32) -> Option<(u64, [f32; 2], u32)> {
        let ray = self.camera.screen_ray(nx, ny, aspect);
        let mut best: Option<(f32, u64, [f32; 2], usize)> = None;
        for node in self.visible_meshes() {
            if !node.selectable {
                continue;
            }
            let model = node.transform.matrix();
            if let Some((t, uv, tri_idx)) = node.mesh.intersect_ray_world_hit(&ray, model) {
                if best.is_none_or(|(bt, _, _, _)| t < bt) {
                    let mapped = node.material.transform_uv(uv);
                    best = Some((t, node.id, mapped, tri_idx));
                }
            }
        }
        let (_, id, uv, tri_idx) = best?;
        let island_id = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.mesh.compute_uv_islands())
            .and_then(|islands| islands.get(tri_idx).copied())
            .unwrap_or(0);
        Some((id, uv, island_id))
    }

    pub fn total_stats(&self) -> (usize, usize, usize) {
        let mut verts = 0usize;
        let mut tris = 0usize;
        let mut vis = 0usize;
        for n in self.visible_meshes() {
            vis += 1;
            verts += n.mesh.vertices.len();
            tris += n.mesh.triangle_count();
        }
        (vis, verts, tris)
    }

    pub fn scene_aabb(&self) -> Aabb3 {
        let mut out = Aabb3::empty();
        for n in self.visible_meshes() {
            out.merge(&n.mesh.aabb.transformed(n.transform.matrix()));
        }
        out
    }

    /// Convert a grayscale height/bump image into a tangent-space normal map (`RGBA8`, OpenGL +Y)
    /// using a 3×3 Sobel filter and append it to `self.textures`.
    pub fn load_height_as_normal_texture(
        &mut self,
        path: &std::path::Path,
        bump_strength: f32,
    ) -> anyhow::Result<u32> {
        use anyhow::{Context, ensure};
        let meta = std::fs::metadata(path)
            .with_context(|| format!("无法读取高度图文件：{}", path.display()))?;
        ensure!(meta.len() <= 32 * 1024 * 1024, "高度图文件不能超过 32 MB");
        let img = image::open(path)
            .with_context(|| format!("无法解码高度图：{}", path.display()))?;
        let rgba_img = if img.width() > 2048 || img.height() > 2048 {
            img.resize(2048, 2048, image::imageops::FilterType::Triangle)
                .to_rgba8()
        } else {
            img.to_rgba8()
        };
        let w = rgba_img.width() as usize;
        let h = rgba_img.height() as usize;
        ensure!(w > 1 && h > 1, "高度图尺寸至少需要 2×2");
        let src = rgba_img.as_raw();
        let luma = |x: usize, y: usize| -> f32 {
            let i = (y * w + x) * 4;
            (0.2126 * src[i] as f32 + 0.7152 * src[i + 1] as f32 + 0.0722 * src[i + 2] as f32) / 255.0
        };
        let strength = bump_strength.clamp(0.1, 20.0);
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let ym = y.saturating_sub(1);
            let yp = (y + 1).min(h - 1);
            for x in 0..w {
                let xm = x.saturating_sub(1);
                let xp = (x + 1).min(w - 1);
                let tl = luma(xm, ym);
                let t = luma(x, ym);
                let tr = luma(xp, ym);
                let l = luma(xm, y);
                let r = luma(xp, y);
                let bl = luma(xm, yp);
                let b = luma(x, yp);
                let br = luma(xp, yp);
                let dx = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
                let dy = (bl + 2.0 * b + br) - (tl + 2.0 * t + tr);
                let n = Vec3::new(-dx * strength, dy * strength, 1.0).normalize_or_zero();
                out.push(((n.x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
                out.push(((n.y * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
                out.push(((n.z * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
                out.push(255);
            }
        }
        let slot = u32::try_from(self.textures.len()).map_err(|_| anyhow::anyhow!("纹理数量已达上限"))?;
        self.textures.push(TextureImage {
            width: w as u32,
            height: h as u32,
            rgba: out,
        });
        Ok(slot)
    }

    /// Export a transparent PNG wireframe template of the active node's UV triangles,
    /// ready to open in the 2D Design (`design`) studio as a painting guide layer.
    pub fn export_uv_template_png(&self, out_path: &std::path::Path, size: u32) -> anyhow::Result<String> {
        use anyhow::{Context, ensure};
        let node = self
            .selected_node()
            .filter(|n| !n.is_group && !n.mesh.indices.is_empty())
            .context("请先选中一个网格对象")?;
        let dim = size.clamp(256, 4096) as i32;
        let mut buf = vec![0u8; (dim * dim * 4) as usize];
        let plot = |buf: &mut [u8], x: i32, y: i32, col: [u8; 4]| {
            if x >= 0 && y >= 0 && x < dim && y < dim {
                let i = ((y * dim + x) * 4) as usize;
                buf[i] = col[0];
                buf[i + 1] = col[1];
                buf[i + 2] = col[2];
                buf[i + 3] = buf[i + 3].max(col[3]);
            }
        };
        let draw_line = |buf: &mut [u8], a: [f32; 2], b: [f32; 2], col: [u8; 4]| {
            let x0 = (a[0].rem_euclid(1.0) * (dim - 1) as f32).round() as i32;
            let y0 = (a[1].rem_euclid(1.0) * (dim - 1) as f32).round() as i32;
            let x1 = (b[0].rem_euclid(1.0) * (dim - 1) as f32).round() as i32;
            let y1 = (b[1].rem_euclid(1.0) * (dim - 1) as f32).round() as i32;
            let dx = (x1 - x0).abs();
            let dy = (y1 - y0).abs();
            let steps = dx.max(dy).max(1);
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let x = (x0 as f32 + (x1 - x0) as f32 * t).round() as i32;
                let y = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32;
                plot(buf, x, y, col);
            }
        };
        let border = [110, 140, 165, 96];
        for i in 0..dim {
            plot(&mut buf, i, 0, border);
            plot(&mut buf, i, dim - 1, border);
            plot(&mut buf, 0, i, border);
            plot(&mut buf, dim - 1, i, border);
        }
        let wire = [22, 198, 178, 220];
        let verts = &node.mesh.vertices;
        for tri in node.mesh.indices.chunks_exact(3) {
            let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if i0 >= verts.len() || i1 >= verts.len() || i2 >= verts.len() {
                continue;
            }
            draw_line(&mut buf, verts[i0].uv, verts[i1].uv, wire);
            draw_line(&mut buf, verts[i1].uv, verts[i2].uv, wire);
            draw_line(&mut buf, verts[i2].uv, verts[i0].uv, wire);
        }
        ensure!(!buf.is_empty(), "UV 模板生成失败");
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let img = image::RgbaImage::from_raw(dim as u32, dim as u32, buf)
            .context("无法封装 UV 模板图像")?;
        img.save_with_format(out_path, image::ImageFormat::Png)
            .with_context(|| format!("写入 UV 模板失败：{}", out_path.display()))?;
        Ok(crate::math::normalize_portable_path(out_path))
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;

    #[test]
    fn pan_tracks_pixels_and_zoom_preserves_cursor_anchor() {
        for orthographic in [false, true] {
            let mut cam = Camera3D {
                orthographic,
                ..Default::default()
            };
            let aspect = 1.6;
            let world = Vec3::from_array(cam.target);
            cam.pan_viewport(160.0, -50.0, 500.0);
            let projected = cam.view_proj(aspect).project_point3(world);
            assert!((projected.x - 0.4).abs() < 1e-5);
            assert!((projected.y - 0.2).abs() < 1e-5);
            for lines in [1.0, -2.0, 2.0, 1.0] {
                cam.zoom_at(lines, 0.7, 0.4, aspect);
                let after = cam.view_proj(aspect).project_point3(world);
                assert!((after.x - projected.x).abs() < 1e-5);
                assert!((after.y - projected.y).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn frame_selected_keeps_orientation_and_fits_portrait_views() {
        let bounds = Aabb3 {
            min: Vec3::new(1.0, -0.2, 0.0),
            max: Vec3::new(2.0, 1.0, 1.0),
        };
        for orthographic in [false, true] {
            let mut cam = Camera3D {
                orthographic,
                ..Default::default()
            };
            let pose = (cam.yaw_deg, cam.pitch_deg);
            cam.frame_bounds(bounds, 0.5);
            assert_eq!(cam.target, bounds.center().to_array());
            assert_eq!(pose, (cam.yaw_deg, cam.pitch_deg));
            for p in [bounds.min, bounds.max] {
                let clip = cam.view_proj(0.5).project_point3(p);
                assert!(clip.x.abs() < 1.0 && clip.y.abs() < 1.0);
            }
        }
    }

    #[test]
    fn append_dedup_textures_reuses_identical_slots_and_remaps_materials() {
        let mut scene = Scene3D::new("dedup");
        let tex_a = TextureImage {
            width: 2,
            height: 1,
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
        };
        let tex_b = TextureImage {
            width: 1,
            height: 1,
            rgba: vec![128, 128, 255, 255],
        };
        let r1 = scene.append_dedup_textures(vec![tex_a.clone(), tex_b.clone()]);
        assert_eq!(r1, vec![0, 1]);
        assert_eq!(scene.textures.len(), 2);

        let tex_c = TextureImage {
            width: 1,
            height: 1,
            rgba: vec![0, 255, 0, 255],
        };
        let r2 = scene.append_dedup_textures(vec![tex_b.clone(), tex_c.clone(), tex_a.clone()]);
        assert_eq!(r2, vec![1, 2, 0]);
        assert_eq!(scene.textures.len(), 3);

        let mut mat = PbrMaterial {
            base_color_tex: Some(2),
            normal_tex: Some(0),
            occlusion_tex: Some(1),
            ..Default::default()
        };
        mat.remap_textures(&r2);
        assert_eq!(mat.base_color_tex, Some(0));
        assert_eq!(mat.normal_tex, Some(1));
        assert_eq!(mat.occlusion_tex, Some(2));
    }
}

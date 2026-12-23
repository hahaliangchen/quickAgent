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
}

impl Default for ProceduralTex {
    fn default() -> Self {
        Self::None
    }
}

impl ProceduralTex {
    pub const ALL: [Self; 10] = [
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
    /// Optional index into `Scene3D::textures` for real imported image textures (`.glb`).
    pub base_color_tex: Option<u32>,
    pub normal_tex: Option<u32>,
    pub metallic_roughness_tex: Option<u32>,
    pub occlusion_tex: Option<u32>,
    pub emissive_tex: Option<u32>,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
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
            base_color_tex: None,
            normal_tex: None,
            metallic_roughness_tex: None,
            occlusion_tex: None,
            emissive_tex: None,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
        }
    }
}

impl PbrMaterial {
    /// Move asset-local texture indices into the destination scene's texture table.
    pub fn relocate_textures(&mut self, base: usize, count: usize) {
        for slot in [
            &mut self.base_color_tex, &mut self.normal_tex, &mut self.metallic_roughness_tex,
            &mut self.occlusion_tex, &mut self.emissive_tex,
        ] {
            *slot = slot.filter(|&i| (i as usize) < count)
                .and_then(|i| u32::try_from(base.checked_add(i as usize)?).ok());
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera3D {
    pub target: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    pub fov_y_deg: f32,
    pub orthographic: bool,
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
        }
    }
}

impl Camera3D {
    pub fn eye(&self) -> Vec3 {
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
        Mat4::look_at_rh(self.eye(), Vec3::from_array(self.target), Vec3::Y)
    }

    pub fn proj_matrix(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(0.1);
        if self.orthographic {
            let half_h = (self.distance * 0.42).max(0.2);
            let half_w = half_h * aspect;
            Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, 0.05, 80.0)
        } else {
            Mat4::perspective_rh(self.fov_y_deg.to_radians(), aspect, 0.05, 80.0)
        }
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj_matrix(aspect) * self.view_matrix()
    }

    pub fn orbit(&mut self, dx_px: f32, dy_px: f32) {
        self.yaw_deg = (self.yaw_deg - dx_px * 0.42) % 360.0;
        self.pitch_deg = (self.pitch_deg + dy_px * 0.35).clamp(-82.0, 85.0);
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

    pub fn zoom(&mut self, wheel_delta: f32) {
        let factor = (1.0 - wheel_delta * 0.11).clamp(0.75, 1.32);
        self.distance = (self.distance * factor).clamp(0.45, 30.0);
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
    pub transform: Transform3D,
    pub material: PbrMaterial,
    pub mesh: MeshData,
    pub visible: bool,
    pub selectable: bool,
    pub cast_shadow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene3D {
    pub title: String,
    pub nodes: Vec<SceneNode>,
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
    pub selected_id: Option<u64>,
    pub next_id: u64,
    pub revision: u64,
}

fn default_sun_diameter() -> f32 {
    2.06
}

impl Scene3D {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            nodes: Vec::new(),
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
            selected_id: None,
            next_id: 1,
            revision: 1,
        }
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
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
            transform,
            material,
            mesh,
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
        self.selected_id = Some(id);
        id
    }

    pub fn duplicate_selected(&mut self) -> Option<u64> {
        let sel = self.selected_id?;
        let orig = self.nodes.iter().find(|n| n.id == sel)?.clone();
        let mut t = orig.transform;
        t.position[0] += 0.35;
        let id = self.add_node(
            format!("{} 副本", orig.name),
            orig.group,
            t,
            orig.material,
            orig.mesh,
        );
        self.selected_id = Some(id);
        Some(id)
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(sel) = self.selected_id else {
            return false;
        };
        let before = self.nodes.len();
        self.nodes.retain(|n| n.id != sel);
        if self.nodes.len() != before {
            self.selected_id = None;
            self.bump_revision();
            true
        } else {
            false
        }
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
        let ray = self.camera.screen_ray(nx, ny, aspect);
        let mut best: Option<(f32, u64)> = None;
        for node in &self.nodes {
            if !node.visible || !node.selectable {
                continue;
            }
            let model = node.transform.matrix();
            if let Some(t) = node.mesh.intersect_ray_world(&ray, model) {
                if best.is_none_or(|(bt, _)| t < bt) {
                    best = Some((t, node.id));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    pub fn total_stats(&self) -> (usize, usize, usize) {
        let mut verts = 0usize;
        let mut tris = 0usize;
        let mut vis = 0usize;
        for n in &self.nodes {
            if n.visible {
                vis += 1;
                verts += n.mesh.vertices.len();
                tris += n.mesh.triangle_count();
            }
        }
        (vis, verts, tris)
    }

    pub fn scene_aabb(&self) -> Aabb3 {
        let mut out = Aabb3::empty();
        for n in &self.nodes {
            if n.visible {
                out.merge(&n.mesh.aabb.transformed(n.transform.matrix()));
            }
        }
        out
    }
}

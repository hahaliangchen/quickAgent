//! Pure-Rust 3D core for QuickAgent 3D Studio & Lightweight Game Engine.

pub mod io_glb;
pub mod io_obj;
pub mod math;
pub mod mesh;
pub mod lighting;
pub use lighting::{Environment, RectLight};
pub mod presets;
pub mod scene;

pub use glam::Vec3;
pub use io_glb::{export_scene_glb, import_glb_meshes, import_glb_scene_assets};
pub use io_obj::{export_scene_obj_mtl, import_obj_meshes};
pub use math::{Aabb3, Ray3, Transform3D};
pub use mesh::{MeshData, Vertex3D};
pub use presets::{default_cube_scene, workstation_lab_scene};
pub use scene::{
    Camera3D, Light3D, LightKind, PbrMaterial, PrimitiveKind, ProceduralTex, Scene3D, SceneNode,
    ShadingMode,
};

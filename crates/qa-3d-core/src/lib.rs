//! Pure-Rust 3D core for QuickAgent 3D Studio & Lightweight Game Engine.

pub mod model;
pub mod polygon;
pub mod catmull;
pub mod boolean;
pub mod curve;
pub mod bevel;
pub mod diagnostics;
pub use diagnostics::{MeshDiagnostics, RepairOp, RepairPreview, apply_repair, diagnose_node, preview_repair};
pub mod eval_guard;
pub use eval_guard::{MAX_EVAL_CACHE_BYTES, eval_cache_stats, with_cancel_flag};
pub use model::{BooleanLink, Model, ParametricPrimitive};
pub mod edit;
pub mod topology;
pub use topology::{Element, MeshSelection, Topology};
pub mod hierarchy;
pub mod spatial;
pub use spatial::{Anchor, Measurement, PairDistance, Relation, SnapTarget};
pub use hierarchy::Pivot;
pub use edit::{Axis, Channel, Edit};
pub mod io_glb;
pub mod io_obj;
pub mod math;
pub mod mesh;
pub mod modifier;
pub use modifier::{Modifier, StackItem};
pub mod lighting;
pub use lighting::{Environment, RectLight};
pub mod presets;
pub mod scene;
pub mod uv;
pub use uv::UvProjection;

pub use glam::Vec3;
pub use io_glb::{export_scene_glb, import_glb_meshes, import_glb_scene_assets};
pub use io_obj::{export_scene_obj_mtl, import_obj_meshes};
pub use math::{Aabb3, Ray3, Transform3D};
pub use mesh::{MeshData, Vertex3D};
pub use presets::{default_cube_scene, workstation_lab_scene};
pub use scene::{
    Camera3D, ExportBackground, Light3D, LightKind, LightingPreset, PbrMaterial, PrimitiveKind,
    ProceduralTex, Scene3D, SceneNode, ShadingMode, StandardView, ToneMapping,
};

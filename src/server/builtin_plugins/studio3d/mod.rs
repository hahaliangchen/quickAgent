//! Built-in 3D Modeling Factory (建模工厂 / 3D Studio) plugin.
//! Shares `qa-3d-core` scene graph, procedural meshes, PBR materials, and GLB/OBJ I/O
//! with the desktop WGPU 3D viewport (`ActiveDock::Studio3D`) and live-syncs every edit.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Context, Result, bail, ensure};
use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};
use qa_3d_core::{
    Camera3D, Light3D, LightKind, MeshData, PbrMaterial, ProceduralTex, Scene3D, ShadingMode,
    Transform3D, Vec3, Vertex3D, default_cube_scene, export_scene_glb, export_scene_obj_mtl,
    import_glb_scene_assets, import_obj_meshes,
    mesh::{
        beveled_box_mesh, box_mesh, cone_mesh, curved_ergonomic_backrest_mesh,
        curved_seat_cushion_mesh, cylinder_mesh, lathe_mesh, leaf_blade_mesh, plane_mesh,
        sphere_mesh, torus_mesh, tube_mesh,
    },
    workstation_lab_scene,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    server::{
        ai_proxy::push_studio_action,
        builtin_plugins::ToolHandler,
        plugin_protocol::{NativeContributions, NativeTool, ToolPermission},
        skill_packages::{self, Package},
    },
    tools::file_edit::strip_verbatim_prefix,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Studio3DSnapshot {
    pub revision: u64,
    pub active_preset: String,
    pub current_file_path: Option<String>,
    pub notice: Option<String>,
    pub scene: Scene3D,
}

struct Studio3DStore {
    scene: Scene3D,
    active_preset: String,
    current_file_path: Option<String>,
    notice: Option<String>,
}

impl Default for Studio3DStore {
    fn default() -> Self {
        Self {
            scene: workstation_lab_scene(),
            active_preset: "workstation".into(),
            current_file_path: None,
            notice: None,
        }
    }
}

static GLOBAL_STUDIO3D: OnceLock<Mutex<Studio3DStore>> = OnceLock::new();

fn store() -> &'static Mutex<Studio3DStore> {
    GLOBAL_STUDIO3D.get_or_init(|| Mutex::new(Studio3DStore::default()))
}

pub fn snapshot() -> Studio3DSnapshot {
    let guard = store().lock().unwrap_or_else(|e| e.into_inner());
    Studio3DSnapshot {
        revision: guard.scene.revision,
        active_preset: guard.active_preset.clone(),
        current_file_path: guard.current_file_path.clone(),
        notice: guard.notice.clone(),
        scene: guard.scene.clone(),
    }
}

pub mod routes {
    use super::*;

    pub fn router() -> Router {
        Router::new().route("/api/studio3d/scene", get(get_scene).post(sync_scene))
    }

    async fn get_scene() -> impl IntoResponse {
        Json(snapshot())
    }

    async fn sync_scene(Json(input): Json<Studio3DSnapshot>) -> impl IntoResponse {
        let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
        guard.scene = input.scene;
        guard.active_preset = input.active_preset;
        guard.current_file_path = input.current_file_path;
        guard.notice = input.notice;
        (StatusCode::OK, Json(json!({ "ok": true, "revision": guard.scene.revision })))
    }
}

pub(crate) fn is_mutating_tool(name: &str) -> bool {
    matches!(name, "studio3d__export")
}

pub(super) fn package() -> Result<Package> {
    let handler: ToolHandler = Arc::new(|workspace, name, args| {
        Box::pin(async move {
            let root = workspace.root().to_path_buf();
            execute_tool(&root, &name, args).await
        })
    });
    let definitions: Vec<Value> = serde_json::from_str(include_str!("tools.json"))?;
    let tools = definitions
        .into_iter()
        .map(|definition| {
            let name = definition["name"]
                .as_str()
                .context("Studio3D tool has no name")?
                .to_owned();
            let permission = if is_mutating_tool(&name) {
                ToolPermission::WorkspaceWrite
            } else {
                ToolPermission::ReadOnly
            };
            Ok((
                name,
                NativeTool {
                    definition,
                    handler: handler.clone(),
                    permission,
                },
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let root = crate::resources::root();
    skill_packages::load_builtin(
        &root.join("src/server/builtin_plugins/studio3d"),
        Arc::new(NativeContributions {
            tools,
            frontend_entries: Vec::new(),
            on_unmount: None,
        }),
    )
}

fn notify_ui(action: &str, focus: bool, revision: u64, source: &str, notice: Option<&str>) {
    push_studio_action(
        "studio3d",
        action,
        json!({
            "focus": focus,
            "revision": revision,
            "source": source,
            "notice": notice,
        }),
    );
}

fn resolve_path(workspace_root: &Path, raw: &str) -> PathBuf {
    let clean = raw.trim().replace('\\', "/");
    let p = Path::new(&clean);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        workspace_root.join(p)
    }
}

fn clean_display(path: &Path) -> String {
    strip_verbatim_prefix(path).to_string_lossy().replace('\\', "/")
}

fn parse_f32_arr3(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    if a.len() < 3 {
        return None;
    }
    Some([
        a[0].as_f64()? as f32,
        a[1].as_f64()? as f32,
        a[2].as_f64()? as f32,
    ])
}

fn parse_scale(v: &Value) -> Option<[f32; 3]> {
    if let Some(s) = v.as_f64() {
        let s = (s as f32).clamp(0.001, 100.0);
        return Some([s, s, s]);
    }
    parse_f32_arr3(v).map(|[x, y, z]| {
        [
            x.clamp(0.001, 100.0),
            y.clamp(0.001, 100.0),
            z.clamp(0.001, 100.0),
        ]
    })
}

fn parse_color(v: &Value) -> Option<[f32; 4]> {
    if let Some(hex) = v.as_str() {
        let s = hex.trim().trim_start_matches('#');
        if s.len() == 6 || s.len() == 8 {
            let r = u8::from_str_radix(&s[0..2], 16).ok()? as f32 / 255.0;
            let g = u8::from_str_radix(&s[2..4], 16).ok()? as f32 / 255.0;
            let b = u8::from_str_radix(&s[4..6], 16).ok()? as f32 / 255.0;
            let a = if s.len() == 8 {
                u8::from_str_radix(&s[6..8], 16).ok()? as f32 / 255.0
            } else {
                1.0
            };
            return Some([r, g, b, a]);
        }
        return None;
    }
    let a = v.as_array()?;
    if a.len() < 3 {
        return None;
    }
    let mut r = a[0].as_f64()? as f32;
    let mut g = a[1].as_f64()? as f32;
    let mut b = a[2].as_f64()? as f32;
    let mut alpha = a.get(3).and_then(Value::as_f64).unwrap_or(1.0) as f32;
    if r > 1.0 || g > 1.0 || b > 1.0 {
        r = (r / 255.0).clamp(0.0, 1.0);
        g = (g / 255.0).clamp(0.0, 1.0);
        b = (b / 255.0).clamp(0.0, 1.0);
        if alpha > 1.0 {
            alpha = (alpha / 255.0).clamp(0.0, 1.0);
        }
    }
    Some([
        r.clamp(0.0, 1.0),
        g.clamp(0.0, 1.0),
        b.clamp(0.0, 1.0),
        alpha.clamp(0.0, 1.0),
    ])
}

fn parse_tex(name: &str) -> ProceduralTex {
    match name.trim().to_ascii_lowercase().as_str() {
        "wood_oak" | "wood" | "oak" => ProceduralTex::WoodOak,
        "office_carpet" | "carpet" => ProceduralTex::OfficeCarpet,
        "terracotta" | "clay" => ProceduralTex::Terracotta,
        "leaf_vein" | "leaf" => ProceduralTex::LeafVein,
        "forest_wallpaper" | "wallpaper" => ProceduralTex::ForestWallpaper,
        "frosted_window" | "window" | "glass" => ProceduralTex::FrostedWindow,
        "brushed_metal" | "metal" => ProceduralTex::BrushedMetal,
        "checkerboard" | "checker" => ProceduralTex::Checkerboard,
        "mesh_fabric" | "fabric" => ProceduralTex::MeshFabric,
        _ => ProceduralTex::None,
    }
}

fn parse_shading(name: &str) -> Option<ShadingMode> {
    match name.trim().to_ascii_lowercase().as_str() {
        "wireframe" => Some(ShadingMode::Wireframe),
        "clay" => Some(ShadingMode::Clay),
        "material" => Some(ShadingMode::Material),
        "rendered" | "pbr" => Some(ShadingMode::Rendered),
        _ => None,
    }
}

fn apply_material(mat: &mut PbrMaterial, spec: &Value) {
    let Some(obj) = spec.as_object() else {
        return;
    };
    if let Some(col) = obj
        .get("color")
        .or_else(|| obj.get("base_color"))
        .and_then(parse_color)
    {
        mat.base_color = col;
    }
    if let Some(m) = obj.get("metallic").and_then(Value::as_f64) {
        mat.metallic = (m as f32).clamp(0.0, 1.0);
    }
    if let Some(r) = obj.get("roughness").and_then(Value::as_f64) {
        mat.roughness = (r as f32).clamp(0.04, 1.0);
    }
    if let Some(e) = obj.get("emissive").and_then(parse_f32_arr3) {
        mat.emissive = e;
    }
    if let Some(tex) = obj.get("tex").and_then(Value::as_str) {
        mat.tex = parse_tex(tex);
    }
    if let Some(uv) = obj.get("uv_scale").and_then(Value::as_f64) {
        mat.uv_scale = (uv as f32).clamp(0.05, 64.0);
    }
}

fn apply_camera(cam: &mut Camera3D, spec: &Value) {
    let Some(obj) = spec.as_object() else {
        return;
    };
    if let Some(t) = obj.get("target").and_then(parse_f32_arr3) {
        cam.target = t;
    }
    if let Some(v) = obj.get("yaw_deg").and_then(Value::as_f64) {
        cam.yaw_deg = v as f32;
    }
    if let Some(v) = obj.get("pitch_deg").and_then(Value::as_f64) {
        cam.pitch_deg = (v as f32).clamp(-82.0, 85.0);
    }
    if let Some(v) = obj.get("distance").and_then(Value::as_f64) {
        cam.distance = (v as f32).clamp(0.3, 40.0);
    }
    if let Some(v) = obj.get("fov_y_deg").and_then(Value::as_f64) {
        cam.fov_y_deg = (v as f32).clamp(15.0, 90.0);
    }
    if let Some(v) = obj.get("orthographic").and_then(Value::as_bool) {
        cam.orthographic = v;
    }
}

fn build_mesh_from_spec(spec: &Value) -> Result<MeshData> {
    let kind = spec["kind"]
        .as_str()
        .context("object missing `kind`")?
        .trim()
        .to_ascii_lowercase();
    let dims = spec
        .get("size")
        .and_then(parse_f32_arr3)
        .unwrap_or([
            spec.get("sx").or_else(|| spec.get("width")).and_then(Value::as_f64).unwrap_or(0.5) as f32,
            spec.get("sy").or_else(|| spec.get("height")).and_then(Value::as_f64).unwrap_or(0.5) as f32,
            spec.get("sz").or_else(|| spec.get("depth")).and_then(Value::as_f64).unwrap_or(0.5) as f32,
        ]);
    let segs = spec
        .get("segs")
        .and_then(Value::as_u64)
        .unwrap_or(28)
        .clamp(4, 96) as u32;
    match kind.as_str() {
        "box" | "cube" => Ok(box_mesh(
            dims[0].max(0.002),
            dims[1].max(0.002),
            dims[2].max(0.002),
        )),
        "beveled_box" => {
            let min_dim = dims[0].min(dims[1]).min(dims[2]).max(0.002);
            let bevel = spec
                .get("bevel")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or((min_dim * 0.12).min(0.02))
                .clamp(0.0005, min_dim * 0.45);
            let bsegs = spec
                .get("segs")
                .and_then(Value::as_u64)
                .unwrap_or(3)
                .clamp(1, 8) as u32;
            Ok(beveled_box_mesh(
                dims[0].max(0.002),
                dims[1].max(0.002),
                dims[2].max(0.002),
                bevel,
                bsegs,
            ))
        }
        "sphere" => {
            let radius = spec.get("radius").and_then(Value::as_f64).unwrap_or(0.25) as f32;
            let rings = spec
                .get("rings")
                .and_then(Value::as_u64)
                .unwrap_or(18)
                .clamp(6, 64) as u32;
            Ok(sphere_mesh(radius.max(0.002), segs, rings))
        }
        "cylinder" => {
            let default_r = spec.get("radius").and_then(Value::as_f64).unwrap_or(0.15) as f32;
            let r_bottom = spec
                .get("r_bottom")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(default_r);
            let r_top = spec
                .get("r_top")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(default_r);
            let height = spec.get("height").and_then(Value::as_f64).unwrap_or(0.4) as f32;
            Ok(cylinder_mesh(
                r_bottom.max(0.001),
                r_top.max(0.001),
                height.max(0.002),
                segs,
            ))
        }
        "cone" => {
            let radius = spec.get("radius").and_then(Value::as_f64).unwrap_or(0.2) as f32;
            let height = spec.get("height").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            Ok(cone_mesh(radius.max(0.002), height.max(0.002), segs))
        }
        "torus" => {
            let major_r = spec.get("major_r").and_then(Value::as_f64).unwrap_or(0.25) as f32;
            let minor_r = spec.get("minor_r").and_then(Value::as_f64).unwrap_or(0.07) as f32;
            let minor_segs = spec
                .get("rings")
                .and_then(Value::as_u64)
                .unwrap_or(16)
                .clamp(6, 48) as u32;
            Ok(torus_mesh(major_r.max(0.005), minor_r.max(0.002), segs, minor_segs))
        }
        "plane" => {
            let width = spec
                .get("width")
                .or_else(|| spec.get("sx"))
                .and_then(Value::as_f64)
                .unwrap_or(dims[0] as f64) as f32;
            let depth = spec
                .get("depth")
                .or_else(|| spec.get("sz"))
                .and_then(Value::as_f64)
                .unwrap_or(dims[2] as f64) as f32;
            let uv_tile = spec.get("uv_tile").and_then(Value::as_f64).unwrap_or(1.0) as f32;
            Ok(plane_mesh(width.max(0.01), depth.max(0.01), uv_tile.max(0.1)))
        }
        "lathe" => {
            let arr = spec["profile"]
                .as_array()
                .context("lathe requires `profile`: [[radius, y], ...]")?;
            let mut profile = Vec::with_capacity(arr.len());
            for pt in arr {
                let p = pt.as_array().context("lathe profile entry must be [radius, y]")?;
                ensure!(p.len() >= 2, "lathe profile entry needs [radius, y]");
                profile.push((
                    p[0].as_f64().context("invalid lathe radius")? as f32,
                    p[1].as_f64().context("invalid lathe y")? as f32,
                ));
            }
            ensure!(profile.len() >= 2, "lathe profile needs at least 2 points");
            Ok(lathe_mesh(&profile, segs))
        }
        "tube" => {
            let arr = spec["points"]
                .as_array()
                .context("tube requires `points`: [[x, y, z], ...]")?;
            let mut pts = Vec::with_capacity(arr.len());
            for pt in arr {
                let [x, y, z] = parse_f32_arr3(pt).context("tube point must be [x, y, z]")?;
                pts.push(Vec3::new(x, y, z));
            }
            ensure!(pts.len() >= 2, "tube requires at least 2 points");
            let r_start = spec
                .get("r_start")
                .or_else(|| spec.get("radius"))
                .and_then(Value::as_f64)
                .unwrap_or(0.012) as f32;
            let r_end = spec
                .get("r_end")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(r_start);
            Ok(tube_mesh(&pts, r_start.max(0.001), r_end.max(0.001), segs.min(32)))
        }
        "leaf" => {
            let length = spec.get("length").and_then(Value::as_f64).unwrap_or(0.28) as f32;
            let width = spec.get("width").and_then(Value::as_f64).unwrap_or(0.09) as f32;
            let arch = spec.get("arch").and_then(Value::as_f64).unwrap_or(0.08) as f32;
            Ok(leaf_blade_mesh(length.max(0.01), width.max(0.005), arch))
        }
        "chair_back" => {
            let w = spec.get("width").and_then(Value::as_f64).unwrap_or(0.46) as f32;
            let h = spec.get("height").and_then(Value::as_f64).unwrap_or(0.54) as f32;
            let t = spec.get("thickness").and_then(Value::as_f64).unwrap_or(0.04) as f32;
            Ok(curved_ergonomic_backrest_mesh(w.max(0.05), h.max(0.05), t.max(0.005)))
        }
        "chair_seat" => {
            let w = spec.get("width").and_then(Value::as_f64).unwrap_or(0.48) as f32;
            let d = spec.get("depth").and_then(Value::as_f64).unwrap_or(0.46) as f32;
            let t = spec.get("thickness").and_then(Value::as_f64).unwrap_or(0.06) as f32;
            Ok(curved_seat_cushion_mesh(w.max(0.05), d.max(0.05), t.max(0.005)))
        }
        "custom_mesh" => {
            let raw_verts = spec["vertices"]
                .as_array()
                .context("custom_mesh requires `vertices`: [[x,y,z], ...]")?;
            let raw_idx = spec["indices"]
                .as_array()
                .context("custom_mesh requires `indices`: [i0, i1, i2, ...]")?;
            ensure!(raw_verts.len() >= 3, "custom_mesh needs at least 3 vertices");
            ensure!(
                !raw_idx.is_empty() && raw_idx.len().is_multiple_of(3),
                "custom_mesh indices length must be a non-zero multiple of 3"
            );
            let mut positions = Vec::with_capacity(raw_verts.len());
            for v in raw_verts {
                let [x, y, z] = parse_f32_arr3(v).context("vertex must be [x, y, z]")?;
                positions.push(Vec3::new(x, y, z));
            }
            let mut indices = Vec::with_capacity(raw_idx.len());
            let mut normals = vec![Vec3::ZERO; positions.len()];
            for tri in raw_idx.chunks_exact(3) {
                let i0 = tri[0].as_u64().context("invalid index")? as usize;
                let i1 = tri[1].as_u64().context("invalid index")? as usize;
                let i2 = tri[2].as_u64().context("invalid index")? as usize;
                ensure!(
                    i0 < positions.len() && i1 < positions.len() && i2 < positions.len(),
                    "custom_mesh index out of bounds"
                );
                let n = (positions[i1] - positions[i0]).cross(positions[i2] - positions[i0]);
                normals[i0] += n;
                normals[i1] += n;
                normals[i2] += n;
                indices.push(i0 as u32);
                indices.push(i1 as u32);
                indices.push(i2 as u32);
            }
            let vertices = positions
                .into_iter()
                .zip(normals)
                .map(|(p, n)| {
                    let n = if n.length_squared() > 1e-8 {
                        n.normalize()
                    } else {
                        Vec3::Y
                    };
                    Vertex3D::new(p.to_array(), n.to_array(), [p.x, p.z])
                })
                .collect();
            Ok(MeshData::from_parts(vertices, indices))
        }
        other => bail!("unsupported 3D object kind `{other}`"),
    }
}

fn scene_summary(store: &Studio3DStore) -> Value {
    let scene = &store.scene;
    let (vis, verts, tris) = scene.total_stats();
    let aabb = scene.scene_aabb();
    let nodes: Vec<Value> = scene
        .nodes
        .iter()
        .map(|n| {
            json!({
                "id": n.id,
                "name": n.name,
                "group": n.group,
                "visible": n.visible,
                "position": n.transform.position,
                "rotation_deg": n.transform.rotation_deg,
                "scale": n.transform.scale,
                "triangles": n.mesh.triangle_count(),
                "material": {
                    "base_color": n.material.base_color,
                    "metallic": n.material.metallic,
                    "roughness": n.material.roughness,
                    "emissive": n.material.emissive,
                    "tex": n.material.tex,
                    "uv_scale": n.material.uv_scale,
                }
            })
        })
        .collect();
    json!({
        "studio": "建模工厂 (studio3d)",
        "title": scene.title,
        "active_preset": store.active_preset,
        "revision": scene.revision,
        "shading": scene.shading,
        "show_grid": scene.show_grid,
        "show_gizmo": scene.show_gizmo,
        "camera": scene.camera,
        "ambient_intensity": scene.ambient_intensity,
        "lights": scene.lights,
        "stats": {
            "total_nodes": scene.nodes.len(),
            "visible_nodes": vis,
            "vertices": verts,
            "triangles": tris,
        },
        "scene_aabb": {
            "min": aabb.min,
            "max": aabb.max,
        },
        "nodes": nodes,
    })
}

pub(crate) async fn execute_tool(
    workspace_root: &Path,
    name: &str,
    args: Value,
) -> Result<Value> {
    let root_owned = workspace_root.to_path_buf();
    let tool_name = name.to_owned();
    tokio::task::spawn_blocking(move || execute_tool_sync(&root_owned, &tool_name, args)).await?
}

fn execute_tool_sync(workspace_root: &Path, name: &str, args: Value) -> Result<Value> {
    match name {
        "studio3d__get_scene" => {
            let guard = store().lock().unwrap_or_else(|e| e.into_inner());
            Ok(scene_summary(&guard))
        }
        "studio3d__init_scene" => {
            let preset = args
                .get("preset")
                .and_then(Value::as_str)
                .unwrap_or("empty")
                .trim()
                .to_ascii_lowercase();
            let mut scene = match preset.as_str() {
                "workstation" => workstation_lab_scene(),
                "default_cube" => default_cube_scene(),
                _ => {
                    let mut s = Scene3D::new(
                        args.get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("建模工厂 3D 场景"),
                    );
                    s.show_grid = true;
                    s.camera = Camera3D {
                        target: [0.0, 0.72, 0.0],
                        yaw_deg: -32.0,
                        pitch_deg: 22.0,
                        distance: 2.8,
                        fov_y_deg: 38.0,
                        orthographic: false,
                    };
                    s
                }
            };
            if let Some(title) = args.get("title").and_then(Value::as_str) {
                scene.title = title.to_owned();
            }
            if let Some(s) = args.get("shading").and_then(Value::as_str).and_then(parse_shading) {
                scene.shading = s;
            }
            if let Some(v) = args.get("show_grid").and_then(Value::as_bool) {
                scene.show_grid = v;
            }
            if let Some(v) = args.get("show_gizmo").and_then(Value::as_bool) {
                scene.show_gizmo = v;
            }
            if let Some(v) = args.get("ambient_intensity").and_then(Value::as_f64) {
                scene.ambient_intensity = (v as f32).clamp(0.0, 2.0);
            }
            if let Some(c) = args.get("sky_top").and_then(parse_f32_arr3) {
                scene.sky_top = c;
            }
            if let Some(c) = args.get("sky_horizon").and_then(parse_f32_arr3) {
                scene.sky_horizon = c;
            }
            if let Some(cam) = args.get("camera") {
                apply_camera(&mut scene.camera, cam);
            }
            let notice = format!("建模工厂已初始化场景「{}」", scene.title);
            let (rev, summary) = {
                let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
                let next_rev = guard.scene.revision.wrapping_add(1).max(1);
                scene.revision = next_rev;
                guard.scene = scene;
                guard.active_preset = if preset == "workstation" || preset == "default_cube" {
                    preset
                } else {
                    "custom".into()
                };
                guard.current_file_path = None;
                guard.notice = Some(notice.clone());
                (guard.scene.revision, scene_summary(&guard))
            };
            notify_ui("sync_scene", true, rev, name, Some(&notice));
            Ok(summary)
        }
        "studio3d__add_objects" => {
            let objects = args["objects"]
                .as_array()
                .context("`objects` must be a non-empty array")?;
            ensure!(!objects.is_empty(), "`objects` must not be empty");
            let focus = args.get("focus").and_then(Value::as_bool).unwrap_or(true);
            let mut prepared = Vec::with_capacity(objects.len());
            for spec in objects {
                let obj_name = spec["name"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("3D 部件")
                    .to_owned();
                let group = spec
                    .get("group")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("AI 建模")
                    .to_owned();
                let mesh = build_mesh_from_spec(spec)
                    .with_context(|| format!("building 3D object `{obj_name}`"))?;
                let mut transform = Transform3D::default();
                if let Some(pos) = spec.get("position").and_then(parse_f32_arr3) {
                    transform.position = pos;
                }
                if let Some(rot) = spec.get("rotation_deg").and_then(parse_f32_arr3) {
                    transform.rotation_deg = rot;
                }
                if let Some(sc) = spec.get("scale").and_then(parse_scale) {
                    transform.scale = sc;
                }
                let mut material = PbrMaterial::default();
                if let Some(m) = spec.get("material") {
                    apply_material(&mut material, m);
                }
                let visible = spec.get("visible").and_then(Value::as_bool).unwrap_or(true);
                let cast_shadow = spec
                    .get("cast_shadow")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                prepared.push((obj_name, group, transform, material, mesh, visible, cast_shadow));
            }
            let added_count = prepared.len();
            let notice = args
                .get("notice")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("建模工厂已添加 {added_count} 个 3D 部件"));
            let (rev, added, summary) = {
                let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
                let mut added = Vec::with_capacity(added_count);
                for (obj_name, group, transform, material, mesh, visible, cast_shadow) in prepared {
                    let id = guard
                        .scene
                        .add_node(obj_name.clone(), group, transform, material, mesh);
                    if let Some(node) = guard.scene.nodes.iter_mut().find(|n| n.id == id) {
                        node.visible = visible;
                        node.cast_shadow = cast_shadow;
                    }
                    guard.scene.selected_id = Some(id);
                    added.push(json!({ "id": id, "name": obj_name }));
                }
                guard.notice = Some(notice.clone());
                (guard.scene.revision, added, scene_summary(&guard))
            };
            notify_ui("sync_scene", focus, rev, name, Some(&notice));
            Ok(json!({
                "added": added,
                "scene": summary,
            }))
        }
        "studio3d__update_objects" => {
            let updates = args["updates"]
                .as_array()
                .context("`updates` must be an array")?;
            let focus = args.get("focus").and_then(Value::as_bool).unwrap_or(true);
            let mut updated_ids = Vec::new();
            let mut deleted_ids = Vec::new();
            let (rev, summary) = {
                let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
                for upd in updates {
                    let target_id = upd.get("id").and_then(Value::as_u64);
                    let target_name = upd.get("name").and_then(Value::as_str);
                    let idx = guard.scene.nodes.iter().position(|n| {
                        target_id.is_some_and(|id| n.id == id)
                            || target_name.is_some_and(|nm| n.name == nm)
                    });
                    let Some(idx) = idx else {
                        continue;
                    };
                    let id = guard.scene.nodes[idx].id;
                    if upd.get("delete").and_then(Value::as_bool).unwrap_or(false) {
                        guard.scene.nodes.remove(idx);
                        if guard.scene.selected_id == Some(id) {
                            guard.scene.selected_id = None;
                        }
                        deleted_ids.push(id);
                        continue;
                    }
                    let node = &mut guard.scene.nodes[idx];
                    if let Some(new_name) = upd.get("new_name").and_then(Value::as_str) {
                        node.name = new_name.to_owned();
                    }
                    if let Some(group) = upd.get("group").and_then(Value::as_str) {
                        node.group = group.to_owned();
                    }
                    if let Some(pos) = upd.get("position").and_then(parse_f32_arr3) {
                        node.transform.position = pos;
                    }
                    if let Some(rot) = upd.get("rotation_deg").and_then(parse_f32_arr3) {
                        node.transform.rotation_deg = rot;
                    }
                    if let Some(sc) = upd.get("scale").and_then(parse_scale) {
                        node.transform.scale = sc;
                    }
                    if let Some(vis) = upd.get("visible").and_then(Value::as_bool) {
                        node.visible = vis;
                    }
                    if let Some(cs) = upd.get("cast_shadow").and_then(Value::as_bool) {
                        node.cast_shadow = cs;
                    }
                    if let Some(m) = upd.get("material") {
                        apply_material(&mut node.material, m);
                    }
                    updated_ids.push(id);
                }
                guard.scene.bump_revision();
                guard.notice = Some(format!(
                    "建模工厂已更新 {} 个部件、删除 {} 个部件",
                    updated_ids.len(),
                    deleted_ids.len()
                ));
                (guard.scene.revision, scene_summary(&guard))
            };
            notify_ui("sync_scene", focus, rev, name, None);
            Ok(json!({
                "updated_ids": updated_ids,
                "deleted_ids": deleted_ids,
                "scene": summary,
            }))
        }
        "studio3d__set_scene" => {
            let focus = args.get("focus").and_then(Value::as_bool).unwrap_or(true);
            let (rev, summary) = {
                let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
                let scene = &mut guard.scene;
                if let Some(title) = args.get("title").and_then(Value::as_str) {
                    scene.title = title.to_owned();
                }
                if let Some(s) = args.get("shading").and_then(Value::as_str).and_then(parse_shading) {
                    scene.shading = s;
                }
                if let Some(v) = args.get("show_grid").and_then(Value::as_bool) {
                    scene.show_grid = v;
                }
                if let Some(v) = args.get("show_gizmo").and_then(Value::as_bool) {
                    scene.show_gizmo = v;
                }
                if let Some(v) = args.get("ambient_intensity").and_then(Value::as_f64) {
                    scene.ambient_intensity = (v as f32).clamp(0.0, 2.0);
                }
                if let Some(v) = args.get("sun_diameter_deg").and_then(Value::as_f64) {
                    scene.sun_diameter_deg = (v as f32).clamp(0.0, 12.0);
                }
                if let Some(v) = args.get("reflection_strength").and_then(Value::as_f64) {
                    scene.reflection_strength = (v as f32).clamp(0.0, 1.0);
                }
                if let Some(v) = args.get("bounce_strength").and_then(Value::as_f64) {
                    scene.bounce_strength = (v as f32).clamp(0.0, 2.0);
                }
                if let Some(c) = args.get("sky_top").and_then(parse_f32_arr3) {
                    scene.sky_top = c;
                }
                if let Some(c) = args.get("sky_horizon").and_then(parse_f32_arr3) {
                    scene.sky_horizon = c;
                }
                if let Some(preset) = args.get("camera_preset").and_then(Value::as_str) {
                    match preset {
                        "front" => {
                            scene.camera.yaw_deg = 0.0;
                            scene.camera.pitch_deg = 8.0;
                        }
                        "right" => {
                            scene.camera.yaw_deg = 90.0;
                            scene.camera.pitch_deg = 8.0;
                        }
                        "top" => {
                            scene.camera.yaw_deg = 0.0;
                            scene.camera.pitch_deg = 82.0;
                        }
                        "iso" => {
                            scene.camera.yaw_deg = -40.0;
                            scene.camera.pitch_deg = 28.0;
                        }
                        "reset" => {
                            scene.camera = Camera3D::default();
                        }
                        _ => {}
                    }
                }
                if let Some(cam) = args.get("camera") {
                    apply_camera(&mut scene.camera, cam);
                }
                if let Some(lights_arr) = args.get("lights").and_then(Value::as_array) {
                    let mut next_lights = Vec::new();
                    for l in lights_arr {
                        let kind = match l.get("kind").and_then(Value::as_str) {
                            Some("point") => LightKind::Point,
                            _ => LightKind::Directional,
                        };
                        let pos = l
                            .get("position_or_dir")
                            .and_then(parse_f32_arr3)
                            .unwrap_or([-0.6, 0.7, 0.4]);
                        let color = l
                            .get("color")
                            .and_then(parse_f32_arr3)
                            .unwrap_or([1.0, 0.97, 0.92]);
                        let intensity =
                            l.get("intensity").and_then(Value::as_f64).unwrap_or(1.5) as f32;
                        let cast_shadows = l
                            .get("cast_shadows")
                            .and_then(Value::as_bool)
                            .unwrap_or(next_lights.is_empty());
                        next_lights.push(Light3D {
                            name: l
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("光源")
                                .to_owned(),
                            kind,
                            position_or_dir: pos,
                            color,
                            intensity: intensity.clamp(0.0, 8.0),
                            cast_shadows,
                        });
                    }
                    if !next_lights.is_empty() {
                        scene.lights = next_lights;
                    }
                }
                scene.bump_revision();
                let rev = scene.revision;
                guard.notice = Some("建模工厂已更新视口与光照设置".into());
                (rev, scene_summary(&guard))
            };
            notify_ui("sync_scene", focus, rev, name, None);
            Ok(summary)
        }
        "studio3d__import_asset" => {
            let raw = args["path"].as_str().context("`path` is required")?;
            let path = resolve_path(workspace_root, raw);
            ensure!(path.is_file(), "3D 模型文件不存在: {}", clean_display(&path));
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let (items, textures) = if ext == "glb" {
                import_glb_scene_assets(&path)?
            } else if ext == "obj" {
                (import_obj_meshes(&path)?, Vec::new())
            } else {
                bail!("暂仅支持 .glb 与 .obj 格式（收到 .{ext}）");
            };
            let clear = args
                .get("clear_existing")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let group = args
                .get("group")
                .and_then(Value::as_str)
                .unwrap_or("导入资产")
                .to_owned();
            let mut transform = Transform3D::default();
            if let Some(pos) = args.get("position").and_then(parse_f32_arr3) {
                transform.position = pos;
            }
            if let Some(rot) = args.get("rotation_deg").and_then(parse_f32_arr3) {
                transform.rotation_deg = rot;
            }
            if let Some(sc) = args.get("scale").and_then(parse_scale) {
                transform.scale = sc;
            }
            let display_path = clean_display(&path);
            let mesh_count = items.len();
            let notice = format!("建模工厂已导入 {mesh_count} 个 3D 网格资产");
            let (rev, summary) = {
                let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
                if clear {
                    guard.scene.nodes.clear();
                    guard.scene.textures.clear();
                    guard.scene.selected_id = None;
                }
                let tex_base = guard.scene.textures.len();
                let tex_count = textures.len();
                guard.scene.textures.extend(textures);
                let mut last_id = None;
                for (item_name, mesh, mut mat) in items {
                    mat.relocate_textures(tex_base, tex_count);
                    let id = guard
                        .scene
                        .add_node(item_name, group.clone(), transform, mat, mesh);
                    last_id = Some(id);
                }
                guard.scene.selected_id = last_id;
                guard.current_file_path = Some(display_path.clone());
                guard.notice = Some(notice.clone());
                (guard.scene.revision, scene_summary(&guard))
            };
            notify_ui("sync_scene", true, rev, name, Some(&notice));
            Ok(json!({
                "imported_meshes": mesh_count,
                "path": display_path,
                "scene": summary,
            }))
        }
        "studio3d__export" => {
            let raw = args["path"].as_str().context("`path` is required")?;
            let path = resolve_path(workspace_root, raw);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let format = args
                .get("format")
                .and_then(Value::as_str)
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| {
                    path.extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("glb")
                        .to_ascii_lowercase()
                });
            let scene = store().lock().unwrap_or_else(|e| e.into_inner()).scene.clone();
            if format == "obj" {
                let (obj_path, mtl_path) = export_scene_obj_mtl(&scene, &path)?;
                Ok(json!({
                    "format": "obj",
                    "obj_path": obj_path.replace('\\', "/"),
                    "mtl_path": mtl_path.replace('\\', "/"),
                    "nodes": scene.nodes.len(),
                }))
            } else {
                let glb_path = export_scene_glb(&scene, &path)?;
                Ok(json!({
                    "format": "glb",
                    "path": glb_path.replace('\\', "/"),
                    "nodes": scene.nodes.len(),
                }))
            }
        }
        other => bail!("unknown studio3d tool: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio3d_plugin_manifest_and_modeling_roundtrip() {
        let pkg = package().expect("studio3d package loads");
        assert_eq!(pkg.manifest.id, "studio3d");
        assert_eq!(pkg.manifest.title, "建模工厂");
        assert!(pkg.manifest.tools.contains(&"studio3d__init_scene".to_owned()));
        assert!(pkg.manifest.tools.contains(&"studio3d__add_objects".to_owned()));

        let dir = tempfile::tempdir().unwrap();
        let init = execute_tool_sync(
            dir.path(),
            "studio3d__init_scene",
            json!({ "title": "测试办公桌", "preset": "empty", "show_grid": true }),
        )
        .unwrap();
        assert_eq!(init["title"], "测试办公桌");
        assert_eq!(init["stats"]["total_nodes"], 0);

        let added = execute_tool_sync(
            dir.path(),
            "studio3d__add_objects",
            json!({
                "objects": [
                    {
                        "name": "桌面",
                        "group": "书桌",
                        "kind": "beveled_box",
                        "size": [1.4, 0.04, 0.7],
                        "position": [0.0, 0.74, 0.0],
                        "material": { "color": "#e8dfd5", "roughness": 0.45, "tex": "wood_oak" }
                    },
                    {
                        "name": "显示器",
                        "group": "电脑",
                        "kind": "beveled_box",
                        "size": [0.62, 0.36, 0.03],
                        "position": [0.0, 1.08, -0.18],
                        "material": { "color": "#1e2329", "metallic": 0.3, "roughness": 0.35 }
                    }
                ]
            }),
        )
        .unwrap();
        assert_eq!(added["added"].as_array().unwrap().len(), 2);
        assert_eq!(added["scene"]["stats"]["total_nodes"], 2);

        let exported = execute_tool_sync(
            dir.path(),
            "studio3d__export",
            json!({ "path": "out/desk.glb" }),
        )
        .unwrap();
        assert_eq!(exported["format"], "glb");
        assert!(dir.path().join("out/desk.glb").is_file());
    }
}

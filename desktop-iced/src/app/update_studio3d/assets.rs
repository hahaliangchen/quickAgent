//! Batch 5.2 local asset library, shared-vs-copy instancing, and export-bake guard.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use qa_3d_core::{
    AssetEntry, AssetLibrary, AssetLink, ExportBackground, Scene3D, export_scene_glb,
    export_scene_obj_mtl, validate_asset_id,
};
use qa_3d_renderer::{ExportRenderOptions, Offscreen3DRenderer};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::kernel::strip_verbatim_prefix;
use crate::state::{
    Studio3DState,
    project::{self, Document},
};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum AssetRequest {
    List {
        library_dir: String,
    },
    Validate {
        library_dir: String,
    },
    Save {
        library_dir: String,
        id: String,
        name: String,
        #[serde(default = "default_category")]
        category: String,
        #[serde(default = "default_license")]
        license: String,
        #[serde(default)]
        dependencies: Vec<String>,
        #[serde(default)]
        selection_only: bool,
        #[serde(default = "default_true")]
        render_thumbnail: bool,
        #[serde(default)]
        overwrite: bool,
    },
    Instantiate {
        library_dir: String,
        id: String,
        expected_revision: u64,
        #[serde(default = "default_mode")]
        mode: String,
        #[serde(default)]
        offset: [f32; 3],
        #[serde(default)]
        name: Option<String>,
    },
    ReloadShared {
        library_dir: String,
        id: String,
        expected_revision: u64,
    },
    CheckExport {
        #[serde(default)]
        confirm_bake: bool,
        #[serde(default)]
        export_path: Option<String>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default, rename = "library_dir")]
        _library_dir: Option<String>,
    },
}

fn default_category() -> String {
    "general".into()
}
fn default_license() -> String {
    "CC0-1.0".into()
}
fn default_mode() -> String {
    "shared".into()
}
fn default_true() -> bool {
    true
}

fn build_subscene(st: &Studio3DState, selection_only: bool) -> Result<Scene3D> {
    let mut scene = st.scene.clone();
    scene.show_gizmo = false;
    scene.show_grid = false;
    if selection_only {
        let selected = scene.selected_subtrees();
        scene.nodes.retain(|n| selected.contains(&n.id));
        ensure!(!scene.nodes.is_empty(), "请先选中至少一个对象再保存到资产库");
        let kept: std::collections::HashSet<u64> = scene.nodes.iter().map(|n| n.id).collect();
        for n in &mut scene.nodes {
            if let Some(pid) = n.parent_id
                && !kept.contains(&pid)
            {
                n.parent_id = None;
            }
        }
    }
    scene.select_one(None);
    Ok(scene)
}

fn merge_asset_into_scene(
    target: &mut Scene3D,
    asset: &Scene3D,
    asset_id: &str,
    shared: bool,
    offset: [f32; 3],
    prefix: Option<&str>,
) -> Result<(u64, Vec<u64>)> {
    ensure!(!asset.nodes.is_empty(), "资产工程不包含任何节点");
    ensure!(
        offset.iter().all(|v| v.is_finite() && v.abs() <= 1e5),
        "资产放置偏移无效"
    );

    let tex_base = target.textures.len();
    let tex_count = asset.textures.len();
    target.textures.extend(asset.textures.clone());

    for (k, v) in &asset.shared_materials {
        target.shared_materials.entry(k.clone()).or_insert(*v);
    }
    for (k, v) in &asset.material_graphs {
        target.material_graphs.entry(k.clone()).or_insert_with(|| v.clone());
    }
    for (k, v) in &asset.geometry_graphs {
        target.geometry_graphs.entry(k.clone()).or_insert_with(|| v.clone());
    }

    // Create a clean parent container for the instantiated asset so it can be moved as a unit.
    let root_name = prefix
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if shared {
                format!("{} [共享实例]", asset.title)
            } else {
                format!("{} [独立副本]", asset.title)
            }
        });
    let root_id = target.add_node(
        root_name,
        "资产库",
        qa_3d_core::Transform3D::from_pos(offset[0], offset[1], offset[2]),
        Default::default(),
        qa_3d_core::MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
            aabb: qa_3d_core::Aabb3 {
                min: qa_3d_core::Vec3::ZERO,
                max: qa_3d_core::Vec3::ZERO,
            },
            tangents: Vec::new(),
            uv1: Vec::new(),
        },
    );
    if let Some(root_node) = target.nodes.iter_mut().find(|n| n.id == root_id) {
        root_node.is_group = true;
        root_node.cast_shadow = false;
        root_node.asset_source = Some(AssetLink {
            asset_id: asset_id.to_owned(),
            shared,
        });
    }

    let mut id_map = HashMap::with_capacity(asset.nodes.len());
    for n in &asset.nodes {
        let new_id = target.next_id;
        target.next_id += 1;
        id_map.insert(n.id, new_id);
    }

    let mut inserted_ids = Vec::with_capacity(asset.nodes.len());
    for src in &asset.nodes {
        let mut node = src.clone();
        node.id = id_map[&src.id];
        node.parent_id = Some(
            src.parent_id
                .and_then(|pid| id_map.get(&pid).copied())
                .unwrap_or(root_id),
        );
        node.transform.position[0] += offset[0];
        node.transform.position[1] += offset[1];
        node.transform.position[2] += offset[2];
        node.material.relocate_textures(tex_base, tex_count);
        if let Some(ref mut link) = node.model.boolean
            && let Some(&mapped) = id_map.get(&link.operand)
        {
            link.operand = mapped;
        }
        node.asset_source = Some(AssetLink {
            asset_id: asset_id.to_owned(),
            shared,
        });
        inserted_ids.push(node.id);
        target.nodes.push(node);
    }

    target.resolve_booleans()?;
    target.select_one(Some(root_id));
    target.bump_revision();
    Ok((root_id, inserted_ids))
}

fn reload_shared_instances(
    target: &mut Scene3D,
    asset: &Scene3D,
    asset_id: &str,
) -> Result<(usize, usize)> {
    // Identify shared instance container roots (`is_group && asset_source == shared`)
    let shared_roots: Vec<(u64, [f32; 3], String)> = target
        .nodes
        .iter()
        .filter(|n| {
            n.is_group
                && n.asset_source
                    .as_ref()
                    .is_some_and(|l| l.shared && l.asset_id == asset_id)
        })
        .map(|n| (n.id, n.transform.position, n.name.clone()))
        .collect();
    let independent_copies = target
        .nodes
        .iter()
        .filter(|n| {
            n.is_group
                && n.asset_source
                    .as_ref()
                    .is_some_and(|l| !l.shared && l.asset_id == asset_id)
        })
        .count();

    if shared_roots.is_empty() {
        return Ok((0, independent_copies));
    }

    let mut updated_roots = 0usize;
    for (root_id, root_offset, root_name) in shared_roots {
        // Collect subtree descendants of this shared root (including root itself)
        let mut to_remove = std::collections::HashSet::new();
        to_remove.insert(root_id);
        loop {
            let mut grew = false;
            for n in &target.nodes {
                if !to_remove.contains(&n.id)
                    && n.parent_id.is_some_and(|p| to_remove.contains(&p))
                {
                    to_remove.insert(n.id);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        target.nodes.retain(|n| !to_remove.contains(&n.id));
        merge_asset_into_scene(
            target,
            asset,
            asset_id,
            true,
            root_offset,
            Some(&root_name),
        )?;
        updated_roots += 1;
    }
    Ok((updated_roots, independent_copies))
}

pub(super) fn handle_asset_library(st: &mut Studio3DState, args: Value) -> Result<Value> {
    let req: AssetRequest = serde_json::from_value(args)?;
    match req {
        AssetRequest::List { library_dir } => {
            let dir = Path::new(&library_dir);
            let lib = AssetLibrary::load(dir)?;
            let diag = lib.validate(dir);
            Ok(json!({
                "library_dir": strip_verbatim_prefix(&dir.to_string_lossy()).replace('\\', "/"),
                "count": lib.entries.len(),
                "entries": lib.entries,
                "diagnostics": diag,
            }))
        }
        AssetRequest::Validate { library_dir } => {
            let dir = Path::new(&library_dir);
            let lib = AssetLibrary::load(dir)?;
            let diag = lib.validate(dir);
            Ok(json!({
                "count": lib.entries.len(),
                "diagnostics": diag,
            }))
        }
        AssetRequest::Save {
            library_dir,
            id,
            name,
            category,
            license,
            dependencies,
            selection_only,
            render_thumbnail,
            overwrite,
        } => {
            validate_asset_id(&id)?;
            let dir = Path::new(&library_dir);
            std::fs::create_dir_all(dir)?;
            let mut lib = AssetLibrary::load(dir)?;
            if lib.get(&id).is_some() && !overwrite {
                bail!("资产 {id} 已存在；覆盖需要传 overwrite: true");
            }
            let subscene = build_subscene(st, selection_only)?;
            let (_, _, tris) = subscene.total_stats();
            let node_count = subscene.nodes.len();
            let q3d_file = format!("{id}.q3d");
            let q3d_path = dir.join(&q3d_file);

            let mut thumb_file = None;
            let mut thumb_path_out = None;
            if render_thumbnail {
                let mut thumb_scene = subscene.clone();
                thumb_scene.camera.f_stop = 0.0;
                let bounds = thumb_scene.scene_aabb();
                if bounds.is_valid() {
                    thumb_scene.camera.frame_bounds(bounds, 4.0 / 3.0);
                }
                let report = Offscreen3DRenderer::new()?.render_export(
                    &thumb_scene,
                    ExportRenderOptions {
                        width: 320,
                        height: 240,
                        samples: 4,
                        background: ExportBackground::Sky,
                    },
                    None,
                )?;
                let tf = format!("{id}.png");
                let tp = dir.join(&tf);
                image::save_buffer_with_format(
                    &tp,
                    &report.rgba,
                    report.width,
                    report.height,
                    image::ColorType::Rgba8,
                    image::ImageFormat::Png,
                )?;
                thumb_file = Some(tf);
                thumb_path_out =
                    Some(strip_verbatim_prefix(&tp.to_string_lossy()).replace('\\', "/"));
            }

            let entry = AssetEntry {
                id: id.clone(),
                name,
                category,
                file: q3d_file.clone(),
                license,
                dependencies,
                thumbnail: thumb_file,
                node_count,
                triangle_count: tris,
                created_at: format!(
                    "{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                ),
            };
            // Validate dependencies & cycles BEFORE writing asset file!
            lib.upsert(entry.clone())?;

            let doc = Document {
                scene: subscene,
                preset: st.active_preset.clone(),
                initial_camera: st.initial_camera,
                quality: st.preview_quality,
            };
            project::save(doc, &q3d_path, overwrite)?;
            lib.save(dir)?;
            let diag = lib.validate(dir);
            Ok(json!({
                "saved": true,
                "entry": entry,
                "q3d_path": strip_verbatim_prefix(&q3d_path.to_string_lossy()).replace('\\', "/"),
                "thumbnail_path": thumb_path_out,
                "diagnostics": diag,
            }))
        }
        AssetRequest::Instantiate {
            library_dir,
            id,
            expected_revision,
            mode,
            offset,
            name,
        } => {
            ensure!(
                expected_revision == st.edit_revision,
                "scene changed; read studio3d.get_scene again"
            );
            ensure!(
                matches!(mode.as_str(), "shared" | "copy"),
                "mode 仅支持 shared 或 copy"
            );
            let shared = mode == "shared";
            let dir = Path::new(&library_dir);
            let lib = AssetLibrary::load(dir)?;
            let entry = lib
                .get(&id)
                .with_context(|| format!("资产库中找不到资产：{id}"))?;
            let q3d_path = dir.join(&entry.file);
            ensure!(q3d_path.is_file(), "资产文件缺失：{}", entry.file);
            let doc = project::load(&q3d_path)?;

            let mut draft = st.scene.clone();
            let (root_id, inserted_ids) = merge_asset_into_scene(
                &mut draft,
                &doc.scene,
                &id,
                shared,
                offset,
                name.as_deref(),
            )?;
            st.push_undo();
            st.scene = draft;
            st.scene.bump_revision();
            st.notice = Some(format!(
                "已从资产库实例化「{}」（{}）",
                entry.name,
                if shared { "共享实例" } else { "独立副本" }
            ));
            Ok(json!({
                "revision": st.edit_revision,
                "asset_id": id,
                "mode": mode,
                "root_id": root_id,
                "inserted_ids": inserted_ids,
                "inserted_count": inserted_ids.len(),
            }))
        }
        AssetRequest::ReloadShared {
            library_dir,
            id,
            expected_revision,
        } => {
            ensure!(
                expected_revision == st.edit_revision,
                "scene changed; read studio3d.get_scene again"
            );
            let dir = Path::new(&library_dir);
            let lib = AssetLibrary::load(dir)?;
            let entry = lib
                .get(&id)
                .with_context(|| format!("资产库中找不到资产：{id}"))?;
            let q3d_path = dir.join(&entry.file);
            ensure!(q3d_path.is_file(), "资产文件缺失：{}", entry.file);
            let doc = project::load(&q3d_path)?;

            let mut draft = st.scene.clone();
            let (updated_shared, preserved_copies) =
                reload_shared_instances(&mut draft, &doc.scene, &id)?;
            if updated_shared > 0 {
                st.push_undo();
                st.scene = draft;
                st.scene.bump_revision();
            }
            Ok(json!({
                "revision": st.edit_revision,
                "asset_id": id,
                "updated_shared_instances": updated_shared,
                "preserved_independent_copies": preserved_copies,
            }))
        }
        AssetRequest::CheckExport {
            confirm_bake,
            export_path,
            overwrite,
            ..
        } => {
            let eval_scene = st.render_scene();
            let warnings = eval_scene.export_node_warnings();
            if let Some(out_str) = export_path {
                let (baked_scene, _) = eval_scene.export_geometry_checked(confirm_bake)?;
                let out_path = PathBuf::from(&out_str);
                if out_path.exists() && !overwrite {
                    bail!("导出文件已存在；覆盖需要传 overwrite: true");
                }
                let ext = out_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let saved = if ext == "glb" {
                    export_scene_glb(&baked_scene, &out_path)?
                } else if ext == "obj" {
                    export_scene_obj_mtl(&baked_scene, &out_path)?.0
                } else {
                    bail!("仅支持导出 .glb 或 .obj 格式");
                };
                let (_, verts, tris) = baked_scene.total_stats();
                Ok(json!({
                    "exported": true,
                    "path": saved,
                    "baked_procedural_nodes": !warnings.is_empty(),
                    "warnings": warnings,
                    "vertices": verts,
                    "triangles": tris,
                }))
            } else {
                Ok(json!({
                    "exported": false,
                    "requires_bake_confirmation": !warnings.is_empty(),
                    "warnings": warnings,
                }))
            }
        }
    }
}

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

    let tex_remap = target.append_dedup_textures(asset.textures.clone());

    for (k, v) in &asset.shared_materials {
        let mut mat = *v;
        mat.remap_textures(&tex_remap);
        target.shared_materials.entry(k.clone()).or_insert(mat);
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
            source_node_id: None,
        });
    }

    let root_transform = qa_3d_core::Transform3D::from_pos(offset[0], offset[1], offset[2]);
    let inserted_ids = append_asset_children_under_root(
        target,
        asset,
        asset_id,
        shared,
        root_id,
        root_transform,
        &tex_remap,
    );

    target.resolve_booleans()?;
    target.select_one(Some(root_id));
    target.bump_revision();
    Ok((root_id, inserted_ids))
}

fn compose_child_world_transform(
    root_transform: qa_3d_core::Transform3D,
    local_transform: qa_3d_core::Transform3D,
) -> qa_3d_core::Transform3D {
    let world_mat = root_transform.matrix() * local_transform.matrix();
    let cols = world_mat.to_cols_array_2d();
    let c0 = qa_3d_core::Vec3::new(cols[0][0], cols[0][1], cols[0][2]);
    let c1 = qa_3d_core::Vec3::new(cols[1][0], cols[1][1], cols[1][2]);
    let c2 = qa_3d_core::Vec3::new(cols[2][0], cols[2][1], cols[2][2]);
    let pos = [cols[3][0], cols[3][1], cols[3][2]];
    let mut sx = c0.length();
    let sy = c1.length();
    let sz = c2.length();
    if sx > 1e-6 && sy > 1e-6 && sz > 1e-6 && pos.iter().all(|v| v.is_finite()) {
        if world_mat.determinant() < 0.0 {
            sx = -sx;
        }
        let r0 = c0 / sx;
        let r1 = c1 / sy;
        let r2 = c2 / sz;
        // Exact YXZ Euler extraction matching Transform3D::matrix() (Ry * Rx * Rz).
        let rx = (-r2.y).clamp(-1.0, 1.0).asin();
        let (ry, rz) = if rx.cos().abs() > 1e-5 {
            (r2.x.atan2(r2.z), r0.y.atan2(r1.y))
        } else {
            ((-r0.z).atan2(r0.x), 0.0)
        };
        return qa_3d_core::Transform3D {
            position: pos,
            rotation_deg: [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()],
            scale: [sx, sy, sz],
        };
    }
    let mut fallback = local_transform;
    fallback.position[0] += root_transform.position[0];
    fallback.position[1] += root_transform.position[1];
    fallback.position[2] += root_transform.position[2];
    fallback
}

fn merge_asset_shared_resources(target: &mut Scene3D, asset: &Scene3D) -> Vec<u32> {
    let mut tex_remap = Vec::with_capacity(asset.textures.len());
    for tex in &asset.textures {
        let next_idx = target.textures.len() as u32;
        target.textures.push(tex.clone());
        tex_remap.push(next_idx);
    }
    for (k, v) in &asset.shared_materials {
        let mut mat = *v;
        mat.remap_textures(&tex_remap);
        target.shared_materials.insert(k.clone(), mat);
    }
    for (k, v) in &asset.material_graphs {
        target.material_graphs.insert(k.clone(), v.clone());
    }
    for (k, v) in &asset.geometry_graphs {
        target.geometry_graphs.insert(k.clone(), v.clone());
    }
    tex_remap
}

fn append_asset_children_under_root(
    target: &mut Scene3D,
    asset: &Scene3D,
    asset_id: &str,
    shared: bool,
    root_id: u64,
    root_transform: qa_3d_core::Transform3D,
    tex_remap: &[u32],
) -> Vec<u64> {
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
        node.transform = compose_child_world_transform(root_transform, src.transform);
        node.material.remap_textures(tex_remap);
        if let Some(ref mut link) = node.model.boolean
            && let Some(&mapped) = id_map.get(&link.operand)
        {
            link.operand = mapped;
        }
        // Only the instance root container identifies the shared instance root; internal nested
        // groups still carry `asset_source` on leaf/internal nodes for reload ownership & export
        // warnings, while `is_true_instance_root` excludes any node with a same-asset ancestor.
        node.asset_source = Some(AssetLink {
            asset_id: asset_id.to_owned(),
            shared,
            source_node_id: Some(src.id),
        });
        inserted_ids.push(node.id);
        target.nodes.push(node);
    }
    inserted_ids
}

fn is_true_instance_root(
    node: &qa_3d_core::SceneNode,
    asset_id: &str,
    shared: bool,
    by_id: &HashMap<u64, &qa_3d_core::SceneNode>,
) -> bool {
    if !node.is_group
        || !node
            .asset_source
            .as_ref()
            .is_some_and(|l| l.shared == shared && l.asset_id == asset_id)
    {
        return false;
    }
    let mut cur = node.parent_id;
    let mut hops = 0usize;
    while let Some(pid) = cur {
        hops += 1;
        if hops > by_id.len() {
            break;
        }
        let Some(parent) = by_id.get(&pid) else {
            break;
        };
        if parent
            .asset_source
            .as_ref()
            .is_some_and(|l| l.shared == shared && l.asset_id == asset_id)
        {
            return false;
        }
        cur = parent.parent_id;
    }
    true
}

fn reload_shared_instances(
    target: &mut Scene3D,
    asset: &Scene3D,
    asset_id: &str,
) -> Result<(usize, usize)> {
    // Identify ONLY true top-level instance roots so nested groups inside an asset
    // are NEVER mistaken for separate instances and duplicated on reload.
    let (shared_roots, independent_copies) = {
        let by_id: HashMap<u64, &qa_3d_core::SceneNode> =
            target.nodes.iter().map(|n| (n.id, n)).collect();
        let shared: Vec<(u64, qa_3d_core::Transform3D)> = target
            .nodes
            .iter()
            .filter(|n| is_true_instance_root(n, asset_id, true, &by_id))
            .map(|n| (n.id, n.transform))
            .collect();
        let indep = target
            .nodes
            .iter()
            .filter(|n| is_true_instance_root(n, asset_id, false, &by_id))
            .count();
        (shared, indep)
    };

    if shared_roots.is_empty() {
        return Ok((0, independent_copies));
    }

    let mut updated_roots = 0usize;
    for (root_id, root_transform) in shared_roots {
        // Collect ONLY internal asset descendants under `root_id`, preserving:
        // - the `root_id` container itself (its exact ID, parent_id, full position/rotation/scale,
        //   name, visibility, and timeline.node_tracks attached to `root_id`),
        // - any external user-attached children under `root_id` whose `asset_source` is unrelated.
        let mut internal_descendants = std::collections::HashSet::new();
        let mut frontier = std::collections::HashSet::new();
        frontier.insert(root_id);
        loop {
            let mut grew = false;
            for n in &target.nodes {
                if !internal_descendants.contains(&n.id)
                    && n.parent_id.is_some_and(|p| frontier.contains(&p))
                    && n.asset_source
                        .as_ref()
                        .is_some_and(|l| l.shared && l.asset_id == asset_id)
                {
                    internal_descendants.insert(n.id);
                    frontier.insert(n.id);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }

        // Build deterministic 1-to-1 identity maps before removing internal descendants:
        // 1) Primary exact match via `AssetLink::source_node_id` (handles duplicate names & renames).
        // 2) Legacy fallback via `(relative_hierarchy_path, occurrence_order)` for pre-existing scenes.
        let rel_path_from_root = |start_id: u64, nodes: &[qa_3d_core::SceneNode]| -> Vec<String> {
            let mut path = Vec::new();
            let mut cur = Some(start_id);
            let mut hops = 0usize;
            while let Some(id) = cur {
                if id == root_id || hops > nodes.len() {
                    break;
                }
                hops += 1;
                let Some(n) = nodes.iter().find(|x| x.id == id) else {
                    break;
                };
                path.push(n.name.clone());
                cur = n.parent_id;
            }
            path.reverse();
            path
        };

        let mut old_by_source_id: HashMap<u64, u64> = HashMap::new();
        let mut old_by_path: HashMap<Vec<String>, std::collections::VecDeque<u64>> = HashMap::new();
        for n in &target.nodes {
            if !internal_descendants.contains(&n.id) {
                continue;
            }
            if let Some(src_id) = n.asset_source.as_ref().and_then(|l| l.source_node_id) {
                // Nodes with stable `source_node_id` ONLY match by exact `source_node_id`,
                // never falling back to name/path across different identities.
                old_by_source_id.entry(src_id).or_insert(n.id);
            } else {
                // Legacy pre-`source_node_id` scenes fall back to `(relative_path, order)`.
                let p = rel_path_from_root(n.id, &target.nodes);
                old_by_path.entry(p).or_default().push_back(n.id);
            }
        }

        // Record external children mounted under internal groups so they re-attach to the
        // remapped internal group when it still exists (falling back to `root_id` only if removed).
        let external_reparent: Vec<(u64, u64)> = target
            .nodes
            .iter()
            .filter_map(|n| {
                if !internal_descendants.contains(&n.id)
                    && let Some(pid) = n.parent_id
                    && internal_descendants.contains(&pid)
                {
                    Some((n.id, pid))
                } else {
                    None
                }
            })
            .collect();

        target.nodes.retain(|n| !internal_descendants.contains(&n.id));
        let tex_remap = merge_asset_shared_resources(target, asset);
        let new_ids = append_asset_children_under_root(
            target,
            asset,
            asset_id,
            true,
            root_id,
            root_transform,
            &tex_remap,
        );

        let mut old_to_new: HashMap<u64, u64> = HashMap::new();
        let mut claimed_old = std::collections::HashSet::<u64>::new();
        let mut unmatched_new = Vec::new();
        for &nid in &new_ids {
            if let Some(new_node) = target.nodes.iter().find(|n| n.id == nid)
                && let Some(src_id) = new_node.asset_source.as_ref().and_then(|l| l.source_node_id)
                && let Some(&old_id) = old_by_source_id.get(&src_id)
                && claimed_old.insert(old_id)
            {
                old_to_new.insert(old_id, nid);
            } else {
                unmatched_new.push(nid);
            }
        }
        for nid in unmatched_new {
            let p = rel_path_from_root(nid, &target.nodes);
            if let Some(queue) = old_by_path.get_mut(&p) {
                while let Some(old_id) = queue.pop_front() {
                    if claimed_old.insert(old_id) {
                        old_to_new.insert(old_id, nid);
                        break;
                    }
                }
            }
        }

        // Re-attach external children to their remapped internal group (or `root_id` if removed).
        for (ext_id, old_parent_id) in external_reparent {
            let next_parent = old_to_new.get(&old_parent_id).copied().unwrap_or(root_id);
            if let Some(ext) = target.nodes.iter_mut().find(|n| n.id == ext_id) {
                ext.parent_id = Some(next_parent);
            }
        }

        // Remap external boolean operands pointing to reloaded internal children.
        for n in &mut target.nodes {
            if let Some(ref mut link) = n.model.boolean
                && let Some(&mapped) = old_to_new.get(&link.operand)
            {
                link.operand = mapped;
            }
        }

        // Remap or prune timeline tracks for removed internal children (root_id's own track stays intact).
        let mut remapped_tracks = Vec::new();
        for &old_id in &internal_descendants {
            if let Some(track) = target.timeline.node_tracks.remove(&old_id)
                && let Some(&new_id) = old_to_new.get(&old_id)
            {
                remapped_tracks.push((new_id, track));
            }
        }
        for (new_id, track) in remapped_tracks {
            target.timeline.node_tracks.insert(new_id, track);
        }

        updated_roots += 1;
    }
    target.resolve_booleans()?;
    target.bump_revision();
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

            let thumb_file = render_thumbnail.then(|| format!("{id}.png"));
            let entry = AssetEntry {
                id: id.clone(),
                name,
                category,
                file: q3d_file.clone(),
                license,
                dependencies,
                thumbnail: thumb_file.clone(),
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
            // Validate IDs, dependencies & cycles BEFORE rendering thumbnail or writing any disk files!
            lib.upsert(entry.clone())?;

            let mut thumb_path_out = None;
            if let Some(tf) = &thumb_file {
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
                let tp = dir.join(tf);
                image::save_buffer_with_format(
                    &tp,
                    &report.rgba,
                    report.width,
                    report.height,
                    image::ColorType::Rgba8,
                    image::ImageFormat::Png,
                )?;
                thumb_path_out =
                    Some(strip_verbatim_prefix(&tp.to_string_lossy()).replace('\\', "/"));
            }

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
            let warnings = st.scene.export_node_warnings();
            if let Some(out_str) = export_path {
                let (baked_scene, _) = st.export_scene_checked(confirm_bake)?;
                let out_path = PathBuf::from(&out_str);
                if out_path.exists() && !overwrite {
                    bail!("导出文件已存在；覆盖需要传 overwrite: true");
                }
                let ext = out_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "obj" && !overwrite && out_path.with_extension("mtl").exists() {
                    bail!("同名材质文件 .mtl 已存在；覆盖需要传 overwrite: true");
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::boolean::BooleanOp;
    use qa_3d_core::{BooleanLink, Interpolation, PrimitiveKind, Transform3D};

    fn make_nested_asset(leaf_x: f32) -> Scene3D {
        let mut asset = Scene3D::new("nested_desk");
        let leaf_a = asset.add_primitive(PrimitiveKind::Cube);
        asset.nodes[0].name = "TopPanel".into();
        asset.nodes[0].transform = Transform3D::from_pos(leaf_x, 0.0, 0.0);
        let leaf_b = asset.add_primitive(PrimitiveKind::Cube);
        asset.nodes[1].name = "Drawer".into();
        asset.nodes[1].transform = Transform3D::from_pos(0.0, 0.5, 0.0);
        // Group both leaves inside an inner nested group inside the asset itself!
        asset.selected_id = Some(leaf_a);
        asset.secondary_ids = vec![leaf_b];
        asset.group_selection().unwrap();
        asset.selected_node_mut().unwrap().name = "InnerSubGroup".into();
        asset
    }

    #[test]
    fn reload_shared_instances_targets_only_true_roots_and_preserves_transform_parent_and_links() {
        let asset_v1 = make_nested_asset(1.0);
        let mut scene = Scene3D::new("host_scene");

        // External parent group in host scene
        let ext_anchor = scene.add_primitive(PrimitiveKind::Cube);
        scene.nodes[0].name = "HostRoom".into();
        scene.select_one(Some(ext_anchor));
        scene.group_selection().unwrap();
        let host_parent_id = scene.selected_id.unwrap();

        // Instantiate 1 shared instance and 1 independent copy of the nested-group asset
        let (shared_root, _) =
            merge_asset_into_scene(&mut scene, &asset_v1, "desk_asset", true, [2.0, 0.0, 0.0], None)
                .unwrap();
        let (indep_root, _) =
            merge_asset_into_scene(&mut scene, &asset_v1, "desk_asset", false, [-4.0, 0.0, 0.0], None)
                .unwrap();

        // Reparent shared root under external parent, apply full rotation (90 deg Y) + scale (2x)
        let rotated_scaled = Transform3D {
            position: [2.0, 1.0, 3.0],
            rotation_deg: [0.0, 90.0, 0.0],
            scale: [2.0, 2.0, 2.0],
        };
        if let Some(root) = scene.nodes.iter_mut().find(|n| n.id == shared_root) {
            root.parent_id = Some(host_parent_id);
            root.transform = rotated_scaled;
        }

        // Attach an external user child under shared_root (must survive reload!)
        let ext_lamp_id = scene.add_primitive(PrimitiveKind::Sphere);
        if let Some(lamp) = scene.nodes.iter_mut().find(|n| n.id == ext_lamp_id) {
            lamp.name = "UserLamp".into();
            lamp.parent_id = Some(shared_root);
        }

        // Attach timeline track on shared_root and on internal TopPanel
        scene
            .timeline
            .set_node_keyframe(shared_root, 1, rotated_scaled, Interpolation::Linear)
            .unwrap();
        let old_top_id = scene
            .nodes
            .iter()
            .find(|n| {
                n.name == "TopPanel"
                    && n.asset_source
                        .as_ref()
                        .is_some_and(|l| l.shared && l.asset_id == "desk_asset")
            })
            .unwrap()
            .id;
        scene
            .timeline
            .set_node_keyframe(old_top_id, 10, Transform3D::from_pos(0.0, 0.0, 0.0), Interpolation::Linear)
            .unwrap();

        // External host node with boolean referencing internal TopPanel
        let ext_wall_id = scene.add_primitive(PrimitiveKind::Cube);
        if let Some(wall) = scene.nodes.iter_mut().find(|n| n.id == ext_wall_id) {
            wall.name = "HostWall".into();
            wall.model.boolean = Some(BooleanLink {
                operand: old_top_id,
                operation: BooleanOp::Difference,
            });
        }

        // Reload updated asset v2 where TopPanel moved to local X = 2.0
        let asset_v2 = make_nested_asset(2.0);
        let (updated, preserved_indep) =
            reload_shared_instances(&mut scene, &asset_v2, "desk_asset").unwrap();

        // 1. Only 1 true shared root updated (nested InnerSubGroup did NOT cause duplicate copy!)
        assert_eq!(updated, 1, "nested inner group must NOT trigger duplicate reload");
        assert_eq!(preserved_indep, 1, "independent copy count must count only true root");
        let shared_top_panels: Vec<&qa_3d_core::SceneNode> = scene
            .nodes
            .iter()
            .filter(|n| {
                n.name == "TopPanel"
                    && n.asset_source
                        .as_ref()
                        .is_some_and(|l| l.shared && l.asset_id == "desk_asset")
            })
            .collect();
        assert_eq!(shared_top_panels.len(), 1, "must have exactly 1 reloaded shared TopPanel");

        // 2. Root container preserved in place: same ID, parent_id, rotation, scale, timeline track
        let root_after = scene.nodes.iter().find(|n| n.id == shared_root).unwrap();
        assert_eq!(root_after.parent_id, Some(host_parent_id));
        assert_eq!(root_after.transform, rotated_scaled);
        assert!(scene.timeline.node_tracks.contains_key(&shared_root));

        // 3. Reloaded TopPanel inherits root rotation (90 deg Y -> local +X maps to -Z) & scale (2x):
        // local (2, 0, 0) * scale 2 = (4, 0, 0), rotated +90 deg Y -> (0, 0, -4), plus root pos (2, 1, 3) => (2, 1, -1)
        let new_top = shared_top_panels[0];
        assert!((new_top.transform.position[0] - 2.0).abs() < 1e-2, "got {:?}", new_top.transform.position);
        assert!((new_top.transform.position[1] - 1.0).abs() < 1e-2, "got {:?}", new_top.transform.position);
        assert!((new_top.transform.position[2] - (-1.0)).abs() < 1e-2, "got {:?}", new_top.transform.position);
        assert!((new_top.transform.scale[0] - 2.0).abs() < 1e-2);

        // 4. External user child under shared_root survived intact
        let lamp_after = scene.nodes.iter().find(|n| n.id == ext_lamp_id).unwrap();
        assert_eq!(lamp_after.parent_id, Some(shared_root));

        // 5. External boolean operand and internal child timeline track remapped to new TopPanel ID
        let wall_after = scene.nodes.iter().find(|n| n.id == ext_wall_id).unwrap();
        assert_eq!(wall_after.model.boolean.as_ref().unwrap().operand, new_top.id);
        assert!(scene.timeline.node_tracks.contains_key(&new_top.id));
        assert!(!scene.timeline.node_tracks.contains_key(&old_top_id));

        // 6. Independent copy remained completely untouched
        assert!(scene.nodes.iter().any(|n| n.id == indep_root));
    }

    #[test]
    fn reload_shared_instances_preserves_duplicate_named_tracks_booleans_and_internal_group_children() {
        let build_asset = |include_temp_group: bool, leg_shift_y: f32| -> Scene3D {
            let mut asset = Scene3D::new("dup_legs_table");
            let leg1 = asset.add_primitive(PrimitiveKind::Cube);
            asset.nodes[0].name = "Leg".into();
            asset.nodes[0].transform = Transform3D::from_pos(-1.0, leg_shift_y, 0.0);
            let leg2 = asset.add_primitive(PrimitiveKind::Cube);
            asset.nodes[1].name = "Leg".into();
            asset.nodes[1].transform = Transform3D::from_pos(1.0, leg_shift_y, 0.0);
            asset.selected_id = Some(leg1);
            asset.secondary_ids = vec![leg2];
            asset.group_selection().unwrap();
            asset.selected_node_mut().unwrap().name = "FrameGroup".into();

            if include_temp_group {
                let knob = asset.add_primitive(PrimitiveKind::Sphere);
                asset.nodes.iter_mut().find(|n| n.id == knob).unwrap().name = "Knob".into();
                asset.select_one(Some(knob));
                asset.group_selection().unwrap();
                asset.selected_node_mut().unwrap().name = "TempGroup".into();
            }
            asset
        };

        let asset_v1 = build_asset(true, 0.0);
        let mut scene = Scene3D::new("host_dup_test");
        let (shared_root, _) =
            merge_asset_into_scene(&mut scene, &asset_v1, "table_asset", true, [0.0, 0.0, 0.0], None)
                .unwrap();

        let old_legs: Vec<(u64, f32)> = scene
            .nodes
            .iter()
            .filter(|n| n.name == "Leg")
            .map(|n| (n.id, n.transform.position[0]))
            .collect();
        assert_eq!(old_legs.len(), 2);
        let old_left_leg = old_legs.iter().find(|(_, x)| *x < 0.0).unwrap().0;
        let old_right_leg = old_legs.iter().find(|(_, x)| *x > 0.0).unwrap().0;
        let old_frame_group = scene.nodes.iter().find(|n| n.name == "FrameGroup").unwrap().id;
        let old_temp_group = scene.nodes.iter().find(|n| n.name == "TempGroup").unwrap().id;

        // Distinct timeline tracks on the two identically-named "Leg" nodes
        scene
            .timeline
            .set_node_keyframe(old_left_leg, 5, Transform3D::from_pos(-9.0, 0.0, 0.0), Interpolation::Linear)
            .unwrap();
        scene
            .timeline
            .set_node_keyframe(old_right_leg, 15, Transform3D::from_pos(9.0, 0.0, 0.0), Interpolation::Linear)
            .unwrap();

        // Two distinct external booleans referencing left Leg and right Leg separately
        let wall_a = scene.add_primitive(PrimitiveKind::Cube);
        scene.nodes.iter_mut().find(|n| n.id == wall_a).unwrap().model.boolean = Some(BooleanLink {
            operand: old_left_leg,
            operation: BooleanOp::Difference,
        });
        let wall_b = scene.add_primitive(PrimitiveKind::Cube);
        scene.nodes.iter_mut().find(|n| n.id == wall_b).unwrap().model.boolean = Some(BooleanLink {
            operand: old_right_leg,
            operation: BooleanOp::Difference,
        });

        // External child mounted under internal FrameGroup (kept in v2) & under TempGroup (removed in v2)
        let sticker = scene.add_primitive(PrimitiveKind::Cube);
        if let Some(s) = scene.nodes.iter_mut().find(|n| n.id == sticker) {
            s.name = "Sticker".into();
            s.parent_id = Some(old_frame_group);
        }
        let orphan_badge = scene.add_primitive(PrimitiveKind::Cube);
        if let Some(b) = scene.nodes.iter_mut().find(|n| n.id == orphan_badge) {
            b.name = "OrphanBadge".into();
            b.parent_id = Some(old_temp_group);
        }

        // Reload with v2 (TempGroup removed, FrameGroup & both "Leg" nodes updated)
        let asset_v2 = build_asset(false, 0.25);
        let (updated, _) = reload_shared_instances(&mut scene, &asset_v2, "table_asset").unwrap();
        assert_eq!(updated, 1);

        let new_legs: Vec<(u64, f32)> = scene
            .nodes
            .iter()
            .filter(|n| n.name == "Leg")
            .map(|n| (n.id, n.transform.position[0]))
            .collect();
        assert_eq!(new_legs.len(), 2);
        let new_left_leg = new_legs.iter().find(|(_, x)| *x < 0.0).unwrap().0;
        let new_right_leg = new_legs.iter().find(|(_, x)| *x > 0.0).unwrap().0;
        assert_ne!(new_left_leg, new_right_leg);

        // 1. Both duplicate-named Leg tracks preserved 1-to-1 on their respective legs
        assert_eq!(scene.timeline.node_tracks[&new_left_leg][0].frame, 5);
        assert!((scene.timeline.node_tracks[&new_left_leg][0].value.position[0] - (-9.0)).abs() < 1e-4);
        assert_eq!(scene.timeline.node_tracks[&new_right_leg][0].frame, 15);
        assert!((scene.timeline.node_tracks[&new_right_leg][0].value.position[0] - 9.0).abs() < 1e-4);

        // 2. External booleans remapped 1-to-1 without cross-binding
        let wall_a_op = scene.nodes.iter().find(|n| n.id == wall_a).unwrap().model.boolean.as_ref().unwrap().operand;
        let wall_b_op = scene.nodes.iter().find(|n| n.id == wall_b).unwrap().model.boolean.as_ref().unwrap().operand;
        assert_eq!(wall_a_op, new_left_leg);
        assert_eq!(wall_b_op, new_right_leg);

        // 3. External child under surviving internal FrameGroup stays parented under reloaded FrameGroup
        let new_frame_group = scene.nodes.iter().find(|n| n.name == "FrameGroup").unwrap().id;
        let sticker_parent = scene.nodes.iter().find(|n| n.id == sticker).unwrap().parent_id;
        assert_eq!(sticker_parent, Some(new_frame_group), "external child under surviving internal group must stay parented to that group");

        // 4. External child under removed TempGroup safely falls back to shared_root
        let badge_parent = scene.nodes.iter().find(|n| n.id == orphan_badge).unwrap().parent_id;
        assert_eq!(badge_parent, Some(shared_root), "external child under removed internal group must fall back to instance root");
    }

    #[test]
    fn reload_blocks_cross_source_id_path_inheritance_while_supporting_legacy_none_source_ids() {
        // Part A: Same name + same path, but old node deleted and replaced by a DIFFERENT source_node_id
        let mut asset_v1 = Scene3D::new("id_strict_asset");
        let g1_leaf = asset_v1.add_primitive(PrimitiveKind::Cube);
        asset_v1.nodes[0].name = "Wing".into();
        asset_v1.select_one(Some(g1_leaf));
        asset_v1.group_selection().unwrap();
        asset_v1.selected_node_mut().unwrap().name = "BayGroup".into();

        let mut scene = Scene3D::new("host_strict");
        let (shared_root, _) =
            merge_asset_into_scene(&mut scene, &asset_v1, "wing_asset", true, [0.0, 0.0, 0.0], None)
                .unwrap();
        let old_wing = scene.nodes.iter().find(|n| n.name == "Wing").unwrap().id;
        let old_bay = scene.nodes.iter().find(|n| n.name == "BayGroup").unwrap().id;
        scene
            .timeline
            .set_node_keyframe(old_wing, 8, Transform3D::from_pos(3.0, 0.0, 0.0), Interpolation::Linear)
            .unwrap();
        let ext_pod = scene.add_primitive(PrimitiveKind::Sphere);
        if let Some(p) = scene.nodes.iter_mut().find(|n| n.id == ext_pod) {
            p.name = "ExtPod".into();
            p.parent_id = Some(old_bay);
        }

        // Build v2 where BayGroup and Wing have brand-new IDs (simulating delete + recreate with same names)
        let mut asset_v2 = Scene3D::new("id_strict_asset");
        asset_v2.next_id = 500;
        let g2_leaf = asset_v2.add_primitive(PrimitiveKind::Cube);
        asset_v2.nodes[0].name = "Wing".into();
        asset_v2.select_one(Some(g2_leaf));
        asset_v2.group_selection().unwrap();
        asset_v2.selected_node_mut().unwrap().name = "BayGroup".into();

        let (updated, _) = reload_shared_instances(&mut scene, &asset_v2, "wing_asset").unwrap();
        assert_eq!(updated, 1);
        let new_wing = scene.nodes.iter().find(|n| n.name == "Wing").unwrap().id;
        assert!(
            !scene.timeline.node_tracks.contains_key(&new_wing),
            "new node with different source_node_id must NOT inherit deleted node's timeline track"
        );
        assert!(
            !scene.timeline.node_tracks.contains_key(&old_wing),
            "deleted node's stale timeline track must be pruned"
        );
        let pod_parent = scene.nodes.iter().find(|n| n.id == ext_pod).unwrap().parent_id;
        assert_eq!(
            pod_parent,
            Some(shared_root),
            "external child under deleted BayGroup must fall back to root rather than binding to unrelated new BayGroup"
        );

        // Part B: Legacy scene where existing internal nodes have `source_node_id: None` MUST still fall back cleanly
        let mut legacy_scene = Scene3D::new("host_legacy");
        let (legacy_root, _) = merge_asset_into_scene(
            &mut legacy_scene,
            &asset_v1,
            "wing_asset",
            true,
            [0.0, 0.0, 0.0],
            None,
        )
        .unwrap();
        for n in &mut legacy_scene.nodes {
            if let Some(link) = n.asset_source.as_mut() {
                link.source_node_id = None;
            }
        }
        let leg_wing = legacy_scene.nodes.iter().find(|n| n.name == "Wing").unwrap().id;
        let leg_bay = legacy_scene.nodes.iter().find(|n| n.name == "BayGroup").unwrap().id;
        legacy_scene
            .timeline
            .set_node_keyframe(leg_wing, 12, Transform3D::from_pos(7.0, 0.0, 0.0), Interpolation::Linear)
            .unwrap();
        let leg_pod = legacy_scene.add_primitive(PrimitiveKind::Sphere);
        if let Some(p) = legacy_scene.nodes.iter_mut().find(|n| n.id == leg_pod) {
            p.name = "LegacyPod".into();
            p.parent_id = Some(leg_bay);
        }

        let (leg_updated, _) =
            reload_shared_instances(&mut legacy_scene, &asset_v2, "wing_asset").unwrap();
        assert_eq!(leg_updated, 1);
        let reloaded_leg_wing = legacy_scene.nodes.iter().find(|n| n.name == "Wing").unwrap().id;
        let reloaded_leg_bay = legacy_scene.nodes.iter().find(|n| n.name == "BayGroup").unwrap().id;
        assert!(legacy_scene.timeline.node_tracks.contains_key(&reloaded_leg_wing));
        assert_eq!(legacy_scene.timeline.node_tracks[&reloaded_leg_wing][0].frame, 12);
        assert_eq!(
            legacy_scene.nodes.iter().find(|n| n.id == leg_pod).unwrap().parent_id,
            Some(reloaded_leg_bay),
            "legacy scene without source_node_id must preserve internal group parent via path fallback"
        );
        let _ = legacy_root;
    }

    #[test]
    fn p0_12_save_rejects_self_cycle_before_writing_thumbnail_and_obj_protects_mtl() {
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("lib");
        let mut st = Studio3DState::default();
        st.scene = Scene3D::new("cycle_guard");
        st.scene.add_primitive(PrimitiveKind::Cube);

        // 1. Self-dependency cycle must fail BEFORE rendering/writing {id}.png
        let err = handle_asset_library(
            &mut st,
            json!({
                "action": "save",
                "library_dir": lib_dir.to_string_lossy(),
                "id": "bad_cycle",
                "name": "Bad Cycle",
                "category": "test",
                "license": "MIT",
                "dependencies": ["bad_cycle"],
                "selection_only": false,
                "render_thumbnail": true,
                "overwrite": false
            }),
        )
        .unwrap_err();
        assert!(err.to_string().contains("循环引用"));
        assert!(!lib_dir.join("bad_cycle.png").exists(), "must not leave orphan thumbnail");
        assert!(!lib_dir.join("bad_cycle.q3d").exists(), "must not leave orphan q3d");

        // 2. CheckExport OBJ refuses clobbering an existing sibling .mtl when overwrite=false
        let obj_path = dir.path().join("export_mesh.obj");
        let mtl_path = dir.path().join("export_mesh.mtl");
        std::fs::write(&mtl_path, "# existing material\n").unwrap();
        let mtl_err = handle_asset_library(
            &mut st,
            json!({
                "action": "check_export",
                "library_dir": lib_dir.to_string_lossy(),
                "confirm_bake": true,
                "export_path": obj_path.to_string_lossy(),
                "overwrite": false
            }),
        )
        .unwrap_err();
        assert!(mtl_err.to_string().contains(".mtl"));
        assert_eq!(std::fs::read_to_string(&mtl_path).unwrap(), "# existing material\n");
    }
}

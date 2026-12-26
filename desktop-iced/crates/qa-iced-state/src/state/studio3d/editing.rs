//! The desktop owns the live scene. Never mirror it in the agent or replay UI events.
use super::{Studio3DSnapshot, Studio3DState};
use anyhow::{Context, Result, ensure};
use qa_3d_core::Edit;
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_COMMANDS: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditRequest {
    expected_revision: u64,
    commands: Vec<Edit>,
}

/// Immutable snapshot of un-skinned rest state + active frame/physics/drag overrides
/// used by single-frame exports (`RenderOffline`, `ExportPng`, `OfflineJob`, GLB/OBJ)
/// so off-thread evaluation runs the exact same single-pass `evaluate_frame_for_export`
/// pipeline as sequence rendering without double skinning.
pub struct Studio3DExportInput {
    rest_scene: qa_3d_core::Scene3D,
    frame: u32,
    physics_preview: Option<qa_3d_core::PhysicsSnapshot>,
    preview: std::collections::BTreeMap<u64, qa_3d_core::Transform3D>,
}

impl Studio3DExportInput {
    pub fn evaluate(self) -> Result<qa_3d_core::Scene3D> {
        let mut scene = self
            .rest_scene
            .evaluate_frame_for_export(self.frame, self.physics_preview.as_ref())?;
        scene.show_gizmo = false;
        scene.show_grid = false;
        scene.select_one(None);
        if !self.preview.is_empty() {
            for node in &mut scene.nodes {
                if let Some(t) = self.preview.get(&node.id) {
                    node.transform = *t;
                }
            }
        }
        Ok(scene)
    }
}

impl Studio3DState {
    /// Preview is separate from the committed scene used by API reads, history and export.
    pub fn preview_transform(&mut self, revision: u64, command: Edit) -> Result<()> {
        ensure!(
            revision == self.edit_revision,
            "selection changed during drag"
        );
        if let Edit::MoveElements { delta } = command {
            ensure!(self.scene.mesh_edit.is_some(), "mesh edit ended");
            self.mesh_drag = Some(delta);
            return Ok(());
        }
        self.preview = self.scene.transform_selection(&command)?;
        Ok(())
    }

    /// Zero-clone evaluated camera & node transform overrides at the live playback frame
    /// (timeline keyframes + active rigid-body physics preview), for 60 FPS Gizmo/Cage/Cube overlays.
    pub fn evaluated_interactive_pose(
        &self,
    ) -> (
        qa_3d_core::Camera3D,
        std::collections::HashMap<u64, qa_3d_core::Transform3D>,
    ) {
        let mut camera = self.scene.camera;
        let mut transforms = if self.scene.timeline.has_keyframes() {
            let eval = self
                .scene
                .timeline
                .evaluate_pose_at(&self.scene, self.playback_frame());
            if eval.camera.is_some() {
                camera = eval.apply_camera(&camera);
            }
            eval.node_transforms
        } else {
            std::collections::HashMap::new()
        };
        if let Some(snap) = &self.physics_preview {
            for (&id, &pose) in &snap.poses {
                transforms.insert(id, pose);
            }
        }
        (camera, transforms)
    }

    /// Zero-clone common center across multi-selected roots using evaluated interactive poses.
    pub fn evaluated_common_center(
        &self,
        pose_map: &std::collections::HashMap<u64, qa_3d_core::Transform3D>,
    ) -> Option<[f32; 3]> {
        if self.scene.pivot != qa_3d_core::Pivot::Common || self.scene.secondary_ids.is_empty() {
            return None;
        }
        let mut roots = std::collections::HashSet::new();
        let mut bounds = qa_3d_core::Aabb3::empty();
        let mut origins = qa_3d_core::Aabb3::empty();
        for row in self.scene.tree_rows() {
            let Some(root) = row.selected_root else {
                continue;
            };
            roots.insert(root);
            let n = row.node;
            let t = pose_map.get(&n.id).copied().unwrap_or(n.transform);
            origins.include(qa_3d_core::Vec3::from(t.position));
            if !n.is_group {
                bounds.merge(&n.mesh.aabb.transformed(t.matrix()));
            }
        }
        if roots.len() < 2 {
            return None;
        }
        if !bounds.is_valid() {
            bounds = origins;
        }
        bounds.is_valid().then(|| bounds.center().to_array())
    }

    /// Unified WYSIWYG interactive scene evaluated at the live playback frame (`playback_frame()`),
    /// including keyframes, skeletal skinning, active rigid-body preview, and live drag `preview`.
    /// Shared by viewport picking, box-select, FocusSelected, `studio3d__measure`, and `studio3d__get_scene`.
    pub fn evaluated_interactive_scene(&self) -> qa_3d_core::Scene3D {
        let needs_eval = self.scene.timeline.has_keyframes()
            || self.scene.nodes.iter().any(|n| n.skeleton.is_some());
        let mut scene = if needs_eval {
            self.scene
                .timeline
                .evaluate_scene_at(&self.scene, self.playback_frame())
        } else {
            self.scene.clone()
        };
        if let Some(snap) = &self.physics_preview {
            scene = scene.with_physics_snapshot(snap);
        }
        scene.show_gizmo = false;
        if !self.preview.is_empty() {
            for node in &mut scene.nodes {
                if let Some(t) = self.preview.get(&node.id) {
                    node.transform = *t;
                }
            }
        }
        scene
    }

    pub fn viewport_scene(&self) -> qa_3d_core::Scene3D {
        let needs_eval = self.scene.timeline.has_keyframes()
            || self.scene.nodes.iter().any(|n| n.skeleton.is_some());
        let mut scene = if needs_eval {
            self.scene
                .timeline
                .evaluate_scene(&self.scene, self.scene.timeline.current_frame)
        } else {
            self.scene.clone()
        };
        if let Some(snap) = &self.physics_preview {
            scene = scene.with_physics_snapshot(snap);
        }
        // Handles are drawn by the interactive canvas, not the old depth-tested world lines.
        scene.show_gizmo = false;
        if !self.preview.is_empty() {
            for node in &mut scene.nodes {
                if let Some(t) = self.preview.get(&node.id) {
                    node.transform = *t;
                }
            }
        }
        scene
    }

    /// Unified WYSIWYG evaluated scene for desktop PNG, offline path tracing, AI capture, and mesh exports.
    /// Applies current timeline frame, skeletal skinning, and rigid-body preview without mutating rest state,
    /// while stripping interactive viewport overlays (gizmo, grid, selection highlight).
    pub fn render_scene(&self) -> qa_3d_core::Scene3D {
        let mut scene = self.viewport_scene();
        scene.show_gizmo = false;
        scene.show_grid = false;
        scene.select_one(None);
        scene
    }

    /// Capture an immutable rest-scene export input for off-thread rendering (`RenderOffline`,
    /// `ExportPng`, AI `OfflineJob`) and synchronous mesh exports (`export_scene_checked`).
    /// Never pre-skins via `viewport_scene()`, guaranteeing identical single-pass evaluation order
    /// with `sequence.rs` (`evaluate_frame_for_export`) and preventing double skinning.
    pub fn export_render_input(&self) -> Studio3DExportInput {
        Studio3DExportInput {
            rest_scene: self.scene.clone(),
            frame: self.scene.timeline.current_frame,
            physics_preview: self.physics_preview.clone(),
            preview: self.preview.clone(),
        }
    }

    /// Unified WYSIWYG export evaluation (shared by desktop GLB/OBJ export and AI `check_export`).
    /// Runs timeline pose + physics snapshot -> modifiers (`render_levels`) -> fallible LBS skinning
    /// (preserving `tangents`/`uv1` and reporting vertex mismatch) -> booleans, matching sequence export.
    pub fn export_scene_checked(
        &self,
        confirm_bake: bool,
    ) -> anyhow::Result<(qa_3d_core::Scene3D, Vec<String>)> {
        let warnings = self.scene.export_node_warnings();
        if !warnings.is_empty() && !confirm_bake {
            anyhow::bail!(
                "场景包含 {} 项外部格式不支持的程序化节点/共享实例，请确认烘焙后导出（confirm_bake=true）：{}",
                warnings.len(),
                warnings.join("；")
            );
        }
        let scene = self.export_render_input().evaluate()?;
        Ok((scene, warnings))
    }

    fn selection_changed(&mut self, object_changed: bool) {
        let old = self.clean_stamp();
        // Selection-only changes do not mutate scene geometry; keep active physics preview intact
        // so picking, focusing, Gizmo alignment, and AI measurements stay synchronized with it.
        let physics_preview = self.physics_preview.clone();
        self.clear_transients();
        self.physics_preview = physics_preview;
        self.edit_revision += 1;
        // The element selection is session-only. Protect it from stale requests,
        // but don't prompt to save an otherwise unchanged Q3D document.
        if !object_changed {
            if self.project.clean == Some(old) {
                self.project.clean = Some(self.clean_stamp());
            }
            if self.project.backed_up == Some(old) {
                self.project.backed_up = Some(self.clean_stamp());
            }
        }
    }

    pub fn dragging(&self) -> bool {
        !self.preview.is_empty() || self.mesh_drag.is_some()
    }
    pub fn clear_transients(&mut self) {
        self.preview.clear();
        self.mesh_drag = None;
        self.numeric = None;
        self.rename_draft = None;
        self.modifier_input = None;
        self.repair_preview = None;
        self.physics_preview = None;
        self.pending_export_bake = None;
        self.pending_asset_overwrite = None;
        self.painting_stroke = false;
        self.last_paint_hit = None;
        self.open_menu = None;
    }

    pub fn commit_number(
        &mut self,
        channel: qa_3d_core::Channel,
        axis: qa_3d_core::Axis,
    ) -> Result<()> {
        let Some((c, a, text)) = &self.numeric else {
            return Ok(());
        };
        if (*c, *a) != (channel, axis) {
            return Ok(());
        }
        let value: f32 = text.trim().parse().context("请输入有效数字")?;
        ensure!(value.is_finite(), "请输入有限数值");
        self.edit(&[Edit::SetAxis {
            channel,
            axis,
            value,
        }])
    }
    /// Keep the UI responsive when dense sources or multiple CSG links are active.
    pub fn background_edit(&self, cmd: &Edit) -> bool {
        use Edit::*;
        if cmd.selection_only() || matches!(cmd, Undo {} | Redo {}) {
            return false;
        }
        let dense = self.scene.selected_node().is_some_and(|n| {
            n.mesh.triangle_count() > 5000 || n.base_mesh().triangle_count() > 5000
        });
        let csg = self
            .scene
            .nodes
            .iter()
            .filter(|n| n.model.boolean.is_some())
            .count();
        match cmd {
            SetBoolean { .. } => true,
            AddCurve { curve } | UpdateCurve { curve } => {
                curve.points.len() > 32 || curve.sides > 64 || curve.tolerance < 0.0001 || dense
            }
            AddModifier { modifier } | UpdateModifier { modifier, .. } => {
                dense
                    || matches!(
                        modifier,
                        qa_3d_core::Modifier::CatmullClark { levels: 3, .. }
                    )
            }
            Polygonize {}
            | BevelEdges { .. }
            | SetCrease { .. }
            | SetModifierEnabled { .. }
            | MoveModifier { .. }
            | RemoveModifier { .. }
            | LoopCut { .. }
            | UpdatePrimitive { .. }
            | RepairMesh { .. } => dense,
            _ => csg > 1 || (dense && csg > 0),
        }
    }
    pub fn publish_geometry(
        &mut self,
        revision: u64,
        mut draft: qa_3d_core::Scene3D,
    ) -> Result<()> {
        ensure!(
            revision == self.edit_revision && !self.dragging(),
            "场景已改变，已丢弃旧的建模结果"
        );
        draft.camera = self.scene.camera;
        draft.shading = self.scene.shading;
        draft.show_grid = self.scene.show_grid;
        draft.show_gizmo = self.scene.show_gizmo;
        self.publish_edit(draft);
        Ok(())
    }
    /// A batch has a single undo boundary. A failed command cannot consume IDs,
    /// change selection, discard redo history or advance either revision.
    pub fn edit(&mut self, commands: &[Edit]) -> Result<()> {
        ensure!(
            (1..=MAX_COMMANDS).contains(&commands.len()),
            "expected 1..=256 commands"
        );
        match commands {
            [Edit::Undo {}] => {
                ensure!(self.undo(), "nothing to undo");
                return Ok(());
            }
            [Edit::Redo {}] => {
                ensure!(self.redo(), "nothing to redo");
                return Ok(());
            }
            [cmd] if cmd.selection_only() => {
                let old: Vec<_> = self.scene.selected_ids().collect();
                let old_cam = self.scene.camera;
                let editing = self.scene.mesh_edit.is_some();
                if matches!(cmd, Edit::SelectBox { .. }) && self.scene.mesh_edit.is_none() {
                    let mut eval = self.evaluated_interactive_scene();
                    cmd.clone().apply_to_draft(&mut eval, false)?;
                    self.scene.selected_id = eval.selected_id;
                    self.scene.secondary_ids = eval.secondary_ids;
                } else {
                    cmd.clone().apply_to_draft(&mut self.scene, false)?;
                }
                let objects = !old.into_iter().eq(self.scene.selected_ids());
                let camera_changed = self.scene.camera != old_cam;
                if objects || camera_changed || editing || self.scene.mesh_edit.is_some() {
                    self.selection_changed(objects);
                }
                return Ok(());
            }
            _ => {}
        }
        let mut draft = self.scene.clone();
        let workstation = self.active_preset == "workstation";
        for (index, command) in commands.iter().enumerate() {
            command
                .clone()
                .apply_to_draft(&mut draft, workstation)
                .with_context(|| format!("command {} failed", index + 1))?;
        }
        if commands.iter().all(Edit::selection_only) {
            let objects = !self.scene.selected_ids().eq(draft.selected_ids());
            let camera_changed = self.scene.camera != draft.camera;
            if objects || camera_changed || draft.mesh_edit.is_some() || self.scene.mesh_edit.is_some() {
                self.scene.selected_id = draft.selected_id;
                self.scene.secondary_ids = draft.secondary_ids;
                self.scene.mesh_edit = draft.mesh_edit;
                self.scene.camera = draft.camera;
                self.selection_changed(objects);
            }
            return Ok(());
        }
        self.publish_edit(draft);
        Ok(())
    }
    fn publish_edit(&mut self, draft: qa_3d_core::Scene3D) {
        let previous = std::mem::replace(&mut self.scene, draft);
        self.record_undo(Studio3DSnapshot {
            scene: previous,
            preset: self.active_preset.clone(),
            initial_camera: self.initial_camera,
            doc_version: self.doc_version,
        });
    }

    fn status(&self) -> Value {
        json!({
            "revision": self.edit_revision,
            "project": {
                "unsaved": self.dirty(), "busy": self.project.busy,
                "file": self.project.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy()),
                "backed_up": self.project.backed_up == Some(self.clean_stamp()),
            },
            "mesh_edit": self.scene.mesh_edit.as_ref().map(|m| json!({
                "object":m.object,"mode":m.mode,"space":"base_local","count":m.topology.count(m.mode),
                "vertices":m.topology.positions.len(),"edges":m.topology.edges.len(),"faces":m.topology.count(qa_3d_core::Element::Face),"polygonal":m.topology.polygonal(),
                "selected_count":m.ids.len(),"selected":m.ids.iter().take(256).collect::<Vec<_>>(),
                "center":m.center().map(|p|p.to_array()),
                "selection_notice":m.notice,
            })),
            "pivot": self.scene.pivot,
            "snap_step": self.scene.snap_step,
            "snap_target": self.scene.snap_target,
            "viewport_aspect": self.viewport_aspect,
            "common_center": self.scene.common_center(),
            "transform_target_id": self.scene.transform_target().map(|n| n.id),
            "selected_id": self.scene.selected_id,
            "selected_ids": self.scene.selected_ids().collect::<Vec<_>>(),
            "can_undo": !self.undo_stack.is_empty(),
            "can_redo": !self.redo_stack.is_empty(),
        })
    }

    /// Called synchronously on the UI thread, including the revision check.
    pub fn agent_tool(&mut self, name: &str, args: Value) -> Result<Value> {
        match name {
            "studio3d__diagnose" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Query {
                    id: Option<u64>,
                    preview_repair: Option<qa_3d_core::RepairOp>,
                }
                let query: Query = serde_json::from_value(args)?;
                let node = match query.id {
                    Some(id) => self
                        .scene
                        .nodes
                        .iter()
                        .find(|n| n.id == id)
                        .with_context(|| format!("unknown object {id}"))?,
                    None => self
                        .scene
                        .selected_node()
                        .context("no selected object; pass id or select an object first")?,
                };
                ensure!(!node.is_group, "组合容器不含网格拓扑，请选择具体网格对象");
                let diagnostics = qa_3d_core::diagnose_node(node)?;
                let preview = match query.preview_repair {
                    Some(op) => Some(qa_3d_core::preview_repair(node, op)?),
                    None => None,
                };
                Ok(json!({
                    "revision": self.edit_revision,
                    "node_id": node.id,
                    "node_name": node.name,
                    "diagnostics": diagnostics,
                    "preview": preview,
                }))
            }
            "studio3d__measure" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Query {
                    ids: Option<Vec<u64>>,
                }
                let query: Query = serde_json::from_value(args)?;
                let eval_scene = self.evaluated_interactive_scene();
                let measurement = eval_scene.measure(query.ids.as_deref())?;
                let mut result = serde_json::to_value(measurement)?;
                result["revision"] = json!(self.edit_revision);
                result["unit"] = json!("m");
                result["space"] = json!("world");
                result["evaluated_frame"] = json!(self.playback_frame());
                result["physics_preview_active"] = json!(self.physics_preview.is_some());
                Ok(result)
            }
            "studio3d__lint_scene" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Query {
                    contact_tolerance: Option<f32>,
                    #[serde(default)]
                    include_hidden: bool,
                }
                let query: Query = serde_json::from_value(args)?;
                let tol = query.contact_tolerance.unwrap_or(0.002);
                ensure!(
                    tol.is_finite() && (1e-5..=0.5).contains(&tol),
                    "contact_tolerance 需在 0.00001..=0.5 米之间"
                );
                let eval_scene = self.evaluated_interactive_scene();
                let report = qa_3d_core::lint_scene(&eval_scene, tol, query.include_hidden);
                let mut result = serde_json::to_value(report)?;
                result["revision"] = json!(self.edit_revision);
                result["evaluated_frame"] = json!(self.playback_frame());
                result["physics_preview_active"] = json!(self.physics_preview.is_some());
                Ok(result)
            }
            "studio3d__get_scene" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Query {
                    mesh_offset: Option<usize>,
                    mesh_limit: Option<usize>,
                }
                let query: Query = serde_json::from_value(args)?;
                let mut result = self.status();
                if let Some(m) = &self.scene.mesh_edit {
                    use qa_3d_core::Element;
                    let t = &m.topology;
                    let offset = query.mesh_offset.unwrap_or(0);
                    let limit = query.mesh_limit.unwrap_or(64);
                    ensure!((1..=256).contains(&limit), "mesh_limit must be 1..=256");
                    let count = t.count(m.mode);
                    ensure!(offset <= count, "mesh_offset exceeds element count");
                    let end = (offset + limit).min(count);
                    let mut boundary = vec![false; if m.mode == Element::Edge { count } else { 0 }];
                    if m.mode == Element::Edge {
                        for h in &t.halves {
                            if h.twin.is_none() {
                                boundary[h.edge] = true;
                            }
                        }
                    }
                    let rows=(offset..end).map(|id| {
                        let ids:&[usize]=match m.mode {
                            Element::Vertex=>std::slice::from_ref(&id),
                            Element::Edge=>&t.edges[id],
                            Element::Face=>t.face(id),
                        };
                        let mut row=json!({"id":id,"selected":m.ids.contains(&id),"vertices":ids,
                            "positions":ids.iter().map(|&i|t.positions[i].to_array()).collect::<Vec<_>>()});
                        if m.mode == Element::Edge {row["boundary"]=json!(boundary[id]);}
                        if m.mode==Element::Face {
                            row["normal"]=json!(t.normal(id).to_array());
                            row["neighbors"]=json!(t.face_halves(id).iter().map(|h|h.twin.map(|j|t.halves[j].face)).collect::<Vec<_>>());
                        }
                        row
                    }).collect();
                    result["mesh_edit"]["elements"] = Value::Array(rows);
                    result["mesh_edit"]["next_offset"] = json!((end < count).then_some(end));
                }
                let s = &self.scene;
                let eval_scene = self.evaluated_interactive_scene();
                let (visible, vertices, triangles) = s.total_stats();
                result["title"] = json!(s.title);
                result["camera"] = json!(eval_scene.camera);
                result["evaluated_frame"] = json!(self.playback_frame());
                result["shading"] = json!(s.shading);
                result["lights"] = json!(s.lights);
                result["rect_light"] = json!(s.rect_light);
                result["ambient_intensity"] = json!(s.ambient_intensity);
                result["sun_diameter_deg"] = json!(s.sun_diameter_deg);
                result["bounce_strength"] = json!(s.bounce_strength);
                result["reflection_strength"] = json!(s.reflection_strength);
                result["environment_yaw"] = json!(s.environment_yaw);
                result["exposure_ev"] = json!(s.exposure_ev);
                result["tone_mapping"] = json!(s.tone_mapping);
                result["shared_materials"] = json!(s.shared_materials.keys().collect::<Vec<_>>());
                result["material_graphs"] = json!(s.material_graphs.keys().collect::<Vec<_>>());
                result["geometry_graphs"] = json!(s.geometry_graphs.keys().collect::<Vec<_>>());
                result["export_node_warnings"] = json!(s.export_node_warnings());
                result["textures_count"] = json!(s.textures.len());
                result["timeline"] = json!(s.timeline);
                result["physics"] = json!(s.physics);
                result["physics_preview"] = json!(self.physics_preview);
                result["stats"] =
                    json!({"visible":visible,"vertices":vertices,"triangles":triangles});
                let eval_rows = eval_scene.tree_rows();
                let eval_by_id: std::collections::HashMap<u64, &qa_3d_core::SceneNode> =
                    eval_scene.nodes.iter().map(|n| (n.id, n)).collect();
                let mut bounds = std::collections::HashMap::new();
                for row in eval_rows.iter().rev() {
                    let n = row.node;
                    let b = bounds.entry(n.id).or_insert_with(qa_3d_core::Aabb3::empty);
                    if !n.is_group {
                        b.merge(&n.mesh.aabb.transformed(n.transform.matrix()));
                    }
                    let subtree = *b;
                    if let Some(parent) = n.parent_id {
                        bounds
                            .entry(parent)
                            .or_insert_with(qa_3d_core::Aabb3::empty)
                            .merge(&subtree);
                    }
                }
                let rows = s.tree_rows();
                result["nodes"] = Value::Array(rows.iter().map(|row| {
                    let n = row.node;
                    let eval_transform = eval_by_id
                        .get(&n.id)
                        .map(|en| en.transform)
                        .unwrap_or(n.transform);
                    let b = bounds[&n.id];
                    json!({
                        "id":n.id, "name":n.name, "group":n.group, "parent_id":n.parent_id,
                        "is_group":n.is_group, "depth":row.depth, "visible":n.visible,
                        "effective_visible":row.visible, "selectable":n.selectable,
                        "transform":n.transform, "evaluated_transform":eval_transform, "material":n.material, "material_slot":n.material_slot,
                        "material_graph":n.material_graph, "geometry_graph":n.geometry_graph, "asset_source":n.asset_source,
                        "skeleton":n.skeleton.as_ref().map(|sk| json!({"bones": sk.bones, "rest_pose": sk.is_rest_pose()})),
                        "rigid_body":n.rigid_body,
                        "curve":n.model.curve,"primitive":n.model.primitive,"boolean":n.model.boolean,"bevel_edges":n.model.bevel_edges,
                        "polygons":n.model.cage.as_ref().map(|c|c.faces.len()),
                        "creases":n.model.cage.as_ref().map(|c|&c.creases),
                        "modifiers":n.modifiers, "base_triangles":n.base_mesh().triangle_count(),
                        "bounds":b.is_valid().then_some(b), "triangles":n.mesh.triangle_count(),
                    })
                }).collect());
                Ok(result)
            }
            "studio3d__import_asset" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Req {
                    path: String,
                    expected_revision: Option<u64>,
                    #[serde(default = "default_true_flag")]
                    auto_frame: bool,
                }
                fn default_true_flag() -> bool {
                    true
                }
                let req: Req = serde_json::from_value(args)?;
                if let Some(rev) = req.expected_revision {
                    ensure!(
                        rev == self.edit_revision,
                        "scene changed (expected {rev}, current {})",
                        self.edit_revision
                    );
                }
                let p = std::path::Path::new(req.path.trim());
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let mut draft = self.scene.clone();
                let (ids, tex_count, anim_kfs, bounds) = if ext == "glb" {
                    let fps = draft.timeline.fps as f32;
                    let report = qa_3d_core::import_glb_into_scene(p, &mut draft, fps)?;
                    (
                        report.imported_ids,
                        report.textures_loaded,
                        report.animation_keyframes,
                        report.bounds,
                    )
                } else if ext == "obj" {
                    let items = qa_3d_core::import_obj_meshes(p)?;
                    let mut ids = Vec::with_capacity(items.len());
                    let mut bounds = qa_3d_core::Aabb3::empty();
                    for (label, mesh, mat) in items {
                        bounds.merge(&mesh.aabb);
                        let id = draft.add_node(
                            label,
                            "导入资产",
                            qa_3d_core::Transform3D::default(),
                            mat,
                            mesh,
                        );
                        ids.push(id);
                    }
                    (ids, 0, 0, bounds)
                } else {
                    anyhow::bail!("unsupported 3D asset extension .{ext} (expected .glb or .obj)");
                };
                self.push_undo();
                self.scene = draft;
                if anim_kfs > 0 {
                    self.timeline_expanded = true;
                }
                if let Some(&last) = ids.last() {
                    self.scene.select_one(Some(last));
                }
                if req.auto_frame && bounds.is_valid() {
                    let aspect = self.viewport_aspect;
                    self.navigation_camera().frame_bounds(bounds, aspect);
                }
                self.notice = Some(format!(
                    "AI 已导入 {} 个网格（{} 张贴图，{} 个动画关键帧）",
                    ids.len(),
                    tex_count,
                    anim_kfs
                ));
                self.error = None;
                let mut out = self.status();
                out["imported_ids"] = json!(ids);
                out["textures_loaded"] = json!(tex_count);
                out["animation_keyframes"] = json!(anim_kfs);
                out["bounds"] = json!(bounds.is_valid().then_some(bounds));
                Ok(out)
            }
            "studio3d__set_environment" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Req {
                    path: Option<String>,
                    preset: Option<String>,
                    yaw_deg: Option<f32>,
                    ambient_intensity: Option<f32>,
                    expected_revision: Option<u64>,
                }
                let req: Req = serde_json::from_value(args)?;
                if let Some(rev) = req.expected_revision {
                    ensure!(
                        rev == self.edit_revision,
                        "scene changed (expected {rev}, current {})",
                        self.edit_revision
                    );
                }
                let env_name = if let Some(ref p) = req.path {
                    let env = qa_3d_core::Environment::load(std::path::Path::new(p.trim()))?;
                    let n = env.name.clone();
                    self.push_undo();
                    self.scene.environment = Some(std::sync::Arc::new(env));
                    n
                } else if let Some(ref preset) = req.preset {
                    let key = preset.trim().to_ascii_lowercase();
                    self.push_undo();
                    if key == "none" || key == "clear" || key == "default" {
                        self.scene.environment = None;
                        "none".to_owned()
                    } else {
                        let env = qa_3d_core::Environment::preset(&key)
                            .with_context(|| format!("unknown environment preset: {preset}"))??;
                        let n = env.name.clone();
                        self.scene.environment = Some(std::sync::Arc::new(env));
                        n
                    }
                } else {
                    self.push_undo();
                    self.scene
                        .environment
                        .as_ref()
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| "none".to_owned())
                };
                if let Some(yaw) = req.yaw_deg {
                    ensure!(yaw.is_finite(), "yaw_deg must be finite");
                    self.scene.environment_yaw = yaw.rem_euclid(360.0);
                }
                if let Some(amb) = req.ambient_intensity {
                    ensure!(amb.is_finite(), "ambient_intensity must be finite");
                    self.scene.ambient_intensity = amb.clamp(0.0, 3.0);
                }
                self.scene.bump_revision();
                self.notice = Some(format!("AI 已切换环境光：{env_name}"));
                self.error = None;
                let mut out = self.status();
                out["environment"] = json!(env_name);
                out["environment_yaw"] = json!(self.scene.environment_yaw);
                out["ambient_intensity"] = json!(self.scene.ambient_intensity);
                Ok(out)
            }
            "studio3d__set_texture_map" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Req {
                    channel: qa_3d_core::TextureChannel,
                    path: Option<String>,
                    #[serde(default)]
                    from_height: bool,
                    #[serde(default = "default_bump_strength_val")]
                    bump_strength: f32,
                    #[serde(default)]
                    clear: bool,
                    expected_revision: Option<u64>,
                }
                fn default_bump_strength_val() -> f32 {
                    2.5
                }
                let req: Req = serde_json::from_value(args)?;
                if let Some(rev) = req.expected_revision {
                    ensure!(
                        rev == self.edit_revision,
                        "scene changed (expected {rev}, current {})",
                        self.edit_revision
                    );
                }
                let cmd = if req.clear || req.path.is_none() {
                    Edit::ClearTextureMap {
                        channel: req.channel,
                    }
                } else {
                    Edit::SetTextureMap {
                        channel: req.channel,
                        path: req.path.unwrap(),
                        from_height: req.from_height,
                        bump_strength: req.bump_strength,
                    }
                };
                self.edit(&[cmd])?;
                let mut out = self.status();
                out["channel"] = json!(req.channel);
                Ok(out)
            }
            "studio3d__export_uv_template" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Req {
                    path: String,
                    #[serde(default = "default_uv_size")]
                    size: u32,
                }
                fn default_uv_size() -> u32 {
                    1024
                }
                let req: Req = serde_json::from_value(args)?;
                let saved = self
                    .scene
                    .export_uv_template_png(std::path::Path::new(req.path.trim()), req.size)?;
                self.notice = Some(format!("已导出 UV 模板：{saved}"));
                Ok(json!({
                    "revision": self.edit_revision,
                    "saved_path": saved,
                    "size": req.size.clamp(256, 4096),
                }))
            }
            "studio3d__edit" => {
                ensure!(
                    !self.dragging() && self.modifier_input.is_none(),
                    "3D handle drag or modifier input pending; read the scene again after commit"
                );
                let req: EditRequest = serde_json::from_value(args)?;
                ensure!(
                    req.expected_revision == self.edit_revision,
                    "scene changed (expected {}, current {}); read studio3d.get_scene again before editing",
                    req.expected_revision,
                    self.edit_revision
                );
                self.edit(&req.commands)?;
                let mut result = self.status();
                result["applied"] = json!(req.commands.len());
                self.notice = Some(format!(
                    "AI 已执行 {} 条编辑命令 · 版本 {}",
                    req.commands.len(),
                    self.edit_revision
                ));
                self.error = None;
                Ok(result)
            }
            _ => anyhow::bail!("unknown studio3d tool: {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_construction_shared_selection_rollback_and_history() -> Result<()> {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.edit(&[
            Edit::RemoveModifier { index: 0 },
            Edit::MeshMode {
                mode: Some(qa_3d_core::Element::Face),
            },
            Edit::SelectElements {
                ids: vec![0, 1],
                extend: false,
            },
        ])?;
        let depth = st.undo_stack.len();
        let rev = st.edit_revision;
        let invalid = json!([{"op":"inset_faces","distance":0.1},{"op":"merge_vertices"}]);
        assert!(run(&mut st, invalid).is_err());
        assert_eq!(st.edit_revision, rev);
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), 12);
        let mut manual = st.clone();
        manual.edit(&[Edit::InsetFaces { distance: 0.1 }])?;
        manual.edit(&[Edit::ExtrudeFaces { distance: -0.05 }])?;
        let out = run(
            &mut st,
            json!([{"op":"inset_faces","distance":0.1},{"op":"extrude_faces","distance":-0.05}]),
        )?;
        assert_eq!(out["mesh_edit"]["faces"], 28);
        assert_eq!(st.undo_stack.len(), depth + 1);
        assert_eq!(
            st.scene.nodes[0].mesh.vertices,
            manual.scene.nodes[0].mesh.vertices
        );
        assert_eq!(
            st.scene.nodes[0].mesh.indices,
            manual.scene.nodes[0].mesh.indices
        );
        assert!(st.undo());
        let hole = run(&mut st, json!([{"op":"delete_faces"}]))?;
        assert_eq!(hole["mesh_edit"]["mode"], "edge");
        let page = st.agent_tool("studio3d__get_scene", json!({}))?;
        let boundary = page["mesh_edit"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["boundary"] == true)
            .count();
        assert_eq!(boundary, 4);
        st.edit(&[Edit::FillHole {}])?;
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), 12);
        assert!(st.undo() && st.undo());
        for (mode, ids, op, expected) in [
            ("edge", vec![0], "loop_cut", 28),
            ("edge", vec![0], "subdivide_edges", 14),
            ("vertex", vec![0, 1], "merge_vertices", 10),
        ] {
            let result = run(
                &mut st,
                json!([{"op":"mesh_mode","mode":mode},{"op":"select_elements","ids":ids},{"op":op}]),
            )?;
            assert_eq!(result["mesh_edit"]["faces"], expected);
            assert!(st.undo());
        }
        Ok(())
    }

    #[test]
    fn background_geometry_does_not_clobber_newer_edits() -> Result<()> {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let rev = st.edit_revision;
        let stale = st.scene.clone();
        st.edit(&[Edit::Polygonize {}])?;
        assert!(st.publish_geometry(rev, stale).is_err());
        assert!(st.scene.nodes[0].model.cage.is_some());
        let mut draft = st.scene.clone();
        Edit::AddCurve {
            curve: Default::default(),
        }
        .apply_to_draft(&mut draft, false)?;
        st.scene.camera.distance = 5.;
        st.publish_geometry(st.edit_revision, draft)?;
        assert_eq!(st.scene.camera.distance, 5.);
        assert!(st.undo());
        assert_eq!(st.scene.nodes.len(), 1);
        Ok(())
    }

    #[test]
    fn polygon_api_face_picking_and_live_curve() -> Result<()> {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let apply = |st: &mut Studio3DState, commands: Value| {
            st.agent_tool(
                "studio3d__edit",
                json!({"expected_revision":st.edit_revision,"commands":commands}),
            )
        };
        apply(
            &mut st,
            json!([{"op":"polygonize"},{"op":"mesh_mode","mode":"face"}]),
        )?;
        let snapshot = st.agent_tool("studio3d__get_scene", json!({}))?;
        let m = &snapshot["mesh_edit"];
        assert_eq!(m["faces"], 6);
        assert_eq!(m["edges"], 12);
        assert_eq!(m["elements"][0]["neighbors"].as_array().unwrap().len(), 4);
        st.edit(&[Edit::SelectElements {
            ids: vec![1],
            extend: false,
        }])?;
        assert_eq!(st.scene.mesh_edit.as_ref().unwrap().vertices().len(), 4);
        apply(
            &mut st,
            json!([{"op":"mesh_mode","mode":"edge"},{"op":"select_elements","ids":[0]},
            {"op":"bevel_edges","width":0.01,"segments":3,"profile":0.5,"clamp":true}]),
        )?;
        assert_eq!(st.scene.nodes[0].model.bevel_edges.len(), 1);
        let rev = st.edit_revision;
        assert!(apply(&mut st,json!([{"op":"add_curve","curve":{}},{"op":"set_boolean","operation":"difference","operand":999}])).is_err());
        assert_eq!(st.edit_revision, rev);
        assert_eq!(st.scene.nodes.len(), 1);
        apply(
            &mut st,
            json!([{"op":"add_curve","curve":{"profile":{"kind":"rectangle","aspect":0.7}}}]),
        )?;
        assert!(st.scene.nodes[1].model.curve.is_some());
        Ok(())
    }

    #[test]
    fn mesh_api_selection_partial_batch_undo_and_rebuild() -> Result<()> {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.project.clean = Some(st.clean_stamp());
        let call = |st: &mut Studio3DState, commands: Value| {
            st.agent_tool(
                "studio3d__edit",
                json!({"expected_revision":st.edit_revision,"commands":commands}),
            )
        };
        call(
            &mut st,
            json!([{"op":"mesh_mode","mode":"face"},{"op":"select_elements","ids":[8]}]),
        )?;
        assert!(!st.dirty() && st.undo_stack.is_empty());
        let page = st.agent_tool(
            "studio3d__get_scene",
            json!({"mesh_offset":8,"mesh_limit":1}),
        )?;
        assert_eq!(page["mesh_edit"]["elements"][0]["selected"], true);
        assert_eq!(page["mesh_edit"]["next_offset"], 9);
        let rev = st.edit_revision;
        assert!(
            call(
                &mut st,
                json!([{"op":"expand_elements"},{"op":"extrude_faces","distance":0.1}])
            )
            .is_err()
        );
        assert_eq!(st.edit_revision, rev);
        assert_eq!(st.scene.mesh_edit.as_ref().unwrap().ids.len(), 1);
        st.edit(&[Edit::ExpandElements { axis: None }])?;
        assert!(
            st.agent_tool(
                "studio3d__edit",
                json!({"expected_revision":rev,"commands":[{"op":"delete"}]})
            )
            .is_err()
        );
        let original = st.scene.nodes[0].mesh.aabb.max.y;
        call(&mut st, json!([{"op":"move_elements","delta":[0,0.125,0]}]))?;
        assert!((st.scene.nodes[0].mesh.aabb.max.y - original - 0.125).abs() < 1e-5);
        assert_eq!(st.undo_stack.len(), 1);
        st.edit(&[Edit::Undo {}])?;
        assert_eq!(st.scene.nodes[0].mesh.aabb.max.y, original);
        assert_eq!(st.scene.mesh_edit.as_ref().unwrap().ids.len(), 2);
        st.edit(&[Edit::Redo {}])?;
        st.edit(&[Edit::Select { id: 1 }])?;
        assert!(st.scene.mesh_edit.is_none());
        Ok(())
    }

    #[test]
    fn number_draft_rejects_invalid_values_without_consuming_history() {
        use qa_3d_core::{Axis, Channel};
        let mut st = Studio3DState::default();
        let revision = st.edit_revision;
        for text in ["NaN", "inf", "-1", "0", "", "23"] {
            st.numeric = Some((Channel::Scale, Axis::X, text.into()));
            assert!(st.commit_number(Channel::Scale, Axis::X).is_err());
            assert!(st.undo_stack.is_empty());
            assert_eq!(st.edit_revision, revision);
        }
        st.edit(&[Edit::Deselect {}]).unwrap();
        assert!(st.numeric.is_none());
    }

    #[test]
    fn group_api_precision_drag_and_history_share_one_selection() {
        use qa_3d_core::{Axis, Channel};
        let mut st = Studio3DState::default();
        run(&mut st, json!([{"op":"add","kind":"cube"}])).unwrap();
        let first = st.scene.selected_id.unwrap();
        run(&mut st, json!([{"op":"duplicate"}])).unwrap();
        let second = st.scene.selected_id.unwrap();
        let depth = st.undo_stack.len();
        let status = run(&mut st, json!([{"op":"toggle_select","id":first}])).unwrap();
        assert_eq!(status["selected_ids"], json!([second, first]));
        assert_eq!(st.undo_stack.len(), depth);
        let rev = st.edit_revision;
        let old = st.visual_signature();
        let drag = Edit::Translate {
            delta: [0.125, 0., 0.],
        };
        st.preview_transform(rev, drag.clone()).unwrap();
        assert_ne!(old, st.visual_signature());
        assert_eq!(
            st.viewport_scene()
                .selected_node()
                .unwrap()
                .transform
                .position[0],
            0.125
        );
        assert_eq!(st.scene.selected_node().unwrap().transform.position[0], 0.0);
        assert!(run(&mut st, json!([{"op":"delete"}])).is_err());
        st.preview.clear();
        assert_eq!(old, st.visual_signature());
        st.numeric = Some((Channel::Position, Axis::X, "0.125".into()));
        st.commit_number(Channel::Position, Axis::X).unwrap();
        let positions = |s: &Studio3DState| {
            s.scene
                .nodes
                .iter()
                .filter(|n| s.scene.is_selected(n.id))
                .map(|n| n.transform.position[0])
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&st), vec![0.125, 0.475]);
        assert!(st.preview_transform(rev, drag).is_err());
        assert_eq!(st.undo_stack.len(), depth + 1);
        run(
            &mut st,
            json!([{"op":"set_axis","channel":"rotation","axis":"z","value":45.5},
            {"op":"scale_axis","axis":"x","factor":2}, {"op":"set_metallic","value":0.75}]),
        )
        .unwrap();
        for n in st.scene.nodes.iter().filter(|n| st.scene.is_selected(n.id)) {
            assert_eq!(n.transform.rotation_deg[2], 45.5);
            assert_eq!(n.transform.scale, [0.84, 0.42, 0.42]);
            assert_eq!(n.material.metallic, 0.75);
        }
        st.edit(&[Edit::Delete {}]).unwrap();
        assert!(st.scene.selected_id.is_none());
        assert!(st.undo());
        assert_eq!(st.scene.selected_ids().collect::<Vec<_>>(), [second, first]);
        assert_eq!(positions(&st), vec![0.125, 0.475]);
        let revision = st.edit_revision;
        st.edit(&[Edit::ToggleSelect { id: second }]).unwrap();
        assert!(st.edit_revision > revision);
        assert_eq!(st.scene.selected_id, Some(first));
    }

    #[test]
    fn box_select_and_failed_group_edit_are_atomic() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.scene.add_primitive(qa_3d_core::PrimitiveKind::Sphere);
        st.scene.add_primitive(qa_3d_core::PrimitiveKind::Cube);
        st.scene.nodes[2].visible = false;
        run(
            &mut st,
            json!([{"op":"select_box","from":[1,1],"to":[0,0],"aspect":1.5}]),
        )
        .unwrap();
        assert_eq!(st.scene.selected_ids().count(), 2);
        assert!(st.undo_stack.is_empty());
        let sig = st.visual_signature();
        let error = run(
            &mut st,
            json!([{"op":"duplicate"},
            {"op":"set_axis","channel":"scale","axis":"y","value":0}]),
        );
        assert!(error.is_err());
        assert_eq!(st.visual_signature(), sig);
        assert!(st.undo_stack.is_empty());
        run(&mut st, json!([{"op":"duplicate"}])).unwrap();
        assert_eq!(st.scene.selected_ids().count(), 2);
        assert_eq!(st.scene.nodes.len(), 5);
        assert!(st.undo());
        assert_eq!(st.scene.nodes.len(), 3);
    }

    fn run(st: &mut Studio3DState, commands: Value) -> Result<Value> {
        st.agent_tool(
            "studio3d__edit",
            json!({"expected_revision":st.edit_revision, "commands":commands}),
        )
    }

    #[test]
    fn api_hierarchy_and_manual_preview_share_transforms_and_history() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let status = run(
            &mut st,
            json!([
                {"op":"duplicate"},{"op":"toggle_select","id":1},
                {"op":"group"},{"op":"rename","name":"组合测试"}
            ]),
        )
        .unwrap();
        assert_eq!(status["selected_id"], 3);
        let view = st.agent_tool("studio3d__get_scene", json!({})).unwrap();
        assert_eq!(view["nodes"][0]["name"], "组合测试");
        assert_eq!(view["nodes"][0]["is_group"], true);
        assert_eq!(view["nodes"][1]["parent_id"], 3);
        assert_eq!(view["nodes"][2]["depth"], 1);
        assert_eq!(view["stats"]["visible"], 2);
        let cmd = Edit::Rotate {
            degrees: [0., 90., 0.],
        };
        st.preview_transform(st.edit_revision, cmd.clone()).unwrap();
        let preview = st.viewport_scene();
        assert_eq!(st.preview.len(), 3);
        assert_ne!(preview.nodes[0].transform, st.scene.nodes[0].transform);
        st.preview.clear();
        st.edit(&[cmd]).unwrap();
        for (a, b) in preview.nodes.iter().zip(&st.scene.nodes) {
            assert_eq!(a.transform, b.transform);
        }
        run(&mut st, json!([{"op":"undo"}])).unwrap();
        assert_eq!(st.scene.nodes[0].transform.position, [0., 0.5, 0.]);
        assert!(st.undo());
        assert_eq!(st.scene.nodes.len(), 1);
        assert!(st.redo());
        assert_eq!(st.scene.nodes[0].parent_id, Some(3));
        run(
            &mut st,
            json!([{"op":"ungroup"},{"op":"set_pivot","pivot":"common"}]),
        )
        .unwrap();
        assert_eq!(st.scene.nodes.len(), 2);
        assert!(st.scene.common_center().is_some());
    }

    #[test]
    fn cycle_rolls_back_new_group_and_keeps_previous_parent() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        run(
            &mut st,
            json!([{"op":"duplicate"},{"op":"set_parent","parent_id":1}]),
        )
        .unwrap();
        let token = st.edit_revision;
        let result = run(
            &mut st,
            json!([{"op":"group"},{"op":"set_parent","parent_id":2}]),
        );
        assert!(format!("{:#}", result.unwrap_err()).contains("子级"));
        assert_eq!(st.edit_revision, token);
        assert_eq!(st.scene.next_id, 3);
        assert_eq!(st.scene.nodes[1].parent_id, Some(1));
        assert_eq!(st.undo_stack.len(), 1);
        run(
            &mut st,
            json!([{"op":"select","id":2},{"op":"clear_parent"}]),
        )
        .unwrap();
        assert_eq!(st.scene.nodes[1].parent_id, None);
    }

    #[test]
    fn workstation_group_moves_only_plant_and_preserves_individual_edits() {
        let mut st = Studio3DState::default();
        let plant = st
            .scene
            .nodes
            .iter()
            .find(|n| n.is_group && n.name == "绿植盆栽")
            .unwrap()
            .id;
        let pot = st
            .scene
            .nodes
            .iter()
            .find(|n| n.name == "红陶圆腹大花盆")
            .unwrap()
            .id;
        st.edit(&[
            Edit::Select { id: pot },
            Edit::Translate {
                delta: [0., 0.1, 0.],
            },
        ])
        .unwrap();
        let before = st.scene.clone();
        run(
            &mut st,
            json!([{"op":"select","id":plant},{"op":"translate","delta":[0.3,0,0]}]),
        )
        .unwrap();
        for (a, b) in before.nodes.iter().zip(&st.scene.nodes) {
            let mut expected = a.transform;
            if a.parent_id == Some(plant) || a.id == plant {
                expected.position[0] += 0.3;
            }
            assert_eq!(expected, b.transform);
        }
        run(
            &mut st,
            json!([{"op":"set_visible","id":plant,"visible":false}]),
        )
        .unwrap();
        let tree = st.agent_tool("studio3d__get_scene", json!({})).unwrap();
        let leaf = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == pot)
            .unwrap();
        assert_eq!(leaf["visible"], true);
        assert_eq!(leaf["effective_visible"], false);
    }

    #[test]
    fn spatial_read_and_atomic_placement_share_history() {
        use qa_3d_core::{Anchor, Axis};
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        run(
            &mut st,
            json!([{"op":"duplicate"},{"op":"translate","delta":[2,0.23,0]}]),
        )
        .unwrap();
        let rev = st.edit_revision;
        let view = st
            .agent_tool("studio3d__measure", json!({"ids":[1,2]}))
            .unwrap();
        assert_eq!(view["revision"], rev);
        assert_eq!(view["unit"], "m");
        assert!(view["pair"]["box_clearance"].as_f64().unwrap() > 1.);
        assert_eq!(st.scene.selected_id, Some(2));
        assert_eq!(st.undo_stack.len(), 1);
        assert!(
            st.agent_tool("studio3d__measure", json!({"ids":[]}))
                .is_err()
        );
        st.edit(&[Edit::ToggleSelect { id: 1 }]).unwrap();
        let mut manual = st.clone();
        manual
            .edit(&[
                Edit::Align {
                    axis: Axis::Y,
                    anchor: Anchor::Min,
                },
                Edit::Ground {},
                Edit::SetSnap { step: 0.05 },
                Edit::SnapGrid {
                    axis: None,
                    step: 0.05,
                },
            ])
            .unwrap();
        let batch = json!([{"op":"align","axis":"y","anchor":"min"},{"op":"ground"},
            {"op":"set_snap","step":0.05},{"op":"snap_grid","step":0.05}]);
        run(&mut st, batch).unwrap();
        assert_eq!(manual.visual_signature(), st.visual_signature());
        assert_eq!(st.scene.snap_step, 0.05);
        assert_eq!(st.undo_stack.len(), 2);
        let before = st.edit_revision;
        assert!(
            run(
                &mut st,
                json!([{"op":"ground"},{"op":"snap_grid","step":0}])
            )
            .is_err()
        );
        assert_eq!(st.edit_revision, before);
        assert!(st.undo());
        assert_eq!(st.scene.snap_step, 0.);
        assert_eq!(st.scene.nodes[1].transform.position[1], 0.73);
    }

    #[test]
    fn modifier_api_and_inspector_share_geometry_undo_and_atomic_failure() -> Result<()> {
        use qa_3d_core::{Axis, Modifier};
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let mut manual = st.clone();
        let before = st.scene.nodes[0].mesh.triangle_count();
        manual.edit(&[Edit::AddModifier {
            modifier: Modifier::Array {
                axis: Axis::X,
                count: 3,
                offset: 2.,
            },
        }])?;
        run(
            &mut st,
            json!([{"op":"add_modifier","modifier":{"kind":"array","axis":"x","count":3,"offset":2.}}]),
        )?;
        assert_eq!(
            manual.scene.nodes[0].mesh.vertices,
            st.scene.nodes[0].mesh.vertices
        );
        let view = st.agent_tool("studio3d__get_scene", json!({}))?;
        assert_eq!(view["nodes"][0]["base_triangles"], 12);
        assert_eq!(view["nodes"][0]["modifiers"][1]["modifier"]["count"], 3);
        assert_eq!(view["nodes"][0]["triangles"], before * 3);
        let rev = st.edit_revision;
        let bad = json!([{"op":"set_modifier_enabled","index":1,"enabled":false},
            {"op":"update_modifier","index":0,"modifier":{"kind":"bevel","width":1.0,"segments":4}}]);
        assert!(run(&mut st, bad).is_err());
        assert_eq!(st.edit_revision, rev);
        assert_eq!(st.undo_stack.len(), 1);
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), before * 3);
        run(
            &mut st,
            json!([{"op":"update_modifier","index":1,"modifier":{"kind":"array","axis":"y","count":2,"offset":1.5}},
            {"op":"apply_modifiers"}]),
        )?;
        assert!(st.scene.nodes[0].modifiers.is_empty());
        assert_eq!(st.scene.nodes[0].base_mesh().triangle_count(), before * 2);
        assert!(st.undo());
        assert_eq!(st.scene.nodes[0].modifiers.len(), 2);
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), before * 3);
        assert!(st.redo());
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), before * 2);
        Ok(())
    }

    #[test]
    fn human_selection_agent_batch_and_shared_history() {
        let mut st = Studio3DState::default();
        let id = st.scene.nodes.iter().find(|n| n.selectable).unwrap().id;
        st.edit(&[Edit::Select { id }]).unwrap();
        let view = st.agent_tool("studio3d__get_scene", json!({})).unwrap();
        assert_eq!(view["selected_id"], id);
        let before = st.scene.selected_node().unwrap().transform;
        let out = run(
            &mut st,
            json!([
                {"op":"translate", "delta":[0.2,0,0]}, {"op":"set_roughness","value":0.24},
                {"op":"rotate", "degrees":[0,15,0]}, {"op":"set_ambient_intensity","value":0.6}
            ]),
        )
        .unwrap();
        assert_eq!(out["applied"], 4);
        assert_eq!(st.undo_stack.len(), 1);
        let node = st.scene.selected_node().unwrap();
        assert_eq!(node.transform.position[0], before.position[0] + 0.2);
        assert_eq!(node.material.roughness, 0.24);
        st.edit(&[Edit::Undo {}]).unwrap();
        assert_eq!(st.scene.selected_node().unwrap().transform, before);
        run(&mut st, json!([{"op":"redo"}])).unwrap();
        assert_eq!(st.scene.selected_node().unwrap().material.roughness, 0.24);
        assert!(st.edit_revision > out["revision"].as_u64().unwrap());
    }

    #[test]
    fn failed_batches_preserve_scene_selection_ids_and_redo() {
        let mut st = Studio3DState::default();
        run(&mut st, json!([{"op":"add","kind":"sphere"}])).unwrap();
        let added = st.scene.selected_id.unwrap();
        assert!(st.undo());
        let before = (
            st.edit_revision,
            st.scene.revision,
            st.scene.next_id,
            st.scene.selected_id,
            st.visual_signature(),
        );
        for commands in [
            json!([]),
            json!([{"op":"duplicate","typo":1}]),
            json!([{"op":"add","kind":"cube"},{"op":"select","id":999999}]),
            json!([{"op":"add","kind":"cone"},{"op":"undo"}]),
            json!([{"op":"deselect"},{"op":"delete"}]),
            json!([{"op":"add","kind":"plane"},{"op":"scale","factor":-1}]),
        ] {
            assert!(run(&mut st, commands).is_err());
            assert_eq!(
                before,
                (
                    st.edit_revision,
                    st.scene.revision,
                    st.scene.next_id,
                    st.scene.selected_id,
                    st.visual_signature()
                )
            );
            assert!(st.undo_stack.is_empty());
            assert_eq!(st.redo_stack.len(), 1);
        }
        run(&mut st, json!([{"op":"add","kind":"cube"}])).unwrap();
        assert!(st.scene.selected_id.unwrap() > added);
        assert!(st.redo_stack.is_empty());
    }

    #[test]
    fn selection_change_invalidates_an_agent_request_without_creating_history() {
        let mut st = Studio3DState::default();
        let id = st
            .scene
            .nodes
            .iter()
            .find(|n| n.selectable && Some(n.id) != st.scene.selected_id)
            .unwrap()
            .id;
        let revision = st.edit_revision;
        st.edit(&[Edit::Select { id }]).unwrap();
        let request = json!({"expected_revision":revision,"commands":[{"op":"delete"}]});
        assert!(st.agent_tool("studio3d__edit", request).is_err());
        assert_eq!(st.scene.selected_id, Some(id));
        assert!(st.undo_stack.is_empty());
    }

    #[test]
    fn manual_and_serialized_commands_produce_the_same_scene() {
        let mut manual = Studio3DState::default();
        let mut agent = manual.clone();
        let commands = [
            Edit::Add {
                kind: qa_3d_core::PrimitiveKind::Sphere,
                position: None,
            },
            Edit::Translate {
                delta: [0.25, 0.1, 0.0],
            },
            Edit::Rotate {
                degrees: [90.0, 15.0, 10.0],
            },
            Edit::Scale { factor: 1.1 },
            Edit::SetTexture {
                texture: qa_3d_core::ProceduralTex::Terracotta,
            },
            Edit::SetColor {
                rgba: [0.8, 0.3, 0.2, 1.0],
            },
            Edit::SetMetallic { value: 0.2 },
            Edit::SetRoughness { value: 0.4 },
            Edit::SetSunIntensity { value: 2.5 },
            Edit::SetRectLight {
                light: Default::default(),
            },
            Edit::Duplicate {},
        ];
        for command in &commands {
            manual.edit(std::slice::from_ref(command)).unwrap();
        }
        run(&mut agent, json!(commands)).unwrap();
        assert_eq!(manual.visual_signature(), agent.visual_signature());
        assert_eq!(manual.scene.selected_id, agent.scene.selected_id);
        assert_eq!(manual.undo_stack.len(), commands.len());
        assert_eq!(agent.undo_stack.len(), 1);
    }

    #[test]
    fn stale_agent_cannot_overwrite_manual_change_even_after_undo() {
        let mut st = Studio3DState::default();
        let request =
            json!({"expected_revision":st.edit_revision,"commands":[{"op":"add","kind":"cube"}]});
        st.edit(&[Edit::SetSunIntensity { value: 3.5 }]).unwrap();
        assert!(st.agent_tool("studio3d__edit", request.clone()).is_err());
        assert!(st.undo());
        assert!(st.agent_tool("studio3d__edit", request).is_err());
        assert_eq!(st.redo_stack.len(), 1);
    }

    #[test]
    fn diagnose_preview_and_undoable_repair_preserve_history_and_selection_notice() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.active_preset = "default_cube".into();
        let id = st.scene.selected_id.unwrap();
        // Remove bevel, polygonize, warp one vertex to make faces non-planar.
        run(
            &mut st,
            json!([
                {"op":"remove_modifier","index":0},
                {"op":"polygonize"},
                {"op":"mesh_mode","mode":"vertex"},
                {"op":"select_elements","ids":[0],"extend":false},
                {"op":"move_elements","delta":[0.0,0.22,0.0]}
            ]),
        )
        .unwrap();
        let diag = st
            .agent_tool(
                "studio3d__diagnose",
                json!({"id": id, "preview_repair": {"kind": "flatten_non_planar"}}),
            )
            .unwrap();
        assert!(diag["diagnostics"]["non_planar_faces"].as_u64().unwrap() > 0);
        assert!(diag["preview"]["changed"].as_bool().unwrap());
        assert_eq!(
            diag["preview"]["after"]["non_planar_faces"].as_u64().unwrap(),
            0
        );
        // Apply undoable repair via shared edit op.
        let repaired = run(
            &mut st,
            json!([{"op":"repair_mesh","repair":{"kind":"flatten_non_planar"}}]),
        )
        .unwrap();
        assert_eq!(repaired["mesh_edit"]["selected_count"], 0);
        assert!(
            repaired["mesh_edit"]["selection_notice"]
                .as_str()
                .unwrap()
                .contains("无法唯一映射")
        );
        let after = st.agent_tool("studio3d__diagnose", json!({"id": id})).unwrap();
        assert_eq!(after["diagnostics"]["non_planar_faces"], 0);
        // Undo restores the warped state.
        assert!(st.undo());
        let undone = st.agent_tool("studio3d__diagnose", json!({"id": id})).unwrap();
        assert!(undone["diagnostics"]["non_planar_faces"].as_u64().unwrap() > 0);
    }

    #[test]
    fn p0_03_evaluated_pose_unifies_picking_gizmo_measure_and_get_scene() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::Scene3D::new("anim_pose_test");
        let id = st.scene.add_primitive(qa_3d_core::PrimitiveKind::Cube);
        // Rest pose at origin, animated at frame 10 to X = +3.0
        st.scene.nodes[0].transform = qa_3d_core::Transform3D::from_pos(0.0, 0.0, 0.0);
        st.scene
            .timeline
            .set_node_keyframe(
                id,
                1,
                qa_3d_core::Transform3D::from_pos(0.0, 0.0, 0.0),
                qa_3d_core::Interpolation::Linear,
            )
            .unwrap();
        st.scene
            .timeline
            .set_node_keyframe(
                id,
                10,
                qa_3d_core::Transform3D::from_pos(3.0, 0.0, 0.0),
                qa_3d_core::Interpolation::Linear,
            )
            .unwrap();
        st.scene.timeline.current_frame = 10;
        st.scene.camera.target = [3.0, 0.0, 0.0];
        st.scene.camera.yaw_deg = 0.0;
        st.scene.camera.pitch_deg = 0.0;
        st.scene.camera.distance = 4.0;

        // 1. Evaluated pose & interactive scene reflect frame 10 (X = +3.0), while rest remains 0.0
        let (_cam, poses) = st.evaluated_interactive_pose();
        assert!((poses[&id].position[0] - 3.0).abs() < 1e-4);
        assert_eq!(st.scene.nodes[0].transform.position[0], 0.0);
        assert_eq!(
            st.evaluated_interactive_scene().pick_node(0.5, 0.5, 16.0 / 9.0),
            Some(id),
            "viewport ray pick must hit the animated pose at X=+3.0"
        );
        assert_eq!(
            st.scene.pick_node(0.5, 0.5, 16.0 / 9.0),
            None,
            "rest pose at X=0.0 is off-center from camera target X=+3.0"
        );

        // 2. BoxSelect hits animated pose
        st.scene.select_one(None);
        st.edit(&[Edit::SelectBox {
            from: [0.35, 0.35],
            to: [0.65, 0.65],
            aspect: 16.0 / 9.0,
            extend: false,
        }])
        .unwrap();
        assert_eq!(st.scene.selected_id, Some(id));

        // 3. AI studio3d__measure & studio3d__get_scene report evaluated bounds/transform
        let measured = st.agent_tool("studio3d__measure", json!({"ids": [id]})).unwrap();
        let center_x = measured["center"][0].as_f64().unwrap();
        assert!((center_x - 3.0).abs() < 1e-3, "measure center_x={center_x}");
        let scene_json = st.agent_tool("studio3d__get_scene", json!({})).unwrap();
        let node_json = &scene_json["nodes"][0];
        assert!((node_json["evaluated_transform"]["position"][0].as_f64().unwrap() - 3.0).abs() < 1e-3);
        assert!((node_json["transform"]["position"][0].as_f64().unwrap() - 0.0).abs() < 1e-3);
        let bmin_x = node_json["bounds"]["min"][0].as_f64().unwrap();
        assert!(bmin_x > 2.0, "get_scene bounds must match evaluated pose, got min_x={bmin_x}");

        // 4. Physics preview survives selection-only edits and feeds measure/picking
        let mut phys_poses = std::collections::BTreeMap::new();
        phys_poses.insert(id, qa_3d_core::Transform3D::from_pos(3.0, -2.0, 0.0));
        st.physics_preview = Some(qa_3d_core::PhysicsSnapshot {
            frame: 20,
            seed: 42,
            poses: phys_poses,
            velocities: std::collections::BTreeMap::new(),
        });
        st.edit(&[Edit::Select { id }]).unwrap();
        assert!(st.physics_preview.is_some(), "selecting must preserve physics_preview");
        let phys_measured = st.agent_tool("studio3d__measure", json!({"ids": [id]})).unwrap();
        let center_y = phys_measured["center"][1].as_f64().unwrap();
        assert!((center_y - (-2.0)).abs() < 1e-3, "physics measure center_y={center_y}");
    }

    #[test]
    fn batch2_select_semantic_and_lint_scene_end_to_end_via_agent_tools() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::Scene3D::new("sculta_e2e");
        // 1. Add cube, polygonize, select top face semantically -> extrude -> select outer_rim -> bevel_edges
        let r_sel = run(
            &mut st,
            json!([
                {"op": "add", "kind": "cube", "position": [0.0, 0.3, 0.0]},
                {"op": "polygonize"},
                {"op": "select_semantic", "selector": "top"},
                {"op": "extrude_faces", "distance": 0.2},
                {"op": "select_semantic", "selector": "outer_rim"}
            ]),
        )
        .unwrap();
        assert_eq!(r_sel["mesh_edit"]["mode"], "edge");
        assert_eq!(r_sel["mesh_edit"]["selected_count"], 4);
        let _ = run(
            &mut st,
            json!([
                {"op": "bevel_edges", "width": 0.02, "segments": 2, "profile": 0.5, "clamp": true}
            ]),
        )
        .unwrap();
        assert_eq!(st.scene.nodes[0].model.bevel_edges.len(), 4);

        // 2. Place a second cube touching on top, and a third floating cube -> lint_scene catches floater
        let body_id = st.scene.nodes[0].id;
        let _ = run(
            &mut st,
            json!([
                {"op": "add", "kind": "cube", "position": [0.0, 1.1, 0.0]},
                {"op": "add", "kind": "cube", "position": [2.0, 1.5, 0.0]}
            ]),
        )
        .unwrap();
        let cap_id = st.scene.nodes[1].id;
        let float_id = st.scene.nodes[2].id;
        let report = st
            .agent_tool("studio3d__lint_scene", json!({"contact_tolerance": 0.005}))
            .unwrap();
        assert_eq!(report["checked_nodes"], 3);
        assert_eq!(report["overall_healthy"], false);
        assert_eq!(report["floating_nodes"], json!([float_id]));
        assert_eq!(report["intersecting_pairs"], 0);
        let contacts = report["contacts"].as_array().unwrap();
        assert!(
            contacts.iter().any(|c| {
                (c["node_a"] == body_id && c["node_b"] == cap_id)
                    || (c["node_a"] == cap_id && c["node_b"] == body_id)
            }),
            "body and cap must share a touching contact edge: {contacts:?}"
        );

        // Ground the floating cube -> scene becomes healthy!
        let _ = run(
            &mut st,
            json!([
                {"op": "select", "id": float_id},
                {"op": "ground"}
            ]),
        )
        .unwrap();
        let clean = st
            .agent_tool("studio3d__lint_scene", json!({"contact_tolerance": 0.005}))
            .unwrap();
        assert_eq!(clean["overall_healthy"], true, "expected healthy after grounding: {clean}");
        assert!(clean["floating_nodes"].as_array().unwrap().is_empty());
    }
}

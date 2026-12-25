//! P1 desktop productization handlers:
//! - P1-1: Real 3D surface UV texture painting (ray-hit barycentric UV, single-undo stroke)
//! - P1-2: Interactive timeline playback, scrubbing, curve selector & keyframe deletion
//! - P1-3: Visual local asset browser (refresh thumbnails, save, instantiate shared/copy, reload)
//! - P1-4: Interactive Material & Geometry Node Graph editor (add/remove/wire/param-tune)

use std::path::PathBuf;

use iced::Task;
use qa_3d_core::{
    AssetLibrary, Axis, Edit, GeometryGraph, GeometryNode, GeometryNodeKind, MaterialGraph,
    MaterialNode, MaterialNodeKind, Modifier, ParametricPrimitive, paint_texture_stroke_on_node,
};
use serde_json::json;

use crate::QuickAgentApp;
use crate::kernel::desktop_data_dir;
use crate::state::{
    LeftSidebarTab, Message, NodeEditorTab, PendingAssetSave, Studio3DMessage, Studio3DWorkspace,
};

/// Deterministic, collision-safe asset ID generator supporting ASCII and CJK names.
/// Identical names map to the same ID (so overwrite protection catches duplicates),
/// while distinct CJK names produce distinct FNV-1a hashes (zero same-second collision).
fn stable_asset_id(name: &str) -> String {
    let trimmed = name.trim();
    let mut ascii = String::new();
    let mut has_non_ascii = false;
    let mut last_sep = true;
    for c in trimmed.chars() {
        if c.is_ascii_alphanumeric() {
            ascii.push(c.to_ascii_lowercase());
            last_sep = false;
        } else {
            if !c.is_ascii() {
                has_non_ascii = true;
            }
            if !last_sep {
                ascii.push('_');
                last_sep = true;
            }
        }
    }
    let slug = ascii.trim_matches('_');
    let mut hash: u32 = 0x811c_9dc5;
    for b in trimmed.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    if !slug.is_empty() && !has_non_ascii {
        slug.chars().take(48).collect()
    } else if !slug.is_empty() {
        let prefix: String = slug.chars().take(32).collect();
        format!("{prefix}_{hash:06x}")
    } else {
        format!("asset_{hash:08x}")
    }
}

impl QuickAgentApp {
    pub(super) fn studio3d_asset_library_dir(&self) -> PathBuf {
        if let Some(proj) = self.state.studio3d.project.path.as_ref()
            && let Some(parent) = proj.parent()
        {
            return parent.join(".studio3d-assets");
        }
        let ws = self.state.active_workspace();
        if !ws.trim().is_empty() {
            return PathBuf::from(ws).join(".studio3d-assets");
        }
        desktop_data_dir().join("studio3d-assets")
    }

    pub(super) fn refresh_asset_browser_task(&self) -> Task<Message> {
        let dir = self.studio3d_asset_library_dir();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                    let lib = AssetLibrary::load(&dir)?;
                    let diag = lib.validate(&dir);
                    let mut thumbs = Vec::new();
                    for entry in &lib.entries {
                        if let Some(tf) = entry.thumbnail.as_deref() {
                            let tp = dir.join(tf);
                            if let Ok(bytes) = std::fs::read(&tp) {
                                thumbs.push((entry.id.clone(), bytes));
                            }
                        }
                    }
                    Ok((lib.entries, diag, thumbs))
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")))
            },
            |res| Message::Studio3D(Studio3DMessage::AssetBrowserLoaded(res)),
        )
    }

    /// Handle P1-1..P1-4 messages; returns `Some(task)` when handled.
    pub(super) fn handle_p1_studio3d(&mut self, msg: Studio3DMessage) -> Option<Task<Message>> {
        match msg {
            // ── P1-1: Real 3D Surface Texture Painting ───────────────────────
            Studio3DMessage::PaintSurfaceAt {
                norm_x,
                norm_y,
                aspect,
                begin_stroke,
            } => {
                let st = &mut self.state.studio3d;
                let eval_scene = st.viewport_scene();
                if let Some((hit_id, uv)) = eval_scene.pick_surface_uv(norm_x, norm_y, aspect) {
                    // Start the single-undo stroke transaction on the FIRST actual mesh hit,
                    // even when the user pressed on empty background and dragged onto the mesh.
                    if !st.painting_stroke {
                        st.push_undo();
                        st.painting_stroke = true;
                    }
                    let from_uv = if !begin_stroke {
                        st.last_paint_hit
                            .filter(|(prev_id, _)| *prev_id == hit_id)
                            .map(|(_, prev_uv)| prev_uv)
                    } else {
                        None
                    };
                    let color = st.paint_color;
                    let radius = st.paint_radius;
                    let strength = st.paint_strength;
                    if let Err(err) = paint_texture_stroke_on_node(
                        &mut st.scene,
                        hit_id,
                        from_uv,
                        uv,
                        radius,
                        color,
                        strength,
                        Some(256),
                    ) {
                        st.error = Some(format!("表面绘制失败：{err:#}"));
                    } else {
                        st.last_paint_hit = Some((hit_id, uv));
                        st.scene.select_one(Some(hit_id));
                        st.edit_revision += 1;
                        st.error = None;
                        st.notice = Some(format!(
                            "3D 表面绘制 · UV ({:.2}, {:.2})",
                            uv[0], uv[1]
                        ));
                    }
                } else {
                    // Pointer left mesh surface: break continuous stroke interpolation until re-entering.
                    st.last_paint_hit = None;
                }
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::EndPaintStroke => {
                self.state.studio3d.painting_stroke = false;
                self.state.studio3d.last_paint_hit = None;
                Some(Task::none())
            }
            Studio3DMessage::SetPaintColor(rgba) => {
                self.state.studio3d.paint_color = rgba;
                Some(Task::none())
            }
            Studio3DMessage::SetPaintRadius(r) => {
                self.state.studio3d.paint_radius = r.clamp(0.01, 0.35);
                Some(Task::none())
            }
            Studio3DMessage::SetPaintStrength(s) => {
                self.state.studio3d.paint_strength = s.clamp(0.1, 1.0);
                Some(Task::none())
            }

            // ── P1-2: Interactive Animation Timeline ─────────────────────────
            Studio3DMessage::ToggleTimelinePlay => {
                self.state.studio3d.timeline_playing = !self.state.studio3d.timeline_playing;
                Some(Task::none())
            }
            Studio3DMessage::TimelineTick => {
                let st = &mut self.state.studio3d;
                if !st.timeline_playing {
                    return Some(Task::none());
                }
                let tl = &mut st.scene.timeline;
                if tl.current_frame < tl.frame_end {
                    tl.current_frame += 1;
                } else if st.timeline_loop {
                    tl.current_frame = tl.frame_start;
                } else {
                    st.timeline_playing = false;
                }
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::ScrubFrame(frame) => {
                let st = &mut self.state.studio3d;
                let clamped = frame.clamp(st.scene.timeline.frame_start, st.scene.timeline.frame_end);
                st.scene.timeline.current_frame = clamped;
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::SetTimelineInterp(interp) => {
                self.state.studio3d.timeline_interp = interp;
                Some(Task::none())
            }
            Studio3DMessage::DeleteKeyframeAtCurrent(target) => {
                let cur = self.state.studio3d.scene.timeline.current_frame;
                let mut cmds = Vec::new();
                if target == "all" || target == "node" {
                    if let Some(id) = self.state.studio3d.scene.selected_id {
                        cmds.push(Edit::RemoveKeyframe {
                            frame: cur,
                            target: "node".into(),
                            node_id: Some(id),
                        });
                    }
                }
                if target == "all" || target == "camera" {
                    cmds.push(Edit::RemoveKeyframe {
                        frame: cur,
                        target: "camera".into(),
                        node_id: None,
                    });
                }
                if target == "all" || target == "lighting" {
                    cmds.push(Edit::RemoveKeyframe {
                        frame: cur,
                        target: "lighting".into(),
                        node_id: None,
                    });
                }
                if !cmds.is_empty() {
                    if let Err(err) = self.state.studio3d.edit(&cmds) {
                        self.state.studio3d.error = Some(format!("{err:#}"));
                    } else {
                        self.state.studio3d.notice = Some(format!("已删除第 {cur} 帧关键帧"));
                        self.state.studio3d.error = None;
                    }
                }
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::MoveKeyframe {
                target,
                from_frame,
                to_frame,
            } => {
                let st = &mut self.state.studio3d;
                let selected_id = st.scene.selected_id;
                let mut draft = st.scene.clone();
                match draft.timeline.move_keyframe(&target, selected_id, from_frame, to_frame) {
                    Ok(true) => {
                        st.push_undo();
                        draft.timeline.current_frame = to_frame;
                        st.scene = draft;
                        st.scene.bump_revision();
                        st.notice = Some(format!("已将关键帧从第 {from_frame} 帧移至第 {to_frame} 帧"));
                        st.error = None;
                    }
                    Ok(false) => {}
                    Err(err) => {
                        st.error = Some(format!("移动关键帧失败：{err:#}"));
                    }
                }
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }

            // ── P1-3: Visual Local Asset Browser ─────────────────────────────
            Studio3DMessage::SetLeftTab(tab) => {
                self.state.studio3d.left_tab = tab;
                if tab == LeftSidebarTab::Assets {
                    return Some(self.refresh_asset_browser_task());
                }
                Some(Task::none())
            }
            Studio3DMessage::RefreshAssetBrowser => Some(self.refresh_asset_browser_task()),
            Studio3DMessage::AssetBrowserLoaded(res) => {
                match res {
                    Ok((entries, diag, thumbs)) => {
                        self.state.studio3d.asset_entries = entries;
                        self.state.studio3d.asset_diagnostics = Some(diag);
                        self.state.studio3d.asset_thumbs.clear();
                        for (id, bytes) in thumbs {
                            self.state
                                .studio3d
                                .asset_thumbs
                                .insert(id, iced::widget::image::Handle::from_bytes(bytes));
                        }
                    }
                    Err(e) => {
                        self.state.studio3d.error = Some(format!("刷新资产库失败：{e}"));
                    }
                }
                Some(Task::none())
            }
            Studio3DMessage::AssetSaveNameChanged(name) => {
                self.state.studio3d.asset_save_name = name;
                self.state.studio3d.pending_asset_overwrite = None;
                Some(Task::none())
            }
            Studio3DMessage::AssetSaveLicenseChanged(license) => {
                self.state.studio3d.asset_save_license = license.clone();
                if let Some(pending) = self.state.studio3d.pending_asset_overwrite.as_mut() {
                    pending.license = license;
                }
                Some(Task::none())
            }
            Studio3DMessage::AssetSearchChanged(q) => {
                self.state.studio3d.asset_search = q;
                Some(Task::none())
            }
            Studio3DMessage::SaveCurrentToAssetLibrary { selection_only } => {
                let raw_name = self.state.studio3d.asset_save_name.trim().to_owned();
                let name = if raw_name.is_empty() {
                    if selection_only {
                        self.state
                            .studio3d
                            .scene
                            .selected_node()
                            .map(|n| n.name.clone())
                            .unwrap_or_else(|| "选中资产".into())
                    } else {
                        self.state.studio3d.scene.title.clone()
                    }
                } else {
                    raw_name
                };
                let id = stable_asset_id(&name);
                let license = if self.state.studio3d.asset_save_license.trim().is_empty() {
                    "Proprietary".to_owned()
                } else {
                    self.state.studio3d.asset_save_license.trim().to_owned()
                };
                let dir = self.studio3d_asset_library_dir();
                // Check for existing asset ID and require explicit confirmation instead of silent overwrite.
                if let Ok(lib) = AssetLibrary::load(&dir)
                    && lib.get(&id).is_some()
                {
                    self.state.studio3d.pending_asset_overwrite = Some(PendingAssetSave {
                        id: id.clone(),
                        name: name.clone(),
                        license,
                        selection_only,
                    });
                    self.state.studio3d.notice = Some(format!(
                        "资产「{name}」({id}) 已存在，请点击「确认覆盖」或修改名称"
                    ));
                    self.state.studio3d.error = None;
                    return Some(Task::none());
                }
                Some(self.execute_desktop_asset_save(id, name, license, selection_only, false))
            }
            Studio3DMessage::ConfirmAssetOverwrite => {
                if let Some(pending) = self.state.studio3d.pending_asset_overwrite.take() {
                    return Some(self.execute_desktop_asset_save(
                        pending.id,
                        pending.name,
                        pending.license,
                        pending.selection_only,
                        true,
                    ));
                }
                Some(Task::none())
            }
            Studio3DMessage::CancelAssetOverwrite => {
                self.state.studio3d.pending_asset_overwrite = None;
                self.state.studio3d.notice = Some("已取消覆盖本地资产".into());
                Some(Task::none())
            }
            Studio3DMessage::InstantiateLibraryAsset { id, shared } => {
                let dir = self.studio3d_asset_library_dir();
                let rev = self.state.studio3d.edit_revision;
                let args = json!({
                    "action": "instantiate",
                    "library_dir": dir.to_string_lossy(),
                    "id": id,
                    "expected_revision": rev,
                    "mode": if shared { "shared" } else { "copy" },
                    "offset": [0.0, 0.0, 0.0],
                });
                if let Err(e) = super::assets::handle_asset_library(&mut self.state.studio3d, args) {
                    self.state.studio3d.error = Some(format!("实例化资产失败：{e:#}"));
                } else {
                    self.state.studio3d.error = None;
                }
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::ReloadLibraryAsset(id) => {
                let dir = self.studio3d_asset_library_dir();
                let rev = self.state.studio3d.edit_revision;
                let args = json!({
                    "action": "reload_shared",
                    "library_dir": dir.to_string_lossy(),
                    "id": id,
                    "expected_revision": rev,
                });
                match super::assets::handle_asset_library(&mut self.state.studio3d, args) {
                    Ok(v) => {
                        let n = v["updated_shared_instances"].as_u64().unwrap_or(0);
                        self.state.studio3d.notice = Some(format!("已重载 {n} 个共享资产实例"));
                        self.state.studio3d.error = None;
                    }
                    Err(e) => {
                        self.state.studio3d.error = Some(format!("重载共享资产失败：{e:#}"));
                    }
                }
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }

            // ── P1-4: Interactive Node Graph Editor ──────────────────────────
            Studio3DMessage::ToggleNodeEditor => {
                let open = !self.state.studio3d.node_editor_open;
                self.state.studio3d.node_editor_open = open;
                self.state.studio3d.workspace = if open {
                    self.state.studio3d.timeline_expanded = false;
                    Studio3DWorkspace::Nodes
                } else if self.state.studio3d.timeline_expanded {
                    Studio3DWorkspace::Animation
                } else {
                    Studio3DWorkspace::Modeling
                };
                Some(Task::none())
            }
            Studio3DMessage::SetNodeEditorTab(tab) => {
                self.state.studio3d.node_editor_open = true;
                self.state.studio3d.timeline_expanded = false;
                self.state.studio3d.workspace = Studio3DWorkspace::Nodes;
                self.state.studio3d.node_editor_tab = tab;
                self.state.studio3d.node_editor_selected_id = None;
                Some(Task::none())
            }
            Studio3DMessage::SetWorkspace(ws) => {
                let st = &mut self.state.studio3d;
                st.workspace = ws;
                st.open_menu = None;
                match ws {
                    Studio3DWorkspace::Modeling => {
                        st.node_editor_open = false;
                        st.timeline_expanded = false;
                    }
                    Studio3DWorkspace::Nodes => {
                        st.node_editor_open = true;
                        st.timeline_expanded = false;
                    }
                    Studio3DWorkspace::Animation => {
                        st.node_editor_open = false;
                        st.timeline_expanded = true;
                    }
                }
                Some(Task::none())
            }
            Studio3DMessage::SetInspectorTab(tab) => {
                self.state.studio3d.inspector_tab = tab;
                self.state.studio3d.open_menu = None;
                Some(Task::none())
            }
            Studio3DMessage::ToggleTopMenu(menu) => {
                let st = &mut self.state.studio3d;
                st.open_menu = if st.open_menu == menu { None } else { menu };
                Some(Task::none())
            }
            Studio3DMessage::ToggleTimelineExpanded => {
                let st = &mut self.state.studio3d;
                st.timeline_expanded = !st.timeline_expanded;
                if st.timeline_expanded {
                    st.node_editor_open = false;
                    st.workspace = Studio3DWorkspace::Animation;
                } else if !st.node_editor_open {
                    st.workspace = Studio3DWorkspace::Modeling;
                }
                Some(Task::none())
            }
            Studio3DMessage::SelectGraphNode(id) => {
                self.state.studio3d.node_editor_selected_id = id;
                Some(Task::none())
            }
            Studio3DMessage::MoveGraphNode(id, pos) => {
                self.state.studio3d.node_editor_positions.insert(id, pos);
                Some(Task::none())
            }
            Studio3DMessage::PanNodeEditor(delta) => {
                self.state.studio3d.node_editor_pan[0] =
                    (self.state.studio3d.node_editor_pan[0] + delta[0]).clamp(-1200.0, 1200.0);
                self.state.studio3d.node_editor_pan[1] =
                    (self.state.studio3d.node_editor_pan[1] + delta[1]).clamp(-800.0, 800.0);
                Some(Task::none())
            }
            Studio3DMessage::ZoomNodeEditor(delta) => {
                self.state.studio3d.node_editor_zoom =
                    (self.state.studio3d.node_editor_zoom * (1.0 + delta * 0.12)).clamp(0.55, 1.80);
                Some(Task::none())
            }
            Studio3DMessage::ResetNodeEditorView => {
                self.state.studio3d.node_editor_pan = [0.0, 0.0];
                self.state.studio3d.node_editor_zoom = 1.0;
                self.state.studio3d.node_editor_positions.clear();
                Some(Task::none())
            }
            Studio3DMessage::AddGraphNode(kind) => {
                self.handle_add_graph_node(&kind);
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::RemoveGraphNode(nid) => {
                self.handle_remove_graph_node(nid);
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::WireGraphNode {
                target_id,
                slot,
                source_id,
            } => {
                self.handle_wire_graph_node(target_id, &slot, source_id);
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            Studio3DMessage::AdjustGraphParam {
                node_id,
                param,
                delta,
            } => {
                self.handle_adjust_graph_param(node_id, &param, delta);
                self.refresh_studio3d_offscreen_if_needed();
                Some(Task::none())
            }
            _ => None,
        }
    }

    fn execute_desktop_asset_save(
        &mut self,
        id: String,
        name: String,
        license: String,
        selection_only: bool,
        overwrite: bool,
    ) -> Task<Message> {
        let dir = self.studio3d_asset_library_dir();
        let args = json!({
            "action": "save",
            "library_dir": dir.to_string_lossy(),
            "id": id,
            "name": name,
            "category": "desktop",
            "license": license,
            "selection_only": selection_only,
            "render_thumbnail": true,
            "overwrite": overwrite,
        });
        match super::assets::handle_asset_library(&mut self.state.studio3d, args) {
            Ok(_) => {
                self.state.studio3d.asset_save_name.clear();
                self.state.studio3d.pending_asset_overwrite = None;
                self.state.studio3d.notice = Some(format!(
                    "已保存资产「{name}」（{license}）至本地资产库"
                ));
                self.state.studio3d.error = None;
                self.refresh_asset_browser_task()
            }
            Err(e) => {
                self.state.studio3d.error = Some(format!("保存资产失败：{e:#}"));
                Task::none()
            }
        }
    }

    fn handle_add_graph_node(&mut self, kind: &str) {
        let st = &mut self.state.studio3d;
        let Some(active) = st.scene.selected_node().filter(|n| !n.is_group) else {
            st.error = Some("请先选中一个网格对象再添加节点".into());
            return;
        };
        match st.node_editor_tab {
            NodeEditorTab::Material => {
                let gname = active
                    .material_graph
                    .clone()
                    .unwrap_or_else(|| format!("mat_graph_{}", active.id));
                let mut g = st
                    .scene
                    .material_graphs
                    .get(&gname)
                    .cloned()
                    .unwrap_or_else(|| MaterialGraph {
                        nodes: vec![MaterialNode {
                            id: 1,
                            kind: MaterialNodeKind::BsdfOutput {
                                base_color_node: None,
                                base_color: [0.76, 0.78, 0.80],
                                metallic: active.material.metallic,
                                roughness: active.material.roughness,
                                transmission: active.material.transmission,
                                ior: active.material.ior,
                                sheen: active.material.sheen,
                            },
                        }],
                    });
                let next_id = g.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                let prev_non_out: Vec<u32> = g
                    .nodes
                    .iter()
                    .filter(|n| !matches!(n.kind, MaterialNodeKind::BsdfOutput { .. }))
                    .map(|n| n.id)
                    .collect();
                let new_node = match kind {
                    "checker" => MaterialNode {
                        id: next_id,
                        kind: MaterialNodeKind::Checker {
                            scale: 8.0,
                            color_a: [0.18, 0.36, 0.58],
                            color_b: [0.90, 0.84, 0.72],
                        },
                    },
                    "mix" => {
                        if prev_non_out.len() < 2 {
                            st.error = Some(
                                "颜色混合节点需要至少 2 个上游材质节点（请先添加噪声或棋盘节点）"
                                    .into(),
                            );
                            return;
                        }
                        MaterialNode {
                            id: next_id,
                            kind: MaterialNodeKind::MixColor {
                                factor: 0.5,
                                factor_node: None,
                                a: prev_non_out[prev_non_out.len() - 2],
                                b: prev_non_out[prev_non_out.len() - 1],
                            },
                        }
                    }
                    "noise" => MaterialNode {
                        id: next_id,
                        kind: MaterialNodeKind::Noise {
                            scale: 6.0,
                            detail: 4,
                            color_a: [0.20, 0.42, 0.52],
                            color_b: [0.88, 0.68, 0.48],
                        },
                    },
                    other => {
                        st.error = Some(format!("不支持的材质节点类型：{other}"));
                        return;
                    }
                };
                g.nodes.insert(0, new_node);
                if let Some(out) = g
                    .nodes
                    .iter_mut()
                    .find(|n| matches!(n.kind, MaterialNodeKind::BsdfOutput { .. }))
                    && let MaterialNodeKind::BsdfOutput {
                        ref mut base_color_node,
                        ..
                    } = out.kind
                {
                    *base_color_node = Some(next_id);
                }
                if let Err(e) = st.edit(&[Edit::SetMaterialGraph {
                    name: gname,
                    graph: g,
                    resolution: Some(128),
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.node_editor_selected_id = Some(next_id);
                    st.error = None;
                }
            }
            NodeEditorTab::Geometry => {
                let gname = active
                    .geometry_graph
                    .clone()
                    .unwrap_or_else(|| format!("geo_graph_{}", active.id));
                let mut g = st
                    .scene
                    .geometry_graphs
                    .get(&gname)
                    .cloned()
                    .unwrap_or_else(|| {
                        let prim = active
                            .model
                            .primitive
                            .clone()
                            .unwrap_or(ParametricPrimitive::Box {
                                width: 0.35,
                                height: 0.35,
                                depth: 0.35,
                            });
                        GeometryGraph {
                            nodes: vec![
                                GeometryNode {
                                    id: 1,
                                    kind: GeometryNodeKind::Primitive { primitive: prim },
                                },
                                GeometryNode {
                                    id: 2,
                                    kind: GeometryNodeKind::GroupOutput { input: 1 },
                                },
                            ],
                        }
                    });
                let next_id = g.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                let cur_out_input = g
                    .nodes
                    .iter()
                    .find_map(|n| match n.kind {
                        GeometryNodeKind::GroupOutput { input } => Some(input),
                        _ => None,
                    })
                    .unwrap_or(1);
                let new_node = match kind {
                    "radial" => GeometryNode {
                        id: next_id,
                        kind: GeometryNodeKind::RadialArray {
                            input: cur_out_input,
                            axis: Axis::Y,
                            count: 4,
                            radius: 0.35,
                            angle_deg: 360.0,
                        },
                    },
                    "subdivide" => GeometryNode {
                        id: next_id,
                        kind: GeometryNodeKind::Subdivide {
                            input: cur_out_input,
                            levels: 1,
                        },
                    },
                    _ => GeometryNode {
                        id: next_id,
                        kind: GeometryNodeKind::Array {
                            input: cur_out_input,
                            axis: Axis::X,
                            count: 3,
                            offset: 0.45,
                        },
                    },
                };
                g.nodes.insert(g.nodes.len().saturating_sub(1), new_node);
                if let Some(out) = g
                    .nodes
                    .iter_mut()
                    .find(|n| matches!(n.kind, GeometryNodeKind::GroupOutput { .. }))
                    && let GeometryNodeKind::GroupOutput { ref mut input } = out.kind
                {
                    *input = next_id;
                }
                let enabled_bevel_before = active
                    .modifiers
                    .iter()
                    .filter(|m| m.enabled && matches!(m.modifier, Modifier::Bevel { .. }))
                    .count();
                if let Err(e) = st.edit(&[Edit::SetGeometryGraph {
                    name: gname,
                    graph: g,
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.node_editor_selected_id = Some(next_id);
                    st.error = None;
                    let enabled_bevel_after = st
                        .scene
                        .selected_node()
                        .map(|n| {
                            n.modifiers
                                .iter()
                                .filter(|m| m.enabled && matches!(m.modifier, Modifier::Bevel { .. }))
                                .count()
                        })
                        .unwrap_or(0);
                    if enabled_bevel_after < enabled_bevel_before {
                        st.notice = Some(
                            "已应用几何节点图（原盒体倒角与新拓扑不兼容，已自动停用并保留在修改器栈中）"
                                .into(),
                        );
                    }
                }
            }
        }
    }

    fn handle_remove_graph_node(&mut self, nid: u32) {
        let st = &mut self.state.studio3d;
        let Some(active) = st.scene.selected_node().filter(|n| !n.is_group) else {
            return;
        };
        match st.node_editor_tab {
            NodeEditorTab::Material => {
                let Some(gname) = active.material_graph.clone() else {
                    return;
                };
                let Some(mut g) = st.scene.material_graphs.get(&gname).cloned() else {
                    return;
                };
                g.nodes.retain(|n| n.id != nid);
                let fallback = g
                    .nodes
                    .iter()
                    .find(|n| !matches!(n.kind, MaterialNodeKind::BsdfOutput { .. }))
                    .map(|n| n.id);
                for n in &mut g.nodes {
                    if let MaterialNodeKind::BsdfOutput {
                        ref mut base_color_node,
                        ..
                    } = n.kind
                        && *base_color_node == Some(nid)
                    {
                        *base_color_node = fallback;
                    }
                }
                if let Err(e) = st.edit(&[Edit::SetMaterialGraph {
                    name: gname,
                    graph: g,
                    resolution: Some(128),
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.node_editor_selected_id = fallback;
                    st.error = None;
                }
            }
            NodeEditorTab::Geometry => {
                let Some(gname) = active.geometry_graph.clone() else {
                    return;
                };
                let Some(mut g) = st.scene.geometry_graphs.get(&gname).cloned() else {
                    return;
                };
                let upstream = g
                    .nodes
                    .iter()
                    .find(|n| n.id == nid)
                    .and_then(|n| match n.kind {
                        GeometryNodeKind::Transform { input, .. }
                        | GeometryNodeKind::Array { input, .. }
                        | GeometryNodeKind::RadialArray { input, .. }
                        | GeometryNodeKind::Subdivide { input, .. } => Some(input),
                        _ => None,
                    })
                    .unwrap_or(1);
                g.nodes.retain(|n| n.id != nid);
                for n in &mut g.nodes {
                    match &mut n.kind {
                        GeometryNodeKind::Transform { input, .. }
                        | GeometryNodeKind::Array { input, .. }
                        | GeometryNodeKind::RadialArray { input, .. }
                        | GeometryNodeKind::Subdivide { input, .. }
                        | GeometryNodeKind::GroupOutput { input }
                            if *input == nid =>
                        {
                            *input = upstream;
                        }
                        GeometryNodeKind::Merge { inputs } => {
                            inputs.retain(|&x| x != nid);
                            if inputs.is_empty() {
                                inputs.push(upstream);
                            }
                        }
                        _ => {}
                    }
                }
                if let Err(e) = st.edit(&[Edit::SetGeometryGraph {
                    name: gname,
                    graph: g,
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.node_editor_selected_id = Some(upstream);
                    st.error = None;
                }
            }
        }
    }

    fn handle_wire_graph_node(&mut self, target_id: u32, slot: &str, source_id: Option<u32>) {
        let st = &mut self.state.studio3d;
        if source_id == Some(target_id) {
            st.error = Some("不能将节点输出连接到自身输入".into());
            return;
        }
        let Some(active) = st.scene.selected_node().filter(|n| !n.is_group) else {
            return;
        };
        match st.node_editor_tab {
            NodeEditorTab::Material => {
                let Some(gname) = active.material_graph.clone() else {
                    return;
                };
                let Some(mut g) = st.scene.material_graphs.get(&gname).cloned() else {
                    return;
                };
                if let Some(node) = g.nodes.iter_mut().find(|n| n.id == target_id) {
                    match &mut node.kind {
                        MaterialNodeKind::BsdfOutput {
                            base_color_node, ..
                        } if slot == "base_color" => {
                            *base_color_node = source_id;
                        }
                        MaterialNodeKind::ColorRamp { input, .. } if slot == "input" => {
                            if let Some(s) = source_id {
                                *input = s;
                            }
                        }
                        MaterialNodeKind::MixColor { a, b, .. } => {
                            if slot == "a"
                                && let Some(s) = source_id
                            {
                                *a = s;
                            } else if slot == "b"
                                && let Some(s) = source_id
                            {
                                *b = s;
                            }
                        }
                        _ => {}
                    }
                }
                if let Err(e) = st.edit(&[Edit::SetMaterialGraph {
                    name: gname,
                    graph: g,
                    resolution: Some(128),
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.notice = Some(match source_id {
                        Some(s) => format!("已连线：#{s} → #{target_id}.{slot}"),
                        None => format!("已断开 #{target_id}.{slot} 连线"),
                    });
                    st.error = None;
                }
            }
            NodeEditorTab::Geometry => {
                let Some(gname) = active.geometry_graph.clone() else {
                    return;
                };
                let Some(mut g) = st.scene.geometry_graphs.get(&gname).cloned() else {
                    return;
                };
                if let (Some(node), Some(src)) =
                    (g.nodes.iter_mut().find(|n| n.id == target_id), source_id)
                {
                    match &mut node.kind {
                        GeometryNodeKind::GroupOutput { input }
                        | GeometryNodeKind::Transform { input, .. }
                        | GeometryNodeKind::Array { input, .. }
                        | GeometryNodeKind::RadialArray { input, .. }
                        | GeometryNodeKind::Subdivide { input, .. } => *input = src,
                        GeometryNodeKind::Merge { inputs } => {
                            if !inputs.contains(&src) {
                                inputs.push(src);
                            }
                        }
                        _ => {}
                    }
                }
                if let Err(e) = st.edit(&[Edit::SetGeometryGraph {
                    name: gname,
                    graph: g,
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    if let Some(s) = source_id {
                        st.notice = Some(format!("已连线：#{s} → #{target_id}.{slot}"));
                    }
                    st.error = None;
                }
            }
        }
    }

    fn handle_adjust_graph_param(&mut self, node_id: u32, param: &str, delta: f32) {
        let st = &mut self.state.studio3d;
        let Some(active) = st.scene.selected_node().filter(|n| !n.is_group) else {
            return;
        };
        match st.node_editor_tab {
            NodeEditorTab::Material => {
                let Some(gname) = active.material_graph.clone() else {
                    return;
                };
                let Some(mut g) = st.scene.material_graphs.get(&gname).cloned() else {
                    return;
                };
                if let Some(node) = g.nodes.iter_mut().find(|n| n.id == node_id) {
                    match (&mut node.kind, param) {
                        (MaterialNodeKind::Checker { scale, .. }, "scale")
                        | (MaterialNodeKind::Noise { scale, .. }, "scale") => {
                            *scale = (*scale + delta).clamp(1.0, 64.0);
                        }
                        (MaterialNodeKind::Noise { detail, .. }, "detail") => {
                            *detail = (*detail as i32 + delta as i32).clamp(1, 6) as u32;
                        }
                        (MaterialNodeKind::MixColor { factor, .. }, "factor") => {
                            *factor = (*factor + delta).clamp(0.0, 1.0);
                        }
                        (MaterialNodeKind::BsdfOutput { metallic, .. }, "metallic") => {
                            *metallic = (*metallic + delta).clamp(0.0, 1.0);
                        }
                        (MaterialNodeKind::BsdfOutput { roughness, .. }, "roughness") => {
                            *roughness = (*roughness + delta).clamp(0.04, 1.0);
                        }
                        (MaterialNodeKind::BsdfOutput { transmission, .. }, "transmission") => {
                            *transmission = (*transmission + delta).clamp(0.0, 1.0);
                        }
                        _ => {}
                    }
                }
                if let Err(e) = st.edit(&[Edit::SetMaterialGraph {
                    name: gname,
                    graph: g,
                    resolution: Some(128),
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.error = None;
                }
            }
            NodeEditorTab::Geometry => {
                let Some(gname) = active.geometry_graph.clone() else {
                    return;
                };
                let Some(mut g) = st.scene.geometry_graphs.get(&gname).cloned() else {
                    return;
                };
                if let Some(node) = g.nodes.iter_mut().find(|n| n.id == node_id) {
                    match (&mut node.kind, param) {
                        (GeometryNodeKind::Array { count, .. }, "count")
                        | (GeometryNodeKind::RadialArray { count, .. }, "count") => {
                            *count = (*count as i32 + delta as i32).clamp(2, 32) as u32;
                        }
                        (GeometryNodeKind::Array { offset, .. }, "offset") => {
                            *offset = (*offset + delta).clamp(-10.0, 10.0);
                        }
                        (GeometryNodeKind::RadialArray { radius, .. }, "radius") => {
                            *radius = (*radius + delta).clamp(0.05, 10.0);
                        }
                        (GeometryNodeKind::Subdivide { levels, .. }, "levels") => {
                            *levels = (*levels as i32 + delta as i32).clamp(1, 3) as u32;
                        }
                        _ => {}
                    }
                }
                if let Err(e) = st.edit(&[Edit::SetGeometryGraph {
                    name: gname,
                    graph: g,
                }]) {
                    st.error = Some(format!("{e:#}"));
                } else {
                    st.error = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ViewportTool;

    #[test]
    fn p1_surface_paint_timeline_scrub_play_and_interactive_node_editor_work() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));

        // P1-1: Real 3D surface ray-UV paint stroke grouped into a single undo step
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetTool(ViewportTool::TexturePaint)));
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetPaintColor([0.95, 0.15, 0.10, 1.0])));
        let undo_before = app.state.studio3d.undo_stack.len();
        let _ = app.update(Message::Studio3D(Studio3DMessage::PaintSurfaceAt {
            norm_x: 0.50,
            norm_y: 0.50,
            aspect: 1.6,
            begin_stroke: true,
        }));
        let _ = app.update(Message::Studio3D(Studio3DMessage::PaintSurfaceAt {
            norm_x: 0.52,
            norm_y: 0.50,
            aspect: 1.6,
            begin_stroke: false,
        }));
        let _ = app.update(Message::Studio3D(Studio3DMessage::EndPaintStroke));
        assert_eq!(app.state.studio3d.undo_stack.len(), undo_before + 1, "continuous drag must push 1 undo step");
        assert!(app.state.studio3d.scene.nodes[0].material.base_color_tex.is_some());

        // P1-2: Timeline scrubbing & playback tick
        let _ = app.update(Message::Studio3D(Studio3DMessage::ScrubFrame(119)));
        assert_eq!(app.state.studio3d.scene.timeline.current_frame, 119);
        let _ = app.update(Message::Studio3D(Studio3DMessage::ToggleTimelinePlay));
        assert!(app.state.studio3d.timeline_playing);
        let _ = app.update(Message::Studio3D(Studio3DMessage::TimelineTick));
        assert_eq!(app.state.studio3d.scene.timeline.current_frame, 120);
        let _ = app.update(Message::Studio3D(Studio3DMessage::TimelineTick));
        assert_eq!(app.state.studio3d.scene.timeline.current_frame, 1, "loops cleanly back to start");

        // P1-4: Interactive Node Editor add node + live parameter tweak
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Geometry)));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddGraphNode("radial".into())));
        let tris_4 = app.state.studio3d.scene.nodes[0].mesh.triangle_count();
        let added_id = app.state.studio3d.node_editor_selected_id.unwrap();
        let _ = app.update(Message::Studio3D(Studio3DMessage::AdjustGraphParam {
            node_id: added_id,
            param: "count".into(),
            delta: 2.0,
        }));
        let tris_6 = app.state.studio3d.scene.nodes[0].mesh.triangle_count();
        assert!(tris_6 > tris_4, "increasing radial array count in node editor must recompute mesh live");
    }

    #[test]
    fn p0_p1_recheck_regressions_paint_blank_drag_asset_overwrite_ai_export_mix_and_keyframe_move() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let tmp = std::env::temp_dir().join(format!(
            "qa_studio3d_recheck_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        app.state.studio3d.project.path = Some(tmp.join("scene.q3d"));

        // 1. Paint drag-in from empty viewport space must push an undo snapshot on first mesh hit
        //    so Undo ONLY reverts the paint stroke and does NOT leap back over LoadPreset!
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Material)));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddGraphNode("noise".into())));
        assert!(app.state.studio3d.scene.nodes[0].material_graph.is_some());

        // Reload clean default_cube (no material_graph)
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        assert!(app.state.studio3d.scene.nodes[0].material_graph.is_none());
        let undo_after_reload = app.state.studio3d.undo_stack.len();

        let _ = app.update(Message::Studio3D(Studio3DMessage::SetTool(ViewportTool::TexturePaint)));
        // Mouse press on empty background -> misses mesh
        let _ = app.update(Message::Studio3D(Studio3DMessage::PaintSurfaceAt {
            norm_x: 0.02,
            norm_y: 0.02,
            aspect: 1.6,
            begin_stroke: true,
        }));
        assert!(!app.state.studio3d.painting_stroke);
        assert_eq!(app.state.studio3d.undo_stack.len(), undo_after_reload);
        // Drag onto mesh center -> begin_stroke is false, MUST push 1 undo snapshot before painting
        let _ = app.update(Message::Studio3D(Studio3DMessage::PaintSurfaceAt {
            norm_x: 0.50,
            norm_y: 0.50,
            aspect: 1.6,
            begin_stroke: false,
        }));
        let _ = app.update(Message::Studio3D(Studio3DMessage::PaintSurfaceAt {
            norm_x: 0.53,
            norm_y: 0.50,
            aspect: 1.6,
            begin_stroke: false,
        }));
        let _ = app.update(Message::Studio3D(Studio3DMessage::EndPaintStroke));
        assert_eq!(app.state.studio3d.undo_stack.len(), undo_after_reload + 1);
        assert!(app.state.studio3d.scene.nodes[0].material.base_color_tex.is_some());

        // Undo reverts ONLY the paint stroke; must stay on clean default_cube (no mat_graph_1!)
        assert!(app.state.studio3d.undo());
        assert!(app.state.studio3d.scene.nodes[0].material.base_color_tex.is_none());
        assert!(
            app.state.studio3d.scene.nodes[0].material_graph.is_none(),
            "undoing a blank-drag paint stroke must NOT jump back to pre-reload mat_graph_1"
        );

        // 2. Clicking "+ 混合" with < 2 upstream material nodes must report an error, NOT create Noise
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Material)));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddGraphNode("mix".into())));
        assert!(app.state.studio3d.error.is_some());
        assert!(
            app.state.studio3d.scene.nodes[0].material_graph.is_none(),
            "+ 混合 with 0 upstream nodes must NOT silently create Noise"
        );
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddGraphNode("noise".into())));
        let count_after_one = app.state.studio3d.scene.material_graphs["mat_graph_1"].nodes.len();
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddGraphNode("mix".into())));
        assert!(app.state.studio3d.error.is_some());
        assert_eq!(
            app.state.studio3d.scene.material_graphs["mat_graph_1"].nodes.len(),
            count_after_one,
            "+ 混合 with 1 upstream node must NOT silently create another Noise"
        );

        // 3. Geometry graph on default cube auto-disables incompatible Bevel WITHOUT deleting it + notifies user
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        assert_eq!(app.state.studio3d.scene.nodes[0].modifiers.len(), 1);
        assert!(app.state.studio3d.scene.nodes[0].modifiers[0].enabled);
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Geometry)));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddGraphNode("array".into())));
        assert_eq!(
            app.state.studio3d.scene.nodes[0].modifiers.len(),
            1,
            "Bevel must be preserved in stack, not deleted"
        );
        assert!(!app.state.studio3d.scene.nodes[0].modifiers[0].enabled);
        assert!(
            app.state.studio3d.notice.as_deref().unwrap_or("").contains("停用"),
            "user should be explicitly notified that incompatible Bevel was disabled"
        );

        // 4. Asset save: distinct CJK IDs, default Proprietary license, no silent overwrite
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveNameChanged("原木桌子".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::SaveCurrentToAssetLibrary {
            selection_only: false,
        }));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveNameChanged("原木椅子".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveLicenseChanged("CC-BY-4.0".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::SaveCurrentToAssetLibrary {
            selection_only: false,
        }));
        let lib_dir = app.studio3d_asset_library_dir();
        let lib = AssetLibrary::load(&lib_dir).unwrap();
        assert_eq!(lib.entries.len(), 2, "two CJK names saved back-to-back must not collide");
        assert_eq!(lib.entries[0].license, "Proprietary");
        assert_eq!(lib.entries[1].license, "CC-BY-4.0");
        assert_ne!(lib.entries[0].id, lib.entries[1].id);

        // Saving same CJK name again must queue pending_asset_overwrite instead of silently overwriting
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveNameChanged("原木桌子".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveLicenseChanged("MIT".into())));
        let _ = app.update(Message::Studio3D(Studio3DMessage::SaveCurrentToAssetLibrary {
            selection_only: false,
        }));
        assert!(app.state.studio3d.pending_asset_overwrite.is_some());
        // Changing the license while confirmation is pending must update the pending request.
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveLicenseChanged("CC0-1.0".into())));
        assert_eq!(
            app.state.studio3d.pending_asset_overwrite.as_ref().unwrap().license,
            "CC0-1.0"
        );
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetSaveLicenseChanged("MIT".into())));
        assert_eq!(
            app.state.studio3d.pending_asset_overwrite.as_ref().unwrap().license,
            "MIT"
        );
        assert_eq!(
            AssetLibrary::load(&lib_dir).unwrap().get(&lib.entries[0].id).unwrap().license,
            "Proprietary",
            "must NOT overwrite before explicit confirmation"
        );
        let _ = app.update(Message::Studio3D(Studio3DMessage::ConfirmAssetOverwrite));
        assert!(app.state.studio3d.pending_asset_overwrite.is_none());
        assert_eq!(
            AssetLibrary::load(&lib_dir).unwrap().get(&lib.entries[0].id).unwrap().license,
            "MIT"
        );

        // 5. AI asset_library check_export uses evaluated render_scene() (animated frame pose!)
        let nid = app.state.studio3d.scene.nodes[0].id;
        let mut t_end = app.state.studio3d.scene.nodes[0].transform;
        t_end.position = [4.0, 0.5, 0.0];
        app.state.studio3d.scene.timeline.set_node_keyframe(
            nid,
            1,
            app.state.studio3d.scene.nodes[0].transform,
            qa_3d_core::Interpolation::Linear,
        ).unwrap();
        app.state.studio3d.scene.timeline.set_node_keyframe(
            nid,
            21,
            t_end,
            qa_3d_core::Interpolation::Linear,
        ).unwrap();
        app.state.studio3d.scene.timeline.current_frame = 21;
        let glb_out = tmp.join("ai_anim_export.glb");
        super::super::assets::handle_asset_library(
            &mut app.state.studio3d,
            json!({
                "action": "check_export",
                "confirm_bake": true,
                "export_path": glb_out.to_string_lossy(),
                "overwrite": true,
            }),
        )
        .unwrap();
        let imported = qa_3d_core::import_glb_meshes(&glb_out).unwrap();
        let cx = imported[0].1.aabb.center().x;
        assert!(
            (cx - 4.0).abs() < 0.05,
            "AI check_export GLB should reflect animated frame 21 pose (x=4.0), got x={cx}"
        );

        // 6. Direct timeline keyframe move + undo
        let _ = app.update(Message::Studio3D(Studio3DMessage::MoveKeyframe {
            target: "node".into(),
            from_frame: 21,
            to_frame: 45,
        }));
        assert!(
            app.state.studio3d.scene.timeline.node_tracks[&nid]
                .iter()
                .any(|k| k.frame == 45)
        );
        assert!(app.state.studio3d.undo());
        assert!(
            app.state.studio3d.scene.timeline.node_tracks[&nid]
                .iter()
                .any(|k| k.frame == 21)
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

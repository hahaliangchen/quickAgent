//! Update handlers for the pure-Rust Medical Workbench (医学工作台).

use crate::QuickAgentApp;
use crate::kernel::{
    MedicalSnapshot, clean_http_error_message, pick_local_file_dialog_with_filter,
    pick_local_folder_dialog_with_title, sanitize_user_input_path, strip_verbatim_prefix,
};
use crate::state::{ActiveDock, MedicalInteractiveOp, MedicalMessage, MedicalToolMode, Message};
use iced::Task;
use serde_json::{Value, json};

impl QuickAgentApp {
    pub(super) fn update_medical(&mut self, msg: MedicalMessage) -> Task<Message> {
        match msg {
            MedicalMessage::Enter(opt_path) => {
                self.state.active_dock = ActiveDock::Medical;
                self.state.medical_studio.error = None;
                if let Some(path) = opt_path.filter(|s| !s.trim().is_empty()) {
                    self.state.medical_studio.path_input = path;
                    return self.update_medical(MedicalMessage::OpenPath);
                }
                self.update_medical(MedicalMessage::RefreshState)
            }
            MedicalMessage::Exit => {
                self.state.medical_studio.cine_playing = false;
                self.state.active_dock = ActiveDock::Office;
                Task::none()
            }
            MedicalMessage::RefreshState => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.medical_studio.loading = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.medical_state().map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Medical(MedicalMessage::StateLoaded(res)),
                )
            }
            MedicalMessage::StateLoaded(res) => {
                self.handle_medical_state_loaded(res, false)
            }
            MedicalMessage::ActionLoaded(res) => {
                self.handle_medical_state_loaded(res, true)
            }
            MedicalMessage::ClearError => {
                self.state.medical_studio.error = None;
                Task::none()
            }
            MedicalMessage::ViewportImageLoaded(idx, rev, res) => {
                if idx < 4
                    && rev >= self.state.medical_studio.viewport_revs[idx]
                    && let Ok(png_bytes) = res
                {
                    self.state.medical_studio.viewport_images[idx] =
                        Some(iced::widget::image::Handle::from_bytes(png_bytes));
                    self.state.medical_studio.viewport_revs[idx] = rev;
                }
                Task::none()
            }
            MedicalMessage::ViewportRgbaLoaded(idx, rev, res) => {
                if idx < 4
                    && rev >= self.state.medical_studio.viewport_revs[idx]
                    && let Ok((w, h, rgba)) = res
                    && rgba.len() == (w as usize) * (h as usize) * 4
                {
                    self.state.medical_studio.viewport_images[idx] =
                        Some(iced::widget::image::Handle::from_rgba(w, h, rgba));
                    self.state.medical_studio.viewport_revs[idx] = rev;
                }
                Task::none()
            }
            MedicalMessage::InteractiveFrameDone { result, draft } => {
                self.state.medical_studio.interactive_in_flight = false;
                if let Ok((snap, frames)) = result {
                    self.state.medical_studio.snapshot = Some(snap);
                    for (idx, w, h, rev, rgba) in frames {
                        if idx < 4
                            && rev >= self.state.medical_studio.viewport_revs[idx]
                            && rgba.len() == (w as usize) * (h as usize) * 4
                        {
                            self.state.medical_studio.viewport_images[idx] =
                                Some(iced::widget::image::Handle::from_rgba(w, h, rgba));
                            self.state.medical_studio.viewport_revs[idx] = rev;
                        }
                    }
                }
                // Immediately flush coalesced drag/scroll deltas accumulated while frame was in flight!
                if let Some(next_op) = self.state.medical_studio.pending_interactive.take() {
                    return self.launch_interactive_op(next_op);
                }
                // After interactive draft drag finishes, immediately upgrade to crisp 512x512 HQ!
                if let Some(hq_vp) = self.state.medical_studio.pending_hq_viewport.take() {
                    if draft {
                        return self.fetch_medical_viewport_rgba(hq_vp, 512, 512, false);
                    }
                }
                Task::none()
            }
            MedicalMessage::InteractiveDragEnded(viewport) => {
                let is_3d = self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.viewports.get(viewport))
                    .is_some_and(|v| v.view_mode == "volume3d");
                if !is_3d {
                    return Task::none();
                }
                if self.state.medical_studio.interactive_in_flight
                    || self.state.medical_studio.pending_interactive.is_some()
                {
                    self.state.medical_studio.pending_hq_viewport = Some(viewport);
                    Task::none()
                } else {
                    self.fetch_medical_viewport_rgba(viewport, 512, 512, false)
                }
            }
            MedicalMessage::SeriesThumbLoaded(series_id, res) => {
                if let Ok(png_bytes) = res {
                    self.state.medical_studio.series_thumbs.insert(
                        series_id,
                        iced::widget::image::Handle::from_bytes(png_bytes),
                    );
                }
                Task::none()
            }
            MedicalMessage::LoadDemo => {
                self.state.medical_studio.pending_points.clear();
                self.state.medical_studio.status = Some("正在生成并载入双期胸部 CT 示例…".into());
                self.run_medical_action(json!({ "action": "load_demo" }))
            }
            MedicalMessage::PathInputChanged(val) => {
                self.state.medical_studio.path_input = val;
                self.state.medical_studio.error = None;
                Task::none()
            }
            MedicalMessage::OpenPath => {
                let cleaned = sanitize_user_input_path(&self.state.medical_studio.path_input);
                if cleaned.is_empty() {
                    let msg = "请先输入或选择 DICOM 文件、.zip 影像压缩包或病例目录路径".to_string();
                    self.state.medical_studio.error = Some(msg.clone());
                    return self.notify_toast(msg, true);
                }
                if cleaned != self.state.medical_studio.path_input {
                    self.state.medical_studio.path_input = cleaned.clone();
                }
                self.state.medical_studio.pending_points.clear();
                self.state.medical_studio.error = None;
                self.state.medical_studio.status = Some(format!("正在解析并载入：{cleaned} …"));
                self.run_medical_action(json!({ "action": "open_study", "path": cleaned }))
            }
            MedicalMessage::PickFolder => self.pick_medical_folder(false),
            MedicalMessage::PickFile => self.pick_medical_file(false),
            MedicalMessage::PickFolderAppend => self.pick_medical_folder(true),
            MedicalMessage::PickFileAppend => self.pick_medical_file(true),
            MedicalMessage::PickedPath(opt) => {
                self.open_picked_medical_path(opt, false)
            }
            MedicalMessage::PickedPathWithMode { path, append } => {
                self.open_picked_medical_path(path, append)
            }
            MedicalMessage::CloseStudy(study_uid) => {
                self.state.medical_studio.pending_points.clear();
                self.run_medical_action(json!({
                    "action": "close_study",
                    "study_uid": study_uid
                }))
            }
            MedicalMessage::SetLayout(layout) => {
                self.state.medical_studio.pending_points.clear();
                self.run_medical_action(json!({ "action": "set_layout", "layout": layout }))
            }
            MedicalMessage::SelectViewport(idx) => {
                self.state.medical_studio.pending_points.clear();
                if self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.active_viewport == idx)
                {
                    return Task::none();
                }
                self.run_medical_action(json!({ "action": "select_viewport", "viewport": idx }))
            }
            MedicalMessage::LoadSeries { viewport, series_id } => {
                self.state.medical_studio.pending_points.clear();
                self.run_medical_action(json!({
                    "action": "load_series",
                    "viewport": viewport,
                    "series_id": series_id
                }))
            }
            MedicalMessage::GotoSlice { viewport, slice } => self.run_medical_action(json!({
                "action": "goto_slice",
                "viewport": viewport,
                "slice": slice
            })),
            MedicalMessage::StepSlice { viewport, delta } => {
                self.queue_or_launch_interactive(MedicalInteractiveOp::StepSlice { viewport, delta })
            }
            MedicalMessage::SetWindowPreset { preset, apply_all } => {
                self.run_medical_action(json!({
                    "action": "set_window",
                    "preset": preset,
                    "apply_all": apply_all
                }))
            }
            MedicalMessage::AdjustWindow {
                delta_center,
                delta_width,
            } => self.run_medical_action(json!({
                "action": "set_window",
                "delta_center": delta_center,
                "delta_width": delta_width
            })),
            MedicalMessage::SetLut(lut) => {
                self.run_medical_action(json!({ "action": "set_lut", "lut": lut }))
            }
            MedicalMessage::TransformAction(mut payload) => {
                payload["action"] = json!("set_transform");
                self.run_medical_action(payload)
            }
            MedicalMessage::QuadMpr3d => {
                self.state.medical_studio.pending_points.clear();
                self.state.medical_studio.status = Some("正在重建三维 MPR + 3D 容积视图…".into());
                self.run_medical_action(json!({ "action": "set_mpr", "quad_mpr_3d": true }))
            }
            MedicalMessage::SetViewMode { viewport, mode } => {
                self.state.medical_studio.pending_points.clear();
                self.run_medical_action(json!({
                    "action": "set_mpr",
                    "viewport": viewport,
                    "view_mode": mode
                }))
            }
            MedicalMessage::ToggleCrosshair => {
                let next = !self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .map(|s| s.viewports.iter().any(|v| v.show_crosshair))
                    .unwrap_or(false);
                self.run_medical_action(json!({
                    "action": "set_mpr",
                    "show_crosshair": next,
                    "apply_all": true
                }))
            }
            MedicalMessage::SetSlab { mode, thickness_mm } => {
                let mut payload = json!({ "action": "set_slab", "slab_mode": mode });
                if let Some(mm) = thickness_mm {
                    payload["slab_thickness_mm"] = json!(mm);
                }
                self.run_medical_action(payload)
            }
            MedicalMessage::Set3dAction(mut payload) => {
                payload["action"] = json!("set_3d");
                self.run_medical_action(payload)
            }
            MedicalMessage::ViewportOrbit3d {
                viewport,
                delta_yaw,
                delta_pitch,
            } => self.queue_or_launch_interactive(MedicalInteractiveOp::Orbit3d {
                viewport,
                delta_yaw,
                delta_pitch,
            }),
            MedicalMessage::ToggleSyncScroll => {
                let next = !self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .map(|s| s.sync_scroll)
                    .unwrap_or(true);
                self.run_medical_action(json!({ "action": "set_options", "sync_scroll": next }))
            }
            MedicalMessage::ToggleMaskIdentity => {
                let next = !self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .map(|s| s.mask_identity)
                    .unwrap_or(false);
                self.run_medical_action(json!({ "action": "set_options", "mask_identity": next }))
            }
            MedicalMessage::ToggleOverlay => {
                let next = !self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.viewports.get(s.active_viewport))
                    .map(|v| v.show_overlay)
                    .unwrap_or(true);
                self.run_medical_action(json!({ "action": "set_options", "show_overlay": next }))
            }
            MedicalMessage::ToggleAnnotations => {
                let next = !self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.viewports.get(s.active_viewport))
                    .map(|v| v.show_annotations)
                    .unwrap_or(true);
                self.run_medical_action(json!({ "action": "set_options", "show_annotations": next }))
            }
            MedicalMessage::ToggleCine => {
                self.state.medical_studio.cine_playing = !self.state.medical_studio.cine_playing;
                Task::none()
            }
            MedicalMessage::CineTick => {
                if !self.state.medical_studio.cine_playing
                    || self.state.active_dock != ActiveDock::Medical
                {
                    return Task::none();
                }
                let Some(snap) = self.state.medical_studio.snapshot.as_ref() else {
                    return Task::none();
                };
                let vp_idx = snap.active_viewport;
                let Some(vp) = snap.viewports.get(vp_idx) else {
                    return Task::none();
                };
                if vp.slice_count <= 1 {
                    return Task::none();
                }
                let next_one_based = ((vp.slice_index + 1) % vp.slice_count) + 1;
                self.run_medical_action(json!({
                    "action": "goto_slice",
                    "viewport": vp_idx,
                    "slice": next_one_based
                }))
            }
            MedicalMessage::SetTool(tool) => {
                self.state.medical_studio.active_tool = tool;
                self.state.medical_studio.pending_points.clear();
                self.state.medical_studio.pending_viewport = None;
                Task::none()
            }
            MedicalMessage::SetMarkupColor(hex) => {
                self.state.medical_studio.markup_color = hex;
                Task::none()
            }
            MedicalMessage::ViewportClick {
                viewport,
                norm_x,
                norm_y,
            } => {
                let Some(snap) = self.state.medical_studio.snapshot.as_ref() else {
                    return Task::none();
                };
                let Some(vp) = snap.viewports.get(viewport) else {
                    return Task::none();
                };
                if vp.series_id.is_none() || vp.cols == 0 || vp.rows == 0 {
                    return self.run_medical_action(json!({
                        "action": "select_viewport",
                        "viewport": viewport
                    }));
                }

                if vp.view_mode == "volume3d" {
                    return self.run_medical_action(json!({
                        "action": "select_viewport",
                        "viewport": viewport
                    }));
                }

                let tool = self.state.medical_studio.active_tool;
                if tool == MedicalToolMode::Crosshair || vp.view_mode != "axial" {
                    return self.run_medical_action(json!({
                        "action": "set_mpr",
                        "viewport": viewport,
                        "click_norm_x": norm_x,
                        "click_norm_y": norm_y
                    }));
                }

                // Inverse-map normalized square canvas coordinates to DICOM image pixel (ix, iy).
                let (ix, iy) = map_norm_to_image_px(norm_x, norm_y, vp);

                if tool == MedicalToolMode::WindowLevel {
                    return self.run_medical_action(json!({
                        "action": "select_viewport",
                        "viewport": viewport
                    }));
                }
                if tool == MedicalToolMode::Probe {
                    self.state.medical_studio.pending_points.clear();
                    return self.run_medical_action(json!({
                        "action": "probe_hu",
                        "viewport": viewport,
                        "x": ix,
                        "y": iy
                    }));
                }

                if self.state.medical_studio.pending_viewport != Some(viewport) {
                    self.state.medical_studio.pending_points.clear();
                    self.state.medical_studio.pending_viewport = Some(viewport);
                }
                self.state.medical_studio.pending_points.push([ix, iy]);

                let needed = tool.required_points();
                if self.state.medical_studio.pending_points.len() >= needed {
                    let pts = std::mem::take(&mut self.state.medical_studio.pending_points);
                    self.state.medical_studio.pending_viewport = None;
                    if let Some(kind) = tool.api_kind() {
                        return self.run_medical_action(json!({
                            "action": "measure",
                            "viewport": viewport,
                            "kind": kind,
                            "points": pts,
                            "created_by": "user"
                        }));
                    }
                } else if snap.active_viewport != viewport {
                    return self.run_medical_action(json!({
                        "action": "select_viewport",
                        "viewport": viewport
                    }));
                }
                Task::none()
            }
            MedicalMessage::ViewportDragWindow {
                viewport,
                delta_width,
                delta_center,
            } => self.queue_or_launch_interactive(MedicalInteractiveOp::DragWindow {
                viewport,
                delta_width,
                delta_center,
            }),
            MedicalMessage::ViewportDragPan {
                viewport,
                delta_pan_x,
                delta_pan_y,
            } => self.queue_or_launch_interactive(MedicalInteractiveOp::DragPan {
                viewport,
                delta_pan_x,
                delta_pan_y,
            }),
            MedicalMessage::ViewportCommitFreehand {
                viewport,
                points,
                closed,
            } => {
                let kind = if closed { "freehand_loop" } else { "freehand" };
                let label = if closed { "圈选病灶" } else { "手绘标注" };
                let color = self.state.medical_studio.markup_color.clone();
                self.run_medical_action(json!({
                    "action": "annotate",
                    "viewport": viewport,
                    "kind": kind,
                    "normalized": true,
                    "points": points,
                    "color": color,
                    "label": label,
                    "created_by": "user"
                }))
            }
            MedicalMessage::SendToDesignStudio => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接，无法发送至绘图工作台", true);
                };
                let (vp_idx, title) = self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .map(|s| {
                        let idx = s.active_viewport;
                        let vp_lbl = s
                            .viewports
                            .get(idx)
                            .map(|v| format!("{} S{}", v.view_mode, v.slice_index + 1))
                            .unwrap_or_else(|| format!("VP{}", idx + 1));
                        (idx, format!("医学影像底图 ({vp_lbl})"))
                    })
                    .unwrap_or((0, "医学影像底图".into()));
                self.state.medical_studio.status = Some("正在将当前阅片视图送入 PS 精修工作台…".into());
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let png = client
                                .medical_viewport_image(vp_idx, 768, 768)
                                .map_err(|e| e.to_string())?;
                            Ok((title, png))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Medical(MedicalMessage::DesignHandoffReady(res)),
                )
            }
            MedicalMessage::DesignHandoffReady(Ok((layer_title, png_bytes))) => {
                let Ok(dyn_img) = image::load_from_memory(&png_bytes) else {
                    return self.notify_toast("无法解析当前医学影像帧", true);
                };
                let rgba = dyn_img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let mut bitmap = rust_design::TiledBitmap::new();
                for y in 0..h {
                    let ty = (y as i32).div_euclid(rust_design::TILE_SIZE);
                    let ly = (y as i32).rem_euclid(rust_design::TILE_SIZE) as usize;
                    for x in 0..w {
                        let px = rgba.get_pixel(x, y).0;
                        if px[3] == 0 {
                            continue;
                        }
                        let tx = (x as i32).div_euclid(rust_design::TILE_SIZE);
                        let lx = (x as i32).rem_euclid(rust_design::TILE_SIZE) as usize;
                        let tile = bitmap.tile_or_insert_mut(tx, ty);
                        let off = (ly * rust_design::TILE_SIZE as usize + lx) * 4;
                        tile[off..off + 4].copy_from_slice(&px);
                    }
                }

                let mut doc = rust_design::DesignDocument::from_template(
                    rust_design::DesignTemplate::BlankSvg512,
                );
                doc.artboard.width = w as f32;
                doc.artboard.height = h as f32;
                doc.artboard.background = rust_design::Rgba8::rgb(6, 9, 13);
                doc.layers.clear();

                let mut base_layer = rust_design::DesignNode::new(
                    layer_title,
                    rust_design::NodeKind::Raster { bitmap },
                );
                base_layer.locked = true;
                doc.layers.push(base_layer);

                let markup_layer = rust_design::DesignNode::new(
                    "病灶圈选标注层",
                    rust_design::NodeKind::Raster {
                        bitmap: rust_design::TiledBitmap::new(),
                    },
                );
                let markup_id = markup_layer.id.clone();
                doc.layers.push(markup_layer);

                self.state.medical_studio.cine_playing = false;
                self.state.active_dock = ActiveDock::Design;
                self.state.design_studio.apply_document(None, doc);
                self.state.design_studio.set_single_selection(Some(markup_id));
                self.state.design_studio.tool = crate::state::DesignTool::Brush;
                self.state.design_studio.brush_color = rust_design::Rgba8::rgb(244, 63, 94);
                self.state.design_studio.active_fill = rust_design::Rgba8::rgb(244, 63, 94);
                self.state.design_studio.brush_radius = 4.0;
                self.state.design_studio.notice = Some(
                    "已从医学工作台导入影像底图（已锁定），可直接使用画笔/钢笔/文字标注并导出 PNG"
                        .into(),
                );
                self.notify_toast("已进入 PS 精修标注模式（医学底图已锁定保护）", false)
            }
            MedicalMessage::DesignHandoffReady(Err(err)) => {
                self.state.medical_studio.error = Some(err.clone());
                self.notify_toast(format!("发送到 PS 失败：{err}"), true)
            }
            MedicalMessage::RemoveAnnotation(id) => self.run_medical_action(json!({
                "action": "remove_annotation",
                "id": id
            })),
            MedicalMessage::ClearAnnotations => self.run_medical_action(json!({
                "action": "remove_annotation",
                "clear_all": true
            })),
            MedicalMessage::Undo => self.run_medical_action(json!({ "action": "undo" })),
            MedicalMessage::Redo => self.run_medical_action(json!({ "action": "redo" })),
            MedicalMessage::ToggleTagsDrawer => {
                self.state.medical_studio.show_tags_drawer =
                    !self.state.medical_studio.show_tags_drawer;
                if self.state.medical_studio.show_tags_drawer {
                    self.fetch_medical_tags()
                } else {
                    Task::none()
                }
            }
            MedicalMessage::TagFilterChanged(val) => {
                self.state.medical_studio.tag_filter = val;
                if self.state.medical_studio.show_tags_drawer {
                    self.fetch_medical_tags()
                } else {
                    Task::none()
                }
            }
            MedicalMessage::TagsLoaded(res) => {
                match res {
                    Ok(tags) => self.state.medical_studio.tags = tags,
                    Err(err) => self.state.medical_studio.error = Some(err),
                }
                Task::none()
            }
            MedicalMessage::ExportAliasChanged(val) => {
                self.state.medical_studio.export_alias = val;
                Task::none()
            }
            MedicalMessage::AnonymizeExport(format) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let alias = {
                    let s = self.state.medical_studio.export_alias.trim();
                    if s.is_empty() {
                        "ANON-CASE".to_string()
                    } else {
                        s.to_string()
                    }
                };
                let raw_ws = self.state.active_workspace();
                let ws_root = if raw_ws.trim().is_empty() {
                    std::env::temp_dir().to_string_lossy().into_owned()
                } else {
                    raw_ws
                };
                let out_dir = std::path::PathBuf::from(ws_root)
                    .join("medical_anonymized")
                    .join(&alias);
                let out_str = strip_verbatim_prefix(&out_dir.to_string_lossy());
                let payload = json!({
                    "action": "anonymize_export",
                    "output_dir": out_str,
                    "patient_alias": alias,
                    "format": format
                });
                self.state.medical_studio.status = Some("正在脱敏导出…".into());
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let res = client.medical_action(&payload).map_err(|e| e.to_string())?;
                            let count = res["exported_files"]
                                .as_array()
                                .map(|a| a.len())
                                .unwrap_or(0);
                            Ok(format!("已脱敏导出 {count} 个文件到 {out_str}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Medical(MedicalMessage::ExportFinished(r)),
                )
            }
            MedicalMessage::ExportFinished(res) => {
                match res {
                    Ok(msg) => {
                        self.state.medical_studio.status = Some(msg);
                        self.state.medical_studio.error = None;
                    }
                    Err(err) => self.state.medical_studio.error = Some(err),
                }
                Task::none()
            }
            MedicalMessage::ActionPoll(res) => {
                self.state.medical_studio.action_polling = false;
                if let Ok(val) = res {
                    if let Some(seq) = val["latest_seq"].as_u64() {
                        self.state.medical_studio.action_seq = seq;
                    }
                    if let Some(actions) = val["actions"].as_array()
                        && !actions.is_empty()
                    {
                        let should_focus = actions.iter().any(|a| {
                            a["params"]["focus"].as_bool().unwrap_or(false)
                        });
                        if should_focus {
                            self.state.active_dock = ActiveDock::Medical;
                        }
                        return self.update_medical(MedicalMessage::RefreshState);
                    }
                }
                Task::none()
            }
        }
    }

    fn handle_medical_state_loaded(
        &mut self,
        res: Result<MedicalSnapshot, String>,
        from_user_action: bool,
    ) -> Task<Message> {
        self.state.medical_studio.loading = false;
        self.state.medical_studio.status = None;
        match res {
            Ok(snap) => {
                let rev = snap.revision;
                let has_studies = !snap.studies.is_empty();
                let visible = snap.visible_viewport_count();
                let loaded_indices: Vec<usize> = (0..visible)
                    .filter(|&i| {
                        snap.viewports
                            .get(i)
                            .and_then(|v| v.series_id.as_ref())
                            .is_some()
                    })
                    .collect();
                let show_tags = self.state.medical_studio.show_tags_drawer;
                let series_ids: Vec<String> = snap
                    .studies
                    .iter()
                    .flat_map(|st| st.series.iter().map(|s| s.series_id.clone()))
                    .collect();
                let series_set: std::collections::HashSet<&str> =
                    series_ids.iter().map(String::as_str).collect();
                self.state
                    .medical_studio
                    .series_thumbs
                    .retain(|sid, _| series_set.contains(sid.as_str()));
                for idx in 0..4 {
                    if idx >= visible
                        || snap
                            .viewports
                            .get(idx)
                            .and_then(|v| v.series_id.as_ref())
                            .is_none()
                    {
                        self.state.medical_studio.viewport_images[idx] = None;
                        self.state.medical_studio.viewport_revs[idx] = 0;
                    }
                }
                self.state.medical_studio.snapshot = Some(snap);
                if from_user_action || has_studies {
                    self.state.medical_studio.error = None;
                }

                let mut tasks = Vec::new();
                if let Some(client) = self.state.client.clone() {
                    for sid in series_ids {
                        if !self.state.medical_studio.series_thumbs.contains_key(&sid) {
                            let c = client.clone();
                            let sid_req = sid.clone();
                            tasks.push(Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        c.medical_series_thumbnail(&sid_req)
                                            .map_err(|e| e.to_string())
                                    })
                                    .await
                                    .unwrap_or_else(|e| Err(e.to_string()))
                                },
                                move |res| {
                                    Message::Medical(MedicalMessage::SeriesThumbLoaded(sid, res))
                                },
                            ));
                        }
                    }
                    for idx in loaded_indices {
                        if self.state.medical_studio.viewport_revs[idx] != rev
                            || self.state.medical_studio.viewport_images[idx].is_none()
                        {
                            tasks.push(self.fetch_medical_viewport_rgba(idx, 512, 512, false));
                        }
                    }
                }
                if show_tags {
                    tasks.push(self.fetch_medical_tags());
                }
                Task::batch(tasks)
            }
            Err(err) => {
                let clean = clean_http_error_message(&err);
                self.state.medical_studio.error = Some(clean.clone());
                if from_user_action {
                    self.notify_toast(format!("打开或操作失败：{clean}"), true)
                } else {
                    Task::none()
                }
            }
        }
    }

    fn pick_medical_folder(&self, append: bool) -> Task<Message> {
        let title = if append {
            "追加 DICOM 病例目录（与当前病例并排对比）"
        } else {
            "选择 DICOM 病例目录"
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || pick_local_folder_dialog_with_title(title))
                    .await
                    .ok()
                    .flatten()
            },
            move |path| Message::Medical(MedicalMessage::PickedPathWithMode { path, append }),
        )
    }

    fn pick_medical_file(&self, append: bool) -> Task<Message> {
        let title = if append {
            "追加 DICOM / ZIP 影像文件（与当前病例并排对比）"
        } else {
            "选择 DICOM / ZIP 影像文件"
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    pick_local_file_dialog_with_filter(
                        title,
                        "DICOM / ZIP Files",
                        &["dcm", "dicom", "ima", "zip"],
                    )
                    .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
                })
                .await
                .ok()
                .flatten()
            },
            move |path| Message::Medical(MedicalMessage::PickedPathWithMode { path, append }),
        )
    }

    fn open_picked_medical_path(&mut self, opt: Option<String>, append: bool) -> Task<Message> {
        let Some(p) = opt else {
            return Task::none();
        };
        let cleaned = sanitize_user_input_path(&p);
        if cleaned.is_empty() {
            return Task::none();
        }
        self.state.medical_studio.path_input = cleaned.clone();
        self.state.medical_studio.pending_points.clear();
        self.state.medical_studio.error = None;
        self.state.medical_studio.status = Some(if append {
            format!("正在追加载入病例：{cleaned} …")
        } else {
            format!("正在解析并载入：{cleaned} …")
        });
        self.run_medical_action(json!({
            "action": "open_study",
            "path": cleaned,
            "append": append
        }))
    }

    fn fetch_medical_viewport_rgba(
        &self,
        idx: usize,
        width: u32,
        height: u32,
        draft: bool,
    ) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client
                        .medical_viewport_rgba(idx, width, height, draft)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |res| match res {
                Ok((w, h, rev, bytes)) => {
                    Message::Medical(MedicalMessage::ViewportRgbaLoaded(idx, rev, Ok((w, h, bytes))))
                }
                Err(e) => Message::Medical(MedicalMessage::ViewportRgbaLoaded(idx, 0, Err(e))),
            },
        )
    }

    /// Coalesce high-frequency mouse wheel / drag deltas so 60-120Hz input stays locked to cursor with zero lag buildup.
    fn queue_or_launch_interactive(&mut self, op: MedicalInteractiveOp) -> Task<Message> {
        if self.state.medical_studio.interactive_in_flight {
            match (&mut self.state.medical_studio.pending_interactive, op) {
                (
                    Some(MedicalInteractiveOp::StepSlice { viewport: v0, delta: d0 }),
                    MedicalInteractiveOp::StepSlice { viewport: v1, delta: d1 },
                ) if *v0 == v1 => {
                    *d0 += d1;
                }
                (
                    Some(MedicalInteractiveOp::DragWindow {
                        viewport: v0,
                        delta_width: w0,
                        delta_center: c0,
                    }),
                    MedicalInteractiveOp::DragWindow {
                        viewport: v1,
                        delta_width: w1,
                        delta_center: c1,
                    },
                ) if *v0 == v1 => {
                    *w0 += w1;
                    *c0 += c1;
                }
                (
                    Some(MedicalInteractiveOp::DragPan {
                        viewport: v0,
                        delta_pan_x: x0,
                        delta_pan_y: y0,
                    }),
                    MedicalInteractiveOp::DragPan {
                        viewport: v1,
                        delta_pan_x: x1,
                        delta_pan_y: y1,
                    },
                ) if *v0 == v1 => {
                    *x0 += x1;
                    *y0 += y1;
                }
                (
                    Some(MedicalInteractiveOp::Orbit3d {
                        viewport: v0,
                        delta_yaw: y0,
                        delta_pitch: p0,
                    }),
                    MedicalInteractiveOp::Orbit3d {
                        viewport: v1,
                        delta_yaw: y1,
                        delta_pitch: p1,
                    },
                ) if *v0 == v1 => {
                    *y0 += y1;
                    *p0 += p1;
                }
                (slot, next) => *slot = Some(next),
            }
            return Task::none();
        }
        self.launch_interactive_op(op)
    }

    fn launch_interactive_op(&mut self, op: MedicalInteractiveOp) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let (payload, target_vp, sync_all, draft) = match op {
            MedicalInteractiveOp::StepSlice { viewport, delta } => (
                json!({ "action": "goto_slice", "viewport": viewport, "delta": delta }),
                viewport,
                true,
                false,
            ),
            MedicalInteractiveOp::DragWindow {
                viewport,
                delta_width,
                delta_center,
            } => (
                json!({
                    "action": "set_window",
                    "viewport": viewport,
                    "delta_width": delta_width,
                    "delta_center": delta_center
                }),
                viewport,
                false,
                false,
            ),
            MedicalInteractiveOp::DragPan {
                viewport,
                delta_pan_x,
                delta_pan_y,
            } => {
                let is_3d = self
                    .state
                    .medical_studio
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.viewports.get(viewport))
                    .is_some_and(|v| v.view_mode == "volume3d");
                (
                    json!({
                        "action": "set_transform",
                        "viewport": viewport,
                        "delta_pan_x": delta_pan_x,
                        "delta_pan_y": delta_pan_y
                    }),
                    viewport,
                    false,
                    is_3d,
                )
            }
            MedicalInteractiveOp::Orbit3d {
                viewport,
                delta_yaw,
                delta_pitch,
            } => (
                json!({
                    "action": "set_3d",
                    "viewport": viewport,
                    "delta_yaw": delta_yaw,
                    "delta_pitch": delta_pitch
                }),
                viewport,
                false,
                true,
            ),
        };
        self.state.medical_studio.interactive_in_flight = true;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let snap = client
                        .medical_action_snapshot(&payload)
                        .map_err(|e| e.to_string())?;
                    let visible = snap.visible_viewport_count();
                    let indices: Vec<usize> = if sync_all && snap.sync_scroll {
                        (0..visible)
                            .filter(|&i| {
                                snap.viewports
                                    .get(i)
                                    .is_some_and(|v| v.series_id.is_some() && v.view_mode != "volume3d")
                            })
                            .collect()
                    } else if target_vp < visible
                        && snap
                            .viewports
                            .get(target_vp)
                            .is_some_and(|v| v.series_id.is_some())
                    {
                        vec![target_vp]
                    } else {
                        Vec::new()
                    };
                    let mut frames = Vec::with_capacity(indices.len());
                    for idx in indices {
                        let (w, h, rev, rgba) = client
                            .medical_viewport_rgba(idx, 512, 512, draft)
                            .map_err(|e| e.to_string())?;
                        frames.push((idx, w, h, rev, rgba));
                    }
                    Ok((snap, frames))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |result| Message::Medical(MedicalMessage::InteractiveFrameDone { result, draft }),
        )
    }

    fn run_medical_action(&mut self, payload: Value) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            let msg = "本地内核尚未连接完成，请稍候 1~2 秒后再点击打开".to_string();
            self.state.medical_studio.loading = false;
            self.state.medical_studio.status = None;
            self.state.medical_studio.error = Some(msg.clone());
            return self.notify_toast(msg, true);
        };
        self.state.medical_studio.loading = true;
        self.state.medical_studio.error = None;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || -> Result<MedicalSnapshot, String> {
                    client
                        .medical_action_snapshot(&payload)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            |res| Message::Medical(MedicalMessage::ActionLoaded(res)),
        )
    }

    fn fetch_medical_tags(&self) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let Some(snap) = self.state.medical_studio.snapshot.as_ref() else {
            return Task::none();
        };
        let Some(vp) = snap.viewports.get(snap.active_viewport) else {
            return Task::none();
        };
        let Some(series_id) = vp.series_id.clone() else {
            return Task::none();
        };
        let slice = vp.slice_index;
        let filter = self.state.medical_studio.tag_filter.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client
                        .medical_tags(&series_id, slice, Some(filter.as_str()))
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            |res| Message::Medical(MedicalMessage::TagsLoaded(res)),
        )
    }
}

fn map_norm_to_image_px(
    norm_x: f64,
    norm_y: f64,
    vp: &qa_iced_kernel::MedicalViewportState,
) -> (f64, f64) {
    let cw = vp.cols.max(1) as f64;
    let ch = vp.rows.max(1) as f64;
    let zoom = vp.zoom.clamp(0.25, 16.0);
    let max_dim = cw.max(ch);
    let rx = (norm_x - 0.5 - vp.pan_x) * (max_dim / (cw * zoom));
    let ry = (norm_y - 0.5 - vp.pan_y) * (max_dim / (ch * zoom));
    let rot = ((vp.rotate_deg % 360) + 360) % 360;
    let (mut nx, mut ny) = match rot {
        90 => (ry, -rx),
        180 => (-rx, -ry),
        270 => (-ry, rx),
        _ => (rx, ry),
    };
    if vp.flip_h {
        nx = -nx;
    }
    if vp.flip_v {
        ny = -ny;
    }
    (
        ((nx + 0.5) * cw).clamp(0.0, cw - 1.0),
        ((ny + 0.5) * ch).clamp(0.0, ch - 1.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medical_3d_drag_rejects_stale_frames_and_coalesces_orbit_deltas() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);

        // 1. Newer frame rev=10 arrives
        let _ = app.update(Message::Medical(MedicalMessage::ViewportRgbaLoaded(
            0,
            10,
            Ok((2, 2, vec![255; 16])),
        )));
        assert_eq!(app.state.medical_studio.viewport_revs[0], 10);

        // 2. Older stale frame rev=8 (e.g. slow HQ render from SelectViewport) MUST NOT overwrite rev=10
        let _ = app.update(Message::Medical(MedicalMessage::ViewportRgbaLoaded(
            0,
            8,
            Ok((2, 2, vec![0; 16])),
        )));
        assert_eq!(
            app.state.medical_studio.viewport_revs[0], 10,
            "stale frame must never roll back a newer 3D orbit frame"
        );

        // 3. High-frequency horizontal/vertical drag deltas coalesce cleanly while a frame is in flight
        app.state.medical_studio.interactive_in_flight = true;
        let _ = app.update(Message::Medical(MedicalMessage::ViewportOrbit3d {
            viewport: 0,
            delta_yaw: -12.5,
            delta_pitch: 4.0,
        }));
        let _ = app.update(Message::Medical(MedicalMessage::ViewportOrbit3d {
            viewport: 0,
            delta_yaw: -7.5,
            delta_pitch: 2.0,
        }));
        match app.state.medical_studio.pending_interactive {
            Some(MedicalInteractiveOp::Orbit3d {
                viewport,
                delta_yaw,
                delta_pitch,
            }) => {
                assert_eq!(viewport, 0);
                assert!((delta_yaw - (-20.0)).abs() < 1e-6);
                assert!((delta_pitch - 6.0).abs() < 1e-6);
            }
            other => panic!("expected coalesced Orbit3d op, got {other:?}"),
        }
    }
}

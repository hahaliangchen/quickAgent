//! Elm update controller for the standalone Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`).

mod assets;
mod capture;
mod offline;
mod p1_handlers;
mod project;
mod sequence;
use quickagent_bridge::studio3d::{
    ASSET_LIBRARY, CAPTURE, RENDER_OFFLINE, RENDER_SEQUENCE, Reply, SIMULATE_PHYSICS,
};
use std::path::Path;

use iced::Task;
use qa_3d_core::{
    Edit, Transform3D, default_cube_scene, export_scene_glb, export_scene_obj_mtl,
    import_glb_scene_assets, import_obj_meshes,
};
use qa_3d_renderer::{ExportRenderOptions, Offscreen3DRenderer, render_scene_offscreen_rgba};

use crate::QuickAgentApp;
use crate::kernel::{pick_local_file_dialog_with_filter, strip_verbatim_prefix};
use crate::state::{ActiveDock, Message, Studio3DMessage, ViewportTool};

const OFFSCREEN_W: u32 = 960;
const OFFSCREEN_H: u32 = 540;

/// Pick a non-clobbering desktop export path (`{stem}.{ext}`, then `{stem}-2.{ext}`, …)
/// while also ensuring any companion file (`.mtl` or `.exr`) will not be silently overwritten.
fn unique_export_path(
    dir: &Path,
    stem: &str,
    ext: &str,
    companion_ext: Option<&str>,
) -> std::path::PathBuf {
    let fits = |candidate: &Path| {
        !candidate.exists()
            && companion_ext.is_none_or(|cext| !candidate.with_extension(cext).exists())
    };
    let base = dir.join(format!("{stem}.{ext}"));
    if fits(&base) {
        return base;
    }
    for idx in 2..=9999 {
        let candidate = dir.join(format!("{stem}-{idx}.{ext}"));
        if fits(&candidate) {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}.{ext}", uuid::Uuid::new_v4()))
}

impl QuickAgentApp {
    fn execute_desktop_mesh_export(
        &mut self,
        format: crate::state::ExportMeshFormat,
        confirm_bake: bool,
    ) -> Task<Message> {
        let dir = self.state.effective_download_dir();
        let _ = std::fs::create_dir_all(&dir);
        match format {
            crate::state::ExportMeshFormat::Glb => {
                let fallback = if self.state.studio3d.active_preset == "default_cube" {
                    "quickagent-cube"
                } else {
                    "quickagent-workstation-3d"
                };
                let slug = self.studio3d_export_stem(fallback);
                let out = unique_export_path(&dir, &slug, "glb", None);
                match self
                    .state
                    .studio3d
                    .export_scene_checked(confirm_bake)
                    .and_then(|(s, _)| export_scene_glb(&s, &out))
                {
                    Ok(saved) => {
                        let msg = if confirm_bake {
                            format!("已确认烘焙并导出 GLB 模型：{saved}")
                        } else {
                            format!("已导出 GLB 模型：{saved}")
                        };
                        self.state.studio3d.notice = Some(msg.clone());
                        self.state.studio3d.error = None;
                        self.notify_toast_with_dir(msg, dir)
                    }
                    Err(err) => {
                        let msg = format!("导出 GLB 失败：{err:#}");
                        self.state.studio3d.error = Some(msg.clone());
                        self.notify_toast(msg, true)
                    }
                }
            }
            crate::state::ExportMeshFormat::Obj => {
                let slug = self.studio3d_export_stem("quickagent-scene-3d");
                let out = unique_export_path(&dir, &slug, "obj", Some("mtl"));
                match self
                    .state
                    .studio3d
                    .export_scene_checked(confirm_bake)
                    .and_then(|(s, _)| export_scene_obj_mtl(&s, &out))
                {
                    Ok((obj_p, _)) => {
                        let msg = if confirm_bake {
                            format!("已确认烘焙并导出 OBJ/MTL：{obj_p}")
                        } else {
                            format!("已导出 OBJ/MTL：{obj_p}")
                        };
                        self.state.studio3d.notice = Some(msg.clone());
                        self.state.studio3d.error = None;
                        self.notify_toast_with_dir(msg, dir)
                    }
                    Err(err) => {
                        let msg = format!("导出 OBJ 失败：{err:#}");
                        self.state.studio3d.error = Some(msg.clone());
                        self.notify_toast(msg, true)
                    }
                }
            }
        }
    }

    fn studio3d_export_stem(&self, fallback: &str) -> String {
        self.state
            .studio3d
            .project
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map(|s| {
                s.trim()
                    .chars()
                    .map(|c| {
                        if matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
                            || c.is_control()
                        {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.to_owned())
    }

    pub(super) fn refresh_studio3d_offscreen_if_needed(&mut self) {
        if !self.state.graphics.software() {
            return;
        }
        let sig = self.state.studio3d.visual_signature();
        if self.state.studio3d.offscreen_frame.is_some() && self.state.studio3d.offscreen_sig == sig
        {
            return;
        }
        match render_scene_offscreen_rgba(&self.state.studio3d.viewport_scene(), OFFSCREEN_W, OFFSCREEN_H) {
            Ok(rgba) => {
                self.state.studio3d.offscreen_frame = Some(iced::widget::image::Handle::from_rgba(
                    OFFSCREEN_W,
                    OFFSCREEN_H,
                    rgba,
                ));
                self.state.studio3d.offscreen_sig = sig;
                if self
                    .state
                    .studio3d
                    .error
                    .as_deref()
                    .is_some_and(|e| e.starts_with("WGPU 离屏渲染失败："))
                {
                    self.state.studio3d.error = None;
                }
            }
            Err(err) => {
                self.state.studio3d.error = Some(format!("WGPU 离屏渲染失败：{err:#}"));
            }
        }
    }

    pub(super) fn update_studio3d(&mut self, msg: Studio3DMessage) -> Task<Message> {
        let mut task = Task::none();
        if !matches!(
            msg,
            Studio3DMessage::ToggleTopMenu(_)
                | Studio3DMessage::TimelineTick
                | Studio3DMessage::TimelineFrame(_)
                | Studio3DMessage::ActionPoll(_)
                | Studio3DMessage::ViewportAspect(_)
                | Studio3DMessage::RefreshOffscreen
        ) {
            self.state.studio3d.open_menu = None;
        }
        match msg {
            Studio3DMessage::Project(action) => return self.handle_project(action),
            Studio3DMessage::Enter => {
                self.state.active_dock = ActiveDock::Studio3D;
                self.state.last_office_dock = Some(ActiveDock::Studio3D);
                self.state.studio_home_slot = None;
                self.state.studio3d.error = None;
            }
            Studio3DMessage::BackToHub => {
                self.state.active_dock = ActiveDock::Office;
                self.state.studio_home_slot = None;
                return Task::none();
            }
            Studio3DMessage::LoadPreset(key) => {
                self.state.studio3d.bump_document_generation();
                let previous_revision = self.state.studio3d.scene.revision;
                self.state.studio3d.push_undo();
                if key == "default_cube" {
                    self.state.studio3d.scene = default_cube_scene();
                    self.state.studio3d.active_preset = "default_cube".into();
                    self.state.studio3d.notice = Some("已载入默认立方体场景".into());
                } else {
                    self.state.studio3d.scene = crate::state::Studio3DState::workstation();
                    self.state.studio3d.active_preset = "workstation".into();
                    self.state.studio3d.notice = Some("已载入「工位实验室 · 原木日光」基准场景".into());
                }
                self.state.studio3d.scene.revision = previous_revision.wrapping_add(1);
                self.state.studio3d.collapsed.clear();
                self.state.studio3d.initial_camera = None;
                self.state.studio3d.error = None;
            }
            Studio3DMessage::ExtendSelection(extend) => {
                self.state.studio3d.extend_selection = extend;
                return Task::none();
            }
            Studio3DMessage::SetGizmo(channel) => {
                let st = &mut self.state.studio3d;
                st.gizmo = channel;
                st.scene.show_gizmo = true;
                st.painting_stroke = false;
                st.last_paint_hit = None;
                if matches!(st.tool, ViewportTool::BoxSelect | ViewportTool::TexturePaint) {
                    st.tool = ViewportTool::Orbit;
                }
            }
            Studio3DMessage::CurvePoint(i)=>{
                self.state.studio3d.curve_point=i;
                self.state.studio3d.modifier_input=None;
                return Task::none();
            }
            Studio3DMessage::ProfilePoint(i)=>{
                self.state.studio3d.profile_point=i;
                self.state.studio3d.modifier_input=None;
                return Task::none();
            }
            Studio3DMessage::CutPercent(value) => {
                self.state.studio3d.cut_percent = value;
                return Task::none();
            }
            Studio3DMessage::MeshStep(value) => {
                self.state.studio3d.mesh_step = value;
                return Task::none();
            }
            Studio3DMessage::PreviewDrag(revision, command) => {
                let st = &mut self.state.studio3d;
                if let Err(error) = st.preview_transform(revision, command) {
                    st.preview.clear();
                    st.mesh_drag = None;
                    st.error = Some(error.to_string());
                }
            }
            Studio3DMessage::FinishDrag(revision, command) => {
                let st = &mut self.state.studio3d;
                st.preview.clear();
                st.mesh_drag = None;
                st.extend_selection = false;
                if let Some(command) = command.filter(|_| st.edit_revision == revision) {
                    if let Err(error) = st.edit(&[command]) {
                        st.error = Some(format!("{error:#}"));
                    } else {
                        st.error = None;
                        st.notice = None;
                    }
                }
            }
            Studio3DMessage::ModifierInput(input) => {
                self.state.studio3d.modifier_input = input;
                self.state.studio3d.error = None;
                return Task::none();
            }
            Studio3DMessage::InvalidModifierInput => {
                self.state.studio3d.error = Some("请检查修改器数值，数量、分段和级别必须是正整数".into());
                return Task::none();
            }
            Studio3DMessage::NumberChanged(channel, axis, value) => {
                let st = &mut self.state.studio3d;
                st.numeric = Some((channel, axis, value));
                st.error = None;
                return Task::none();
            }
            Studio3DMessage::NumberSubmit(channel, axis) => {
                let st = &mut self.state.studio3d;
                if let Err(error) = st.commit_number(channel, axis) {
                    st.error = Some(format!("{error:#}"));
                    return Task::none();
                }
                st.error = None;
            }
            Studio3DMessage::SetTool(tool) => {
                self.state.studio3d.tool = tool;
                if tool == ViewportTool::TexturePaint {
                    self.state.studio3d.inspector_tab = crate::state::Studio3DInspectorTab::Material;
                } else {
                    self.state.studio3d.painting_stroke = false;
                    self.state.studio3d.last_paint_hit = None;
                }
            }
            Studio3DMessage::SetPreviewQuality(quality) => {
                self.state.studio3d.preview_quality = quality;
            }
            Studio3DMessage::OrbitDelta { dx, dy } => {
                self.state.studio3d.navigation_camera().orbit(dx, dy);
            }
            Studio3DMessage::PanDelta { dx, dy, height } => {
                self.state.studio3d.navigation_camera().pan_viewport(dx, dy, height);
            }
            Studio3DMessage::FlyCamera { forward, right, up } => {
                self.state.studio3d.navigation_camera().fly(forward, right, up);
            }
            Studio3DMessage::ZoomAt { lines, norm_x, norm_y, aspect } => {
                self.state.studio3d.navigation_camera().zoom_at(lines, norm_x, norm_y, aspect);
            }
            Studio3DMessage::FocusSelected(aspect) => {
                let st = &mut self.state.studio3d;
                let eval_bounds = st.evaluated_interactive_scene().selection_bounds();
                if let Some(bounds) = eval_bounds {
                    st.navigation_camera().frame_bounds(bounds, aspect);
                } else {
                    st.notice = Some("请先选中一个可见物体".into());
                }
            }
            Studio3DMessage::InitialView => {
                let st = &mut self.state.studio3d;
                if let Some(camera) = st.initial_camera {
                    st.scene.camera = camera;
                }
            }
            Studio3DMessage::PickAt { norm_x, norm_y, aspect } => {
                let hit = self
                    .state
                    .studio3d
                    .evaluated_interactive_scene()
                    .pick_node(norm_x, norm_y, aspect);
                let select = match (hit, self.state.studio3d.extend_selection) {
                    (Some(id), true) => Edit::ToggleSelect { id },
                    (Some(id), false) => Edit::Select { id },
                    (None, true) => return Task::none(),
                    (None, false) => Edit::Deselect {},
                };
                return self.update_studio3d(Studio3DMessage::Edit(select));
            }
            Studio3DMessage::SetShading(mode) => {
                self.state.studio3d.scene.shading = mode;
                self.state.studio3d.notice = Some(format!("着色模式：{}", mode.label()));
            }
            Studio3DMessage::ToggleGrid => {
                self.state.studio3d.scene.show_grid = !self.state.studio3d.scene.show_grid;
            }
            Studio3DMessage::ToggleGizmo => {
                self.state.studio3d.scene.show_gizmo = !self.state.studio3d.scene.show_gizmo;
            }
            Studio3DMessage::ToggleProjection => {
                let cam = self.state.studio3d.navigation_camera();
                cam.orthographic = !cam.orthographic;
            }
            Studio3DMessage::CameraPreset(preset) => {
                let is_cube = self.state.studio3d.active_preset == "default_cube";
                let cam = self.state.studio3d.navigation_camera();
                match preset.as_str() {
                    "top" => cam.set_standard_view(qa_3d_core::StandardView::Top, Some(true)),
                    "bottom" => cam.set_standard_view(qa_3d_core::StandardView::Bottom, Some(true)),
                    "front" => cam.set_standard_view(qa_3d_core::StandardView::Front, Some(true)),
                    "back" => cam.set_standard_view(qa_3d_core::StandardView::Back, Some(true)),
                    "right" => cam.set_standard_view(qa_3d_core::StandardView::Right, Some(true)),
                    "left" => cam.set_standard_view(qa_3d_core::StandardView::Left, Some(true)),
                    _ => {
                        cam.orthographic = false;
                        cam.fov_y_deg = if is_cube { 38.0 } else { 36.0 };
                        if is_cube {
                            cam.target = [0.0, 0.35, 0.0];
                            cam.yaw_deg = -38.0;
                            cam.pitch_deg = 24.0;
                            cam.distance = 3.2;
                        } else {
                            cam.target = [0.04, 0.66, -0.06];
                            cam.yaw_deg = 21.0;
                            cam.pitch_deg = 19.0;
                            cam.distance = 4.05;
                        }
                    }
                }
            }
            Studio3DMessage::ToggleBranch(id) => {
                let branches = &mut self.state.studio3d.collapsed;
                if !branches.remove(&id) { branches.insert(id); }
                return Task::none();
            }
            Studio3DMessage::RenameDraft(name) => {
                self.state.studio3d.rename_draft = Some(name);
                return Task::none();
            }
            Studio3DMessage::ToggleOutliner => {
                self.state.studio3d.show_outliner = !self.state.studio3d.show_outliner;
            }
            Studio3DMessage::ToggleInspector => {
                self.state.studio3d.show_inspector = !self.state.studio3d.show_inspector;
            }
            Studio3DMessage::PreviewRepair(op) => {
                let st = &mut self.state.studio3d;
                match st
                    .scene
                    .selected_node()
                    .filter(|n| !n.is_group)
                    .ok_or_else(|| anyhow::anyhow!("请先选中一个网格对象"))
                    .and_then(|n| Ok((n.id, qa_3d_core::preview_repair(n, op)?)))
                {
                    Ok((id, preview)) => {
                        st.notice = Some(format!("修复预览：{}", preview.summary));
                        st.repair_preview = Some((id, preview));
                        st.error = None;
                    }
                    Err(err) => {
                        st.repair_preview = None;
                        st.error = Some(format!("{err:#}"));
                    }
                }
                return Task::none();
            }
            Studio3DMessage::CancelGeometry=>{
                let st=&mut self.state.studio3d;
                if let Some(flag)=st.geometry_cancel.take(){
                    flag.store(true, std::sync::atomic::Ordering::Release);
                }
                st.geometry_token=st.geometry_token.wrapping_add(1);
                st.geometry_pending=false;
                st.notice=Some("已取消几何更新".into());
                return Task::none();
            }
            Studio3DMessage::GeometryReady{token,revision,result}=>{
                let st=&mut self.state.studio3d;
                if st.geometry_token!=token || !st.geometry_pending{return Task::none();}
                st.geometry_pending=false;
                st.geometry_cancel=None;
                st.notice=None;
                match std::sync::Arc::unwrap_or_clone(result).and_then(|s|st.publish_geometry(revision,s).map_err(|e|e.to_string())){
                    Ok(())=>st.error=None,
                    Err(e)=>{st.error=Some(e);return Task::none();}
                }
            }
            Studio3DMessage::Edit(command) => {
                let st = &mut self.state.studio3d;
                if st.background_edit(&command){
                    if st.geometry_pending{
                        st.error=Some("请等待几何更新完成，或先取消".into());return Task::none();
                    }
                    st.geometry_token=st.geometry_token.wrapping_add(1);
                    let token=st.geometry_token;
                    st.geometry_pending=true;
                    let cancel=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    st.geometry_cancel=Some(cancel.clone());
                    let revision=st.edit_revision;
                    let mut draft=st.scene.clone();
                    let workstation=st.active_preset=="workstation";
                    st.notice=Some("正在后台计算几何…".into());
                    st.error=None;
                    return Task::perform(async move {
                        tokio::task::spawn_blocking(move ||{
                            qa_3d_core::with_cancel_flag(cancel, || {
                                command.apply_to_draft(&mut draft,workstation).map(|_|draft).map_err(|e|format!("{e:#}"))
                            })
                        }).await.map_err(|e|e.to_string()).and_then(|r|r)
                    },move |result|Message::Studio3D(Studio3DMessage::GeometryReady{token,revision,result:std::sync::Arc::new(result)}));
                }
                if let Err(error) = st.edit(std::slice::from_ref(&command)) {
                    st.error = Some(format!("{error:#}"));
                    return Task::none();
                }
                st.error = None;
                st.notice = match command {
                    Edit::ApplyModifiers {} => Some("已应用修改器，可通过撤销恢复参数".into()),
                    Edit::Group {} => Some("已成组，选中组合可整体变换".into()),
                    Edit::Ungroup {} => Some("已解组，子对象保留世界位置".into()),
                    Edit::SetParent { .. } => Some("已设父级，选中父级可整体变换".into()),
                    Edit::ClearParent {} => Some("已移至场景根层级".into()),
                    Edit::Undo {} => Some("已撤销上一步操作".into()),
                    Edit::Redo {} => Some("已重做操作".into()),
                    Edit::Delete {} => Some("已删除选中对象（可撤销）".into()),
                    Edit::Select { .. }
                    | Edit::SelectByName { .. }
                    | Edit::Add { .. }
                    | Edit::AddLathe { .. }
                    | Edit::Duplicate {} => {
                        st.scene.selected_node().map(|n| format!("已选中「{}」", n.name))
                    }
                    Edit::NewScene { .. } => {
                        st.active_preset = "custom".into();
                        Some("已新建空白场景".into())
                    }
                    _ => None,
                };
            }
            Studio3DMessage::Agent(request) => {
                if let Some((task, name, args, reply)) = request.claim_project() {
                    return self.project_request(task, name, args, reply);
                }
                let mut changed = false;
                let direct = request.is_direct();
                request.respond(|task, name, args| {
                    let active = self.state.active_task_id.as_deref() == Some(task);
                    let side = self.state.code_chat.open && self.state.code_chat.task_id.as_deref() == Some(task);
                    anyhow::ensure!(direct || active || side, "3D request is not from the current desktop conversation");
                    let st = &mut self.state.studio3d;
                    if name == CAPTURE {
                        let snapshot = capture::Snapshot::new(st, args)?;
                        return Ok(Reply::Capture(Box::new(move |cancel| {
                            snapshot.render_with_cancel(Some(cancel.as_ref()))
                        })));
                    }
                    if name == RENDER_OFFLINE {
                        let job = offline::OfflineJob::new(st, args)?;
                        return Ok(Reply::Capture(Box::new(move |cancel| {
                            job.render_with_cancel(Some(cancel.as_ref()))
                        })));
                    }
                    if name == ASSET_LIBRARY {
                        let revision = st.edit_revision;
                        let result = assets::handle_asset_library(st, args)?;
                        changed = revision != st.edit_revision;
                        return Ok(Reply::Data(result));
                    }
                    if name == RENDER_SEQUENCE {
                        let job = sequence::SequenceJob::new(st, args)?;
                        return Ok(Reply::Capture(Box::new(move |cancel| {
                            job.render_with_cancel(Some(cancel.as_ref()))
                        })));
                    }
                    if name == SIMULATE_PHYSICS {
                        let result = sequence::handle_simulate_physics(st, args)?;
                        return Ok(Reply::Data(result));
                    }
                    let revision = st.edit_revision;
                    let result = st.agent_tool(name, args)?;
                    changed = revision != st.edit_revision;
                    Ok(Reply::Data(result))
                });
                if !changed {
                    return Task::none();
                }
                self.state.active_dock = ActiveDock::Studio3D;
                self.state.last_office_dock = Some(ActiveDock::Studio3D);
                self.state.studio_home_slot = None;
            }
            Studio3DMessage::PickEnvironment => {
                let state = &mut self.state.studio3d;
                state.env_request = state.env_request.wrapping_add(1);
                let request = state.env_request;
                let doc_gen = state.document_generation;
                state.error = None;
                state.notice = Some("选择 2:1 HDR / EXR 全景图，后台预计算环境光…".into());
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(|| {
                            pick_local_file_dialog_with_filter("载入环境全景图", "HDRI", &["hdr", "exr"])
                                .map(|path| qa_3d_core::Environment::load(Path::new(&path)).map(std::sync::Arc::new))
                                .transpose()
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|v| v.map_err(|e| format!("{e:#}")))
                    },
                    move |result| {
                        Message::Studio3D(Studio3DMessage::EnvironmentLoaded {
                            request,
                            doc_gen,
                            result,
                        })
                    },
                );
            }
            Studio3DMessage::EnvironmentLoaded {
                request,
                doc_gen,
                result,
            } => {
                let state = &mut self.state.studio3d;
                if request != state.env_request || doc_gen != state.document_generation {
                    return Task::none();
                }
                state.notice = None;
                match result {
                    Ok(Some(env)) => {
                        state.push_undo();
                        state.notice = Some(format!("已载入环境光：{}", env.name));
                        state.scene.environment = Some(env);
                        state.scene.environment_yaw = 0.0;
                        state.error = None;
                    }
                    Ok(None) => return Task::none(),
                    Err(e) => {
                        state.error = Some(format!("环境图加载失败：{e}"));
                        return Task::none();
                    }
                }
            }
            Studio3DMessage::ClearEnvironment => {
                let state = &mut self.state.studio3d;
                state.env_request = state.env_request.wrapping_add(1);
                state.push_undo();
                state.scene.environment = None;
                state.scene.environment_yaw = 0.0;
                state.notice = Some("已恢复默认环境光".into());
            }
            Studio3DMessage::PickImageTexture => {
                let state = &mut self.state.studio3d;
                state.image_texture_request = state.image_texture_request.wrapping_add(1);
                let request = state.image_texture_request;
                let doc_gen = state.document_generation;
                let target_node_id = state.scene.selected_id;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(|| {
                            pick_local_file_dialog_with_filter(
                                "选择自定义贴图 / 壁纸 (.png / .jpg / .webp)",
                                "Image Textures",
                                &["png", "jpg", "jpeg", "webp"],
                            )
                            .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
                        })
                        .await
                        .ok()
                        .flatten()
                    },
                    move |path| {
                        Message::Studio3D(Studio3DMessage::ImageTexturePicked {
                            request,
                            doc_gen,
                            target_node_id,
                            path,
                        })
                    },
                );
            }
            Studio3DMessage::ImageTexturePicked {
                request,
                doc_gen,
                target_node_id,
                path,
            } => {
                let st = &self.state.studio3d;
                if request != st.image_texture_request
                    || doc_gen != st.document_generation
                    || target_node_id != st.scene.selected_id
                {
                    return Task::none();
                }
                if let Some(raw_path) = path {
                    let clean = strip_verbatim_prefix(raw_path.trim());
                    return self.update_studio3d(Studio3DMessage::Edit(Edit::SetImageTexture {
                        path: clean,
                    }));
                }
                return Task::none();
            }
            Studio3DMessage::ImportAssetPick => {
                let state = &mut self.state.studio3d;
                state.import_asset_request = state.import_asset_request.wrapping_add(1);
                let request = state.import_asset_request;
                let doc_gen = state.document_generation;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(|| {
                            pick_local_file_dialog_with_filter(
                                "导入 3D 模型资产 (.glb / .obj)",
                                "3D Assets",
                                &["glb", "obj"],
                            )
                            .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
                        })
                        .await
                        .ok()
                        .flatten()
                    },
                    move |path| {
                        Message::Studio3D(Studio3DMessage::ImportAssetPath {
                            request,
                            doc_gen,
                            path,
                        })
                    },
                );
            }
            Studio3DMessage::ImportAssetPath {
                request,
                doc_gen,
                path: opt,
            } => {
                if request != self.state.studio3d.import_asset_request
                    || doc_gen != self.state.studio3d.document_generation
                {
                    return Task::none();
                }
                if let Some(raw_path) = opt {
                    let clean = strip_verbatim_prefix(raw_path.trim());
                    let path = Path::new(&clean);
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let imported = if ext == "glb" {
                        // Import into a draft first so a failing GLB NEVER calls `push_undo()`
                        // and NEVER wipes the existing redo stack.
                        let mut draft = self.state.studio3d.scene.clone();
                        let fps = draft.timeline.fps as f32;
                        match qa_3d_core::import_glb_into_scene(path, &mut draft, fps) {
                            Ok(report) => {
                                self.state.studio3d.push_undo();
                                self.state.studio3d.scene = draft;
                                self.state.studio3d.scene.bump_revision();
                                Ok((
                                    report.imported_ids,
                                    report.textures_loaded,
                                    report.animation_keyframes,
                                    report.bounds,
                                ))
                            }
                            Err(e) => Err(e),
                        }
                    } else if ext == "obj" {
                        import_obj_meshes(path).map(|items| {
                            self.state.studio3d.push_undo();
                            let mut ids = Vec::with_capacity(items.len());
                            let mut bounds = qa_3d_core::Aabb3::empty();
                            for (name, mesh, mat) in items {
                                bounds.merge(&mesh.aabb);
                                let id = self.state.studio3d.scene.add_node(
                                    name,
                                    "导入资产",
                                    Transform3D::default(),
                                    mat,
                                    mesh,
                                );
                                ids.push(id);
                            }
                            (ids, 0, 0, bounds)
                        })
                    } else {
                        Err(anyhow::anyhow!("暂仅支持 .glb 与 .obj 格式（收到 .{ext}）"))
                    };
                    match imported {
                        Ok((ids, tex_count, anim_kfs, imported_bounds)) => {
                            let count = ids.len();
                            if anim_kfs > 0 {
                                self.state.studio3d.timeline_expanded = true;
                            }
                            self.state.studio3d.scene.select_one(ids.last().copied());
                            if imported_bounds.is_valid() {
                                let aspect = self.state.studio3d.viewport_aspect;
                                self.state.studio3d.navigation_camera().frame_bounds(imported_bounds, aspect);
                            }
                            self.state.studio3d.current_file_path = Some(clean.replace('\\', "/"));
                            let msg = if anim_kfs > 0 {
                                format!("成功导入 {count} 个 3D 网格（{tex_count} 张贴图，{anim_kfs} 个动画关键帧）")
                            } else if tex_count > 0 {
                                format!("成功导入 {count} 个 3D 网格（含 {tex_count} 张 PBR 纹理）")
                            } else {
                                format!("成功导入 {count} 个 3D 网格资产")
                            };
                            self.state.studio3d.notice = Some(msg.clone());
                            self.state.studio3d.error = None;
                            task = self.notify_toast(msg, false);
                        }
                        Err(err) => {
                            let msg = format!("导入 3D 模型失败：{err:#}");
                            self.state.studio3d.error = Some(msg.clone());
                            task = self.notify_toast(msg, true);
                        }
                    }
                }
            }
            Studio3DMessage::ExportGlb => {
                let warnings = self.state.studio3d.scene.export_node_warnings();
                if !warnings.is_empty() {
                    self.state.studio3d.pending_export_bake =
                        Some((crate::state::ExportMeshFormat::Glb, warnings.clone()));
                    self.state.studio3d.notice = Some(format!(
                        "检测到 {} 项程序化节点/共享实例，请在顶部确认栏点击「确认烘焙并导出」",
                        warnings.len()
                    ));
                    self.state.studio3d.error = None;
                    return Task::none();
                }
                task = self.execute_desktop_mesh_export(crate::state::ExportMeshFormat::Glb, false);
            }
            Studio3DMessage::ExportObj => {
                let warnings = self.state.studio3d.scene.export_node_warnings();
                if !warnings.is_empty() {
                    self.state.studio3d.pending_export_bake =
                        Some((crate::state::ExportMeshFormat::Obj, warnings.clone()));
                    self.state.studio3d.notice = Some(format!(
                        "检测到 {} 项程序化节点/共享实例，请在顶部确认栏点击「确认烘焙并导出」",
                        warnings.len()
                    ));
                    self.state.studio3d.error = None;
                    return Task::none();
                }
                task = self.execute_desktop_mesh_export(crate::state::ExportMeshFormat::Obj, false);
            }
            Studio3DMessage::ConfirmExportBake => {
                if let Some((fmt, _)) = self.state.studio3d.pending_export_bake.take() {
                    task = self.execute_desktop_mesh_export(fmt, true);
                }
            }
            Studio3DMessage::CancelExportBake => {
                self.state.studio3d.pending_export_bake = None;
                self.state.studio3d.notice = Some("已取消烘焙导出".into());
                return Task::none();
            }
            Studio3DMessage::ViewportAspect(aspect) => {
                self.state.studio3d.viewport_aspect = aspect;
                return Task::none();
            }
            Studio3DMessage::Capture { multi, selection_only } => {
                let dir = self.state.effective_download_dir();
                let st = &mut self.state.studio3d;
                if st.exporting_png { return Task::none(); }
                let mode = if multi { "multiview" } else { "current" };
                let args = serde_json::json!({"mode":mode,"selection_only":selection_only});
                let snapshot = match capture::Snapshot::new(st,args) {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        st.error = Some(error.to_string());
                        return Task::none();
                    }
                };
                st.exporting_png = true;
                st.error = None;
                let label = if multi { "四视图（当前、正面、右侧、顶部）" } else { "视口快照" };
                return Task::perform(async move {
                    tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                        let (_, bytes) = snapshot.render()?;
                        std::fs::create_dir_all(&dir)?;
                        let path = dir.join(format!("studio3d-{mode}-{}.png",uuid::Uuid::new_v4()));
                        std::fs::write(&path, bytes)?;
                        Ok(path)
                    }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|format!("{e:#}")))
                }, move |r| Message::Studio3D(Studio3DMessage::PngFinished(label.into(),r)));
            }
            Studio3DMessage::SetExportResolution(w, h) => {
                self.state.studio3d.export_width = w.clamp(64, 3840);
                self.state.studio3d.export_height = h.clamp(64, 2160);
                return Task::none();
            }
            Studio3DMessage::SetExportSamples(s) => {
                self.state.studio3d.export_samples = s.clamp(1, 64);
                return Task::none();
            }
            Studio3DMessage::SetExportBackground(bg) => {
                self.state.studio3d.export_background = bg;
                return Task::none();
            }
            Studio3DMessage::SetOfflineSamples(s) => {
                self.state.studio3d.offline_samples = s.clamp(1, 256);
                return Task::none();
            }
            Studio3DMessage::ToggleOfflineDenoise => {
                self.state.studio3d.offline_denoise = !self.state.studio3d.offline_denoise;
                return Task::none();
            }
            Studio3DMessage::ToggleOfflineExr => {
                self.state.studio3d.offline_exr = !self.state.studio3d.offline_exr;
                return Task::none();
            }
            Studio3DMessage::SimulatePhysicsPreview(frame) => {
                let st = &mut self.state.studio3d;
                let snap = qa_3d_core::simulate_rigid_bodies(&st.scene, frame, st.scene.timeline.fps);
                st.notice = Some(format!("已预览刚体模拟第 {frame} 帧（种子 {}）", snap.seed));
                st.physics_preview = Some(snap);
            }
            Studio3DMessage::ResetPhysicsPreview => {
                self.state.studio3d.physics_preview = None;
                self.state.studio3d.notice = Some("已复位刚体模拟预览，恢复原始姿态".into());
            }
            Studio3DMessage::CancelOfflineRender => {
                if let Some(flag) = self.state.studio3d.offline_cancel.take() {
                    flag.store(true, std::sync::atomic::Ordering::Release);
                    self.state.studio3d.notice = Some("正在取消离线路径追踪…".into());
                }
                return Task::none();
            }
            Studio3DMessage::RenderOffline => {
                if self.state.studio3d.offline_rendering {
                    return Task::none();
                }
                let export_input = self.state.studio3d.export_render_input();
                let dir = self.state.effective_download_dir();
                let opts = qa_3d_core::PathTraceOptions {
                    width: self.state.studio3d.export_width.clamp(64, 3840),
                    height: self.state.studio3d.export_height.clamp(64, 2160),
                    samples: self.state.studio3d.offline_samples,
                    max_bounces: self.state.studio3d.offline_bounces,
                    seed: 42,
                    denoise: self.state.studio3d.offline_denoise,
                    background: self.state.studio3d.export_background,
                };
                let write_exr = self.state.studio3d.offline_exr;
                let stem = self.studio3d_export_stem("quickagent-3d-pathtrace");
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.state.studio3d.offline_cancel = Some(cancel.clone());
                self.state.studio3d.offline_rendering = true;
                self.state.studio3d.error = None;
                self.state.studio3d.notice = Some(format!(
                    "正在后台离线路径追踪 {}×{} · {} spp{}…",
                    opts.width,
                    opts.height,
                    opts.samples,
                    if opts.denoise { " · 降噪" } else { "" }
                ));
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                            std::fs::create_dir_all(&dir)?;
                            let evaluated = export_input.evaluate()?;
                            let exec = qa_3d_renderer::render_scene_pathtraced_gpu_or_cpu(
                                &evaluated,
                                opts,
                                Some(cancel.as_ref()),
                            )?;
                            let rendered = exec.output;
                            let png_out = unique_export_path(
                                &dir,
                                &format!("{stem}-pathtrace"),
                                "png",
                                write_exr.then_some("exr"),
                            );
                            rendered.write_png(&png_out)?;
                            if write_exr {
                                let exr_out = png_out.with_extension("exr");
                                rendered.write_exr(&exr_out)?;
                            }
                            Ok((
                                png_out,
                                rendered.width,
                                rendered.height,
                                rendered.samples,
                                rendered.total_ms,
                                rendered.denoised,
                                write_exr,
                                exec.engine,
                                exec.device_name,
                            ))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| format!("{e:#}")))
                    },
                    |r| match r {
                        Ok((out, w, h, samples, total_ms, denoised, exr, engine, device)) => {
                            let mode = if engine == "wgpu_compute_pathtracer_v1" {
                                format!("GPU 路径追踪 [{device}]")
                            } else {
                                "CPU 路径追踪".to_string()
                            };
                            let flags = format!(
                                "{}{}",
                                if denoised { " · 降噪" } else { "" },
                                if exr { " · +EXR" } else { "" }
                            );
                            Message::Studio3D(Studio3DMessage::OfflineRenderFinished(
                                format!("{mode} {w}×{h}（{samples} spp{flags} · {total_ms:.0} ms）"),
                                Ok(out),
                            ))
                        }
                        Err(e) => Message::Studio3D(Studio3DMessage::OfflineRenderFinished(
                            "离线路径追踪".into(),
                            Err(e),
                        )),
                    },
                );
            }
            Studio3DMessage::OfflineRenderFinished(label, result) => {
                self.state.studio3d.offline_rendering = false;
                self.state.studio3d.offline_cancel = None;
                return match result {
                    Ok(out) => {
                        let saved = strip_verbatim_prefix(&out.to_string_lossy()).replace('\\', "/");
                        let msg = format!("已完成{label}：{saved}");
                        self.state.studio3d.notice = Some(msg.clone());
                        self.state.studio3d.error = None;
                        self.notify_toast_with_dir(
                            msg,
                            out.parent().unwrap_or(Path::new(".")).to_owned(),
                        )
                    }
                    Err(err) => {
                        let msg = format!("离线路径追踪未完成：{err}");
                        self.state.studio3d.notice = None;
                        self.state.studio3d.error = Some(msg.clone());
                        self.notify_toast(msg, true)
                    }
                };
            }
            Studio3DMessage::CancelExportPng => {
                if let Some(flag) = self.state.studio3d.export_cancel.take() {
                    flag.store(true, std::sync::atomic::Ordering::Release);
                    self.state.studio3d.notice = Some("正在取消 PNG 出图…".into());
                }
                return Task::none();
            }
            Studio3DMessage::ExportPng => {
                if self.state.studio3d.exporting_png {
                    return Task::none();
                }
                let export_input = self.state.studio3d.export_render_input();
                let dir = self.state.effective_download_dir();
                let opts = ExportRenderOptions {
                    width: self.state.studio3d.export_width,
                    height: self.state.studio3d.export_height,
                    samples: self.state.studio3d.export_samples,
                    background: self.state.studio3d.export_background,
                };
                let png_stem = if self.state.studio3d.project.path.is_some() {
                    format!("{}-render", self.studio3d_export_stem("quickagent-3d"))
                } else {
                    "quickagent-3d-render".to_owned()
                };
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.state.studio3d.export_cancel = Some(cancel.clone());
                self.state.studio3d.exporting_png = true;
                self.state.studio3d.error = None;
                self.state.studio3d.notice = Some(format!(
                    "正在后台渲染 {}×{} PNG · {} 次采样…",
                    opts.width, opts.height, opts.samples
                ));
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                            std::fs::create_dir_all(&dir)?;
                            let scene = export_input.evaluate()?;
                            let out = unique_export_path(&dir, &png_stem, "png", None);
                            let report = Offscreen3DRenderer::new()?
                                .render_export(&scene, opts, Some(cancel.as_ref()))?;
                            image::save_buffer_with_format(
                                &out,
                                &report.rgba,
                                report.width,
                                report.height,
                                image::ColorType::Rgba8,
                                image::ImageFormat::Png,
                            )?;
                            Ok((out, report.width, report.height, report.samples, report.total_ms, report.degraded_reason))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| format!("{e:#}")))
                    },
                    |r| match r {
                        Ok((out, w, h, samples, total_ms, degraded)) => {
                            let extra = degraded.map(|d| format!(" · {d}")).unwrap_or_default();
                            Message::Studio3D(Studio3DMessage::PngFinished(
                                format!("{w}×{h} 渲染图（{samples} 采样 · {total_ms:.0} ms{extra}）"),
                                Ok(out),
                            ))
                        }
                        Err(e) => Message::Studio3D(Studio3DMessage::PngFinished("渲染图".into(), Err(e))),
                    },
                );
            }
            Studio3DMessage::PngFinished(label, result) => {
                self.state.studio3d.exporting_png = false;
                self.state.studio3d.export_cancel = None;
                return match result {
                    Ok(out) => {
                        let saved = strip_verbatim_prefix(&out.to_string_lossy()).replace('\\', "/");
                        let msg = format!("已导出{label}：{saved}");
                        self.state.studio3d.notice = Some(msg.clone());
                        self.state.studio3d.error = None;
                        self.notify_toast_with_dir(msg, out.parent().unwrap_or(Path::new(".")).to_owned())
                    }
                    Err(err) => {
                        let msg = format!("导出 PNG 渲染图失败：{err}");
                        self.state.studio3d.notice = None;
                        self.state.studio3d.error = Some(msg.clone());
                        self.notify_toast(msg, true)
                    }
                };
            }
            Studio3DMessage::RefreshOffscreen => {}
            Studio3DMessage::ActionPoll(res) => {
                self.state.studio3d.action_polling = false;
                if let Ok(val) = res {
                    if let Some(seq) = val["latest_seq"].as_u64() {
                        self.state.studio3d.action_seq = seq;
                    }
                    if let Some(actions) = val["actions"].as_array()
                        && !actions.is_empty()
                    {
                        let should_focus = actions.iter().any(|a| {
                            a["params"]["focus"].as_bool().unwrap_or(false)
                        });
                        if should_focus {
                            self.state.active_dock = ActiveDock::Studio3D;
                            self.state.last_office_dock = Some(ActiveDock::Studio3D);
                        }
                        return self.update_studio3d(Studio3DMessage::RefreshFromKernel);
                    }
                }
                return Task::none();
            }
            Studio3DMessage::RefreshFromKernel => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let st = &mut self.state.studio3d;
                st.kernel_sync_request = st.kernel_sync_request.wrapping_add(1);
                let request_id = st.kernel_sync_request;
                let expected_doc_gen = st.document_generation;
                let expected_edit_revision = st.edit_revision;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.studio3d_get_scene().map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    move |result| {
                        Message::Studio3D(Studio3DMessage::KernelSceneLoaded {
                            request_id,
                            expected_doc_gen,
                            expected_edit_revision,
                            result,
                        })
                    },
                );
            }
            Studio3DMessage::KernelSceneLoaded {
                request_id,
                expected_doc_gen,
                expected_edit_revision,
                result,
            } => {
                let st = &mut self.state.studio3d;
                // P0-02: Discard stale/superseded kernel snapshots so a slow poll never overwrites
                // newer local edits, an active drag, or a newly switched document.
                if request_id != st.kernel_sync_request
                    || expected_doc_gen != st.document_generation
                    || expected_edit_revision != st.edit_revision
                    || st.dragging()
                {
                    return Task::none();
                }
                match result {
                    Ok(val) => match serde_json::from_value::<qa_3d_core::Scene3D>(val["scene"].clone())
                    {
                        Ok(mut scene) => {
                            scene.environment = st.scene.environment.clone();
                            st.scene = scene;
                            st.edit_revision += 1;
                            if let Some(preset) = val["active_preset"].as_str() {
                                st.active_preset = preset.to_owned();
                            }
                            if let Some(fp) = val["current_file_path"].as_str() {
                                st.current_file_path = Some(fp.to_owned());
                            }
                            if let Some(notice) = val["notice"].as_str() {
                                st.notice = Some(notice.to_owned());
                            }
                            st.error = None;
                        }
                        Err(err) => {
                            st.error = Some(format!("同步建模工厂场景失败：{err}"));
                        }
                    },
                    Err(err) => {
                        st.error = Some(format!("拉取建模工厂场景失败：{err}"));
                    }
                }
            }
            other => {
                if let Some(p1_task) = self.handle_p1_studio3d(other) {
                    return p1_task;
                }
            }
        }

        self.refresh_studio3d_offscreen_if_needed();
        task
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::{PrimitiveKind, ProceduralTex, ShadingMode};

    #[test]
    fn studio3d_hub_entry_editing_undo_redo_and_offscreen_render() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let _ = app.update(Message::OpenStudioHome("studio3d".into()));
        assert_eq!(app.state.active_dock, ActiveDock::Studio3D);
        assert_eq!(app.state.last_office_dock, Some(ActiveDock::Studio3D));
        assert!(
            app.state.studio3d.offscreen_frame.is_some(),
            "software/headless mode should automatically render WGPU PBR offscreen frame"
        );

        let before = app.state.studio3d.scene.nodes.len();
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Add {
            kind: PrimitiveKind::Torus,
            position: None,
        })));
        assert_eq!(app.state.studio3d.scene.nodes.len(), before + 1);
        let sel_id = app.state.studio3d.scene.selected_id.expect("new torus selected");

        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Translate {
            delta: [0.25, 0.0, 0.0],
        })));
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::SetTexture {
            texture: ProceduralTex::WoodOak,
        })));
        let node = app
            .state
            .studio3d
            .scene
            .nodes
            .iter()
            .find(|n| n.id == sel_id)
            .unwrap();
        assert!((node.transform.position[0] - 0.25).abs() < 1e-4);
        assert_eq!(node.material.tex, ProceduralTex::WoodOak);

        // Undo material + undo position + undo add primitive
        for _ in 0..3 {
            let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Undo {})));
        }
        assert_eq!(app.state.studio3d.scene.nodes.len(), before);

        // Redo brings torus back
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Redo {})));
        assert_eq!(app.state.studio3d.scene.nodes.len(), before + 1);

        // Switch shading mode & verify running_office_apps lists Studio3D
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetShading(
            ShadingMode::Clay,
        )));
        assert_eq!(app.state.studio3d.scene.shading, ShadingMode::Clay);
        assert!(
            app.state
                .running_office_apps()
                .iter()
                .any(|(d, ..)| *d == ActiveDock::Studio3D)
        );
    }

    #[test]
    fn studio3d_action_poll_focuses_modeling_factory_and_syncs_scene() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        assert_eq!(app.state.active_dock, ActiveDock::Home);

        let _ = app.update(Message::Studio3D(Studio3DMessage::ActionPoll(Ok(
            serde_json::json!({
                "latest_seq": 3,
                "actions": [{
                    "seq": 3,
                    "action": "sync_scene",
                    "params": { "focus": true, "revision": 5, "source": "studio3d__init_scene" }
                }]
            }),
        ))));
        assert_eq!(app.state.active_dock, ActiveDock::Studio3D);
        assert_eq!(app.state.last_office_dock, Some(ActiveDock::Studio3D));
        assert_eq!(app.state.studio3d.action_seq, 3);

        let mut custom = qa_3d_core::Scene3D::new("办公桌重建");
        custom.add_primitive(PrimitiveKind::Cube);
        let payload = serde_json::json!({
            "revision": custom.revision,
            "active_preset": "custom",
            "notice": "建模工厂已添加 1 个 3D 部件",
            "scene": custom,
        });
        let req = app.state.studio3d.kernel_sync_request;
        let doc_gen = app.state.studio3d.document_generation;
        let edit_rev = app.state.studio3d.edit_revision;
        let _ = app.update(Message::Studio3D(Studio3DMessage::KernelSceneLoaded {
            request_id: req,
            expected_doc_gen: doc_gen,
            expected_edit_revision: edit_rev,
            result: Ok(payload),
        }));
        assert_eq!(app.state.studio3d.scene.title, "办公桌重建");
        assert_eq!(app.state.studio3d.scene.nodes.len(), 1);
        assert_eq!(app.state.studio3d.active_preset, "custom");
    }

    #[test]
    fn studio3d_cancel_geometry_discards_late_result_over_newer_edit() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let target_id = app.state.studio3d.scene.nodes[0].id;
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Add {
            kind: PrimitiveKind::Cube,
            position: None,
        })));
        let cutter_id = app.state.studio3d.scene.selected_id.unwrap();
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Select { id: target_id })));
        let start_rev = app.state.studio3d.edit_revision;
        let mut stale_scene = app.state.studio3d.scene.clone();
        stale_scene.nodes[0].transform.position = [9.0, 9.0, 9.0];

        // Trigger background boolean job -> sets geometry_pending = true
        let bool_cmd: Edit = serde_json::from_value(serde_json::json!({
            "op": "set_boolean",
            "operand": cutter_id,
            "operation": "difference"
        }))
        .unwrap();
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(bool_cmd)));
        let stale_token = app.state.studio3d.geometry_token;
        assert!(app.state.studio3d.geometry_pending);

        // User cancels background geometry, then applies a newer edit
        let _ = app.update(Message::Studio3D(Studio3DMessage::CancelGeometry));
        assert!(!app.state.studio3d.geometry_pending);
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Translate {
            delta: [0.25, 0.0, 0.0],
        })));
        let newer_pos = app.state.studio3d.scene.nodes[0].transform.position;
        let newer_rev = app.state.studio3d.edit_revision;

        // Late result from cancelled job arrives -> MUST be ignored without overwriting newer edit
        let _ = app.update(Message::Studio3D(Studio3DMessage::GeometryReady {
            token: stale_token,
            revision: start_rev,
            result: std::sync::Arc::new(Ok(stale_scene)),
        }));
        assert_eq!(app.state.studio3d.scene.nodes[0].transform.position, newer_pos);
        assert_eq!(app.state.studio3d.edit_revision, newer_rev);
    }

    #[test]
    fn studio3d_glb_and_obj_export_reimport_preserve_visible_geometry_and_render_levels() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = crate::state::Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let cube_id = st.scene.nodes[0].id;
        st.edit(&[
            Edit::RemoveModifier { index: 0 },
            Edit::Polygonize {},
            Edit::AddModifier {
                modifier: qa_3d_core::Modifier::CatmullClark {
                    levels: 1,
                    render_levels: Some(2),
                    simple: false,
                },
            },
            Edit::Add { kind: PrimitiveKind::Cylinder, position: None },
            Edit::SetVisible { id: cube_id + 1, visible: false },
        ])
        .unwrap();
        let viewport_tris = st.scene.nodes[0].mesh.triangle_count();
        assert_eq!(viewport_tris, 48);

        let exported = st.scene.export_geometry().unwrap();
        assert_eq!(exported.nodes[0].mesh.triangle_count(), 192);
        let orig_bounds = exported.nodes[0]
            .mesh
            .aabb
            .transformed(exported.nodes[0].transform.matrix());

        // GLB round-trip
        let glb_path = dir.path().join("desk_check.glb");
        export_scene_glb(&exported, &glb_path).unwrap();
        let (glb_items, _textures) = import_glb_scene_assets(&glb_path).unwrap();
        assert_eq!(glb_items.len(), 1, "hidden cylinder must be excluded from GLB");
        assert_eq!(glb_items[0].1.triangle_count(), 192);
        assert!((glb_items[0].1.aabb.min - orig_bounds.min).length() < 1e-3);
        assert!((glb_items[0].1.aabb.max - orig_bounds.max).length() < 1e-3);
        assert!(glb_items[0].1.vertices.iter().all(|v| {
            let [nx, ny, nz] = v.normal;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            len.is_finite() && (len - 1.0).abs() < 1e-2
        }));

        // OBJ/MTL round-trip
        let obj_path = dir.path().join("desk_check.obj");
        let (_, mtl_str) = export_scene_obj_mtl(&exported, &obj_path).unwrap();
        assert!(Path::new(&mtl_str).is_file());
        let obj_items = import_obj_meshes(&obj_path).unwrap();
        assert_eq!(obj_items.len(), 1, "hidden cylinder must be excluded from OBJ");
        assert_eq!(obj_items[0].1.triangle_count(), 192);
        assert!((obj_items[0].1.aabb.min - orig_bounds.min).length() < 1e-3);
        assert!((obj_items[0].1.aabb.max - orig_bounds.max).length() < 1e-3);
    }

    #[test]
    fn studio3d_export_stem_prefers_saved_project_name_over_preset() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.studio3d.active_preset = "default_cube".into();
        assert_eq!(app.studio3d_export_stem("quickagent-cube"), "quickagent-cube");
        app.state.studio3d.project.path = Some(std::path::PathBuf::from("C:/work/办公桌:v2.q3d"));
        assert_eq!(app.studio3d_export_stem("quickagent-cube"), "办公桌_v2");
    }

    #[test]
    fn studio3d_p0_render_scene_matches_animated_frame_and_desktop_export_guards_procedural_nodes() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let node_id = app.state.studio3d.scene.nodes[0].id;
        let rest_t = app.state.studio3d.scene.nodes[0].transform;
        let mut end_t = rest_t;
        end_t.position[2] += 0.40;
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::SetKeyframe {
            frame: 1,
            interpolation: Some(qa_3d_core::Interpolation::Linear),
            target: "node".into(),
            transform: Some(rest_t),
            camera: None,
            lighting: None,
        })));
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::SetKeyframe {
            frame: 120,
            interpolation: Some(qa_3d_core::Interpolation::Linear),
            target: "node".into(),
            transform: Some(end_t),
            camera: None,
            lighting: None,
        })));
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::SetFrame { frame: 60 })));

        // Unified render_scene() evaluates frame 60 (~+0.20m) and strips gizmo/grid/selection
        let evaluated = app.state.studio3d.render_scene();
        let z60 = evaluated.nodes.iter().find(|n| n.id == node_id).unwrap().transform.position[2];
        assert!((z60 - (rest_t.position[2] + 0.20)).abs() < 0.01, "expected evaluated f60 Z, got {z60}");
        assert!(!evaluated.show_gizmo && !evaluated.show_grid && evaluated.selected_id.is_none());
        // Rest pose stays completely untouched!
        assert_eq!(app.state.studio3d.scene.nodes[0].transform.position[2], rest_t.position[2]);

        // Attach a procedural material graph -> desktop ExportGlb must pause for bake confirmation
        let graph = qa_3d_core::MaterialGraph {
            nodes: vec![
                qa_3d_core::MaterialNode {
                    id: 1,
                    kind: qa_3d_core::MaterialNodeKind::Checker {
                        scale: 4.0,
                        color_a: [0.2, 0.3, 0.5],
                        color_b: [0.9, 0.9, 0.9],
                    },
                },
                qa_3d_core::MaterialNode {
                    id: 2,
                    kind: qa_3d_core::MaterialNodeKind::BsdfOutput {
                        base_color_node: Some(1),
                        base_color: [1.0; 3],
                        metallic: 0.0,
                        roughness: 0.5,
                        transmission: 0.0,
                        ior: 1.5,
                        sheen: 0.0,
                    },
                },
            ],
        };
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::SetMaterialGraph {
            name: "p0_test_mat".into(),
            graph,
            resolution: Some(64),
        })));
        let _ = app.update(Message::Studio3D(Studio3DMessage::ExportGlb));
        assert!(
            app.state.studio3d.pending_export_bake.is_some(),
            "desktop ExportGlb must ask for bake confirmation when procedural nodes exist"
        );
        let _ = app.update(Message::Studio3D(Studio3DMessage::CancelExportBake));
        assert!(app.state.studio3d.pending_export_bake.is_none());
    }

    #[test]
    fn desktop_export_prep_matches_sequence_without_double_skinning_and_propagates_mismatch() {
        let mut st = crate::state::Studio3DState::default();
        st.scene = qa_3d_core::Scene3D::new("desktop_skin_export_parity");
        let cyl_id = st.scene.add_primitive(qa_3d_core::PrimitiveKind::Cylinder);
        st.scene.nodes[0].mesh.ensure_tangents();
        st.scene.nodes[0].mesh.uv1 = st.scene.nodes[0]
            .mesh
            .vertices
            .iter()
            .map(|v| [v.uv[0] * 0.5, v.uv[1] * 0.5])
            .collect();
        let rest_vertices = st.scene.nodes[0].mesh.vertices.clone();
        let bones = vec![
            qa_3d_core::Bone {
                name: "base".into(),
                parent: None,
                rest_head: [0.0, -0.5, 0.0],
                rest_tail: [0.0, 0.0, 0.0],
                pose_rotation_deg: [0.0, 0.0, 0.0],
                pose_translation: [0.0, 0.0, 0.0],
            },
            qa_3d_core::Bone {
                name: "tip".into(),
                parent: Some(0),
                rest_head: [0.0, 0.0, 0.0],
                rest_tail: [0.0, 0.5, 0.0],
                pose_rotation_deg: [0.0, 0.0, 45.0],
                pose_translation: [0.0, 0.0, 0.0],
            },
        ];
        let skel = qa_3d_core::Skeleton::bind_auto(&st.scene.nodes[0].mesh, bones).unwrap();
        let once_skinned = skel.try_evaluate_mesh(&st.scene.nodes[0].mesh).unwrap();
        let twice_skinned = skel.try_evaluate_mesh(&once_skinned).unwrap();
        st.scene.nodes[0].skeleton = Some(skel);

        // Dynamic physics block + overlays enabled
        let dyn_id = st.scene.add_primitive(qa_3d_core::PrimitiveKind::Cube);
        st.scene.nodes[1].transform.position = [2.0, 2.5, 0.0];
        st.scene.nodes[1].rigid_body = Some(qa_3d_core::RigidBody {
            kind: qa_3d_core::RigidBodyKind::Dynamic,
            ..Default::default()
        });
        st.scene.timeline.current_frame = 18;
        let phys_snap = qa_3d_core::simulate_rigid_bodies(&st.scene, 18, st.scene.timeline.fps);
        let expected_dyn_y = phys_snap.poses[&dyn_id].position[1];
        assert!(expected_dyn_y < 1.5);
        st.physics_preview = Some(phys_snap.clone());
        st.scene.show_gizmo = true;
        st.scene.show_grid = true;
        st.scene.select_one(Some(cyl_id));

        // Actual desktop export prep path used by RenderOffline, ExportPng, OfflineJob, and GLB/OBJ export
        let desktop_eval = st.export_render_input().evaluate().unwrap();
        // Sequence export path on the exact same frame & physics snapshot
        let seq_eval = st
            .scene
            .evaluate_frame_for_export(18, Some(&phys_snap))
            .unwrap();

        // 1. Vertices, tangents, uv1 match sequence export bit-for-bit and were skinned EXACTLY ONCE (never twice!)
        assert_eq!(desktop_eval.nodes[0].mesh.vertices, seq_eval.nodes[0].mesh.vertices);
        assert_eq!(desktop_eval.nodes[0].mesh.vertices, once_skinned.vertices);
        assert_ne!(desktop_eval.nodes[0].mesh.vertices, rest_vertices);
        assert_ne!(desktop_eval.nodes[0].mesh.vertices, twice_skinned.vertices, "single-frame export must never double-skin");
        assert_eq!(desktop_eval.nodes[0].mesh.tangents, once_skinned.tangents);
        assert_eq!(desktop_eval.nodes[0].mesh.uv1, once_skinned.uv1);
        assert!(desktop_eval.nodes[0].skeleton.is_none());

        // 2. Physics override preserved and interactive overlays stripped
        assert!((desktop_eval.nodes[1].transform.position[1] - expected_dyn_y).abs() < 1e-4);
        assert!(!desktop_eval.show_gizmo && !desktop_eval.show_grid && desktop_eval.selected_id.is_none());

        // 3. Vertex count mismatch propagates an explicit error through desktop export prep
        st.scene.nodes[0].mesh.vertices.pop();
        let err = st.export_render_input().evaluate().unwrap_err();
        assert!(
            format!("{err:#}").contains("顶点数不匹配"),
            "desktop export prep must propagate skinning mismatch error, got: {err:#}"
        );
    }

    #[test]
    fn kernel_scene_loaded_rejects_stale_revision_doc_generation_and_superseded_request() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));

        let req0 = app.state.studio3d.kernel_sync_request;
        let gen0 = app.state.studio3d.document_generation;
        let rev0 = app.state.studio3d.edit_revision;

        // Local user edit advances edit_revision
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Add {
            kind: PrimitiveKind::Sphere,
            position: Some([1.0, 2.0, 0.0]),
        })));
        assert_eq!(app.state.studio3d.scene.nodes.len(), 2);

        let mut stale_scene = qa_3d_core::Scene3D::new("stale_kernel_overwrite");
        stale_scene.add_primitive(PrimitiveKind::Cube);
        let stale_payload = serde_json::json!({
            "active_preset": "stale",
            "scene": stale_scene,
        });

        // 1. Stale edit_revision MUST be discarded (cannot overwrite newer local edit)
        let _ = app.update(Message::Studio3D(Studio3DMessage::KernelSceneLoaded {
            request_id: req0,
            expected_doc_gen: gen0,
            expected_edit_revision: rev0,
            result: Ok(stale_payload.clone()),
        }));
        assert_eq!(app.state.studio3d.scene.nodes.len(), 2);
        assert_ne!(app.state.studio3d.scene.title, "stale_kernel_overwrite");

        // 2. Superseded request_id MUST be discarded
        let rev1 = app.state.studio3d.edit_revision;
        app.state.studio3d.kernel_sync_request = req0 + 2;
        let _ = app.update(Message::Studio3D(Studio3DMessage::KernelSceneLoaded {
            request_id: req0 + 1,
            expected_doc_gen: gen0,
            expected_edit_revision: rev1,
            result: Ok(stale_payload.clone()),
        }));
        assert_ne!(app.state.studio3d.scene.title, "stale_kernel_overwrite");

        // 3. Stale document_generation (after preset switch) MUST be discarded
        let req2 = app.state.studio3d.kernel_sync_request;
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let rev_new = app.state.studio3d.edit_revision;
        let _ = app.update(Message::Studio3D(Studio3DMessage::KernelSceneLoaded {
            request_id: req2,
            expected_doc_gen: gen0,
            expected_edit_revision: rev_new,
            result: Ok(stale_payload),
        }));
        assert_ne!(app.state.studio3d.scene.title, "stale_kernel_overwrite");
    }

    #[test]
    fn async_pickers_env_asset_browser_reject_stale_ownership_and_failed_glb_keeps_redo() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        app.state.graphics.backend = "tiny-skia".into();
        let _ = app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));

        // Create an undo + redo history entry so we can verify failed GLB import preserves redo!
        let _ = app.update(Message::Studio3D(Studio3DMessage::Edit(Edit::Add {
            kind: PrimitiveKind::Sphere,
            position: Some([2.0, 0.0, 0.0]),
        })));
        assert!(app.state.studio3d.undo());
        assert_eq!(app.state.studio3d.redo_stack.len(), 1);
        let undo_len_before = app.state.studio3d.undo_stack.len();
        let nodes_before = app.state.studio3d.scene.nodes.len();

        // 1. Failed GLB import (nonexistent file) MUST NOT call push_undo() or wipe redo_stack!
        let req = app.state.studio3d.import_asset_request;
        let doc_gen = app.state.studio3d.document_generation;
        let _ = app.update(Message::Studio3D(Studio3DMessage::ImportAssetPath {
            request: req,
            doc_gen,
            path: Some("nonexistent_corrupt_model_p0_11.glb".into()),
        }));
        assert_eq!(
            app.state.studio3d.redo_stack.len(),
            1,
            "failed GLB import must preserve existing redo_stack"
        );
        assert_eq!(app.state.studio3d.undo_stack.len(), undo_len_before);
        assert_eq!(app.state.studio3d.scene.nodes.len(), nodes_before);
        assert!(app.state.studio3d.error.is_some());

        // 2. Stale ImageTexturePicked (wrong target_node_id or stale doc_gen) MUST be ignored
        app.state.studio3d.error = None;
        let tex_req = app.state.studio3d.image_texture_request;
        let _ = app.update(Message::Studio3D(Studio3DMessage::ImageTexturePicked {
            request: tex_req,
            doc_gen,
            target_node_id: Some(999_999), // selection changed!
            path: Some("stale_texture.png".into()),
        }));
        assert!(app.state.studio3d.error.is_none(), "stale image picker must be silently ignored");

        // 3. Stale ImportAssetPath (old doc_gen) MUST be ignored
        let _ = app.update(Message::Studio3D(Studio3DMessage::ImportAssetPath {
            request: req,
            doc_gen: doc_gen.wrapping_sub(1),
            path: Some("stale_model.glb".into()),
        }));
        assert!(app.state.studio3d.error.is_none(), "stale model import must be silently ignored");

        // 4. Stale EnvironmentLoaded (old doc_gen) MUST be ignored
        let env_req = app.state.studio3d.env_request;
        let _ = app.update(Message::Studio3D(Studio3DMessage::EnvironmentLoaded {
            request: env_req,
            doc_gen: doc_gen.wrapping_sub(1),
            result: Err("stale env error".into()),
        }));
        assert!(app.state.studio3d.error.is_none(), "stale environment result must be ignored");

        // 5. Stale AssetBrowserLoaded (wrong dir or old request) MUST be ignored
        let ab_req = app.state.studio3d.asset_browser_request;
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetBrowserLoaded {
            request: ab_req,
            expected_dir: std::path::PathBuf::from("C:/wrong_workspace/.studio3d-assets"),
            result: Err("stale asset refresh error".into()),
        }));
        assert!(app.state.studio3d.error.is_none(), "cross-workspace asset refresh must be ignored");
        let _ = app.update(Message::Studio3D(Studio3DMessage::AssetBrowserLoaded {
            request: ab_req.wrapping_sub(1),
            expected_dir: app.studio3d_asset_library_dir(),
            result: Err("superseded asset refresh error".into()),
        }));
        assert!(app.state.studio3d.error.is_none(), "superseded asset refresh must be ignored");
    }

    #[test]
    fn p0_12_unique_export_path_avoids_overwriting_primary_and_companion_files() {
        let dir = tempfile::tempdir().unwrap();
        // Fresh dir returns base name
        let p1 = unique_export_path(dir.path(), "chair", "obj", Some("mtl"));
        assert_eq!(p1, dir.path().join("chair.obj"));
        // Even if only companion .mtl exists, skip chair.obj -> chair-2.obj
        std::fs::write(dir.path().join("chair.mtl"), "m").unwrap();
        let p2 = unique_export_path(dir.path(), "chair", "obj", Some("mtl"));
        assert_eq!(p2, dir.path().join("chair-2.obj"));
        // If chair-2.obj exists, advance to chair-3.obj
        std::fs::write(&p2, "o").unwrap();
        let p3 = unique_export_path(dir.path(), "chair", "obj", Some("mtl"));
        assert_eq!(p3, dir.path().join("chair-3.obj"));
    }
}

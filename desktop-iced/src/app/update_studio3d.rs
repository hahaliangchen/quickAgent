//! Elm update controller for the standalone Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`).

use std::path::Path;

use iced::Task;
use qa_3d_core::{
    Transform3D, default_cube_scene, export_scene_glb, export_scene_obj_mtl,
    import_glb_scene_assets, import_obj_meshes, workstation_lab_scene,
};
use qa_3d_renderer::{EXPORT_SAMPLES, Offscreen3DRenderer, render_scene_offscreen_rgba};

use crate::QuickAgentApp;
use crate::kernel::{pick_local_file_dialog_with_filter, strip_verbatim_prefix};
use crate::state::{ActiveDock, Message, Studio3DMessage};

const OFFSCREEN_W: u32 = 960;
const OFFSCREEN_H: u32 = 540;

impl QuickAgentApp {
    pub(super) fn refresh_studio3d_offscreen_if_needed(&mut self) {
        if !self.state.graphics.software() {
            return;
        }
        let sig = self.state.studio3d.visual_signature();
        if self.state.studio3d.offscreen_frame.is_some() && self.state.studio3d.offscreen_sig == sig
        {
            return;
        }
        match render_scene_offscreen_rgba(&self.state.studio3d.scene, OFFSCREEN_W, OFFSCREEN_H) {
            Ok(rgba) => {
                self.state.studio3d.offscreen_frame = Some(iced::widget::image::Handle::from_rgba(
                    OFFSCREEN_W,
                    OFFSCREEN_H,
                    rgba,
                ));
                self.state.studio3d.offscreen_sig = sig;
                self.state.studio3d.error = None;
            }
            Err(err) => {
                self.state.studio3d.error = Some(format!("WGPU 离屏渲染失败：{err:#}"));
            }
        }
    }

    pub(super) fn update_studio3d(&mut self, msg: Studio3DMessage) -> Task<Message> {
        let mut task = Task::none();
        match msg {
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
                self.state.studio3d.env_request = self.state.studio3d.env_request.wrapping_add(1);
                self.state.studio3d.push_undo();
                if key == "default_cube" {
                    self.state.studio3d.scene = default_cube_scene();
                    self.state.studio3d.active_preset = "default_cube".into();
                    self.state.studio3d.notice = Some("已载入默认立方体场景".into());
                } else {
                    self.state.studio3d.scene = workstation_lab_scene();
                    self.state.studio3d.active_preset = "workstation".into();
                    self.state.studio3d.notice = Some("已载入「工位实验室 · 原木日光」基准场景".into());
                }
                self.state.studio3d.error = None;
            }
            Studio3DMessage::OrbitDelta { dx, dy } => {
                self.state.studio3d.scene.camera.orbit(dx, dy);
            }
            Studio3DMessage::PanDelta { dx, dy } => {
                self.state.studio3d.scene.camera.pan(dx, dy);
            }
            Studio3DMessage::ZoomDelta(lines) => {
                self.state.studio3d.scene.camera.zoom(lines);
            }
            Studio3DMessage::PickAt { norm_x, norm_y, aspect } => {
                let hit = self.state.studio3d.scene.pick_node(norm_x, norm_y, aspect);
                self.state.studio3d.scene.selected_id = hit;
                if let Some(node) = self.state.studio3d.scene.selected_node() {
                    self.state.studio3d.notice = Some(format!("已选中「{}」", node.name));
                }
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
                let cam = &mut self.state.studio3d.scene.camera;
                cam.orthographic = !cam.orthographic;
            }
            Studio3DMessage::CameraPreset(preset) => {
                let cam = &mut self.state.studio3d.scene.camera;
                match preset.as_str() {
                    "top" => {
                        cam.yaw_deg = 0.0;
                        cam.pitch_deg = 84.0;
                        cam.distance = 3.6;
                    }
                    "front" => {
                        cam.yaw_deg = 0.0;
                        cam.pitch_deg = 6.0;
                        cam.distance = 3.2;
                    }
                    "right" => {
                        cam.yaw_deg = 90.0;
                        cam.pitch_deg = 12.0;
                        cam.distance = 3.2;
                    }
                    _ => {
                        if self.state.studio3d.active_preset == "default_cube" {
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
            Studio3DMessage::ToggleOutliner => {
                self.state.studio3d.show_outliner = !self.state.studio3d.show_outliner;
            }
            Studio3DMessage::ToggleInspector => {
                self.state.studio3d.show_inspector = !self.state.studio3d.show_inspector;
            }
            Studio3DMessage::AddPrimitive(kind) => {
                self.state.studio3d.push_undo();
                let id = self.state.studio3d.scene.add_primitive(kind);
                if self.state.studio3d.active_preset == "workstation"
                    && let Some(n) = self.state.studio3d.scene.nodes.iter_mut().find(|n| n.id == id)
                {
                    // Place neatly on top of the oak desk so it's immediately visible
                    n.transform.position = [0.0, 0.92, -0.34];
                    n.transform.scale = [0.42, 0.42, 0.42];
                }
                let name = self
                    .state
                    .studio3d
                    .scene
                    .selected_node()
                    .map(|n| n.name.clone())
                    .unwrap_or_else(|| "几何体".into());
                self.state.studio3d.notice = Some(format!("已添加「{name}」"));
            }
            Studio3DMessage::SelectNode(id) => {
                self.state.studio3d.scene.selected_id = id;
            }
            Studio3DMessage::ToggleNodeVisible(id) => {
                self.state.studio3d.push_undo();
                if let Some(n) = self.state.studio3d.scene.nodes.iter_mut().find(|n| n.id == id) {
                    n.visible = !n.visible;
                }
                self.state.studio3d.scene.bump_revision();
            }
            Studio3DMessage::DuplicateSelected => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if self.state.studio3d.scene.duplicate_selected().is_some()
                        && let Some(n) = self.state.studio3d.scene.selected_node()
                    {
                        self.state.studio3d.notice = Some(format!("已复制「{}」", n.name));
                    }
                }
            }
            Studio3DMessage::DeleteSelected => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    self.state.studio3d.scene.delete_selected();
                    self.state.studio3d.notice = Some("已删除选中对象（可撤销）".into());
                }
            }
            Studio3DMessage::NudgePos { axis, delta } => {
                if (axis as usize) < 3 && self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.transform.position[axis as usize] += delta;
                    }
                }
            }
            Studio3DMessage::NudgeRot { axis, delta } => {
                if (axis as usize) < 3 && self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.transform.rotation_deg[axis as usize] =
                            (n.transform.rotation_deg[axis as usize] + delta) % 360.0;
                    }
                }
            }
            Studio3DMessage::ScaleUniform(factor) => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        for s in &mut n.transform.scale {
                            *s = (*s * factor).clamp(0.05, 20.0);
                        }
                    }
                }
            }
            Studio3DMessage::ResetTransform => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.transform.rotation_deg = [0.0, 0.0, 0.0];
                        n.transform.scale = [1.0, 1.0, 1.0];
                    }
                }
            }
            Studio3DMessage::SetMaterialColor(col) => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.material.base_color = col;
                    }
                }
            }
            Studio3DMessage::SetMaterialMetallic(v) => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.material.metallic = v.clamp(0.0, 1.0);
                    }
                }
            }
            Studio3DMessage::SetMaterialRoughness(v) => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.material.roughness = v.clamp(0.06, 1.0);
                    }
                }
            }
            Studio3DMessage::SetMaterialTex(tex) => {
                if self.state.studio3d.scene.selected_id.is_some() {
                    self.state.studio3d.push_undo();
                    if let Some(n) = self.state.studio3d.scene.selected_node_mut() {
                        n.material.tex = tex;
                    }
                }
            }
            Studio3DMessage::PickEnvironment => {
                let state = &mut self.state.studio3d;
                state.env_request = state.env_request.wrapping_add(1);
                let request = state.env_request;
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
                    move |r| Message::Studio3D(Studio3DMessage::EnvironmentLoaded(request, r)),
                );
            }
            Studio3DMessage::EnvironmentLoaded(request, result) => {
                let state = &mut self.state.studio3d;
                if request != state.env_request { return Task::none(); }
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
            Studio3DMessage::RotateEnvironment(degrees) => {
                let state = &mut self.state.studio3d;
                state.push_undo();
                state.scene.environment_yaw = (state.scene.environment_yaw + degrees).rem_euclid(360.0);
            }
            Studio3DMessage::SetRectLight(light) => {
                self.state.studio3d.push_undo();
                self.state.studio3d.scene.rect_light = light;
            }
            Studio3DMessage::SetReflection(v) => {
                self.state.studio3d.push_undo();
                self.state.studio3d.scene.reflection_strength = v.clamp(0.0, 1.0);
            }
            Studio3DMessage::SetBounce(v) => {
                self.state.studio3d.push_undo();
                self.state.studio3d.scene.bounce_strength = v.clamp(0.0, 2.0);
            }
            Studio3DMessage::SetSunIntensity(v) => {
                if let Some(sun) = self.state.studio3d.scene.lights.first_mut() {
                    sun.intensity = v.clamp(0.0, 5.0);
                }
            }
            Studio3DMessage::SetSunDiameter(v) => {
                self.state.studio3d.scene.sun_diameter_deg = v.clamp(0.0, 12.0);
            }
            Studio3DMessage::RotateSun(delta_deg) => {
                if let Some(sun) = self.state.studio3d.scene.lights.first_mut() {
                    let rad = delta_deg.to_radians();
                    let (s, c) = rad.sin_cos();
                    let x = sun.position_or_dir[0];
                    let z = sun.position_or_dir[2];
                    sun.position_or_dir[0] = x * c - z * s;
                    sun.position_or_dir[2] = x * s + z * c;
                }
            }
            Studio3DMessage::SetAmbientIntensity(v) => {
                self.state.studio3d.scene.ambient_intensity = v.clamp(0.0, 1.5);
            }
            Studio3DMessage::Undo => {
                if self.state.studio3d.undo() {
                    self.state.studio3d.notice = Some("已撤销上一步操作".into());
                }
            }
            Studio3DMessage::Redo => {
                if self.state.studio3d.redo() {
                    self.state.studio3d.notice = Some("已重做操作".into());
                }
            }
            Studio3DMessage::ImportAssetPick => {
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
                    |opt| Message::Studio3D(Studio3DMessage::ImportAssetPath(opt)),
                );
            }
            Studio3DMessage::ImportAssetPath(opt) => {
                if let Some(raw_path) = opt {
                    let clean = strip_verbatim_prefix(raw_path.trim());
                    let path = Path::new(&clean);
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let imported = if ext == "glb" {
                        import_glb_scene_assets(path)
                    } else if ext == "obj" {
                        import_obj_meshes(path).map(|m| (m, Vec::new()))
                    } else {
                        Err(anyhow::anyhow!("暂仅支持 .glb 与 .obj 格式（收到 .{ext}）"))
                    };
                    match imported {
                        Ok((items, textures)) => {
                            self.state.studio3d.push_undo();
                            let tex_base = self.state.studio3d.scene.textures.len();
                            let tex_count = textures.len();
                            self.state.studio3d.scene.textures.extend(textures);
                            let count = items.len();
                            let mut last_id = None;
                            for (name, mesh, mut mat) in items {
                                mat.relocate_textures(tex_base, tex_count);
                                let id = self.state.studio3d.scene.add_node(
                                    name,
                                    "导入资产",
                                    Transform3D::default(),
                                    mat,
                                    mesh,
                                );
                                last_id = Some(id);
                            }
                            self.state.studio3d.scene.selected_id = last_id;
                            self.state.studio3d.current_file_path = Some(clean.replace('\\', "/"));
                            let msg = if tex_count > 0 {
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
                let dir = self.state.effective_download_dir();
                let _ = std::fs::create_dir_all(&dir);
                let slug = if self.state.studio3d.active_preset == "default_cube" {
                    "quickagent-cube"
                } else {
                    "quickagent-workstation-3d"
                };
                let out = dir.join(format!("{slug}.glb"));
                match export_scene_glb(&self.state.studio3d.scene, &out) {
                    Ok(saved) => {
                        let msg = format!("已导出 GLB 模型：{saved}");
                        self.state.studio3d.notice = Some(msg.clone());
                        self.state.studio3d.error = None;
                        task = self.notify_toast_with_dir(msg, dir);
                    }
                    Err(err) => {
                        let msg = format!("导出 GLB 失败：{err:#}");
                        self.state.studio3d.error = Some(msg.clone());
                        task = self.notify_toast(msg, true);
                    }
                }
            }
            Studio3DMessage::ExportObj => {
                let dir = self.state.effective_download_dir();
                let _ = std::fs::create_dir_all(&dir);
                let out = dir.join("quickagent-scene-3d.obj");
                match export_scene_obj_mtl(&self.state.studio3d.scene, &out) {
                    Ok((obj_p, _)) => {
                        let msg = format!("已导出 OBJ/MTL：{obj_p}");
                        self.state.studio3d.notice = Some(msg.clone());
                        self.state.studio3d.error = None;
                        task = self.notify_toast_with_dir(msg, dir);
                    }
                    Err(err) => {
                        let msg = format!("导出 OBJ 失败：{err:#}");
                        self.state.studio3d.error = Some(msg.clone());
                        task = self.notify_toast(msg, true);
                    }
                }
            }
            Studio3DMessage::ExportPng => {
                if self.state.studio3d.exporting_png {
                    return Task::none();
                }
                let scene = self.state.studio3d.scene.clone();
                let dir = self.state.effective_download_dir();
                self.state.studio3d.exporting_png = true;
                self.state.studio3d.error = None;
                self.state.studio3d.notice = Some(format!("正在后台渲染 PNG · {EXPORT_SAMPLES} 次采样…"));
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                            std::fs::create_dir_all(&dir)?;
                            let out = dir.join("quickagent-3d-render.png");
                            let (w, h) = (1600, 900);
                            // A private renderer keeps the software preview mutex free.
                            let rgba = Offscreen3DRenderer::new()?.render_samples(&scene, w, h, EXPORT_SAMPLES)?;
                            image::save_buffer_with_format(
                                &out, &rgba, w, h, image::ColorType::Rgba8, image::ImageFormat::Png,
                            )?;
                            Ok(out)
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| format!("{e:#}")))
                    },
                    |r| Message::Studio3D(Studio3DMessage::PngFinished(r)),
                );
            }
            Studio3DMessage::PngFinished(result) => {
                self.state.studio3d.exporting_png = false;
                return match result {
                    Ok(out) => {
                        let saved = strip_verbatim_prefix(&out.to_string_lossy()).replace('\\', "/");
                        let msg = format!("已导出 1600×900 渲染图（{EXPORT_SAMPLES} 次采样）：{saved}");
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
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.studio3d_get_scene().map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Studio3D(Studio3DMessage::KernelSceneLoaded(r)),
                );
            }
            Studio3DMessage::KernelSceneLoaded(res) => match res {
                Ok(val) => match serde_json::from_value::<qa_3d_core::Scene3D>(val["scene"].clone())
                {
                    Ok(mut scene) => {
                        scene.environment = self.state.studio3d.scene.environment.clone();
                        self.state.studio3d.scene = scene;
                        if let Some(preset) = val["active_preset"].as_str() {
                            self.state.studio3d.active_preset = preset.to_owned();
                        }
                        if let Some(fp) = val["current_file_path"].as_str() {
                            self.state.studio3d.current_file_path = Some(fp.to_owned());
                        }
                        if let Some(notice) = val["notice"].as_str() {
                            self.state.studio3d.notice = Some(notice.to_owned());
                        }
                        self.state.studio3d.error = None;
                    }
                    Err(err) => {
                        self.state.studio3d.error =
                            Some(format!("同步建模工厂场景失败：{err}"));
                    }
                },
                Err(err) => {
                    self.state.studio3d.error = Some(format!("拉取建模工厂场景失败：{err}"));
                }
            },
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
        let _ = app.update(Message::Studio3D(Studio3DMessage::AddPrimitive(
            PrimitiveKind::Torus,
        )));
        assert_eq!(app.state.studio3d.scene.nodes.len(), before + 1);
        let sel_id = app.state.studio3d.scene.selected_id.expect("new torus selected");

        let _ = app.update(Message::Studio3D(Studio3DMessage::NudgePos {
            axis: 0,
            delta: 0.25,
        }));
        let _ = app.update(Message::Studio3D(Studio3DMessage::SetMaterialTex(
            ProceduralTex::WoodOak,
        )));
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
        let _ = app.update(Message::Studio3D(Studio3DMessage::Undo));
        let _ = app.update(Message::Studio3D(Studio3DMessage::Undo));
        let _ = app.update(Message::Studio3D(Studio3DMessage::Undo));
        assert_eq!(app.state.studio3d.scene.nodes.len(), before);

        // Redo brings torus back
        let _ = app.update(Message::Studio3D(Studio3DMessage::Redo));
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
        let _ = app.update(Message::Studio3D(Studio3DMessage::KernelSceneLoaded(Ok(payload))));
        assert_eq!(app.state.studio3d.scene.title, "办公桌重建");
        assert_eq!(app.state.studio3d.scene.nodes.len(), 1);
        assert_eq!(app.state.studio3d.active_preset, "custom");
    }
}

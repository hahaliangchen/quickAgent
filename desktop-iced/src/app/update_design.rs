//! Elm update handler & file I/O for the embedded Design Studio (`.svg` / `.qdesign`).

use crate::QuickAgentApp;
use crate::kernel::{
    chat_assets_dir, pick_local_files_dialog, strip_verbatim_prefix, unique_destination_path,
    workspace_basename,
};
use crate::state::{
    ActiveDock, BezierHandleKind, DesignFileEntry, DesignInspectorTab, DesignLeftTab,
    DesignMessage, DesignRevealAnim, DesignTool, Message, PhotoAdjField,
};
use iced::Task;
use rust_design::{
    DesignDocument, DesignNode, NodeKind, Paint, Rgba8, StrokeStyle, TextAlign,
    TiledBitmap, export_png, export_svg, import_svg, load_qdesign, save_qdesign,
};
use std::path::{Path, PathBuf};

fn scan_design_dir(
    root_path: &Path,
    prefix: Option<&str>,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<DesignFileEntry>,
) {
    if !root_path.is_dir() {
        return;
    }
    let mut walker = ignore::WalkBuilder::new(root_path);
    walker
        .max_depth(Some(6))
        .hidden(true)
        .filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some("node_modules" | "target" | ".git" | "dist" | ".venv" | "__pycache__")
            )
        });
    for entry in walker.build().flatten() {
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "svg" | "qdesign") {
            continue;
        }
        let clean = strip_verbatim_prefix(&path.to_string_lossy()).replace('\\', "/");
        let dedup_key = if cfg!(windows) {
            clean.to_ascii_lowercase()
        } else {
            clean.clone()
        };
        if !seen.insert(dedup_key) {
            continue;
        }
        let base_rel = path
            .strip_prefix(root_path)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| workspace_basename(&clean));
        let rel = match prefix {
            Some(p) => format!("{p}/{base_rel}"),
            None => base_rel,
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(DesignFileEntry {
            name: workspace_basename(&clean),
            path: clean,
            rel_path: rel,
            ext,
            size_bytes,
        });
        if out.len() >= 180 {
            break;
        }
    }
}

fn scan_design_files(root: String) -> Vec<DesignFileEntry> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let chat_dir = chat_assets_dir();
    scan_design_dir(&chat_dir, Some("chat-assets"), &mut seen, &mut out);
    let root_path = PathBuf::from(strip_verbatim_prefix(&root));
    if !root.trim().is_empty() {
        scan_design_dir(&root_path, None, &mut seen, &mut out);
    }
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    out
}

fn load_design_file(path: String) -> Result<(String, DesignDocument), String> {
    let clean = strip_verbatim_prefix(&path).replace('\\', "/");
    let raw = std::fs::read_to_string(&clean).map_err(|e| format!("读取文件失败：{e}"))?;
    let ext = Path::new(&clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let doc = if ext == "qdesign" {
        load_qdesign(&raw).map_err(|e| format!("解析 .qdesign 失败：{e}"))?
    } else {
        import_svg(&raw).map_err(|e| format!("解析 SVG 失败：{e}"))?
    };
    Ok((clean, doc))
}

fn save_design_file(path: String, doc: DesignDocument) -> Result<String, String> {
    let clean = strip_verbatim_prefix(&path);
    let target = PathBuf::from(&clean);
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let content = if ext == "qdesign" {
        save_qdesign(&doc).map_err(|e| format!("序列化 .qdesign 失败：{e}"))?
    } else {
        export_svg(&doc)
    };
    std::fs::write(&target, content.as_bytes()).map_err(|e| format!("写入文件失败：{e}"))?;
    Ok(clean.replace('\\', "/"))
}

fn normalize_design_relpath(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return Err("请输入文件名（如 logo.svg 或 ui.qdesign）".into());
    }
    if trimmed.contains("..") || trimmed.starts_with('/') {
        return Err("新建文件请使用工作区内的相对路径".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".svg") || lower.ends_with(".qdesign") {
        Ok(trimmed)
    } else {
        Ok(format!("{trimmed}.svg"))
    }
}

impl QuickAgentApp {
    pub(super) fn scan_design_files_task(&self) -> Task<Message> {
        let root = self.state.active_workspace();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || scan_design_files(root))
                    .await
                    .unwrap_or_default()
            },
            |files| Message::Design(DesignMessage::FilesScanned(files)),
        )
    }

    pub(super) fn update_design(&mut self, msg: DesignMessage) -> Task<Message> {
        use DesignMessage::*;
        match msg {
            Enter(maybe_path) => {
                self.state.active_dock = ActiveDock::Design;
                self.state.design_studio.error = None;
                let scan = self.scan_design_files_task();
                let load_brushes = if !self.state.design_studio.brushes_loaded {
                    self.load_brush_library_task()
                } else {
                    Task::none()
                };
                if let Some(path) = maybe_path.filter(|p| !p.trim().is_empty()) {
                    let open = self.update_design(OpenFile(path));
                    return Task::batch([scan, load_brushes, open]);
                }
                self.state.design_studio.mark_changed(true);
                Task::batch([scan, load_brushes])
            }
            Exit => {
                self.state.design_studio.release_transient_caches();
                self.state.active_dock = ActiveDock::Office;
                Task::none()
            }
            RefreshFiles => self.scan_design_files_task(),
            FilesScanned(files) => {
                self.state.design_studio.files = files;
                Task::none()
            }
            FilterChanged(v) => {
                self.state.design_studio.filter = v;
                Task::none()
            }
            SetLeftTab(tab) => {
                self.state.design_studio.left_tab = tab;
                Task::none()
            }
            ToggleLeftPanel => {
                self.state.design_studio.show_left_panel =
                    !self.state.design_studio.show_left_panel;
                Task::none()
            }
            ToggleInspector => {
                self.state.design_studio.show_inspector = !self.state.design_studio.show_inspector;
                Task::none()
            }
            SetInspectorTab(tab) => {
                self.state.design_studio.inspector_tab = tab;
                if tab == DesignInspectorTab::SvgSource {
                    if self.state.design_studio.doc.source_script.is_some()
                        && self.state.design_studio.source_editor_dirty
                    {
                        self.state.design_studio.show_source_script_tab = true;
                    }
                    self.state.design_studio.ensure_source_editor_synced();
                }
                Task::none()
            }
            OpenFile(path) => {
                self.state.design_studio.loading = true;
                self.state.design_studio.error = None;
                self.state.design_studio.notice = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || load_design_file(path))
                            .await
                            .unwrap_or_else(|e| Err(format!("加载线程异常：{e}")))
                    },
                    |res| Message::Design(Loaded(res)),
                )
            }
            Loaded(res) => {
                self.state.design_studio.loading = false;
                match res {
                    Ok((path, doc)) => {
                        let name = workspace_basename(&path);
                        self.state.design_studio.apply_document(Some(path), doc);
                        self.state.design_studio.left_tab = DesignLeftTab::Layers;
                        self.state.design_studio.notice = Some(format!("已打开 {name}"));
                    }
                    Err(e) => {
                        self.state.design_studio.error = Some(e);
                    }
                }
                Task::none()
            }
            LoadTemplate(tpl) => {
                let doc = DesignDocument::from_template(tpl);
                let is_proto = tpl == rust_design::DesignTemplate::MobilePrototypeFlow;
                self.state.design_studio.show_template_bar = false;
                self.state.design_studio.apply_document(None, doc);
                if is_proto {
                    self.state.design_studio.zoom = 0.56;
                    self.state.design_studio.focus_doc_center = Some([665.0, 422.0]);
                    self.state.design_studio.pan = [0.0, 0.0];
                    self.state.design_studio.active_screen_id = Some("screen_login".into());
                    self.state.design_studio.workspace_mode = crate::state::DesignWorkspaceMode::Inspect;
                    self.state.design_studio.inspector_tab = DesignInspectorTab::Handoff;
                    self.state.design_studio.selected_id = Some("s1_btn_login".into());
                    self.state.design_studio.selected_ids = vec!["s1_btn_login".into()];
                    self.state.design_studio.notice = Some(
                        "已载入「3屏蓝湖原型」：悬停图层看红线间距/复制代码，点「▶ 演示」体验点击跳转！"
                            .into(),
                    );
                } else {
                    self.state.design_studio.workspace_mode = crate::state::DesignWorkspaceMode::Design;
                    self.state.design_studio.notice = Some(format!("已载入模板：{}", tpl.label()));
                }
                Task::none()
            }
            NewFilePathChanged(v) => {
                self.state.design_studio.new_file_path = v;
                Task::none()
            }
            CreateNewFile => {
                let rel = match normalize_design_relpath(&self.state.design_studio.new_file_path) {
                    Ok(r) => r,
                    Err(e) => {
                        self.state.design_studio.error = Some(e);
                        return Task::none();
                    }
                };
                let ws = self.state.active_workspace();
                if ws.trim().is_empty() {
                    self.state.design_studio.error = Some("请先选择一个工作区再新建文件".into());
                    return Task::none();
                }
                let full = PathBuf::from(strip_verbatim_prefix(&ws)).join(&rel);
                let full_str = strip_verbatim_prefix(&full.to_string_lossy()).replace('\\', "/");
                let doc = self.state.design_studio.doc.clone();
                self.state.design_studio.saving = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || save_design_file(full_str, doc))
                            .await
                            .unwrap_or_else(|e| Err(format!("保存线程异常：{e}")))
                    },
                    |res| Message::Design(Saved(res)),
                )
            }
            Save => {
                let target = if let Some(p) = self.state.design_studio.current_path.clone() {
                    p
                } else {
                    return self.update_design(CreateNewFile);
                };
                let doc = self.state.design_studio.doc.clone();
                self.state.design_studio.saving = true;
                self.state.design_studio.error = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || save_design_file(target, doc))
                            .await
                            .unwrap_or_else(|e| Err(format!("保存线程异常：{e}")))
                    },
                    |res| Message::Design(Saved(res)),
                )
            }
            Saved(res) => {
                self.state.design_studio.saving = false;
                match res {
                    Ok(path) => {
                        let name = workspace_basename(&path);
                        self.state.design_studio.current_path = Some(path);
                        self.state.design_studio.dirty = false;
                        self.state.design_studio.notice = Some(format!("已保存 {name}"));
                        return self.scan_design_files_task();
                    }
                    Err(e) => {
                        self.state.design_studio.error = Some(e);
                    }
                }
                Task::none()
            }
            ExportPng(scale) => {
                let doc = self.state.design_studio.doc.clone();
                let base_name = self
                    .state
                    .design_studio
                    .display_title()
                    .trim_end_matches(".svg")
                    .trim_end_matches(".qdesign")
                    .to_owned();
                let filename = if scale >= 1.9 {
                    format!("{base_name}@2x.png")
                } else {
                    format!("{base_name}.png")
                };
                let target_dir = self.state.effective_download_dir();
                let write_res = export_png(&doc, scale).and_then(|bytes| {
                    std::fs::create_dir_all(&target_dir)?;
                    let dst = unique_destination_path(&target_dir, &filename);
                    std::fs::write(&dst, &bytes)?;
                    Ok(dst)
                });
                match write_res {
                    Ok(saved) => {
                        let clean = strip_verbatim_prefix(&saved.to_string_lossy());
                        let name = workspace_basename(&clean);
                        let dir_label = workspace_basename(&target_dir.to_string_lossy());
                        self.state.design_studio.notice =
                            Some(format!("已导出 PNG 至 {dir_label}/{name}"));
                        self.notify_toast_with_dir(
                            format!("已导出到 {dir_label}/{name}"),
                            target_dir,
                        )
                    }
                    Err(e) => {
                        self.state.design_studio.error = Some(format!("导出 PNG 失败：{e:#}"));
                        Task::none()
                    }
                }
            }
            ExportSvgDownload => {
                let svg = export_svg(&self.state.design_studio.doc);
                let base_name = self
                    .state
                    .design_studio
                    .display_title()
                    .trim_end_matches(".svg")
                    .trim_end_matches(".qdesign")
                    .to_owned();
                let filename = format!("{base_name}.svg");
                let target_dir = self.state.effective_download_dir();
                let write_res: Result<std::path::PathBuf, std::io::Error> = (|| {
                    std::fs::create_dir_all(&target_dir)?;
                    let dst = unique_destination_path(&target_dir, &filename);
                    std::fs::write(&dst, svg.as_bytes())?;
                    Ok(dst)
                })();
                match write_res {
                    Ok(saved) => {
                        let clean = strip_verbatim_prefix(&saved.to_string_lossy());
                        let name = workspace_basename(&clean);
                        let dir_label = workspace_basename(&target_dir.to_string_lossy());
                        self.state.design_studio.notice =
                            Some(format!("已下载 SVG 至 {dir_label}/{name}"));
                        self.notify_toast_with_dir(
                            format!("已下载到 {dir_label}/{name}"),
                            target_dir,
                        )
                    }
                    Err(e) => {
                        self.state.design_studio.error = Some(format!("下载 SVG 失败：{e}"));
                        Task::none()
                    }
                }
            }
            SvgSourceChanged(v) => {
                self.state.design_studio.svg_source_draft = v;
                Task::none()
            }
            ApplySvgSource => {
                let raw = self.state.design_studio.svg_source_draft.clone();
                match import_svg(&raw) {
                    Ok(parsed) => {
                        self.state.design_studio.push_undo();
                        self.state.design_studio.doc = parsed;
                        self.state.design_studio.ensure_valid_selection();
                        self.state.design_studio.mark_changed(true);
                        self.state.design_studio.notice = Some("已从 SVG 源码更新画布".into());
                    }
                    Err(e) => {
                        self.state.design_studio.error = Some(format!("SVG 解析失败：{e:#}"));
                    }
                }
                Task::none()
            }
            CopySvgSource => {
                let svg = crate::views::office::format_pretty_svg(&export_svg(
                    &self.state.design_studio.doc,
                ));
                self.update(Message::CopyToClipboard(svg, "已复制格式化 SVG 源码".into()))
            }
            SourceEditorAction(action) => {
                // Read-only navigation, selection, and clipboard copy using QuickAgent's native editor core.
                if !action.is_edit() {
                    self.state.design_studio.source_editor.perform(action);
                }
                Task::none()
            }
            OpenSourceInMainEditor => {
                let ws_root = strip_verbatim_prefix(&self.state.active_workspace()).replace('\\', "/");
                let show_script = self.state.design_studio.show_source_script_tab;
                let target_path: Result<String, String> = if show_script {
                    if let Some(script) = self.state.design_studio.doc.source_script.clone() {
                        let existing = script.path.as_deref().and_then(|raw| {
                            let p = std::path::PathBuf::from(raw);
                            if p.is_absolute() && p.exists() {
                                Some(p)
                            } else {
                                let joined = std::path::Path::new(&ws_root).join(raw);
                                joined.exists().then_some(joined)
                            }
                        });
                        if let Some(found) = existing {
                            Ok(strip_verbatim_prefix(&found.to_string_lossy()).replace('\\', "/"))
                        } else {
                            let dir = std::path::Path::new(&ws_root)
                                .join(".quickagent")
                                .join("design-source");
                            let base = self
                                .state
                                .design_studio
                                .display_title()
                                .trim_end_matches(".svg")
                                .trim_end_matches(".qdesign")
                                .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
                            let dst = dir.join(format!("{base}.{}", script.file_extension()));
                            std::fs::create_dir_all(&dir)
                                .and_then(|()| std::fs::write(&dst, script.code.as_bytes()))
                                .map(|()| {
                                    strip_verbatim_prefix(&dst.to_string_lossy()).replace('\\', "/")
                                })
                                .map_err(|e| format!("写入源码缓存失败：{e}"))
                        }
                    } else {
                        Err("当前画稿尚未绑定过程脚本".into())
                    }
                } else if let Some(cur) = self.state.design_studio.current_path.clone()
                    && cur.to_ascii_lowercase().ends_with(".svg")
                    && std::path::Path::new(&cur).exists()
                {
                    Ok(strip_verbatim_prefix(&cur).replace('\\', "/"))
                } else {
                    let dir = std::path::Path::new(&ws_root)
                        .join(".quickagent")
                        .join("design-source");
                    let base = self
                        .state
                        .design_studio
                        .display_title()
                        .trim_end_matches(".svg")
                        .trim_end_matches(".qdesign")
                        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
                    let dst = dir.join(format!("{base}.svg"));
                    let svg = crate::views::office::format_pretty_svg(&export_svg(
                        &self.state.design_studio.doc,
                    ));
                    std::fs::create_dir_all(&dir)
                        .and_then(|()| std::fs::write(&dst, svg.as_bytes()))
                        .map(|()| strip_verbatim_prefix(&dst.to_string_lossy()).replace('\\', "/"))
                        .map_err(|e| format!("写入 SVG 缓存失败：{e}"))
                };

                match target_path {
                    Ok(path) => {
                        self.state.active_dock = ActiveDock::Workbench;
                        self.update(Message::PreviewFile(path))
                    }
                    Err(err) => {
                        self.state.design_studio.notice = Some(err);
                        Task::none()
                    }
                }
            }

            // Viewport & Tools
            SelectTool(tool) => {
                if self.state.design_studio.tool == DesignTool::Pen
                    && tool != DesignTool::Pen
                    && self.state.design_studio.pen_draft.len() >= 2
                {
                    let _ = self.update_design(PenFinish { closed: false });
                }
                if self.state.design_studio.tool == DesignTool::Crop && tool != DesignTool::Crop {
                    self.state.design_studio.crop_rect_draft = None;
                }
                if tool == DesignTool::Crop {
                    return self.design_start_layer_crop();
                }
                self.state.design_studio.tool = tool;
                if matches!(tool, DesignTool::Brush | DesignTool::Eraser) {
                    self.state.design_studio.ensure_active_raster_layer();
                    self.state.design_studio.inspector_tab = DesignInspectorTab::Brushes;
                    self.state.design_studio.show_inspector = true;
                } else if tool == DesignTool::LassoFill {
                    self.state.design_studio.ensure_active_raster_layer();
                    self.state.design_studio.inspector_tab = DesignInspectorTab::RegionFill;
                    self.state.design_studio.show_inspector = true;
                }
                Task::none()
            }
            ZoomIn => {
                self.state.design_studio.zoom = (self.state.design_studio.zoom * 1.25).clamp(0.15, 8.0);
                Task::none()
            }
            ZoomOut => {
                self.state.design_studio.zoom = (self.state.design_studio.zoom / 1.25).clamp(0.15, 8.0);
                Task::none()
            }
            ZoomReset => {
                self.state.design_studio.zoom = 1.0;
                self.state.design_studio.pan = [0.0, 0.0];
                self.state.design_studio.focus_doc_center = None;
                Task::none()
            }
            PanDelta(dx, dy) => {
                self.state.design_studio.pan[0] += dx;
                self.state.design_studio.pan[1] += dy;
                Task::none()
            }
            SetArtboardPreset(preset) => {
                self.state.design_studio.push_undo();
                let (w, h) = preset.size();
                self.state.design_studio.doc.artboard.width = w;
                self.state.design_studio.doc.artboard.height = h;
                self.state.design_studio.doc.artboard.name = preset.label().to_owned();
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            ArtboardBgHexChanged(v) => {
                self.state.design_studio.artboard_bg_input = v.clone();
                if let Some(color) = Rgba8::from_hex(&v) {
                    self.state.design_studio.push_undo();
                    self.state.design_studio.doc.artboard.background = color;
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ApplyArtboardBg(color) => {
                self.state.design_studio.push_undo();
                self.state.design_studio.doc.artboard.background = color;
                self.state.design_studio.mark_changed(false);
                Task::none()
            }

            // Layer operations & multi-selection
            SelectNode(id) => {
                self.state.design_studio.set_single_selection(id);
                Task::none()
            }
            ToggleSelectNode(id) => self.design_toggle_select(id),
            SetMultiSelection(ids) => self.design_set_multi_selection(ids),
            SelectAllLayers => self.design_select_all(),
            CopySelected => self.design_copy_selected(),
            PasteClipboard => self.design_paste_clipboard(),
            BringToFront => self.design_reorder_selected("front"),
            SendToBack => self.design_reorder_selected("back"),
            BringForward => self.design_reorder_selected("forward"),
            SendBackward => self.design_reorder_selected("backward"),
            ToggleClippingMask(id) => self.design_toggle_clipping_mask(id),
            MoveSelectedNodes { dx, dy, commit_undo } => self.design_move_selected(dx, dy, commit_undo),
            AltCloneSelectedAndMove { dx, dy } => self.design_alt_clone_and_move(dx, dy),
            ResizeSelectedGroup { orig_union, new_union, snapshots, commit_undo } => {
                self.design_resize_selected_group(orig_union, new_union, snapshots, commit_undo)
            }
            NudgeSelected { dx, dy } => self.design_move_selected(dx, dy, true),
            FlipSelectedHorizontal => self.design_flip_selected(true),
            FlipSelectedVertical => self.design_flip_selected(false),
            DistributeSelected { horizontal } => self.design_distribute_selected(horizontal),
            StartLayerCrop => self.design_start_layer_crop(),
            UpdateCropDraft(rect) => {
                self.state.design_studio.crop_rect_draft = Some(rect);
                Task::none()
            }
            ApplyCropDraft => self.design_apply_crop_draft(),
            CancelCropDraft => {
                if self
                    .state
                    .design_studio
                    .active_selection
                    .as_ref()
                    .is_some_and(|s| !s.is_empty())
                {
                    return self.handle_design_poster(crate::state::DesignPosterMsg::ClearSelection);
                }
                if self.state.design_studio.tool == DesignTool::Crop {
                    self.state.design_studio.crop_rect_draft = None;
                    self.state.design_studio.tool = DesignTool::Select;
                } else if !self.state.design_studio.pen_draft.is_empty() {
                    self.state.design_studio.pen_draft.clear();
                } else {
                    self.state.design_studio.set_single_selection(None);
                }
                Task::none()
            }
            ClearLayerCrop(id) => self.design_clear_layer_crop(id),
            ToggleLockAspectRatio => {
                self.state.design_studio.lock_aspect_ratio = !self.state.design_studio.lock_aspect_ratio;
                Task::none()
            }
            AddRect => {
                self.state.design_studio.push_undo();
                let aw = self.state.design_studio.doc.artboard.width;
                let ah = self.state.design_studio.doc.artboard.height;
                let n = self.state.design_studio.doc.layers.len() + 1;
                let node = DesignNode::new(
                    format!("矩形卡片 {n}"),
                    NodeKind::Rect {
                        x: (aw - 180.0) * 0.5,
                        y: (ah - 120.0) * 0.5,
                        width: 180.0,
                        height: 120.0,
                        radius: 16.0,
                        fill: Paint::solid(self.state.design_studio.active_fill),
                        stroke: Some(StrokeStyle::new(
                            self.state.design_studio.active_stroke,
                            self.state.design_studio.active_stroke_width,
                        )),
                    },
                );
                let id = node.id.clone();
                self.state.design_studio.doc.layers.push(node);
                self.state.design_studio.set_single_selection(Some(id));
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            AddEllipse => {
                self.state.design_studio.push_undo();
                let aw = self.state.design_studio.doc.artboard.width;
                let ah = self.state.design_studio.doc.artboard.height;
                let n = self.state.design_studio.doc.layers.len() + 1;
                let node = DesignNode::new(
                    format!("椭圆 {n}"),
                    NodeKind::Ellipse {
                        x: (aw - 140.0) * 0.5,
                        y: (ah - 140.0) * 0.5,
                        width: 140.0,
                        height: 140.0,
                        fill: Paint::solid(self.state.design_studio.active_fill),
                        stroke: None,
                    },
                );
                let id = node.id.clone();
                self.state.design_studio.doc.layers.push(node);
                self.state.design_studio.set_single_selection(Some(id));
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            AddText => {
                self.state.design_studio.push_undo();
                let aw = self.state.design_studio.doc.artboard.width;
                let ah = self.state.design_studio.doc.artboard.height;
                let n = self.state.design_studio.doc.layers.len() + 1;
                let node = DesignNode::new(
                    format!("文本 {n}"),
                    NodeKind::Text {
                        x: (aw - 200.0) * 0.5,
                        y: (ah - 32.0) * 0.5,
                        width: 200.0,
                        height: 36.0,
                        content: "双击或右侧编辑文本".into(),
                        font_size: 20.0,
                        bold: true,
                        color: Rgba8::BLACK,
                        align: TextAlign::Left,
                    },
                );
                let id = node.id.clone();
                self.state.design_studio.doc.layers.push(node);
                self.state.design_studio.set_single_selection(Some(id));
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            AddRasterLayer => {
                self.state.design_studio.push_undo();
                let count = self
                    .state
                    .design_studio
                    .doc
                    .layers
                    .iter()
                    .filter(|n| n.is_raster())
                    .count()
                    + 1;
                let node = DesignNode::new(
                    format!("位图图层 {count}"),
                    NodeKind::Raster {
                        bitmap: TiledBitmap::new(),
                    },
                );
                let id = node.id.clone();
                self.state.design_studio.doc.layers.push(node);
                self.state.design_studio.set_single_selection(Some(id));
                self.state.design_studio.tool = DesignTool::Brush;
                self.state.design_studio.mark_changed(true);
                Task::none()
            }
            DuplicateSelected => self.design_duplicate_selected_multi(),
            DeleteSelected => {
                if self.state.design_studio.tool == DesignTool::DirectSelect
                    && let Some((id, idx)) = self.state.design_studio.selected_anchor.clone()
                {
                    let can_del_anchor = self
                        .state
                        .design_studio
                        .doc
                        .find_node(&id)
                        .is_some_and(|n| {
                            !n.locked
                                && matches!(&n.kind, NodeKind::Path { points, .. } if points.len() > 2 && idx < points.len())
                        });
                    if can_del_anchor {
                        return self.design_delete_bezier_point(id, idx);
                    }
                }
                self.design_delete_selected_multi()
            }
            MoveLayerUp(id) => {
                if let Some(pos) = self
                    .state
                    .design_studio
                    .doc
                    .layers
                    .iter()
                    .position(|n| n.id == id)
                    && pos + 1 < self.state.design_studio.doc.layers.len()
                {
                    self.state.design_studio.push_undo();
                    self.state.design_studio.doc.layers.swap(pos, pos + 1);
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            MoveLayerDown(id) => {
                if let Some(pos) = self
                    .state
                    .design_studio
                    .doc
                    .layers
                    .iter()
                    .position(|n| n.id == id)
                    && pos > 0
                {
                    self.state.design_studio.push_undo();
                    self.state.design_studio.doc.layers.swap(pos, pos - 1);
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ToggleVisible(id) => {
                self.state.design_studio.push_undo();
                if let Some(node) = self.state.design_studio.doc.find_node_mut(&id) {
                    node.visible = !node.visible;
                }
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            ToggleLocked(id) => {
                self.state.design_studio.push_undo();
                if let Some(node) = self.state.design_studio.doc.find_node_mut(&id) {
                    node.locked = !node.locked;
                }
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            RenameSelected(name) => {
                if let Some(node) = self.state.design_studio.selected_node_mut() {
                    node.name = name;
                    self.state.design_studio.dirty = true;
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }

            // Canvas interactions
            CreateShapeFromDrag { tool, start, end } => {
                let x = start[0].min(end[0]);
                let y = start[1].min(end[1]);
                let w = (end[0] - start[0]).abs();
                let h = (end[1] - start[1]).abs();
                let (w, h) = if w < 6.0 && h < 6.0 {
                    (140.0, 96.0)
                } else {
                    (w.max(8.0), h.max(8.0))
                };
                self.state.design_studio.push_undo();
                let n = self.state.design_studio.doc.layers.len() + 1;
                let fill = Paint::solid(self.state.design_studio.active_fill);
                let stroke = Some(StrokeStyle::new(
                    self.state.design_studio.active_stroke,
                    self.state.design_studio.active_stroke_width,
                ));
                let node = match tool {
                    DesignTool::Rect => DesignNode::new(
                        format!("矩形 {n}"),
                        NodeKind::Rect { x, y, width: w, height: h, radius: 12.0, fill, stroke },
                    ),
                    DesignTool::Ellipse => DesignNode::new(
                        format!("椭圆 {n}"),
                        NodeKind::Ellipse { x, y, width: w, height: h, fill, stroke },
                    ),
                    DesignTool::Line => DesignNode::new(
                        format!("直线 {n}"),
                        NodeKind::Line {
                            x1: start[0],
                            y1: start[1],
                            x2: if (end[0] - start[0]).hypot(end[1] - start[1]) < 4.0 {
                                start[0] + 120.0
                            } else {
                                end[0]
                            },
                            y2: end[1],
                            stroke: StrokeStyle::new(
                                self.state.design_studio.active_fill,
                                self.state.design_studio.active_stroke_width.max(2.0),
                            ),
                        },
                    ),
                    DesignTool::Text => DesignNode::new(
                        format!("文本 {n}"),
                        NodeKind::Text {
                            x: start[0],
                            y: start[1],
                            width: w.max(140.0),
                            height: 36.0,
                            content: "新文本".into(),
                            font_size: 20.0,
                            bold: false,
                            color: Rgba8::BLACK,
                            align: TextAlign::Left,
                        },
                    ),
                    _ => return Task::none(),
                };
                let id = node.id.clone();
                self.state.design_studio.doc.layers.push(node);
                self.state.design_studio.set_single_selection(Some(id));
                self.state.design_studio.tool = DesignTool::Select;
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            MoveNode { id, dx, dy, commit_undo } => {
                if commit_undo {
                    self.state.design_studio.push_undo();
                }
                if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                    && !node.locked
                {
                    let shift_cached = node.is_raster() || node.is_image();
                    node.translate(dx, dy);
                    if shift_cached
                        && let Some(tex) = self.state.design_studio.raster_textures.get_mut(&id)
                    {
                        tex.x += dx;
                        tex.y += dy;
                    }
                }
                self.state.design_studio.dirty = true;
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            ResizeNode { id, bounds, commit_undo } => {
                if commit_undo {
                    self.state.design_studio.push_undo();
                }
                if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                    && !node.locked
                {
                    node.set_bounds(bounds[0], bounds[1], bounds[2], bounds[3]);
                }
                self.state.design_studio.dirty = true;
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            UpdateBezierPoint { id, index, handle, pos, break_tangent, commit_undo } => {
                if commit_undo {
                    self.state.design_studio.push_undo();
                }
                if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                    && !node.locked
                    && let NodeKind::Path { points, .. } = &mut node.kind
                    && let Some(pt) = points.get_mut(index)
                {
                    let mirror_opposite = |anchor: [f32; 2], moved_h: [f32; 2], opp: Option<[f32; 2]>| -> Option<[f32; 2]> {
                        let opp_h = opp?;
                        let vx = moved_h[0] - anchor[0];
                        let vy = moved_h[1] - anchor[1];
                        let vlen = vx.hypot(vy);
                        if vlen < 1e-3 {
                            return Some(opp_h);
                        }
                        let opp_len = (opp_h[0] - anchor[0]).hypot(opp_h[1] - anchor[1]).max(1.0);
                        Some([
                            anchor[0] - (vx / vlen) * opp_len,
                            anchor[1] - (vy / vlen) * opp_len,
                        ])
                    };
                    match handle {
                        BezierHandleKind::Anchor => {
                            if break_tangent {
                                // Alt+drag on an anchor pulls out symmetric tangent handles
                                // (Illustrator Anchor Point Converter behavior).
                                let a = pt.anchor;
                                pt.handle_out = Some(pos);
                                pt.handle_in = Some([2.0 * a[0] - pos[0], 2.0 * a[1] - pos[1]]);
                            } else {
                                let dx = pos[0] - pt.anchor[0];
                                let dy = pos[1] - pt.anchor[1];
                                pt.anchor = pos;
                                if let Some(h) = &mut pt.handle_in {
                                    h[0] += dx;
                                    h[1] += dy;
                                }
                                if let Some(h) = &mut pt.handle_out {
                                    h[0] += dx;
                                    h[1] += dy;
                                }
                            }
                        }
                        BezierHandleKind::In => {
                            pt.handle_in = Some(pos);
                            if !break_tangent {
                                pt.handle_out = mirror_opposite(pt.anchor, pos, pt.handle_out);
                            }
                        }
                        BezierHandleKind::Out => {
                            pt.handle_out = Some(pos);
                            if !break_tangent {
                                pt.handle_in = mirror_opposite(pt.anchor, pos, pt.handle_in);
                            }
                        }
                    }
                }
                self.state.design_studio.dirty = true;
                self.state.design_studio.mark_changed(false);
                Task::none()
            }
            PenAddPoint { anchor, handle_in, handle_out } => {
                self.design_pen_add_point(anchor, handle_in, handle_out)
            }
            PenCutLastHandleOut => self.design_pen_cut_last_handle_out(),
            InsertBezierPoint { id, seg_index, t } => {
                self.design_insert_bezier_point(id, seg_index, t)
            }
            DeleteBezierPoint { id, index } => self.design_delete_bezier_point(id, index),
            SelectBezierAnchor(anchor) => {
                self.state.design_studio.selected_anchor = anchor;
                Task::none()
            }
            BendBezierSegment { id, seg_index, t, delta, commit_undo } => {
                self.design_bend_bezier_segment(id, seg_index, t, delta, commit_undo)
            }
            PenFinish { closed } => self.design_pen_finish(closed),
            PenCancel => self.design_pen_cancel(),
            SetPenMode(mode) => {
                self.state.design_studio.pen_mode = mode;
                self.state.design_studio.notice = Some(format!("钢笔模式：{}", mode.label()));
                Task::none()
            }
            TogglePenRubberBand => {
                self.state.design_studio.pen_rubber_band = !self.state.design_studio.pen_rubber_band;
                self.state.design_studio.canvas_revision =
                    self.state.design_studio.canvas_revision.wrapping_add(1);
                Task::none()
            }
            TogglePenAutoAddDelete => {
                self.state.design_studio.pen_auto_add_delete =
                    !self.state.design_studio.pen_auto_add_delete;
                Task::none()
            }
            PenUpdateDraftPoint {
                is_work_path,
                index,
                handle,
                pos,
                break_tangent,
            } => self.design_pen_update_draft_point(is_work_path, index, handle, pos, break_tangent),
            PenPathToSelection => self.design_pen_path_to_selection(),
            SelectionCopyToNewLayer => self.design_selection_copy_to_new_layer(),
            PenStrokeWorkPath => self.design_pen_stroke_work_path(),
            PenFillWorkPath => self.design_pen_fill_work_path(),
            PenWorkPathToShape => self.design_pen_work_path_to_shape(),
            ClearWorkPath => self.design_clear_work_path(),
            CommitPencilStroke(raw) => {
                self.state.design_studio.commit_pencil_points(&raw);
                Task::none()
            }
            CommitRasterStroke { points, erase } => {
                self.handle_commit_raster_stroke_poster(points, erase)
            }

            // Inspector properties
            SetFillColor(color) => {
                self.state.design_studio.active_fill = color;
                self.state.design_studio.brush_color = color;
                self.state.design_studio.hsv = crate::state::rgb_to_hsv(color);
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { fill, .. }
                            | NodeKind::Ellipse { fill, .. }
                            | NodeKind::Path { fill, .. } => *fill = Paint::solid(color),
                            NodeKind::Text { color: c, .. } => *c = color,
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetFillNone => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { fill, .. }
                            | NodeKind::Ellipse { fill, .. }
                            | NodeKind::Path { fill, .. } => *fill = Paint::None,
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ToggleLinearGradient => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    let base = self.state.design_studio.active_fill;
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { fill, .. }
                            | NodeKind::Ellipse { fill, .. }
                            | NodeKind::Path { fill, .. } => {
                                *fill = match fill {
                                    Paint::LinearGradient { from, .. } => Paint::solid(*from),
                                    _ => Paint::LinearGradient {
                                        start: [0.0, 0.0],
                                        end: [1.0, 1.0],
                                        from: base,
                                        to: Rgba8::rgb(
                                            base.r.saturating_sub(40),
                                            base.g.saturating_sub(50),
                                            base.b.saturating_add(45),
                                        ),
                                    },
                                };
                            }
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            FillHexChanged(v) => {
                self.state.design_studio.fill_hex_input = v;
                Task::none()
            }
            ApplyFillHex => {
                let raw = self.state.design_studio.fill_hex_input.clone();
                if let Some(color) = Rgba8::from_hex(&raw) {
                    return self.update_design(SetFillColor(color));
                }
                Task::none()
            }
            SetStrokeColor(color) => {
                self.state.design_studio.active_stroke = color;
                self.state.design_studio.secondary_hsv = crate::state::rgb_to_hsv(color);
                self.state.design_studio.stroke_hex_input = color.to_hex();
                let width = self.state.design_studio.active_stroke_width.max(1.5);
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { stroke, .. }
                            | NodeKind::Ellipse { stroke, .. }
                            | NodeKind::Path { stroke, .. } => {
                                if let Some(st) = stroke {
                                    st.color = color;
                                } else {
                                    *stroke = Some(StrokeStyle::new(color, width));
                                }
                            }
                            NodeKind::Line { stroke, .. } => stroke.color = color,
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetStrokeNone => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { stroke, .. }
                            | NodeKind::Ellipse { stroke, .. }
                            | NodeKind::Path { stroke, .. } => *stroke = None,
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            StrokeHexChanged(v) => {
                self.state.design_studio.stroke_hex_input = v;
                Task::none()
            }
            ApplyStrokeHex => {
                let raw = self.state.design_studio.stroke_hex_input.clone();
                if let Some(color) = Rgba8::from_hex(&raw) {
                    return self.update_design(SetStrokeColor(color));
                }
                Task::none()
            }
            AdjustStrokeWidth(delta) => {
                self.state.design_studio.active_stroke_width =
                    (self.state.design_studio.active_stroke_width + delta).clamp(0.5, 40.0);
                let fallback_color = self.state.design_studio.active_stroke;
                let fallback_w = self.state.design_studio.active_stroke_width;
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { stroke, .. }
                            | NodeKind::Ellipse { stroke, .. }
                            | NodeKind::Path { stroke, .. } => {
                                if let Some(st) = stroke {
                                    st.width = (st.width + delta).clamp(0.5, 40.0);
                                } else {
                                    *stroke = Some(StrokeStyle::new(fallback_color, fallback_w));
                                }
                            }
                            NodeKind::Line { stroke, .. } => {
                                stroke.width = (stroke.width + delta).clamp(0.5, 40.0);
                            }
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ToggleStrokeDashed => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { stroke: Some(st), .. }
                            | NodeKind::Ellipse { stroke: Some(st), .. }
                            | NodeKind::Path { stroke: Some(st), .. }
                            | NodeKind::Line { stroke: st, .. } => {
                                st.dashed = !st.dashed;
                            }
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            AdjustCornerRadius(delta) => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut()
                        && let NodeKind::Rect { radius, .. } = &mut node.kind
                    {
                        *radius = (*radius + delta).clamp(0.0, 200.0);
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            AdjustOpacity(delta) => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        node.opacity = (node.opacity + delta).clamp(0.05, 1.0);
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetBlendMode(mode) => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        node.blend_mode = mode;
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetTextContent(text) => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut()
                        && let NodeKind::Text { content, .. } = &mut node.kind
                    {
                        *content = text;
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            AdjustFontSize(delta) => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut()
                        && let NodeKind::Text { font_size, .. } = &mut node.kind
                    {
                        *font_size = (*font_size + delta).clamp(8.0, 144.0);
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ToggleTextBold => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut()
                        && let NodeKind::Text { bold, .. } = &mut node.kind
                    {
                        *bold = !*bold;
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetTextAlign(a) => {
                if self.state.design_studio.selected_node().is_some() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.selected_node_mut()
                        && let NodeKind::Text { align, .. } = &mut node.kind
                    {
                        *align = a;
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            AlignSelected(align) => self.design_align_selected_multi(align),

            // Brush controls & Krita brush presets
            SelectBrushPreset(preset) => {
                self.state.design_studio.apply_brush_preset(preset);
                self.state.design_studio.ensure_active_raster_layer();
                self.state.design_studio.notice =
                    Some(format!("已切换笔刷：{}（{}）", preset.label(), preset.subtitle()));
                Task::none()
            }
            LoadBrushLibrary => self.load_brush_library_task(),
            BrushLibraryLoaded(brushes) => {
                self.state.design_studio.brushes_loaded = true;
                self.state.design_studio.imported_brushes = brushes;
                Task::none()
            }
            ImportBrushPack => self.handle_import_brush_pack(),
            BrushPackImported(res) => match res {
                Ok((added, all)) => {
                    self.state.design_studio.brushes_loaded = true;
                    self.state.design_studio.imported_brushes = all;
                    if added > 0 {
                        let note = format!("已导入 {added} 支 Krita / PS 笔刷并安装至笔刷库");
                        self.state.design_studio.notice = Some(note.clone());
                        self.notify_toast(note, false)
                    } else {
                        Task::none()
                    }
                }
                Err(e) => {
                    self.state.design_studio.error = Some(e.clone());
                    self.notify_toast(e, true)
                }
            },
            SelectImportedBrush(id) => self.handle_select_imported_brush(id),
            SetBrushColor(color) => {
                self.state.design_studio.brush_color = color;
                self.state.design_studio.active_fill = color;
                self.state.design_studio.hsv = crate::state::rgb_to_hsv(color);
                Task::none()
            }
            SetBrushRadius(r) => {
                let clamped = r.clamp(1.0, 96.0);
                self.state.design_studio.brush_radius = clamped;
                self.state.design_studio.brush.radius = clamped;
                Task::none()
            }
            SetBrushHardness(h) => {
                let clamped = h.clamp(0.0, 1.0);
                self.state.design_studio.brush_hardness = clamped;
                self.state.design_studio.brush.hardness = clamped;
                Task::none()
            }
            SetBrushOpacity(op) => {
                self.state.design_studio.brush.opacity = op.clamp(0.05, 1.0);
                Task::none()
            }
            SetBrushSpacing(sp) => {
                self.state.design_studio.brush.spacing = sp.clamp(0.08, 2.5);
                Task::none()
            }
            SetBrushRoundness(rn) => {
                self.state.design_studio.brush.roundness = rn.clamp(0.15, 1.0);
                Task::none()
            }
            SetBrushAngle(ang) => {
                self.state.design_studio.brush.angle_deg = ang.clamp(-90.0, 90.0);
                Task::none()
            }
            SetBrushTurn(deg) => {
                self.state.design_studio.brush.turn_deg = deg.clamp(-180.0, 180.0);
                Task::none()
            }
            SetBrushFlow(profile) => {
                self.state.design_studio.brush.flow = profile;
                Task::none()
            }
            SetBrushGrain(gr) => {
                self.state.design_studio.brush.grain = gr.clamp(0.0, 1.0);
                Task::none()
            }
            SetBrushScatter(sc) => {
                self.state.design_studio.brush.scatter = sc.clamp(0.0, 2.5);
                Task::none()
            }
            SelectWatercolorStyle(style) => {
                let st = &mut self.state.design_studio;
                style.apply(&mut st.brush);
                st.notice = Some(format!("水彩材质：{}", style.label()));
                Task::none()
            }
            SetWatercolorTexture(texture) => {
                self.state.design_studio.brush.watercolor = texture.normalized();
                Task::none()
            }
            SetBrushWetMix(wm) => { self.state.design_studio.brush.wet_mix = wm.clamp(0.0, 1.0); Task::none() }
            SetBrushWaterLoad(wl) => { self.state.design_studio.brush.water_load = wl.clamp(0.0, 1.0); Task::none() }
            SetBrushPigmentDepletion(pd) => { self.state.design_studio.brush.pigment_depletion = pd.clamp(0.0, 1.0); Task::none() }
            SetBrushHueJitter(hj) => { self.state.design_studio.brush.hue_jitter = hj.clamp(0.0, 30.0); Task::none() }
            SetBrushDryEdge(de) => { self.state.design_studio.brush.dry_edge = de.clamp(0.0, 1.0); Task::none() }
            SetLayerBlur(v) => self.handle_layer_filter_change(|fl| fl.blur_px = v.clamp(0.0, 48.0)),
            SetLayerBloom(v) => {
                self.handle_layer_filter_change(|fl| fl.bloom_strength = v.clamp(0.0, 1.6))
            }
            SetLayerMotionBlur(v) => {
                self.handle_layer_filter_change(|fl| fl.motion_blur_px = v.clamp(0.0, 48.0))
            }
            SetLayerChromaticAberration(v) => self
                .handle_layer_filter_change(|fl| fl.chromatic_aberration_px = v.clamp(0.0, 10.0)),
            ResetLayerFilters => {
                self.handle_layer_filter_change(|fl| *fl = rust_design::LayerFilters::default())
            }
            Poster(msg) => self.handle_design_poster(msg),
            CommitLassoFill(points) => self.handle_commit_lasso_fill(points),
            PickColorAt(pt) => self.handle_pick_color_at(pt),
            ConvertSelectedToPath => self.handle_convert_selected_to_path(),
            SubtractTopShape => self.handle_subtract_top_shape(),
            ToggleBezierAnchorSmooth { id, index } => {
                self.handle_toggle_bezier_anchor_smooth(id, index)
            }
            SetBrushStabilizer(v) => {
                self.state.design_studio.brush_stabilizer = v.clamp(0.0, 1.0);
                Task::none()
            }
            ToggleMirrorView => self.handle_toggle_mirror_view(),
            PickReferenceImage => self.handle_pick_reference_image(),
            ReferenceImageLoaded(res) => self.handle_reference_image_loaded(res),
            ToggleReferencePanel => {
                let r = &mut self.state.design_studio.ref_image;
                if r.color_handle.is_none() {
                    return self.handle_pick_reference_image();
                }
                r.open = !r.open;
                Task::none()
            }
            ToggleReferenceGrayscale => {
                self.state.design_studio.ref_image.grayscale =
                    !self.state.design_studio.ref_image.grayscale;
                Task::none()
            }
            ToggleReferenceGrid => {
                self.state.design_studio.ref_image.show_grid =
                    !self.state.design_studio.ref_image.show_grid;
                Task::none()
            }
            SetReferenceOpacity(v) => {
                self.state.design_studio.ref_image.opacity = v.clamp(0.2, 1.0);
                Task::none()
            }
            AdjustReferenceWidth(delta) => {
                let r = &mut self.state.design_studio.ref_image;
                r.panel_width = (r.panel_width + delta).clamp(140.0, 440.0);
                Task::none()
            }
            ClearReferenceImage => {
                self.state.design_studio.ref_image = crate::state::DesignRefImageState::default();
                Task::none()
            }
            ToggleBrushTaper => {
                self.state.design_studio.brush.taper = !self.state.design_studio.brush.taper;
                Task::none()
            }
            SetRegionFillStyle(style) => {
                self.state.design_studio.region_fill.style = style;
                Task::none()
            }
            SetRegionFillShading(shading) => {
                self.state.design_studio.region_fill.shading = shading;
                Task::none()
            }
            SetRegionFillLight(light) => {
                self.state.design_studio.region_fill.light = light;
                Task::none()
            }
            SetRegionFillColor(color) => {
                self.state.design_studio.region_fill.color = color;
                Task::none()
            }
            SetRegionFillOpacity(op) => {
                self.state.design_studio.region_fill.opacity = op.clamp(0.05, 1.0);
                Task::none()
            }
            SetRegionFillAngle(ang) => {
                self.state.design_studio.region_fill.hatch_angle_deg = ang.clamp(-90.0, 90.0);
                Task::none()
            }
            SetRegionFillSpacing(sp) => {
                self.state.design_studio.region_fill.spacing = sp.clamp(2.5, 10.0);
                Task::none()
            }
            SetRegionFillFeather(f) => {
                self.state.design_studio.region_fill.feather_px = f.clamp(0.0, 48.0);
                Task::none()
            }
            SetRegionFillReflected(r) => {
                self.state.design_studio.region_fill.reflected_strength = r.clamp(0.0, 0.8);
                Task::none()
            }
            ToggleRegionFillAlphaLock => {
                self.state.design_studio.region_fill.alpha_lock =
                    !self.state.design_studio.region_fill.alpha_lock;
                Task::none()
            }
            ApplyRegionFill(target) => self.handle_apply_region_fill(target),
            AdjustBrushRadius(delta) => {
                let clamped = (self.state.design_studio.brush_radius + delta).clamp(1.0, 96.0);
                self.state.design_studio.brush_radius = clamped;
                self.state.design_studio.brush.radius = clamped;
                Task::none()
            }
            AdjustBrushHardness(delta) => {
                let clamped = (self.state.design_studio.brush_hardness + delta).clamp(0.0, 1.0);
                self.state.design_studio.brush_hardness = clamped;
                self.state.design_studio.brush.hardness = clamped;
                Task::none()
            }
            SetHsv { h, s, v } => {
                let color = crate::state::hsv_to_rgb(h, s, v);
                self.state.design_studio.hsv = [h.rem_euclid(360.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)];
                self.state.design_studio.brush_color = color;
                self.state.design_studio.active_fill = color;
                if !matches!(self.state.design_studio.tool, DesignTool::Brush | DesignTool::Eraser)
                    && self.state.design_studio.selected_node().is_some()
                {
                    if let Some(node) = self.state.design_studio.selected_node_mut() {
                        match &mut node.kind {
                            NodeKind::Rect { fill, .. }
                            | NodeKind::Ellipse { fill, .. }
                            | NodeKind::Path { fill, .. } => *fill = Paint::solid(color),
                            NodeKind::Text { color: c, .. } => *c = color,
                            _ => {}
                        }
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SwapFillStroke => {
                if self.state.design_studio.editing_layer_mask {
                    return self.handle_design_poster(crate::state::DesignPosterMsg::SwapMaskBlackWhite);
                }
                std::mem::swap(&mut self.state.design_studio.active_fill, &mut self.state.design_studio.active_stroke);
                let (fill_c, stroke_c) = (self.state.design_studio.active_fill, self.state.design_studio.active_stroke);
                self.state.design_studio.brush_color = fill_c;
                self.state.design_studio.hsv = crate::state::rgb_to_hsv(fill_c);
                self.state.design_studio.secondary_hsv = crate::state::rgb_to_hsv(stroke_c);
                Task::none()
            }
            SetOpacity(op) => {
                if let Some(node) = self.state.design_studio.selected_node_mut() {
                    node.opacity = op.clamp(0.05, 1.0);
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetStrokeWidth(w) => {
                let clamped = w.clamp(0.5, 48.0);
                self.state.design_studio.active_stroke_width = clamped;
                if let Some(node) = self.state.design_studio.selected_node_mut() {
                    match &mut node.kind {
                        NodeKind::Rect { stroke: Some(st), .. }
                        | NodeKind::Ellipse { stroke: Some(st), .. }
                        | NodeKind::Path { stroke: Some(st), .. }
                        | NodeKind::Line { stroke: st, .. } => st.width = clamped,
                        _ => {}
                    }
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            SetCornerRadius(rad) => {
                if let Some(node) = self.state.design_studio.selected_node_mut()
                    && let NodeKind::Rect { radius, .. } = &mut node.kind
                {
                    *radius = rad.clamp(0.0, 200.0);
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ToggleRulers => {
                self.state.design_studio.show_rulers = !self.state.design_studio.show_rulers;
                Task::none()
            }
            ToggleGrid => {
                self.state.design_studio.show_grid = !self.state.design_studio.show_grid;
                Task::none()
            }
            ToggleSnap => {
                self.state.design_studio.snap_enabled = !self.state.design_studio.snap_enabled;
                Task::none()
            }
            PickPhotoFile => Task::perform(
                async {
                    tokio::task::spawn_blocking(pick_local_files_dialog)
                        .await
                        .unwrap_or_default()
                },
                |paths| Message::Design(DesignMessage::PhotoFilesPicked(paths)),
            ),
            PhotoFilesPicked(paths) => {
                if let Some(first) = paths.into_iter().next() {
                    let clean = strip_verbatim_prefix(&first);
                    match std::fs::read(&clean)
                        .map_err(|e| format!("读取照片失败：{e}"))
                        .and_then(|b| {
                            rust_design::RgbaImageBuf::from_encoded_bytes(&b)
                                .map_err(|e| format!("解码照片失败：{e:#}"))
                        }) {
                        Ok(raw) => {
                            let buf = raw.resize_max_edge(1600);
                            if let Ok(b64) = buf.to_png_base64() {
                                self.state.design_studio.push_undo();
                                let w = buf.width as f32;
                                let h = buf.height as f32;
                                self.state.design_studio.doc.artboard.width = w;
                                self.state.design_studio.doc.artboard.height = h;
                                self.state.design_studio.doc.artboard.name =
                                    workspace_basename(&clean);
                                let node = DesignNode::new(
                                    workspace_basename(&clean),
                                    NodeKind::Image {
                                        x: 0.0,
                                        y: 0.0,
                                        width: w,
                                        height: h,
                                        png_base64: b64,
                                        img_width: buf.width,
                                        img_height: buf.height,
                                        mask_png_base64: None,
                                        adjustments: rust_design::PhotoAdjustments::default(),
                                    },
                                );
                                let id = node.id.clone();
                                self.state.design_studio.doc.layers.push(node);
                                self.state.design_studio.set_single_selection(Some(id.clone()));
                                self.state.design_studio.rebuild_single_raster_texture(&id);
                                self.state.design_studio.mark_changed(true);
                                self.state.design_studio.notice =
                                    Some(format!("已导入照片：{}", workspace_basename(&clean)));
                            }
                        }
                        Err(e) => {
                            self.state.design_studio.error = Some(e);
                        }
                    }
                }
                Task::none()
            }
            CropAspect(aspect) => {
                let ratio = match aspect {
                    "1:1" => 1.0f32,
                    "4:3" => 4.0 / 3.0,
                    "3:4" => 3.0 / 4.0,
                    "16:9" => 16.0 / 9.0,
                    _ => 1.0,
                };
                let aw = self.state.design_studio.doc.artboard.width;
                let ah = self.state.design_studio.doc.artboard.height;
                let (cw, ch) = if aw / ah > ratio {
                    ((ah * ratio).round(), ah)
                } else {
                    (aw, (aw / ratio).round())
                };
                let cx = ((aw - cw) * 0.5).max(0.0);
                let cy = ((ah - ch) * 0.5).max(0.0);
                self.state.design_studio.push_undo();
                if let Err(e) = rust_design::crop_document(&mut self.state.design_studio.doc, cx, cy, cw, ch) {
                    self.state.design_studio.error = Some(format!("裁切失败：{e:#}"));
                } else {
                    self.state.design_studio.rebuild_raster_textures();
                    self.state.design_studio.mark_changed(true);
                    self.state.design_studio.notice =
                        Some(format!("已按 {aspect} 裁切为 {:.0}×{:.0}", cw, ch));
                }
                Task::none()
            }
            SetPhotoAdjustment(field, val) => {
                if let Some(id) = self.state.design_studio.selected_id.clone() {
                    if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                        && let NodeKind::Image { adjustments, .. } = &mut node.kind
                    {
                        match field {
                            PhotoAdjField::Exposure => adjustments.exposure = val.clamp(-2.0, 2.0),
                            PhotoAdjField::Contrast => adjustments.contrast = val.clamp(-1.0, 1.0),
                            PhotoAdjField::Highlights => adjustments.highlights = val.clamp(-1.0, 1.0),
                            PhotoAdjField::Shadows => adjustments.shadows = val.clamp(-1.0, 1.0),
                            PhotoAdjField::Temperature => adjustments.temperature = val.clamp(-1.0, 1.0),
                            PhotoAdjField::Saturation => adjustments.saturation = val.clamp(-1.0, 1.0),
                            PhotoAdjField::Clarity => adjustments.clarity = val.clamp(0.0, 1.0),
                            PhotoAdjField::Sharpen => adjustments.sharpen = val.clamp(0.0, 1.5),
                            PhotoAdjField::Vignette => adjustments.vignette = val.clamp(0.0, 1.0),
                        }
                    }
                    self.state.design_studio.rebuild_single_raster_texture(&id);
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ResetPhotoAdjustments => {
                if let Some(id) = self.state.design_studio.selected_id.clone() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                        && let NodeKind::Image { adjustments, .. } = &mut node.kind
                    {
                        *adjustments = rust_design::PhotoAdjustments::default();
                    }
                    self.state.design_studio.rebuild_single_raster_texture(&id);
                    self.state.design_studio.mark_changed(false);
                }
                Task::none()
            }
            ExtractSubjectLayer => {
                if let Some(id) = self.state.design_studio.selected_id.clone() {
                    self.state.design_studio.push_undo();
                    match rust_design::split_subject_layer_in_doc(
                        &mut self.state.design_studio.doc,
                        &id,
                        None,
                        true,
                    ) {
                        Ok((fg_id, _bg_id)) => {
                            self.state.design_studio.set_single_selection(Some(fg_id));
                            self.state.design_studio.mark_changed(true);
                            self.state.design_studio.notice =
                                Some("已提取独立透明主体层，可放心编辑底层背景".to_owned());
                        }
                        Err(err) => {
                            self.state.design_studio.notice =
                                Some(format!("提取主体层失败：{err}"));
                        }
                    }
                }
                Task::none()
            }
            ApplyColorGradePreset(preset) => {
                if let Some(id) = self.state.design_studio.selected_id.clone()
                    && let Some(grade) = rust_design::ProColorGrade::preset(preset)
                {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                        && let NodeKind::Image { png_base64, .. } = &mut node.kind
                        && let Ok(buf) = rust_design::RgbaImageBuf::from_png_base64(png_base64)
                    {
                        let out = rust_design::apply_pro_color_grade(&buf, &grade, None);
                        if let Ok(b64) = out.to_png_base64() {
                            *png_base64 = b64;
                        }
                    }
                    self.state.design_studio.rebuild_single_raster_texture(&id);
                    self.state.design_studio.mark_changed(false);
                    self.state.design_studio.notice =
                        Some(format!("已应用曲线/HSL 预设：{preset}"));
                }
                Task::none()
            }
            ApplyFrequencySeparation { radius, strength } => {
                if let Some(id) = self.state.design_studio.selected_id.clone() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                        && let NodeKind::Image { png_base64, .. } = &mut node.kind
                        && let Ok(buf) = rust_design::RgbaImageBuf::from_png_base64(png_base64)
                    {
                        let params = rust_design::FrequencySeparationParams {
                            radius,
                            smooth_strength: strength,
                            ..Default::default()
                        };
                        let out = rust_design::apply_frequency_separation(&buf, &params, None);
                        if let Ok(b64) = out.to_png_base64() {
                            *png_base64 = b64;
                        }
                    }
                    self.state.design_studio.rebuild_single_raster_texture(&id);
                    self.state.design_studio.mark_changed(false);
                    self.state.design_studio.notice =
                        Some("已完成频率分离质感磨皮（可 Ctrl+Z 撤销）".to_owned());
                }
                Task::none()
            }
            ApplyKeystoneStep { vertical, horizontal } => {
                if let Some(id) = self.state.design_studio.selected_id.clone() {
                    self.state.design_studio.push_undo();
                    if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
                        && let NodeKind::Image {
                            png_base64,
                            mask_png_base64,
                            ..
                        } = &mut node.kind
                        && let Ok(buf) = rust_design::RgbaImageBuf::from_png_base64(png_base64)
                    {
                        let subj = mask_png_base64
                            .as_deref()
                            .and_then(|b| rust_design::RgbaImageBuf::mask_from_png_base64(b).ok())
                            .map(|(_, _, m)| m);
                        let params = rust_design::PerspectiveParams::Keystone {
                            vertical,
                            horizontal,
                            rotate_deg: 0.0,
                            auto_crop: true,
                        };
                        if let Ok((warped, wmask)) =
                            rust_design::apply_perspective_warp(&buf, &params, subj.as_deref())
                            && let Ok(b64) = warped.to_png_base64()
                        {
                            *png_base64 = b64;
                            if let Some(wm) = wmask
                                && let Ok(mb64) = rust_design::RgbaImageBuf::mask_to_png_base64(
                                    warped.width,
                                    warped.height,
                                    &wm,
                                )
                            {
                                *mask_png_base64 = Some(mb64);
                            }
                        }
                    }
                    self.state.design_studio.rebuild_single_raster_texture(&id);
                    self.state.design_studio.mark_changed(false);
                    self.state.design_studio.notice =
                        Some("已应用透视矫正并自动去黑边（可 Ctrl+Z 撤销）".to_owned());
                }
                Task::none()
            }

            // History & status
            Undo => {
                self.state.design_studio.reveal_anim = None;
                self.state.design_studio.undo();
                Task::none()
            }
            Redo => {
                self.state.design_studio.reveal_anim = None;
                self.state.design_studio.redo();
                Task::none()
            }
            DismissNotice => {
                self.state.design_studio.notice = None;
                self.state.design_studio.error = None;
                Task::none()
            }
            ReplayDrawing => {
                self.state.design_studio.active_step_index = None;
                let total = self.state.design_studio.doc.layers.len();
                if let Some(anim) = DesignRevealAnim::start_block_dissolve(
                    None,
                    &self.state.design_studio.doc,
                    None,
                    true,
                    None,
                ) {
                    self.state.design_studio.reveal_anim = Some(anim);
                    self.state.design_studio.canvas_revision =
                        self.state.design_studio.canvas_revision.wrapping_add(1);
                } else if total <= 1 {
                    self.state.design_studio.notice =
                        Some("当前画布图层不足 2 层，无需回放".into());
                } else {
                    self.state.design_studio.reveal_anim = DesignRevealAnim::start(0, total, true);
                    self.state.design_studio.canvas_revision =
                        self.state.design_studio.canvas_revision.wrapping_add(1);
                }
                Task::none()
            }
            RevealTick => {
                if let Some(anim) = &mut self.state.design_studio.reveal_anim {
                    let done = anim.tick();
                    if done {
                        self.state.design_studio.reveal_anim = None;
                    }
                    self.state.design_studio.canvas_revision =
                        self.state.design_studio.canvas_revision.wrapping_add(1);
                }
                Task::none()
            }
            SkipReveal => {
                if self.state.design_studio.reveal_anim.take().is_some() {
                    self.state.design_studio.canvas_revision =
                        self.state.design_studio.canvas_revision.wrapping_add(1);
                }
                Task::none()
            }
            SelectTextbookStep(idx) => self.handle_select_textbook_step(idx),
            ToggleStructureLayer => self.handle_toggle_structure_layer(),
            CoachToggleDemo => self.handle_coach_toggle_demo(),
            CoachToggleGhost => self.handle_coach_toggle_ghost(),
            CoachToggleCritique => self.handle_coach_toggle_critique(),
            CoachSubmitHomework => self.handle_coach_submit_homework(),
            CoachStartQuickLesson => self.handle_coach_start_quick_lesson(),
            CoachDismiss => {
                self.state.design_studio.coach.active = false;
                Task::none()
            }
            CoachSynced {
                path,
                doc,
                action,
                step_title,
                instruction,
                demo_layer_name,
                practice_layer_name,
                critique_layer_name,
                recommended_tool,
                recommended_preset,
                recommended_color,
                recommended_radius,
            } => self.handle_coach_synced(
                path,
                doc,
                action,
                step_title,
                instruction,
                demo_layer_name,
                practice_layer_name,
                critique_layer_name,
                recommended_tool,
                recommended_preset,
                recommended_color,
                recommended_radius,
            ),
            ActionPoll(res) => self.handle_design_action_poll(res),
            AiSyncedReload {
                path,
                doc,
                layer_id,
                tool,
                zoom,
                focus_target,
                inspector_tab,
                show_left_panel,
                show_inspector,
                source_tool,
                message,
            } => self.handle_ai_synced_reload(
                path,
                doc,
                layer_id,
                tool,
                zoom,
                focus_target,
                inspector_tab,
                show_left_panel,
                show_inspector,
                source_tool,
                message,
            ),
            proto_msg @ (SetWorkspaceMode(_)
            | SetHandoffCodeLang(_)
            | CopyHandoffCode
            | ExportSelectedSlicePng(_)
            | ExportSelectedSliceSvg
            | ExportPrototypeHtml
            | ProtoAddScreen
            | ProtoFocusScreen(_)
            | ProtoNavigateTo(_)
            | ProtoPreviewBack
            | ProtoToggleLinks
            | ProtoTogglePrdPins
            | ProtoToggleHotspots
            | ProtoBindLink { .. }
            | ProtoRemoveLink(_)
            | ProtoPrdTitleChanged(_)
            | ProtoPrdBodyChanged(_)
            | ProtoAddAnnotation
            | ProtoDeleteAnnotation(_)
            | InspectHoverNode(_)
            | SetHandoffUnit(_)
            | ExportDesignMd
            | ExportDesignTokensCss
            | ExportBatchSlices
            | ExportSemanticScreenCode(_)
            | ToggleProtoThemeVariant
            | ToggleSelectedShadow
            | ProtoMoveScreen { .. }
            | SetCodeSubTab(_)
            | CopySourceScript
            | ExportSourceScript
            | PickSourceScriptFile
            | SourceScriptPicked(_)
            | ToggleTemplateBar) => self.handle_design_proto_message(proto_msg),
        }
    }
}

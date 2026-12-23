//! Workspace file explorer, multi-tab preview/editor, saving, and task flow frames handlers.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;

impl QuickAgentApp {
    pub(super) fn update_preview(&mut self, msg: Message) -> Task<Message> {
        // Do not let a new edit race the closing of clean tabs on a project switch.
        if self.state.switching_project.is_some() && matches!(&msg,
            Message::PreviewEditorAction(_) | Message::PreviewFile(_)
            | Message::Editor(EditorMessage::Undo | EditorMessage::Redo
                | EditorMessage::ReplaceCurrent | EditorMessage::ReplaceAll
                | EditorMessage::InsertTabIndent | EditorMessage::InsertNewlineIndent)
        ) {
            return self.notify_toast("正在切换项目，请稍后再操作文件", false);
        }
        match msg {
            Message::LocalFilesChecked(target, snapshot) => {
                if snapshot.workspace != self.state.transcript_workspace(target) {
                    return Task::none();
                }
                if target == PermissionTarget::Main
                    && let Some((id, path)) = &snapshot.image
                    && let Some(tab) = self.state.active_preview_tab_mut()
                    && tab.is_image && tab.id == *id
                {
                    tab.image_path.clone_from(path);
                }
                self.state.local_files.insert(target, snapshot);
                Task::none()
            }
            Message::LoadWorkspaceFiles => {
                let workspace = self.state.active_session_workspace();
                if self.state.workspace_files_root.as_deref() != Some(workspace.as_str()) {
                    self.state.workspace_files.clear();
                    self.state.workspace_files_root = Some(workspace.clone());
                }
                let t_tree = self.update_editor(EditorMessage::RefreshTree);
                let t_legacy = Task::perform(
                    async move {
                        let root = workspace.clone();
                        let files = tokio::task::spawn_blocking(move || list_preview_files(&root, 300))
                            .await
                            .unwrap_or_default();
                        Message::WorkspaceFilesLoaded { workspace, files }
                    },
                    |message| message,
                );
                Task::batch([t_tree, t_legacy])
            }
            Message::WorkspaceFilesLoaded { workspace, files } => {
                if self.state.workspace_files_root.as_deref() == Some(workspace.as_str()) {
                    if self.state.active_session_workspace() == workspace {
                        self.state.workspace_files = files;
                    } else {
                        self.state.workspace_files_root = None;
                        self.state.workspace_files.clear();
                    }
                }
                Task::none()
            }
            Message::PreviewFile(raw) => {
                let ws = self.state.active_session_workspace();
                let parsed = parse_local_file_link(&raw, &ws).unwrap_or(ParsedFileLink {
                    path: strip_verbatim_prefix(&raw).replace('\\', "/"),
                    lines: None,
                });
                self.update(Message::PreviewFileAt {
                    path: parsed.path,
                    lines: parsed.lines,
                })
            }
            Message::PreviewFileAt { path, lines } => {
                let ws = self.state.active_session_workspace();
                let norm_path = strip_verbatim_prefix(&path).replace('\\', "/");

                // A directory is not a document. Route it before extension dispatch, even
                // when the name looks like a PDF or an image. The reveal action rechecks scope.
                if !ws.trim().is_empty() && !norm_path.trim().is_empty()
                    && resolve_workspace_file_within_root(&ws, &norm_path).is_ok_and(|p| p.is_dir())
                {
                    return self.update_editor(EditorMessage::RevealInSystemExplorer(norm_path));
                }

                // Unified React-aligned click routing:
                // 1) Office / PDF / SQLite -> launch corresponding Studio plugin
                // 2) Images (raster + SVG) -> display image inline + Lightbox
                // 3) Code / Text / Markdown -> open editable code editor (or #L jump / Markdown render)
                let kind = classify_file_open_kind(&norm_path);
                if let FileOpenKind::Plugin { slot_id } = kind {
                    return self.update(Message::OpenOfficeInWebEditor {
                        path: norm_path,
                        slot_id: slot_id.to_string(),
                    });
                }

                self.state.right_open = true;
                self.state.inspector_tab = InspectorTab::Preview;
                self.state.editor.right_show_explorer = false;
                self.state.observer.open = false;

                let (is_img, is_svg) = match kind {
                    FileOpenKind::Image { is_svg } => (true, is_svg),
                    FileOpenKind::Code { .. } => (false, false),
                    FileOpenKind::Plugin { .. } => unreachable!(),
                };

                let already_loaded = if let Some(idx) = self
                    .state
                    .open_preview_tabs
                    .iter()
                    .position(|t| t.path == norm_path)
                {
                    self.state.active_preview_idx = idx;
                    // A new link targets the newest edit. Only the in-place toggle
                    // keeps an explicitly selected historical turn.
                    let latest = self.state.open_preview_tabs[idx]
                        .latest_change(&self.state.cached_changes).map(|(turn, _)| turn);
                    let tab = &mut self.state.open_preview_tabs[idx];
                    if let Some(diff) = &mut tab.diff {
                        if latest.is_some_and(|turn| turn != diff.turn) {
                            tab.diff = None;
                        } else {
                            diff.visible = false;
                        }
                    }
                    if lines.is_some() {
                        tab.highlight_lines = lines;
                        tab.markdown_source = true;
                        if let Some((start, _)) = lines {
                            tab.code.set_cursor(qa_editor_core::Pos::new(start.saturating_sub(1), 0));
                            Self::scroll_tab_to_doc_line(tab, start);
                        }
                    }
                    if is_img {
                        tab.is_image = true;
                        tab.is_svg = is_svg;
                        tab.image_path = resolve_preview_image_path(Some(&ws), &norm_path);
                        tab.loading = false;
                        true
                    } else {
                        tab.doc.is_some() || tab.loading
                    }
                } else {
                    let img_path = if is_img {
                        resolve_preview_image_path(Some(&ws), &norm_path)
                    } else {
                        None
                    };
                    let fingerprint = read_disk_fingerprint(&ws, &norm_path);
                    self.state.open_preview_tabs.push(OpenPreviewTab {
                        diff: None,
                        id: iced::widget::Id::unique(),
                        path: norm_path.clone(),
                        doc: None,
                        highlight_lines: lines,
                        is_image: is_img,
                        is_svg,
                        image_path: img_path,
                        markdown_source: lines.is_some(),
                        code: qa_editor_core::CodeDocument::new(&norm_path, ""),
                        is_preview: false,
                        disk_fingerprint: fingerprint,
                        disk_conflict: None,
                        dirty: false,
                        saving: false,
                        loading: !is_img,
                        error: None,
                    });
                    self.state.active_preview_idx = self.state.open_preview_tabs.len() - 1;
                    is_img
                };

                if already_loaded {
                    if let Some((start, _)) = lines
                        && let Some(tab) = self.state.active_preview_tab_mut()
                    {
                        Self::scroll_tab_to_doc_line(tab, start);
                    }
                    return Task::none();
                }

                self.fetch_preview_tab_doc(norm_path)
            }
            Message::SelectPreviewTab(idx) => {
                if idx < self.state.open_preview_tabs.len() {
                    self.state.active_preview_idx = idx;
                    return Task::batch([self.restore_preview_scroll(), self.lsp_sync_active_tab()]);
                }
                Task::none()
            }
            Message::ClosePreviewTab(idx) => {
                if let Some(tab) = self.state.open_preview_tabs.get(idx) {
                    if tab.dirty {
                        let name = workspace_basename(&tab.path);
                        return self.update(Message::RequestConfirm(ConfirmDialogState {
                            title: format!("关闭未保存的文件「{name}」？"),
                            body: "当前标签页包含未保存的修改，直接关闭将丢失这些更改。".into(),
                            confirm_label: "放弃修改并关闭".into(),
                            action: ConfirmAction::DiscardDirtyTab(idx),
                        }));
                    }
                    let removed = self.state.open_preview_tabs.remove(idx);
                    self.state.editor.closed_tabs_history.push(removed.path);
                    if self.state.editor.closed_tabs_history.len() > 25 {
                        self.state.editor.closed_tabs_history.remove(0);
                    }
                    if self.state.open_preview_tabs.is_empty() {
                        self.state.active_preview_idx = 0;
                    } else if self.state.active_preview_idx >= self.state.open_preview_tabs.len() {
                        self.state.active_preview_idx = self.state.open_preview_tabs.len() - 1;
                    } else if idx < self.state.active_preview_idx {
                        self.state.active_preview_idx -= 1;
                    }
                }
                self.ensure_preview_catalog()
            }
            Message::RefreshActivePreviewTab => {
                let ws = self.state.active_session_workspace();
                if let Some(tab) = self.state.active_preview_tab_mut() {
                    let path = tab.path.clone();
                    if tab.is_image {
                        tab.image_path = resolve_preview_image_path(Some(&ws), &path);
                        return Task::none();
                    }
                    tab.loading = true;
                    tab.error = None;
                    return self.fetch_preview_tab_doc(path);
                }
                self.update(Message::LoadWorkspaceFiles)
            }
            Message::WorkspaceDocLoaded(id, result) => {
                let active = self.state.active_preview_tab()
                    .is_some_and(|tab| tab.id == id && tab.visible_diff().is_none());
                let Some(tab) = self.state.preview_by_id_mut(&id) else {
                    return Task::none();
                };
                tab.loading = false;
                let doc = match result {
                    Ok(doc) => doc,
                    Err(err) => {
                        tab.error = Some(err.clone());
                        return if active { self.notify_toast(err, true) } else { Task::none() };
                    }
                };
                tab.error = None;
                tab.code = qa_editor_core::CodeDocument::new(&tab.path, &doc.text);
                tab.code.set_line_ending(qa_editor_core::LineEnding::from_str_hint(&doc.line_ending));
                tab.code.mark_saved();
                tab.disk_conflict = None;
                tab.dirty = false;
                tab.saving = false;
                let ws_now = self.state.active_session_workspace();
                let mut loaded_path: Option<String> = None;
                if let Some(tab) = self.state.preview_by_id_mut(&id) {
                    tab.disk_fingerprint = read_disk_fingerprint(&ws_now, &tab.path);
                    if !doc.binary {
                        loaded_path = Some(tab.path.clone());
                    }
                    let highlight_start = tab.highlight_lines.map(|(s, _)| s);
                    if active && let Some(start) = highlight_start {
                        tab.code.set_cursor(qa_editor_core::Pos::new(start.saturating_sub(1), 0));
                        Self::scroll_tab_to_doc_line(tab, start);
                    }
                    tab.doc = Some(doc);
                }
                let git_marks_t = loaded_path
                    .map(|p| self.load_git_line_marks_task(ws_now, p))
                    .unwrap_or_else(Task::none);
                Task::batch([self.lsp_sync_active_tab(), git_marks_t])
            }
            Message::TogglePreviewMarkdown => {
                if let Some(tab) = self.state.active_preview_tab_mut() {
                    tab.markdown_source = !tab.markdown_source;
                }
                Task::none()
            }
            Message::ToggleEditorOverview => {
                self.state.editor_overview = !self.state.editor_overview;
                Task::batch([
                    self.restore_preview_scroll(),
                    self.ensure_preview_catalog(),
                    self.lsp_sync_active_tab(),
                ])
            }
            Message::ToggleEditorChanges => {
                let Some(tab) = self.state.active_preview_tab_mut() else { return Task::none() };
                if let Some(diff) = &mut tab.diff {
                    if diff.visible {
                        diff.visible = false;
                        return self.restore_preview_scroll();
                    }
                    // Toggling a historical snapshot must not jump to a later turn.
                    if !matches!(diff.result, Some(Err(_))) {
                        diff.visible = true;
                        return Task::none();
                    }
                }
                let Some((turn, path)) = self.state.active_preview_tab()
                    .and_then(|tab| tab.latest_change(&self.state.cached_changes))
                else { return Task::none() };
                self.update(Message::SelectDiffFile(turn, path.to_owned()))
            }
            Message::ToggleDiffLayout => {
                if let Some(tab) = self.state.active_preview_tab_mut()
                    && let Some(diff) = &mut tab.diff && diff.visible
                {
                    diff.split = !diff.split;
                }
                Task::none()
            }
            Message::ToggleEditorFolder(path) => {
                if !self.state.editor_collapsed_folders.remove(&path) {
                    self.state.editor_collapsed_folders.insert(path);
                }
                Task::none()
            }
            Message::EditorPage(direction, selecting) => self.handle_code_editor_action(
                self.state.editor.focused_pane,
                qa_editor_core::CodeEditorAction::Page {
                    delta: direction,
                    selecting,
                },
            ),
            Message::PreviewEditorAction(_) => Task::none(),
            Message::PreviewSaveActiveFile => {
                let ws = self.state.active_session_workspace();
                let Some(tab) = self.state.active_preview_tab_mut() else {
                    return Task::none();
                };
                if tab.saving || !tab.dirty || !tab.doc.as_ref().is_some_and(|doc| doc.editable && !doc.binary && !doc.truncated) {
                    return Task::none();
                }
                let id = tab.id.clone();
                let path = tab.path.clone();
                let base_ver = tab.doc.as_ref().map(|d| d.version.clone()).unwrap_or_default();
                let next_text = tab.code.text();
                tab.saving = true;
                if let Some(client) = self.state.client.clone() {
                    Task::perform(
                        async move {
                            let p_clone = path.clone();
                            let snapshot = next_text.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                client
                                    .patch_workspace_doc(Some(&ws), &p_clone, &base_ver, &next_text, false)
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()));
                            (id, snapshot, res)
                        },
                        |(id, snapshot, res)| Message::PreviewFileSaved(id, snapshot, res),
                    )
                } else {
                    Task::perform(
                        async move {
                            let p_clone = path.clone();
                            let snapshot = next_text.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                save_workspace_file_direct(&ws, &p_clone, &next_text)
                                    .map(|(bytes, line_ending)| PatchDocResponse {
                                        version: String::new(),
                                        bytes,
                                        line_ending,
                                    })
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()));
                            (id, snapshot, res)
                        },
                        |(id, snapshot, res)| Message::PreviewFileSaved(id, snapshot, res),
                    )
                }
            }
            Message::PreviewFileSaved(id, saved_text, res) => {
                let active = self.state.active_preview_tab().is_some_and(|tab| tab.id == id);
                let Some(tab) = self.state.preview_by_id_mut(&id) else {
                    return Task::none();
                };
                tab.saving = false;
                match res {
                    Ok(resp) => {
                        let path = tab.path.clone();
                        let saved_clone = saved_text.clone();
                        tab.dirty = tab.code.text() != saved_text;
                        tab.disk_conflict = None;
                        if !tab.dirty {
                            tab.code.mark_saved();
                        }
                        if let Some(doc) = &mut tab.doc {
                            doc.version = resp.version;
                            doc.bytes = resp.bytes;
                            doc.line_ending = resp.line_ending;
                            doc.text = saved_text;
                        }
                        let ws_now = self.state.active_session_workspace();
                        if let Some(tab) = self.state.preview_by_id_mut(&id) {
                            tab.disk_fingerprint = read_disk_fingerprint(&ws_now, &path);
                        }
                        let git_marks_t = self.load_git_line_marks_task(ws_now, path.clone());
                        let lsp_save = self.lsp_notify_saved(path, saved_clone);
                        if !active { return Task::batch([lsp_save, git_marks_t]); }
                        let name = workspace_basename(&self.state.active_preview_tab().map(|t| t.path.clone()).unwrap_or_default());
                        Task::batch([lsp_save, git_marks_t, self.notify_toast(format!("已保存 {name}"), false)])
                    }
                    Err(err) => self.notify_toast(format!("保存失败：{err}"), true),
                }
            }

            Message::Editor(em) => self.update_editor(em),

            // FlowView
            Message::LoadTaskFrames => {
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                let workspace = self.state.active_workspace();
                self.state.flow.loading = true;
                self.state.flow.task_id = Some(tid.clone());
                self.state.flow.turn_statuses.clear();
                self.state.flow.turn_status_error = None;
                let frame_client = client.clone();
                let frame_task = tid.clone();
                let turn_task = tid.clone();
                Task::batch([
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                frame_client.get_task_frames(&frame_task).unwrap_or_default()
                            })
                            .await
                            .unwrap_or_default()
                        },
                        Message::TaskFramesLoaded,
                    ),
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client.get_blueprint_task_turns(&workspace, &turn_task)
                                    .map_err(|error| format!("{error:#}"))
                            })
                            .await
                            .unwrap_or_else(|error| Err(format!("{error}")))
                        },
                        |result| Message::BlueprintTaskTurnsLoaded { task_id: tid, result },
                    ),
                ])
            }
            Message::TaskFramesLoaded(frames) => {
                self.state.flow.loading = false;
                self.state.flow.frames = frames;
                Task::none()
            }
            Message::BlueprintTaskTurnsLoaded { task_id, result } => {
                if self.state.active_task_id.as_deref() == Some(task_id.as_str()) {
                    match result {
                        Ok(turns) => self.state.flow.turn_statuses = turns,
                        Err(error) => self.state.flow.turn_status_error = Some(error),
                    }
                }
                Task::none()
            }
            Message::SelectFlowTurn(t) => {
                self.state.flow.selected_turn = t;
                self.state.flow.selected_frame_id = None;
                Task::none()
            }
            Message::SelectFlowFrame(id) => {
                self.state.flow.selected_frame_id = id;
                Task::none()
            }

            // Observer Drawer & Live Conversation
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    pub(super) fn restore_preview_scroll(&self) -> Task<Message> {
        Task::none()
    }


    pub(super) fn ensure_preview_catalog(&mut self) -> Task<Message> {
        let browsing = self.state.editor_overview
            || (self.state.right_open
                && self.state.inspector_tab == InspectorTab::Preview
                && (self.state.open_preview_tabs.is_empty() || self.state.editor.right_show_explorer));
        if browsing {
            self.ensure_editor_tree_loaded()
        } else {
            Task::none()
        }
    }

    fn fetch_preview_tab_doc(&self, path: String) -> Task<Message> {
        let Some(tab) = self.state.active_preview_tab() else { return Task::none() };
        let id = tab.id.clone();
        let workspace = self.state.active_session_workspace();
        let session = self.state.client.clone().zip(self.state.active_task_id.clone());
        Task::perform(
            async move {
                let result = tokio::task::spawn_blocking(move || {
                    match session {
                        Some((client, tid)) => client.read_workspace_preview(&tid, &path),
                        None => WorkspaceDoc::local_preview(&workspace, &path),
                    }
                    .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                (id, result)
            },
            |(id, result)| Message::WorkspaceDocLoaded(id, result),
        )
    }

    pub(super) fn force_close_preview_tab(&mut self, idx: usize) -> Task<Message> {
        if idx < self.state.open_preview_tabs.len() {
            let removed = self.state.open_preview_tabs.remove(idx);
            self.state.editor.closed_tabs_history.push(removed.path);
            if self.state.open_preview_tabs.is_empty() {
                self.state.active_preview_idx = 0;
            } else if self.state.active_preview_idx >= self.state.open_preview_tabs.len() {
                self.state.active_preview_idx = self.state.open_preview_tabs.len() - 1;
            } else if idx < self.state.active_preview_idx {
                self.state.active_preview_idx -= 1;
            }
        }
        self.ensure_preview_catalog()
    }
}

pub(crate) fn read_disk_fingerprint(workspace: &str, rel_path: &str) -> Option<(u64, u64)> {
    let (abs, _) = resolve_workspace_rel(workspace, rel_path, false).ok()?;
    let meta = std::fs::metadata(abs).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Some((mtime_ms, meta.len()))
}

#[cfg(test)]
mod inspector_tests {
    use super::*;

    fn select(app: &mut QuickAgentApp, id: &str) {
        let _ = app.update(Message::SelectTask(id.into()));
    }

    #[test]
    fn file_review_keeps_edits_and_routes_delayed_results_to_the_correct_turn() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280.0, 800.0), 1.0);
        select(&mut app, "first");
        let path = "src/module.rs";
        let _ = app.update(Message::SelectDiffFile(1, path.into()));
        let tab = app.state.active_preview_tab_mut().unwrap();
        tab.dirty = true;
        tab.code = qa_editor_core::CodeDocument::new(path, "unsaved");
        let tab_id = tab.id.clone();
        let first = tab.visible_diff().unwrap().request.clone();
        let _ = app.update(Message::SelectDiffFile(3, path.into()));
        let second = app.state.active_preview_tab().unwrap().visible_diff().unwrap().request.clone();
        assert_ne!(first, second);
        assert_eq!(app.state.open_preview_tabs.len(), 1);
        let reply = |request, value: &str| Message::DiffLoaded {
            tab_id: tab_id.clone(), request,
            result: Ok(std::sync::Arc::new(compute_diff_render_lines("", value))),
        };
        select(&mut app, "second");
        let _ = app.update(Message::SelectDiffFile(1, path.into()));
        let _ = app.update(reply(second, "right"));
        let _ = app.update(reply(first, "wrong"));
        assert_eq!(app.state.active_preview_tab().unwrap().visible_diff().unwrap().turn, 1);
        select(&mut app, "first");
        let tab = app.state.active_preview_tab().unwrap();
        let diff = tab.visible_diff().unwrap();
        assert_eq!(diff.turn, 3);
        assert_eq!(diff.result.as_ref().unwrap().as_ref().unwrap()[0].text, "right");
        let _ = app.update(Message::ToggleEditorChanges);
        let tab = app.state.active_preview_tab().unwrap();
        assert!(tab.visible_diff().is_none() && tab.dirty);
        assert_eq!(tab.code.text(), "unsaved");
        let _ = app.update(Message::ToggleEditorChanges);
        assert_eq!(app.state.active_preview_tab().unwrap().visible_diff().unwrap().turn, 3);
        let _ = app.update(Message::PreviewFile(path.into()));
        assert!(app.state.active_preview_tab().unwrap().visible_diff().is_none());
    }

    #[test]
    fn regular_links_match_latest_non_reverted_change_by_full_path() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280.0, 800.0), 1.0);
        let _ = app.update(Message::PreviewFile(r"src\module.rs".into()));
        let tab = app.state.active_preview_tab().unwrap();
        let changes = [("src/module.rs", false), (r"src\module.rs", false),
            ("other/module.rs", false), ("src/module.rs", true)]
            .into_iter().enumerate().map(|(i, (path, reverted))| TurnChangeSummary {
                turn: i + 1, undo_available: false,
                files: vec![FileChangeEntry { path: path.into(), reverted, added: 1, deleted: 0 }],
            }).collect::<Vec<_>>();
        assert_eq!(tab.latest_change(&changes), Some((2, r"src\module.rs")));
        assert!(tab.latest_change(&changes[2..]).is_none());
    }

    #[test]
    fn inspector_follows_the_conversation_even_in_one_workspace() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280.0, 800.0), 1.0);
        select(&mut app, "a");
        let _ = app.update(Message::PreviewFile("first.png".into()));
        let _ = app.update(Message::PreviewFile("second.svg".into()));
        let _ = app.update(Message::SelectPreviewTab(0));
        app.state.editor.right_show_explorer = true;
        select(&mut app, "b");
        assert!(!app.state.right_open);
        assert!(app.state.open_preview_tabs.is_empty());
        assert!(!app.state.editor.right_show_explorer);
        let _ = app.update(Message::SelectDiffFile(1, "src/lib.rs".into()));
        select(&mut app, "a");
        assert!(app.state.right_open && app.state.editor.right_show_explorer);
        assert_eq!(app.state.inspector_tab, InspectorTab::Preview);
        assert_eq!(app.state.open_preview_tabs.len(), 2);
        assert_eq!(app.state.active_preview_tab().unwrap().path, "first.png");
        assert!(app.state.active_preview_tab().unwrap().visible_diff().is_none());
        let _ = app.update(Message::ToggleRightPanel);
        let _ = app.update(Message::StartNewChat);
        assert!(!app.state.right_open && app.state.open_preview_tabs.is_empty());
        select(&mut app, "b");
        assert!(app.state.right_open);
        assert_eq!(app.state.inspector_tab, InspectorTab::Preview);
        let tab = app.state.active_preview_tab().unwrap();
        assert_eq!(tab.path, "src/lib.rs");
        assert_eq!(tab.visible_diff().unwrap().turn, 1);
        select(&mut app, "a");
        assert!(!app.state.right_open);
        assert_eq!(app.state.open_preview_tabs.len(), 2);
    }

    #[test]
    fn delayed_reads_and_saves_target_the_original_tab_not_a_matching_path() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280.0, 800.0), 1.0);
        let open = |app: &mut QuickAgentApp| {
            let _ = app.update(Message::PreviewFile("same.rs".into()));
            app.state.active_preview_tab().unwrap().id.clone()
        };
        select(&mut app, "a");
        let a = open(&mut app);
        select(&mut app, "b");
        let b = open(&mut app);
        let doc = WorkspaceDoc {
            path: "same.rs".into(), version: "1".into(), bytes: 1, line_ending: "\n".into(),
            binary: false, truncated: false, editable: true, text: "A".into(),
        };
        let _ = app.update(Message::WorkspaceDocLoaded(a.clone(), Ok(doc)));
        assert!(app.state.active_preview_tab().unwrap().loading);
        select(&mut app, "a");
        let tab = app.state.active_preview_tab_mut().unwrap();
        assert_eq!(tab.code.text(), "A");
        tab.code = qa_editor_core::CodeDocument::new("same.rs", "newer edit");
        tab.dirty = true;
        tab.saving = true;
        select(&mut app, "b");
        let saved = PatchDocResponse { version: "2".into(), bytes: 5, line_ending: "\n".into() };
        let _ = app.update(Message::PreviewFileSaved(a, "saved".into(), Ok(saved)));
        assert!(app.state.active_preview_tab().unwrap().doc.is_none());
        let _ = app.update(Message::ClosePreviewTab(0));
        let _ = open(&mut app);
        let _ = app.update(Message::WorkspaceDocLoaded(b, Err("stale".into())));
        assert!(app.state.active_preview_tab().unwrap().loading);
        select(&mut app, "a");
        let tab = app.state.active_preview_tab().unwrap();
        assert!(tab.dirty && !tab.saving);
        assert_eq!(tab.code.text(), "newer edit");
        assert_eq!(tab.doc.as_ref().unwrap().version, "2");
    }
}

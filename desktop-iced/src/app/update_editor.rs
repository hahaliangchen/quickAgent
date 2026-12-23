//! Zed / VSCode-style code editor & multi-level lazy workspace explorer update handlers.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;

impl QuickAgentApp {
    pub(super) fn load_workspace_dir_task(&mut self, workspace: String, rel_dir: String) -> Task<Message> {
        self.state.editor.loading_dirs.insert(rel_dir.clone());
        Task::perform(
            async move {
                let ws_c = workspace.clone();
                let rd_c = rel_dir.clone();
                let entries = tokio::task::spawn_blocking(move || list_workspace_dir(&ws_c, &rd_c))
                    .await
                    .unwrap_or_default();
                Message::Editor(EditorMessage::DirLoaded {
                    workspace,
                    rel_dir,
                    entries,
                })
            },
            |m| m,
        )
    }

    pub(super) fn load_workspace_git_status_task(&self, workspace: String) -> Task<Message> {
        Task::perform(
            async move {
                let ws_c = workspace.clone();
                let status = tokio::task::spawn_blocking(move || detect_workspace_git_status(&ws_c))
                    .await
                    .unwrap_or_default();
                Message::Editor(EditorMessage::GitStatusLoaded { workspace, status })
            },
            |m| m,
        )
    }

    pub(super) fn ensure_editor_tree_loaded(&mut self) -> Task<Message> {
        let ws = self.state.active_session_workspace();
        if ws.trim().is_empty() {
            return Task::none();
        }
        let changed_ws = self.state.editor.tree_root.as_deref() != Some(ws.as_str());
        if changed_ws {
            self.state.editor.reset_for_workspace(ws.clone());
        }
        let needs_root = !self.state.editor.dir_children.contains_key("")
            && !self.state.editor.loading_dirs.contains("");
        if changed_ws || needs_root {
            let t_root = self.load_workspace_dir_task(ws.clone(), String::new());
            let t_git = self.load_workspace_git_status_task(ws);
            return Task::batch([t_root, t_git]);
        }
        Task::none()
    }

    pub(super) fn scroll_preview_to_line(&mut self, line_1based: usize) -> Task<Message> {
        if let Some(tab) = self.state.active_preview_tab_mut() {
            Self::scroll_tab_to_doc_line(tab, line_1based);
        }
        Task::none()
    }

    pub(super) fn update_editor(&mut self, msg: EditorMessage) -> Task<Message> {
        if !matches!(
            msg,
            EditorMessage::OpenTreeContextMenu { .. }
                | EditorMessage::OpenTabContextMenu(_)
                | EditorMessage::CodeAction { .. }
                | EditorMessage::LspPollEvents
                | EditorMessage::ExternalFilePolled { .. }
                | EditorMessage::GitBranchLoaded { .. }
                | EditorMessage::GitLineMarksLoaded { .. }
        ) {
            self.state.editor.tree_context_menu = None;
            self.state.editor.code_context_menu = None;
            self.state.editor.tab_context_menu = None;
        }
        let msg = match self.update_editor_terminal(msg) {
            Ok(task) => return task,
            Err(remaining) => remaining,
        };
        let msg = match self.update_editor_tabs_and_chrome(msg) {
            Ok(task) => return task,
            Err(remaining) => remaining,
        };
        let msg = match self.update_editor_lsp_and_advanced(msg) {
            Ok(task) => return task,
            Err(remaining) => remaining,
        };
        use EditorMessage::*;
        match msg {
            RefreshTree => {
                let ws = self.state.active_session_workspace();
                if ws.trim().is_empty() {
                    return Task::none();
                }
                if self.state.editor.tree_root.as_deref() != Some(ws.as_str()) {
                    self.state.editor.reset_for_workspace(ws.clone());
                }
                let mut dirs: Vec<String> = self.state.editor.expanded_dirs.iter().cloned().collect();
                if !dirs.iter().any(|d| d.is_empty()) {
                    dirs.push(String::new());
                }
                let mut tasks: Vec<Task<Message>> = dirs
                    .into_iter()
                    .map(|rel| self.load_workspace_dir_task(ws.clone(), rel))
                    .collect();
                tasks.push(self.load_workspace_git_status_task(ws));
                Task::batch(tasks)
            }
            ToggleDir(rel) => {
                let ws = self.state.active_session_workspace();
                self.state.editor.selected_tree_path = Some(rel.clone());
                self.state.editor.selected_tree_is_dir = true;
                if self.state.editor.expanded_dirs.contains(&rel) {
                    self.state.editor.expanded_dirs.remove(&rel);
                    Task::none()
                } else {
                    self.state.editor.expanded_dirs.insert(rel.clone());
                    if !self.state.editor.dir_children.contains_key(&rel) {
                        self.load_workspace_dir_task(ws, rel)
                    } else {
                        Task::none()
                    }
                }
            }
            DirLoaded {
                workspace,
                rel_dir,
                entries,
            } => {
                self.state.editor.loading_dirs.remove(&rel_dir);
                if self.state.active_session_workspace() == workspace {
                    self.state.editor.tree_root = Some(workspace);
                    self.state.editor.dir_children.insert(rel_dir, entries);
                }
                Task::none()
            }
            GitStatusLoaded { workspace, status } => {
                if self.state.active_session_workspace() == workspace {
                    self.state.editor.git_status = status;
                }
                Task::none()
            }
            CollapseAllDirs => {
                self.state.editor.expanded_dirs.clear();
                self.state.editor.expanded_dirs.insert(String::new());
                Task::none()
            }
            SelectTreeEntry { path, is_dir } => {
                self.state.editor.selected_tree_path = Some(path);
                self.state.editor.selected_tree_is_dir = is_dir;
                Task::none()
            }
            RevealPathInTree(rel_path) => {
                let ws = self.state.active_session_workspace();
                let norm = rel_path.trim_matches('/').replace('\\', "/");
                if norm.is_empty() {
                    return Task::none();
                }
                self.state.editor.sidebar_tab = EditorSidebarTab::Explorer;
                self.state.editor.tree_filter.clear();
                self.state.editor.tree_filter_hits.clear();
                self.state.editor.right_show_explorer = !self.state.editor_overview;
                let mut tasks = vec![self.ensure_editor_tree_loaded()];
                let mut accum = String::new();
                for seg in norm.split('/') {
                    if !accum.is_empty() {
                        accum.push('/');
                    }
                    accum.push_str(seg);
                    self.state.editor.expanded_dirs.insert(accum.clone());
                    if !self.state.editor.dir_children.contains_key(&accum) {
                        tasks.push(self.load_workspace_dir_task(ws.clone(), accum.clone()));
                    }
                }
                self.state.editor.selected_tree_path = Some(norm);
                self.state.editor.selected_tree_is_dir = true;
                Task::batch(tasks)
            }
            ToggleRightExplorer => {
                self.state.editor.right_show_explorer = !self.state.editor.right_show_explorer;
                if self.state.editor.right_show_explorer {
                    self.ensure_editor_tree_loaded()
                } else {
                    Task::none()
                }
            }
            SetSidebarTab(tab) => {
                self.state.editor.sidebar_tab = tab;
                match tab {
                    EditorSidebarTab::Explorer => self.ensure_editor_tree_loaded(),
                    EditorSidebarTab::SourceControl => self.update(Message::LoadGit),
                    EditorSidebarTab::Search => Task::none(),
                }
            }
            TreeFilterChanged(query) => {
                self.state.editor.tree_filter = query.clone();
                if query.trim().is_empty() {
                    self.state.editor.tree_filter_hits.clear();
                    return Task::none();
                }
                let ws = self.state.active_session_workspace();
                Task::perform(
                    async move {
                        let ws_c = ws.clone();
                        let q_c = query.clone();
                        let hits = tokio::task::spawn_blocking(move || {
                            search_workspace_files_fuzzy(&ws_c, &q_c, 80)
                        })
                        .await
                        .unwrap_or_default();
                        Message::Editor(TreeFilterLoaded {
                            workspace: ws,
                            query,
                            hits,
                        })
                    },
                    |m| m,
                )
            }
            TreeFilterLoaded {
                workspace,
                query,
                hits,
            } => {
                if self.state.active_session_workspace() == workspace
                    && self.state.editor.tree_filter == query
                {
                    self.state.editor.tree_filter_hits = hits;
                }
                Task::none()
            }

            StartNewFile(parent) => {
                let target = if parent.is_empty() {
                    self.state.editor.target_parent_dir()
                } else {
                    parent
                };
                self.state.editor.sidebar_tab = EditorSidebarTab::Explorer;
                self.state.editor.inline_fs_op = Some(InlineFsOp::NewFile {
                    parent_dir: target,
                    draft: String::new(),
                });
                Task::none()
            }
            StartNewFolder(parent) => {
                let target = if parent.is_empty() {
                    self.state.editor.target_parent_dir()
                } else {
                    parent
                };
                self.state.editor.sidebar_tab = EditorSidebarTab::Explorer;
                self.state.editor.inline_fs_op = Some(InlineFsOp::NewFolder {
                    parent_dir: target,
                    draft: String::new(),
                });
                Task::none()
            }
            StartRename(old_path) => {
                self.state.editor.sidebar_tab = EditorSidebarTab::Explorer;
                self.state.editor.inline_fs_op = Some(InlineFsOp::Rename {
                    draft: old_path.clone(),
                    old_path,
                });
                Task::none()
            }
            InlineFsDraftChanged(val) => {
                if let Some(op) = &mut self.state.editor.inline_fs_op {
                    match op {
                        InlineFsOp::NewFile { draft, .. }
                        | InlineFsOp::NewFolder { draft, .. }
                        | InlineFsOp::Rename { draft, .. } => *draft = val,
                    }
                }
                Task::none()
            }
            CancelInlineFs => {
                self.state.editor.inline_fs_op = None;
                Task::none()
            }
            CommitInlineFs => {
                let Some(op) = self.state.editor.inline_fs_op.take() else {
                    return Task::none();
                };
                let ws = self.state.active_session_workspace();
                match op {
                    InlineFsOp::NewFile { parent_dir, draft } => {
                        let clean = draft.trim().replace('\\', "/");
                        if clean.is_empty() {
                            return Task::none();
                        }
                        let rel = if parent_dir.is_empty() || clean.contains('/') {
                            clean
                        } else {
                            format!("{parent_dir}/{clean}")
                        };
                        match create_workspace_file(&ws, &rel) {
                            Ok(created) => {
                                let pdir = created
                                    .rsplit_once('/')
                                    .map_or(String::new(), |(p, _)| p.to_owned());
                                if !pdir.is_empty() {
                                    self.state.editor.expanded_dirs.insert(pdir.clone());
                                }
                                self.state.editor.right_show_explorer = false;
                                let t_refresh = self.update_editor(RefreshTree);
                                let t_open = self.update(Message::PreviewFile(created.clone()));
                                let t_toast = self.notify_toast(format!("已新建文件 {created}"), false);
                                Task::batch([t_refresh, t_open, t_toast])
                            }
                            Err(e) => self.notify_toast(format!("新建文件失败：{e:#}"), true),
                        }
                    }
                    InlineFsOp::NewFolder { parent_dir, draft } => {
                        let clean = draft.trim().replace('\\', "/");
                        if clean.is_empty() {
                            return Task::none();
                        }
                        let rel = if parent_dir.is_empty() || clean.contains('/') {
                            clean
                        } else {
                            format!("{parent_dir}/{clean}")
                        };
                        match create_workspace_folder(&ws, &rel) {
                            Ok(created) => {
                                self.state.editor.expanded_dirs.insert(created.clone());
                                self.state.editor.selected_tree_path = Some(created.clone());
                                self.state.editor.selected_tree_is_dir = true;
                                let t_refresh = self.update_editor(RefreshTree);
                                let t_toast = self.notify_toast(format!("已新建文件夹 {created}"), false);
                                Task::batch([t_refresh, t_toast])
                            }
                            Err(e) => self.notify_toast(format!("新建文件夹失败：{e:#}"), true),
                        }
                    }
                    InlineFsOp::Rename { old_path, draft } => {
                        let clean = draft.trim().replace('\\', "/");
                        if clean.is_empty() || clean == old_path {
                            return Task::none();
                        }
                        match rename_workspace_entry(&ws, &old_path, &clean) {
                            Ok(new_rel) => {
                                for tab in &mut self.state.open_preview_tabs {
                                    if tab.path == old_path {
                                        tab.diff = None;
                                        tab.path = new_rel.clone();
                                    } else if let Some(rest) =
                                        tab.path.strip_prefix(&format!("{old_path}/"))
                                    {
                                        tab.diff = None;
                                        tab.path = format!("{new_rel}/{rest}");
                                    }
                                }
                                self.state.editor.selected_tree_path = Some(new_rel.clone());
                                let t_refresh = self.update_editor(RefreshTree);
                                let t_toast = self.notify_toast(format!("已重命名为 {new_rel}"), false);
                                Task::batch([t_refresh, t_toast])
                            }
                            Err(e) => self.notify_toast(format!("重命名失败：{e:#}"), true),
                        }
                    }
                }
            }
            RequestDeleteEntry(path, is_dir) => {
                let kind = if is_dir { "文件夹及其全部内容" } else { "文件" };
                self.update(Message::RequestConfirm(ConfirmDialogState {
                    title: format!("删除工作区{kind}？"),
                    body: format!("确定永久删除 `{path}` 吗？此操作无法撤销。"),
                    confirm_label: "确认删除".into(),
                    action: ConfirmAction::DeleteWorkspaceEntry(path),
                }))
            }
            RevealInSystemExplorer(path) => {
                let workspace = self.state.active_session_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || reveal_workspace_entry(&workspace, &path))
                            .await
                            .map_err(|e| e.to_string())?
                            .map_err(|e| format!("{e:#}"))
                    },
                    |result| Message::Editor(SystemExplorerOpened(result)),
                )
            }
            SystemExplorerOpened(Ok(())) => Task::none(),
            SystemExplorerOpened(Err(err)) => {
                self.notify_toast(format!("无法打开系统文件管理器：{err}"), true)
            }

            GlobalQueryChanged(q) => {
                self.state.editor.global_query = q;
                self.state.editor.global_error = None;
                Task::none()
            }
            GlobalReplaceQueryChanged(q) => {
                self.state.editor.global_replace_query = q;
                Task::none()
            }
            ToggleGlobalReplaceOpen => {
                self.state.editor.global_replace_open = !self.state.editor.global_replace_open;
                Task::none()
            }
            ToggleGlobalCase => {
                self.state.editor.global_case_sensitive = !self.state.editor.global_case_sensitive;
                if !self.state.editor.global_query.trim().is_empty() {
                    self.update_editor(RunGlobalSearch)
                } else {
                    Task::none()
                }
            }
            ToggleGlobalWholeWord => {
                self.state.editor.global_whole_word = !self.state.editor.global_whole_word;
                if !self.state.editor.global_query.trim().is_empty() {
                    self.update_editor(RunGlobalSearch)
                } else {
                    Task::none()
                }
            }
            ToggleGlobalRegex => {
                self.state.editor.global_regex = !self.state.editor.global_regex;
                if !self.state.editor.global_query.trim().is_empty() {
                    self.update_editor(RunGlobalSearch)
                } else {
                    Task::none()
                }
            }
            GlobalIncludeChanged(v) => {
                self.state.editor.global_include = v;
                Task::none()
            }
            GlobalExcludeChanged(v) => {
                self.state.editor.global_exclude = v;
                Task::none()
            }
            RunGlobalSearch => {
                let query = self.state.editor.global_query.trim().to_owned();
                if query.is_empty() {
                    self.state.editor.global_results.clear();
                    self.state.editor.global_error = None;
                    self.state.editor.global_searching = false;
                    return Task::none();
                }
                let ws = self.state.active_session_workspace();
                let opts = WorkspaceSearchOptions {
                    case_sensitive: self.state.editor.global_case_sensitive,
                    whole_word: self.state.editor.global_whole_word,
                    use_regex: self.state.editor.global_regex,
                    include_glob: self.state.editor.global_include.clone(),
                    exclude_glob: self.state.editor.global_exclude.clone(),
                };
                self.state.editor.global_searching = true;
                self.state.editor.global_error = None;
                Task::perform(
                    async move {
                        let ws_c = ws.clone();
                        let q_c = query.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            search_workspace_text_opts(&ws_c, &q_c, &opts, 240)
                        })
                        .await
                        .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
                        match res {
                            Ok(groups) => Message::Editor(GlobalSearchLoaded {
                                workspace: ws,
                                query,
                                groups,
                                error: None,
                            }),
                            Err(err) => Message::Editor(GlobalSearchLoaded {
                                workspace: ws,
                                query,
                                groups: Vec::new(),
                                error: Some(format!("{err:#}")),
                            }),
                        }
                    },
                    |m| m,
                )
            }
            GlobalSearchLoaded {
                workspace,
                query,
                groups,
                error,
            } => {
                if self.state.active_session_workspace() == workspace
                    && self.state.editor.global_query.trim() == query
                {
                    self.state.editor.global_searching = false;
                    self.state.editor.global_results = groups;
                    self.state.editor.global_error = error;
                }
                Task::none()
            }
            GlobalReplaceInFile(path) => self.run_global_replace(Some(path)),
            GlobalReplaceAll => self.run_global_replace(None),
            GlobalReplaceDone {
                workspace,
                files,
                count,
                error,
            } => {
                if let Some(err) = error {
                    self.state.editor.global_error = Some(err.clone());
                    return self.notify_toast(format!("全局替换失败：{err}"), true);
                }
                if self.state.active_session_workspace() != workspace {
                    return Task::none();
                }
                let t_search = self.update_editor(RunGlobalSearch);
                let t_toast = self.notify_toast(
                    format!("已在 {files} 个文件中替换 {count} 处匹配"),
                    false,
                );
                Task::batch([t_search, t_toast])
            }
            ToggleOpenEditorsSection => {
                self.state.editor.open_editors_expanded = !self.state.editor.open_editors_expanded;
                Task::none()
            }
            ToggleOutlineSection => {
                self.state.editor.outline_expanded = !self.state.editor.outline_expanded;
                Task::none()
            }
            OpenGitDiffTab { path, staged } => {
                let ws = self.state.active_session_workspace();
                let path_c = path.clone();
                let t_open = self.update(Message::PreviewFile(path.clone()));
                let t_diff = Task::perform(
                    async move {
                        let p2 = path_c.clone();
                        let diff_text = tokio::task::spawn_blocking(move || {
                            read_git_file_diff_scoped(&ws, &p2, staged)
                        })
                        .await
                        .unwrap_or_default();
                        Message::Editor(GitDiffTabLoaded {
                            path: path_c,
                            staged,
                            diff_text,
                        })
                    },
                    |m| m,
                );
                Task::batch([t_open, t_diff])
            }
            GitDiffTabLoaded {
                path,
                staged: _,
                diff_text,
            } => {
                if let Some(idx) = self
                    .state
                    .open_preview_tabs
                    .iter()
                    .position(|t| t.path == path)
                {
                    self.state.active_preview_idx = idx;
                    let lines = parse_unified_diff_lines(&diff_text);
                    if let Some(tab) = self.state.open_preview_tabs.get_mut(idx) {
                        tab.diff = Some(PreviewDiff {
                            turn: 0,
                            request: iced::widget::Id::unique(),
                            visible: true,
                            split: true,
                            result: Some(Ok(std::sync::Arc::new(lines))),
                        });
                    }
                }
                Task::none()
            }

            OpenQuickOpen => {
                self.state.editor.quick_open_visible = true;
                self.state.editor.quick_open_selected = 0;
                if self.state.editor.quick_open_query.starts_with(['>', '@', ':']) {
                    self.state.editor.quick_open_query.clear();
                }
                let query = self.state.editor.quick_open_query.clone();
                let ws = self.state.active_session_workspace();
                Task::perform(
                    async move {
                        let ws_c = ws.clone();
                        let q_c = query.clone();
                        let results = tokio::task::spawn_blocking(move || {
                            search_workspace_files_fuzzy(&ws_c, &q_c, 36)
                        })
                        .await
                        .unwrap_or_default();
                        Message::Editor(QuickOpenLoaded {
                            workspace: ws,
                            query,
                            results,
                        })
                    },
                    |m| m,
                )
            }
            OpenCommandPalette => {
                self.state.editor.quick_open_visible = true;
                self.state.editor.quick_open_query = "> ".into();
                self.state.editor.quick_open_selected = 0;
                Task::none()
            }
            OpenSymbolPalette => {
                self.state.editor.quick_open_visible = true;
                self.state.editor.quick_open_query = "@".into();
                self.state.editor.quick_open_selected = 0;
                Task::none()
            }
            CloseQuickOpen => {
                self.state.editor.quick_open_visible = false;
                Task::none()
            }
            QuickOpenQueryChanged(query) => {
                self.state.editor.quick_open_query = query.clone();
                self.state.editor.quick_open_selected = 0;
                if self.state.editor.palette_mode() != PaletteMode::Files {
                    return Task::none();
                }
                let ws = self.state.active_session_workspace();
                Task::perform(
                    async move {
                        let ws_c = ws.clone();
                        let q_c = query.clone();
                        let results = tokio::task::spawn_blocking(move || {
                            search_workspace_files_fuzzy(&ws_c, &q_c, 36)
                        })
                        .await
                        .unwrap_or_default();
                        Message::Editor(QuickOpenLoaded {
                            workspace: ws,
                            query,
                            results,
                        })
                    },
                    |m| m,
                )
            }
            QuickOpenLoaded {
                workspace,
                query,
                results,
            } => {
                if self.state.active_session_workspace() == workspace
                    && self.state.editor.quick_open_query == query
                {
                    self.state.editor.quick_open_results = results;
                    self.state.editor.quick_open_selected = 0;
                }
                Task::none()
            }
            QuickOpenStep(delta) => {
                let len = match self.state.editor.palette_mode() {
                    PaletteMode::Commands => crate::views::editor::command_palette::filter_palette_commands(
                        self.state.editor.palette_stripped_query(),
                    )
                    .len(),
                    PaletteMode::Symbols => self
                        .state
                        .active_preview_tab()
                        .map(|t| t.code.outline().len())
                        .unwrap_or(0),
                    PaletteMode::GotoLine => 1,
                    PaletteMode::Files => self.state.editor.quick_open_results.len(),
                };
                if len > 0 {
                    let cur = self.state.editor.quick_open_selected as i32;
                    let next = (cur + delta).rem_euclid(len as i32) as usize;
                    self.state.editor.quick_open_selected = next;
                }
                Task::none()
            }
            QuickOpenConfirm(explicit) => {
                let mode = self.state.editor.palette_mode();
                let stripped = self.state.editor.palette_stripped_query().to_owned();
                let selected = self.state.editor.quick_open_selected;
                self.state.editor.quick_open_visible = false;

                match mode {
                    PaletteMode::Commands => {
                        let cmds = crate::views::editor::command_palette::filter_palette_commands(&stripped);
                        if let Some(cmd) = cmds.get(selected) {
                            return self.update_editor(RunPaletteCommand(cmd.id.to_owned()));
                        }
                        Task::none()
                    }
                    PaletteMode::Symbols => {
                        let q_lower = stripped.to_ascii_lowercase();
                        let chosen = self.state.active_preview_tab().and_then(|t| {
                            let path = t.path.clone();
                            t.code
                                .outline()
                                .into_iter()
                                .filter(|s| q_lower.is_empty() || s.name.to_ascii_lowercase().contains(&q_lower))
                                .nth(selected)
                                .map(|s| (path, s.line))
                        });
                        if let Some((path, line)) = chosen {
                            return self.update_editor(JumpToLocation { path, line });
                        }
                        Task::none()
                    }
                    PaletteMode::GotoLine => {
                        self.state.editor.goto_line_draft = stripped;
                        self.update_editor(GotoLineConfirm)
                    }
                    PaletteMode::Files => {
                        let chosen = explicit.or_else(|| {
                            self.state.editor.quick_open_results.get(selected).cloned()
                        });
                        if let Some(path) = chosen {
                            self.state.editor.right_show_explorer = false;
                            self.update(Message::PreviewFile(path))
                        } else {
                            Task::none()
                        }
                    }
                }
            }
            RunPaletteCommand(cmd_id) => {
                self.state.editor.quick_open_visible = false;
                self.execute_palette_command(&cmd_id)
            }

            OpenFind { with_replace } => {
                self.state.editor.find_open = true;
                self.state.editor.replace_open = with_replace || self.state.editor.replace_open;
                self.state.editor.goto_line_open = false;
                if let Some((sel_opt, doc)) = self.state.active_preview_tab().map(|tab| {
                    let sel = tab
                        .code
                        .primary_selection_text()
                        .filter(|s| !s.trim().is_empty() && !s.contains('\n'));
                    (sel, tab.code.clone())
                }) {
                    if let Some(sel) = sel_opt {
                        self.state.editor.find_query = sel;
                    }
                    self.state.editor.recompute_find_matches_for_doc(&doc);
                }
                Task::none()
            }
            CloseFind => {
                self.state.editor.find_open = false;
                self.state.editor.replace_open = false;
                self.state.editor.find_matches.clear();
                self.state.editor.find_error = None;
                Task::none()
            }
            FindQueryChanged(q) => {
                self.state.editor.find_query = q;
                self.state.editor.find_current = 0;
                if let Some(doc) = self.state.active_preview_tab().map(|t| t.code.clone()) {
                    self.state.editor.recompute_find_matches_for_doc(&doc);
                }
                self.focus_current_find_match()
            }
            ReplaceQueryChanged(q) => {
                self.state.editor.replace_query = q;
                Task::none()
            }
            ToggleFindCase => {
                self.state.editor.find_case_sensitive = !self.state.editor.find_case_sensitive;
                if let Some(doc) = self.state.active_preview_tab().map(|t| t.code.clone()) {
                    self.state.editor.recompute_find_matches_for_doc(&doc);
                }
                self.focus_current_find_match()
            }
            ToggleFindWholeWord => {
                self.state.editor.find_whole_word = !self.state.editor.find_whole_word;
                if let Some(doc) = self.state.active_preview_tab().map(|t| t.code.clone()) {
                    self.state.editor.recompute_find_matches_for_doc(&doc);
                }
                self.focus_current_find_match()
            }
            ToggleFindRegex => {
                self.state.editor.find_regex = !self.state.editor.find_regex;
                if let Some(doc) = self.state.active_preview_tab().map(|t| t.code.clone()) {
                    self.state.editor.recompute_find_matches_for_doc(&doc);
                }
                self.focus_current_find_match()
            }
            FindStep(delta) => {
                let len = self.state.editor.find_matches.len();
                if len == 0 {
                    return Task::none();
                }
                let next = (self.state.editor.find_current as i32 + delta).rem_euclid(len as i32) as usize;
                self.state.editor.find_current = next;
                self.focus_current_find_match()
            }
            ReplaceCurrent => {
                if self.state.editor.find_query.is_empty() || self.state.editor.find_matches.is_empty() {
                    return Task::none();
                }
                let idx = self.state.editor.find_current.min(self.state.editor.find_matches.len() - 1);
                let matched = self.state.editor.find_matches[idx];
                let repl = self.state.editor.replace_query.clone();
                let editable = self
                    .state
                    .active_preview_tab()
                    .and_then(|t| t.doc.as_ref())
                    .is_some_and(|d| d.editable && !d.binary && !d.truncated);
                if !editable {
                    return self.notify_toast("当前文件不可编辑", true);
                }
                if let Some(tab) = self.state.active_preview_tab_mut() {
                    tab.code.replace_match(matched, &repl);
                    let next_text = tab.code.text();
                    tab.dirty = tab.doc.as_ref().is_some_and(|d| next_text != d.text);
                    let doc_snap = tab.code.clone();
                    self.state.editor.recompute_find_matches_for_doc(&doc_snap);
                    return Task::batch([self.focus_current_find_match(), self.lsp_sync_active_tab()]);
                }
                Task::none()
            }
            ReplaceAll => {
                if self.state.editor.find_query.is_empty() {
                    return Task::none();
                }
                let repl = self.state.editor.replace_query.clone();
                let query = self.state.editor.search_query();
                let editable = self
                    .state
                    .active_preview_tab()
                    .and_then(|t| t.doc.as_ref())
                    .is_some_and(|d| d.editable && !d.binary && !d.truncated);
                if !editable {
                    return self.notify_toast("当前文件不可编辑", true);
                }
                let Some(tab) = self.state.active_preview_tab_mut() else {
                    return Task::none();
                };
                match tab.code.replace_all(&query, &repl) {
                    Ok(0) => Task::none(),
                    Ok(count) => {
                        let next_text = tab.code.text();
                        tab.dirty = tab.doc.as_ref().is_some_and(|d| next_text != d.text);
                        let doc_snap = tab.code.clone();
                        self.state.editor.recompute_find_matches_for_doc(&doc_snap);
                        Task::batch([
                            self.lsp_sync_active_tab(),
                            self.notify_toast(format!("已替换 {count} 处匹配"), false),
                        ])
                    }
                    Err(err) => self.notify_toast(err, true),
                }
            }

            OpenGotoLine => {
                self.state.editor.goto_line_open = true;
                self.state.editor.find_open = false;
                self.state.editor.goto_line_draft.clear();
                Task::none()
            }
            CloseGotoLine => {
                self.state.editor.goto_line_open = false;
                Task::none()
            }
            GotoLineDraftChanged(v) => {
                self.state.editor.goto_line_draft = v;
                Task::none()
            }
            GotoLineConfirm => {
                let raw = self.state.editor.goto_line_draft.trim().to_owned();
                self.state.editor.goto_line_open = false;
                let (line, col) = if let Some((l, c)) = raw.split_once(':') {
                    (
                        l.trim().parse::<usize>().unwrap_or(0),
                        c.trim().parse::<usize>().unwrap_or(1).saturating_sub(1),
                    )
                } else {
                    (raw.parse::<usize>().unwrap_or(0), 0)
                };
                if line == 0 {
                    return Task::none();
                }
                if let Some(tab) = self.state.active_preview_tab_mut() {
                    let max_line = tab.code.line_count().max(1);
                    let target = line.min(max_line);
                    tab.code.set_cursor(qa_editor_core::Pos::new(target - 1, col));
                    tab.highlight_lines = Some((target, target));
                    tab.markdown_source = true;
                    Self::scroll_tab_to_doc_line(tab, target);
                }
                Task::none()
            }

            CodeAction { pane, action } => self.handle_code_editor_action(pane, action),
            CloseCodeContextMenu => {
                self.state.editor.code_context_menu = None;
                Task::none()
            }
            CycleIndentSpec => self.cycle_active_indent_spec(),
            ToggleLineEnding => self.toggle_active_line_ending(),
            FoldAll => {
                if let Some(tab) = self.state.active_preview_tab_mut() {
                    tab.code.fold_all();
                }
                Task::none()
            }
            UnfoldAll => {
                if let Some(tab) = self.state.active_preview_tab_mut() {
                    tab.code.unfold_all();
                }
                Task::none()
            }

            Undo => self.handle_code_editor_action(
                self.state.editor.focused_pane,
                qa_editor_core::CodeEditorAction::Undo,
            ),
            Redo => self.handle_code_editor_action(
                self.state.editor.focused_pane,
                qa_editor_core::CodeEditorAction::Redo,
            ),
            InsertTabIndent => self.handle_code_editor_action(
                self.state.editor.focused_pane,
                qa_editor_core::CodeEditorAction::Indent { outdent: false },
            ),
            InsertNewlineIndent => self.handle_code_editor_action(
                self.state.editor.focused_pane,
                qa_editor_core::CodeEditorAction::InsertNewline,
            ),
            StepFontSize(delta) => {
                self.state.editor.font_size =
                    (self.state.editor.font_size + delta as f32).clamp(10.0, 20.0);
                Task::none()
            }
            ToggleWordWrap => {
                self.state.editor.word_wrap = !self.state.editor.word_wrap;
                Task::none()
            }
            AskAiAboutActiveFile => {
                let Some((path, highlight_lines)) = self
                    .state
                    .active_preview_tab()
                    .map(|tab| (tab.path.clone(), tab.highlight_lines))
                else {
                    return Task::none();
                };
                let mention = if let Some((s, e)) = highlight_lines {
                    if s == e {
                        format!("@{path}#L{s} ")
                    } else {
                        format!("@{path}#L{s}-{e} ")
                    }
                } else {
                    format!("@{path} ")
                };
                let next_draft = if self.state.draft.trim().is_empty() {
                    format!("请帮我分析并优化 {mention}")
                } else {
                    format!("{} {mention}", self.state.draft.trim_end())
                };
                self.state.set_draft(next_draft);
                self.notify_toast(
                    format!("已将 {} 引用添加到 AI 对话框", workspace_basename(&path)),
                    false,
                )
            }
            _ => Task::none(),
        }
    }

    fn run_global_replace(&mut self, single_file: Option<String>) -> Task<Message> {
        let query = self.state.editor.global_query.trim().to_owned();
        if query.is_empty() {
            return Task::none();
        }
        let ws = self.state.active_session_workspace();
        let repl = self.state.editor.global_replace_query.clone();
        let opts = WorkspaceSearchOptions {
            case_sensitive: self.state.editor.global_case_sensitive,
            whole_word: self.state.editor.global_whole_word,
            use_regex: self.state.editor.global_regex,
            include_glob: self.state.editor.global_include.clone(),
            exclude_glob: self.state.editor.global_exclude.clone(),
        };
        Task::perform(
            async move {
                let ws_c = ws.clone();
                let res = tokio::task::spawn_blocking(move || {
                    replace_workspace_text_opts(&ws_c, &query, &repl, &opts, single_file.as_deref())
                })
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
                match res {
                    Ok((files, count)) => Message::Editor(EditorMessage::GlobalReplaceDone {
                        workspace: ws,
                        files,
                        count,
                        error: None,
                    }),
                    Err(err) => Message::Editor(EditorMessage::GlobalReplaceDone {
                        workspace: ws,
                        files: 0,
                        count: 0,
                        error: Some(format!("{err:#}")),
                    }),
                }
            },
            |m| m,
        )
    }

    fn focus_current_find_match(&mut self) -> Task<Message> {
        let Some(&matched) = self
            .state
            .editor
            .find_matches
            .get(self.state.editor.find_current)
        else {
            return Task::none();
        };
        let line_1 = matched.line + 1;
        if let Some(tab) = self.state.active_preview_tab_mut() {
            tab.code.set_selection(matched.start_pos(), matched.end_pos());
            tab.highlight_lines = None;
            tab.markdown_source = true;
            Self::scroll_tab_to_doc_line(tab, line_1);
        }
        Task::none()
    }
}

//! Chat transcript actions, approval and permission decisions, and composer completion.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;

fn transcript_path_is_absolute(path: &str) -> bool {
    let path = strip_verbatim_prefix(path).replace('\\', "/");
    path.starts_with('/') || path.as_bytes().get(1..3) == Some(b":/")
}

impl QuickAgentApp {
    pub(super) fn update_chat_actions(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::SideTranscript(task_id, action) => self.update_side_transcript(task_id, action),
            Message::TranscriptMutationDone(task_id, result) => match result {
                Ok(msg) => {
                    let mut batch = vec![self.notify_toast(msg, false)];
                    if self.state.active_task_id.as_deref() == Some(task_id.as_str()) {
                        batch.push(self.poll_main_chat(task_id.clone()));
                    }
                    if self.state.code_chat.task_id.as_deref() == Some(task_id.as_str()) {
                        batch.push(self.poll_code_chat(task_id));
                    }
                    Task::batch(batch)
                }
                Err(err) => self.notify_toast(err, true),
            },
            Message::ToggleToolExpand(seq) => {
                self.state.chat_disclosure_revision = self.state.chat_disclosure_revision.wrapping_add(1);
                if self.state.expanded_tools.remove(&seq) {
                    self.state.tool_details.remove(&seq);
                    self.state.pending_tool_details.remove(&seq);
                    let prefix = format!("{seq}.");
                    self.state.toggled_json_paths.retain(|path| !path.starts_with(&prefix));
                    return Task::none();
                }
                self.state.expanded_tools.insert(seq);
                let Some(detail_seq) = self.state.transcript_blocks.iter().find_map(|block| match block {
                    TranscriptBlock::Tool { seq: id, detail_seq, .. } if *id == seq => *detail_seq,
                    _ => None,
                }) else { return Task::none(); };
                let (Some(client), Some(task_id)) = (self.state.client.clone(), self.state.active_task_id.clone()) else {
                    return Task::none();
                };
                self.state.pending_tool_details.insert(seq);
                Task::perform(async move {
                    let requested_task = task_id.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        client.get_task_event(&requested_task, detail_seq)
                            .map(|ev| compact_tool_result(&ev))
                            .map_err(|e| e.to_string())
                    }).await.unwrap_or_else(|e| Err(e.to_string()));
                    (task_id, seq, detail_seq, result)
                }, |(task_id, seq, detail_seq, result)| Message::ToolDetailLoaded {
                    task_id, seq, detail_seq, result,
                })
            }
            Message::ToolDetailLoaded { task_id, seq, detail_seq, result } => {
                if self.state.active_task_id.as_deref() != Some(&task_id)
                    || !self.state.expanded_tools.contains(&seq)
                    || !self.state.transcript_blocks.iter().any(|block| matches!(block,
                        TranscriptBlock::Tool { seq: id, detail_seq: Some(source), .. }
                            if *id == seq && *source == detail_seq))
                    || !self.state.pending_tool_details.remove(&seq)
                {
                    return Task::none();
                }
                match result {
                    Ok(text) => { self.state.tool_details.insert(seq, text); }
                    Err(err) => return self.notify_toast(format!("加载完整工具输出失败: {err}"), true),
                }
                Task::none()
            }
            Message::ToggleJsonNode(path_key) => {
                self.state.chat_disclosure_revision = self.state.chat_disclosure_revision.wrapping_add(1);
                if !self.state.toggled_json_paths.remove(&path_key) {
                    self.state.toggled_json_paths.insert(path_key);
                }
                Task::none()
            }
            Message::ToggleProcessExpand(seq) => {
                self.state.chat_disclosure_revision = self.state.chat_disclosure_revision.wrapping_add(1);
                if !self.state.expanded_process.remove(&seq) {
                    self.state.expanded_process.insert(seq);
                }
                Task::none()
            }
            Message::TogglePlanExpand => {
                let all_done = !self.state.cached_plan.is_empty()
                    && self
                        .state
                        .cached_plan
                        .iter()
                        .all(|s| matches!(s.status.as_str(), "done" | "completed"));
                let current = self.state.plan_expanded.unwrap_or(!all_done);
                self.state.plan_expanded = Some(!current);
                Task::none()
            }
            Message::DismissApproval(key) => {
                self.state.dismissed_approvals.insert(key);
                Task::none()
            }
            Message::DecideApproval(target, key, decision) => {
                let Some(ap) = self.state.pending_approval(target, &key) else { return Task::none(); };
                if (ap.once_only && !matches!(decision.as_str(), "once" | "deny"))
                    || (decision == "project" && !ap.allow_project)
                {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                if !self.state.submitted_approvals.insert(key.clone()) { return Task::none(); }
                let request = key.clone();
                Task::perform(async move {
                    tokio::task::spawn_blocking(move || {
                        client.decide_approval(&request.task_id, &request.call_id, &decision)
                            .map(|_| format!("已提交审批：{decision}"))
                            .map_err(|err| format!("{err:#}"))
                    }).await.unwrap_or_else(|err| Err(err.to_string()))
                }, move |result| Message::ApprovalSubmitted(key.clone(), result))
            }
            Message::ApprovalSubmitted(key, result) => {
                if result.is_err() {
                    self.state.submitted_approvals.remove(&key);
                }
                self.update(Message::TranscriptMutationDone(key.task_id, result))
            }
            Message::ApprovalDecided(res) => match res {
                Ok(msg) => {
                    let mut batch = vec![
                        self.notify_toast(msg, false),
                        self.update(Message::RefreshTick),
                    ];
                    // RefreshTick skips non-running tasks, but actions like UndoTurnChanges
                    // mutate completed/cancelled sessions and emit a new `workspace/changes` event.
                    if let Some(tid) = self.state.active_task_id.clone()
                        && !self.state.is_active_running()
                    {
                        batch.push(self.poll_main_chat(tid));
                    }
                    Task::batch(batch)
                }
                Err(e) => self.notify_toast(e, true),
            },
            Message::RewindDone(tid, Ok(prefill)) => {
                self.state
                    .prompt_queues
                    .retain(|(_, session), _| session != &tid);
                if let Some(task) = self.state.tasks.iter_mut().find(|t| t.task_id == tid)
                    && matches!(
                        task.status.as_str(),
                        "running" | "queued" | "in_progress" | "cancelling"
                    )
                {
                    task.status = "completed".into();
                }
                let mut batch = vec![
                    self.notify_toast("已回退至该轮次", false),
                    self.update(Message::RefreshTick),
                ];
                if self.state.active_task_id.as_deref() == Some(tid.as_str()) {
                    if !prefill.is_empty() {
                        self.state.set_draft(prefill);
                    }
                    batch.push(self.update(Message::SelectTask(tid)));
                } else if self.state.code_chat.task_id.as_deref() == Some(tid.as_str()) {
                    if !prefill.is_empty() {
                        self.state.set_code_chat_draft(prefill);
                    }
                    batch.push(self.update(Message::CodeChatSelectTask(tid)));
                } else if !prefill.is_empty() {
                    self.state.set_draft(prefill);
                }
                Task::batch(batch)
            }
            Message::RewindDone(_tid, Err(e)) => self.notify_toast(e, true),
            Message::AcceptNoteProposal(call_id, note) => {
                self.state.dismissed_notes.insert(call_id);
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .add_project_note(&ws, &note)
                                .map(|_| "已写入 AGENTS.md 项目笔记".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ApprovalDecided,
                )
            }
            Message::DismissNoteProposal(call_id) => {
                self.state.dismissed_notes.insert(call_id);
                Task::none()
            }
            Message::WorkspaceFileMatches(origin, workspace, query, files) => {
                let target = origin.target;
                let text = match target {
                    PermissionTarget::Main => &self.state.draft,
                    PermissionTarget::CodeChat => &self.state.code_chat.draft,
                };
                if self.state.composer_origin(target) == origin
                    && self.state.composer_workspace(target) == workspace
                    && composer_file_query(text) == Some(query.as_str())
                {
                    match target {
                        PermissionTarget::Main => self.state.file_suggestions = files,
                        PermissionTarget::CodeChat => self.state.code_chat.file_suggestions = files,
                    }
                }
                Task::none()
            }
            Message::CompleteComposer(target, insert) => {
                let text = match target {
                    PermissionTarget::Main => &self.state.draft,
                    PermissionTarget::CodeChat => &self.state.code_chat.draft,
                };
                let Some(token) = text.split_whitespace().last() else { return Task::none(); };
                if text.ends_with(char::is_whitespace) || !token.starts_with(['@', '/']) {
                    return Task::none();
                }
                let prefix = &text[..text.len() - token.len()];
                let next = format!("{prefix}{insert}");
                match target {
                    PermissionTarget::Main => {
                        self.state.set_draft(next);
                        self.state.file_suggestions.clear();
                    }
                    PermissionTarget::CodeChat => {
                        self.state.set_code_chat_draft(next);
                        self.state.code_chat.file_suggestions.clear();
                    }
                }
                Task::none()
            }
            Message::TogglePermMenu => {
                self.state.perm_menu_open = !self.state.perm_menu_open;
                if self.state.perm_menu_open {
                    self.state.model_menu_open = false;
                    self.state.workspace_menu_open = false;
                }
                Task::none()
            }
            Message::SelectPermissionMode(target, next) => {
                self.state.perm_menu_open = false;
                self.state.code_chat.perm_menu_open = false;
                if !known_permission_mode(&next) || self.state.permission_saving(target) {
                    return Task::none();
                }
                if next == "full_access" && self.state.permission_mode(target) != "full_access" {
                    self.state.risk_acknowledged = false;
                    self.state.risk_confirm_target = Some((
                        target,
                        self.state.permission_task(target).map(str::to_owned),
                    ));
                    return Task::none();
                }
                self.save_permission_mode(target, next)
            }
            Message::PermissionSaved { task_id, result } => {
                self.state.saving_permissions.remove(&task_id);
                let feedback = match result {
                    Ok(task) => {
                        let full_access = task.permission_mode.as_deref() == Some("full_access");
                        self.state.upsert_permission_task(task, true);
                        if full_access {
                            self.notify_toast("已切换到完全权限", false)
                        } else {
                            Task::none()
                        }
                    }
                    Err(err) => return self.notify_toast(format!("无法保存会话权限：{err}"), true),
                };
                Task::batch([
                    feedback,
                    self.dispatch_queued(PermissionTarget::Main, 0, false),
                    self.dispatch_queued(PermissionTarget::CodeChat, 0, false),
                ])
            }
            Message::PermissionTaskLoaded(task) => {
                if let Some(task) = task {
                    if !task.model.is_empty() && self.state.tasks.iter().any(|slot| slot.task_id == task.task_id) {
                        self.state.apply_saved_generation(task.clone());
                    }
                    self.state.upsert_permission_task(task, false);
                }
                Task::none()
            }
            Message::ToggleRiskAcknowledge => {
                self.state.risk_acknowledged = !self.state.risk_acknowledged;
                Task::none()
            }
            Message::CancelRiskConfirm => {
                self.state.risk_confirm_target = None;
                self.state.risk_acknowledged = false;
                Task::none()
            }
            Message::ConfirmFullAccess => {
                if std::mem::take(&mut self.state.risk_acknowledged)
                    && let Some((target, task_id)) = self.state.risk_confirm_target.take()
                    && self.state.permission_task(target) == task_id.as_deref()
                {
                    return self.save_permission_mode(target, "full_access".into());
                }
                Task::none()
            }
            Message::AnswerQuestion(target, session, seq, index) => {
                if self.state.permission_task(target) != Some(session.as_str())
                    || self.composer_busy(target) || self.composer_running(target)
                    || self.state.permission_saving(target) || self.state.model_saving(target)
                    || self.state.visible_pending(target).next().is_some()
                    || !self.state.composer_task(target).is_some_and(|task| task.status == "completed" && task.parent_task_id.is_none())
                {
                    return Task::none();
                }
                let Some((latest, question)) = self.state.latest_question(target) else { return Task::none(); };
                let Some(option) = question.options.get(index).filter(|_| latest == seq) else { return Task::none(); };
                let item = QueuedPrompt { text: option.label.clone(), attachments: vec![], context: None };
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                self.dispatch_composer(target, client, Some(session), item, None, false)
            }
            Message::SelectDiffFile(turn, path) => {
                let Some(task_id) = self.state.active_task_id.clone() else { return Task::none() };
                if self.state.switching_project.is_some() {
                    return self.notify_toast("正在切换项目，请稍后再操作文件", false);
                }
                let source = self.update(Message::PreviewFileAt { path: path.clone(), lines: None });
                if !matches!(classify_file_open_kind(&path), FileOpenKind::Code { .. }) {
                    return source;
                }
                let client = self.state.client.clone();
                let Some(tab) = self.state.active_preview_tab_mut() else { return source };
                if let Some(diff) = &mut tab.diff
                    && diff.turn == turn && !matches!(diff.result, Some(Err(_)))
                {
                    diff.visible = true;
                    return source;
                }
                let mut diff = PreviewDiff::pending(turn);
                let tab_id = tab.id.clone();
                let request = diff.request.clone();
                let Some(client) = client else {
                    diff.result = Some(Err("未连接到会话，无法读取更改".into()));
                    tab.diff = Some(diff);
                    return source;
                };
                tab.diff = Some(diff);
                let load = Task::perform(async move {
                    tokio::task::spawn_blocking(move || {
                        let diff = client.get_change_diff(&task_id, turn, &path)
                            .map_err(|error| format!("{error:#}"))?;
                        if diff.binary || diff.unavailable {
                            return Err("此文件没有可用的文本差异".into());
                        }
                        Ok(std::sync::Arc::new(compute_diff_render_lines(
                            &diff.old_text, diff.new_text.as_deref().unwrap_or_default(),
                        )))
                    }).await.unwrap_or_else(|error| Err(error.to_string()))
                }, move |result| Message::DiffLoaded { tab_id, request, result });
                Task::batch([source, load])
            }
            Message::DiffLoaded { tab_id, request, result } => {
                if let Some(tab) = self.state.preview_by_id_mut(&tab_id)
                    && let Some(diff) = &mut tab.diff
                    && diff.request == request
                {
                    diff.result = Some(result);
                }
                Task::none()
            }
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    fn update_side_transcript(&mut self, task_id: String, action: SideTranscriptAction) -> Task<Message> {
        if task_id.is_empty() || self.state.code_chat.task_id.as_deref() != Some(task_id.as_str()) {
            return Task::none();
        }
        let side = &mut self.state.code_chat;
        match action {
            SideTranscriptAction::ToggleProcess(seq) => {
                side.disclosure_revision = side.disclosure_revision.wrapping_add(1);
                if !side.expanded_process.remove(&seq) {
                    side.expanded_process.insert(seq);
                }
            }
            SideTranscriptAction::ToggleTool(seq) => {
                let Some(detail_seq) = side.blocks.iter().find_map(|block| match block {
                    TranscriptBlock::Tool { seq: id, detail_seq, .. } if *id == seq => Some(*detail_seq),
                    _ => None,
                }) else { return Task::none(); };
                side.disclosure_revision = side.disclosure_revision.wrapping_add(1);
                if side.expanded_tools.remove(&seq) {
                    side.tool_details.remove(&seq);
                    side.pending_tool_details.remove(&seq);
                    let prefix = format!("{seq}.");
                    side.toggled_json_paths.retain(|path| !path.starts_with(&prefix));
                } else {
                    side.expanded_tools.insert(seq);
                    let (Some(detail_seq), Some(client)) = (detail_seq, self.state.client.clone()) else {
                        return Task::none();
                    };
                    side.pending_tool_details.insert(seq);
                    return Task::perform(async move {
                        let requested_task = task_id.clone();
                        let result = tokio::task::spawn_blocking(move || {
                            client.get_task_event(&requested_task, detail_seq)
                                .map(|ev| compact_tool_result(&ev))
                                .map_err(|e| e.to_string())
                        }).await.unwrap_or_else(|e| Err(e.to_string()));
                        (task_id, result)
                    }, move |(task_id, result)| Message::SideTranscript(task_id,
                        SideTranscriptAction::ToolDetailLoaded { seq, detail_seq, result }));
                }
            }
            SideTranscriptAction::ToolDetailLoaded { seq, detail_seq, result } => {
                if !side.expanded_tools.contains(&seq)
                    || !side.blocks.iter().any(|block| matches!(block,
                        TranscriptBlock::Tool { seq: id, detail_seq: Some(source), .. }
                            if *id == seq && *source == detail_seq))
                    || !side.pending_tool_details.remove(&seq)
                {
                    return Task::none();
                }
                match result {
                    Ok(text) => {
                        side.disclosure_revision = side.disclosure_revision.wrapping_add(1);
                        side.tool_details.insert(seq, text);
                    }
                    Err(err) => return self.notify_toast(format!("加载完整工具输出失败: {err}"), true),
                }
            }
            SideTranscriptAction::ToggleJson(path) => {
                side.disclosure_revision = side.disclosure_revision.wrapping_add(1);
                if !side.toggled_json_paths.remove(&path) {
                    side.toggled_json_paths.insert(path);
                }
            }
            SideTranscriptAction::TogglePlan(expanded) => side.plan_expanded = Some(expanded),
            SideTranscriptAction::ScrollUp { near_top } => {
                side.history_start = Some(side.history_start());
                if near_top {
                    return self.update_side_transcript(task_id, SideTranscriptAction::LoadEarlier);
                }
            }
            SideTranscriptAction::LoadEarlier => {
                let start = side.history_start();
                if start > 0 {
                    side.history_start = Some(earlier_chat_start(&side.blocks, start, 0));
                    return Task::batch(self.fetch_user_images(&task_id, true));
                }
            }
            SideTranscriptAction::OpenDiff(turn, path) => {
                if !side.evidence.changes.iter().any(|change| change.turn == turn
                    && change.files.iter().any(|file| file.path == path)) {
                    return Task::none();
                }
                let navigate = self.open_side_transcript_in_main(&task_id);
                return Task::batch([navigate, self.update(Message::SelectDiffFile(turn, path))]);
            }
            SideTranscriptAction::OpenLink(href, force_file) => {
                if let Some((owner, _)) = crate::markdown_view::visual_artifact_route(&href) {
                    if owner == task_id.as_str() {
                        return self.update(Message::OpenLink(href));
                    }
                    return self.notify_toast("无法打开其他会话的图片", true);
                }
                let workspace = self.state.transcript_workspace(PermissionTarget::CodeChat);
                let parsed = parse_local_file_link(&href, "");
                if let Some(parsed) = parsed {
                    let path = if transcript_path_is_absolute(&parsed.path) {
                        parsed.path
                    } else if transcript_path_is_absolute(&workspace) {
                        format!("{}/{}", strip_verbatim_prefix(&workspace).replace('\\', "/").trim_end_matches('/'), parsed.path)
                    } else {
                        return self.notify_toast("此会话没有可用的项目路径", true);
                    };
                    let navigate = self.open_side_transcript_in_main(&task_id);
                    return Task::batch([navigate, self.update(Message::PreviewFileAt { path, lines: parsed.lines })]);
                }
                if !force_file {
                    let lower = href.trim().to_ascii_lowercase();
                    if ["https://", "http://", "mailto:", "tel:"].iter().any(|prefix| lower.starts_with(*prefix)) {
                        return self.update(Message::OpenLink(href));
                    }
                }
            }
        }
        Task::none()
    }

    fn open_side_transcript_in_main(&mut self, task_id: &str) -> Task<Message> {
        self.state.chat_sub_view = ChatSubView::Transcript;
        self.state.select_mode = false;
        if self.state.active_task_id.as_deref() == Some(task_id) {
            self.state.active_dock = ActiveDock::Home;
            self.state.hero_mode = false;
            Task::none()
        } else {
            self.update(Message::SelectTask(task_id.to_owned()))
        }
    }

    pub(super) fn trigger_draft_autocomplete(&mut self, target: PermissionTarget, text: &str) -> Task<Message> {
        let mode = match target {
            PermissionTarget::Main => {
                self.state.file_suggestions.clear();
                self.state.sidebar_mode
            }
            PermissionTarget::CodeChat => {
                self.state.code_chat.file_suggestions.clear();
                self.state.code_chat.mode.unwrap_or(SidebarMode::Code)
            }
        };
        let Some(query) = composer_file_query(text).filter(|_| mode == SidebarMode::Code) else {
            return Task::none();
        };
        let workspace = self.state.composer_workspace(target);
        if workspace.is_empty() { return Task::none(); }
        let origin = self.state.composer_origin(target);
        let query = query.to_owned();
        let root = workspace.clone();
        let needle = query.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || search_composer_files(&root, &needle)).await.unwrap_or_default()
            },
            move |files| Message::WorkspaceFileMatches(origin.clone(), workspace.clone(), query.clone(), files),
        )
    }
}

fn composer_file_query(text: &str) -> Option<&str> {
    if text.ends_with(char::is_whitespace) { return None; }
    text.split_whitespace().last()?.strip_prefix('@')
}

fn search_composer_files(root: &str, query: &str) -> Vec<String> {
    let query = query.replace('\\', "/").to_lowercase();
    let mut files: Vec<_> = list_preview_files(root, 20_000).into_iter().filter_map(|path| {
        let lower = path.to_lowercase();
        let name = lower.rsplit('/').next().unwrap_or(&lower);
        let score = if name == query || lower == query { 0 }
            else if name.starts_with(&query) { 1 }
            else if lower.starts_with(&query) { 2 }
            else if lower.contains(&query) { 3 }
            else { return None; };
        Some((score, path))
    }).collect();
    files.sort_unstable();
    files.into_iter().take(20).map(|(_, path)| path).collect()
}

#[cfg(test)]
mod rewind_runtime_tests {
    use super::*;
    use crate::kernel::TaskItem;
    use crate::state::QueuedPrompt;
    use iced::Size;

    #[test]
    fn runtime_rewind_done_clears_running_status_queues_and_restores_matching_composer() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_task_id = Some("main-task".into());
        app.state.code_chat.task_id = Some("side-task".into());
        app.state.tasks = vec![
            TaskItem {
                task_id: "main-task".into(),
                status: "running".into(),
                ..Default::default()
            },
            TaskItem {
                task_id: "side-task".into(),
                status: "running".into(),
                ..Default::default()
            },
        ];
        app.state
            .prompt_queue_mut(PermissionTarget::Main, Some("main-task"))
            .items
            .push(QueuedPrompt {
                text: "queued follow-up".into(),
                attachments: Vec::new(),
                context: None,
            });
        app.state
            .prompt_queue_mut(PermissionTarget::CodeChat, Some("side-task"))
            .items
            .push(QueuedPrompt {
                text: "side queued".into(),
                attachments: Vec::new(),
                context: None,
            });

        let _ = app.update(Message::RewindDone(
            "main-task".into(),
            Ok("restored main prompt".into()),
        ));
        assert_eq!(app.state.draft, "restored main prompt");
        assert_eq!(app.state.tasks[0].status, "completed");
        assert!(app.state.prompt_queue(PermissionTarget::Main).is_none());

        let _ = app.update(Message::RewindDone(
            "side-task".into(),
            Ok("restored side prompt".into()),
        ));
        assert_eq!(app.state.code_chat.draft, "restored side prompt");
        assert_eq!(app.state.tasks[1].status, "completed");
        assert!(app.state.prompt_queue(PermissionTarget::CodeChat).is_none());
    }
}

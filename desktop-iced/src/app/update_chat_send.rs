//! Chat draft editing, attachments, sending, queuing, and cancellation.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use crate::{views, widgets};
use iced::clipboard;
use iced::widget::{operation, scrollable, text_editor};
use std::sync::Arc;

impl QuickAgentApp {
    pub(super) fn update_chat_send(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::DraftEditorAction(action) => {
                let action = match action {
                    text_editor::Action::Edit(text_editor::Edit::Paste(text)) => {
                        let cleaned = crate::math_format::sanitize_pasted_katex_text(&text);
                        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(cleaned)))
                    }
                    other => other,
                };
                self.state.draft_editor.perform(action);
                let txt = self.state.draft_editor.text();
                let changed = txt != self.state.draft;
                self.state.draft = txt.clone();
                if changed {
                    self.trigger_draft_autocomplete(PermissionTarget::Main, &txt)
                } else {
                    Task::none()
                }
            }
            Message::PasteComposer(target) => {
                let origin = self.state.composer_origin(target);
                Task::perform(
                    async {
                        tokio::task::spawn_blocking(read_os_clipboard_files_or_image)
                            .await.unwrap_or_default()
                    },
                    move |files| Message::ComposerPasteResolved {
                        origin: origin.clone(), files, fallback_text: None,
                    },
                )
            }
            Message::ComposerPasteResolved { origin, files, fallback_text } => {
                if !files.is_empty() {
                    let added = self.apply_composer_clipboard(origin, files, String::new()).0;
                    return if added > 0 {
                        self.notify_toast(format!("已从剪贴板粘贴 {added} 个文件/图片"), false)
                    } else {
                        Task::none()
                    };
                }
                if let Some(text) = fallback_text {
                    let cleaned = crate::math_format::sanitize_pasted_katex_text(&text);
                    let (text, references) = split_copied_file_links(&cleaned);
                    return self.apply_composer_clipboard(origin, references, text).1;
                }
                clipboard::read().then(move |value| {
                    if let Some(text) = value.filter(|text| !text.is_empty()) {
                        return Task::done(Message::ComposerPasteResolved {
                            origin: origin.clone(), files: Vec::new(), fallback_text: Some(text),
                        });
                    }
                    let origin = origin.clone();
                    Task::perform(
                        async {
                            tokio::task::spawn_blocking(|| {
                                read_os_clipboard_text_fallback()
                                    .or_else(widgets::recent_internal_clipboard_copy)
                                    .unwrap_or_default()
                            }).await.unwrap_or_default()
                        },
                        move |text| Message::ComposerPasteResolved {
                            origin: origin.clone(), files: Vec::new(), fallback_text: Some(text),
                        },
                    )
                })
            }
            Message::PickAttachment => self.pick_composer_files(PermissionTarget::Main),
            Message::ComposerFilesPicked(origin, paths) => {
                self.apply_composer_clipboard(origin, paths, String::new()).1
            }
            Message::AttachmentsPicked(paths) => {
                if self.state.active_dock == ActiveDock::Nes
                    && paths.len() == 1
                    && is_nes_cartridge_candidate(&paths[0])
                {
                    return self.update_nes(NesMessage::LoadRomPath(paths[0].clone()));
                }
                // A window-level drop has no editor callback; use the visible surface.
                let target = if self.state.supports_code_chat_dock() && self.state.code_chat.open {
                    PermissionTarget::CodeChat
                } else {
                    PermissionTarget::Main
                };
                self.apply_composer_clipboard(self.state.composer_origin(target), paths, String::new()).1
            }
            Message::RemoveAttachment(idx) => {
                if idx < self.state.composer_attachments.len() {
                    self.state.composer_attachments.remove(idx);
                }
                Task::none()
            }
            Message::QueuePrompt => self.enqueue_composer(PermissionTarget::Main),
            Message::SendStarterPrompt(prompt) => {
                self.state.set_draft(prompt);
                self.update(Message::SendPrompt)
            }
            Message::SendPrompt => self.send_composer(PermissionTarget::Main),
            Message::DismissSendError => {
                self.state.send_error = None;
                Task::none()
            }
            Message::ResumeInterruptedTask => {
                if self.state.draft.trim().is_empty() && self.state.composer_attachments.is_empty() {
                    self.state.set_draft("继续完成剩余步骤");
                }
                self.send_composer(PermissionTarget::Main)
            }
            Message::QueueAction(target, action) => {
                let session = self.state.permission_task(target).map(str::to_owned);
                if let QueueAction::Send(index) = action {
                    return self.dispatch_queued(target, index, true);
                }
                let queue = self.state.prompt_queue_mut(target, session.as_deref());
                match action {
                    QueueAction::Edit(index) if index < queue.items.len() => {
                        let item = queue.items.remove(index);
                        self.state.recall_prompt(target, item);
                        self.notify_toast("已撤回至输入框", false)
                    }
                    QueueAction::Delete(index) if index < queue.items.len() => {
                        queue.items.remove(index);
                        Task::none()
                    }
                    QueueAction::Toggle => {
                        queue.collapsed = !queue.collapsed;
                        Task::none()
                    }
                    _ => Task::none(),
                }
            }
            Message::ComposerSent { target, session, task_id, request_id, item, queue_index, result } => {
                match target {
                    PermissionTarget::Main => self.state.sending = false,
                    PermissionTarget::CodeChat => self.state.code_chat.sending = false,
                }
                let still_selected = self.state.permission_task(target) == session.as_deref()
                    && !self.state.pending_user_messages.iter().any(|p| p.request_id == request_id && p.detached);
                let receipt = match result {
                    Ok(receipt) => {
                        self.state.send_error = None;
                        receipt
                    }
                    Err(error) => {
                        record_send_error(&error);
                        self.state.send_error = Some(error.clone());
                        self.state.pending_user_messages.retain(|p| p.request_id != request_id);
                        if let Some(index) = queue_index {
                            let queue = self.state.prompt_queue_mut(target, session.as_deref());
                            queue.items.insert(index.min(queue.items.len()), item);
                            queue.paused = true;
                            queue.collapsed = false;
                        } else if still_selected {
                            self.state.recall_prompt(target, item);
                            if target == PermissionTarget::Main && session.is_none() {
                                self.state.hero_mode = true;
                            }
                        } else {
                            let queue = self.state.prompt_queue_mut(target, session.as_deref());
                            queue.items.push(item);
                            queue.paused = true;
                            queue.collapsed = false;
                        }
                        return self.notify_toast(error, true);
                    }
                };
                if let Some(pending) = self.state.pending_user_messages.iter_mut().find(|p| p.request_id == request_id) {
                    pending.session = Some(task_id.clone());
                    pending.receipt = Some(receipt);
                    pending.detached = false;
                }
                if !still_selected { return Task::none(); }
                if session.is_none() {
                    // The draft is already showing as a chat. Adopt the new session without
                    // re-selecting it or replacing the pane with a loading screen.
                    match target {
                        PermissionTarget::Main => {
                            self.state.active_task_id = Some(task_id.clone());
                            self.state.ssh.mark_locally_launched(&task_id);
                        }
                        PermissionTarget::CodeChat => self.state.code_chat.task_id = Some(task_id.clone()),
                    }
                } else if target == PermissionTarget::Main {
                    self.state.ssh.reset_auto_open_for_new_turn(&task_id);
                }
                match target {
                    PermissionTarget::Main => self.poll_main_chat(task_id),
                    PermissionTarget::CodeChat => Task::batch([
                        self.load_permission_task(task_id.clone()),
                        self.poll_code_chat(task_id),
                    ]),
                }
            }
            Message::CancelRunningTask => {
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .cancel_task(&tid)
                                .map(|_| "已发送停止信号".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ApprovalDecided,
                )
            }
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    pub(super) fn pick_composer_files(&self, target: PermissionTarget) -> Task<Message> {
        let origin = self.state.composer_origin(target);
        Task::perform(
            async { tokio::task::spawn_blocking(pick_local_files_dialog).await.unwrap_or_default() },
            move |paths| Message::ComposerFilesPicked(origin.clone(), paths),
        )
    }

    fn apply_composer_clipboard(
        &mut self, origin: ComposerOrigin, files: Vec<String>, text: String,
    ) -> (usize, Task<Message>) {
        let target = origin.target;
        if self.state.composer_origin(target) != origin {
            if target == PermissionTarget::CodeChat && matches!(origin.draft, MainDraftKey::New(_))
                && origin.new_side_generation != self.state.code_chat.new_draft_generation
            {
                return (0, Task::none());
            }
            let saved = match target {
                PermissionTarget::Main => &mut self.state.session_drafts,
                PermissionTarget::CodeChat => &mut self.state.code_chat.session_drafts,
            };
            if files.is_empty() && text.is_empty() {
                return (0, Task::none());
            }
            let draft = saved.entry(origin.draft).or_default();
            if !text.is_empty() {
                if !draft.text.is_empty() { draft.text.push('\n'); }
                draft.text.push_str(&text);
            }
            return (append_unique_files(&mut draft.attachments, files), Task::none());
        }
        let (draft, editor, attachments) = match target {
            PermissionTarget::Main => (&mut self.state.draft, &mut self.state.draft_editor, &mut self.state.composer_attachments),
            PermissionTarget::CodeChat => (
                &mut self.state.code_chat.draft, &mut self.state.code_chat.draft_editor,
                &mut self.state.code_chat.attachments,
            ),
        };
        let added = append_unique_files(attachments, files);
        if text.is_empty() { return (added, Task::none()); }
        editor.perform(text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(text))));
        let next = editor.text();
        draft.clone_from(&next);
        (added, self.trigger_draft_autocomplete(target, &next))
    }

    pub(super) fn composer_busy(&self, target: PermissionTarget) -> bool {
        if self.state.switching_project.as_ref().is_some_and(|change| {
            self.state.permission_task(target) == Some(change.task_id.as_str())
        }) {
            return true;
        }
        match target {
            PermissionTarget::Main => self.state.sending || self.state.loading_task,
            PermissionTarget::CodeChat => self.state.code_chat.sending,
        }
    }

    pub(super) fn composer_running(&self, target: PermissionTarget) -> bool {
        match target {
            PermissionTarget::Main => self.state.is_active_running(),
            PermissionTarget::CodeChat => self.state.code_chat_is_running(),
        }
    }

    pub(super) fn enqueue_composer(&mut self, target: PermissionTarget) -> Task<Message> {
        if !self.state.composer_has_content(target) {
            return Task::none();
        }
        if self.state.permission_task(target).is_none() {
            return self.send_composer(target);
        }
        let item = self.state.take_composer(target);
        let session = self.state.permission_task(target).map(str::to_owned);
        let queue = self.state.prompt_queue_mut(target, session.as_deref());
        queue.items.push(item);
        queue.paused = false;
        queue.collapsed = false;
        self.dispatch_queued(target, 0, false)
    }

    pub(super) fn dispatch_queued(&mut self, target: PermissionTarget, index: usize, explicit: bool) -> Task<Message> {
        if self.composer_busy(target) || self.state.permission_saving(target) || self.state.model_saving(target) {
            return Task::none();
        }
        let running = self.composer_running(target);
        let Some(session) = self.state.permission_task(target).map(str::to_owned) else { return Task::none(); };
        if !explicit && (running || (target == PermissionTarget::CodeChat && !self.state.code_chat.open)) {
            return Task::none();
        }
        let Some(queue) = self.state.prompt_queue(target) else { return Task::none(); };
        if index >= queue.items.len() || (!explicit && queue.paused) {
            return Task::none();
        }
        let Some(client) = self.state.client.clone() else {
            return if explicit { self.notify_toast("本地内核尚未连接", true) } else { Task::none() };
        };
        let queue = self.state.prompt_queue_mut(target, Some(&session));
        queue.paused = false;
        let item = queue.items.remove(index);
        self.dispatch_composer(target, client, Some(session), item, Some(index), running)
    }

    pub(super) fn send_composer(&mut self, target: PermissionTarget) -> Task<Message> {
        if self.composer_busy(target) || !self.state.composer_has_content(target) {
            return Task::none();
        }
        if self.state.active_dock == ActiveDock::Design {
            let _ = self.flush_dirty_design_canvas_sync();
        }
        if self.state.permission_saving(target) {
            return self.notify_toast("正在保存会话权限，请稍后再发送", false);
        }
        if self.state.model_saving(target) {
            return self.notify_toast("正在保存会话模型，请稍后再发送", false);
        }
        let Some(client) = self.state.client.clone() else {
            return self.notify_toast("本地内核尚未连接", true);
        };
        let session = self.state.permission_task(target).map(str::to_owned);
        let running = self.composer_running(target);
        let item = self.state.take_composer(target);
        if target == PermissionTarget::Main && self.state.snow.enabled {
            self.state.snow.restart_composer_frost();
        }
        self.dispatch_composer(target, client, session, item, None, running)
    }

    pub(super) fn detach_new_send(&mut self, target: PermissionTarget) {
        for pending in &mut self.state.pending_user_messages {
            if pending.target == target && pending.session.is_none() { pending.detached = true; }
        }
    }

    pub(super) fn dispatch_composer(
        &mut self, target: PermissionTarget, client: Arc<KernelClient>, session: Option<String>,
        item: QueuedPrompt, queue_index: Option<usize>, interject: bool,
    ) -> Task<Message> {
        self.state.send_error = None;
        let sidebar_mode = match target {
            PermissionTarget::Main => {
                self.state.sending = true;
                self.state.hero_mode = false;
                self.state.workspace_menu_open = false;
                self.state.model_menu_open = false;
                self.state.perm_menu_open = false;
                self.state.sidebar_mode
            }
            PermissionTarget::CodeChat => {
                self.state.code_chat.sending = true;
                self.state.code_chat.perm_menu_open = false;
                self.state.code_chat.model_menu_open = false;
                self.state.code_chat.mode.unwrap_or(SidebarMode::Code)
            }
        };
        let ws = (sidebar_mode == SidebarMode::Code).then(|| self.state.active_workspace());
        let perm = session.is_none().then(|| self.state.permission_mode(target).to_owned());
        let generation = self.state.new_turn_generation(target);
        let mode = if sidebar_mode == SidebarMode::Chat { "chat" } else { "code" };
        let existing = session.clone();
        let prompt = format!("{}{}", item.context.as_deref().unwrap_or_default(), item.text.trim());
        let paths = item.attachments.clone();
        static SEND_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = SEND_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let request_id = format!("iced-{stamp}-{serial}");
        if target == PermissionTarget::Main && self.state.chat_history_start.is_none() {
            self.state.chat_history_start = Some(self.state.chat_history_start());
        }
        self.state.pending_user_messages.push(PendingUserMessage::new(
            request_id.clone(), target, session.clone(), &prompt, &paths,
        ));
        let follow = if target == PermissionTarget::Main && (queue_index.is_none() || !self.state.chat_scrolled_away) {
            self.state.chat_scrolled_away = false;
            operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START)
        } else { Task::none() };
        let wire_id = request_id.clone();
        let initial_app = (target == PermissionTarget::CodeChat)
            .then(|| self.state.active_dock.office_slot_id().map(str::to_owned))
            .flatten();
        let send = Task::perform(
            async move {
                let (task_id, result) = tokio::task::spawn_blocking(move || {
                    let task_id = match existing {
                        Some(id) => id,
                        None => match client.create_session(ws.as_deref(), mode) {
                            Ok(id) => {
                                if let Some(slot) = initial_app.as_deref() {
                                    let _ = client.update_session(
                                        &id,
                                        serde_json::json!({
                                            "apps_add": [{
                                                "slot_id": slot,
                                                "source": "auto",
                                                "added_by": "dock"
                                            }]
                                        }),
                                    );
                                }
                                id
                            }
                            Err(e) => return (String::new(), Err(format!("创建会话失败: {e:#}"))),
                        },
                    };
                    let result = if interject {
                        client.interject_with_attachments(&task_id, &prompt, &paths, &wire_id)
                            .map_err(|e| format!("插话失败: {e:#}"))
                    } else {
                        client.send_prompt_with_attachments(&task_id, &prompt, perm.as_deref(), &paths, generation.as_ref(), &wire_id)
                            .map_err(|e| format!("发送失败: {e:#}"))
                    };
                    (task_id, result)
                }).await.unwrap_or_else(|e| (String::new(), Err(e.to_string())));
                Message::ComposerSent { target, session, task_id, request_id, item, queue_index, result }
            },
            |message| message,
        );
        Task::batch([follow, send])
    }
}

fn is_nes_cartridge_candidate(raw: &str) -> bool {
    let clean = sanitize_user_input_path(raw);
    let path = std::path::Path::new(&clean);
    if !path.is_file() {
        return false;
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if lower == "nes" || lower == "gba" || lower == "zip" {
            return true;
        }
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut hdr = [0u8; 0xC0];
    let n = std::io::Read::read(&mut file, &mut hdr).unwrap_or(0);
    if n >= 16 && &hdr[0..4] == b"NES\x1A" {
        return true;
    }
    const GBA_LOGO: [u8; 12] = [
        0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21, 0x3D, 0x84, 0x82, 0x0A,
    ];
    n >= 0xC0 && hdr[0x04..0x10] == GBA_LOGO && hdr[0xB2] == 0x96
}

fn append_unique_files(existing: &mut Vec<String>, files: Vec<String>) -> usize {
    let before = existing.len();
    for path in files {
        if !existing.contains(&path) { existing.push(path); }
    }
    existing.len() - before
}

fn record_send_error(error: &str) {
    let log_path = desktop_data_dir().join("iced-errors.log");
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
    {
        use std::io::Write;
        let _ = writeln!(file, "[unix={ts}] send_error: {error}");
    }
}

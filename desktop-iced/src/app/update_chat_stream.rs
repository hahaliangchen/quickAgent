//! Chat task selection, event synchronization, transcript history, and media loading.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use serde_json::Value;
use crate::views;
use iced::widget::{operation, scrollable};

const INITIAL_CHAT_EVENT_WINDOW: usize = 240;

impl QuickAgentApp {
    pub(super) fn update_chat_stream(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::SelectTask(task_id) => {
                let switched_task = self.state.active_task_id.as_deref() != Some(&task_id);
                if switched_task {
                    self.detach_new_send(PermissionTarget::Main);
                }
                let mode = self.state.tasks.iter().find(|task| task.task_id == task_id)
                    .map(|task| if task.is_chat() { SidebarMode::Chat } else { SidebarMode::Code })
                    .unwrap_or(self.state.sidebar_mode);

                self.state.active_dock = ActiveDock::Home;
                self.state.hero_mode = false;
                self.state.open_row_menu = None;
                self.state.workspace_menu_open = false;
                if switched_task {
                    self.state.expanded_process.clear();
                    self.state.flow.selected_turn = None;
                    self.state.flow.selected_frame_id = None;
                    self.state.flow.frames.clear();
                    self.state.flow.turn_statuses.clear();
                    self.state.flow.turn_status_error = None;
                    self.state.flow.task_id = Some(task_id.clone());
                }
                self.state.switch_main_draft(mode, Some(task_id.clone()));
                // Instant clear + loading state (0ms UI blocking — prevents GPUI-style waterfall freeze!)
                self.state.loading_task = true;
                self.state.main_chat_polling = false;
                self.state.reset_chat_history();
                self.state.chat_history_start = None;
                self.state.plan_expanded = None;
                self.state.chat_scrolled_away = false;
                self.state.observer.state = None;
                self.state.observer.blocks = Vec::new();
                self.state.observer.cached_context = None;
                self.state.observer.loading = false;
                self.state.observer.sending = false;
                self.state.observer.model_menu_open = false;
                if !self.state.observer_enabled_for_active() {
                    self.state.observer.open = false;
                    if self.state.inspector_tab == InspectorTab::Observer {
                        self.state.inspector_tab = InspectorTab::Preview;
                        self.state.right_open = false;
                    }
                }
                quickagent_bridge::memory_trim::reclaim_memory();

                let load_files = Task::batch([self.ensure_preview_catalog(), self.restore_preview_scroll()]);
                let Some(client) = self.state.client.clone() else {
                    if self.state.connect_error.is_some() {
                        self.state.loading_task = false;
                    }
                    return load_files;
                };
                let load_permission = self.load_permission_task(task_id.clone());
                let obs_client = client.clone();
                let obs_tid = task_id.clone();
                let load_full_for_flow = self.state.chat_sub_view == ChatSubView::Flow;
                let load_events = if load_full_for_flow {
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let events = client.get_task_events_after(&task_id, None).unwrap_or_default();
                                (task_id, events)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(task_id, page)| Message::TaskEventsPageLoaded { task_id, page },
                    )
                } else {
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let page = client
                                    .get_task_events_tail(&task_id, INITIAL_CHAT_EVENT_WINDOW)
                                    .unwrap_or_default();
                                (task_id, page)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(task_id, page)| Message::TaskEventsPageLoaded { task_id, page },
                    )
                };
                let load_frames = if load_full_for_flow {
                    self.update(Message::LoadTaskFrames)
                } else {
                    Task::none()
                };
                let load_obs = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            obs_client
                                .get_observer_state(&obs_tid)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverStateLoaded,
                );
                Task::batch([load_events, load_frames, load_obs, load_permission, load_files])
            }
            Message::TaskEventsLoaded { task_id, events } => {
                self.finish_task_events_load(
                    task_id,
                    EventsPage {
                        metrics: None,
                        oldest_seq: events.first().map(|e| e.seq),
                        high_water: events.last().map(|e| e.seq),
                        events,
                        reset: false,
                        has_more: false,
                    },
                )
            }
            Message::TaskEventsPageLoaded { task_id, page } => {
                self.finish_task_events_load(task_id, page)
            }
            Message::EarlierTaskEventsLoaded { task_id, page } => {
                self.state.loading_earlier_chat = false;
                if self.state.active_task_id.as_deref() != Some(task_id.as_str()) {
                    return Task::none();
                }
                let refresh_blueprint = self.sync_archivist_events(&task_id, &page.events);
                self.state
                    .prepend_earlier_chat_events(page.events, page.has_more, page.oldest_seq);
                if self.state.code_chat.open {
                    self.state.sync_side_transcript_from_main(&task_id, false);
                }
                let mut tasks: Vec<Task<Message>> = Vec::new();
                if refresh_blueprint {
                    tasks.push(self.refresh_blueprint_task_turns(task_id.clone(), false));
                }
                tasks.extend(self.fetch_missing_visual_artifacts());
                tasks.extend(self.fetch_user_images(&task_id, false));
                Task::batch(tasks)
            }
            Message::TaskPolled {
                task_id,
                task,
                events,
            } => {
                self.state.main_chat_polling = false;
                if self.state.active_task_id.as_deref() != Some(task_id.as_str()) {
                    return Task::none();
                }
                if let Some(mut t) = task {
                    self.state.retain_newer_generation(&mut t);
                    if let Some(slot) = self.state.tasks.iter_mut().find(|x| x.task_id == task_id) {
                        *slot = t;
                    } else {
                        self.state.tasks.push(t);
                    }
                }
                let Some(events) = events else { return Task::none(); };
                let old_tail = self.state.events.tail;
                let new_tail = events.last().map(|event| event.seq);
                if new_tail < old_tail {
                    return Task::none();
                }
                let refresh_blueprint = self.sync_archivist_events(&task_id, &events);
                self.state.reconcile_pending(&task_id, &events);
                if !self.state.apply_chat_events(events) {
                    return Task::none();
                }
                self.state
                    .ssh
                    .record_history_baseline(&task_id, old_tail.unwrap_or(-1));
                let blocks_snapshot = self.state.transcript_blocks.clone();
                let ssh_act = self.state.mirror_ssh_blocks_to_terminal(&task_id, &blocks_snapshot);
                if self.state.code_chat.open
                    && self.state.code_chat.task_id.as_deref() == Some(task_id.as_str())
                {
                    self.state.sync_side_transcript_from_main(&task_id, false);
                }
                let mut batch = self.fetch_missing_visual_artifacts();
                if refresh_blueprint { batch.push(self.refresh_blueprint_task_turns(task_id.clone(), false)); }
                batch.extend(self.apply_ssh_follow_action(&task_id, ssh_act));
                batch.extend(self.fetch_user_images(&task_id, false));
                if self.state.code_chat.open {
                    batch.extend(self.fetch_user_images(&task_id, true));
                }
                if new_tail > old_tail && !self.state.chat_scrolled_away {
                    batch.push(operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START));
                }
                Task::batch(batch)
            }
            Message::TaskEventsDelta {
                task_id,
                task,
                events,
                reset,
                high_water,
            } => {
                self.state.main_chat_polling = false;
                if self.state.active_task_id.as_deref() != Some(task_id.as_str()) {
                    return Task::none();
                }
                if let Some(mut t) = task {
                    self.state.retain_newer_generation(&mut t);
                    if let Some(slot) = self.state.tasks.iter_mut().find(|x| x.task_id == task_id) {
                        *slot = t;
                    } else {
                        self.state.tasks.push(t);
                    }
                }
                let old_tail = self.state.events.tail;
                let refresh_blueprint = self.sync_archivist_events(&task_id, &events);
                self.state.reconcile_pending(&task_id, &events);
                if !self.state.apply_chat_events_delta(events, reset, high_water) {
                    return Task::none();
                }
                let new_tail = self.state.events.tail;
                self.state
                    .ssh
                    .record_history_baseline(&task_id, old_tail.unwrap_or(-1));
                let blocks_snapshot = self.state.transcript_blocks.clone();
                let ssh_act = self.state.mirror_ssh_blocks_to_terminal(&task_id, &blocks_snapshot);
                if self.state.code_chat.open
                    && self.state.code_chat.task_id.as_deref() == Some(task_id.as_str())
                {
                    self.state.sync_side_transcript_from_main(&task_id, reset);
                }
                let mut batch = self.fetch_missing_visual_artifacts();
                if refresh_blueprint { batch.push(self.refresh_blueprint_task_turns(task_id.clone(), false)); }
                batch.extend(self.apply_ssh_follow_action(&task_id, ssh_act));
                batch.extend(self.fetch_user_images(&task_id, false));
                if self.state.code_chat.open {
                    batch.extend(self.fetch_user_images(&task_id, true));
                }
                if new_tail > old_tail && !self.state.chat_scrolled_away {
                    batch.push(operation::snap_to(
                        views::chat::chat_scroll_id(),
                        scrollable::RelativeOffset::START,
                    ));
                }
                Task::batch(batch)
            }
            Message::TaskStreamEnded(task_id) => {
                if self.state.active_task_id.as_deref() != Some(task_id.as_str()) {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let refresh_tasks = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.list_tasks(super::SIDEBAR_TASK_LIMIT).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::TasksRefreshed,
                );
                Task::batch([self.poll_main_chat(task_id.clone()), refresh_tasks, self.refresh_blueprint_task_turns(task_id, true)])
            }
            Message::OpenUserAttachment { task_id, attachment } => {
                let path = attachment.local_path.clone().or_else(|| {
                    self.state.user_attachment_paths.get(&attachment.download_url(&task_id)?).cloned().flatten()
                }).filter(|path| path.is_file());
                if let Some(path) = path {
                    if attachment.is_image {
                        return self.update(Message::OpenLightbox { index: 0, items: vec![LightboxItem {
                            title: attachment.name, subtitle: "消息附件图片".into(), path, task_id: Some(task_id),
                        }] });
                    }
                    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
                    let displayable = matches!(extension.as_str(), "txt" | "md" | "csv" | "json" | "pdf" | "docx" | "xlsx" | "pptx");
                    let target = if displayable { path.as_path() } else { path.parent().unwrap_or(path.as_path()) };
                    if let Err(error) = open_path_in_os(target) {
                        return self.notify_toast(format!("无法打开附件：{error}"), true);
                    }
                    return Task::none();
                }
                if self.state.client.is_none() || attachment.download_url(&task_id).is_none() {
                    return self.notify_toast("附件当前不可用", true);
                }
                self.user_attachment_task(task_id, attachment, true)
            }
            Message::UserAttachmentLoaded { key, task_id, attachment, open, result } => {
                match result {
                    Ok(path) => {
                        self.state.pending_thumbnail_paths.remove(&key);
                        self.state.user_attachment_paths.insert(key, Some(path));
                        if open {
                            return self.update(Message::OpenUserAttachment { task_id, attachment });
                        }
                    }
                    Err(error) if open => return self.notify_toast(format!("读取附件失败：{error}"), true),
                    Err(_) => {}
                }
                Task::none()
            }
            Message::VisualArtifactCached { key, revision, path } => {
                self.state.pending_visual_downloads.remove(&key);
                if let Some(path) = path {
                    self.state.failed_visual_downloads.remove(&key);
                    self.state.visual_cache_paths.insert(key, path);
                } else {
                    self.state.failed_visual_downloads.insert(key, revision);
                }
                Task::batch(self.fetch_missing_visual_artifacts())
            }
            Message::SelectEditorAction(action) => {
                // Keep transcript read-only while allowing full selection, cursor movement & scroll!
                if !action.is_edit() {
                    self.state.select_editor.perform(action);
                }
                Task::none()
            }
            Message::ChatScrolled { distance_from_bottom } => {
                if distance_from_bottom > 24.0 {
                    self.state.chat_scrolled_away = true;
                } else if distance_from_bottom <= 8.0 {
                    self.state.chat_scrolled_away = false;
                }
                Task::none()
            }
            Message::ChatScrollUp { near_top, away } => {
                if away {
                    self.state.chat_scrolled_away = true;
                }
                // Freeze the loaded window when the user begins reading back, never on a redraw.
                self.state.chat_history_start = Some(self.state.chat_history_start());
                if near_top {
                    return self.update(Message::LoadEarlierChat);
                }
                Task::none()
            }
            Message::LoadEarlierChat => {
                let start = self.state.chat_history_start();
                if self.state.chat_history_start.is_none() && self.state.chat_scrolled_away {
                    self.state.chat_history_start = Some(start);
                }
                if start > 0 {
                    self.state.chat_history_start = Some(earlier_chat_start(&self.state.transcript_blocks, start, 0));
                    // The viewport is anchored to the bottom: prepending doesn't move existing rows.
                    if let Some(task_id) = self.state.active_task_id.clone() {
                        return Task::batch(self.fetch_user_images(&task_id, false));
                    }
                    return Task::none();
                }
                if self.state.chat_has_more_history && !self.state.loading_earlier_chat {
                    let Some(task_id) = self.state.active_task_id.clone() else {
                        return Task::none();
                    };
                    let Some(client) = self.state.client.clone() else {
                        return Task::none();
                    };
                    let before_seq = self.state.chat_oldest_seq.or(self.state.events.head);
                    self.state.loading_earlier_chat = true;
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let page = client
                                    .get_task_events_page(
                                        &task_id,
                                        None,
                                        before_seq,
                                        Some(INITIAL_CHAT_EVENT_WINDOW),
                                    )
                                    .unwrap_or_default();
                                (task_id, page)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(task_id, page)| Message::EarlierTaskEventsLoaded { task_id, page },
                    );
                }
                Task::none()
            }
            Message::ScrollChatToBottom => {
                self.state.chat_scrolled_away = false;
                operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START)
            }
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    fn finish_task_events_load(&mut self, task_id: String, page: EventsPage) -> Task<Message> {
        if self.state.active_task_id.as_deref() != Some(task_id.as_str()) {
            return Task::none();
        }
        self.state.loading_task = false;
        self.state.loading_earlier_chat = false;
        // A delayed initial page cannot replace a newer stream cursor or its totals.
        if page.reset {self.state.reset_chat_history();}
        if page.events.last().map(|event| event.seq) < self.state.events.tail {
            return Task::none();
        }
        self.state.chat_has_more_history = page.has_more;
        self.state.chat_oldest_seq = page
            .oldest_seq
            .or_else(|| page.events.first().map(|e| e.seq));
        let refresh_blueprint = self.sync_archivist_events(&task_id, &page.events);
        self.state.reconcile_pending(&task_id, &page.events);
        self.state.apply_chat_events(page.events);
        if let Some(metrics) = page.metrics {
            // This snapshot includes the tail. Only future deltas are additive.
            self.state.events.restore_metrics(metrics);
            self.state.cached_context = metrics.context;
        }
        self.state.events.note_high_water(page.high_water);
        self.state.sync_main_stream_cursor();
        if self.state.code_chat.open {
            self.state.sync_side_transcript_from_main(&task_id, false);
        }
        let max_seq = self.state.events.cursor().unwrap_or(-1);
        self.state.ssh.record_history_baseline(&task_id, max_seq);
        let blocks_snapshot = self.state.transcript_blocks.clone();
        let ssh_act = self.state.mirror_ssh_blocks_to_terminal(&task_id, &blocks_snapshot);
        let mut tasks: Vec<Task<Message>> =
            vec![operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START)];
        if refresh_blueprint {
            tasks.push(self.refresh_blueprint_task_turns(task_id.clone(), false));
        }
        tasks.extend(self.apply_ssh_follow_action(&task_id, ssh_act));
        tasks.extend(self.fetch_missing_visual_artifacts());
        tasks.extend(self.fetch_user_images(&task_id, false));
        if self.state.code_chat.open {
            tasks.extend(self.fetch_user_images(&task_id, true));
        }
        Task::batch(tasks)
    }

    fn sync_archivist_events(&mut self, task_id: &str, events: &[AgentEventItem]) -> bool {
        if self.state.flow.task_id.as_deref().is_some_and(|flow_task| flow_task != task_id)
            || self.state.active_task_id.as_deref() != Some(task_id) {
            return false;
        }
        let mut refresh = false;
        for event in events.iter().filter(|event| event.event_type == "blueprint/archivist_status") {
            let Some(turn) = event.data["turn"].as_u64().map(|turn| turn as usize) else { continue };
            let Some(status) = event.data["status"].as_str() else { continue };
            let details = &event.data["details"];
            let strings = |key: &str| details[key].as_array().into_iter().flatten()
                .filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
            let item = BlueprintTurnStatus {
                turn,
                status: status.to_owned(),
                worth_archiving: matches!(status, "applied" | "completed"),
                touched_nodes: strings("touched_nodes"),
                touched_edges: strings("touched_edges"),
                undo_id: details["undo_id"].as_str().map(str::to_owned),
                summary: details["summary"].as_str().unwrap_or_default().to_owned(),
            };
            if matches!(status, "applied" | "completed") { refresh = true; }
            if let Some(existing) = self.state.flow.turn_statuses.iter_mut().find(|old| old.turn == turn) {
                *existing = item;
            } else {
                self.state.flow.turn_statuses.push(item);
            }
            self.state.flow.turn_statuses.sort_by_key(|item| item.turn);
        }
        if self.state.flow.task_id.is_none() && self.state.active_task_id.as_deref() == Some(task_id) {
            self.state.flow.task_id = Some(task_id.to_owned());
        }
        refresh
    }

    fn refresh_blueprint_task_turns(&self, task_id: String, delay: bool) -> Task<Message> {
        let Some(client) = self.state.client.clone() else { return Task::none(); };
        let workspace = self.state.active_workspace();
        let result_task_id = task_id.clone();
        Task::perform(async move {
            if delay { tokio::time::sleep(std::time::Duration::from_millis(250)).await; }
            tokio::task::spawn_blocking(move || client.get_blueprint_task_turns(&workspace, &task_id)
                .map_err(|error| format!("{error:#}"))).await
                .unwrap_or_else(|error| Err(format!("{error}")))
        }, move |result| Message::BlueprintTaskTurnsLoaded { task_id: result_task_id, result })
    }

    pub(super) fn user_attachment_task(&self, task_id: String, attachment: UserAttachmentInfo, open: bool) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let Some(key) = attachment.download_url(&task_id) else {
            return Task::none();
        };
        let remote = attachment.clone();
        let task = task_id.clone();
        Task::perform(async move {
            tokio::task::spawn_blocking(move || client.fetch_user_attachment(&task, &remote).map_err(|e| format!("{e:#}")))
                .await.unwrap_or_else(|e| Err(e.to_string()))
        }, move |result| Message::UserAttachmentLoaded {
            key: key.clone(), task_id: task_id.clone(), attachment: attachment.clone(), open, result,
        })
    }

    pub(super) fn fetch_user_images(&mut self, task_id: &str, companion: bool) -> Vec<Task<Message>> {
        let blocks = if companion { &self.state.code_chat.blocks } else { &self.state.transcript_blocks };
        let target = if companion { PermissionTarget::CodeChat } else { PermissionTarget::Main };
        if self.state.permission_task(target) != Some(task_id) {
            return Vec::new();
        }
        let start = if companion { self.state.code_chat.history_start() } else { self.state.chat_history_start() };
        if self.state.client.is_none() {
            return Vec::new();
        }
        let mut pending = Vec::new();
        for block in blocks[start..].iter().rev() {
            if let TranscriptBlock::User { attachments, .. } = block {
                for attachment in attachments.iter().filter(|a| a.is_image) {
                    if let Some(key) = attachment.download_url(task_id)
                        && let std::collections::hash_map::Entry::Vacant(entry) = self.state.user_attachment_paths.entry(key)
                    {
                        entry.insert(None);
                        pending.push(attachment.clone());
                    }
                }
            }
        }
        pending.into_iter().map(|attachment| self.user_attachment_task(task_id.to_owned(), attachment, false)).collect()
    }

    pub(super) fn fetch_missing_visual_artifacts(&mut self) -> Vec<Task<Message>> {
        let Some(client) = self.state.client.clone() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let side = &self.state.code_chat;
        let mut seen = std::collections::HashSet::new();
        let side_items = side.evidence.visuals.iter().rev().filter(|_| side.open)
            .map(|item| (item, side.events.fingerprint()));
        let main_items = self.state.cached_visuals.iter().rev()
            .map(|item| (item, self.state.events.fingerprint()));
        for (item, revision) in main_items.chain(side_items) {
            if self.state.pending_visual_downloads.len() >= 4 {
                break;
            }
            let key = format!("{}/{}", item.task_id, item.artifact_id);
            if !seen.insert(key.clone())
                || self.state.visual_cache_paths.contains_key(&key)
                || self.state.failed_visual_downloads.get(&key) == Some(&revision)
                || std::path::Path::new(&item.artifact_id).is_file()
                || !self.state.pending_visual_downloads.insert(key.clone())
            {
                continue;
            }
            let client = client.clone();
            let task = item.task_id.clone();
            let artifact = item.artifact_id.clone();
            out.push(Task::perform(
                async move {
                    let path = tokio::task::spawn_blocking(move || {
                        client.download_visual_artifact_to_cache(&task, &artifact).ok()
                    }).await.ok().flatten();
                    (key, revision, path)
                },
                |(key, revision, path)| Message::VisualArtifactCached { key, revision, path },
            ));
        }
        out
    }

    pub(super) fn poll_main_chat(&self, task_id: String) -> Task<Message> {
        let Some(client) = self.state.client.clone() else { return Task::none(); };
        let after_seq = if self.state.active_task_id.as_deref() == Some(task_id.as_str()) {
            self.state.events.cursor()
        } else {
            None
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let task = client.get_task(&task_id).ok();
                    let page = client.get_task_events_after(&task_id, after_seq).ok();
                    (task_id, task, page)
                }).await.unwrap_or_default()
            },
            |(task_id, task, page)| match page {
                    Some(page) if page.reset && page.metrics.is_some() => {
                        Message::TaskEventsPageLoaded {task_id,page}
                    }
                Some(page) => Message::TaskEventsDelta {
                    task_id,
                    task,
                    events: page.events,
                    reset: page.reset,
                    high_water: page.high_water,
                },
                None => Message::TaskPolled {
                    task_id,
                    task,
                    events: None,
                },
            },
        )
    }

    pub(super) fn poll_code_chat(&self, task_id: String) -> Task<Message> {
        let Some(client) = self.state.client.clone() else { return Task::none(); };
        let after_seq = if self.state.code_chat.task_id.as_deref() == Some(task_id.as_str()) {
            self.state.code_chat.events.cursor()
        } else {
            None
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client
                        .get_task_events_after(&task_id, after_seq)
                        .ok()
                        .map(|page| (task_id, page))
                })
                .await
                .ok()
                .flatten()
            },
            |res| match res {
                    Some((task_id, page)) if page.metrics.is_some() => Message::SideTreePage {task_id,page},
                Some((task_id, page)) => Message::CodeChatEventsDelta {
                    task_id,
                    events: page.events,
                    reset: page.reset,
                    high_water: page.high_water,
                },
                None => Message::CodeChatEventsDelta {
                    task_id: String::new(),
                    events: Vec::new(),
                    reset: false,
                    high_water: None,
                },
            },
        )
    }
}

#[cfg(test)]
mod metrics_tests;

#[cfg(test)]
mod flow_switch_tests {
    use super::*;
    use iced::Size;

    #[test]
    fn select_task_resets_stale_flow_turn_while_show_blueprint_turn_keeps_target() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_task_id = Some("task-a".into());
        app.state.chat_sub_view = ChatSubView::Flow;
        app.state.flow.selected_turn = Some(1);
        app.state.flow.selected_frame_id = Some("frame-1".into());

        // Switching to another conversation must clear stale selected_turn.
        let _ = app.update(Message::SelectTask("task-b".into()));
        assert_eq!(app.state.active_task_id.as_deref(), Some("task-b"));
        assert_eq!(app.state.flow.selected_turn, None);
        assert_eq!(app.state.flow.selected_frame_id, None);
        assert_eq!(app.state.flow.task_id.as_deref(), Some("task-b"));

        // Jumping from Blueprint to a specific turn sets selected_turn after SelectTask.
        let _ = app.update(Message::ShowBlueprintTurn {
            task_id: "task-c".into(),
            turn: 2,
        });
        assert_eq!(app.state.active_task_id.as_deref(), Some("task-c"));
        assert_eq!(app.state.flow.selected_turn, Some(2));
    }
}

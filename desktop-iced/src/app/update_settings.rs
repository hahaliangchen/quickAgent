//! Settings, diagnostics, usage statistics, history, side code-chat dock, skill workbench, and shell setup handlers.

#[allow(unused_imports)]
use crate::QuickAgentApp;
#[allow(unused_imports)]
use crate::kernel::*;
#[allow(unused_imports)]
use crate::state::*;
#[allow(unused_imports)]
use crate::theme::PaperTone;
use iced::Task;
#[allow(unused_imports)]
use serde_json::json;
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn update_settings(&mut self, msg: Message) -> Task<Message> {
        match msg {
            // Modals: Settings / History / Memory / Notes
            Message::SelectSettingsTab(t) => {
                self.state.settings_tab = t;
                self.state.settings_draft.special_picker_open = None;
                self.state.settings_draft.special_picker_filter.clear();
                if t == SettingsTab::Diagnostics {
                    return self.update(Message::RefreshMemoryDiagnostics);
                }
                if t == SettingsTab::Usage {
                    return self.update(Message::RefreshUsageStats);
                }
                if t == SettingsTab::Import {
                    return self.update(Message::Import(ImportMessage::LoadSources));
                }
                Task::none()
            }
            Message::OpenMemoryDiagnostics => {
                self.state.active_modal = Some(ModalKind::Settings);
                self.state.settings_tab = SettingsTab::Diagnostics;
                self.update(Message::RefreshMemoryDiagnostics)
            }
            Message::ReclaimIdleMemory => {
                quickagent_bridge::memory_trim::reclaim_memory();
                self.update(Message::RefreshMemoryDiagnostics)
            }
            Message::MemoryTick | Message::RefreshMemoryDiagnostics => {
                let sample = Task::perform(
                    async { tokio::task::spawn_blocking(sample_self_memory).await.ok().flatten() },
                    Message::FrontendMemorySampled,
                );
                if self.state.memory_diag.loading {
                    return sample;
                }
                let Some(client) = self.state.client.clone() else {
                    return sample;
                };
                self.state.memory_diag.loading = true;
                let backend = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || client.fetch_memory_diagnostics().map_err(|e| format!("{e:#}")))
                            .await.unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::MemoryDiagnosticsLoaded,
                );
                Task::batch([sample, backend])
            }
            Message::FrontendMemorySampled(sample) => {
                if let Some(sample) = sample {
                    self.state.memory_diag.record_frontend_sample(sample);
                }
                Task::none()
            }
            Message::MemoryDiagnosticsLoaded(res) => {
                self.state.memory_diag.loading = false;
                match res {
                    Ok(report) => {
                        self.state.memory_diag.record_backend_report(report);
                    }
                    Err(err) => {
                        self.state.memory_diag.last_error = Some(err);
                    }
                }
                Task::none()
            }
            Message::SelectUsageRange(range) => {
                self.state.usage_stats.range = range;
                self.state.usage_stats.loading = false;
                self.update(Message::RefreshUsageStats)
            }
            Message::SelectUsagePieMode(mode) => {
                self.state.usage_stats.pie_mode = mode;
                Task::none()
            }
            Message::SelectUsageBarMode(mode) => {
                self.state.usage_stats.bar_mode = mode;
                Task::none()
            }
            Message::RefreshUsageStats => {
                let range = self.state.usage_stats.range;
                let Some(client) = self.state.client.clone() else {
                    self.state.usage_stats.loading = false;
                    return Task::none();
                };
                self.state.usage_stats.loading = true;
                self.state.usage_stats.last_error = None;
                Task::perform(
                    async move {
                        let result = tokio::task::spawn_blocking(move || {
                            client.fetch_usage_stats(range).map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")));
                        Message::UsageStatsLoaded { range, result }
                    },
                    |msg| msg,
                )
            }
            Message::UsageStatsLoaded { range, result } => {
                if range != self.state.usage_stats.range {
                    return Task::none();
                }
                self.state.usage_stats.loading = false;
                match result {
                    Ok(report) => {
                        self.state.usage_stats.report = Some(report);
                        self.state.usage_stats.last_error = None;
                    }
                    Err(err) => {
                        self.state.usage_stats.last_error = Some(err);
                    }
                }
                Task::none()
            }
            Message::FullSettingsLoaded(Ok(fs)) => {
                self.state.settings_summary = Some(parse_settings_summary(&fs.raw));
                let draft = &mut self.state.settings_draft;
                if self.state.full_settings.is_none() || (!draft.saving && !draft.dirty) {
                    let editing = draft.editing_provider_idx;
                    draft.load_from(&fs);
                    draft.editing_provider_idx = editing.filter(|&idx| idx < draft.providers.len());
                    self.state.full_settings = Some(fs);
                } else if let Some(existing) = self.state.full_settings.as_mut()
                    && let Some(rev) = fs.raw.get("revision").cloned()
                    && let Some(obj) = existing.raw.as_object_mut()
                {
                    obj.insert("revision".into(), rev);
                }
                Task::none()
            }
            Message::FullSettingsLoaded(Err(_)) => Task::none(),
            Message::ObserverConfigLoaded(Ok(cfg)) => {
                if !self.state.settings_draft.saving && !self.state.settings_draft.observer_dirty {
                    self.state.settings_draft.load_observer_config(&cfg);
                }
                if let Some(obs) = self.state.observer.state.as_mut() {
                    obs.config = cfg;
                }
                Task::none()
            }
            Message::ObserverConfigLoaded(Err(_)) => Task::none(),
            Message::ShellStatusLoaded(Ok(sh)) => {
                self.state.shell_setup.busy = false;
                if !sh.available && !sh.error.is_empty() {
                    self.state.shell_setup.error = sh.error.clone();
                } else {
                    self.state.shell_setup.error.clear();
                }
                self.state.shell_status = Some(sh);
                Task::none()
            }
            Message::ShellStatusLoaded(Err(e)) => {
                self.state.shell_setup.busy = false;
                self.state.shell_setup.error = e;
                Task::none()
            }
            Message::DetectShellNow => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.get_shell_status().map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ShellStatusLoaded,
                )
            }
            Message::HistoryQueryChanged(q) => {
                self.state.history_query = q;
                Task::none()
            }
            Message::SelectHistoryTab(tab) => {
                self.state.history_tab = tab;
                Task::none()
            }
            Message::SelectHistoryScope(scope) => {
                self.state.history_scope = scope;
                self.update(Message::SearchHistorySubmit)
            }
            Message::SearchHistorySubmit => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let q = self.state.history_query.clone();
                let date_filter = self.state.history_selected_date.clone();
                let month_arg = if self.state.history_month.is_empty() {
                    None
                } else {
                    Some(self.state.history_month.clone())
                };
                let tid = match self.state.history_scope {
                    HistoryScope::Session => self.state.active_task_id.clone(),
                    HistoryScope::All => None,
                };
                let c2 = client.clone();
                let tid2 = tid.clone();
                let load_msgs = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let msgs = client
                                .search_history_messages(tid.as_deref(), &q, date_filter.as_deref())
                                .unwrap_or_default();
                            let media = client
                                .search_history_media(tid.as_deref(), "all", &q)
                                .unwrap_or_default();
                            (msgs, media)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    |(m, md)| Message::HistoryLoaded(m, md),
                );
                let load_cal = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            c2.get_history_dates(tid2.as_deref(), month_arg.as_deref())
                                .unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::HistoryCalendarLoaded,
                );
                Task::batch([load_msgs, load_cal])
            }
            Message::HistoryLoaded(msgs, media) => {
                self.state.history_messages = msgs;
                self.state.history_media = media;
                Task::none()
            }
            Message::JumpToHistoryTask(tid) => {
                self.state.active_modal = None;
                self.state.lightbox = None;
                self.state.active_dock = ActiveDock::Home;
                self.state.hero_mode = false;
                self.update(Message::SelectTask(tid))
            }

            // Keyboard shortcuts & Design-Studio-bound AI drawer
            Message::ToggleCodeChatDock => {
                self.state.code_chat.open = !self.state.code_chat.open;
                if self.state.code_chat.open {
                    let target_tid = if self.state.active_dock == ActiveDock::Design {
                        self.state
                            .design_studio
                            .bound_task_id
                            .clone()
                            .or_else(|| self.state.preferred_live_side_task_id())
                            .or_else(|| self.state.code_chat.task_id.clone())
                    } else {
                        self.state
                            .code_chat
                            .task_id
                            .clone()
                            .or_else(|| self.state.preferred_live_side_task_id())
                    };
                    if let Some(tid) = target_tid {
                        return self.update(Message::CodeChatSelectTask(tid));
                    }
                }
                Task::none()
            }
            Message::OpenCodeChatDock => {
                self.state.code_chat.open = true;
                let target_tid = if self.state.active_dock == ActiveDock::Design {
                    self.state
                        .design_studio
                        .bound_task_id
                        .clone()
                        .or_else(|| self.state.preferred_live_side_task_id())
                        .or_else(|| self.state.code_chat.task_id.clone())
                } else {
                    self.state
                        .code_chat
                        .task_id
                        .clone()
                        .or_else(|| self.state.preferred_live_side_task_id())
                };
                if let Some(tid) = target_tid {
                    return self.update(Message::CodeChatSelectTask(tid));
                }
                Task::none()
            }
            Message::CodeChatSetMode(mode) => {
                let task_id = self.state.code_chat.task_id.clone();
                self.state.switch_side_draft(mode, task_id);
                Task::none()
            }
            Message::CodeChatToggleSessions => {
                self.state.code_chat.sessions_open = !self.state.code_chat.sessions_open;
                Task::none()
            }
            Message::CodeChatSessionQueryChanged(q) => {
                self.state.code_chat.session_query = q;
                Task::none()
            }
            Message::CodeChatSessionScopeChanged(scope) => {
                self.state.code_chat.session_scope = scope;
                Task::none()
            }
            Message::CodeChatNewSession => {
                self.detach_new_send(PermissionTarget::CodeChat);
                let mode = self.state.code_chat.mode.unwrap_or(SidebarMode::Code);
                self.state.switch_side_draft(mode, None);
                self.state.code_chat.new_draft_generation = self.state.code_chat.new_draft_generation.wrapping_add(1);
                self.state.code_chat.session_drafts.retain(|key, _| matches!(key, MainDraftKey::Session(_)));
                self.state.code_chat.new_chat_permission = None;
                self.state.code_chat.reset_history();
                self.state.code_chat.attachments.clear();
                self.state.code_chat.perm_menu_open = false;
                self.state.code_chat.model_menu_open = false;
                self.state.code_chat.sessions_open = false;
                self.state.set_code_chat_draft("");
                Task::none()
            }
            Message::CodeChatSelectTask(task_id) => {
                if self.state.code_chat.task_id.as_deref() != Some(task_id.as_str()) {
                    self.state.code_chat.reset_history();
                }
                let mode = self.state.code_chat.mode.unwrap_or(SidebarMode::Code);
                self.state.switch_side_draft(mode, Some(task_id.clone()));
                self.state.code_chat.sessions_open = false;
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let load_permission = self.load_permission_task(task_id.clone());
                let events = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let events = client.get_task_events_after(&task_id,None).unwrap_or_default();
                            (task_id, events)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    |(task_id, page)| Message::SideTreePage { task_id, page },
                );
                Task::batch([load_permission, events])
            }
            Message::SideTreePage {task_id,page} => {
                if self.state.code_chat.task_id.as_deref()!=Some(&task_id)
                    || (!page.reset && page.events.last().map(|e|e.seq)<self.state.code_chat.events.tail) {
                    return Task::none();
                }
                if page.reset {self.state.code_chat.reset_history();}
                let task=self.update(Message::CodeChatEventsLoaded {task_id,events:page.events});
                if let Some(metrics)=page.metrics {
                    self.state.code_chat.events.restore_metrics(metrics);
                    self.state.code_chat.cached_context=metrics.context;
                }
                task
            }
            Message::CodeChatEventsLoaded { task_id, events } => {
                if self.state.code_chat.task_id.as_deref() == Some(task_id.as_str()) {
                    self.state.reconcile_pending(&task_id, &events);
                    if !self.state.code_chat.apply_events(events) {
                        return Task::none();
                    }
                    let blocks_snapshot = self.state.code_chat.blocks.clone();
                    let ssh_act = self
                        .state
                        .mirror_ssh_blocks_to_terminal(&task_id, &blocks_snapshot);
                    let mut batch = self.fetch_missing_visual_artifacts();
                    batch.extend(self.fetch_user_images(&task_id, true));
                    if ssh_act.changed && self.state.active_dock == ActiveDock::Ssh {
                        if self.state.ssh.follow_ai {
                            if let Some((_, dir)) = ssh_act.follow_sftp_dir {
                                batch.push(self.update(Message::SshSftpList(dir)));
                            }
                        }
                        if let Some(client) = self.state.client.clone() {
                            batch.push(Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        let servers = client.list_ssh_servers().unwrap_or_default();
                                        let streams = client.list_ssh_ai_streams().unwrap_or_default();
                                        (servers, streams)
                                    })
                                    .await
                                    .unwrap_or_default()
                                },
                                |(s, a)| Message::SshLoaded(s, a),
                            ));
                        }
                    }
                    return Task::batch(batch);
                }
                Task::none()
            }
            Message::CodeChatEventsDelta {
                task_id,
                events,
                reset,
                high_water,
            } => {
                if self.state.code_chat.task_id.as_deref() == Some(task_id.as_str()) {
                    self.state.reconcile_pending(&task_id, &events);
                    if !self.state.code_chat.apply_events_delta(events, reset, high_water) {
                        return Task::none();
                    }
                    let blocks_snapshot = self.state.code_chat.blocks.clone();
                    let ssh_act = self
                        .state
                        .mirror_ssh_blocks_to_terminal(&task_id, &blocks_snapshot);
                    let mut batch = self.fetch_missing_visual_artifacts();
                    batch.extend(self.fetch_user_images(&task_id, true));
                    if ssh_act.changed && self.state.active_dock == ActiveDock::Ssh {
                        if self.state.ssh.follow_ai {
                            if let Some((_, dir)) = ssh_act.follow_sftp_dir {
                                batch.push(self.update(Message::SshSftpList(dir)));
                            }
                        }
                        if let Some(client) = self.state.client.clone() {
                            batch.push(Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        let servers = client.list_ssh_servers().unwrap_or_default();
                                        let streams = client.list_ssh_ai_streams().unwrap_or_default();
                                        (servers, streams)
                                    })
                                    .await
                                    .unwrap_or_default()
                                },
                                |(s, a)| Message::SshLoaded(s, a),
                            ));
                        }
                    }
                    return Task::batch(batch);
                }
                Task::none()
            }
            Message::CodeChatEditorAction(action) => {
                use iced::widget::text_editor;
                let action = match action {
                    text_editor::Action::Edit(text_editor::Edit::Paste(text)) => {
                        let cleaned = crate::math_format::sanitize_pasted_katex_text(&text);
                        text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(
                            cleaned,
                        )))
                    }
                    other => other,
                };
                self.state.code_chat.draft_editor.perform(action);
                let next = self.state.code_chat.draft_editor.text();
                if next == self.state.code_chat.draft { return Task::none(); }
                self.state.code_chat.draft.clone_from(&next);
                self.trigger_draft_autocomplete(PermissionTarget::CodeChat, &next)
            }
            Message::CodeChatTogglePermMenu => {
                self.state.code_chat.perm_menu_open = !self.state.code_chat.perm_menu_open;
                if self.state.code_chat.perm_menu_open {
                    self.state.code_chat.model_menu_open = false;
                }
                Task::none()
            }
            Message::CodeChatPickAttachment => self.pick_composer_files(PermissionTarget::CodeChat),
            Message::CodeChatRemoveAttachment(idx) => {
                if idx < self.state.code_chat.attachments.len() {
                    self.state.code_chat.attachments.remove(idx);
                }
                Task::none()
            }
            Message::CodeChatDismissContext(id) => {
                self.state.code_chat.dismissed_context_id = Some(id);
                Task::none()
            }
            Message::CodeChatOpenInMain(tid) => {
                self.state.active_dock = ActiveDock::Home;
                self.state.hero_mode = false;
                self.update(Message::SelectTask(tid))
            }
            Message::CodeChatQueuePrompt => self.enqueue_composer(PermissionTarget::CodeChat),
            Message::CodeChatInterjectPrompt | Message::CodeChatSend => self.send_composer(PermissionTarget::CodeChat),
            Message::CodeChatStop => {
                let (Some(client), Some(tid)) = (
                    self.state.client.clone(),
                    self.state.code_chat.task_id.clone(),
                ) else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .cancel_task(&tid)
                                .map(|_| "已停止伴随助手任务".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ApprovalDecided,
                )
            }

            // Dock #2 Workbench Dual Mode + SkillWorkbench (G04)
            Message::SelectWorkbenchMode(mode) => {
                self.state.workbench_mode = mode;
                match mode {
                    WorkbenchMode::Blueprint => self.update(Message::LoadBlueprint),
                    WorkbenchMode::Flows => self.update(Message::SkillWbLoadDrafts),
                }
            }
            Message::SkillWbLoadDrafts => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.list_workflow_drafts().unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::SkillWbDraftsLoaded,
                )
            }
            Message::SkillWbDraftsLoaded(drafts) => {
                self.state.skill_wb.drafts = drafts;
                if let Some(sel) = self.state.skill_wb.selected_task_id.clone() {
                    if let Some(d) = self
                        .state
                        .skill_wb
                        .drafts
                        .iter()
                        .find(|d| d.source_task == sel)
                    {
                        let did = d.id.clone();
                        self.state.skill_wb.active_draft_id = Some(did.clone());
                        if let Some(client) = self.state.client.clone() {
                            return Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        let files = client
                                            .get_workflow_draft_files(&did)
                                            .unwrap_or_default();
                                        (did, files)
                                    })
                                    .await
                                    .unwrap_or_default()
                                },
                                |(draft_id, files)| Message::SkillWbDraftFilesLoaded {
                                    draft_id,
                                    files,
                                },
                            );
                        }
                    }
                }
                Task::none()
            }
            Message::SkillWbQueryChanged(q) => {
                self.state.skill_wb.query = q;
                Task::none()
            }
            Message::SkillWbSelectTask(task_id) => {
                self.state.skill_wb.selected_task_id = Some(task_id.clone());
                self.state.skill_wb.loading_programs = true;
                self.state.skill_wb.load_error.clear();
                self.state.skill_wb.programs.clear();
                self.state.skill_wb.selected_turn_idx = 0;
                self.state.skill_wb.selected_file_path = None;
                self.state.skill_wb.draft_files.clear();
                self.state.skill_wb.code_tab = SkillCodeTab::Original;

                let matching_draft = self
                    .state
                    .skill_wb
                    .drafts
                    .iter()
                    .find(|d| d.source_task == task_id)
                    .map(|d| d.id.clone());
                self.state.skill_wb.active_draft_id = matching_draft.clone();

                let Some(client) = self.state.client.clone() else {
                    self.state.skill_wb.loading_programs = false;
                    return Task::none();
                };
                let mut batch = Vec::new();
                let c1 = client.clone();
                let tid = task_id.clone();
                batch.push(Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let res = c1
                                .get_session_programs(&tid)
                                .map_err(|e| format!("{e:#}"));
                            (tid, res)
                        })
                        .await
                        .unwrap_or_else(|e| (String::new(), Err(format!("{e}"))))
                    },
                    |(task_id, programs)| Message::SkillWbProgramsLoaded { task_id, programs },
                ));
                if let Some(did) = matching_draft {
                    batch.push(Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let files = client
                                    .get_workflow_draft_files(&did)
                                    .unwrap_or_default();
                                (did, files)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(draft_id, files)| Message::SkillWbDraftFilesLoaded { draft_id, files },
                    ));
                }
                Task::batch(batch)
            }
            Message::SkillWbProgramsLoaded { task_id, programs } => {
                if self.state.skill_wb.selected_task_id.as_deref() == Some(task_id.as_str()) {
                    self.state.skill_wb.loading_programs = false;
                    match programs {
                        Ok(list) => {
                            self.state.skill_wb.programs = list;
                            self.state.skill_wb.load_error.clear();
                        }
                        Err(e) => {
                            self.state.skill_wb.load_error = e;
                        }
                    }
                }
                Task::none()
            }
            Message::SkillWbSelectTurn(idx) => {
                self.state.skill_wb.selected_turn_idx = idx;
                self.state.skill_wb.selected_file_path = None;
                Task::none()
            }
            Message::SkillWbSelectCodeTab(tab) => {
                self.state.skill_wb.code_tab = tab;
                Task::none()
            }
            Message::SkillWbSelectFile(fp) => {
                self.state.skill_wb.selected_file_path = fp;
                Task::none()
            }
            Message::SkillWbDraftFilesLoaded { draft_id, files } => {
                if self.state.skill_wb.active_draft_id.as_deref() == Some(draft_id.as_str()) {
                    if !files.is_empty() && self.state.skill_wb.code_tab == SkillCodeTab::Original {
                        self.state.skill_wb.code_tab = SkillCodeTab::Draft;
                    }
                    self.state.skill_wb.draft_files = files;
                }
                Task::none()
            }
            Message::SkillWbCreateDraft(task_id) => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                self.state.skill_wb.creating_draft = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .create_workflow_draft(&task_id)
                                .map(|title| format!("已创建技能草稿：{title}"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::SkillWbDraftCreated,
                )
            }
            Message::SkillWbDraftCreated(res) => {
                self.state.skill_wb.creating_draft = false;
                match res {
                    Ok(msg) => Task::batch([
                        self.notify_toast(msg, false),
                        self.update(Message::SkillWbLoadDrafts),
                    ]),
                    Err(e) => self.notify_toast(format!("创建技能草稿失败: {e}"), true),
                }
            }
            Message::SkillWbOpenDraftChat(draft_id) => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .open_workflow_draft_chat(&draft_id)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::SkillWbDraftChatOpened,
                )
            }
            Message::SkillWbDraftChatOpened(res) => match res {
                Ok(chat_tid) => {
                    self.state.code_chat.open = true;
                    self.update(Message::CodeChatSelectTask(chat_tid))
                }
                Err(e) => self.notify_toast(format!("打开草稿对话失败: {e}"), true),
            },
            Message::SkillWbDistillToBlueprint(task_id) => {
                self.state.workbench_mode = WorkbenchMode::Blueprint;
                self.state.active_dock = ActiveDock::Home;
                self.state.hero_mode = false;
                let prompt = format!(
                    "请复盘历史会话 `{task_id}` 的证据，提炼可复用的代码、文档、数据、规则或决策知识，写入对应知识空间并保留来源。"
                );
                self.update(Message::SendStarterPrompt(prompt))
            }

            // G05 · Settings full form editing & ShellSetupDialog
            Message::SettingsEditProvider(idx) => {
                self.state.settings_draft.editing_provider_idx = idx;
                Task::none()
            }
            Message::SettingsResearchPricing(provider_id) => {
                let prompt = build_pricing_research_prompt(
                    self.state.full_settings.as_ref(),
                    provider_id.as_deref(),
                );
                self.state.active_modal = None;
                self.state.active_dock = ActiveDock::Home;
                let reset_task = self.start_new_main_session(SidebarMode::Chat);
                self.state.set_draft(prompt);
                let send_task = self.update(Message::SendPrompt);
                Task::batch([reset_task, send_task])
            }
            Message::SettingsAddProvider => {
                let n = self.state.settings_draft.providers.len() + 1;
                self.state.settings_draft.providers.push(EditableProvider {
                    id: format!("custom-{n}"),
                    display_name: format!("自定义提供商 {n}"),
                    url: "https://api.openai.com/v1".into(),
                    api_type: "openai-completions".into(),
                    api_key_input: String::new(),
                    has_api_key: false,
                    preset_vendor: "custom".into(),
                    ..EditableProvider::default()
                });
                self.state.settings_draft.editing_provider_idx =
                    Some(self.state.settings_draft.providers.len() - 1);
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsActivateVendor(vendor_id) => {
                let target_vid = vendor_id.trim().to_ascii_lowercase();
                if let Some(existing_idx) = self
                    .state
                    .settings_draft
                    .providers
                    .iter()
                    .position(|p| {
                        p.preset_vendor.eq_ignore_ascii_case(&target_vid)
                            || p.id.eq_ignore_ascii_case(&target_vid)
                    })
                {
                    if self.state.settings_draft.editing_provider_idx == Some(existing_idx) {
                        self.state.settings_draft.editing_provider_idx = None;
                    } else {
                        self.state.settings_draft.editing_provider_idx = Some(existing_idx);
                    }
                    return Task::none();
                }

                let (display_name, default_url, default_api_type, _) =
                    official_vendor_defaults(self.state.full_settings.as_ref(), &target_vid);
                let mut candidate_id = target_vid.clone();
                let mut suffix = 2usize;
                while self
                    .state
                    .settings_draft
                    .providers
                    .iter()
                    .any(|p| p.id.eq_ignore_ascii_case(&candidate_id))
                {
                    candidate_id = format!("{target_vid}-{suffix}");
                    suffix += 1;
                }
                self.state.settings_draft.providers.push(EditableProvider {
                    id: candidate_id,
                    display_name,
                    url: default_url,
                    api_type: default_api_type,
                    api_key_input: String::new(),
                    has_api_key: false,
                    preset_vendor: target_vid,
                    cost_multiplier_input: String::new(),
                    models: Vec::new(),
                    ..EditableProvider::default()
                });
                self.state.settings_draft.editing_provider_idx =
                    Some(self.state.settings_draft.providers.len() - 1);
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsResetVendorUrl(idx) => {
                let vendor_id = self
                    .state
                    .settings_draft
                    .providers
                    .get(idx)
                    .map(|p| p.preset_vendor.clone())
                    .unwrap_or_default();
                if !vendor_id.is_empty() && vendor_id != "custom" {
                    let (_, default_url, _, _) =
                        official_vendor_defaults(self.state.full_settings.as_ref(), &vendor_id);
                    if let Some(pr) = self.state.settings_draft.providers.get_mut(idx) {
                        if pr.url != default_url {
                            pr.url = default_url;
                            pr.models.clear();
                            pr.model_filter.clear();
                            pr.model_page = 0;
                            pr.invalidate_model_discovery();
                            self.state.settings_draft.dirty = true;
                        }
                    }
                }
                Task::none()
            }
            Message::SettingsTogglePresetModel(idx, model) => {
                let current = self.state.full_settings.as_ref().is_some_and(|settings| {
                    settings.orchestrator_model == model
                        && self
                            .state
                            .settings_draft
                            .providers
                            .get(idx)
                            .is_some_and(|pr| pr.id == settings.orchestrator_provider)
                });
                if current {
                    return Task::none();
                }
                let draft = &mut self.state.settings_draft;
                if !draft.saving
                    && let Some(pr) = draft.providers.get_mut(idx)
                {
                    if let Some(pos) = pr.models.iter().position(|id| id == &model) {
                        pr.models.remove(pos);
                    } else {
                        pr.models.push(model);
                    }
                    draft.dirty = true;
                }
                Task::none()
            }
            Message::SettingsDeleteProvider(idx) => {
                if idx < self.state.settings_draft.providers.len() {
                    self.state.settings_draft.providers.remove(idx);
                    self.state.settings_draft.editing_provider_idx = None;
                    self.state.settings_draft.dirty = true;
                }
                Task::none()
            }
            Message::SettingsProviderField(idx, field, val) => {
                let vendor_defaults = if matches!(field, ProviderField::PresetVendor) {
                    let trimmed = val.trim().to_ascii_lowercase();
                    if !trimmed.is_empty() && trimmed != "custom" && trimmed != "none" {
                        let (_, default_url, default_api_type, _) =
                            official_vendor_defaults(self.state.full_settings.as_ref(), &trimmed);
                        Some((default_url, default_api_type))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(pr) = self.state.settings_draft.providers.get_mut(idx) {
                    let mut url_changed = matches!(field, ProviderField::Url) && pr.url != val;
                    let mut request_changed = match field {
                        ProviderField::Id => pr.id != val,
                        ProviderField::Url => pr.url != val,
                        ProviderField::ApiType => pr.api_type != val,
                        ProviderField::ApiKey => pr.api_key_input != val,
                        ProviderField::DisplayName
                        | ProviderField::PresetVendor
                        | ProviderField::CostMultiplier => false,
                    };
                    match field {
                        ProviderField::Id => pr.id = val,
                        ProviderField::DisplayName => pr.display_name = val,
                        ProviderField::Url => pr.url = val,
                        ProviderField::ApiType => pr.api_type = val,
                        ProviderField::ApiKey => pr.api_key_input = val,
                        ProviderField::PresetVendor => {
                            pr.preset_vendor = val;
                            if let Some((default_url, default_api_type)) = vendor_defaults {
                                if pr.api_type != default_api_type {
                                    pr.api_type = default_api_type;
                                    request_changed = true;
                                }
                                let cur_url = pr.url.trim().trim_end_matches('/');
                                if cur_url.is_empty() || is_known_official_default_url(cur_url) {
                                    if pr.url != default_url {
                                        pr.url = default_url;
                                        url_changed = true;
                                        request_changed = true;
                                    }
                                }
                            }
                        }
                        ProviderField::CostMultiplier => pr.cost_multiplier_input = val,
                    }
                    if url_changed {
                        pr.models.clear();
                        pr.model_filter.clear();
                        pr.model_page = 0;
                    }
                    if request_changed {
                        pr.invalidate_model_discovery();
                    }
                    self.state.settings_draft.dirty = true;
                }
                Task::none()
            }
            Message::SettingsDiscoverModels(idx) => self.discover_settings_models(idx),
            Message::SettingsModelsDiscovered(idx, request, result) => {
                if let Some(pr) = self.state.settings_draft.providers.get_mut(idx)
                    && matches!(pr.model_discovery, ModelDiscovery::Loading(id) if id == request)
                {
                    pr.model_discovery = match result {
                        Ok(mut models) => {
                            models.retain(|model| !model.trim().is_empty());
                            models.sort_unstable();
                            models.dedup();
                            if !models.is_empty() {
                                let before = pr.models.len();
                                pr.models.retain(|selected| models.contains(selected));
                                if pr.models.len() != before {
                                    self.state.settings_draft.dirty = true;
                                }
                            }
                            ModelDiscovery::Ready(models)
                        }
                        Err(error) => ModelDiscovery::Failed(error),
                    };
                    pr.model_page = 0;
                }
                Task::none()
            }
            Message::SettingsModelFilter(idx, filter) => {
                if let Some(pr) = self.state.settings_draft.providers.get_mut(idx) {
                    pr.model_filter = filter;
                    pr.model_page = 0;
                }
                Task::none()
            }
            Message::SettingsModelPage(idx, page) => {
                if let Some(pr) = self.state.settings_draft.providers.get_mut(idx) {
                    pr.model_page = page;
                }
                Task::none()
            }
            Message::SettingsManualModel(idx, model) => {
                if let Some(pr) = self.state.settings_draft.providers.get_mut(idx) {
                    pr.manual_model = model;
                }
                Task::none()
            }
            Message::SettingsAddManualModel(idx) => {
                let draft = &mut self.state.settings_draft;
                if !draft.saving && let Some(pr) = draft.providers.get_mut(idx) {
                    let model = pr.manual_model.trim();
                    if !model.is_empty() && !pr.models.iter().any(|id| id == model) {
                        pr.models.push(model.to_owned());
                        pr.model_filter.clear();
                        pr.model_page = 0;
                        draft.dirty = true;
                    }
                    pr.manual_model.clear();
                }
                Task::none()
            }
            Message::SettingsToggleModel(idx, model) => {
                let current = self.state.full_settings.as_ref().is_some_and(|settings| {
                    settings.orchestrator_model == model
                        && self.state.settings_draft.providers.get(idx)
                            .is_some_and(|pr| pr.id == settings.orchestrator_provider)
                });
                if current {
                    return Task::none();
                }
                let draft = &mut self.state.settings_draft;
                if !draft.saving && let Some(pr) = draft.providers.get_mut(idx) {
                    if let Some(pos) = pr.models.iter().position(|id| id == &model) {
                        pr.models.remove(pos);
                        draft.dirty = true;
                    } else if matches!(&pr.model_discovery, ModelDiscovery::Ready(ids) if ids.contains(&model)) {
                        pr.models.push(model);
                        draft.dirty = true;
                    }
                }
                Task::none()
            }
            Message::SettingsSetSpecialModel(role, prov, model) => {
                match role {
                    SpecialModelRole::Visual => {
                        self.state.settings_draft.visual_provider = prov;
                        self.state.settings_draft.visual_model = model;
                    }
                    SpecialModelRole::Delegate => {
                        self.state.settings_draft.delegate_provider = prov;
                        self.state.settings_draft.delegate_model = model;
                    }
                    SpecialModelRole::BlueprintArchivist => {
                        let changed = self.state.settings_draft.blueprint_archivist_provider != prov
                            || self.state.settings_draft.blueprint_archivist_model != model;
                        self.state.settings_draft.blueprint_archivist_provider = prov;
                        self.state.settings_draft.blueprint_archivist_model = model;
                        if changed {
                            self.state.settings_draft.blueprint_archivist_effort.clear();
                        }
                    }
                    SpecialModelRole::Observer => {
                        let changed = self.state.settings_draft.observer_provider != prov
                            || self.state.settings_draft.observer_model != model;
                        self.state.settings_draft.observer_provider = prov;
                        self.state.settings_draft.observer_model = model;
                        if changed {
                            self.state.settings_draft.observer_effort.clear();
                        }
                        self.state.settings_draft.observer_dirty = true;
                    }
                    SpecialModelRole::HermitCrabTeacher => {
                        self.state.settings_draft.hermitcrab_teacher_provider = prov;
                        self.state.settings_draft.hermitcrab_teacher_model = model;
                    }
                }
                self.state.settings_draft.special_picker_open = None;
                self.state.settings_draft.special_picker_filter.clear();
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsSetHermitCrabTeacherMode(mode) => {
                self.state.settings_draft.hermitcrab_teacher_mode = mode;
                if self.state.settings_draft.hermitcrab_teacher_mode == "off"
                    && matches!(
                        self.state.settings_draft.special_picker_open,
                        Some(
                            SpecialPickerSlot::HermitCrabTeacherProvider
                                | SpecialPickerSlot::HermitCrabTeacherModel
                        )
                    )
                {
                    self.state.settings_draft.special_picker_open = None;
                }
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsSetObserverEffort(effort) => {
                self.state.settings_draft.observer_effort = effort;
                self.state.settings_draft.observer_dirty = true;
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsToggleObserverFastMode => {
                self.state.settings_draft.observer_fast_mode =
                    !self.state.settings_draft.observer_fast_mode;
                self.state.settings_draft.observer_dirty = true;
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsSetBlueprintArchivistMode(mode) => {
                self.state.settings_draft.blueprint_archivist_mode = mode;
                if self.state.settings_draft.blueprint_archivist_mode == "off"
                    && matches!(
                        self.state.settings_draft.special_picker_open,
                        Some(
                            SpecialPickerSlot::BlueprintArchivistProvider
                                | SpecialPickerSlot::BlueprintArchivistModel
                        )
                    )
                {
                    self.state.settings_draft.special_picker_open = None;
                }
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsSetBlueprintArchivistEffort(effort) => {
                self.state.settings_draft.blueprint_archivist_effort = effort;
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsToggleSpecialPicker(slot) => {
                if self.state.settings_draft.special_picker_open == Some(slot) {
                    self.state.settings_draft.special_picker_open = None;
                } else {
                    self.state.settings_draft.special_picker_open = Some(slot);
                }
                self.state.settings_draft.special_picker_filter.clear();
                Task::none()
            }
            Message::SettingsSpecialPickerFilter(filter) => {
                self.state.settings_draft.special_picker_filter = filter;
                Task::none()
            }
            Message::SettingsSetWebSearch(prov) => {
                self.state.settings_draft.web_search_provider = prov;
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsShellPathChanged(is_pwsh, val) => {
                if is_pwsh {
                    self.state.settings_draft.pwsh_path = val;
                } else {
                    self.state.settings_draft.bash_path = val;
                }
                self.state.settings_draft.dirty = true;
                Task::none()
            }
            Message::SettingsDiscard => {
                if let Some(fs) = self.state.full_settings.clone() {
                    self.state.settings_draft.load_from(&fs);
                } else {
                    self.state.settings_draft.dirty = false;
                }
                self.notify_toast("已放弃未保存的设置更改", false)
            }
            Message::SettingsSave => {
                if self.state.settings_draft.saving {
                    return Task::none();
                }
                let (Some(client), Some(fs)) = (
                    self.state.client.clone(),
                    self.state.full_settings.clone(),
                ) else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                if let Some((idx, provider)) = self
                    .state
                    .settings_draft
                    .providers
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.models.is_empty())
                {
                    let name = if provider.display_name.trim().is_empty() {
                        provider.id.as_str()
                    } else {
                        provider.display_name.as_str()
                    };
                    let message = format!(
                        "请为「{name}」至少选择一个模型（已自动定位，不用可点击「删除此提供商」）"
                    );
                    self.state.settings_tab = SettingsTab::Models;
                    self.state.settings_draft.editing_provider_idx = Some(idx);
                    return self.notify_toast(message, true);
                }
                for (idx, ep) in self.state.settings_draft.providers.iter().enumerate() {
                    let raw_mult = ep.cost_multiplier_input.trim();
                    if !raw_mult.is_empty() {
                        match raw_mult.parse::<f64>() {
                            Ok(v) if v.is_finite() && v > 0.0 && v <= 100.0 => {}
                            _ => {
                                let name = if ep.display_name.is_empty() {
                                    ep.id.clone()
                                } else {
                                    ep.display_name.clone()
                                };
                                self.state.settings_tab = SettingsTab::Models;
                                self.state.settings_draft.editing_provider_idx = Some(idx);
                                return self.notify_toast(
                                    format!(
                                        "「{name}」的计费倍率格式无效，请填大于 0 的数字（例如 1.0 或 0.5）"
                                    ),
                                    true,
                                );
                            }
                        }
                    }
                }
                let mut payload = fs.raw.clone();
                if !payload.is_object() {
                    payload = json!({});
                }
                let draft = &self.state.settings_draft;
                let existing_by_id: HashMap<String, serde_json::Value> = fs
                    .raw
                    .get("providers")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| {
                                p.get("id")
                                    .and_then(|s| s.as_str())
                                    .map(|id| (id.to_string(), p.clone()))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let providers_json: Vec<serde_json::Value> = draft
                    .providers
                    .iter()
                    .map(|ep| {
                        let pid = ep.id.trim();
                        let mut obj = existing_by_id
                            .get(pid)
                            .cloned()
                            .unwrap_or_else(|| json!({}));

                        if let Some(map) = obj.as_object_mut() {
                            let prev_pv = map
                                .get("preset_vendor")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_owned();
                            map.insert("id".into(), json!(pid));
                            map.insert("display_name".into(), json!(ep.display_name.trim()));
                            map.insert("url".into(), json!(ep.url.trim()));
                            map.insert("api_type".into(), json!(ep.api_type.trim()));
                            map.insert("models".into(), json!(ep.models));
                            let pv = ep.preset_vendor.trim();
                            if !prev_pv.eq_ignore_ascii_case(pv) {
                                // Vendor preset alignment changed: let backend recompute official capabilities cleanly.
                                map.remove("model_capabilities");
                            }
                            if pv.is_empty() {
                                map.remove("preset_vendor");
                            } else {
                                map.insert("preset_vendor".into(), json!(pv));
                            }
                            let mult = ep
                                .cost_multiplier_input
                                .trim()
                                .parse::<f64>()
                                .ok()
                                .filter(|v| v.is_finite() && *v > 0.0 && *v <= 100.0)
                                .unwrap_or(1.0);
                            map.insert("cost_multiplier".into(), json!(mult));
                            if !ep.api_key_input.trim().is_empty() {
                                map.insert("api_key".into(), json!(ep.api_key_input.trim()));
                            }
                        }
                        obj
                    })
                    .collect();
                if let Some(root) = payload.as_object_mut() {
                    root.insert("providers".into(), json!(providers_json));
                    apply_orchestrator_fallback(
                        root,
                        &fs.orchestrator_provider,
                        &fs.orchestrator_model,
                        &draft.providers,
                    );
                    prune_stale_plugin_models(root, &draft.providers);
                    let active_orch_provider = root
                        .get("orchestrator_provider")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&fs.orchestrator_provider)
                        .to_owned();
                    let active_orch_model = root
                        .get("orchestrator_model")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&fs.orchestrator_model)
                        .to_owned();
                    root.insert("bash_path".into(), json!(draft.bash_path.trim()));
                    root.insert("pwsh_path".into(), json!(draft.pwsh_path.trim()));
                    let ws_provider = sanitize_web_search_provider(
                        &draft.web_search_provider,
                        &draft.providers,
                    );
                    root.insert("web_search_provider".into(), json!(ws_provider));
                    sanitize_image_generation(root, &draft.providers);
                    let (vis_p, vis_m) = sanitize_special_model_ref(
                        &draft.visual_provider,
                        &draft.visual_model,
                        &active_orch_provider,
                        &active_orch_model,
                        &draft.providers,
                    );
                    let existing_visual = fs.raw.get("visual_tool");
                    root.insert(
                        "visual_tool".into(),
                        merge_special_model_settings(existing_visual, &vis_p, &vis_m),
                    );
                    let (del_p, del_m) = sanitize_special_model_ref(
                        &draft.delegate_provider,
                        &draft.delegate_model,
                        &active_orch_provider,
                        &active_orch_model,
                        &draft.providers,
                    );
                    let existing_delegate = fs.raw.get("delegate_agent");
                    root.insert(
                        "delegate_agent".into(),
                        merge_special_model_settings(existing_delegate, &del_p, &del_m),
                    );
                    let (arch_p, arch_m) = sanitize_special_model_ref(
                        &draft.blueprint_archivist_provider,
                        &draft.blueprint_archivist_model,
                        &active_orch_provider,
                        &active_orch_model,
                        &draft.providers,
                    );
                    let existing_archivist = fs.raw.get("blueprint_archivist");
                    let mut archivist_json = merge_special_model_settings(
                        existing_archivist,
                        &arch_p,
                        &arch_m,
                    );
                    if let Some(obj) = archivist_json.as_object_mut() {
                        let eff_p = if arch_p.is_empty() {
                            active_orch_provider.as_str()
                        } else {
                            arch_p.as_str()
                        };
                        let eff_m = if arch_m.is_empty() {
                            active_orch_model.as_str()
                        } else {
                            arch_m.as_str()
                        };
                        let effort = sanitize_model_effort(
                            &draft.blueprint_archivist_effort,
                            Some(&fs),
                            eff_p,
                            eff_m,
                        );
                        if effort.is_empty() || (arch_p.is_empty() && arch_m.is_empty()) {
                            obj.remove("reasoning_effort");
                        } else {
                            obj.insert("reasoning_effort".into(), json!(effort));
                        }
                    }
                    root.insert("blueprint_archivist".into(), archivist_json);
                    let archivist_mode = match draft.blueprint_archivist_mode.trim() {
                        "always" => "always",
                        "off" => "off",
                        _ => "existing_only",
                    };
                    root.insert("blueprint_archivist_mode".into(), json!(archivist_mode));
                    let (hc_p, hc_m) = sanitize_special_model_ref(
                        &draft.hermitcrab_teacher_provider,
                        &draft.hermitcrab_teacher_model,
                        &active_orch_provider,
                        &active_orch_model,
                        &draft.providers,
                    );
                    let existing_hc = fs.raw.get("hermitcrab_teacher");
                    root.insert(
                        "hermitcrab_teacher".into(),
                        merge_special_model_settings(existing_hc, &hc_p, &hc_m),
                    );
                    let hc_mode = match draft.hermitcrab_teacher_mode.trim() {
                        "off" => "off",
                        _ => "ask_when_uncertain",
                    };
                    root.insert("hermitcrab_teacher_mode".into(), json!(hc_mode));
                }
                let observer_patch = if self.state.settings_draft.observer_dirty {
                    let draft = &self.state.settings_draft;
                    let (obs_p, obs_m) = sanitize_special_model_ref(
                        &draft.observer_provider,
                        &draft.observer_model,
                        &fs.orchestrator_provider,
                        &fs.orchestrator_model,
                        &draft.providers,
                    );
                    let eff_p = if obs_p.is_empty() {
                        fs.orchestrator_provider.as_str()
                    } else {
                        obs_p.as_str()
                    };
                    let eff_m = if obs_m.is_empty() {
                        fs.orchestrator_model.as_str()
                    } else {
                        obs_m.as_str()
                    };
                    let obs_eff = sanitize_model_effort(
                        &draft.observer_effort,
                        Some(&fs),
                        eff_p,
                        eff_m,
                    );
                    Some(json!({
                        "provider": obs_p,
                        "model": obs_m,
                        "reasoning_effort": if obs_m.is_empty() { "" } else { obs_eff.as_str() },
                        "fast_mode": draft.observer_fast_mode,
                    }))
                } else {
                    None
                };
                self.state.settings_draft.saving = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let saved = client
                                .save_full_settings(&payload)
                                .map_err(|e| format!("{e:#}"))?;
                            if let Some(patch) = observer_patch {
                                client
                                    .patch_observer_config(patch)
                                    .map_err(|e| format!("观察者模型保存失败: {e:#}"))?;
                            }
                            Ok(saved)
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::SettingsSaved,
                )
            }
            Message::SettingsSaved(res) => {
                self.state.settings_draft.saving = false;
                match res {
                    Ok(fs) => {
                        self.state.settings_draft.load_from(&fs);
                        self.state.settings_summary = Some(parse_settings_summary(&fs.raw));
                        self.state.full_settings = Some(fs);
                        let mut tasks = vec![self.notify_toast("设置已保存生效", false)];
                        if let Some(client) = self.state.client.clone() {
                            tasks.push(Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        client.get_observer_config().map_err(|e| format!("{e:#}"))
                                    })
                                    .await
                                    .unwrap_or_else(|e| Err(format!("{e}")))
                                },
                                Message::ObserverConfigLoaded,
                            ));
                        }
                        Task::batch(tasks)
                    }
                    Err(e) => self.notify_toast(format!("保存设置失败: {e}"), true),
                }
            }
            Message::ShellSetupToggleManual => {
                self.state.shell_setup.manual_open = !self.state.shell_setup.manual_open;
                Task::none()
            }
            Message::ShellSetupManualPathChanged(v) => {
                self.state.shell_setup.manual_path = v;
                Task::none()
            }
            Message::ShellSetupDetectManual => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let manual = self.state.shell_setup.manual_path.trim().to_string();
                self.state.shell_setup.busy = true;
                self.state.shell_setup.error.clear();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let arg = if manual.is_empty() {
                                None
                            } else {
                                Some(manual.as_str())
                            };
                            client.detect_shell(arg).map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ShellStatusLoaded,
                )
            }
            Message::ShellSetupStartInstall => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.shell_setup.busy = true;
                self.state.shell_setup.error.clear();
                self.state.shell_setup.log_text = "正在启动 Shell 安装程序…".into();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .start_shell_install()
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ShellSetupInstallResult,
                )
            }
            Message::ShellSetupInstallResult(res) => {
                self.state.shell_setup.busy = false;
                match res {
                    Ok(msg) => {
                        self.state.shell_setup.log_text = msg;
                        self.update(Message::DetectShellNow)
                    }
                    Err(e) => {
                        self.state.shell_setup.error = e;
                        Task::none()
                    }
                }
            }
            Message::ShellSetupCancelInstall => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.shell_setup.busy = false;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let _ = client.cancel_shell_install();
                            "已发送取消安装信号".to_string()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    |msg| Message::ShellSetupInstallResult(Ok(msg)),
                )
            }

            // G06 · History Calendar & Global ImageLightbox
            Message::HistoryCalendarLoaded(cal) => {
                if self.state.history_month.is_empty() && !cal.month.is_empty() {
                    self.state.history_month = cal.month.clone();
                }
                self.state.history_calendar = cal;
                Task::none()
            }
            Message::HistoryShiftMonth(delta) => {
                let cur = if !self.state.history_month.is_empty() {
                    self.state.history_month.clone()
                } else if !self.state.history_calendar.month.is_empty() {
                    self.state.history_calendar.month.clone()
                } else {
                    "2026-11".to_string()
                };
                self.state.history_month = shift_calendar_month(&cur, delta);
                self.update(Message::SearchHistorySubmit)
            }
            Message::HistorySelectDate(date) => {
                self.state.history_selected_date = date;
                self.update(Message::SearchHistorySubmit)
            }
            Message::OpenLightbox { items, index } => {
                if !items.is_empty() {
                    let safe_idx = index.min(items.len() - 1);
                    self.state.lightbox = Some(LightboxState {
                        items,
                        index: safe_idx,
                        zoom: 1.0,
                    });
                }
                Task::none()
            }
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    fn discover_settings_models(&mut self, idx: usize) -> Task<Message> {
        let draft = &mut self.state.settings_draft;
        let Some(pr) = draft.providers.get_mut(idx) else {
            return Task::none();
        };
        if draft.saving || matches!(pr.model_discovery, ModelDiscovery::Loading(_)) {
            return Task::none();
        }
        pr.invalidate_model_discovery();
        let Some(client) = self.state.client.clone() else {
            pr.model_discovery = ModelDiscovery::Failed("本地内核尚未连接".into());
            return Task::none();
        };
        draft.model_request_id += 1;
        let request = draft.model_request_id;
        pr.model_discovery = ModelDiscovery::Loading(request);
        let (id, url, api_type, key) = (
            pr.id.trim().to_owned(),
            pr.url.trim().to_owned(),
            pr.api_type.trim().to_owned(),
            pr.api_key_input.trim().to_owned(),
        );
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client
                        .discover_provider_models(&id, &url, Some(&api_type), Some(&key))
                        .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |result| Message::SettingsModelsDiscovered(idx, request, result),
        )
    }
}

pub(super) use super::settings_sanitize::*;

pub(super) fn build_pricing_research_prompt(
    settings: Option<&FullSettingsData>,
    provider_id: Option<&str>,
) -> String {
    let target_providers: Vec<&ProviderEntry> = match (settings, provider_id) {
        (Some(fs), Some(pid)) => fs.providers.iter().filter(|p| p.id == pid).collect(),
        (Some(fs), None) => fs.providers.iter().collect(),
        _ => Vec::new(),
    };
    let scope_desc = if target_providers.is_empty() {
        "当前已配置的所有供应商和模型".to_owned()
    } else {
        target_providers
            .iter()
            .map(|p| {
                let name = if p.display_name.is_empty() {
                    p.id.as_str()
                } else {
                    p.display_name.as_str()
                };
                let models = if p.models.is_empty() {
                    "（请先通过 pricing.list 查看）".to_owned()
                } else {
                    p.models.join(", ")
                };
                let vendor_note = match (p.preset_vendor.as_deref(), p.is_relay) {
                    (Some(v), true) => format!("，官方规格对齐 {v}（中转站地址，请按 {v} 官方规格核查）"),
                    (Some(v), false) => format!("，官方厂商 {v}"),
                    _ => String::new(),
                };
                format!(
                    "- 供应商 `{}`（{}，接口 {}{}）：{}",
                    p.id, name, p.url, vendor_note, models
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "请帮我调研并更新模型 API 计费参考与模型能力参数（含思考等级）：\n\n{scope_desc}\n\n\
         执行步骤：\n\
         1. 先调用 `pricing.list()` 确认当前已注册的供应商、模型 ID、现有单价，以及各模型缺失的 `reasoning_efforts`（思考等级）、`context_window`、`max_output_tokens`。\n\
         2. 联网查询各模型最新的官方 API 参数与定价（若提供商绑定了官方厂商但使用中转站地址，请直接按该官方厂商的公开 API 规格与单价核查，不要按中转站域名查询）：\n\
            - 计费：每 1M tokens 的输入 `input`、输出 `output`、缓存读取 `cache_read`、缓存写入 `cache_write`，币种 `USD` 或 `CNY`，以及长上下文倍率或峰谷折扣规则；\n\
            - 思考等级与规格：支持的思考等级 `reasoning_efforts`（从 `none` / `low` / `medium` / `high` / `xhigh` / `max` 中按模型实际支持填写，不支持思考的留空 `[]`）、推荐默认思考等级 `default_effort`、上下文窗口 `context_window`、最大输出 `max_output_tokens`。\n\
         3. 核实后，直接调用 `pricing.update({{ provider, models: [...] }})` 一并写入价格与思考等级/窗口规格并立即热生效（请附上 `source` 参考链接）。\n\
         4. 最后用简洁的 Markdown 表格列出每个模型写入后的单价、思考等级、上下文规格与数据来源；如果我使用的是中转站或自定义折扣，请提醒我直接回复汇率/折扣即可再次更新。"
    )
}

pub(super) fn official_vendor_defaults(
    settings: Option<&FullSettingsData>,
    vendor_id: &str,
) -> (String, String, String, Option<String>) {
    if let Some(vp) = settings
        .and_then(|fs| {
            fs.vendor_presets
                .iter()
                .find(|v| v.id.eq_ignore_ascii_case(vendor_id))
        })
    {
        let starter = preferred_starter_model(&vp.id, &vp.model_ids);
        return (
            if vp.name.is_empty() {
                vp.id.clone()
            } else {
                vp.name.clone()
            },
            vp.default_base_url.clone(),
            vp.default_api_type.clone(),
            starter,
        );
    }
    match vendor_id {
        "openai" => (
            "OpenAI".into(),
            "https://api.openai.com/v1".into(),
            "openai-responses".into(),
            Some("gpt-6.3-astra".into()),
        ),
        "deepseek" => (
            "DeepSeek".into(),
            "https://api.deepseek.com/anthropic".into(),
            "anthropic-messages".into(),
            Some("deepseek-flash".into()),
        ),
        "google" => (
            "Google Gemini".into(),
            "https://generativelanguage.googleapis.com/v1beta".into(),
            "google-gemini".into(),
            Some("gemini-3.1-pro".into()),
        ),
        "anthropic" => (
            "Anthropic".into(),
            "https://api.anthropic.com/v1".into(),
            "anthropic-messages".into(),
            Some("claude-sonnet-4-6".into()),
        ),
        "moonshot" => (
            "Moonshot Kimi".into(),
            "https://api.moonshot.cn/v1".into(),
            "openai-completions".into(),
            Some("kimi-k3".into()),
        ),
        "qwen" => (
            "Qwen".into(),
            "https://dashscope.aliyuncs.com/compatible-mode/v1".into(),
            "openai-completions".into(),
            Some("qwen3.8-27b".into()),
        ),
        _ => (
            vendor_id.to_owned(),
            "https://api.openai.com/v1".into(),
            "openai-completions".into(),
            None,
        ),
    }
}

fn preferred_starter_model(vendor_id: &str, models: &[String]) -> Option<String> {
    let preferred: &[&str] = match vendor_id {
        "openai" => &["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.2-astra", "gpt-5.4"],
        "deepseek" => &["deepseek-flash", "deepseek-v4-pro", "deepseek-chat"],
        "google" => &["gemini-3.1-pro", "gemini-3-flash", "gemini-2.5-pro"],
        "anthropic" => &["claude-sonnet-4-6", "claude-opus-4-6", "claude-sonnet-4-5"],
        "moonshot" => &["kimi-k3", "kimi-k2.6", "kimi-k2.5"],
        "qwen" => &["qwen3.8-27b"],
        _ => &[],
    };
    for p in preferred {
        if let Some(found) = models.iter().find(|m| m.eq_ignore_ascii_case(p)) {
            return Some(found.clone());
        }
    }
    models.first().cloned()
}

fn is_known_official_default_url(url: &str) -> bool {
    let norm = url.trim().trim_end_matches('/').to_ascii_lowercase();
    matches!(
        norm.as_str(),
        "https://api.openai.com/v1"
            | "https://api.deepseek.com/v1"
            | "https://api.deepseek.com/anthropic"
            | "https://generativelanguage.googleapis.com/v1beta"
            | "https://generativelanguage.googleapis.com/v1beta/openai"
            | "https://api.anthropic.com/v1"
            | "https://api.moonshot.cn/v1"
            | "https://api.moonshot.ai/v1"
            | "https://dashscope.aliyuncs.com/compatible-mode/v1"
    )
}

#[cfg(test)]
mod vendor_protocol_tests {
    use super::*;
    use iced::Size;

    #[test]
    fn vendor_selection_auto_aligns_protocols_while_preserving_relay_url() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);

        // Activating DeepSeek defaults to Anthropic Messages + /anthropic.
        let _ = app.update(Message::SettingsActivateVendor("deepseek".into()));
        assert_eq!(app.state.settings_draft.providers[0].api_type, "anthropic-messages");
        assert_eq!(
            app.state.settings_draft.providers[0].url,
            "https://api.deepseek.com/anthropic"
        );

        // Activating Google Gemini defaults to native google-gemini + /v1beta.
        let _ = app.update(Message::SettingsActivateVendor("google".into()));
        assert_eq!(app.state.settings_draft.providers[1].api_type, "google-gemini");
        assert_eq!(
            app.state.settings_draft.providers[1].url,
            "https://generativelanguage.googleapis.com/v1beta"
        );

        // Custom relay keeps its relay URL while auto-aligning protocol on vendor switch.
        let _ = app.update(Message::SettingsAddProvider);
        let idx = app.state.settings_draft.providers.len() - 1;
        let _ = app.update(Message::SettingsProviderField(
            idx,
            ProviderField::Url,
            "https://my-relay.example.com/api".into(),
        ));
        let _ = app.update(Message::SettingsProviderField(
            idx,
            ProviderField::PresetVendor,
            "openai".into(),
        ));
        assert_eq!(app.state.settings_draft.providers[idx].api_type, "openai-responses");
        assert_eq!(
            app.state.settings_draft.providers[idx].url,
            "https://my-relay.example.com/api"
        );

        let _ = app.update(Message::SettingsProviderField(
            idx,
            ProviderField::PresetVendor,
            "deepseek".into(),
        ));
        assert_eq!(app.state.settings_draft.providers[idx].api_type, "anthropic-messages");
        assert_eq!(
            app.state.settings_draft.providers[idx].url,
            "https://my-relay.example.com/api"
        );

        let _ = app.update(Message::SettingsProviderField(
            idx,
            ProviderField::PresetVendor,
            "google".into(),
        ));
        assert_eq!(app.state.settings_draft.providers[idx].api_type, "google-gemini");
        assert_eq!(
            app.state.settings_draft.providers[idx].url,
            "https://my-relay.example.com/api"
        );
    }

    #[test]
    fn prune_stale_plugin_models_removes_dangling_entries_so_plugins_follow_default() {
        let providers = vec![EditableProvider {
            id: "deepseekamr".into(),
            display_name: "DeepSeekAmr".into(),
            url: "http://192.168.99.122:8082/v1".into(),
            api_type: "openai-completions".into(),
            models: vec!["deepseek-v4.1-flash-1214".into()],
            ..EditableProvider::default()
        }];
        let mut root = json!({
            "plugin_models": {
                "ppt-master": [
                    { "provider": "deepseek", "model": "deepseek-flash" }
                ],
                "mixed": [
                    { "provider": "deepseek", "model": "deepseek-flash" },
                    { "provider": "deepseekamr", "model": "deepseek-v4.1-flash-1214" }
                ],
                "explicit-deny": []
            }
        });
        let map = root.as_object_mut().unwrap();
        prune_stale_plugin_models(map, &providers);
        let pm = map["plugin_models"].as_object().unwrap();
        assert!(!pm.contains_key("ppt-master"));
        assert_eq!(pm["mixed"].as_array().unwrap().len(), 1);
        assert_eq!(pm["mixed"][0]["provider"], "deepseekamr");
        assert!(pm.contains_key("explicit-deny"));
        assert!(pm["explicit-deny"].as_array().unwrap().is_empty());

        let (sp, sm) = sanitize_special_model_ref(
            "deepseek",
            "deepseek-flash",
            "deepseekamr",
            "deepseek-v4.1-flash-1214",
            &providers,
        );
        assert!(sp.is_empty() && sm.is_empty());
        let (ok_p, ok_m) = sanitize_special_model_ref(
            "deepseekamr",
            "deepseek-v4.1-flash-1214",
            "deepseekamr",
            "deepseek-v4.1-flash-1214",
            &providers,
        );
        assert_eq!(ok_p, "deepseekamr");
        assert_eq!(ok_m, "deepseek-v4.1-flash-1214");
    }

    #[test]
    fn changing_provider_url_clears_selected_models_and_discovery_drops_stale_ones() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.settings_draft.providers.push(EditableProvider {
            id: "deepseek".into(),
            display_name: "DeepSeek".into(),
            url: "https://api.deepseek.com/anthropic".into(),
            api_type: "anthropic-messages".into(),
            preset_vendor: "deepseek".into(),
            models: vec!["deepseek-chat".into(), "deepseek-reasoner".into()],
            ..EditableProvider::default()
        });

        // Changing endpoint URL immediately clears previously selected models.
        let _ = app.update(Message::SettingsProviderField(
            0,
            ProviderField::Url,
            "http://192.168.99.122:8082/v1".into(),
        ));
        assert!(app.state.settings_draft.providers[0].models.is_empty());

        // Discovery retains only models actually returned by the endpoint.
        app.state.settings_draft.providers[0].models =
            vec!["old-removed-model".into(), "deepseek-v4.1-flash-1214".into()];
        app.state.settings_draft.providers[0].model_discovery = ModelDiscovery::Loading(7);
        let _ = app.update(Message::SettingsModelsDiscovered(
            0,
            7,
            Ok(vec!["deepseek-v4.1-flash-1214".into()]),
        ));
        assert_eq!(
            app.state.settings_draft.providers[0].models,
            vec!["deepseek-v4.1-flash-1214"]
        );

        // Resetting URL back to official default also clears selected models.
        let _ = app.update(Message::SettingsResetVendorUrl(0));
        assert!(app.state.settings_draft.providers[0].models.is_empty());
    }
}

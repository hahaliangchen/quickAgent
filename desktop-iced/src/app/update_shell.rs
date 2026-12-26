//! Shell, bootstrap, polling tick, window/panel resize, sidebar, modals, confirm, shortcuts, and lightbox handlers.

use crate::QuickAgentApp;
use crate::{widgets};
use crate::kernel::*;
use crate::state::*;
use crate::theme::{DEFAULT_RIGHT_PANEL_WIDTH, DEFAULT_SIDEBAR_WIDTH, PaperTone};
use crate::workspace_columns::*;
use iced::{Task, clipboard, window};
use serde_json::json;
use std::path::Path;
use std::time::Duration;

impl QuickAgentApp {
    pub(super) fn update_shell(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::KernelConnected(Ok(client)) => {
                self.state.client = Some(client.clone());
                self.state.connect_error = None;
                self.state.boot_state = KernelBootState::LoadingSidebar;
                let projects = client.clone();
                let tasks = client.clone();
                let sidebar = Task::perform(
                    load_sidebar(move || projects.list_projects(), move || tasks.list_tasks(super::SIDEBAR_TASK_LIMIT)),
                    Message::StartupSidebar,
                );
                let info = startup_load(client.clone(), KernelClient::get_server_info, |r| Message::StartupInfo(r.ok()));
                let settings = startup_load(client.clone(), KernelClient::get_settings, |r| Message::StartupSettings(r.ok()));
                let commands = startup_load(client.clone(), KernelClient::list_slash_commands, |r| Message::StartupCommands(r.unwrap_or_default()));
                let plugins = startup_load(client, KernelClient::get_plugins_inventory, |r| Message::StartupPlugins(r.ok()));
                let git = self.update(Message::LoadGit);
                let memory = self.update(Message::RefreshMemoryDiagnostics);
                let mut batch = vec![sidebar, info, settings, commands, plugins, git, memory];
                if self.persist_ui_prefs && self.state.app_update.auto_check {
                    batch.push(Task::perform(
                        tokio::time::sleep(Duration::from_secs(3)),
                        |_| Message::CheckForUpdates { silent: true },
                    ));
                }
                if self.state.loading_task
                    && let Some(tid) = self.state.active_task_id.clone()
                {
                    batch.push(self.update(Message::SelectTask(tid)));
                }
                Task::batch(batch)
            }
            Message::KernelConnected(Err(err)) => {
                self.state.connect_error = Some(err.clone());
                self.state.boot_state = KernelBootState::Failed(err.clone());
                self.state.loading_task = false;
                if std::env::var_os("QUICKAGENT_SHOT_OUT").is_some() {
                    return self.update(Message::ApplyStartupPreset);
                }
                self.notify_toast(format!("内核连接失败：{err}"), true)
            }
            Message::RetryConnectKernel => {
                self.state.connect_error = None;
                if let Some(client) = self.state.client.clone() {
                    self.state.boot_state = KernelBootState::LoadingSidebar;
                    let projects = client.clone();
                    let tasks = client.clone();
                    return Task::perform(
                        load_sidebar(
                            move || projects.list_projects(),
                            move || tasks.list_tasks(super::SIDEBAR_TASK_LIMIT),
                        ),
                        Message::StartupSidebar,
                    );
                }
                self.state.boot_state = KernelBootState::Connecting;
                QuickAgentApp::connect_kernel(kernel_url_override())
            }
            Message::StartupSidebar(result) => {
                match result {
                    Ok((projects, tasks)) => {
                        self.state.projects = projects;
                        self.state.tasks = tasks;
                        self.state.boot_state = KernelBootState::Ready;
                    }
                    Err(err) => {
                        if self.state.tasks.is_empty() && self.state.projects.is_empty() {
                            self.state.boot_state =
                                KernelBootState::Failed(format!("加载会话列表失败：{err}"));
                        } else {
                            self.state.boot_state = KernelBootState::Ready;
                        }
                    }
                }
                self.update(Message::ApplyStartupPreset)
            }
            Message::StartupInfo(info) => {
                self.state.server_info = info;
                Task::none()
            }
            Message::StartupSettings(settings) => {
                if self.state.settings_summary.is_none() {
                    self.state.settings_summary = settings;
                }
                Task::none()
            }
            Message::SettingsSummaryRefreshed(Some(settings)) => {
                self.state.settings_summary = Some(settings);
                Task::none()
            }
            Message::SettingsSummaryRefreshed(None) => Task::none(),
            Message::StartupCommands(commands) => {
                self.state.slash_commands = commands;
                Task::none()
            }
            Message::StartupPlugins(Some(inv)) => {
                self.state.studio_catalog = build_studio_catalog(&inv.packages);
                self.state.plugins_inventory = Some(inv);
                Task::none()
            }
            Message::StartupPlugins(None) => Task::none(),
            Message::ApplyStartupPreset => {
                let mut tasks = Vec::new();
                let preset = self.headless_preset.take().or_else(|| std::env::var("QUICKAGENT_SHOT_STATE").ok());
                self.apply_bootstrap_shot_preset(preset.as_deref(), &mut tasks);
                if std::env::var_os("QUICKAGENT_SHOT_OUT").is_some() {
                    tasks.push(Task::perform(tokio::time::sleep(Duration::from_millis(900)), |_| Message::TriggerDebugShot));
                }
                Task::batch(tasks)
            }
            Message::RefreshTick => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.refresh_tick_count = self.state.refresh_tick_count.wrapping_add(1);
                let tick = self.state.refresh_tick_count;
                let focused = !self.state.graphics.paused;
                let mut batch = Vec::new();
                let any_running = self.state.any_task_running()
                    || self.state.is_active_running()
                    || self.state.code_chat_is_running();
                let should_poll_studio = |dock_active: bool, prefix: &str, allow_idle_hb: bool| {
                    if dock_active {
                        return true;
                    }
                    if !focused {
                        return false;
                    }
                    if any_running && self.state.has_recent_tool_prefix(prefix) {
                        return true;
                    }
                    allow_idle_hb && tick.is_multiple_of(10)
                };
                let poll_db = !self.state.db.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Database, "db__", true);
                let poll_word = !self.state.word_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Word, "word__", false);
                let poll_excel = !self.state.excel_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Excel, "excel__", false);
                let poll_pdf = !self.state.pdf_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Pdf, "pdf__", false);
                let poll_ppt = !self.state.ppt_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Ppt, "ppt__", false);
                let poll_design = !self.state.design_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Design, "design__", true);
                let poll_medical = !self.state.medical_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Medical, "medical__", false);
                let poll_studio3d = !self.state.studio3d.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::Studio3D, "studio3d__", true);
                let poll_soulsmod = !self.state.soulsmod_studio.action_polling
                    && should_poll_studio(self.state.active_dock == ActiveDock::SoulsMod, "soulsmod__", false);
                if poll_db {
                    self.state.db.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.db.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.db_studio_actions(after).map_err(|e|e.to_string())).await.unwrap_or_else(|e|Err(e.to_string()))
                    }, |result| Message::Db(DbMessage::ActionPoll(result))));
                }
                if poll_word {
                    self.state.word_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.word_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("word", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Word(WordMessage::ActionPoll(result))));
                }
                if poll_excel {
                    self.state.excel_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.excel_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("excel", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Excel(ExcelMessage::ActionPoll(result))));
                }
                if poll_pdf {
                    self.state.pdf_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.pdf_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("pdf", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Pdf(PdfMessage::ActionPoll(result))));
                }
                if poll_ppt {
                    self.state.ppt_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.ppt_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("ppt", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Ppt(PptMessage::ActionPoll(result))));
                }
                if poll_design {
                    self.state.design_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.design_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("design", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Design(DesignMessage::ActionPoll(result))));
                }
                if poll_medical {
                    self.state.medical_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.medical_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("medical", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Medical(MedicalMessage::ActionPoll(result))));
                }
                if poll_studio3d {
                    self.state.studio3d.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.studio3d.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.plugin_studio_actions("studio3d", after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::Studio3D(Studio3DMessage::ActionPoll(result))));
                }
                if poll_soulsmod {
                    self.state.soulsmod_studio.action_polling = true;
                    let action_client = client.clone();
                    let after = self.state.soulsmod_studio.action_seq;
                    batch.push(Task::perform(async move {
                        tokio::task::spawn_blocking(move || action_client.soulsmod_poll_actions(after).map_err(|e| e.to_string())).await.unwrap_or_else(|e| Err(e.to_string()))
                    }, |result| Message::SoulsMod(SoulsModMessage::ActionPoll(result))));
                }
                if !self.state.main_chat_polling
                    && let Some(tid) = self.state.active_task_id.clone()
                {
                    let has_pending_receipt = self
                        .state
                        .visible_pending(PermissionTarget::Main)
                        .any(|p| p.receipt.is_some());
                    let sse_active = self.state.is_active_running() && !self.state.loading_task;
                    let due_fallback_poll =
                        has_pending_receipt || (sse_active && tick.is_multiple_of(4));
                    if due_fallback_poll {
                        self.state.main_chat_polling = true;
                        batch.push(self.poll_main_chat(tid));
                    }
                }
                if self.state.can_observe_active_task()
                    && !self.state.observer.loading
                    && tick.is_multiple_of(4)
                    && (self.state.is_active_running()
                        || self.state.observer_is_running()
                        || self.state.observer_enabled_for_active())
                {
                    batch.push(self.load_observer_state());
                }
                if self.state.observer_enabled_for_active()
                    && (self.state.observer_is_running()
                        || (self.state.right_open
                            && self.state.inspector_tab == InspectorTab::Observer))
                {
                    if let Some(obs_tid) = self
                        .state
                        .observer
                        .state
                        .as_ref()
                        .and_then(|s| s.link.observer_task_id.clone())
                    {
                        let c = client.clone();
                        batch.push(Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let events = c.get_task_events(&obs_tid).unwrap_or_default();
                                    (obs_tid, events)
                                })
                                .await
                                .unwrap_or_default()
                            },
                            |(observer_task_id, events)| Message::ObserverEventsLoaded {
                                observer_task_id,
                                events,
                            },
                        ));
                    }
                }
                if self.state.code_chat.open {
                    if let Some(tid) = self.state.code_chat.task_id.clone() {
                        if self.state.code_chat_is_running() || self.state.visible_pending(PermissionTarget::CodeChat).any(|p| p.receipt.is_some()) {
                            batch.push(self.poll_code_chat(tid));
                        }
                    }
                }
                if self.state.blueprint.agent.open {
                    if let Some(tid) = self.state.blueprint.agent.task_id.clone() {
                        if self.state.blueprint.agent.running || self.state.blueprint.agent.sending {
                            let c = client.clone();
                            batch.push(Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        let running = c
                                            .get_task(&tid)
                                            .ok()
                                            .map(|t| {
                                                matches!(
                                                    t.status.as_str(),
                                                    "running" | "queued" | "in_progress"
                                                )
                                            })
                                            .unwrap_or(false);
                                        let events = c.get_task_events(&tid).unwrap_or_default();
                                        (tid, events, running)
                                    })
                                    .await
                                    .unwrap_or_else(|_| (String::new(), Vec::new(), false))
                                },
                                |(task_id, events, running)| Message::BlueprintAgentEventsLoaded {
                                    task_id,
                                    events,
                                    running,
                                },
                            ));
                        }
                    }
                }
                if self.state.active_dock == ActiveDock::Ssh {
                    let c = client.clone();
                    let active_ai = self.state.ssh.active_ai_tab_info().cloned();
                    batch.push(Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let servers = c.list_ssh_servers().unwrap_or_default();
                                let streams = c.list_ssh_ai_streams().unwrap_or_default();
                                (servers, streams)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(s, a)| Message::SshLoaded(s, a),
                    ));
                    if let Some((_, tid, sid)) = active_ai {
                        let c2 = client.clone();
                        batch.push(Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let raw = c2
                                        .get_ssh_ai_stream_raw_tail(&tid, &sid)
                                        .ok()
                                        .flatten();
                                    (tid, sid, raw)
                                })
                                .await
                                .unwrap_or_default()
                            },
                            |(tid, sid, raw)| Message::SshAiStreamRawLoaded(tid, sid, raw),
                        ));
                    }
                }
                let ctx_client = client.clone();
                batch.push(Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            ctx_client.list_studio_contexts().unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::StudioContextsLoaded,
                ));
                batch.push(Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.list_tasks(super::SIDEBAR_TASK_LIMIT).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::TasksRefreshed,
                ));
                Task::batch(batch)
            }
            Message::TasksRefreshed(mut tasks) => {
                let was_running = self.state.is_active_running();
                let was_code_running = self.state.code_chat_is_running();
                let prev_tasks = self.state.tasks.clone();
                if !tasks.is_empty() {
                    for task in &mut tasks {
                        self.state.retain_newer_generation(task);
                    }
                    for id in [&self.state.active_task_id, &self.state.code_chat.task_id].into_iter().flatten() {
                        if !tasks.iter().any(|task| &task.task_id == id)
                            && let Some(task) = self.state.tasks.iter().find(|task| &task.task_id == id)
                        {
                            tasks.push(task.clone());
                        }
                    }
                    self.state.tasks = tasks;
                }
                let now_running = self.state.is_active_running();
                let now_code_running = self.state.code_chat_is_running();
                for (title, body) in collect_task_notifications(&prev_tasks, &self.state.tasks) {
                    send_desktop_notification(title, &body);
                }
                let mut follow_up = vec![
                    self.dispatch_queued(PermissionTarget::Main, 0, false),
                    self.dispatch_queued(PermissionTarget::CodeChat, 0, false),
                ];
                if was_running && !now_running {
                    // Trigger one final event poll so the terminal reply / `turn/end`
                    // is never lost when `TasksRefreshed` arrives before `TaskPolled`.
                    if let Some(tid) = self.state.active_task_id.clone() {
                        follow_up.push(self.poll_main_chat(tid));
                        if self.state.can_observe_active_task() {
                            follow_up.push(self.load_observer_state());
                        }
                    }
                }
                if was_code_running && !now_code_running
                    && self.state.code_chat.open
                    && let Some(tid) = self.state.code_chat.task_id.clone()
                {
                    follow_up.push(self.poll_code_chat(tid));
                }
                self.state.boot_state = KernelBootState::Ready;
                Task::batch(follow_up)
            }
            Message::ProjectsRefreshed(projects) => {
                self.state.projects = projects;
                Task::none()
            }

            // Display & Theme
            Message::WindowRescaled(scale) => {
                if (self.state.scale_factor - scale).abs() > 0.02 {
                    self.state.scale_factor = scale;
                    self.state.snow.clear_cache(self.state.tone.is_dark());
                    self.text_cache.sync_display(self.state.tone, scale);
                }
                Task::none()
            }
            Message::WindowResized(w, h) => {
                self.state.image_menu = None;
                self.state.window_width = w.max(1.0);
                self.state.window_height = h.max(480.0);
                Task::none()
            }
            Message::WindowMonitorDetected(Some(monitor)) => {
                // Clamp initial window size cleanly inside the current monitor's logical
                // work area (leaving space for taskbar/dock/titlebar on high-DPI laptops).
                let max_w = (monitor.width - 36.0).min(monitor.width * 0.94).max(760.0);
                let max_h = (monitor.height - 76.0).min(monitor.height * 0.90).max(540.0);
                let cur_w = self.state.window_width.max(1.0);
                let cur_h = self.state.window_height.max(1.0);
                if cur_w > max_w || cur_h > max_h {
                    let target_w = cur_w.min(max_w);
                    let target_h = cur_h.min(max_h);
                    self.state.window_width = target_w;
                    self.state.window_height = target_h;
                    let pos_x = ((monitor.width - target_w) * 0.5).max(0.0);
                    let pos_y = ((monitor.height - target_h - 32.0) * 0.5).max(0.0);
                    return iced::window::oldest().then(move |opt_id| {
                        let Some(id) = opt_id else {
                            return Task::none();
                        };
                        Task::batch([
                            iced::window::resize(id, iced::Size::new(target_w, target_h)),
                            iced::window::move_to(id, iced::Point::new(pos_x, pos_y)),
                        ])
                    });
                }
                Task::none()
            }
            Message::WindowMonitorDetected(None) => Task::none(),
            Message::HoverResizer(side) => {
                self.state.hovered_resizer = side;
                Task::none()
            }
            Message::StartResize(side) => {
                self.state.resizing_side = Some(side);
                Task::none()
            }
            Message::ResizeDragMove(cursor_x) => {
                if let Some(side) = self.state.resizing_side {
                    let win_w = self.state.window_width.max(760.0);
                    let dock_w = DOCK_WIDTH;
                    let columns = self.state.workspace_columns();
                    let code_chat_w = if columns.right > 0.0 && self.state.active_dock != ActiveDock::Home {
                        columns.right + SPLITTER_WIDTH
                    } else { 0.0 };
                    let home_right_w = if columns.right > 0.0 && self.state.active_dock == ActiveDock::Home {
                        columns.right + SPLITTER_WIDTH
                    } else { 0.0 };
                    let home_left_w = if self.state.active_dock != ActiveDock::Home {
                        0.0
                    } else if self.state.sidebar_collapsed && !self.state.editor_overview {
                        columns.left
                    } else {
                        columns.left + SPLITTER_WIDTH
                    };
                    let ratio_between = |x_start: f32, x_end: f32| -> f32 {
                        let span = (x_end - x_start).max(200.0);
                        ((cursor_x - x_start) / span).clamp(0.22, 0.78)
                    };

                    match side {
                        ResizeSide::Left => {
                            self.state.prefer_left_panel = true;
                            self.state.sidebar_width = (cursor_x - DOCK_WIDTH - SPLITTER_WIDTH / 2.0)
                                .max(MIN_SIDEBAR_WIDTH);
                            self.state.sidebar_width = self.state.workspace_columns().left.max(MIN_SIDEBAR_WIDTH);
                        }
                        ResizeSide::Right => {
                            self.state.prefer_left_panel = false;
                            let min_width = if self.state.active_dock == ActiveDock::Home {
                                MIN_INSPECTOR_WIDTH
                            } else {
                                MIN_COMPANION_WIDTH
                            };
                            self.state.right_panel_width = (self.state.window_width - cursor_x - SPLITTER_WIDTH / 2.0)
                                .max(min_width);
                            self.state.right_panel_width = self.state.workspace_columns().right.max(min_width);
                        }
                        ResizeSide::FlowRight => {
                            let x_right = win_w - home_right_w;
                            let max_w = (x_right - dock_w - home_left_w - 280.0).clamp(220.0, 560.0);
                            self.state.splits.flow_right_width = (x_right - cursor_x).clamp(220.0, max_w);
                        }
                        ResizeSide::BlueprintLeft => {
                            let right_used = self.state.splits.blueprint_right_width + 10.0;
                            let max_w = (win_w - dock_w - right_used - 280.0).clamp(180.0, 440.0);
                            self.state.splits.blueprint_left_width = (cursor_x - dock_w).clamp(180.0, max_w);
                        }
                        ResizeSide::BlueprintRight => {
                            let left_used = self.state.splits.blueprint_left_width + 10.0;
                            let max_w = (win_w - dock_w - left_used - 280.0).clamp(240.0, 620.0);
                            self.state.splits.blueprint_right_width = (win_w - cursor_x).clamp(240.0, max_w);
                        }
                        ResizeSide::BlueprintModulesOutline => {
                            let left_used = self.state.splits.blueprint_left_width + 10.0;
                            let x_right = win_w - 18.0;
                            let max_w = (x_right - dock_w - left_used - 280.0).clamp(200.0, 560.0);
                            self.state.splits.blueprint_modules_outline_width =
                                (x_right - cursor_x).clamp(200.0, max_w);
                        }
                        ResizeSide::SkillLeft => {
                            let max_w = (win_w - dock_w - 360.0).clamp(180.0, 480.0);
                            self.state.splits.skill_left_width = (cursor_x - dock_w).clamp(180.0, max_w);
                        }
                        ResizeSide::GitLeft => {
                            let max_w = (win_w - dock_w - code_chat_w - 400.0).clamp(170.0, 460.0);
                            self.state.splits.git_left_width = (cursor_x - dock_w).clamp(170.0, max_w);
                        }
                        ResizeSide::GitInnerSplit => {
                            let x_start = dock_w + self.state.splits.git_left_width + 10.0 + 18.0;
                            let x_end = win_w - code_chat_w - 18.0;
                            self.state.splits.git_inner_ratio = ratio_between(x_start, x_end);
                        }
                        ResizeSide::GitBranchesSplit => {
                            let x_start = dock_w + self.state.splits.git_left_width + 10.0 + 18.0;
                            let x_end = win_w - code_chat_w - 18.0;
                            self.state.splits.git_branches_ratio = ratio_between(x_start, x_end);
                        }
                        ResizeSide::SshLeft => {
                            let max_w = (win_w - dock_w - code_chat_w - 380.0).clamp(190.0, 460.0);
                            self.state.splits.ssh_left_width = (cursor_x - dock_w).clamp(190.0, max_w);
                        }
                        ResizeSide::SshSftpSplit => {
                            let x_start = dock_w + self.state.splits.ssh_left_width + 10.0 + 18.0;
                            let x_end = win_w - code_chat_w - 18.0;
                            self.state.splits.ssh_sftp_ratio = ratio_between(x_start, x_end);
                        }
                        ResizeSide::DailyRight => {
                            let x_right = win_w - code_chat_w - 22.0;
                            let max_w = (x_right - dock_w - 380.0).clamp(240.0, 520.0);
                            self.state.splits.daily_right_width = (x_right - cursor_x).clamp(240.0, max_w);
                        }
                        ResizeSide::DailyGuideSplit => {
                            let x_start = dock_w + 22.0;
                            let x_end = win_w - code_chat_w - 22.0;
                            self.state.splits.daily_guide_ratio = ratio_between(x_start, x_end);
                        }
                        ResizeSide::PluginsSplit => {
                            let x_start = dock_w + 22.0;
                            let x_end = win_w - code_chat_w - 22.0;
                            self.state.splits.plugins_split_ratio = ratio_between(x_start, x_end);
                        }
                    }
                }
                Task::none()
            }
            Message::EndResize => {
                if self.state.resizing_side.take().is_some() {
                    self.persist_prefs();
                }
                Task::none()
            }
            Message::ResetPanelWidth(side) => {
                let d = PanelSplits::default();
                match side {
                    ResizeSide::Left => self.state.sidebar_width = DEFAULT_SIDEBAR_WIDTH,
                    ResizeSide::Right => self.state.right_panel_width = DEFAULT_RIGHT_PANEL_WIDTH,
                    ResizeSide::FlowRight => self.state.splits.flow_right_width = d.flow_right_width,
                    ResizeSide::BlueprintLeft => self.state.splits.blueprint_left_width = d.blueprint_left_width,
                    ResizeSide::BlueprintRight => self.state.splits.blueprint_right_width = d.blueprint_right_width,
                    ResizeSide::BlueprintModulesOutline => self.state.splits.blueprint_modules_outline_width = d.blueprint_modules_outline_width,
                    ResizeSide::SkillLeft => self.state.splits.skill_left_width = d.skill_left_width,
                    ResizeSide::GitLeft => self.state.splits.git_left_width = d.git_left_width,
                    ResizeSide::GitInnerSplit => self.state.splits.git_inner_ratio = d.git_inner_ratio,
                    ResizeSide::GitBranchesSplit => self.state.splits.git_branches_ratio = d.git_branches_ratio,
                    ResizeSide::SshLeft => self.state.splits.ssh_left_width = d.ssh_left_width,
                    ResizeSide::SshSftpSplit => self.state.splits.ssh_sftp_ratio = d.ssh_sftp_ratio,
                    ResizeSide::DailyRight => self.state.splits.daily_right_width = d.daily_right_width,
                    ResizeSide::DailyGuideSplit => self.state.splits.daily_guide_ratio = d.daily_guide_ratio,
                    ResizeSide::PluginsSplit => self.state.splits.plugins_split_ratio = d.plugins_split_ratio,
                }
                self.persist_prefs();
                Task::none()
            }
            Message::ToggleTheme => {
                if self.state.tone.is_dark() {
                    self.state.tone = self.state.last_light_tone;
                } else {
                    self.state.last_light_tone = self.state.tone;
                    self.state.tone = PaperTone::FlatInk;
                }
                self.state.snow.clear_cache(self.state.tone.is_dark());
                self.text_cache
                    .sync_display(self.state.tone, self.state.scale_factor);
                self.persist_prefs();
                Task::none()
            }
            Message::ToggleWindowPin => {
                self.state.window_pinned = !self.state.window_pinned;
                let level = if self.state.window_pinned {
                    window::Level::AlwaysOnTop
                } else {
                    window::Level::Normal
                };
                let pin_task = window::oldest().and_then(move |id| window::set_level(id, level));
                let toast = self.notify_toast(
                    if self.state.window_pinned {
                        "窗口已置顶（保持在最前）"
                    } else {
                        "已取消窗口置顶"
                    },
                    false,
                );
                Task::batch([pin_task, toast])
            }
            Message::SetTone(tone) => {
                if !tone.is_dark() {
                    self.state.last_light_tone = tone;
                }
                self.state.tone = tone;
                self.state.snow.clear_cache(self.state.tone.is_dark());
                self.text_cache.sync_display(tone, self.state.scale_factor);
                self.persist_prefs();
                Task::none()
            }
            Message::FirstFrame => {
                if self.state.graphics.first_frame || !self.persist_ui_prefs {
                    return Task::none();
                }
                self.state.graphics.first_frame = true;
                crate::gpu_guard::first_frame(&desktop_data_dir());
                iced_runtime::system::information().map(|info| {
                    Message::RendererDetected(info.graphics_backend, info.graphics_adapter)
                })
            }
            Message::RendererDetected(backend, adapter) => {
                let g = &mut self.state.graphics;
                g.backend = backend;
                g.adapter = adapter;
                if self.persist_ui_prefs {
                    crate::gpu_guard::detected(&desktop_data_dir(), g);
                }
                Task::none()
            }
            Message::SetRenderer(mode) => {
                if self.state.graphics.external {
                    return Task::none();
                }
                if !self.persist_ui_prefs {
                    self.state.graphics.mode = mode;
                    self.state.graphics.restart = true;
                    return Task::none();
                }
                match self.state.graphics.set_mode(&desktop_data_dir(), mode) {
                    Ok(()) => Task::none(),
                    Err(e) => self.notify_toast(format!("无法保存渲染设置：{e}"), true),
                }
            }
            Message::WindowFocus(focused) => {
                if !focused {
                    self.state.image_menu = None;
                }
                self.state.graphics.paused = !focused;
                if focused {
                    self.update(Message::RefreshStudioContexts)
                } else {
                    Task::none()
                }
            }
            Message::ToggleSnowEffect => {
                use crate::weather::{Action, Scene};
                let mode = if self.state.snow.enabled { Scene::Off } else { Scene::Snow };
                self.update_weather(Action::SetScene(mode))
            }
            Message::SnowTick => {
                if !self.state.graphics.paused && !self.state.graphics.software() {
                    let w = &mut self.state.weather;
                    let raining = w.effect() == crate::weather::Scene::Rain;
                    w.ui.glass.tick(raining);
                    if raining {
                        w.ui.phase = (w.ui.phase + 0.025) % 1.0;
                    }
                }
                if self.state.snow.enabled && !self.state.graphics.paused {
                    let has_content = !self.state.draft.trim().is_empty()
                        || !self.state.composer_attachments.is_empty();
                    let period = crate::views::snow_effect::frame_period(self.state.graphics.software());
                    self.state.snow.tick(period.as_secs_f32(), has_content, self.state.tone.is_dark());
                }
                Task::none()
            }
            Message::ToggleSidebarCollapsed => {
                self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
                self.persist_prefs();
                Task::none()
            }
            Message::ToggleSidebarSearch => {
                self.state.sidebar_search_open = !self.state.sidebar_search_open;
                if !self.state.sidebar_search_open {
                    self.state.sidebar_search.clear();
                    self.state.search_snippets.clear();
                }
                Task::none()
            }
            Message::SetSidebarMode(mode) => {
                if self.state.sidebar_mode == mode {
                    return Task::none();
                }
                self.start_new_main_session(mode)
            }
            Message::HoverSidebarRow(target) => {
                self.state.hovered_sidebar_row = target;
                Task::none()
            }
            Message::ToggleRowMenu(target) => {
                self.state.open_row_menu = target;
                Task::none()
            }
            Message::RevealProject(path) => {
                self.state.open_row_menu = None;
                if let Err(error) = reveal_project(&path) {
                    return self.notify_toast(format!("无法定位项目：{error}"), true);
                }
                Task::none()
            }
            Message::OpenRenameDialog(target, current) => {
                let title = match target {
                    RenameTarget::Session(_) => "重命名会话",
                    RenameTarget::Project(_) => "重命名项目",
                }
                .to_string();
                self.state.open_row_menu = None;
                self.state.rename_dialog = Some(RenameDialogState {
                    target,
                    title,
                    draft: current,
                });
                Task::none()
            }
            Message::RenameDraftChanged(v) => {
                if let Some(d) = self.state.rename_dialog.as_mut() {
                    d.draft = v;
                }
                Task::none()
            }
            Message::CloseRenameDialog => {
                self.state.rename_dialog = None;
                Task::none()
            }
            Message::SubmitRenameDialog => {
                let Some(dlg) = self.state.rename_dialog.take() else {
                    return Task::none();
                };
                let new_title = dlg.draft.trim().to_string();
                if new_title.is_empty() {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || match dlg.target {
                            RenameTarget::Session(tid) => client
                                .update_session(&tid, json!({ "title": new_title }))
                                .map(|_| "已重命名会话".into())
                                .map_err(|e| format!("{e:#}")),
                            RenameTarget::Project(path) => client
                                .rename_project(&path, &new_title)
                                .map(|_| "已重命名项目".into())
                                .map_err(|e| format!("{e:#}")),
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::RenameDone,
                )
            }
            Message::RenameDone(res) => match res {
                Ok(msg) => {
                    let t1 = self.notify_toast(msg, false);
                    let t2 = self.update(Message::RefreshTick);
                    Task::batch([t1, t2])
                }
                Err(e) => self.notify_toast(format!("重命名失败：{e}"), true),
            },
            Message::TriggerDebugShot => window::oldest()
                .and_then(window::screenshot)
                .map(Message::DebugShotCaptured),
            Message::DebugShotCaptured(shot) => {
                if let Ok(out_path) = std::env::var("QUICKAGENT_SHOT_OUT") {
                    if let Some(parent) = Path::new(&out_path).parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if let Ok(file) = std::fs::File::create(&out_path) {
                        let mut enc = png::Encoder::new(file, shot.size.width, shot.size.height);
                        enc.set_color(png::ColorType::Rgba);
                        enc.set_depth(png::BitDepth::Eight);
                        if let Ok(mut writer) = enc.write_header() {
                            let _ = writer.write_image_data(&shot.rgba);
                        }
                    }
                    self.state.client = None;
                    std::process::exit(0);
                }
                Task::none()
            }
            Message::CycleArtIntensity => {
                self.state.art_intensity = self.state.art_intensity.next();
                Task::none()
            }
            Message::CycleStampLayout => {
                self.state.stamp_layout = self.state.stamp_layout.next();
                Task::none()
            }
            Message::ToggleVeinedLogo => {
                self.state.veined_logo = !self.state.veined_logo;
                Task::none()
            }

            // Navigation
            Message::SelectOfficeDockSmart => {
                // Returning from outside Office Studio -> jump straight back into the running /
                // last-used app (e.g. NES game or Word doc) instead of dropping at the 9-app hub.
                if !self.state.active_dock.is_office_family() {
                    if let Some(sub) = self
                        .state
                        .last_office_dock
                        .filter(|d| d.is_office_studio_app())
                    {
                        return self.update(Message::SelectDock(sub));
                    }
                    if let Some((dock, ..)) = self.state.running_office_apps().into_iter().next() {
                        return self.update(Message::SelectDock(dock));
                    }
                }
                // Already inside a concrete Studio app (or Studio Start screen) -> show the 9-app
                // Hub so the user can see running apps and switch freely without losing state.
                self.update(Message::SelectDock(ActiveDock::Office))
            }
            Message::SelectDock(dock) => {
                self.state.active_dock = dock;
                if dock == ActiveDock::Home {
                    self.state.editor_overview = false;
                }
                if dock == ActiveDock::Office {
                    self.state.studio_home_slot = None;
                    self.state.pending_delete_office_path = None;
                }
                self.state.active_modal = None;
                self.state.open_row_menu = None;
                match dock {
                    ActiveDock::Workbench => {
                        if self.state.workbench_mode == WorkbenchMode::Flows {
                            self.update(Message::SkillWbLoadDrafts)
                        } else if self.state.blueprint.kg.is_none() {
                            self.update(Message::LoadBlueprint)
                        } else {
                            Task::none()
                        }
                    }
                    ActiveDock::Git if self.state.git.workspace != self.state.active_workspace() || self.state.git.snapshot.is_none() => {
                        self.update(Message::LoadGit)
                    }
                    ActiveDock::Ssh if self.state.ssh.servers.is_empty() => {
                        self.update(Message::LoadSsh)
                    }
                    ActiveDock::Office => self.update(Message::LoadOfficeRecents),
                    ActiveDock::Plugins => self.update(Message::LoadPluginsInventory),
                    ActiveDock::Database if self.state.db.connections.is_empty() => self.update(Message::Db(DbMessage::Connections)),
                    ActiveDock::Database => Task::none(),
                    ActiveDock::Markdown => self.update(Message::Markdown(MarkdownMessage::RefreshFiles)),
                    ActiveDock::Word => self.update(Message::Word(WordMessage::RefreshFiles)),
                    ActiveDock::Excel => self.update(Message::Excel(ExcelMessage::RefreshFiles)),
                    ActiveDock::Pdf => self.update(Message::Pdf(PdfMessage::RefreshFiles)),
                    ActiveDock::Ppt => self.update(Message::Ppt(PptMessage::RefreshFiles)),
                    ActiveDock::Design => self.update(Message::Design(DesignMessage::RefreshFiles)),
                    ActiveDock::Medical => self.update(Message::Medical(MedicalMessage::RefreshState)),
                    ActiveDock::Nes => self.update(Message::Nes(NesMessage::RefreshState)),
                    ActiveDock::SoulsMod => self.update(Message::SoulsMod(SoulsModMessage::RefreshState)),
                    ActiveDock::Studio3D => self.update(Message::Studio3D(Studio3DMessage::RefreshOffscreen)),
                    _ => Task::none(),
                }
            }
            Message::SelectChatSubView(sv) => {
                self.state.chat_sub_view = sv;
                if sv == ChatSubView::Flow {
                    let load_frames = self.update(Message::LoadTaskFrames);
                    if self.state.chat_has_more_history
                        && !self.state.loading_earlier_chat
                        && let (Some(client), Some(task_id)) = (
                            self.state.client.clone(),
                            self.state.active_task_id.clone(),
                        )
                    {
                        self.state.loading_earlier_chat = true;
                        let load_all = Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let events =
                                        client.get_task_events_after(&task_id, None).unwrap_or_default();
                                    (task_id, events)
                                })
                                .await
                                .unwrap_or_default()
                            },
                            |(task_id, page)| Message::TaskEventsPageLoaded { task_id, page },
                        );
                        return Task::batch([load_frames, load_all]);
                    }
                    return load_frames;
                }
                Task::none()
            }
            Message::ToggleRightPanel => {
                self.state.right_open = !self.state.right_open;
                if !self.state.right_open {
                    self.state.observer.open = false;
                }
                self.persist_prefs();
                self.ensure_preview_catalog()
            }
            Message::SelectInspectorTab(tab) => {
                self.state.inspector_tab = tab;
                match tab {
                    InspectorTab::Preview => self.ensure_preview_catalog(),
                    InspectorTab::Observer => self.load_observer_state(),
                }
            }
            Message::ObserverOpenTab => {
                self.state.right_open = true;
                self.state.inspector_tab = InspectorTab::Observer;
                self.state.observer.open = true;
                self.load_observer_state()
            }
            Message::ObserverToggleSessionEnabled => {
                let Some(tid) = self.state.active_task_id.clone() else {
                    return Task::none();
                };
                let next = !self.state.observer_enabled_for_active();
                self.state
                    .observer
                    .enabled_sessions
                    .insert(tid.clone(), next);
                if let Some(st) = &mut self.state.observer.state {
                    st.config.enabled = next;
                }
                if next {
                    self.state.right_open = true;
                    self.state.inspector_tab = InspectorTab::Observer;
                    self.state.observer.open = true;
                } else {
                    self.state.observer.open = false;
                    self.state.observer.model_menu_open = false;
                    if self.state.inspector_tab == InspectorTab::Observer {
                        self.state.inspector_tab = InspectorTab::Preview;
                        self.state.right_open = false;
                    }
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .patch_observer_config(json!({ "enabled": next }))
                                .map(|_| {
                                    if next {
                                        "已为当前会话开启观察者".into()
                                    } else {
                                        "已关闭当前会话观察者".into()
                                    }
                                })
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::OpenSettingsTab(tab) => {
                self.state.model_menu_open = false;
                self.state.perm_menu_open = false;
                self.state.settings_tab = tab;
                self.update(Message::OpenModal(ModalKind::Settings))
            }
            Message::OpenModal(kind) => {
                self.state.active_modal = Some(kind);
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                match kind {
                    ModalKind::Settings => {
                        let c1 = client.clone();
                        let c2 = client.clone();
                        let c3 = client.clone();
                        let mut tasks = vec![
                            Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        c1.get_full_settings().map_err(|e| format!("{e:#}"))
                                    })
                                    .await
                                    .unwrap_or_else(|e| Err(format!("{e}")))
                                },
                                Message::FullSettingsLoaded,
                            ),
                            Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        c2.get_shell_status().map_err(|e| format!("{e:#}"))
                                    })
                                    .await
                                    .unwrap_or_else(|e| Err(format!("{e}")))
                                },
                                Message::ShellStatusLoaded,
                            ),
                            Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        c3.get_observer_config().map_err(|e| format!("{e:#}"))
                                    })
                                    .await
                                    .unwrap_or_else(|e| Err(format!("{e}")))
                                },
                                Message::ObserverConfigLoaded,
                            ),
                            self.update(Message::Import(ImportMessage::LoadSources)),
                        ];
                        if self.state.settings_tab == SettingsTab::Usage {
                            tasks.push(self.update(Message::RefreshUsageStats));
                        }
                        Task::batch(tasks)
                    }
                    ModalKind::History => self.update(Message::SearchHistorySubmit),
                    ModalKind::EventTree => self.state.active_task_id.clone().map_or_else(Task::none, |id| {
                        self.update_event_tree(TreeAction::Open(id))
                    }),
                    ModalKind::Weather | ModalKind::Workspace => Task::none(),
                    ModalKind::ShellSetup => self.update(Message::DetectShellNow),
                }
            }
            Message::CloseModal => {
                self.state.active_modal = None;
                self.state.settings_draft.special_picker_open = None;
                self.state.settings_draft.special_picker_filter.clear();
                Task::none()
            }
            Message::RequestConfirm(dlg) => {
                if matches!(&dlg.action, ConfirmAction::SwitchProject(_)) {
                    self.state.workspace_menu_open = false;
                }
                self.state.confirm_dialog = Some(dlg);
                Task::none()
            }
            Message::CancelConfirm => {
                self.state.confirm_dialog = None;
                Task::none()
            }
            Message::ExecuteConfirm => {
                let Some(dlg) = self.state.confirm_dialog.take() else {
                    return Task::none();
                };
                if let ConfirmAction::SwitchProject(change) = dlg.action {
                    return self.switch_project(change);
                }
                if let ConfirmAction::DiscardDirtyTab(idx) = dlg.action {
                    return self.force_close_preview_tab(idx);
                }
                if let ConfirmAction::DeleteWorkspaceEntry(rel) = dlg.action {
                    let ws = self.state.active_workspace();
                    return match delete_workspace_entry(&ws, &rel) {
                        Ok(()) => {
                            self.state.open_preview_tabs.retain(|t| {
                                t.path != rel && !t.path.starts_with(&format!("{rel}/"))
                            });
                            if self.state.active_preview_idx >= self.state.open_preview_tabs.len() {
                                self.state.active_preview_idx =
                                    self.state.open_preview_tabs.len().saturating_sub(1);
                            }
                            let t_refresh = self.update_editor(EditorMessage::RefreshTree);
                            let t_toast = self.notify_toast(format!("已删除 {rel}"), false);
                            Task::batch([t_refresh, t_toast])
                        }
                        Err(e) => self.notify_toast(format!("删除失败：{e:#}"), true),
                    };
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                match dlg.action {
                    ConfirmAction::SwitchProject(_) => unreachable!(),
                    ConfirmAction::DeleteSession(tid) => {
                        let reset = if self.state.active_task_id.as_deref() == Some(tid.as_str()) {
                            self.start_new_main_session(self.state.sidebar_mode)
                        } else {
                            Task::none()
                        };
                        let key = MainDraftKey::Session(tid.clone());
                        self.state.session_drafts.remove(&key);
                        self.state.session_inspectors.remove(&key);
                        let delete = Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let _ = client.delete_session(&tid);
                                    client.list_tasks(super::SIDEBAR_TASK_LIMIT).unwrap_or_default()
                                })
                                .await
                                .unwrap_or_default()
                            },
                            Message::TasksRefreshed,
                        );
                        Task::batch([reset, delete])
                    }
                    ConfirmAction::RemoveProject(path) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let _ = client.remove_project(&path);
                                client.list_projects().unwrap_or_default()
                            })
                            .await
                            .unwrap_or_default()
                        },
                        Message::ProjectsRefreshed,
                    ),
                    ConfirmAction::DeleteSshServer(id) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .delete_ssh_server(&id)
                                    .map(|_| "已删除 SSH 主机".into())
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::SshOpDone,
                    ),
                    ConfirmAction::DeleteSshSftp(server_id, remote_path) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .ssh_sftp_mutate(&server_id, "delete", &remote_path, None)
                                    .map(|_| format!("已删除远端路径：{remote_path}"))
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::SshOpDone,
                    ),
                    ConfirmAction::DeleteBlueprintGraph(gid) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .delete_blueprint_graph(&ws, &gid)
                                    .map(|_| "已删除蓝图画布".into())
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::BlueprintActionDone,
                    ),
                    ConfirmAction::DeleteBlueprintPlaybook(pid) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .delete_blueprint_playbook(&ws, &pid)
                                    .map(|_| "已删除 Playbook".into())
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::BlueprintActionDone,
                    ),
                    ConfirmAction::DeleteBlueprintEntity(eid) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .delete_blueprint_entity(&ws, &eid)
                                    .map(|_| format!("已删除蓝图实体 {eid}"))
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::BlueprintActionDone,
                    ),
                    ConfirmAction::DeleteBlueprintModule(ns) => {
                        if self.state.blueprint.selected_module_ns.as_deref() == Some(ns.as_str()) {
                            self.state.blueprint.selected_module_ns = None;
                            self.state.blueprint.module_ns.clear();
                            self.state.blueprint.module_code.clear();
                            self.state.blueprint.module_editor =
                                iced::widget::text_editor::Content::new();
                        }
                        Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    client
                                        .delete_blueprint_module(&ws, &ns)
                                        .map(|_| format!("已删除 JS 蓝图模块 {ns}"))
                                        .map_err(|e| format!("{e:#}"))
                                })
                                .await
                                .unwrap_or_else(|e| Err(format!("{e}")))
                            },
                            Message::BlueprintActionDone,
                        )
                    }
                    ConfirmAction::RemoveSkillPackage(id) => Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .remove_skill_package(&id)
                                    .map(|_| "已卸载技能包".into())
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::SkillOpDone,
                    ),
                    ConfirmAction::UndoTurnChanges(tid, turn) => Task::perform(
                        async move {
                            let requested_task = tid.clone();
                            let result = tokio::task::spawn_blocking(move || {
                                client
                                    .undo_turn_changes(&requested_task, turn)
                                    .map(|_| format!("已撤销第 {turn} 轮文件改动"))
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")));
                            (tid, result)
                        },
                        |(task_id, result)| Message::TranscriptMutationDone(task_id, result),
                    ),
                    ConfirmAction::RewindToTurn(tid, turn) => {
                        let target_tid = if !tid.is_empty() {
                            tid
                        } else if let Some(active) = self.state.active_task_id.clone() {
                            active
                        } else {
                            return Task::none();
                        };
                        // Prevent queued prompts from auto-dispatching while the running turn stops for rewind.
                        self.state
                            .prompt_queues
                            .retain(|(_, session), _| session != &target_tid);
                        let is_running = self
                            .state
                            .tasks
                            .iter()
                            .find(|t| t.task_id == target_tid)
                            .is_some_and(|t| {
                                matches!(
                                    t.status.as_str(),
                                    "running" | "queued" | "in_progress" | "cancelling"
                                )
                            });
                        let done_tid = target_tid.clone();
                        let rewind = Task::perform(
                            async move {
                                let res = tokio::task::spawn_blocking(move || {
                                    client
                                        .rewind_task(&target_tid, turn)
                                        .map_err(|e| format!("{e:#}"))
                                })
                                .await
                                .unwrap_or_else(|e| Err(format!("{e}")));
                                (done_tid, res)
                            },
                            |(tid, res)| Message::RewindDone(tid, res),
                        );
                        if is_running {
                            return Task::batch([
                                self.notify_toast("正在停止任务并回退…", false),
                                rewind,
                            ]);
                        }
                        rewind
                    }
                    ConfirmAction::DeleteWorkspaceEntry(_)
                    | ConfirmAction::DiscardDirtyTab(_) => unreachable!(),
                }
            }
            Message::DismissToast(id) => {
                self.state.toasts.retain(|t| t.id != id);
                Task::none()
            }
            Message::CopyCompactText(content, toast_msg) => self.update(
                Message::CopyToClipboard(content.to_string_lossy().into_owned(), toast_msg),
            ),
            Message::CopyToClipboard(content, toast_msg) => {
                widgets::record_internal_clipboard_copy(&content);
                let copy = clipboard::write::<Message>(content);
                let toast = self.notify_toast(toast_msg, false);
                Task::batch([copy, toast])
            }
            Message::OpenRuntimeLogsDir => {
                let logs_dir = crate::kernel::desktop_data_dir().join("workspace").join("logs");
                if let Err(err) = std::fs::create_dir_all(&logs_dir)
                    .map_err(|e| anyhow::anyhow!("创建日志目录失败: {e}"))
                    .and_then(|_| crate::kernel::open_path_in_os(&logs_dir))
                {
                    return self.notify_toast(format!("打开日志目录失败：{err}"), true);
                }
                self.notify_toast("已打开运行日志目录", false)
            }
            Message::OpenVisualLoaded { task, key, result } => {
                if self.state.active_task_id.as_deref() != Some(&task)
                    && self.state.code_chat.task_id.as_deref() != Some(&task) {
                    return Task::none();
                }
                match result {
                    Ok(path) => {
                        self.state.visual_cache_paths.insert(key, path.clone());
                        self.update(Message::OpenLightbox { items: vec![LightboxItem {
                            title: "图片预览".into(), subtitle: "生成的图片".into(), path, task_id: Some(task),
                        }], index: 0 })
                    }
                    Err(error) => self.notify_toast(format!("图片加载失败：{error}"), true),
                }
            }
            Message::OpenLink(href) => {
                let trimmed = href.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    return Task::none();
                }
                let local_visual_href = self
                    .state
                    .client
                    .as_ref()
                    .and_then(|c| trimmed.strip_prefix(c.base_url.trim_end_matches('/')))
                    .unwrap_or(trimmed);
                if let Some((task, artifact)) =
                    crate::markdown_view::visual_artifact_route(local_visual_href)
                {
                    if self.state.active_task_id.as_deref() != Some(task)
                        && self.state.code_chat.task_id.as_deref() != Some(task) {
                        return self.notify_toast("无法打开其他会话的图片", true);
                    }
                    let key = format!("{task}/{artifact}");
                    if let Some(path) = self.state.visual_cache_paths.get(&key).filter(|p| p.is_file()).cloned() {
                        return self.update(Message::OpenLightbox { items: vec![LightboxItem {
                            title: "图片预览".into(), subtitle: trimmed.to_owned(), path, task_id: Some(task.to_owned()),
                        }], index: 0 });
                    }
                    let Some(client) = self.state.client.clone() else {
                        return self.notify_toast("图片加载失败：未连接服务", true);
                    };
                    let task = task.to_owned();
                    let artifact = artifact.to_owned();
                    return Task::perform(async move {
                        let task_for_download = task.clone();
                        let result = tokio::task::spawn_blocking(move || {
                            client.download_visual_artifact_to_cache(&task_for_download, &artifact)
                                .map_err(|e| format!("{e:#}"))
                        }).await.unwrap_or_else(|e| Err(format!("{e}")));
                        (task, key, result)
                    }, |(task, key, result)| Message::OpenVisualLoaded { task, key, result });
                }
                let ws = self.state.active_session_workspace();
                if let Some(parsed) = parse_local_file_link(trimmed, &ws) {
                    let norm_path = strip_verbatim_prefix(&parsed.path).replace('\\', "/");
                    if matches!(classify_file_open_kind(&norm_path), FileOpenKind::Image { .. }) {
                        let candidate = if Path::new(&norm_path).is_absolute() || ws.trim().is_empty() {
                            std::path::PathBuf::from(&norm_path)
                        } else {
                            let in_ws = Path::new(&ws).join(&norm_path);
                            if in_ws.is_file() {
                                in_ws
                            } else {
                                chat_assets_dir().join(&norm_path)
                            }
                        };
                        if candidate.is_file() {
                            let title = workspace_basename(&norm_path);
                            return self.update(Message::OpenLightbox {
                                items: vec![LightboxItem {
                                    title,
                                    subtitle: norm_path,
                                    path: candidate,
                                    task_id: self.state.active_task_id.clone(),
                                }],
                                index: 0,
                            });
                        }
                    }
                    return self.update(Message::PreviewFileAt {
                        path: parsed.path,
                        lines: parsed.lines,
                    });
                }
                let _ = open_path_in_os(Path::new(trimmed));
                self.notify_toast(format!("打开链接 {trimmed}"), false)
            }

            // Sidebar & Session lifecycle
            Message::SidebarSearchChanged(q) => {
                self.state.sidebar_search = q.clone();
                if q.trim().len() < 2 {
                    self.state.search_snippets.clear();
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        let q2 = q.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            client.search_sessions(&q2).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default();
                        (q, res)
                    },
                    |(q, hits)| Message::SidebarSearchResults(q, hits),
                )
            }
            Message::SidebarSearchResults(q, hits) => {
                if q == self.state.sidebar_search {
                    self.state.search_snippets = hits.into_iter().collect();
                }
                Task::none()
            }
            Message::ToggleArchivedSessions => {
                self.state.show_archived = !self.state.show_archived;
                Task::none()
            }
            Message::ToggleProjectCollapsed(path) => {
                if !self.state.collapsed_projects.remove(&path) {
                    self.state.collapsed_projects.insert(path);
                }
                Task::none()
            }
            Message::SelectWorkspace(ws) => {
                self.state.selected_workspace = ws;
                self.state.workspace_menu_open = false;
                self.state.active_modal = None;
                self.persist_prefs();
                Task::batch([self.update(Message::LoadGit), self.ensure_preview_catalog()])
            }
            Message::StartNewChat => self.start_new_main_session(self.state.sidebar_mode),
            Message::PickWorkspaceFolder => Task::perform(
                async {
                    tokio::task::spawn_blocking(pick_local_folder_dialog)
                        .await
                        .unwrap_or(None)
                },
                Message::WorkspaceFolderPicked,
            ),
            Message::WorkspaceFolderPicked(folder) => {
                if let Some(path) = folder {
                    let prev_auto = workspace_basename(&self.state.new_project_path);
                    let cur_title = self.state.new_project_title.trim();
                    if cur_title.is_empty() || (!prev_auto.is_empty() && cur_title == prev_auto) {
                        self.state.new_project_title = workspace_basename(&path);
                    }
                    self.state.new_project_path = path;
                }
                Task::none()
            }
            Message::KeyShortcut(key) => self.update_shortcut(key),

            // Companion CodeChatDock (G03)
            Message::CloseLightbox => {
                self.state.lightbox = None;
                Task::none()
            }
            Message::LightboxStep(delta) => {
                if let Some(lb) = self.state.lightbox.as_mut() {
                    let len = lb.items.len();
                    if len > 1 {
                        let cur = lb.index as isize;
                        let next = (cur + delta as isize).rem_euclid(len as isize) as usize;
                        lb.index = next;
                        lb.zoom = 1.0;
                    }
                }
                Task::none()
            }
            Message::LightboxZoom(z) => {
                if let Some(lb) = self.state.lightbox.as_mut() {
                    lb.zoom = z.clamp(0.5, 2.5);
                }
                Task::none()
            }
            Message::SettingsDownloadDirChanged(val) => {
                self.state.download_dir = val;
                self.persist_prefs();
                Task::none()
            }
            Message::PickDownloadDir => Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        pick_local_folder_dialog_with_title("选择默认下载文件夹")
                    })
                    .await
                    .ok()
                    .flatten()
                },
                Message::DownloadDirPicked,
            ),
            Message::DownloadDirPicked(Some(folder)) => {
                let clean = strip_verbatim_prefix(folder.trim());
                if !clean.is_empty() {
                    self.state.download_dir = clean.clone();
                    self.persist_prefs();
                    return self.notify_toast(format!("已设置默认下载目录：{clean}"), false);
                }
                Task::none()
            }
            Message::DownloadDirPicked(None) => Task::none(),
            Message::ResetDownloadDir => {
                self.state.download_dir.clear();
                self.persist_prefs();
                let def = self.state.effective_download_dir();
                self.notify_toast(
                    format!("已恢复系统默认下载目录：{}", strip_verbatim_prefix(&def.to_string_lossy())),
                    false,
                )
            }
            Message::OpenDownloadDir => {
                let dir = self.state.effective_download_dir();
                self.update(Message::OpenDirInOs(dir))
            }
            Message::SettingsDataDirChanged(val) => {
                self.state.data_dir_draft = val;
                Task::none()
            }
            Message::PickDataDir => Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        pick_local_folder_dialog_with_title("选择数据与配置存储目录")
                    })
                    .await
                    .ok()
                    .flatten()
                },
                Message::DataDirPicked,
            ),
            Message::DataDirPicked(Some(folder)) => {
                let clean = strip_verbatim_prefix(folder.trim());
                if !clean.is_empty() {
                    self.state.data_dir_draft = clean;
                    return self.notify_toast("已填入目录，请点击「应用并迁移」完成切换", false);
                }
                Task::none()
            }
            Message::DataDirPicked(None) => Task::none(),
            Message::ApplyDataDir => {
                if self.state.migrating_data_dir {
                    return Task::none();
                }
                let raw = self.state.data_dir_draft.trim().to_owned();
                if raw.is_empty() {
                    return self.update(Message::ResetDataDir);
                }
                self.state.migrating_data_dir = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            apply_custom_data_dir(&raw).map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("迁移任务异常: {e}")))
                    },
                    Message::DataDirApplied,
                )
            }
            Message::DataDirApplied(Ok(outcome)) => {
                self.state.migrating_data_dir = false;
                match outcome {
                    StorageMigrationOutcome::SwitchedToExisting { target } => {
                        let disp = display_storage_path(&target);
                        self.state.data_dir_draft = disp.clone();
                        self.state.pending_data_dir_restart = Some(disp.clone());
                        self.notify_toast(
                            format!("目标目录已有数据，已切换指向：{disp}（重启后生效）"),
                            false,
                        )
                    }
                    StorageMigrationOutcome::Migrated {
                        target,
                        files_copied,
                    } => {
                        let disp = display_storage_path(&target);
                        self.state.data_dir_draft = disp.clone();
                        self.state.pending_data_dir_restart = Some(disp.clone());
                        self.notify_toast(
                            format!("已迁移 {files_copied} 个数据与配置文件至 {disp}（重启后生效）"),
                            false,
                        )
                    }
                    StorageMigrationOutcome::ResetToDefault { default_dir } => {
                        let disp = display_storage_path(&default_dir);
                        self.state.data_dir_draft.clear();
                        self.state.pending_data_dir_restart = Some(disp.clone());
                        self.notify_toast(
                            format!("已恢复默认存储目录：{disp}（重启后生效）"),
                            false,
                        )
                    }
                }
            }
            Message::DataDirApplied(Err(err)) => {
                self.state.migrating_data_dir = false;
                self.notify_toast(format!("更改存储目录失败：{err}"), true)
            }
            Message::ResetDataDir => {
                if self.state.migrating_data_dir {
                    return Task::none();
                }
                match reset_custom_data_dir() {
                    Ok(outcome) => self.update(Message::DataDirApplied(Ok(outcome))),
                    Err(err) => self.notify_toast(format!("恢复默认存储目录失败：{err:#}"), true),
                }
            }
            Message::OpenDataDir => {
                let dir = desktop_data_dir();
                self.update(Message::OpenDirInOs(dir))
            }
            Message::RelaunchApp if !self.persist_ui_prefs => Task::none(),
            Message::RelaunchApp => {
                if let Err(err) = relaunch_current_app() {
                    return self.notify_toast(format!("重启失败：{err:#}，请手动重新打开应用"), true);
                }
                iced::exit()
            }
            Message::OpenDirInOs(dir) => {
                if let Err(err) = std::fs::create_dir_all(&dir)
                    .map_err(|e| anyhow::anyhow!("创建目录失败: {e}"))
                    .and_then(|_| open_path_in_os(&dir))
                {
                    return self.notify_toast(format!("打开目录失败：{err}"), true);
                }
                self.notify_toast(
                    format!("已打开目录：{}", strip_verbatim_prefix(&dir.to_string_lossy())),
                    false,
                )
            }
            Message::ImageMenuAnchor(point) => {
                self.state.image_menu_anchor = point;
                Task::none()
            }
            Message::ImageMenu(source) => {
                self.state.image_menu = source;
                Task::none()
            }
            Message::ImageMenuAction(action) => {
                let Some(source) = self.state.image_menu.take() else { return Task::none() };
                match action {
                    ImageMenuAction::Download => self.update(Message::DownloadAsset(source)),
                    ImageMenuAction::Address => {
                        let address = source.image_address(self.state.client.as_deref());
                        self.update(Message::CopyToClipboard(address, "已复制图片地址".into()))
                    }
                    ImageMenuAction::Copy => {
                        let client = self.state.client.clone();
                        Task::perform(async move {
                            tokio::task::spawn_blocking(move || {
                                copy_image(client.as_deref(), &source).map_err(|e| format!("{e:#}"))
                            }).await.unwrap_or_else(|e| Err(e.to_string()))
                        }, Message::ImageCopied)
                    }
                }
            }
            Message::ImageCopied(Ok(())) => self.notify_toast("已复制图片", false),
            Message::ImageCopied(Err(err)) => self.notify_toast(format!("复制图片失败：{err}"), true),
            Message::DownloadAsset(source) => {
                let target_dir = self.state.effective_download_dir();
                let client = self.state.client.clone();
                let normalized_source = match source {
                    DownloadAssetSource::VisualArtifact {
                        task_id,
                        artifact_id,
                        suggested_name,
                    } => {
                        let key = format!("{task_id}/{artifact_id}");
                        if let Some(cached) = self
                            .state
                            .visual_cache_paths
                            .get(&key)
                            .filter(|p| p.is_file())
                            .cloned()
                        {
                            DownloadAssetSource::LocalFile {
                                path: cached,
                                suggested_name: suggested_name.or_else(|| Some(artifact_id)),
                            }
                        } else {
                            DownloadAssetSource::VisualArtifact {
                                task_id,
                                artifact_id,
                                suggested_name,
                            }
                        }
                    }
                    DownloadAssetSource::WorkspaceFile {
                        workspace_root,
                        task_id,
                        path,
                        suggested_name,
                    } => DownloadAssetSource::WorkspaceFile {
                        workspace_root: if workspace_root.trim().is_empty() {
                            self.state.active_session_workspace()
                        } else {
                            workspace_root
                        },
                        task_id: task_id.or_else(|| self.state.active_task_id.clone()),
                        path,
                        suggested_name,
                    },
                    other => other,
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            download_asset(client.as_deref(), &target_dir, &normalized_source)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("下载任务异常：{e}")))
                    },
                    Message::AssetDownloadFinished,
                )
            }
            Message::AssetDownloadFinished(Ok(done)) => {
                let dir_label = workspace_basename(&done.download_dir.to_string_lossy());
                let msg = if done.already_in_dir {
                    format!("文件已在下载目录：{dir_label}/{}", done.file_name)
                } else {
                    format!("已下载到 {dir_label}/{}", done.file_name)
                };
                self.notify_toast_with_dir(msg, done.download_dir)
            }
            Message::AssetDownloadFinished(Err(err)) => {
                self.notify_toast(format!("下载失败：{err}"), true)
            }
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    pub(super) fn start_new_main_session(&mut self, mode: SidebarMode) -> Task<Message> {
        self.detach_new_send(PermissionTarget::Main);
        self.state.switch_main_draft(mode, None);
        self.state.active_dock = ActiveDock::Home;
        self.state.chat_sub_view = ChatSubView::Transcript;
        self.state.hero_mode = true;
        self.state.new_chat_permission = DEFAULT_PERMISSION_MODE.into();
        self.state.loading_task = false;
        self.state.main_chat_polling = false;
        self.state.reset_chat_history();
        self.state.plan_expanded = None;
        self.state.chat_history_start = None;
        self.state.chat_scrolled_away = false;
        self.state.observer.state = None;
        self.state.observer.blocks = Vec::new();
        self.state.observer.cached_context = None;
        self.state.observer.loading = false;
        self.state.observer.sending = false;
        self.state.observer.open = false;
        self.state.observer.model_menu_open = false;
        if self.state.inspector_tab == InspectorTab::Observer {
            self.state.inspector_tab = InspectorTab::Preview;
        }
        self.state.open_row_menu = None;
        self.state.workspace_menu_open = false;
        quickagent_bridge::memory_trim::reclaim_memory();
        self.ensure_preview_catalog()
    }
}


fn is_task_running_status(status: &str) -> bool {
    matches!(status, "running" | "queued" | "in_progress" | "cancelling")
}

fn is_notifiable_task(task: &TaskItem) -> bool {
    task.parent_task_id.is_none()
        && !task.archived
        && !task.task_id.starts_with("task_archivist_")
        && task.title.as_deref() != Some("Blueprint Archivist")
}

fn short_notification_label(task: &TaskItem) -> String {
    let raw = task
        .title
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(task.prompt.as_str());
    let stripped = strip_studio_view_context(raw);
    let clean: String = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() > 28 {
        format!("{}…", clean.chars().take(27).collect::<String>())
    } else {
        clean
    }
}

/// Detect every user-visible task (main chat, side AI, or background session) that just
/// finished or entered an approval-waiting state between two `TasksRefreshed` snapshots.
fn collect_task_notifications(
    prev: &[TaskItem],
    next: &[TaskItem],
) -> Vec<(&'static str, String)> {
    let mut prev_map = std::collections::HashMap::with_capacity(prev.len());
    for task in prev {
        prev_map.insert(
            task.task_id.as_str(),
            (is_task_running_status(&task.status), task.awaiting_approval),
        );
    }
    let mut notices = Vec::new();
    for task in next {
        if !is_notifiable_task(task) {
            continue;
        }
        let Some(&(was_running, had_approval)) = prev_map.get(task.task_id.as_str()) else {
            continue;
        };
        let now_running = is_task_running_status(&task.status);
        let label = short_notification_label(task);
        let with_label = |prefix: &str| {
            if label.is_empty() {
                prefix.to_owned()
            } else {
                format!("{prefix} · {label}")
            }
        };
        if was_running && !now_running {
            let prefix = match task.status.as_str() {
                "cancelled" => continue,
                "interrupted" => "对话任务已中断",
                "failed" | "error" => "对话任务执行失败",
                _ => "对话任务已完成",
            };
            notices.push(("QuickAgent", with_label(prefix)));
        } else if !had_approval && task.awaiting_approval {
            notices.push(("QuickAgent", with_label("有工具操作等待您的审批")));
        }
    }
    notices
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod startup_tests;

async fn load_sidebar(
    projects: impl FnOnce() -> anyhow::Result<Vec<ProjectItem>> + Send + 'static,
    tasks: impl FnOnce() -> anyhow::Result<Vec<TaskItem>> + Send + 'static,
) -> Result<(Vec<ProjectItem>, Vec<TaskItem>), String> {
    let (projects, tasks) = tokio::join!(tokio::task::spawn_blocking(projects), tokio::task::spawn_blocking(tasks));
    let flatten = |e: anyhow::Error| e.to_string();
    Ok((projects.map_err(|e| e.to_string())?.map_err(flatten)?, tasks.map_err(|e| e.to_string())?.map_err(flatten)?))
}

fn startup_load<T: Send + 'static>(
    client: std::sync::Arc<KernelClient>,
    load: fn(&KernelClient) -> anyhow::Result<T>,
    message: impl FnOnce(anyhow::Result<T>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(async move { tokio::task::spawn_blocking(move || load(&client)).await? }, message)
}

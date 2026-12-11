//! Office/Plugins, Settings, Shell Setup, History, Side Code Chat dock, and Skill Workbench handlers.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use crate::theme::PaperTone;
use iced::Task;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn update_plugins_settings(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::LoadOfficeRecents => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.list_recent_office_docs(Some(&ws)).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::OfficeRecentsLoaded,
                )
            }
            Message::OfficeRecentsLoaded(docs) => {
                self.state.office_recents = docs;
                Task::none()
            }
            Message::SetOfficeFilter(filter) => {
                self.state.office_filter = filter;
                Task::none()
            }
            Message::SetOfficeSearch(query) => {
                self.state.office_search = query;
                Task::none()
            }
            Message::OpenOfficePath(path) => {
                let clean = strip_verbatim_prefix(&path);
                let _ = open_path_in_os(Path::new(&clean));
                self.notify_toast(format!("已调用系统应用打开 {}", workspace_basename(&clean)), false)
            }
            Message::OpenOfficeInWebEditor { path, slot_id } => {
                let clean = strip_verbatim_prefix(&path).replace('\\', "/");
                let fname = workspace_basename(&clean);
                let ws = self.state.active_workspace();
                let abs_path = {
                    let p_obj = Path::new(&clean);
                    if p_obj.is_absolute() || ws.trim().is_empty() {
                        clean.clone()
                    } else {
                        strip_verbatim_prefix(&Path::new(&ws).join(&clean).to_string_lossy())
                            .replace('\\', "/")
                    }
                };
                if slot_id == "database" {
                    return self.update(Message::Db(DbMessage::Enter(Some(abs_path))));
                }
                if slot_id == "markdown" {
                    return self.update(Message::Markdown(MarkdownMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                if slot_id == "word" {
                    return self.update(Message::Word(WordMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                if slot_id == "excel" {
                    return self.update(Message::Excel(ExcelMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                if slot_id == "pdf" {
                    return self.update(Message::Pdf(PdfMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                if slot_id == "ppt" {
                    return self.update(Message::Ppt(PptMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                let Some(client) = self.state.client.as_ref() else {
                    // Offline fallback: still open via OS default app if file exists locally
                    if Path::new(&abs_path).is_file() {
                        let _ = open_path_in_os(Path::new(&abs_path));
                        return self.notify_toast(format!("内核离线，已用系统应用打开 {fname}"), false);
                    }
                    return self.notify_toast("本地内核尚未连接，无法打开插件", true);
                };

                // Build an HTTP file URL that HTML plugins (`pdf` / `word` / `excel` / `ppt` / `markdown` / `database`) can `fetch(file)` directly.
                let file_param = if clean.starts_with("http://")
                    || clean.starts_with("https://")
                    || clean.starts_with("/agent/")
                {
                    clean.clone()
                } else if let Some(tid) = self.state.active_task_id.as_deref()
                    && !Path::new(&clean).is_absolute()
                {
                    format!(
                        "/agent/tasks/{}/workspace-file?path={}",
                        urlencoding::encode(tid),
                        urlencoding::encode(&clean),
                    )
                } else {
                    format!("/agent/office/local-file?path={}", urlencoding::encode(&abs_path))
                };

                let theme_str = if self.state.tone.is_dark() { "dark" } else { "light" };
                let matched_card = self
                    .state
                    .studio_catalog
                    .iter()
                    .find(|c| {
                        (c.slot_id == slot_id
                            || (slot_id == "database" && c.accent == "database"))
                            && c.ready
                            && c.owner.is_some()
                            && (c.native_page.is_some() || c.page.is_some())
                    })
                    .cloned();
                if let Some(card) = matched_card
                    && let Some(owner) = card.owner.clone()
                {
                    if let Some(native_page) = card.native_page.clone() {
                        return self.update(Message::OpenPluginNativeUi {
                            owner,
                            page: native_page,
                            file: Some(abs_path),
                        });
                    }
                    if let Some(page) = card.page.as_deref() {
                        let url = build_studio_url(
                            &client.base_url,
                            &owner,
                            page,
                            Some("edit"),
                            Some(&file_param),
                            Some(&fname),
                            Some(theme_str),
                        );
                        let _ = open_path_in_os(Path::new(&url));
                        return self.notify_toast(
                            format!("已打开「{}」插件：{fname}", card.title),
                            false,
                        );
                    }
                }
                // If no dedicated HTML plugin is installed for this slot, fall back to system app cleanly.
                if Path::new(&abs_path).is_file() {
                    let _ = open_path_in_os(Path::new(&abs_path));
                    return self.notify_toast(
                        format!("未安装 {slot_id} 插件，已调用系统应用打开 {fname}"),
                        false,
                    );
                }
                let fallback_url = format!("{}/", client.base_url);
                let _ = open_path_in_os(Path::new(&fallback_url));
                self.notify_toast(format!("未找到 {slot_id} 插件页，已打开本地 Web 工作台"), false)
            }
            Message::PickLocalOfficeFile => Task::perform(
                async {
                    tokio::task::spawn_blocking(pick_local_files_dialog)
                        .await
                        .unwrap_or_default()
                },
                Message::LocalOfficeFilesPicked,
            ),
            Message::LocalOfficeFilesPicked(paths) => {
                if let Some(first) = paths.into_iter().next() {
                    let clean = strip_verbatim_prefix(&first).replace('\\', "/");
                    let name = workspace_basename(&clean);
                    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                    let slot_id = match ext.as_str() {
                        "pptx" => "ppt",
                        "docx" => "word",
                        "xlsx" => "excel",
                        "pdf" => "pdf",
                        "md" | "markdown" => "markdown",
                        "db" | "sqlite" | "sqlite3" => "database",
                        _ => "markdown",
                    }
                    .to_string();
                    if !self.state.office_recents.iter().any(|d| d.path == clean) {
                        self.state.office_recents.insert(
                            0,
                            OfficeRecentDoc {
                                path: clean.clone(),
                                name,
                                slot_id: slot_id.clone(),
                                file_url: String::new(),
                            },
                        );
                    }
                    return self.update(Message::OpenOfficeInWebEditor {
                        path: clean,
                        slot_id,
                    });
                }
                Task::none()
            }
            Message::OpenPluginWebPage { owner, page } => {
                let Some(client) = self.state.client.as_ref() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let theme_str = if self.state.tone.is_dark() { "dark" } else { "light" };
                let url = build_studio_url(
                    &client.base_url,
                    &owner,
                    &page,
                    Some("edit"),
                    None,
                    None,
                    Some(theme_str),
                );
                let _ = open_path_in_os(Path::new(&url));
                self.notify_toast(format!("已在浏览器中打开插件页面：{owner}/{page}"), false)
            }
            Message::OpenPluginNativeUi { owner, page, file } => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                let theme_str = match self.state.tone {
                    PaperTone::PureWhite => "pure_white",
                    PaperTone::WarmCotton => "warm_paper",
                    PaperTone::FlatInk => "dark",
                }
                .to_owned();
                let owner_label = owner.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .open_plugin_native_ui(
                                    &owner,
                                    Some(page.as_str()),
                                    workspace.as_deref(),
                                    file.as_deref(),
                                    &theme_str,
                                )
                                .map(|_| format!("已启动原生工作台：{owner_label}"))
                                .map_err(|e| format!("启动原生工作台失败：{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::NativeUiOpened,
                )
            }
            Message::NativeUiOpened(Ok(msg)) => self.notify_toast(msg, false),
            Message::NativeUiOpened(Err(err)) => self.notify_toast(err, true),
            Message::StudioContextsLoaded(list) => {
                self.state.external_studio_context = list.into_iter().next();
                Task::none()
            }
            Message::RefreshStudioContexts => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.list_studio_contexts().unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::StudioContextsLoaded,
                )
            }
            Message::DismissExternalStudioContext(plugin_id) => {
                if let Some(ref ext) = self.state.external_studio_context
                    && ext.plugin_id == plugin_id
                {
                    self.state.dismissed_external_studio_ctx =
                        Some(format!("{}:{}", ext.plugin_id, ext.updated_at_ms));
                }
                self.state.external_studio_context = None;
                if let Some(client) = self.state.client.clone() {
                    return Task::perform(
                        async move {
                            let _ = tokio::task::spawn_blocking(move || {
                                let _ = client.clear_studio_context(&plugin_id);
                            })
                            .await;
                        },
                        |()| Message::StudioContextCleared,
                    );
                }
                Task::none()
            }
            Message::StudioContextCleared => Task::none(),
            Message::RevealOfficeFolder(path) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let _ = client.reveal_office_folder(&path);
                self.notify_toast("已在文件管理器中定位目录", false)
            }
            Message::LoadPluginsInventory => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .get_plugins_inventory()
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::PluginsInventoryLoaded,
                )
            }
            Message::PluginsInventoryLoaded(Ok(inv)) => {
                self.state.studio_catalog = build_studio_catalog(&inv.packages);
                self.state.plugins_inventory = Some(inv);
                Task::none()
            }
            Message::PluginsInventoryLoaded(Err(e)) => self.notify_toast(e, true),
            Message::ToggleSkillPackage(id, enabled) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .set_skill_package_enabled(&id, enabled)
                                .map(|_| {
                                    if enabled {
                                        "已启用技能包".into()
                                    } else {
                                        "已停用技能包".into()
                                    }
                                })
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::SkillOpDone,
                )
            }
            Message::ReloadSkillPackage(id) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .reload_skill_package(&id)
                                .map(|_| "已重载技能包".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::SkillOpDone,
                )
            }
            Message::SkillInstallPathChanged(v) => {
                self.state.skill_install_path = v;
                Task::none()
            }
            Message::InstallSkillPackage => {
                let path = self.state.skill_install_path.trim().to_string();
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                if path.is_empty() {
                    return Task::none();
                }
                self.state.skill_install_path.clear();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if path.starts_with("http://") || path.starts_with("https://") {
                                client.connect_remote_skill_package(&path, "")
                            } else {
                                client.install_skill_package(&path)
                            }
                            .map(|_| "技能包安装成功".into())
                            .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::SkillOpDone,
                )
            }
            Message::OpenPluginPage(page) => {
                if page.as_deref() == Some("daily-report") && !self.state.daily_report_available() {
                    return self.notify_toast("当前 QuickAgent 内核未提供工作日报接口。", true);
                }
                if page.is_some() {
                    self.state.active_dock = ActiveDock::Plugins;
                }
                self.state.active_plugin_page = page.clone();
                if page.as_deref() == Some("daily-report") {
                    return self.update(Message::LoadDailyReport);
                }
                Task::none()
            }
            Message::SkillOpDone(res) => match res {
                Ok(m) => Task::batch([
                    self.notify_toast(m, false),
                    self.update(Message::LoadPluginsInventory),
                ]),
                Err(e) => self.notify_toast(e, true),
            },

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
                let draft = &mut self.state.settings_draft;
                if self.state.full_settings.is_none() || (!draft.saving && !draft.dirty) {
                    let editing = draft.editing_provider_idx;
                    draft.load_from(&fs);
                    draft.editing_provider_idx = editing.filter(|&idx| idx < draft.providers.len());
                    self.state.full_settings = Some(fs);
                }
                Task::none()
            }
            Message::FullSettingsLoaded(Err(_)) => Task::none(),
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

            // Keyboard shortcuts
            Message::ToggleCodeChatDock => {
                self.state.code_chat.open = !self.state.code_chat.open;
                if self.state.code_chat.open {
                    if let Some(tid) = self.state.code_chat.task_id.clone() {
                        return self.update(Message::CodeChatSelectTask(tid));
                    }
                }
                Task::none()
            }
            Message::OpenCodeChatDock => {
                self.state.code_chat.open = true;
                if let Some(tid) = self.state.code_chat.task_id.clone() {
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
                            let events = client.get_task_events(&task_id).unwrap_or_default();
                            (task_id, events)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    |(task_id, events)| Message::CodeChatEventsLoaded { task_id, events },
                );
                Task::batch([load_permission, events])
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
                    ..EditableProvider::default()
                });
                self.state.settings_draft.editing_provider_idx =
                    Some(self.state.settings_draft.providers.len() - 1);
                self.state.settings_draft.dirty = true;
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
                if let Some(pr) = self.state.settings_draft.providers.get_mut(idx) {
                    let request_changed = match field {
                        ProviderField::Id => pr.id != val,
                        ProviderField::Url => pr.url != val,
                        ProviderField::ApiType => pr.api_type != val,
                        ProviderField::ApiKey => pr.api_key_input != val,
                        ProviderField::DisplayName => false,
                    };
                    match field {
                        ProviderField::Id => pr.id = val,
                        ProviderField::DisplayName => pr.display_name = val,
                        ProviderField::Url => pr.url = val,
                        ProviderField::ApiType => pr.api_type = val,
                        ProviderField::ApiKey => pr.api_key_input = val,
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
                }
                self.state.settings_draft.special_picker_open = None;
                self.state.settings_draft.special_picker_filter.clear();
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
                if let Some(provider) = self.state.settings_draft.providers.iter().find(|p| p.models.is_empty()) {
                    let message = format!("请为「{}」至少选择一个模型", provider.display_name);
                    return self.notify_toast(message, true);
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
                        let mut obj = existing_by_id
                            .get(&ep.id)
                            .cloned()
                            .unwrap_or_else(|| json!({}));

                        if let Some(map) = obj.as_object_mut() {
                            map.insert("id".into(), json!(ep.id.trim()));
                            map.insert("display_name".into(), json!(ep.display_name.trim()));
                            map.insert("url".into(), json!(ep.url.trim()));
                            map.insert("api_type".into(), json!(ep.api_type.trim()));
                            map.insert("models".into(), json!(ep.models));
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
                    root.insert("bash_path".into(), json!(draft.bash_path.trim()));
                    root.insert("pwsh_path".into(), json!(draft.pwsh_path.trim()));
                    root.insert(
                        "web_search_provider".into(),
                        json!(draft.web_search_provider.trim()),
                    );
                    let existing_visual = fs.raw.get("visual_tool");
                    root.insert(
                        "visual_tool".into(),
                        merge_special_model_settings(
                            existing_visual,
                            &draft.visual_provider,
                            &draft.visual_model,
                        ),
                    );
                    let existing_delegate = fs.raw.get("delegate_agent");
                    root.insert(
                        "delegate_agent".into(),
                        merge_special_model_settings(
                            existing_delegate,
                            &draft.delegate_provider,
                            &draft.delegate_model,
                        ),
                    );
                }
                self.state.settings_draft.saving = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .save_full_settings(&payload)
                                .map_err(|e| format!("{e:#}"))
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
                        self.notify_toast("设置已保存生效", false)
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
        let (id, url, key) = (
            pr.id.trim().to_owned(),
            pr.url.trim().to_owned(),
            pr.api_key_input.trim().to_owned(),
        );
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client
                        .discover_provider_models(&id, &url, Some(&key))
                        .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |result| Message::SettingsModelsDiscovered(idx, request, result),
        )
    }
}

pub(super) fn is_agent_api_type(api_type: &str) -> bool {
    matches!(
        api_type.trim(),
        "openai-completions" | "openai-responses" | "anthropic-messages"
    )
}

pub(super) fn apply_orchestrator_fallback(
    root: &mut serde_json::Map<String, serde_json::Value>,
    current_provider: &str,
    current_model: &str,
    providers: &[EditableProvider],
) {
    let cur_p = current_provider.trim();
    let cur_m = current_model.trim();
    let cur_valid = !cur_p.is_empty()
        && !cur_m.is_empty()
        && providers.iter().any(|p| {
            p.id.trim() == cur_p
                && is_agent_api_type(&p.api_type)
                && p.models.iter().any(|m| m.trim() == cur_m)
        });
    if cur_valid {
        return;
    }
    let fallback = providers.iter().find_map(|p| {
        let pid = p.id.trim();
        if pid.is_empty() || !is_agent_api_type(&p.api_type) {
            return None;
        }
        let model = p.models.iter().map(|m| m.trim()).find(|m| !m.is_empty())?;
        Some((pid.to_owned(), model.to_owned()))
    });
    match fallback {
        Some((provider, model)) => {
            root.insert("orchestrator_provider".into(), json!(provider));
            root.insert("orchestrator_model".into(), json!(model));
        }
        None => {
            root.insert("orchestrator_provider".into(), serde_json::Value::Null);
            root.insert("orchestrator_model".into(), serde_json::Value::Null);
        }
    }
    root.insert("reasoning_effort".into(), json!(""));
    root.insert("fast_mode".into(), json!(false));
}

pub(super) fn merge_special_model_settings(
    existing: Option<&serde_json::Value>,
    provider: &str,
    model: &str,
) -> serde_json::Value {
    let mut obj = existing
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let prev_provider = obj
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let prev_model = obj
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let next_provider = provider.trim();
    let next_model = model.trim();
    if prev_provider != next_provider || prev_model != next_model {
        obj.remove("reasoning_effort");
    }
    obj.insert("provider".into(), json!(next_provider));
    obj.insert("model".into(), json!(next_model));
    serde_json::Value::Object(obj)
}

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
                format!("- 供应商 `{}`（{}，接口 {}）：{}", p.id, name, p.url, models)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "请帮我调研并更新模型 API 计费参考：\n\n{scope_desc}\n\n\
         执行步骤：\n\
         1. 先调用 `pricing.list()` 确认当前已注册的供应商与模型 ID。\n\
         2. 联网查询各模型最新的官方 API 定价（每 1M tokens 的输入 input、输出 output、缓存读取 cache_read、缓存写入 cache_write，币种 USD 或 CNY，以及长上下文倍率或峰谷折扣规则）。\n\
         3. 核实价格后，直接调用 `pricing.update({{ provider, models: [...] }})` 写入配置并立即热生效（请附上 `source` 参考链接）。\n\
         4. 最后用简洁的 Markdown 表格列出每个模型写入后的单价与数据来源；如果我使用的是中转站或自定义折扣，请提醒我直接回复汇率/折扣即可再次更新。"
    )
}

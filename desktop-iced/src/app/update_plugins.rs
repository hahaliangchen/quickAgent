//! Office launcher, external studio context, and plugin inventory/skill lifecycle handlers.

#[allow(unused_imports)]
use crate::QuickAgentApp;
#[allow(unused_imports)]
use crate::kernel::*;
#[allow(unused_imports)]
use crate::state::*;
use crate::theme::PaperTone;
use iced::Task;
#[allow(unused_imports)]
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn update_plugins(&mut self, msg: Message) -> Task<Message> {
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
            Message::OpenStudioHome(slot_id) => {
                // NES has its own built-in 392-game library rail, so clicking its card enters the
                // console directly without an extra landing screen.
                if slot_id == "nes" {
                    return self.update(Message::Nes(NesMessage::Enter(None)));
                }
                if slot_id == "studio3d" {
                    return self.update(Message::Studio3D(Studio3DMessage::Enter));
                }
                if slot_id == "soulsmod" {
                    return self.update(Message::SoulsMod(SoulsModMessage::Enter));
                }
                // If another Studio app already has an active session/document open, resume it
                // directly so navigating back never feels like losing work.
                if self.state.running_office_summary(&slot_id).is_some()
                    && let Some(sub_dock) = ActiveDock::from_office_slot_id(&slot_id)
                {
                    return self.update(Message::SelectDock(sub_dock));
                }
                self.state.active_dock = ActiveDock::Office;
                self.state.studio_home_slot = Some(slot_id.clone());
                self.state.studio_home_search.clear();
                self.state.pending_delete_office_path = None;
                let mut tasks = vec![self.update(Message::LoadOfficeRecents)];
                if slot_id == "design" {
                    tasks.push(self.update_design(DesignMessage::RefreshFiles));
                }
                Task::batch(tasks)
            }
            Message::CloseStudioHome => {
                self.state.studio_home_slot = None;
                self.state.studio_home_search.clear();
                self.state.pending_delete_office_path = None;
                Task::none()
            }
            Message::SetStudioHomeSearch(query) => {
                self.state.studio_home_search = query;
                Task::none()
            }
            Message::StudioHomeCreateNew { slot_id, template_key } => {
                if template_key == "pick_local" {
                    return self.update(Message::PickLocalOfficeFile);
                }
                self.state.studio_home_slot = None;
                self.state.pending_delete_office_path = None;
                match (slot_id.as_str(), template_key.as_str()) {
                    ("word", "tech_spec") => {
                        let enter = self.update(Message::Word(WordMessage::Enter(None)));
                        self.state.word_studio.load_document(
                            None,
                            template_document(WordTemplate::TechSpec, "技术方案文档"),
                        );
                        enter
                    }
                    ("word", "meeting") => {
                        let enter = self.update(Message::Word(WordMessage::Enter(None)));
                        self.state.word_studio.load_document(
                            None,
                            template_document(WordTemplate::MeetingNotes, "会议纪要"),
                        );
                        enter
                    }
                    ("word", _) => {
                        let enter = self.update(Message::Word(WordMessage::Enter(None)));
                        self.state.word_studio.load_document(
                            None,
                            template_document(WordTemplate::Blank, "未命名文档"),
                        );
                        enter
                    }
                    ("excel", "revenue") => {
                        let enter = self.update(Message::Excel(ExcelMessage::Enter(None)));
                        self.state
                            .excel_studio
                            .load_workbook(None, template_workbook(ExcelTemplate::RevenueReport));
                        enter
                    }
                    ("excel", "tracker") => {
                        let enter = self.update(Message::Excel(ExcelMessage::Enter(None)));
                        self.state
                            .excel_studio
                            .load_workbook(None, template_workbook(ExcelTemplate::ProjectTracker));
                        enter
                    }
                    ("excel", _) => {
                        let enter = self.update(Message::Excel(ExcelMessage::Enter(None)));
                        self.state
                            .excel_studio
                            .load_workbook(None, template_workbook(ExcelTemplate::Blank));
                        enter
                    }
                    ("ppt", "quarterly") => {
                        let t1 = self.update(Message::Ppt(PptMessage::Enter(None)));
                        let t2 = self.update(Message::Ppt(PptMessage::CreateNew(
                            PptTemplate::QuarterlyReview,
                        )));
                        Task::batch([t1, t2])
                    }
                    ("ppt", "launch") => {
                        let t1 = self.update(Message::Ppt(PptMessage::Enter(None)));
                        let t2 = self.update(Message::Ppt(PptMessage::CreateNew(
                            PptTemplate::ProductLaunch,
                        )));
                        Task::batch([t1, t2])
                    }
                    ("ppt", _) => {
                        let t1 = self.update(Message::Ppt(PptMessage::Enter(None)));
                        let t2 =
                            self.update(Message::Ppt(PptMessage::CreateNew(PptTemplate::Blank)));
                        Task::batch([t1, t2])
                    }
                    ("design", "blank_1080") => {
                        let t1 = self.update(Message::Design(DesignMessage::Enter(None)));
                        let mut doc = rust_design::DesignDocument::from_template(
                            rust_design::DesignTemplate::BlankSvg512,
                        );
                        doc.artboard.width = 1080.0;
                        doc.artboard.height = 1080.0;
                        self.state.design_studio.apply_document(None, doc);
                        t1
                    }
                    ("design", "widescreen") => {
                        let t1 = self.update(Message::Design(DesignMessage::Enter(None)));
                        let mut doc = rust_design::DesignDocument::from_template(
                            rust_design::DesignTemplate::BlankSvg512,
                        );
                        doc.artboard.width = 1920.0;
                        doc.artboard.height = 1080.0;
                        self.state.design_studio.apply_document(None, doc);
                        t1
                    }
                    ("design", "ui_card") => {
                        let t1 = self.update(Message::Design(DesignMessage::Enter(None)));
                        let t2 = self.update(Message::Design(DesignMessage::LoadTemplate(
                            rust_design::DesignTemplate::UiDashboardCard,
                        )));
                        Task::batch([t1, t2])
                    }
                    ("design", _) => {
                        let t1 = self.update(Message::Design(DesignMessage::Enter(None)));
                        let t2 = self.update(Message::Design(DesignMessage::LoadTemplate(
                            rust_design::DesignTemplate::BlankSvg512,
                        )));
                        Task::batch([t1, t2])
                    }
                    ("markdown", _) => self.update(Message::Markdown(MarkdownMessage::Enter(None))),
                    ("pdf", _) => self.update(Message::Pdf(PdfMessage::Enter(None))),
                    ("database", _) => self.update(Message::Db(DbMessage::Enter(None))),
                    ("medical", "demo") => {
                        let t1 = self.update(Message::Medical(MedicalMessage::Enter(None)));
                        let t2 = self.update(Message::Medical(MedicalMessage::LoadDemo));
                        Task::batch([t1, t2])
                    }
                    ("medical", "pick_folder") => {
                        let t1 = self.update(Message::Medical(MedicalMessage::Enter(None)));
                        let t2 = self.update(Message::Medical(MedicalMessage::PickFolder));
                        Task::batch([t1, t2])
                    }
                    ("medical", "pick_file") => {
                        let t1 = self.update(Message::Medical(MedicalMessage::Enter(None)));
                        let t2 = self.update(Message::Medical(MedicalMessage::PickFile));
                        Task::batch([t1, t2])
                    }
                    ("medical", _) => self.update(Message::Medical(MedicalMessage::Enter(None))),
                    ("nes", "demo") => {
                        let t1 = self.update(Message::Nes(NesMessage::Enter(None)));
                        let t2 = self.update(Message::Nes(NesMessage::LoadDemo));
                        Task::batch([t1, t2])
                    }
                    ("nes", "pick_rom") => {
                        let t1 = self.update(Message::Nes(NesMessage::Enter(None)));
                        let t2 = self.update(Message::Nes(NesMessage::PickRom));
                        Task::batch([t1, t2])
                    }
                    ("nes", _) => self.update(Message::Nes(NesMessage::Enter(None))),
                    _ => Task::none(),
                }
            }
            Message::RequestDeleteOfficeFile(path) => {
                self.state.pending_delete_office_path = Some(path);
                Task::none()
            }
            Message::CancelDeleteOfficeFile => {
                self.state.pending_delete_office_path = None;
                Task::none()
            }
            Message::ConfirmDeleteOfficeFile(raw_path) => {
                self.state.pending_delete_office_path = None;
                let clean = strip_verbatim_prefix(&raw_path).replace('\\', "/");
                let ws = self.state.active_session_workspace();
                let abs_path = {
                    let p_obj = Path::new(&clean);
                    if p_obj.is_absolute() || ws.trim().is_empty() {
                        clean.clone()
                    } else {
                        let in_ws = Path::new(&ws).join(&clean);
                        let chosen = if in_ws.is_file() {
                            in_ws
                        } else {
                            let in_chat = chat_assets_dir().join(&clean);
                            if in_chat.is_file() { in_chat } else { in_ws }
                        };
                        strip_verbatim_prefix(&chosen.to_string_lossy()).replace('\\', "/")
                    }
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let target = Path::new(&abs_path);
                            if !target.exists() {
                                return Err(format!("文件不存在或已被移除：{}", workspace_basename(&abs_path)));
                            }
                            if !target.is_file() {
                                return Err("为保证安全，仅支持直接删除单个文件".to_owned());
                            }
                            std::fs::remove_file(target)
                                .map_err(|e| format!("删除文件失败：{e}"))?;
                            Ok(abs_path)
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("删除线程异常：{e}")))
                    },
                    Message::OfficeFileDeleted,
                )
            }
            Message::OfficeFileDeleted(Ok(deleted_path)) => {
                let norm = strip_verbatim_prefix(&deleted_path).replace('\\', "/");
                let fname = workspace_basename(&norm);
                self.state.office_recents.retain(|d| {
                    let dp = strip_verbatim_prefix(&d.path).replace('\\', "/");
                    dp != norm && !norm.ends_with(&format!("/{dp}"))
                });
                self.state.design_studio.files.retain(|f| {
                    let fp = strip_verbatim_prefix(&f.path).replace('\\', "/");
                    fp != norm
                });
                let toast = self.notify_toast(format!("已删除文件：{fname}"), false);
                let reload = self.update(Message::LoadOfficeRecents);
                Task::batch([toast, reload])
            }
            Message::OfficeFileDeleted(Err(err)) => self.notify_toast(err, true),
            Message::OpenOfficePath(path) => {
                let clean = strip_verbatim_prefix(&path);
                let _ = open_path_in_os(Path::new(&clean));
                self.notify_toast(format!("已调用系统应用打开 {}", workspace_basename(&clean)), false)
            }
            Message::OpenOfficeInWebEditor { path, slot_id } => {
                self.state.studio_home_slot = None;
                self.state.pending_delete_office_path = None;
                let clean = strip_verbatim_prefix(&path).replace('\\', "/");
                let fname = workspace_basename(&clean);
                let ws = self.state.active_session_workspace();
                let abs_path = {
                    let p_obj = Path::new(&clean);
                    if p_obj.is_absolute() || ws.trim().is_empty() {
                        clean.clone()
                    } else {
                        let in_ws = Path::new(&ws).join(&clean);
                        let chosen = if in_ws.is_file() {
                            in_ws
                        } else {
                            let in_chat = chat_assets_dir().join(&clean);
                            if in_chat.is_file() { in_chat } else { in_ws }
                        };
                        strip_verbatim_prefix(&chosen.to_string_lossy()).replace('\\', "/")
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
                if slot_id == "design" {
                    return self.update(Message::Design(DesignMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                if slot_id == "medical" {
                    return self.update(Message::Medical(MedicalMessage::Enter(
                        (!abs_path.trim().is_empty()).then_some(abs_path),
                    )));
                }
                if slot_id == "nes" {
                    return self.update(Message::Nes(NesMessage::Enter(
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
                        "svg" | "qdesign" => "design",
                        "nes" => "nes",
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
                let load_pkgs = Task::perform(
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
                );
                let load_skills = self.update(Message::SkillHub(SkillHubMessage::LoadInstalled));
                Task::batch([load_pkgs, load_skills])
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
            _ => Task::none(),
        }
    }

    pub(super) fn update_skill_hub(&mut self, msg: SkillHubMessage) -> Task<Message> {
        match msg {
            SkillHubMessage::SelectTab(tab) => {
                if self.state.skill_market.tab != tab {
                    self.state.skill_market.selected = None;
                    self.state.skill_market.expanded_preview = None;
                }
                self.state.skill_market.tab = tab;
                if tab == SkillsHubTab::Market
                    && self.state.skill_market.market_items.is_empty()
                    && !self.state.skill_market.market_loading
                {
                    let source_id = self.state.skill_market.active_source_id.clone();
                    return self.update_skill_hub(SkillHubMessage::LoadMarket {
                        source_id,
                        refresh: false,
                    });
                }
                Task::none()
            }
            SkillHubMessage::SetScopeFilter(filter) => {
                self.state.skill_market.scope_filter = filter;
                Task::none()
            }
            SkillHubMessage::SetInstallTarget(target) => {
                self.state.skill_market.install_target = target;
                Task::none()
            }
            SkillHubMessage::LoadInstalled => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .get_skills_inventory(workspace.as_deref())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::InstalledLoaded(r)),
                )
            }
            SkillHubMessage::InstalledLoaded(Ok(resp)) => {
                self.state.skill_market.installed_skills = resp.installed;
                self.state.skill_market.global_root = resp.global_root.unwrap_or_default();
                if !resp.sources.is_empty() {
                    if self.state.skill_market.active_source_id.is_empty()
                        || !resp
                            .sources
                            .iter()
                            .any(|s| s.id == self.state.skill_market.active_source_id)
                    {
                        self.state.skill_market.active_source_id = resp.sources[0].id.clone();
                    }
                    self.state.skill_market.sources = resp.sources;
                }
                // Sync installed badges on currently loaded market items.
                for item in &mut self.state.skill_market.market_items {
                    if let Some(found) = self
                        .state
                        .skill_market
                        .installed_skills
                        .iter()
                        .find(|ins| ins.name == item.slug)
                    {
                        item.installed = true;
                        item.installed_scope = Some(found.scope.clone());
                    } else {
                        item.installed = false;
                        item.installed_scope = None;
                    }
                }
                Task::none()
            }
            SkillHubMessage::InstalledLoaded(Err(_)) => Task::none(),
            SkillHubMessage::TogglePreview(skill_dir) => {
                if self.state.skill_market.expanded_preview.as_deref() == Some(skill_dir.as_str()) {
                    self.state.skill_market.expanded_preview = None;
                    if self.state.skill_market.selected
                        == Some(SkillHubSelection::Skill(skill_dir))
                    {
                        self.state.skill_market.selected = None;
                    }
                } else {
                    self.state.skill_market.expanded_preview = Some(skill_dir.clone());
                    self.state.skill_market.selected = Some(SkillHubSelection::Skill(skill_dir));
                }
                Task::none()
            }
            SkillHubMessage::ToggleSkill { skill_dir, enabled } => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .toggle_installed_skill(&skill_dir, enabled, workspace.as_deref())
                                .map(|()| {
                                    if enabled {
                                        "已启用技能".into()
                                    } else {
                                        "已停用技能".into()
                                    }
                                })
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::OpDone(r)),
                )
            }
            SkillHubMessage::DeleteSkill(skill_dir) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .delete_installed_skill(&skill_dir, workspace.as_deref())
                                .map(|()| "已删除技能".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::OpDone(r)),
                )
            }
            SkillHubMessage::ImportLocalPath { path, scope } => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                let scope_str = scope.as_str().to_owned();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let imported = client
                                .import_local_skill(&path, &scope_str, workspace.as_deref())
                                .map_err(|e| format!("{e:#}"))?;
                            Ok(format!("已导入 {} 个 SKILL.md 技能", imported.len()))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::OpDone(r)),
                )
            }
            SkillHubMessage::PickLocalSkillFile => Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        pick_local_file_dialog_with_filter(
                            "选择 SKILL.md 文件",
                            "Markdown Skill",
                            &["md"],
                        )
                        .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
                    })
                    .await
                    .ok()
                    .flatten()
                },
                |picked| Message::SkillHub(SkillHubMessage::LocalSkillPicked(picked)),
            ),
            SkillHubMessage::PickLocalSkillFolder => Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        pick_local_folder_dialog_with_title("选择包含 SKILL.md 的技能文件夹")
                    })
                    .await
                    .ok()
                    .flatten()
                },
                |picked| Message::SkillHub(SkillHubMessage::LocalSkillPicked(picked)),
            ),
            SkillHubMessage::LocalSkillPicked(Some(path)) => {
                let scope = self.state.skill_market.install_target;
                self.update_skill_hub(SkillHubMessage::ImportLocalPath { path, scope })
            }
            SkillHubMessage::LocalSkillPicked(None) => Task::none(),
            SkillHubMessage::SelectMarketSource(source_id) => {
                self.state.skill_market.active_source_id = source_id.clone();
                self.update_skill_hub(SkillHubMessage::LoadMarket {
                    source_id,
                    refresh: false,
                })
            }
            SkillHubMessage::LoadMarket { source_id, refresh } => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.skill_market.market_loading = true;
                self.state.skill_market.market_error = None;
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .get_skill_market_catalog(&source_id, refresh, workspace.as_deref())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::MarketLoaded(r)),
                )
            }
            SkillHubMessage::MarketLoaded(Ok(resp)) => {
                self.state.skill_market.market_loading = false;
                self.state.skill_market.market_error = None;
                self.state.skill_market.active_source_id = resp.source.id;
                self.state.skill_market.market_items = resp.items;
                Task::none()
            }
            SkillHubMessage::MarketLoaded(Err(err)) => {
                self.state.skill_market.market_loading = false;
                self.state.skill_market.market_error = Some(err);
                Task::none()
            }
            SkillHubMessage::MarketQueryChanged(q) => {
                self.state.skill_market.market_query = q.clone();
                self.state.skill_market.query = q;
                Task::none()
            }
            SkillHubMessage::QueryChanged(q) => {
                self.state.skill_market.query = q.clone();
                self.state.skill_market.market_query = q;
                Task::none()
            }
            SkillHubMessage::ToggleAddPanel => {
                self.state.skill_market.add_panel_open = !self.state.skill_market.add_panel_open;
                Task::none()
            }
            SkillHubMessage::SelectItem(sel) => {
                if sel.is_some() && self.state.skill_market.selected == sel {
                    self.state.skill_market.selected = None;
                    self.state.skill_market.expanded_preview = None;
                } else {
                    self.state.skill_market.expanded_preview = match &sel {
                        Some(SkillHubSelection::Skill(dir)) => Some(dir.clone()),
                        _ => None,
                    };
                    self.state.skill_market.selected = sel;
                }
                Task::none()
            }
            SkillHubMessage::RevealSkillDir(raw_path) => {
                let clean = strip_verbatim_prefix(raw_path.trim());
                let resolved = if let Some(rest) = clean
                    .strip_prefix("~/")
                    .or_else(|| clean.strip_prefix("~\\"))
                {
                    let home = std::env::var("HOME")
                        .or_else(|_| std::env::var("USERPROFILE"))
                        .unwrap_or_default();
                    if home.is_empty() {
                        std::path::PathBuf::from(&clean)
                    } else {
                        std::path::PathBuf::from(home).join(rest)
                    }
                } else {
                    let p = std::path::Path::new(&clean);
                    if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        let ws = self.state.active_workspace();
                        if ws.trim().is_empty() {
                            p.to_path_buf()
                        } else {
                            std::path::Path::new(&ws).join(p)
                        }
                    }
                };
                let target = if resolved.is_file() {
                    resolved.parent().unwrap_or(&resolved).to_path_buf()
                } else {
                    resolved
                };
                if target.exists() {
                    let norm = strip_verbatim_prefix(&target.to_string_lossy());
                    let _ = open_path_in_os(Path::new(&norm));
                    self.notify_toast(format!("已打开目录：{}", workspace_basename(&norm)), false)
                } else {
                    self.notify_toast(format!("目录不存在：{}", clean), true)
                }
            }
            SkillHubMessage::InstallMarketSkill(item) => {
                if self.state.skill_market.installing_slug.is_some() {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let scope = self.state.skill_market.install_target.as_str().to_owned();
                let ws = self.state.active_workspace();
                let workspace = (!ws.trim().is_empty()).then_some(ws);
                self.state.skill_market.installing_slug = Some(item.slug.clone());
                let slug = item.slug.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .install_market_skill(&item, &scope, workspace.as_deref())
                                .map(|_| format!("已安装技能 {slug}，对话中可直接调用"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::OpDone(r)),
                )
            }
            SkillHubMessage::ToggleAddSource => {
                self.state.skill_market.add_source_open = !self.state.skill_market.add_source_open;
                Task::none()
            }
            SkillHubMessage::NewSourceNameChanged(v) => {
                self.state.skill_market.new_source_name = v;
                Task::none()
            }
            SkillHubMessage::NewSourceUrlChanged(v) => {
                self.state.skill_market.new_source_url = v;
                Task::none()
            }
            SkillHubMessage::NewSourceBranchChanged(v) => {
                self.state.skill_market.new_source_branch = v;
                Task::none()
            }
            SkillHubMessage::SubmitAddSource => {
                let url = self.state.skill_market.new_source_url.trim().to_owned();
                if url.is_empty() {
                    return self.notify_toast("请填写 GitHub 或私有 Git 仓库地址", true);
                }
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let name = self.state.skill_market.new_source_name.trim().to_owned();
                let branch = self.state.skill_market.new_source_branch.trim().to_owned();
                self.state.skill_market.new_source_name.clear();
                self.state.skill_market.new_source_url.clear();
                self.state.skill_market.new_source_branch.clear();
                self.state.skill_market.add_source_open = false;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .add_skill_market_source(&name, &url, &branch)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::SourcesUpdated(r)),
                )
            }
            SkillHubMessage::RemoveSource(id) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .remove_skill_market_source(&id)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    |r| Message::SkillHub(SkillHubMessage::SourcesUpdated(r)),
                )
            }
            SkillHubMessage::SourcesUpdated(Ok(sources)) => {
                let newest = sources.last().map(|s| s.id.clone()).unwrap_or_default();
                self.state.skill_market.sources = sources;
                if !newest.is_empty() {
                    self.state.skill_market.active_source_id = newest.clone();
                    return Task::batch([
                        self.notify_toast("技能市场源已更新", false),
                        self.update_skill_hub(SkillHubMessage::LoadMarket {
                            source_id: newest,
                            refresh: true,
                        }),
                    ]);
                }
                self.notify_toast("技能市场源已更新", false)
            }
            SkillHubMessage::SourcesUpdated(Err(err)) => {
                self.notify_toast(format!("操作市场源失败：{err}"), true)
            }
            SkillHubMessage::OpDone(res) => {
                self.state.skill_market.installing_slug = None;
                match res {
                    Ok(msg) => Task::batch([
                        self.notify_toast(msg, false),
                        self.update_skill_hub(SkillHubMessage::LoadInstalled),
                    ]),
                    Err(err) => self.notify_toast(err, true),
                }
            }
        }
    }
}
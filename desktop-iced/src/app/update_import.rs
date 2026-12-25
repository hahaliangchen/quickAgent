//! Elm-architecture update handlers for external AI app import & review center.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use std::collections::HashSet;

fn toggle_set_id(set: &mut HashSet<String>, id: String) {
    if !set.remove(&id) {
        set.insert(id);
    }
}

fn seed_default_selection(ui: &mut ImportUiState, preview: &ImportPreview) {
    ui.selected_sessions = preview.sessions.iter()
        .filter(|s| s.conflict == ConflictStatus::New && preview.projects.iter().any(|p|
            p.exists_on_disk && p.conflict == ConflictStatus::New && p.path == s.workspace))
        .map(|s| s.id.clone()).collect();
    ui.selected_mcp = preview
        .mcp_servers
        .iter()
        .filter(|m| m.conflict == ConflictStatus::New)
        .map(|m| m.id.clone())
        .collect();
    ui.selected_projects = preview
        .projects
        .iter()
        .filter(|p| p.exists_on_disk && p.conflict == ConflictStatus::New)
        .map(|p| p.id.clone())
        .collect();
    ui.selected_rules = preview
        .rules
        .iter()
        .filter(|r| r.conflict == ConflictStatus::New)
        .map(|r| r.id.clone())
        .collect();
    ui.selected_skills = preview
        .skills
        .iter()
        .filter(|s| s.conflict == ConflictStatus::New)
        .map(|s| s.id.clone())
        .collect();
    ui.selected_hooks = preview.hooks.iter().map(|h| h.id.clone()).collect();
}

impl QuickAgentApp {
    pub(super) fn update_import(&mut self, msg: ImportMessage) -> Task<Message> {
        match msg {
            ImportMessage::LoadSources => {
                if self.state.import_ui.loading {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.import_ui.loading = true;
                self.state.import_ui.error = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.list_import_sources().map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Import(ImportMessage::SourcesLoaded(res)),
                )
            }
            ImportMessage::SourcesLoaded(Ok(resp)) => {
                let ui = &mut self.state.import_ui;
                ui.loading = false;
                ui.error = None;
                ui.sources = resp.sources;
                ui.pending_reviews = resp.pending_reviews;
                ui.pending_count = resp.pending_count;
                Task::none()
            }
            ImportMessage::SourcesLoaded(Err(err)) => {
                self.state.import_ui.loading = false;
                self.state.import_ui.error = Some(err);
                Task::none()
            }
            ImportMessage::OpenPreview(source) => {
                if self.state.import_ui.preview_loading.is_some() {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接，无法扫描外部配置", true);
                };
                self.state.import_ui.preview_loading = Some(source);
                self.state.import_ui.error = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .preview_import_source(source)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Import(ImportMessage::PreviewLoaded(res)),
                )
            }
            ImportMessage::PreviewLoaded(Ok(preview)) => {
                let ui = &mut self.state.import_ui;
                ui.preview_loading = None;
                seed_default_selection(ui, &preview);
                ui.preview = Some(preview);
                Task::none()
            }
            ImportMessage::PreviewLoaded(Err(err)) => {
                self.state.import_ui.preview_loading = None;
                self.notify_toast(format!("扫描外部应用失败：{err}"), true)
            }
            ImportMessage::ClosePreview => {
                if !self.state.import_ui.applying {
                    self.state.import_ui.preview = None;
                }
                Task::none()
            }
            ImportMessage::ToggleMcp(id) => {
                toggle_set_id(&mut self.state.import_ui.selected_mcp, id);
                Task::none()
            }
            ImportMessage::ToggleSession(id) => {
                toggle_set_id(&mut self.state.import_ui.selected_sessions, id);
                Task::none()
            }
            ImportMessage::ToggleProject(id) => {
                let ui = &mut self.state.import_ui;
                if let Some(preview) = &ui.preview
                    && let Some(project) = preview.projects.iter().find(|p| p.id == id && p.exists_on_disk)
                {
                    let sessions = preview.sessions.iter().filter(|s|
                        s.workspace == project.path && s.conflict != ConflictStatus::Exists);
                    let select = if project.conflict == ConflictStatus::New {
                        toggle_set_id(&mut ui.selected_projects, id.clone());
                        ui.selected_projects.contains(&id)
                    } else {
                        sessions.clone().any(|s| !ui.selected_sessions.contains(&s.id))
                    };
                    for session in sessions {
                        if select {
                            ui.selected_sessions.insert(session.id.clone());
                        } else {
                            ui.selected_sessions.remove(&session.id);
                        }
                    }
                }
                Task::none()
            }
            ImportMessage::ToggleRule(id) => {
                toggle_set_id(&mut self.state.import_ui.selected_rules, id);
                Task::none()
            }
            ImportMessage::ToggleSkill(id) => {
                toggle_set_id(&mut self.state.import_ui.selected_skills, id);
                Task::none()
            }
            ImportMessage::ToggleHook(id) => {
                toggle_set_id(&mut self.state.import_ui.selected_hooks, id);
                Task::none()
            }
            ImportMessage::SelectAllInPreview(select_all) => {
                let ui = &mut self.state.import_ui;
                if let Some(preview) = &ui.preview {
                    if select_all {
                        ui.selected_sessions = preview.sessions.iter()
                            .filter(|s| s.conflict != ConflictStatus::Exists)
                            .map(|s| s.id.clone()).collect();
                        ui.selected_mcp = preview
                            .mcp_servers
                            .iter()
                            .filter(|m| m.conflict == ConflictStatus::New)
                            .map(|m| m.id.clone())
                            .collect();
                        ui.selected_projects = preview
                            .projects
                            .iter()
                            .filter(|p| p.exists_on_disk && p.conflict == ConflictStatus::New)
                            .map(|p| p.id.clone())
                            .collect();
                        ui.selected_rules = preview
                            .rules
                            .iter()
                            .filter(|r| r.conflict != ConflictStatus::Exists)
                            .map(|r| r.id.clone())
                            .collect();
                        ui.selected_skills = preview
                            .skills
                            .iter()
                            .filter(|s| s.conflict == ConflictStatus::New)
                            .map(|s| s.id.clone())
                            .collect();
                        ui.selected_hooks = preview.hooks.iter().map(|h| h.id.clone()).collect();
                    } else {
                        ui.selected_mcp.clear();
                        ui.selected_projects.clear();
                        ui.selected_sessions.clear();
                        ui.selected_rules.clear();
                        ui.selected_skills.clear();
                        ui.selected_hooks.clear();
                    }
                }
                Task::none()
            }
            ImportMessage::ApplySelected => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let Some(preview) = self.state.import_ui.preview.as_ref() else {
                    return Task::none();
                };
                if self.state.import_ui.applying {
                    return Task::none();
                }
                let source = preview.source;
                let revision = preview.revision.clone();
                let selection = ImportSelection {
                    mcp_ids: self.state.import_ui.selected_mcp.iter().cloned().collect(),
                    session_ids: self.state.import_ui.selected_sessions.iter().cloned().collect(),
                    project_ids: self
                        .state
                        .import_ui
                        .selected_projects
                        .iter()
                        .cloned()
                        .collect(),
                    rule_ids: self
                        .state
                        .import_ui
                        .selected_rules
                        .iter()
                        .cloned()
                        .collect(),
                    skill_ids: self
                        .state
                        .import_ui
                        .selected_skills
                        .iter()
                        .cloned()
                        .collect(),
                    hook_ids: self
                        .state
                        .import_ui
                        .selected_hooks
                        .iter()
                        .cloned()
                        .collect(),
                };
                self.state.import_ui.applying = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .apply_import(source, &revision, &selection)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Import(ImportMessage::Applied(res)),
                )
            }
            ImportMessage::Applied(Ok(resp)) => {
                let ui = &mut self.state.import_ui;
                ui.applying = false;
                ui.preview = None;
                ui.pending_reviews = resp.pending_reviews;
                ui.pending_count = resp.pending_count;
                let r = &resp.report;
                let summary = format!(
                    "已导入：MCP {}、项目 {}、会话 {}、规则 {}、技能 {}（待审核 {}）",
                    r.mcp_imported,
                    r.projects_imported,
                    r.sessions_imported,
                    r.rules_imported,
                    r.skills_imported,
                    r.needs_attention_added
                );
                let mut tasks = vec![
                    self.notify_toast(summary, false),
                    self.update(Message::Import(ImportMessage::LoadSources)),
                ];
                if r.projects_imported > 0
                    && let Some(client) = self.state.client.clone()
                {
                    tasks.push(Task::perform(
                        async move { tokio::task::spawn_blocking(move || client.list_projects()).await },
                        |result| match result {
                            Ok(Ok(projects)) => Message::ProjectsRefreshed(projects),
                            _ => Message::Import(ImportMessage::LoadSources),
                        },
                    ));
                }
                if r.sessions_imported > 0 && let Some(client) = self.state.client.clone() {
                    tasks.push(Task::perform(
                        async move { tokio::task::spawn_blocking(move || client.list_tasks(super::SIDEBAR_TASK_LIMIT)).await },
                        |result| match result {
                            Ok(Ok(tasks)) => Message::TasksRefreshed(tasks),
                            _ => Message::Import(ImportMessage::LoadSources),
                        },
                    ));
                }
                if r.mcp_imported > 0 {
                    tasks.push(self.update(Message::LoadPluginsInventory));
                }
                Task::batch(tasks)
            }
            ImportMessage::Applied(Err(err)) => {
                self.state.import_ui.applying = false;
                self.notify_toast(format!("导入失败：{err}"), true)
            }
            ImportMessage::ReviewItem { review_id, approve } => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .review_import_item(&review_id, approve)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Import(ImportMessage::ReviewDone(res)),
                )
            }
            ImportMessage::ReviewDone(Ok(resp)) => {
                self.state.import_ui.pending_reviews = resp.pending_reviews;
                self.state.import_ui.pending_count = resp.pending_count;
                Task::batch([
                    self.notify_toast("审核状态已更新", false),
                    self.update(Message::LoadPluginsInventory),
                ])
            }
            ImportMessage::ReviewDone(Err(err)) => {
                self.notify_toast(format!("审核操作失败：{err}"), true)
            }
        }
    }
}

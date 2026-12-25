//! Chat project and session metadata, workspace selection, and model settings.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use serde_json::json;

impl QuickAgentApp {
    pub(super) fn update_chat(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::PinTask(tid, pinned) => {
                self.state.open_row_menu = None;
                if let Some(task) = self.state.tasks.iter_mut().find(|t| t.task_id == tid) {
                    task.pinned = pinned;
                    if pinned {
                        task.archived = false;
                    }
                }
                let toast = self.notify_toast(
                    if pinned { "已置顶此会话" } else { "已取消会话置顶" },
                    false,
                );
                let Some(client) = self.state.client.clone() else {
                    return toast;
                };
                let sync = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let _ = client.update_session(&tid, json!({ "pinned": pinned }));
                            client.list_tasks(super::SIDEBAR_TASK_LIMIT).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::TasksRefreshed,
                );
                Task::batch([toast, sync])
            }
            Message::ArchiveTask(tid, archived) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let _ = client.update_session(&tid, json!({ "archived": archived }));
                            client.list_tasks(super::SIDEBAR_TASK_LIMIT).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::TasksRefreshed,
                )
            }
            Message::ToggleTaskApp(tid, slot_id, add) => {
                if let Some(task) = self.state.tasks.iter_mut().find(|t| t.task_id == tid) {
                    if add {
                        if !task.apps.iter().any(|s| s == &slot_id) {
                            task.apps.push(slot_id.clone());
                        }
                    } else {
                        task.apps.retain(|s| s != &slot_id);
                    }
                }
                let toast = self.notify_toast(
                    if add { "已添加到当前软件" } else { "已从当前软件移出" },
                    false,
                );
                let Some(client) = self.state.client.clone() else {
                    return toast;
                };
                let body = if add {
                    json!({ "apps_add": [{ "slot_id": slot_id, "source": "manual", "added_by": "user" }] })
                } else {
                    json!({ "apps_remove": [slot_id] })
                };
                let sync = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let _ = client.update_session(&tid, body);
                            client.list_tasks(super::SIDEBAR_TASK_LIMIT).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::TasksRefreshed,
                );
                Task::batch([toast, sync])
            }
            Message::NewProjectPathChanged(v) => {
                self.state.new_project_path = v;
                Task::none()
            }
            Message::NewProjectTitleChanged(v) => {
                self.state.new_project_title = v;
                Task::none()
            }
            Message::AddProjectSubmit => {
                let path = self.state.new_project_path.trim().to_string();
                let title = self.state.new_project_title.trim().to_string();
                if path.is_empty() {
                    return self.notify_toast("请先选择或输入源文件夹路径", true);
                }
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let t = if title.is_empty() {
                                None
                            } else {
                                Some(title.as_str())
                            };
                            let created = client
                                .add_project(&path, t)
                                .map_err(|e| format!("{e:#}"))?;
                            let projects = client.list_projects().unwrap_or_else(|_| vec![created.clone()]);
                            Ok((created, projects))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("任务执行中断：{e}")))
                    },
                    Message::ProjectAdded,
                )
            }
            Message::ProjectAdded(result) => match result {
                Ok((created, projects)) => {
                    let display_title = if created.title.trim().is_empty() {
                        workspace_basename(&created.path)
                    } else {
                        created.title.clone()
                    };
                    self.state.projects = projects;
                    self.state.new_project_path.clear();
                    self.state.new_project_title.clear();
                    self.state.collapsed_projects.remove(&created.path);
                    self.state.selected_workspace = Some(created.path);
                    let reset = self.start_new_main_session(SidebarMode::Code);
                    self.state.workspace_menu_open = false;
                    self.state.active_modal = None;
                    self.persist_prefs();
                    Task::batch([
                        self.update(Message::LoadGit),
                        reset,
                        self.notify_toast(format!("已创建项目：{display_title}"), false),
                    ])
                }
                Err(err) => self.notify_toast(format!("创建项目失败：{err}"), true),
            },
            Message::ToggleWorkspaceMenu => {
                if self.state.sidebar_mode != SidebarMode::Code {
                    return Task::none();
                }
                self.state.workspace_menu_open = !self.state.workspace_menu_open;
                if self.state.workspace_menu_open {
                    self.state.model_menu_open = false;
                    self.state.perm_menu_open = false;
                }
                Task::none()
            }
            Message::OpenModelPicker(target) => {
                if self.state.model_picker.target == Some(target) {
                    self.state.model_picker.target = None;
                    self.state.model_menu_open = false;
                    self.state.code_chat.model_menu_open = false;
                    self.state.observer.model_menu_open = false;
                    return Task::none();
                }
                self.state.perm_menu_open = false;
                self.state.workspace_menu_open = false;
                self.state.code_chat.perm_menu_open = false;
                self.state.model_menu_open = target == ModelPickerTarget::Main;
                self.state.code_chat.model_menu_open = target == ModelPickerTarget::CodeChat;
                self.state.observer.model_menu_open = target == ModelPickerTarget::Observer;
                let initial_focus = match target {
                    ModelPickerTarget::Main | ModelPickerTarget::CodeChat => {
                        let target = if target == ModelPickerTarget::Main { PermissionTarget::Main } else { PermissionTarget::CodeChat };
                        let active = self.state.composer_generation(target);
                        (!active.model.is_empty()).then_some((active.provider, active.model))
                    }
                    ModelPickerTarget::Observer => {
                        let (prov, model, _, _) = self.state.resolved_observer_model_and_effort();
                        if !model.is_empty() {
                            Some((prov, model))
                        } else {
                            None
                        }
                    }
                };
                self.state.model_picker = ModelPickerPopoverState {
                    target: Some(target),
                    focused_model: initial_focus,
                };
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || client.get_settings().ok())
                            .await
                            .ok()
                            .flatten()
                    },
                    Message::SettingsSummaryRefreshed,
                )
            }
            Message::CloseModelPicker => {
                self.state.model_picker.target = None;
                self.state.model_menu_open = false;
                self.state.code_chat.model_menu_open = false;
                self.state.observer.model_menu_open = false;
                Task::none()
            }
            Message::FocusModelInPicker(provider, model) => {
                self.state.model_picker.focused_model = Some((provider, model));
                Task::none()
            }
            Message::CommitModelSelection {
                target,
                provider,
                model,
                effort,
            } => {
                self.state.model_picker.target = None;
                self.state.model_menu_open = false;
                self.state.code_chat.model_menu_open = false;
                self.state.observer.model_menu_open = false;

                match target {
                    ModelPickerTarget::Main | ModelPickerTarget::CodeChat => {
                        let target = if target == ModelPickerTarget::Main { PermissionTarget::Main } else { PermissionTarget::CodeChat };
                        let current = self.state.composer_generation(target);
                        let pick = self.with_model_selection(current, provider, model, effort);
                        self.save_chat_generation(target, pick, true)
                    }
                    ModelPickerTarget::Observer => {
                        let follow_main = model.is_empty();
                        let (next_p, next_m, next_eff) = if follow_main {
                            (None, None, None)
                        } else {
                            let resolved = if let Some(opt) = self
                                .state
                                .settings_summary
                                .as_ref()
                                .and_then(|s| s.find_model(&provider, &model))
                            {
                                resolve_effort(
                                    (!effort.is_empty()).then_some(effort.as_str()),
                                    &opt.reasoning_efforts,
                                    opt.default_effort.as_deref(),
                                )
                            } else {
                                effort.clone()
                            };
                            (
                                (!provider.is_empty()).then_some(provider),
                                Some(model),
                                (!resolved.is_empty()).then_some(resolved),
                            )
                        };
                        if let Some(st) = &mut self.state.observer.state {
                            st.config.provider = next_p.clone();
                            st.config.model = next_m.clone();
                            st.config.reasoning_effort = next_eff.clone();
                        }
                        let Some(client) = self.state.client.clone() else {
                            return Task::none();
                        };
                        let label = match (&next_m, &next_eff) {
                            (None, _) => "跟随主会话模型".to_string(),
                            (Some(m), Some(e)) => format!("{m} · {}", effort_word_zh(e)),
                            (Some(m), None) => m.clone(),
                        };
                        Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    client
                                        .patch_observer_config(json!({
                                            "provider": next_p,
                                            "model": next_m,
                                            "reasoning_effort": next_eff,
                                        }))
                                        .map(|_| format!("已切换观察者模型：{label}"))
                                        .map_err(|e| format!("{e:#}"))
                                })
                                .await
                                .unwrap_or_else(|e| Err(format!("{e}")))
                            },
                            Message::ObserverActionDone,
                        )
                    }
                }
            }
            Message::ToggleFastMode(target) => {
                match target {
                    ModelPickerTarget::Main | ModelPickerTarget::CodeChat => {
                        let target = if target == ModelPickerTarget::Main { PermissionTarget::Main } else { PermissionTarget::CodeChat };
                        let mut pick = self.state.composer_generation(target);
                        if !self.state.generation_capability(&pick).is_some_and(|model| model.fast_mode) {
                            return Task::none();
                        }
                        pick.fast = !pick.fast;
                        self.save_chat_generation(target, pick, false)
                    }
                    ModelPickerTarget::Observer => {
                        let next = !self
                            .state
                            .observer
                            .state
                            .as_ref()
                            .map(|s| s.config.fast_mode)
                            .unwrap_or(false);
                        if let Some(st) = &mut self.state.observer.state {
                            st.config.fast_mode = next;
                        }
                        let Some(client) = self.state.client.clone() else {
                            return Task::none();
                        };
                        Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    client
                                        .patch_observer_config(json!({ "fast_mode": next }))
                                        .map(|_| {
                                            if next {
                                                "已开启观察者请求加速".into()
                                            } else {
                                                "已关闭观察者请求加速".into()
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
                }
            }
            Message::SelectModel(provider, model) => {
                let mut pick = ChatGeneration::default();
                if let Some(settings) = &self.state.settings_summary {
                    pick.effort.clone_from(&settings.reasoning_effort);
                    pick.fast = settings.fast_mode;
                }
                let effort = std::mem::take(&mut pick.effort);
                let pick = self.with_model_selection(pick, provider, model, effort);
                self.save_generation_defaults(pick, true)
            }
            Message::ModelSaved { task_id, result } => {
                self.state.saving_models.remove(&task_id);
                match result {
                    Ok(task) => {
                        let message = format!("会话模型设置已保存：{}", task.model);
                        self.state.apply_saved_generation(task);
                        Task::batch([
                            self.notify_toast(message, false),
                            self.dispatch_queued(PermissionTarget::Main, 0, false),
                            self.dispatch_queued(PermissionTarget::CodeChat, 0, false),
                        ])
                    }
                    Err(err) => self.notify_toast(format!("无法保存会话模型设置：{err}"), true),
                }
            }
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }
}

//! Update handlers for SoulsMod Studio (魂游 Mod AI 工坊).

use crate::QuickAgentApp;
use crate::state::*;
use iced::Task;
use serde_json::json;

impl QuickAgentApp {
    pub(crate) fn update_soulsmod(&mut self, msg: SoulsModMessage) -> Task<Message> {
        match msg {
            SoulsModMessage::Enter => {
                self.state.active_dock = ActiveDock::SoulsMod;
                self.state.last_office_dock = Some(ActiveDock::SoulsMod);
                self.state.studio_home_slot = None;
                self.update_soulsmod(SoulsModMessage::RefreshState)
            }
            SoulsModMessage::RefreshState => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.soulsmod_studio.busy = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.soulsmod_get_state().map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::SoulsMod(SoulsModMessage::StateLoaded(r)),
                )
            }
            SoulsModMessage::StateLoaded(res) => {
                self.state.soulsmod_studio.busy = false;
                match res {
                    Ok(snap) => {
                        self.state.soulsmod_studio.last_error = None;
                        self.state.soulsmod_studio.sync_fields_from_snapshot(&snap);
                        self.state.soulsmod_studio.snapshot = Some(snap);
                    }
                    Err(e) => {
                        self.state.soulsmod_studio.last_error = Some(e);
                    }
                }
                Task::none()
            }
            SoulsModMessage::ActionPoll(res) => {
                self.state.soulsmod_studio.action_polling = false;
                let Ok(val) = res else {
                    return Task::none();
                };
                let mut should_refresh = false;
                let mut should_focus = false;
                if let Some(actions) = val["actions"].as_array() {
                    for act in actions {
                        let seq = act["seq"].as_u64().unwrap_or(0);
                        if seq > self.state.soulsmod_studio.action_seq {
                            self.state.soulsmod_studio.action_seq = seq;
                        }
                        should_refresh = true;
                        if act["payload"]["focus"].as_bool().unwrap_or(false) {
                            should_focus = true;
                        }
                    }
                }
                if should_focus {
                    self.state.active_dock = ActiveDock::SoulsMod;
                    self.state.last_office_dock = Some(ActiveDock::SoulsMod);
                    self.state.studio_home_slot = None;
                }
                if should_refresh {
                    self.update_soulsmod(SoulsModMessage::RefreshState)
                } else {
                    Task::none()
                }
            }
            SoulsModMessage::SetTab(tab) => {
                self.state.soulsmod_studio.active_tab = tab;
                Task::none()
            }
            SoulsModMessage::FieldChanged(field, val) => {
                let st = &mut self.state.soulsmod_studio;
                match field {
                    SoulsModField::VanillaDir => st.vanilla_dir = val,
                    SoulsModField::ModADir => st.mod_a_dir = val,
                    SoulsModField::ModBDir => st.mod_b_dir = val,
                    SoulsModField::OutputDir => st.output_dir = val,
                    SoulsModField::ToolsDir => st.tools_dir = val,
                    SoulsModField::ParamQuery => st.param_query = val,
                }
                Task::none()
            }
            SoulsModMessage::ConfigureAndScan => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let st = &mut self.state.soulsmod_studio;
                st.busy = true;
                st.last_error = None;
                st.status_text = "正在解析 regulation.bin、BND4 容器与 HKS 内存槽位…".into();
                let cfg_payload = json!({
                    "action": "configure",
                    "vanilla_dir": st.vanilla_dir,
                    "mod_a_dir": st.mod_a_dir,
                    "mod_b_dir": st.mod_b_dir,
                    "output_dir": st.output_dir,
                    "tools_dir": st.tools_dir,
                });
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .soulsmod_action(cfg_payload)
                                .and_then(|_| client.soulsmod_action(json!({ "action": "scan" })))
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::SoulsMod(SoulsModMessage::StateLoaded(r)),
                )
            }
            SoulsModMessage::InspectTable(table_name) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.soulsmod_studio.selected_table = Some(table_name.clone());
                // Find regulation.bin path from configured Mod A or Mod B
                let reg_path = find_configured_regulation(&self.state.soulsmod_studio);
                let Some(path) = reg_path else {
                    self.state.soulsmod_studio.last_error =
                        Some("未在 Mod A / Mod B 目录中找到 regulation.bin".into());
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .soulsmod_action(json!({
                                    "action": "inspect_regulation",
                                    "path": path,
                                    "table": table_name,
                                    "limit": 24,
                                }))
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::SoulsMod(SoulsModMessage::TableInspected(r)),
                )
            }
            SoulsModMessage::TableInspected(res) => {
                match res {
                    Ok(v) => {
                        self.state.soulsmod_studio.inspected_table = Some(v);
                        self.state.soulsmod_studio.last_error = None;
                    }
                    Err(e) => {
                        self.state.soulsmod_studio.last_error = Some(e);
                    }
                }
                Task::none()
            }
            SoulsModMessage::BuildPack => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.soulsmod_studio.busy = true;
                self.state.soulsmod_studio.last_error = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .soulsmod_action(json!({ "action": "build_pack", "prefer": "a" }))
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::SoulsMod(SoulsModMessage::PackBuilt(r)),
                )
            }
            SoulsModMessage::PackBuilt(res) => {
                self.state.soulsmod_studio.busy = false;
                match res {
                    Ok(v) => {
                        let out = v["output_mod_dir"].as_str().unwrap_or("");
                        self.state.soulsmod_studio.status_text =
                            format!("ModEngine2 整合包已生成：{out}");
                        self.state.soulsmod_studio.active_tab = "pipeline".into();
                        return self.update_soulsmod(SoulsModMessage::RefreshState);
                    }
                    Err(e) => {
                        self.state.soulsmod_studio.last_error = Some(e);
                    }
                }
                Task::none()
            }
        }
    }
}

fn find_configured_regulation(st: &SoulsModStudioState) -> Option<String> {
    for raw in [&st.mod_a_dir, &st.mod_b_dir, &st.vanilla_dir] {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let base = std::path::Path::new(trimmed);
        for candidate in [base.join("mod").join("regulation.bin"), base.join("regulation.bin")] {
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    None
}

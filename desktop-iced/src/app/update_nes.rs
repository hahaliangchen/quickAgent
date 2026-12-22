//! Update handlers for the built-in Pure-Rust NES/Famicom Retro Console (`红白机游戏机`).

use crate::QuickAgentApp;
use crate::kernel::{
    clean_http_error_message, open_path_in_os, pick_local_file_dialog_with_filter,
    sanitize_user_input_path, strip_verbatim_prefix,
};
use crate::state::{ActiveDock, Message, NesMessage};
use iced::Task;
use serde_json::{Value, json};
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn update_nes(&mut self, msg: NesMessage) -> Task<Message> {
        match msg {
            NesMessage::Enter(opt_path) => {
                self.state.active_dock = ActiveDock::Nes;
                self.state.nes_studio.error = None;
                self.refresh_nes_mobile_url();
                if let Some(path) = opt_path.filter(|s| !s.trim().is_empty()) {
                    return self.update_nes(NesMessage::LoadRomPath(path));
                }
                self.update_nes(NesMessage::RefreshState)
            }
            NesMessage::Exit => {
                // Release any locally held keys when leaving the console screen
                let mut tasks = Vec::new();
                if self.state.nes_studio.p1_local_mask != 0 {
                    self.state.nes_studio.p1_local_mask = 0;
                    tasks.push(self.send_nes_input_task(1, 0));
                }
                if self.state.nes_studio.p2_local_mask != 0 {
                    self.state.nes_studio.p2_local_mask = 0;
                    tasks.push(self.send_nes_input_task(2, 0));
                }
                self.state.active_dock = ActiveDock::Office;
                Task::batch(tasks)
            }
            NesMessage::RefreshState => {
                self.refresh_nes_mobile_url();
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.nes_studio.loading = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.nes_state().map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Nes(NesMessage::StateLoaded(res)),
                )
            }
            NesMessage::StateLoaded(res) => {
                self.state.nes_studio.loading = false;
                match res {
                    Ok(snap) => {
                        let loaded = snap.loaded;
                        self.state.nes_studio.snapshot = snap;
                        self.state.nes_studio.error = None;
                        if loaded {
                            return self.fetch_nes_frame_task();
                        }
                        self.state.nes_studio.frame_handle = None;
                        Task::none()
                    }
                    Err(err) => {
                        let clean = clean_http_error_message(&err);
                        self.state.nes_studio.error = Some(clean.clone());
                        self.notify_toast(format!("红白机操作失败：{clean}"), true)
                    }
                }
            }
            NesMessage::FrameTick => {
                if !self.state.nes_studio.snapshot.loaded || self.state.nes_studio.frame_in_flight {
                    return Task::none();
                }
                self.fetch_nes_frame_task()
            }
            NesMessage::FrameLoaded(res) => {
                self.state.nes_studio.frame_in_flight = false;
                if let Ok((seq, rgba)) = res
                    && rgba.len() == 256 * 240 * 4
                    && (seq != self.state.nes_studio.frame_seq
                        || self.state.nes_studio.frame_handle.is_none())
                {
                    self.state.nes_studio.frame_seq = seq;
                    self.state.nes_studio.frame_handle =
                        Some(iced::widget::image::Handle::from_rgba(256, 240, rgba));
                }
                Task::none()
            }
            NesMessage::LoadDemo => self.run_nes_action(json!({ "action": "load_demo" })),
            NesMessage::PickRom => Task::perform(
                async move {
                    tokio::task::spawn_blocking(|| {
                        pick_local_file_dialog_with_filter(
                            "选择红白机卡带 (.nes / .zip)",
                            "NES Cartridge",
                            &["nes", "zip"],
                        )
                        .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
                    })
                    .await
                    .ok()
                    .flatten()
                },
                |p| Message::Nes(NesMessage::RomPicked(p)),
            ),
            NesMessage::RomPicked(opt) => {
                if let Some(p) = opt {
                    return self.update_nes(NesMessage::LoadRomPath(p));
                }
                Task::none()
            }
            NesMessage::LoadRomPath(raw) => {
                let clean = sanitize_user_input_path(&raw);
                if clean.is_empty() {
                    let msg = "卡带路径为空，请选择有效的 .nes 或 .zip 卡带文件".to_string();
                    self.state.nes_studio.error = Some(msg.clone());
                    return self.notify_toast(msg, true);
                }
                self.run_nes_action(json!({ "action": "load_rom", "path": clean }))
            }
            NesMessage::UnloadRom => self.run_nes_action(json!({ "action": "unload" })),
            NesMessage::TogglePause => self.run_nes_action(json!({ "action": "toggle_pause" })),
            NesMessage::Reset { hard } => {
                self.run_nes_action(json!({ "action": "reset", "hard": hard }))
            }
            NesMessage::ToggleMute => {
                self.run_nes_action(json!({ "action": "set_options", "toggle_mute": true }))
            }
            NesMessage::ToggleFilter => {
                let next = if self.state.nes_studio.snapshot.filter == "ntsc" {
                    "pixellate"
                } else {
                    "ntsc"
                };
                self.run_nes_action(json!({ "action": "set_options", "filter": next }))
            }
            NesMessage::CycleSpeed => {
                let cur = self.state.nes_studio.snapshot.speed;
                let next = if cur < 1.25 {
                    1.5
                } else if cur < 1.75 {
                    2.0
                } else {
                    1.0
                };
                self.run_nes_action(json!({ "action": "set_options", "speed": next }))
            }
            NesMessage::SaveSlot(slot) => {
                self.run_nes_action(json!({ "action": "save_state", "slot": slot }))
            }
            NesMessage::LoadSlot(slot) => {
                self.run_nes_action(json!({ "action": "load_state", "slot": slot }))
            }
            NesMessage::KeyInput {
                player,
                bit,
                pressed,
            } => {
                let target = if player == 2 {
                    &mut self.state.nes_studio.p2_local_mask
                } else {
                    &mut self.state.nes_studio.p1_local_mask
                };
                let prev = *target;
                if pressed {
                    *target |= bit;
                } else {
                    *target &= !bit;
                }
                let next = *target;
                if next == prev {
                    return Task::none();
                }
                self.send_nes_input_task(player, next)
            }
            NesMessage::TapButton { player, bit } => {
                self.run_nes_action(json!({
                    "action": "press",
                    "player": player,
                    "mask": bit,
                    "frames": 10
                }))
            }
            NesMessage::CopyMobilePadUrl => {
                self.refresh_nes_mobile_url();
                let url = self.state.nes_studio.mobile_pad_url.clone();
                if url.is_empty() {
                    return self.notify_toast("本地内核尚未连接，暂无联机地址", true);
                }
                let copy = iced::clipboard::write::<Message>(url.clone());
                let toast = self.notify_toast(format!("已复制 2P 联机手柄链接：{url}"), false);
                Task::batch([copy, toast])
            }
            NesMessage::OpenMobilePadBrowser => {
                self.refresh_nes_mobile_url();
                let url = self.state.nes_studio.mobile_pad_url.clone();
                if !url.is_empty() {
                    let _ = open_path_in_os(Path::new(&url));
                }
                Task::none()
            }
            NesMessage::ClearError => {
                self.state.nes_studio.error = None;
                Task::none()
            }
        }
    }

    fn refresh_nes_mobile_url(&mut self) {
        if let Some(client) = self.state.client.as_ref() {
            self.state.nes_studio.mobile_pad_url = client.nes_mobile_pad_url();
        }
    }

    fn run_nes_action(&mut self, payload: Value) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            let msg = "本地内核尚未连接完成，请稍候片刻重试".to_string();
            self.state.nes_studio.error = Some(msg.clone());
            return self.notify_toast(msg, true);
        };
        self.state.nes_studio.loading = true;
        self.state.nes_studio.error = None;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client.nes_action(&payload).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            |res| Message::Nes(NesMessage::StateLoaded(res)),
        )
    }

    fn fetch_nes_frame_task(&mut self) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        self.state.nes_studio.frame_in_flight = true;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client.nes_frame_rgba().map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            |res| Message::Nes(NesMessage::FrameLoaded(res)),
        )
    }

    fn send_nes_input_task(&self, player: u8, mask: u16) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        Task::future(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = client.nes_send_input(player, "local", mask);
            })
            .await;
        })
        .discard()
    }
}

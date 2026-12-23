//! Update handlers for the built-in Pure-Rust NES/Famicom Retro Console (`红白机游戏机`).

use crate::QuickAgentApp;
use crate::kernel::{
    clean_http_error_message, open_path_in_os, pick_local_file_dialog_with_filter,
    pick_local_folder_dialog_with_title, sanitize_user_input_path, strip_verbatim_prefix,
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
                let lib_task = self.update_nes(NesMessage::RefreshLibrary);
                let main_task = if let Some(path) = opt_path.filter(|s| !s.trim().is_empty()) {
                    self.update_nes(NesMessage::LoadRomPath(path))
                } else {
                    self.update_nes(NesMessage::RefreshState)
                };
                Task::batch([main_task, lib_task])
            }
            NesMessage::Exit => {
                self.state.active_dock = ActiveDock::Office;
                self.state.studio_home_slot = None;
                self.update(Message::LoadOfficeRecents)
            }
            NesMessage::RefreshState => {
                self.refresh_nes_mobile_url();
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.nes_studio.loading = true;
                let state_task = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.nes_state().map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Nes(NesMessage::StateLoaded(res)),
                );
                if self.state.nes_studio.library_roms.is_empty()
                    && !self.state.nes_studio.library_loading
                {
                    let lib_task = self.update_nes(NesMessage::RefreshLibrary);
                    return Task::batch([state_task, lib_task]);
                }
                state_task
            }
            NesMessage::RefreshLibrary => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.nes_studio.library_loading = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.nes_library().map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Nes(NesMessage::LibraryLoaded(res)),
                )
            }
            NesMessage::LibraryLoaded(res) => {
                self.state.nes_studio.library_loading = false;
                match res {
                    Ok(lib) => {
                        let had_roms = !lib.roms.is_empty();
                        self.state.nes_studio.library_lower_names =
                            lib.roms.iter().map(|r| r.name.to_lowercase()).collect();
                        self.state.nes_studio.library_dir = lib.dir;
                        self.state.nes_studio.library_gba_dir = lib.gba_dir;
                        self.state.nes_studio.library_arcade_dir = lib.arcade_dir;
                        self.state.nes_studio.library_roms = lib.roms;
                        self.state.nes_studio.library_page = 0;
                        if had_roms && !self.state.nes_studio.library_user_toggled {
                            self.state.nes_studio.library_open = true;
                        }
                        Task::none()
                    }
                    Err(err) => {
                        let clean = clean_http_error_message(&err);
                        self.state.nes_studio.error = Some(clean.clone());
                        self.notify_toast(format!("加载卡带库失败：{clean}"), true)
                    }
                }
            }
            NesMessage::PickLibraryDir => Task::perform(
                async move {
                    tokio::task::spawn_blocking(|| {
                        pick_local_folder_dialog_with_title("选择 FC / GBA / 街机 ROM 文件夹")
                            .map(|p| strip_verbatim_prefix(&p))
                    })
                    .await
                    .ok()
                    .flatten()
                },
                |dir| Message::Nes(NesMessage::LibraryDirPicked(dir)),
            ),
            NesMessage::LibraryDirPicked(opt) => {
                if let Some(dir) = opt {
                    return self.update_nes(NesMessage::SetLibraryDir(dir));
                }
                Task::none()
            }
            NesMessage::SetLibraryDir(raw) => {
                let clean = sanitize_user_input_path(&raw);
                if clean.is_empty() {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接完成，请稍候片刻重试", true);
                };
                self.state.nes_studio.library_loading = true;
                self.state.nes_studio.library_open = true;
                self.state.nes_studio.library_user_toggled = true;
                self.state.nes_studio.error = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.nes_set_library_dir(&clean).map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Nes(NesMessage::LibraryLoaded(res)),
                )
            }
            NesMessage::ToggleLibraryDrawer => {
                self.state.nes_studio.library_user_toggled = true;
                if self.state.nes_studio.cinema_mode {
                    self.state.nes_studio.cinema_mode = false;
                    self.state.nes_studio.library_open = true;
                } else {
                    self.state.nes_studio.library_open = !self.state.nes_studio.library_open;
                }
                if self.state.nes_studio.library_open
                    && self.state.nes_studio.library_roms.is_empty()
                    && !self.state.nes_studio.library_loading
                {
                    return self.update_nes(NesMessage::RefreshLibrary);
                }
                Task::none()
            }
            NesMessage::ToggleCinemaMode => {
                self.state.nes_studio.cinema_mode = !self.state.nes_studio.cinema_mode;
                Task::none()
            }
            NesMessage::ToggleEasyCombo => {
                self.state.nes_studio.easy_combo_mode = !self.state.nes_studio.easy_combo_mode;
                let kb = &self.state.nes_studio.keybinds;
                let k1 = crate::state::NesKeyBindings::short_label(&kb.combo_hurricane);
                let k2 = crate::state::NesKeyBindings::short_label(&kb.combo_knee);
                let k3 = crate::state::NesKeyBindings::short_label(&kb.combo_uppercut);
                let k4 = crate::state::NesKeyBindings::short_label(&kb.combo_jump);
                let snap = &self.state.nes_studio.snapshot;
                let msg = if self.state.nes_studio.easy_combo_mode {
                    if snap.loaded && snap.system == "arcade" {
                        let lower = snap.rom_name.to_ascii_lowercase();
                        let rn = &snap.rom_name;
                        if lower.contains("kof") || lower.contains("kf2k") || rn.contains("拳皇") {
                            format!("已开启一键必杀：{k1}=八稚女 · {k2}=大蛇薙 · {k3}=葵花三段 · {k4}=ABC爆气")
                        } else if lower.contains("kov")
                            || lower.contains("orleg")
                            || lower.contains("dino")
                            || lower.contains("wof")
                            || lower.contains("captcomm")
                            || lower.contains("knights")
                            || rn.contains("三国战纪")
                            || rn.contains("恐龙快打")
                            || rn.contains("名将")
                            || rn.contains("吞食天地")
                        {
                            format!("已开启一键必杀：{k1}=A+B保险 · {k2}=跑攻 · {k3}=切道具 · {k4}=用道具")
                        } else {
                            format!("已开启一键必杀：{k1}=波动拳 · {k2}=升龙拳 · {k3}=A+B保险 · {k4}=投币")
                        }
                    } else {
                        format!("已开启简易绝招：{k1}=旋风脚 · {k2}=大点炮(飞膝) · {k3}=升龙拳 · {k4}=跳")
                    }
                } else {
                    "已关闭一键必杀（P 恢复暂停键）".into()
                };
                self.notify_toast(msg, false)
            }
            NesMessage::ToggleEditKeybinds => {
                self.state.nes_studio.editing_keybinds = !self.state.nes_studio.editing_keybinds;
                self.state.nes_studio.rebinding_action = None;
                Task::none()
            }
            NesMessage::StartRebind(slot) => {
                self.state.nes_studio.editing_keybinds = true;
                self.state.nes_studio.rebinding_action = Some(slot.clone());
                let title = crate::state::NesKeyBindings::slot_title(&slot);
                self.notify_toast(format!("请按下要绑定到「{title}」的键盘按键（Esc 取消）"), false)
            }
            NesMessage::ResetKeybinds => {
                self.state.nes_studio.keybinds = crate::state::NesKeyBindings::default();
                self.state.nes_studio.keybinds.save_to_disk();
                self.state.nes_studio.rebinding_action = None;
                self.notify_toast("已恢复默认手柄键位", false)
            }
            NesMessage::TriggerMacro(name) => {
                if !self.state.nes_studio.snapshot.loaded || self.state.nes_studio.snapshot.paused {
                    return Task::none();
                }
                if let Some(client) = self.state.client.as_ref()
                    && client.nes_trigger_macro_direct(&name)
                {
                    return Task::none();
                }
                self.run_nes_action(json!({ "action": "macro", "name": name }))
            }
            NesMessage::RawKey {
                code,
                pressed,
                repeat,
            } => {
                // 1. Interactive keybinding capture mode
                if let Some(slot) = self.state.nes_studio.rebinding_action.clone() {
                    if !pressed || repeat {
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case("Escape") {
                        self.state.nes_studio.rebinding_action = None;
                        return self.notify_toast("已取消改键", false);
                    }
                    if self.state.nes_studio.keybinds.set_slot(&slot, code.clone()) {
                        self.state.nes_studio.keybinds.save_to_disk();
                        self.state.nes_studio.rebinding_action = None;
                        let title = crate::state::NesKeyBindings::slot_title(&slot);
                        let lbl = crate::state::NesKeyBindings::short_label(&code);
                        return self.notify_toast(format!("已将「{title}」设为 {lbl}"), false);
                    }
                    self.state.nes_studio.rebinding_action = None;
                    return Task::none();
                }

                use crate::state::{
                    NES_BTN_A, NES_BTN_B, NES_BTN_COIN, NES_BTN_DOWN, NES_BTN_L, NES_BTN_LEFT,
                    NES_BTN_R, NES_BTN_RIGHT, NES_BTN_SELECT, NES_BTN_START, NES_BTN_TURBO_A,
                    NES_BTN_TURBO_B, NES_BTN_UP, NES_BTN_X, NES_BTN_Y,
                };
                let sys = self.state.nes_studio.snapshot.system.as_str();
                let is_gba = self.state.nes_studio.snapshot.loaded && sys == "gba";
                let is_arcade = self.state.nes_studio.snapshot.loaded && sys == "arcade";
                let easy = self.state.nes_studio.easy_combo_mode && !is_gba;
                let kb = self.state.nes_studio.keybinds.clone();

                // 2. Easy-Combo / Arcade One-Key Special triggers
                if easy {
                    let (m_hurr, m_knee, m_upper, m_jump) = if is_arcade {
                        let lower = self.state.nes_studio.snapshot.rom_name.to_ascii_lowercase();
                        let rn = &self.state.nes_studio.snapshot.rom_name;
                        if lower.contains("kof") || lower.contains("kf2k") || rn.contains("拳皇") {
                            ("kof_maiden", "kof_orochinagi", "kof_aoi_hana", "kof_max")
                        } else if lower.contains("kov")
                            || lower.contains("orleg")
                            || lower.contains("dino")
                            || lower.contains("wof")
                            || lower.contains("captcomm")
                            || lower.contains("knights")
                            || rn.contains("三国战纪")
                            || rn.contains("恐龙快打")
                            || rn.contains("名将")
                            || rn.contains("吞食天地")
                        {
                            ("kov_burst", "kov_dash_atk", "kov_item_next", "kov_item_use")
                        } else {
                            ("sf_hadouken", "sf_shoryuken", "kov_burst", "arcade_coin")
                        }
                    } else {
                        ("hurricane", "hyper_knee", "hyper_uppercut", "jump")
                    };
                    if code.eq_ignore_ascii_case(&kb.combo_hurricane) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro(m_hurr.into()));
                        }
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case(&kb.combo_knee) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro(m_knee.into()));
                        }
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case(&kb.combo_uppercut) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro(m_upper.into()));
                        }
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case(&kb.combo_jump) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro(m_jump.into()));
                        }
                        return Task::none();
                    }
                }

                // 3. P1 custom-bound buttons (on Arcade, turbo_b/turbo_a map to C/D and coin maps to Coin)
                let p1_bit: Option<u16> = if code.eq_ignore_ascii_case(&kb.up) {
                    Some(NES_BTN_UP)
                } else if code.eq_ignore_ascii_case(&kb.down) {
                    Some(NES_BTN_DOWN)
                } else if code.eq_ignore_ascii_case(&kb.left) {
                    Some(NES_BTN_LEFT)
                } else if code.eq_ignore_ascii_case(&kb.right) {
                    Some(NES_BTN_RIGHT)
                } else if code.eq_ignore_ascii_case(&kb.b) {
                    Some(NES_BTN_B)
                } else if code.eq_ignore_ascii_case(&kb.a) {
                    Some(NES_BTN_A)
                } else if code.eq_ignore_ascii_case(&kb.turbo_b) {
                    Some(if is_arcade { NES_BTN_Y } else { NES_BTN_TURBO_B })
                } else if code.eq_ignore_ascii_case(&kb.turbo_a) {
                    Some(if is_arcade { NES_BTN_X } else { NES_BTN_TURBO_A })
                } else if code.eq_ignore_ascii_case(&kb.l) {
                    Some(NES_BTN_L)
                } else if code.eq_ignore_ascii_case(&kb.r) {
                    Some(NES_BTN_R)
                } else if code.eq_ignore_ascii_case(&kb.coin) {
                    Some(if is_arcade { NES_BTN_COIN } else { NES_BTN_SELECT })
                } else if code.eq_ignore_ascii_case(&kb.select) {
                    Some(NES_BTN_SELECT)
                } else if code.eq_ignore_ascii_case(&kb.start) {
                    Some(NES_BTN_START)
                } else if !kb.is_bound_anywhere(&code) {
                    // Secondary ergonomic defaults when unbound
                    match code.as_str() {
                        "KeyZ" => Some(NES_BTN_B),
                        "KeyX" => Some(NES_BTN_A),
                        "ShiftRight" => Some(if is_arcade { NES_BTN_COIN } else { NES_BTN_SELECT }),
                        "KeyV" => Some(NES_BTN_SELECT),
                        "Space" => Some(NES_BTN_START),
                        _ => None,
                    }
                } else {
                    None
                };

                if let Some(bit) = p1_bit {
                    return self.update_nes(NesMessage::KeyInput {
                        player: 1,
                        bit,
                        pressed,
                    });
                }

                // 4. P2 arrows & , / .
                let p2_bit: Option<u16> = match code.as_str() {
                    "ArrowUp" => Some(NES_BTN_UP),
                    "ArrowDown" => Some(NES_BTN_DOWN),
                    "ArrowLeft" => Some(NES_BTN_LEFT),
                    "ArrowRight" => Some(NES_BTN_RIGHT),
                    "Comma" => Some(NES_BTN_B),
                    "Period" => Some(NES_BTN_A),
                    _ => None,
                };
                if let Some(bit) = p2_bit {
                    return self.update_nes(NesMessage::KeyInput {
                        player: 2,
                        bit,
                        pressed,
                    });
                }

                // 5. Pause (P) & Mute (M) shortcuts when not occupied by an active binding
                if pressed && !repeat {
                    if code == "KeyM" {
                        return self.update_nes(NesMessage::ToggleMute);
                    }
                    if code == "KeyP" && self.state.nes_studio.snapshot.netplay.mode != "guest" {
                        return self.update_nes(NesMessage::TogglePause);
                    }
                }
                Task::none()
            }
            NesMessage::NetplayPoll => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                if client.is_embedded() {
                    if let Ok(snap) = client.nes_state() {
                        self.state.nes_studio.snapshot = snap;
                    }
                    return Task::none();
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client.nes_state().map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| Message::Nes(NesMessage::NetplaySilentLoaded(res)),
                )
            }
            NesMessage::NetplaySilentLoaded(res) => {
                if let Ok(snap) = res {
                    self.state.nes_studio.snapshot = snap;
                }
                Task::none()
            }
            NesMessage::NetplayHostPinChanged(v) => {
                self.state.nes_studio.netplay_host_pin = v
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(6)
                    .collect();
                Task::none()
            }
            NesMessage::NetplayHostPortChanged(v) => {
                self.state.nes_studio.netplay_host_port =
                    v.chars().filter(|c| c.is_ascii_digit()).take(5).collect();
                Task::none()
            }
            NesMessage::NetplayStartHost => {
                let port: u16 = self
                    .state
                    .nes_studio
                    .netplay_host_port
                    .trim()
                    .parse::<u16>()
                    .unwrap_or(0);
                let pin = self.state.nes_studio.netplay_host_pin.trim().to_owned();
                let mut payload = json!({ "action": "netplay_start", "port": port });
                if !pin.is_empty() {
                    payload["pin"] = json!(pin);
                }
                self.run_nes_action(payload)
            }
            NesMessage::NetplayStopHost => {
                self.run_nes_action(json!({ "action": "netplay_stop" }))
            }
            NesMessage::NetplayAssignSeat { target, seat } => self.run_nes_action(json!({
                "action": "netplay_assign_seat",
                "target": target,
                "seat": seat,
            })),
            NesMessage::NetplayToggleJoinForm => {
                self.state.nes_studio.netplay_join_open = !self.state.nes_studio.netplay_join_open;
                if self.state.nes_studio.netplay_join_open && self.state.nes_studio.cinema_mode {
                    self.state.nes_studio.cinema_mode = false;
                }
                Task::none()
            }
            NesMessage::NetplayJoinAddrChanged(v) => {
                self.state.nes_studio.netplay_join_addr = v;
                Task::none()
            }
            NesMessage::NetplayJoinPinChanged(v) => {
                self.state.nes_studio.netplay_join_pin = v
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(6)
                    .collect();
                Task::none()
            }
            NesMessage::NetplayNickChanged(v) => {
                self.state.nes_studio.netplay_nick = v.chars().take(24).collect();
                Task::none()
            }
            NesMessage::NetplayJoin => {
                let addr = self.state.nes_studio.netplay_join_addr.trim().to_owned();
                if addr.is_empty() {
                    let msg = "请输入房主联机地址（例如 10.10.10.120:49321）".to_string();
                    self.state.nes_studio.error = Some(msg.clone());
                    return self.notify_toast(msg, true);
                }
                let pin = self.state.nes_studio.netplay_join_pin.trim().to_owned();
                let nick = self.state.nes_studio.netplay_nick.trim().to_owned();
                let mut payload = json!({ "action": "netplay_join", "addr": addr });
                if !pin.is_empty() {
                    payload["pin"] = json!(pin);
                }
                if !nick.is_empty() {
                    payload["name"] = json!(nick);
                }
                self.state.nes_studio.netplay_join_open = false;
                Task::batch([
                    iced::widget::operation::focus(iced::widget::Id::new("nes-stage-unfocus")),
                    self.run_nes_action(payload),
                ])
            }
            NesMessage::NetplayLeave => {
                self.state.nes_studio.frame_handle = None;
                self.state.nes_studio.frame_strips.clear();
                self.state.nes_studio.frame_size = (0, 0);
                self.run_nes_action(json!({ "action": "netplay_leave" }))
            }
            NesMessage::NetplayRequestSeat(seat) => {
                self.run_nes_action(json!({ "action": "netplay_request_seat", "seat": seat }))
            }
            NesMessage::NetplayCopyText { text, label } => {
                let copy = iced::clipboard::write::<Message>(text.clone());
                let toast = self.notify_toast(format!("已复制{label}：{text}"), false);
                Task::batch([copy, toast])
            }
            NesMessage::NetplayOpenUrl(url) => {
                if !url.trim().is_empty() {
                    let _ = open_path_in_os(Path::new(&url));
                }
                Task::none()
            }
            NesMessage::LibraryQueryChanged(q) => {
                self.state.nes_studio.library_query = q;
                self.state.nes_studio.library_page = 0;
                Task::none()
            }
            NesMessage::ToggleLibraryOnlySaved => {
                self.state.nes_studio.library_only_saved =
                    !self.state.nes_studio.library_only_saved;
                self.state.nes_studio.library_page = 0;
                Task::none()
            }
            NesMessage::SetLibrarySystemFilter(sys) => {
                self.state.nes_studio.library_system_filter = sys;
                self.state.nes_studio.library_page = 0;
                Task::none()
            }
            NesMessage::LibraryPage(page) => {
                self.state.nes_studio.library_page = page;
                Task::none()
            }
            NesMessage::StateLoaded(res) => {
                self.state.nes_studio.loading = false;
                match res {
                    Ok(snap) => {
                        let loaded = snap.loaded;
                        let is_dd = snap.system == "nes"
                            && (snap.rom_name.contains("双截龙")
                                || snap.rom_name.to_ascii_lowercase().contains("double dragon"));
                        if loaded && (is_dd || snap.system == "arcade") {
                            self.state.nes_studio.easy_combo_mode = true;
                        }
                        self.state.nes_studio.snapshot = snap;
                        self.state.nes_studio.error = None;
                        if loaded {
                            return self.fetch_nes_frame_task();
                        }
                        self.state.nes_studio.frame_handle = None;
                        self.state.nes_studio.frame_strips.clear();
                        self.state.nes_studio.frame_size = (0, 0);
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
                let is_guest = self.state.nes_studio.snapshot.netplay.mode == "guest";
                if !self.state.nes_studio.snapshot.loaded && !is_guest {
                    return Task::none();
                }
                if let Some(client) = self.state.client.as_ref()
                    && let Some(opt_frame) =
                        client.nes_latest_frame_direct(self.state.nes_studio.frame_seq)
                {
                    if let Some((seq, w, h, rgba)) = opt_frame {
                        self.set_nes_frame_rgba(seq, w, h, rgba.as_ref());
                    }
                    return Task::none();
                }
                if self.state.nes_studio.frame_in_flight {
                    return Task::none();
                }
                self.fetch_nes_frame_task()
            }
            NesMessage::FrameLoaded(res) => {
                self.state.nes_studio.frame_in_flight = false;
                if let Ok((seq, w, h, rgba)) = res
                    && rgba.len() == (w as usize) * (h as usize) * 4
                    && (seq != self.state.nes_studio.frame_seq
                        || self.state.nes_studio.frame_handle.is_none())
                {
                    self.set_nes_frame_rgba(seq, w, h, &rgba);
                }
                Task::none()
            }
            NesMessage::LoadDemo => Task::batch([
                iced::widget::operation::focus(iced::widget::Id::new("nes-stage-unfocus")),
                self.run_nes_action(json!({ "action": "load_demo" })),
            ]),
            NesMessage::PickRom => Task::perform(
                async move {
                    tokio::task::spawn_blocking(|| {
                        pick_local_file_dialog_with_filter(
                            "选择 FC / GBA / 街机 ROM (.nes / .gba / .zip)",
                            "Retro Cartridge",
                            &[],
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
                    let msg = "卡带路径为空，请选择有效的 .nes / .zip 或无后缀 iNES 卡带文件".to_string();
                    self.state.nes_studio.error = Some(msg.clone());
                    return self.notify_toast(msg, true);
                }
                Task::batch([
                    iced::widget::operation::focus(iced::widget::Id::new("nes-stage-unfocus")),
                    self.run_nes_action(json!({ "action": "load_rom", "path": clean })),
                ])
            }
            NesMessage::UnloadRom => {
                self.state.nes_auto_paused_on_leave = false;
                self.run_nes_action(json!({ "action": "unload" }))
            }
            NesMessage::TogglePause => {
                if self.state.nes_studio.snapshot.netplay.mode == "guest" {
                    return self.notify_toast("联机访客模式下由房主控制暂停", false);
                }
                self.state.nes_auto_paused_on_leave = false;
                self.run_nes_action(json!({ "action": "toggle_pause" }))
            }
            NesMessage::Reset { hard } => {
                if self.state.nes_studio.snapshot.netplay.mode == "guest" {
                    return self.notify_toast("联机访客模式下由房主控制复位", false);
                }
                self.run_nes_action(json!({ "action": "reset", "hard": hard }))
            }
            NesMessage::ToggleMute => {
                self.run_nes_action(json!({ "action": "set_options", "toggle_mute": true }))
            }
            NesMessage::ToggleFilter => {
                let is_guest = self.state.nes_studio.snapshot.netplay.mode == "guest";
                let is_nes = !self.state.nes_studio.snapshot.loaded
                    || self.state.nes_studio.snapshot.system == "nes";
                let cur = self.state.nes_studio.snapshot.filter.as_str();
                let next = if !is_nes || is_guest {
                    if cur == "xbrz4x" {
                        "pixellate"
                    } else {
                        "xbrz4x"
                    }
                } else {
                    match cur {
                        "pixellate" => "xbrz4x",
                        "xbrz4x" => "ntsc",
                        _ => "pixellate",
                    }
                };
                self.run_nes_action(json!({ "action": "set_options", "filter": next }))
            }
            NesMessage::CycleSpeed => {
                if self.state.nes_studio.snapshot.netplay.mode == "guest" {
                    return self.notify_toast("联机访客模式下由房主控制运行倍速", false);
                }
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
                if self.state.nes_studio.snapshot.netplay.mode == "guest" {
                    return self.notify_toast("联机访客模式下由房主保存/读取即时存档", false);
                }
                let save_task = self.run_nes_action(json!({ "action": "save_state", "slot": slot }));
                if !self.state.nes_studio.library_roms.is_empty() {
                    let lib_task = self.update_nes(NesMessage::RefreshLibrary);
                    return Task::batch([save_task, lib_task]);
                }
                save_task
            }
            NesMessage::LoadSlot(slot) => {
                if self.state.nes_studio.snapshot.netplay.mode == "guest" {
                    return self.notify_toast("联机访客模式下由房主保存/读取即时存档", false);
                }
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

    pub(super) fn on_leave_nes_dock(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        if self.state.nes_studio.p1_local_mask != 0 {
            self.state.nes_studio.p1_local_mask = 0;
            tasks.push(self.send_nes_input_task(1, 0));
        }
        if self.state.nes_studio.p2_local_mask != 0 {
            self.state.nes_studio.p2_local_mask = 0;
            tasks.push(self.send_nes_input_task(2, 0));
        }
        let is_guest = self.state.nes_studio.snapshot.netplay.mode == "guest";
        let has_remote_peers = self.state.nes_studio.snapshot.netplay.mode == "host"
            && !self.state.nes_studio.snapshot.netplay.peers.is_empty();
        if !is_guest
            && !has_remote_peers
            && self.state.nes_studio.snapshot.loaded
            && !self.state.nes_studio.snapshot.paused
        {
            self.state.nes_auto_paused_on_leave = true;
            tasks.push(self.run_nes_action(json!({ "action": "pause", "paused": true })));
        }
        Task::batch(tasks)
    }

    pub(super) fn on_enter_nes_dock(&mut self) -> Task<Message> {
        if self.state.nes_auto_paused_on_leave {
            self.state.nes_auto_paused_on_leave = false;
            if self.state.nes_studio.snapshot.loaded && self.state.nes_studio.snapshot.paused {
                return self.run_nes_action(json!({ "action": "pause", "paused": false }));
            }
        }
        Task::none()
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

    fn set_nes_frame_rgba(&mut self, seq: u64, w: u32, h: u32, rgba: &[u8]) {
        // `iced_wgpu` switches to async background worker upload for textures >= 2 MiB
        // (`MAX_SYNC_SIZE`), returning `None` for the current frame and causing black-screen
        // flicker at 60 FPS. Splitting >= 1.8 MiB frames (FC 4x 3.93 MiB, GBA 4x 2.46 MiB,
        // Arcade 4x up to 6.4 MiB) into N horizontal strips keeps EVERY strip strictly below
        // 2 MiB so all strips upload synchronously in the same frame with full 4x sharpness!
        const MAX_STRIP_BYTES: usize = 1_800_000;
        let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if w == 0 || h == 0 || rgba.len() < expected {
            return;
        }
        self.state.nes_studio.frame_seq = seq;
        self.state.nes_studio.frame_size = (w, h);
        let row_bytes = (w as usize).saturating_mul(4);
        if expected >= MAX_STRIP_BYTES && h >= 2 && row_bytes > 0 {
            let rows_per_strip = (MAX_STRIP_BYTES / row_bytes).max(1) as u32;
            let mut strips = Vec::new();
            let mut y = 0u32;
            while y < h {
                let sh = rows_per_strip.min(h - y);
                let start = (y as usize) * row_bytes;
                let end = start + (sh as usize) * row_bytes;
                strips.push((
                    iced::widget::image::Handle::from_rgba(w, sh, rgba[start..end].to_vec()),
                    sh,
                ));
                y += sh;
            }
            self.state.nes_studio.frame_handle = strips.first().map(|(hdl, _)| hdl.clone());
            self.state.nes_studio.frame_strips = strips;
        } else {
            let hdl = iced::widget::image::Handle::from_rgba(w, h, rgba[..expected].to_vec());
            self.state.nes_studio.frame_handle = Some(hdl);
            self.state.nes_studio.frame_strips.clear();
        }
    }

    fn fetch_nes_frame_task(&mut self) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        if let Some(opt_frame) = client.nes_latest_frame_direct(0) {
            if let Some((seq, w, h, rgba)) = opt_frame {
                self.set_nes_frame_rgba(seq, w, h, rgba.as_ref());
            }
            return Task::none();
        }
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
        if client.nes_set_input_direct(player, "local", mask) {
            return Task::none();
        }
        Task::future(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = client.nes_send_input(player, "local", mask);
            })
            .await;
        })
        .discard()
    }
}

#[cfg(test)]
mod tests {
    use crate::QuickAgentApp;
    use crate::state::{ActiveDock, Message};

    #[test]
    fn office_dock_remembers_running_nes_and_resumes_without_losing_state() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);

        // 0. Fresh boot has NO running office apps (built-in PDF demo must not hijack Office dock!)
        assert!(
            app.state.running_office_apps().is_empty(),
            "fresh boot must not report built-in demo PDF as running: {:?}",
            app.state.running_office_apps()
        );
        let _ = app.update(Message::SelectOfficeDockSmart);
        assert_eq!(
            app.state.active_dock,
            ActiveDock::Office,
            "clicking Office dock on fresh boot must open the 9-app Hub, not PDF"
        );

        // 1. Clicking NES card on the 9-app Hub enters the console directly (no extra landing page)
        let _ = app.update(Message::OpenStudioHome("nes".into()));
        assert_eq!(app.state.active_dock, ActiveDock::Nes);
        assert_eq!(app.state.last_office_dock, Some(ActiveDock::Nes));

        // Simulate an active running cartridge
        app.state.nes_studio.snapshot.loaded = true;
        app.state.nes_studio.snapshot.paused = false;
        app.state.nes_studio.snapshot.rom_name = "松鼠大作战2 (简)".into();

        // 2. Switch to Home to chat/work -> auto-pauses NES and remembers last_office_dock
        let _ = app.update(Message::SelectDock(ActiveDock::Home));
        assert_eq!(app.state.active_dock, ActiveDock::Home);
        assert_eq!(app.state.last_office_dock, Some(ActiveDock::Nes));
        assert!(app.state.nes_auto_paused_on_leave);

        // 3. Click Office Studio dock icon from Home -> returns straight to NES game!
        app.state.nes_studio.snapshot.paused = true;
        let _ = app.update(Message::SelectOfficeDockSmart);
        assert_eq!(app.state.active_dock, ActiveDock::Nes);
        assert!(!app.state.nes_auto_paused_on_leave);

        // 4. Clicking Office Studio dock icon while ALREADY in NES -> shows 9-app Hub with running chip
        let _ = app.update(Message::SelectOfficeDockSmart);
        assert_eq!(app.state.active_dock, ActiveDock::Office);
        let running = app.state.running_office_apps();
        assert!(
            running
                .iter()
                .any(|(d, _, _, detail)| *d == ActiveDock::Nes && detail == "松鼠大作战2 (简)"),
            "Office Hub must surface running NES game: {running:?}"
        );
    }

    #[test]
    fn custom_keybind_rebinding_captures_key_and_resets_cleanly() {
        use crate::state::NesMessage;
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        let orig = app.state.nes_studio.keybinds.clone();

        // Start rebinding `combo_knee` and press KeyH
        let _ = app.update(Message::Nes(NesMessage::StartRebind("combo_knee".into())));
        assert_eq!(app.state.nes_studio.rebinding_action.as_deref(), Some("combo_knee"));
        let _ = app.update(Message::Nes(NesMessage::RawKey {
            code: "KeyH".into(),
            pressed: true,
            repeat: false,
        }));
        assert_eq!(app.state.nes_studio.keybinds.combo_knee, "KeyH");
        assert!(app.state.nes_studio.rebinding_action.is_none());

        // Escape cancels an active rebind without modifying the slot
        let _ = app.update(Message::Nes(NesMessage::StartRebind("a".into())));
        let _ = app.update(Message::Nes(NesMessage::RawKey {
            code: "Escape".into(),
            pressed: true,
            repeat: false,
        }));
        assert!(app.state.nes_studio.rebinding_action.is_none());
        assert_eq!(app.state.nes_studio.keybinds.a, orig.a);

        // Restore user's original bindings on disk cleanly
        app.state.nes_studio.keybinds = orig;
        app.state.nes_studio.keybinds.save_to_disk();
    }

    #[test]
    fn netplay_ui_state_sanitizes_inputs_and_renders_solo_host_guest_modes() {
        use crate::state::NesMessage;
        use qa_iced_kernel::{NetplayAddress, NetplayPeerInfo};

        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1420.0, 880.0), 1.0);
        let _ = app.update(Message::OpenStudioHome("nes".into()));
        assert_eq!(app.state.active_dock, ActiveDock::Nes);

        // Input sanitization for PIN (alphanumeric <=6) and port (digits <=5)
        let _ = app.update(Message::Nes(NesMessage::NetplayHostPinChanged("ab-123456".into())));
        assert_eq!(app.state.nes_studio.netplay_host_pin, "ab1234");
        let _ = app.update(Message::Nes(NesMessage::NetplayHostPortChanged("49a3219".into())));
        assert_eq!(app.state.nes_studio.netplay_host_port, "49321");

        // Toggling join form disables cinema mode and opens join inputs
        app.state.nes_studio.cinema_mode = true;
        let _ = app.update(Message::Nes(NesMessage::NetplayToggleJoinForm));
        assert!(app.state.nes_studio.netplay_join_open);
        assert!(!app.state.nes_studio.cinema_mode);

        // Verify host & guest view trees render cleanly without panics
        let p = app.state.tone.palette();
        let _ = crate::views::office::view_nes_studio(&app.state, p);

        app.state.nes_studio.snapshot.netplay.mode = "host".into();
        app.state.nes_studio.snapshot.netplay.port = 49321;
        app.state.nes_studio.snapshot.netplay.pin = Some("4829".into());
        app.state.nes_studio.snapshot.netplay.max_players = 4;
        app.state.nes_studio.snapshot.netplay.addresses = vec![NetplayAddress {
            ip: "10.10.10.120".into(),
            interface: "tunx".into(),
            kind: "vpn".into(),
            host_port: "10.10.10.120:49321".into(),
            pad_url: "http://10.10.10.120:49321/pad?pin=4829".into(),
        }];
        app.state.nes_studio.snapshot.netplay.peers = vec![NetplayPeerInfo {
            peer_id: "np:1".into(),
            name: "同事A".into(),
            client_kind: "desktop".into(),
            seat: 2,
            remote_addr: "10.10.10.118".into(),
        }];
        let _ = crate::views::office::view_nes_studio(&app.state, p);

        app.state.nes_studio.snapshot.netplay.mode = "guest".into();
        app.state.nes_studio.snapshot.netplay.connection_state = "connected".into();
        app.state.nes_studio.snapshot.netplay.target_addr = Some("10.10.10.120:49321".into());
        app.state.nes_studio.snapshot.netplay.my_seat = 2;
        app.state.nes_studio.snapshot.netplay.rtt_ms = Some(45);
        let _ = crate::views::office::view_nes_studio(&app.state, p);
    }
}

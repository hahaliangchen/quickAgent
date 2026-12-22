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
                        pick_local_folder_dialog_with_title("选择 FC / GBA 卡带文件夹")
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
                let msg = if self.state.nes_studio.easy_combo_mode {
                    format!(
                        "已开启简易绝招：{}=旋风脚 · {}=大点炮(飞膝) · {}=升龙拳 · {}=跳",
                        crate::state::NesKeyBindings::short_label(&kb.combo_hurricane),
                        crate::state::NesKeyBindings::short_label(&kb.combo_knee),
                        crate::state::NesKeyBindings::short_label(&kb.combo_uppercut),
                        crate::state::NesKeyBindings::short_label(&kb.combo_jump),
                    )
                } else {
                    "已关闭简易绝招（P 恢复暂停键）".into()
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
                    NES_BTN_A, NES_BTN_B, NES_BTN_DOWN, NES_BTN_L, NES_BTN_LEFT, NES_BTN_R,
                    NES_BTN_RIGHT, NES_BTN_SELECT, NES_BTN_START, NES_BTN_TURBO_A,
                    NES_BTN_TURBO_B, NES_BTN_UP,
                };
                let is_gba = self.state.nes_studio.snapshot.loaded
                    && self.state.nes_studio.snapshot.system == "gba";
                let easy = self.state.nes_studio.easy_combo_mode && !is_gba;
                let kb = self.state.nes_studio.keybinds.clone();

                // 2. FC Easy-Combo triggers (L / O / P / Space or user-rebound keys!)
                if easy {
                    if code.eq_ignore_ascii_case(&kb.combo_hurricane) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro("hurricane".into()));
                        }
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case(&kb.combo_knee) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro("hyper_knee".into()));
                        }
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case(&kb.combo_uppercut) {
                        if pressed && !repeat {
                            return self
                                .update_nes(NesMessage::TriggerMacro("hyper_uppercut".into()));
                        }
                        return Task::none();
                    }
                    if code.eq_ignore_ascii_case(&kb.combo_jump) {
                        if pressed && !repeat {
                            return self.update_nes(NesMessage::TriggerMacro("jump".into()));
                        }
                        return Task::none();
                    }
                }

                // 3. P1 custom-bound buttons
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
                    Some(NES_BTN_TURBO_B)
                } else if code.eq_ignore_ascii_case(&kb.turbo_a) {
                    Some(NES_BTN_TURBO_A)
                } else if code.eq_ignore_ascii_case(&kb.l) {
                    Some(NES_BTN_L)
                } else if code.eq_ignore_ascii_case(&kb.r) {
                    Some(NES_BTN_R)
                } else if code.eq_ignore_ascii_case(&kb.select) {
                    Some(NES_BTN_SELECT)
                } else if code.eq_ignore_ascii_case(&kb.start) {
                    Some(NES_BTN_START)
                } else if !kb.is_bound_anywhere(&code) {
                    // Secondary ergonomic defaults when unbound
                    match code.as_str() {
                        "KeyZ" => Some(NES_BTN_B),
                        "KeyX" => Some(NES_BTN_A),
                        "ShiftRight" | "KeyV" => Some(NES_BTN_SELECT),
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
                    if code == "KeyP" {
                        return self.update_nes(NesMessage::TogglePause);
                    }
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
                        let is_dd = snap.system != "gba"
                            && (snap.rom_name.contains("双截龙")
                                || snap.rom_name.to_ascii_lowercase().contains("double dragon"));
                        if loaded && is_dd {
                            self.state.nes_studio.easy_combo_mode = true;
                        }
                        self.state.nes_studio.snapshot = snap;
                        self.state.nes_studio.error = None;
                        if loaded {
                            return self.fetch_nes_frame_task();
                        }
                        self.state.nes_studio.frame_handle = None;
                        self.state.nes_studio.frame_handle_bottom = None;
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
                if !self.state.nes_studio.snapshot.loaded {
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
                            "选择 FC / GBA 卡带 (.nes / .gba / .zip / 无后缀 ROM)",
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
                self.state.nes_auto_paused_on_leave = false;
                self.run_nes_action(json!({ "action": "toggle_pause" }))
            }
            NesMessage::Reset { hard } => {
                self.run_nes_action(json!({ "action": "reset", "hard": hard }))
            }
            NesMessage::ToggleMute => {
                self.run_nes_action(json!({ "action": "set_options", "toggle_mute": true }))
            }
            NesMessage::ToggleFilter => {
                let is_gba = self.state.nes_studio.snapshot.loaded
                    && self.state.nes_studio.snapshot.system == "gba";
                let cur = self.state.nes_studio.snapshot.filter.as_str();
                let next = if is_gba {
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
                let save_task = self.run_nes_action(json!({ "action": "save_state", "slot": slot }));
                if !self.state.nes_studio.library_roms.is_empty() {
                    let lib_task = self.update_nes(NesMessage::RefreshLibrary);
                    return Task::batch([save_task, lib_task]);
                }
                save_task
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
        if self.state.nes_studio.snapshot.loaded && !self.state.nes_studio.snapshot.paused {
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
        // flicker at 60 FPS. Splitting >= 2 MiB frames (e.g. true 4x xBRZ 1024x960 = 3.93 MiB
        // or GBA 960x640 = 2.46 MiB) into two horizontal strips keeps every strip strictly
        // below 2 MiB so both upload synchronously in the same frame with full 4x sharpness!
        const SYNC_UPLOAD_LIMIT: usize = 2 * 1024 * 1024;
        let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if w == 0 || h == 0 || rgba.len() < expected {
            return;
        }
        self.state.nes_studio.frame_seq = seq;
        self.state.nes_studio.frame_size = (w, h);
        if expected >= SYNC_UPLOAD_LIMIT && h >= 2 {
            let top_h = h / 2;
            let bot_h = h - top_h;
            let split = (w as usize) * (top_h as usize) * 4;
            self.state.nes_studio.frame_handle = Some(iced::widget::image::Handle::from_rgba(
                w,
                top_h,
                rgba[..split].to_vec(),
            ));
            self.state.nes_studio.frame_handle_bottom =
                Some(iced::widget::image::Handle::from_rgba(
                    w,
                    bot_h,
                    rgba[split..expected].to_vec(),
                ));
        } else {
            self.state.nes_studio.frame_handle = Some(iced::widget::image::Handle::from_rgba(
                w,
                h,
                rgba[..expected].to_vec(),
            ));
            self.state.nes_studio.frame_handle_bottom = None;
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
}

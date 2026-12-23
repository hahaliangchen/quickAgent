//! State, persistent custom keybindings, and messages for the Pure-Rust Retro Console (FC + GBA).

use qa_iced_kernel::{NesLibrarySnapshot, NesRomEntry, NesSnapshot};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const NES_BTN_A: u16 = 1 << 0;
pub const NES_BTN_B: u16 = 1 << 1;
pub const NES_BTN_SELECT: u16 = 1 << 2;
pub const NES_BTN_START: u16 = 1 << 3;
pub const NES_BTN_UP: u16 = 1 << 4;
pub const NES_BTN_DOWN: u16 = 1 << 5;
pub const NES_BTN_LEFT: u16 = 1 << 6;
pub const NES_BTN_RIGHT: u16 = 1 << 7;
pub const NES_BTN_TURBO_A: u16 = 1 << 8;
pub const NES_BTN_TURBO_B: u16 = 1 << 9;
pub const NES_BTN_L: u16 = 1 << 10;
pub const NES_BTN_R: u16 = 1 << 11;
pub const NES_BTN_Y: u16 = 1 << 12;
pub const NES_BTN_X: u16 = 1 << 13;
pub const NES_BTN_COIN: u16 = 1 << 14;

fn default_up() -> String { "KeyW".into() }
fn default_down() -> String { "KeyS".into() }
fn default_left() -> String { "KeyA".into() }
fn default_right() -> String { "KeyD".into() }
fn default_b() -> String { "KeyJ".into() }
fn default_a() -> String { "KeyK".into() }
fn default_turbo_b() -> String { "KeyU".into() }
fn default_turbo_a() -> String { "KeyI".into() }
fn default_l() -> String { "KeyQ".into() }
fn default_r() -> String { "KeyE".into() }
fn default_select() -> String { "ShiftLeft".into() }
fn default_start() -> String { "Enter".into() }
fn default_coin() -> String { "KeyC".into() }
fn default_combo_hurricane() -> String { "KeyL".into() }
fn default_combo_knee() -> String { "KeyO".into() }
fn default_combo_uppercut() -> String { "KeyP".into() }
fn default_combo_jump() -> String { "Space".into() }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NesKeyBindings {
    #[serde(default = "default_up")]
    pub up: String,
    #[serde(default = "default_down")]
    pub down: String,
    #[serde(default = "default_left")]
    pub left: String,
    #[serde(default = "default_right")]
    pub right: String,
    #[serde(default = "default_b")]
    pub b: String,
    #[serde(default = "default_a")]
    pub a: String,
    #[serde(default = "default_turbo_b")]
    pub turbo_b: String,
    #[serde(default = "default_turbo_a")]
    pub turbo_a: String,
    #[serde(default = "default_l")]
    pub l: String,
    #[serde(default = "default_r")]
    pub r: String,
    #[serde(default = "default_select")]
    pub select: String,
    #[serde(default = "default_start")]
    pub start: String,
    #[serde(default = "default_coin")]
    pub coin: String,
    #[serde(default = "default_combo_hurricane")]
    pub combo_hurricane: String,
    #[serde(default = "default_combo_knee")]
    pub combo_knee: String,
    #[serde(default = "default_combo_uppercut")]
    pub combo_uppercut: String,
    #[serde(default = "default_combo_jump")]
    pub combo_jump: String,
}

impl Default for NesKeyBindings {
    fn default() -> Self {
        Self {
            up: default_up(),
            down: default_down(),
            left: default_left(),
            right: default_right(),
            b: default_b(),
            a: default_a(),
            turbo_b: default_turbo_b(),
            turbo_a: default_turbo_a(),
            l: default_l(),
            r: default_r(),
            select: default_select(),
            start: default_start(),
            coin: default_coin(),
            combo_hurricane: default_combo_hurricane(),
            combo_knee: default_combo_knee(),
            combo_uppercut: default_combo_uppercut(),
            combo_jump: default_combo_jump(),
        }
    }
}

impl NesKeyBindings {
    pub fn config_path() -> Option<PathBuf> {
        let home = std::env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
            .map(PathBuf::from)?;
        Some(home.join(".quickagent").join("nes-saves").join("keybinds.json"))
    }

    pub fn load_or_default() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_to_disk(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn set_slot(&mut self, slot: &str, code: String) -> bool {
        match slot {
            "up" => self.up = code,
            "down" => self.down = code,
            "left" => self.left = code,
            "right" => self.right = code,
            "b" => self.b = code,
            "a" => self.a = code,
            "turbo_b" => self.turbo_b = code,
            "turbo_a" => self.turbo_a = code,
            "l" => self.l = code,
            "r" => self.r = code,
            "select" => self.select = code,
            "start" => self.start = code,
            "coin" => self.coin = code,
            "combo_hurricane" => self.combo_hurricane = code,
            "combo_knee" => self.combo_knee = code,
            "combo_uppercut" => self.combo_uppercut = code,
            "combo_jump" => self.combo_jump = code,
            _ => return false,
        }
        true
    }

    pub fn slot_title(slot: &str) -> &'static str {
        match slot {
            "up" => "方向 上",
            "down" => "方向 下",
            "left" => "方向 左",
            "right" => "方向 右",
            "b" => "B 键",
            "a" => "A 键",
            "turbo_b" => "连发 B",
            "turbo_a" => "连发 A",
            "l" => "GBA L 肩键",
            "r" => "GBA R 肩键",
            "select" => "SELECT 选择",
            "start" => "START 开始",
            "coin" => "街机投币 Coin",
            "combo_hurricane" => "旋风脚 / 绝招1",
            "combo_knee" => "大点炮 / 绝招2",
            "combo_uppercut" => "升龙拳 / 绝招3",
            "combo_jump" => "跳 / 爆气",
            _ => "按键",
        }
    }

    pub fn is_bound_anywhere(&self, code: &str) -> bool {
        [
            &self.up,
            &self.down,
            &self.left,
            &self.right,
            &self.b,
            &self.a,
            &self.turbo_b,
            &self.turbo_a,
            &self.l,
            &self.r,
            &self.select,
            &self.start,
            &self.coin,
            &self.combo_hurricane,
            &self.combo_knee,
            &self.combo_uppercut,
            &self.combo_jump,
        ]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(code))
    }

    pub fn short_label(code: &str) -> String {
        if let Some(ch) = code.strip_prefix("Key") {
            return ch.to_owned();
        }
        if let Some(d) = code.strip_prefix("Digit") {
            return d.to_owned();
        }
        if let Some(d) = code.strip_prefix("Numpad") {
            return format!("N{d}");
        }
        match code {
            "Space" => "Space".into(),
            "Enter" => "Enter".into(),
            "ShiftLeft" | "ShiftRight" => "Shift".into(),
            "ArrowUp" => "↑".into(),
            "ArrowDown" => "↓".into(),
            "ArrowLeft" => "←".into(),
            "ArrowRight" => "→".into(),
            "Semicolon" => ";".into(),
            "Quote" => "'".into(),
            "Comma" => ",".into(),
            "Period" => ".".into(),
            "Slash" => "/".into(),
            "BracketLeft" => "[".into(),
            "BracketRight" => "]".into(),
            "Minus" => "-".into(),
            "Equal" => "=".into(),
            "Tab" => "Tab".into(),
            "Backspace" => "Bksp".into(),
            other => other.to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NesStudioState {
    pub snapshot: NesSnapshot,
    pub frame_handle: Option<iced::widget::image::Handle>,
    pub frame_strips: Vec<(iced::widget::image::Handle, u32)>,
    pub frame_size: (u32, u32),
    pub frame_seq: u64,
    pub frame_in_flight: bool,
    pub p1_local_mask: u16,
    pub p2_local_mask: u16,
    pub mobile_pad_url: String,
    pub library_dir: Option<String>,
    pub library_gba_dir: Option<String>,
    pub library_arcade_dir: Option<String>,
    pub library_system_filter: String,
    pub library_roms: Vec<NesRomEntry>,
    pub library_lower_names: Vec<String>,
    pub library_page: usize,
    pub library_open: bool,
    pub library_user_toggled: bool,
    pub cinema_mode: bool,
    pub easy_combo_mode: bool,
    pub keybinds: NesKeyBindings,
    pub editing_keybinds: bool,
    pub rebinding_action: Option<String>,
    pub library_query: String,
    pub library_only_saved: bool,
    pub library_loading: bool,
    pub netplay_host_pin: String,
    pub netplay_host_port: String,
    pub netplay_join_open: bool,
    pub netplay_join_addr: String,
    pub netplay_join_pin: String,
    pub netplay_nick: String,
    pub error: Option<String>,
    pub loading: bool,
}

impl Default for NesStudioState {
    fn default() -> Self {
        Self {
            snapshot: NesSnapshot::default(),
            frame_handle: None,
            frame_strips: Vec::new(),
            frame_size: (0, 0),
            frame_seq: 0,
            frame_in_flight: false,
            p1_local_mask: 0,
            p2_local_mask: 0,
            mobile_pad_url: String::new(),
            library_dir: None,
            library_gba_dir: None,
            library_arcade_dir: None,
            library_system_filter: String::new(),
            library_roms: Vec::new(),
            library_lower_names: Vec::new(),
            library_page: 0,
            library_open: false,
            library_user_toggled: false,
            cinema_mode: false,
            easy_combo_mode: false,
            keybinds: NesKeyBindings::load_or_default(),
            editing_keybinds: false,
            rebinding_action: None,
            library_query: String::new(),
            library_only_saved: false,
            library_loading: false,
            netplay_host_pin: String::new(),
            netplay_host_port: String::new(),
            netplay_join_open: false,
            netplay_join_addr: String::new(),
            netplay_join_pin: String::new(),
            netplay_nick: String::new(),
            error: None,
            loading: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum NesMessage {
    Enter(Option<String>),
    Exit,
    RefreshState,
    StateLoaded(Result<NesSnapshot, String>),
    NetplayPoll,
    NetplaySilentLoaded(Result<NesSnapshot, String>),
    NetplayHostPinChanged(String),
    NetplayHostPortChanged(String),
    NetplayStartHost,
    NetplayStopHost,
    NetplayAssignSeat { target: String, seat: u8 },
    NetplayToggleJoinForm,
    NetplayJoinAddrChanged(String),
    NetplayJoinPinChanged(String),
    NetplayNickChanged(String),
    NetplayJoin,
    NetplayLeave,
    NetplayRequestSeat(u8),
    NetplayCopyText { text: String, label: String },
    NetplayOpenUrl(String),
    RefreshLibrary,
    LibraryLoaded(Result<NesLibrarySnapshot, String>),
    PickLibraryDir,
    LibraryDirPicked(Option<String>),
    SetLibraryDir(String),
    ToggleLibraryDrawer,
    ToggleCinemaMode,
    ToggleEasyCombo,
    ToggleEditKeybinds,
    StartRebind(String),
    ResetKeybinds,
    TriggerMacro(String),
    RawKey { code: String, pressed: bool, repeat: bool },
    LibraryQueryChanged(String),
    ToggleLibraryOnlySaved,
    SetLibrarySystemFilter(String),
    LibraryPage(usize),
    FrameTick,
    FrameLoaded(Result<(u64, u32, u32, Vec<u8>), String>),
    LoadDemo,
    PickRom,
    RomPicked(Option<String>),
    LoadRomPath(String),
    UnloadRom,
    TogglePause,
    Reset { hard: bool },
    ToggleMute,
    ToggleFilter,
    CycleSpeed,
    SaveSlot(usize),
    LoadSlot(usize),
    KeyInput { player: u8, bit: u16, pressed: bool },
    TapButton { player: u8, bit: u16 },
    CopyMobilePadUrl,
    OpenMobilePadBrowser,
    ClearError,
}

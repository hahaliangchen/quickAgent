//! State and messages for the built-in Pure-Rust NES/Famicom Retro Console (`红白机游戏机`).

use qa_iced_kernel::NesSnapshot;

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

#[derive(Debug, Clone, Default)]
pub struct NesStudioState {
    pub snapshot: NesSnapshot,
    pub frame_handle: Option<iced::widget::image::Handle>,
    pub frame_seq: u64,
    pub frame_in_flight: bool,
    pub p1_local_mask: u16,
    pub p2_local_mask: u16,
    pub mobile_pad_url: String,
    pub error: Option<String>,
    pub loading: bool,
}

#[derive(Debug, Clone)]
pub enum NesMessage {
    Enter(Option<String>),
    Exit,
    RefreshState,
    StateLoaded(Result<NesSnapshot, String>),
    FrameTick,
    FrameLoaded(Result<(u64, Vec<u8>), String>),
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

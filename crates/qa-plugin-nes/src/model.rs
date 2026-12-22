//! Data structures and controller bitmasks for the pure-Rust NES console.

use serde::{Deserialize, Serialize};
use tetanes_core::input::JoypadBtn;

pub const NES_WIDTH: u32 = 256;
pub const NES_HEIGHT: u32 = 240;
pub const NES_RGBA_LEN: usize = (NES_WIDTH as usize) * (NES_HEIGHT as usize) * 4;
pub const GBA_WIDTH: u32 = 240;
pub const GBA_HEIGHT: u32 = 160;
pub const GBA_RGBA_LEN: usize = (GBA_WIDTH as usize) * (GBA_HEIGHT as usize) * 4;
pub const SAVE_SLOT_COUNT: usize = 4;

/// Unified retro controller button bitmask (NES 10 bits + GBA L/R shoulder buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum NesButton {
    A = 1 << 0,
    B = 1 << 1,
    Select = 1 << 2,
    Start = 1 << 3,
    Up = 1 << 4,
    Down = 1 << 5,
    Left = 1 << 6,
    Right = 1 << 7,
    TurboA = 1 << 8,
    TurboB = 1 << 9,
    L = 1 << 10,
    R = 1 << 11,
}

impl NesButton {
    pub const ALL: [(Self, JoypadBtn); 10] = [
        (Self::A, JoypadBtn::A),
        (Self::B, JoypadBtn::B),
        (Self::Select, JoypadBtn::Select),
        (Self::Start, JoypadBtn::Start),
        (Self::Up, JoypadBtn::Up),
        (Self::Down, JoypadBtn::Down),
        (Self::Left, JoypadBtn::Left),
        (Self::Right, JoypadBtn::Right),
        (Self::TurboA, JoypadBtn::TurboA),
        (Self::TurboB, JoypadBtn::TurboB),
    ];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            "select" | "sel" => Some(Self::Select),
            "start" => Some(Self::Start),
            "up" | "u" => Some(Self::Up),
            "down" | "d" => Some(Self::Down),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "turbo_a" | "turboa" | "ta" => Some(Self::TurboA),
            "turbo_b" | "turbob" | "tb" => Some(Self::TurboB),
            "l" | "shoulder_l" => Some(Self::L),
            "r" | "shoulder_r" => Some(Self::R),
            _ => None,
        }
    }

    pub fn mask(self) -> u16 {
        self as u16
    }
}

pub fn parse_button_list(names: &[String]) -> u16 {
    let mut mask = 0u16;
    for name in names {
        if let Some(btn) = NesButton::parse(name) {
            mask |= btn.mask();
        }
    }
    mask
}

fn default_system() -> String {
    "nes".into()
}
fn default_frame_width() -> u32 {
    NES_WIDTH
}
fn default_frame_height() -> u32 {
    NES_HEIGHT
}

/// Serializable snapshot of the retro console (FC/NES + GBA) returned by `/agent/nes/state`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NesSnapshot {
    pub loaded: bool,
    #[serde(default = "default_system")]
    pub system: String,
    #[serde(default = "default_frame_width")]
    pub frame_width: u32,
    #[serde(default = "default_frame_height")]
    pub frame_height: u32,
    pub rom_name: String,
    pub rom_path: Option<String>,
    pub is_demo: bool,
    pub paused: bool,
    pub muted: bool,
    pub filter: String,
    pub speed: f32,
    pub frame_count: u64,
    pub p1_mask: u16,
    pub p2_mask: u16,
    pub remote_p1_count: usize,
    pub remote_p2_count: usize,
    pub save_slots: [bool; SAVE_SLOT_COUNT],
    #[serde(default)]
    pub battery_backed: bool,
    #[serde(default)]
    pub save_dir: Option<String>,
    pub audio_available: bool,
    pub notice: Option<String>,
}

impl Default for NesSnapshot {
    fn default() -> Self {
        Self {
            loaded: false,
            system: "nes".into(),
            frame_width: NES_WIDTH,
            frame_height: NES_HEIGHT,
            rom_name: String::new(),
            rom_path: None,
            is_demo: false,
            paused: false,
            muted: false,
            filter: "pixellate".into(),
            speed: 1.0,
            frame_count: 0,
            p1_mask: 0,
            p2_mask: 0,
            remote_p1_count: 0,
            remote_p2_count: 0,
            save_slots: [false; SAVE_SLOT_COUNT],
            battery_backed: false,
            save_dir: None,
            audio_available: false,
            notice: None,
        }
    }
}

/// One discovered local retro cartridge entry (FC/NES or GBA).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NesRomEntry {
    pub name: String,
    pub path: String,
    #[serde(default = "default_system")]
    pub system: String,
    pub size_bytes: u64,
    pub mapper: u16,
    pub battery_backed: bool,
    pub has_save: bool,
}

/// Current ROM library directories (FC/NES + GBA) and their discovered cartridges.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NesLibrarySnapshot {
    pub dir: Option<String>,
    #[serde(default)]
    pub gba_dir: Option<String>,
    pub roms: Vec<NesRomEntry>,
}

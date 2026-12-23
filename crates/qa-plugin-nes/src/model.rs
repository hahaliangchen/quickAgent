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

/// Unified retro controller button bitmask (FC/NES 10 bits + GBA L/R + Arcade C/D/Coin).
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
    /// Arcade 3rd action button (RetroPad Y / Neo Geo C / PGM C / CPS LP)
    Y = 1 << 12,
    /// Arcade 4th action button (RetroPad X / Neo Geo D / PGM D / CPS MP)
    X = 1 << 13,
    /// Arcade Coin insert (aliased to RetroPad Select alongside `Select`)
    Coin = 1 << 14,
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
            "l" | "shoulder_l" | "btn5" => Some(Self::L),
            "r" | "shoulder_r" | "btn6" => Some(Self::R),
            "y" | "c" | "btn3" => Some(Self::Y),
            "x" | "btn4" => Some(Self::X),
            "coin" | "credit" => Some(Self::Coin),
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

fn default_netplay_mode() -> String {
    "off".into()
}
fn default_max_players() -> u8 {
    2
}
fn default_host_seat() -> u8 {
    1
}

/// One active local IPv4 address discovered on the host (VPN vs LAN).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetplayAddress {
    pub ip: String,
    pub interface: String,
    /// `"vpn"` | `"lan"` | `"other"`
    pub kind: String,
    /// Shareable `IP:port` string for desktop join
    pub host_port: String,
    /// Shareable browser virtual gamepad URL (`http://IP:port/pad[?pin=...]`)
    pub pad_url: String,
}

/// One connected remote peer in a 1P~4P + spectator netplay room.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetplayPeerInfo {
    pub peer_id: String,
    pub name: String,
    /// `"desktop"` | `"browser"`
    pub client_kind: String,
    /// `0` = spectator, `1..=4` = 1P..4P
    pub seat: u8,
    #[serde(default)]
    pub remote_addr: String,
}

/// Complete netplay room & guest status embedded inside `NesSnapshot`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetplayStatus {
    /// `"off"` | `"host"` | `"guest"`
    #[serde(default = "default_netplay_mode")]
    pub mode: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub pin: Option<String>,
    #[serde(default = "default_max_players")]
    pub max_players: u8,
    /// Host's own seat (`0` = spectator, `1..=4` = 1P..4P)
    #[serde(default = "default_host_seat")]
    pub host_seat: u8,
    #[serde(default)]
    pub addresses: Vec<NetplayAddress>,
    #[serde(default)]
    pub peers: Vec<NetplayPeerInfo>,
    /// Target host `IP:port` when `mode == "guest"`
    #[serde(default)]
    pub target_addr: Option<String>,
    /// `"disconnected"` | `"connecting"` | `"connected"` | `"reconnecting"`
    #[serde(default)]
    pub connection_state: String,
    /// Guest's currently assigned seat (`0` = spectator, `1..=4` = 1P..4P)
    #[serde(default)]
    pub my_seat: u8,
    #[serde(default)]
    pub my_peer_id: Option<String>,
    #[serde(default)]
    pub rtt_ms: Option<u32>,
    #[serde(default)]
    pub last_error: Option<String>,
}

impl Default for NetplayStatus {
    fn default() -> Self {
        Self {
            mode: default_netplay_mode(),
            port: 0,
            pin: None,
            max_players: default_max_players(),
            host_seat: default_host_seat(),
            addresses: Vec::new(),
            peers: Vec::new(),
            target_addr: None,
            connection_state: "disconnected".into(),
            my_seat: 0,
            my_peer_id: None,
            rtt_ms: None,
            last_error: None,
        }
    }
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
    #[serde(default)]
    pub p3_mask: u16,
    #[serde(default)]
    pub p4_mask: u16,
    pub remote_p1_count: usize,
    pub remote_p2_count: usize,
    pub save_slots: [bool; SAVE_SLOT_COUNT],
    #[serde(default)]
    pub battery_backed: bool,
    #[serde(default)]
    pub save_dir: Option<String>,
    pub audio_available: bool,
    pub notice: Option<String>,
    #[serde(default)]
    pub netplay: NetplayStatus,
    #[serde(default)]
    pub arcade_core_available: bool,
    #[serde(default)]
    pub arcade_core_hint: Option<String>,
    #[serde(default = "default_facing_right")]
    pub p1_facing_right: bool,
}

fn default_facing_right() -> bool {
    true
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
            p3_mask: 0,
            p4_mask: 0,
            remote_p1_count: 0,
            remote_p2_count: 0,
            save_slots: [false; SAVE_SLOT_COUNT],
            battery_backed: false,
            save_dir: None,
            audio_available: false,
            notice: None,
            netplay: NetplayStatus::default(),
            arcade_core_available: false,
            arcade_core_hint: None,
            p1_facing_right: true,
        }
    }
}

/// One discovered local retro cartridge entry (FC/NES, GBA, or Arcade).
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

/// Current ROM library directories (FC/NES + GBA + Arcade) and their discovered cartridges.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NesLibrarySnapshot {
    pub dir: Option<String>,
    #[serde(default)]
    pub gba_dir: Option<String>,
    #[serde(default)]
    pub arcade_dir: Option<String>,
    pub roms: Vec<NesRomEntry>,
}

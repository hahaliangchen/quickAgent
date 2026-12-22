//! Thread-safe NES/Famicom console runtime (`NesConsole`) driving `tetanes_core::ControlDeck`
//! at 60 Hz, supporting local keyboard, mobile WebSocket 2P netplay, AI co-op timed presses,
//! 4 instant save-state slots, NTSC CRT / crisp pixel video filters, and `.nes`/`.zip` cartridges.

use std::collections::{HashMap, VecDeque};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, OnceLock, RwLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use image::{ImageFormat, RgbaImage};
use serde_json::{Value, json};
use tetanes_core::common::ResetKind;
use tetanes_core::control_deck::{Clocked, Config, ControlDeck};
use tetanes_core::input::Player;
use tetanes_core::video::VideoFilter;
use tokio::sync::broadcast;

use crate::audio::{AUDIO_SAMPLE_RATE, NesAudioSink};
use crate::demo_rom::build_demo_nes_rom;
use crate::gba::{GBA_FRAME_US, GbaCore, is_gba_rom_header, resolve_gba_bios};
use crate::model::{
    GBA_HEIGHT, GBA_WIDTH, NES_HEIGHT, NES_RGBA_LEN, NES_WIDTH, NesButton, NesLibrarySnapshot,
    NesSnapshot, SAVE_SLOT_COUNT, parse_button_list,
};
use crate::saves::{
    LibraryConfig, RomSaveStore, default_save_root, load_library_config, save_library_config,
    scan_combined_libraries, scan_rom_directory,
};
use crate::xbrz;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsoleSystem {
    Nes,
    Gba,
}

impl ConsoleSystem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Nes => "nes",
            Self::Gba => "gba",
        }
    }

    fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Nes => (NES_WIDTH, NES_HEIGHT),
            Self::Gba => (GBA_WIDTH, GBA_HEIGHT),
        }
    }

    fn base_frame_us(self) -> f64 {
        match self {
            Self::Nes => 16_639.26, // NTSC ~60.0988 Hz
            Self::Gba => GBA_FRAME_US, // GBA ~59.7275 Hz
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisplayFilter {
    Pixellate,
    Xbrz4x,
    Ntsc,
}

impl DisplayFilter {
    fn from_str(raw: &str) -> Self {
        if raw.eq_ignore_ascii_case("xbrz4x") || raw.eq_ignore_ascii_case("xbrz") {
            Self::Xbrz4x
        } else if raw.eq_ignore_ascii_case("ntsc") {
            Self::Ntsc
        } else {
            Self::Pixellate
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Pixellate => "pixellate",
            Self::Xbrz4x => "xbrz4x",
            Self::Ntsc => "ntsc",
        }
    }

    fn nes_video_filter(self) -> VideoFilter {
        match self {
            Self::Ntsc => VideoFilter::Ntsc,
            Self::Pixellate | Self::Xbrz4x => VideoFilter::Pixellate,
        }
    }
}

struct TimedPress {
    player: u8,
    mask: u16,
    frames_left: u32,
}

/// Pure read-only 6502 RAM state-driven combo engine for Double Dragon II (zero ROM edits,
/// zero WRAM writes — watches Billy's real Z-height & crouch-rise state instead of blind frame counts).
#[derive(Debug, Clone, Copy)]
enum Dd2SmartCombo {
    Hurricane {
        /// 0 = wait idle & jump, 1 = watch Z-height apex, 2 = hold trigger A+B
        phase: u8,
        timer: u8,
    },
    RiseMove {
        knee: bool,
        facing_right: bool,
        /// 0 = wait idle & jump (skipped if already crouching!), 1 = watch real crouch-rise in RAM, 2 = hold trigger
        phase: u8,
        timer: u8,
    },
}

fn is_double_dragon_ii_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.contains("双截龙2")
        || name.contains("双截龙Ⅱ")
        || lower.contains("double dragon 2")
        || lower.contains("double dragon ii")
}

struct ConsoleInner {
    system: ConsoleSystem,
    deck: ControlDeck,
    gba: Option<GbaCore>,
    audio: Option<NesAudioSink>,
    loaded: bool,
    rom_name: String,
    rom_path: Option<String>,
    is_demo: bool,
    paused: bool,
    muted: bool,
    filter: DisplayFilter,
    speed: f32,
    frame_count: u64,
    /// Multi-source input map: `(player 1|2, source_id) -> button_mask`.
    pad_sources: HashMap<(u8, String), u16>,
    timed_presses: Vec<TimedPress>,
    /// Frame-exact macro playback queue for P1: `(button_mask, allow_live_dpad)`.
    p1_macro_queue: VecDeque<(u16, bool)>,
    /// Active read-only RAM state-machine combo for Double Dragon II (adapts to walk/stairs/knockdown).
    dd2_smart_combo: Option<Dd2SmartCombo>,
    /// Tracks P1's last horizontal facing direction (`true` = right, `false` = left) for auto-facing combos.
    p1_facing_right: bool,
    save_slots: [Option<Vec<u8>>; SAVE_SLOT_COUNT],
    save_root: Option<PathBuf>,
    library_dir: Option<String>,
    gba_library_dir: Option<String>,
    save_store: Option<RomSaveStore>,
    battery_backed: bool,
    last_saved_sram: Vec<u8>,
    sram_sync_counter: u64,
    notice: Option<String>,
}

impl Drop for ConsoleInner {
    fn drop(&mut self) {
        self.flush_sram_if_dirty();
    }
}

impl ConsoleInner {
    fn new(enable_audio: bool, save_root: Option<PathBuf>) -> Self {
        let mut deck = ControlDeck::with_config(
            Config::default()
                .with_filter(VideoFilter::Pixellate)
                .with_sram_dir(None),
        );
        deck.set_sample_rate(AUDIO_SAMPLE_RATE);
        let audio = if enable_audio {
            Some(NesAudioSink::new())
        } else {
            None
        };
        let lib_cfg = save_root
            .as_deref()
            .map(load_library_config)
            .unwrap_or_default();
        Self {
            system: ConsoleSystem::Nes,
            deck,
            gba: None,
            audio,
            loaded: false,
            rom_name: String::new(),
            rom_path: None,
            is_demo: false,
            paused: false,
            muted: false,
            filter: DisplayFilter::Pixellate,
            speed: 1.0,
            frame_count: 0,
            pad_sources: HashMap::new(),
            timed_presses: Vec::new(),
            p1_macro_queue: VecDeque::new(),
            dd2_smart_combo: None,
            p1_facing_right: true,
            save_slots: [None, None, None, None],
            library_dir: lib_cfg.dir,
            gba_library_dir: lib_cfg.gba_dir,
            save_root,
            save_store: None,
            battery_backed: false,
            last_saved_sram: Vec::new(),
            sram_sync_counter: 0,
            notice: None,
        }
    }

    fn flush_sram_if_dirty(&mut self) -> bool {
        if !self.loaded || !self.battery_backed || self.system != ConsoleSystem::Nes {
            return false;
        }
        let Some(store) = self.save_store.clone() else {
            return false;
        };
        let cur = self.deck.sram();
        if cur.is_empty() || cur == self.last_saved_sram.as_slice() {
            return false;
        }
        let owned = cur.to_vec();
        match store.save_sram(&owned) {
            Ok(()) => {
                self.last_saved_sram = owned;
                true
            }
            Err(err) => {
                tracing::warn!("NES battery SRAM persist failed: {err:#}");
                false
            }
        }
    }

    /// Evaluate and advance the read-only 6502 RAM state-driven combo for Double Dragon II.
    /// Returns `Some((mask, allow_live_dpad))` while active, or `None` once finished/cancelled.
    fn poll_dd2_smart_combo(&mut self, advance: bool) -> Option<(u16, bool)> {
        let mut combo = self.dd2_smart_combo?;
        let ram = self.deck.wram();
        let c7 = ram[0x00C7]; // 0x82=stand/walk, 0x85=jump, 0x86=crouch, 0x87/8B=knee, 0x88=uppercut, 0x9F/A0=hurricane
        let c9 = ram[0x00C9]; // 0x0E=crouch-ready, 0x0F=rising
        let t55 = ram[0x0055]; // crouch sub-timer (>= 0x05 is sweet spot)
        let z_height = ram[0x045C]; // vertical height above floor (apex >= 0x24)
        let ab = NesButton::A.mask() | NesButton::B.mask();

        let (out_mask, allow_dpad, done) = match &mut combo {
            Dd2SmartCombo::Hurricane { phase, timer } => match *phase {
                0 => {
                    // Wait until idle/walk (or already airborne); never chain punches if mid-attack.
                    if z_height > 0 || c7 == 0x85 {
                        *phase = 1;
                        *timer = 0;
                        (0, true, false)
                    } else if *timer >= 20 {
                        (0, true, true)
                    } else if c7 == 0x82 || c7 == 0x83 || *timer >= 6 {
                        // Tap clean A+B for 3 frames to initiate jump
                        let m = if (*timer % 5) < 3 { ab } else { 0 };
                        if advance {
                            *timer += 1;
                        }
                        (m, true, false)
                    } else {
                        if advance {
                            *timer += 1;
                        }
                        (0, true, false)
                    }
                }
                1 => {
                    if z_height >= 0x24 {
                        *phase = 2;
                        *timer = 0;
                        (ab, true, false)
                    } else if *timer >= 36 || (z_height == 0 && *timer > 4) {
                        (0, true, true)
                    } else {
                        if advance {
                            *timer += 1;
                        }
                        (0, true, false)
                    }
                }
                _ => {
                    if advance {
                        *timer += 1;
                    }
                    (ab, true, *timer >= 5)
                }
            },
            Dd2SmartCombo::RiseMove {
                knee,
                facing_right,
                phase,
                timer,
            } => {
                let fwd = if *facing_right {
                    NesButton::Right.mask()
                } else {
                    NesButton::Left.mask()
                };
                let fire_mask = if *knee { fwd | ab } else { ab };
                match *phase {
                    0 => {
                        // If already landing/crouching (e.g. after jump or knockdown), fire immediately!
                        if c7 == 0x86 {
                            *phase = 1;
                            *timer = 0;
                            if c9 == 0x0E && t55 >= 0x05 {
                                *phase = 2;
                                (fire_mask, false, false)
                            } else {
                                (0, false, false)
                            }
                        } else if z_height > 0 || c7 == 0x85 {
                            // Airborne! Move to crouch-watch phase.
                            *phase = 1;
                            *timer = 0;
                            (0, false, false)
                        } else if *timer >= 22 {
                            (0, false, true)
                        } else if c7 == 0x82 || c7 == 0x83 || *timer >= 8 {
                            // Neutralize 1 frame before clean standing jump so walking velocity doesn't interfere
                            let m = if *timer == 0 {
                                0
                            } else if (*timer % 5) < 3 {
                                ab
                            } else {
                                0
                            };
                            if advance {
                                *timer += 1;
                            }
                            (m, false, false)
                        } else {
                            if advance {
                                *timer += 1;
                            }
                            (0, false, false)
                        }
                    }
                    1 => {
                        // Watch Billy's REAL 6502 crouch-rise state in WRAM!
                        if c7 == 0x86 && c9 == 0x0E && t55 >= 0x05 {
                            *phase = 2;
                            *timer = 0;
                            (fire_mask, false, false)
                        } else if *timer >= 90 {
                            // Safety timeout (e.g., hit/grabbed by enemy mid-jump)
                            (0, false, true)
                        } else {
                            if advance {
                                *timer += 1;
                            }
                            (0, false, false)
                        }
                    }
                    _ => {
                        if advance {
                            *timer += 1;
                        }
                        (fire_mask, false, *timer >= 6)
                    }
                }
            }
        };

        if advance {
            self.dd2_smart_combo = if done { None } else { Some(combo) };
        }
        Some((out_mask, allow_dpad))
    }

    fn effective_pad_mask(&self, player: u8) -> u16 {
        let mut mask = 0u16;
        for (&(p, _), &m) in &self.pad_sources {
            if p == player {
                mask |= m;
            }
        }
        for tp in &self.timed_presses {
            if tp.player == player && tp.frames_left > 0 {
                mask |= tp.mask;
            }
        }
        if player == 1
            && let Some(&(macro_mask, allow_dpad)) = self.p1_macro_queue.front()
        {
            if allow_dpad {
                let dpad_bits = NesButton::Up.mask()
                    | NesButton::Down.mask()
                    | NesButton::Left.mask()
                    | NesButton::Right.mask();
                return macro_mask | (mask & dpad_bits);
            }
            return macro_mask;
        }
        mask
    }

    fn sync_joypads(&mut self) {
        if self.system != ConsoleSystem::Nes {
            return;
        }
        let mut m1 = self.effective_pad_mask(1);
        if let Some((sm_mask, allow_dpad)) = self.poll_dd2_smart_combo(false) {
            if allow_dpad {
                let dpad_bits = NesButton::Up.mask()
                    | NesButton::Down.mask()
                    | NesButton::Left.mask()
                    | NesButton::Right.mask();
                m1 = sm_mask | (m1 & dpad_bits);
            } else {
                m1 = sm_mask;
            }
        }
        let m2 = self.effective_pad_mask(2);
        apply_mask_to_pad(self.deck.joypad_mut(Player::One), m1);
        apply_mask_to_pad(self.deck.joypad_mut(Player::Two), m2);
    }

    fn step_one_display_frame(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        if !self.loaded || self.paused {
            return None;
        }
        match self.system {
            ConsoleSystem::Nes => {
                self.sync_joypads();
                let mut guard = 0u32;
                loop {
                    match self.deck.clock_frame() {
                        Ok(Clocked::Continue) => {
                            guard += 1;
                            if guard >= 4 {
                                break;
                            }
                        }
                        Ok(_) => break,
                        Err(err) => {
                            self.paused = true;
                            self.notice = Some(format!("模拟运行暂停：{err}"));
                            return None;
                        }
                    }
                }
                for tp in &mut self.timed_presses {
                    tp.frames_left = tp.frames_left.saturating_sub(1);
                }
                self.timed_presses.retain(|tp| tp.frames_left > 0);
                let _ = self.p1_macro_queue.pop_front();
                let _ = self.poll_dd2_smart_combo(true);

                if let Some(ref audio) = self.audio {
                    audio.push_samples(self.deck.audio_samples());
                }
                self.deck.clear_audio_samples();
                self.frame_count = self.frame_count.wrapping_add(1);
                self.sram_sync_counter = self.sram_sync_counter.wrapping_add(1);
                if self.battery_backed && self.sram_sync_counter % 60 == 0 {
                    self.flush_sram_if_dirty();
                }
                Some((NES_WIDTH, NES_HEIGHT, self.deck.frame_buffer().to_vec()))
            }
            ConsoleSystem::Gba => {
                let m1 = self.effective_pad_mask(1);
                let gba = self.gba.as_mut()?;
                match gba.step_frame(m1) {
                    Ok((rgba, samples)) => {
                        let out = rgba.to_vec();
                        if let Some(ref audio) = self.audio {
                            audio.push_samples(samples);
                        }
                        for tp in &mut self.timed_presses {
                            tp.frames_left = tp.frames_left.saturating_sub(1);
                        }
                        self.timed_presses.retain(|tp| tp.frames_left > 0);
                        self.frame_count = self.frame_count.wrapping_add(1);
                        Some((GBA_WIDTH, GBA_HEIGHT, out))
                    }
                    Err(err) => {
                        self.paused = true;
                        self.notice = Some(format!("GBA 模拟运行暂停：{err}"));
                        None
                    }
                }
            }
        }
    }

    fn snapshot(&self) -> NesSnapshot {
        let mut remote_p1 = 0usize;
        let mut remote_p2 = 0usize;
        for (p, src) in self.pad_sources.keys() {
            if src.starts_with("ws:") {
                if *p == 1 {
                    remote_p1 += 1;
                } else if *p == 2 {
                    remote_p2 += 1;
                }
            }
        }
        let (base_w, base_h) = self.system.dimensions();
        let (frame_width, frame_height) = if self.filter == DisplayFilter::Xbrz4x {
            (base_w * 4, base_h * 4)
        } else {
            (base_w, base_h)
        };
        NesSnapshot {
            loaded: self.loaded,
            system: self.system.as_str().into(),
            frame_width,
            frame_height,
            rom_name: self.rom_name.clone(),
            rom_path: self.rom_path.clone(),
            is_demo: self.is_demo,
            paused: self.paused,
            muted: self.muted,
            filter: self.filter.as_str().into(),
            speed: self.speed,
            frame_count: self.frame_count,
            p1_mask: self.effective_pad_mask(1),
            p2_mask: self.effective_pad_mask(2),
            remote_p1_count: remote_p1,
            remote_p2_count: remote_p2,
            save_slots: [
                self.save_slots[0].is_some(),
                self.save_slots[1].is_some(),
                self.save_slots[2].is_some(),
                self.save_slots[3].is_some(),
            ],
            battery_backed: self.battery_backed,
            save_dir: self.save_store.as_ref().map(|s| clean_path_display(s.dir())),
            audio_available: self.audio.as_ref().is_some_and(|a| a.is_available()),
            notice: self.notice.clone(),
        }
    }
}

fn apply_mask_to_pad(pad: &mut tetanes_core::input::Joypad, mask: u16) {
    use tetanes_core::input::JoypadBtn;

    let turbo_a = (mask & NesButton::TurboA.mask()) != 0;
    let turbo_b = (mask & NesButton::TurboB.mask()) != 0;
    let a = (mask & NesButton::A.mask()) != 0;
    let b = (mask & NesButton::B.mask()) != 0;

    // `tetanes-core`'s `Joypad::set_button(TurboA, false)` clears `JoypadBtn::A`
    // (and `TurboB, false` clears `B`). Always set Turbo buttons BEFORE A/B so
    // releasing/unpressing Turbo never wipes out normal A/B jumps and attacks!
    pad.set_button(JoypadBtn::TurboA, turbo_a);
    pad.set_button(JoypadBtn::TurboB, turbo_b);
    if !turbo_a || a {
        pad.set_button(JoypadBtn::A, a);
    }
    if !turbo_b || b {
        pad.set_button(JoypadBtn::B, b);
    }
    pad.set_button(JoypadBtn::Select, (mask & NesButton::Select.mask()) != 0);
    pad.set_button(JoypadBtn::Start, (mask & NesButton::Start.mask()) != 0);
    pad.set_button(JoypadBtn::Up, (mask & NesButton::Up.mask()) != 0);
    pad.set_button(JoypadBtn::Down, (mask & NesButton::Down.mask()) != 0);
    pad.set_button(JoypadBtn::Left, (mask & NesButton::Left.mask()) != 0);
    pad.set_button(JoypadBtn::Right, (mask & NesButton::Right.mask()) != 0);
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn clean_path_display(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    let without_uri = if let Some(rest) = trimmed
        .strip_prefix("file:///")
        .or_else(|| trimmed.strip_prefix("FILE:///"))
    {
        let decoded = percent_decode_path(rest);
        // Windows `file:///D:/...` -> `D:/...`; Unix `file:///home/...` -> `/home/...`
        if decoded.as_bytes().get(1) == Some(&b':') {
            decoded
        } else {
            format!("/{decoded}")
        }
    } else {
        trimmed.to_owned()
    };
    let stripped = without_uri
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| without_uri.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or(without_uri);
    stripped.replace('\\', "/")
}

fn is_ines_header(bytes: &[u8]) -> bool {
    bytes.len() >= 16 && &bytes[0..4] == b"NES\x1A"
}

fn load_cartridge_bytes_from_path(path: &Path) -> Result<(ConsoleSystem, String, Vec<u8>)> {
    if !path.is_file() {
        bail!("找不到卡带文件：{}", clean_path_display(path));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "zip" {
        let file = std::fs::File::open(path).context("无法打开卡带压缩包")?;
        let mut archive = zip::ZipArchive::new(file).context("无效的 .zip 压缩包")?;
        let mut fallback: Option<(ConsoleSystem, String, Vec<u8>)> = None;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            let lower = name.to_ascii_lowercase();
            let sys = if is_ines_header(&bytes) {
                Some(ConsoleSystem::Nes)
            } else if is_gba_rom_header(&bytes) || lower.ends_with(".gba") {
                Some(ConsoleSystem::Gba)
            } else {
                None
            };
            let Some(sys) = sys else {
                continue;
            };
            let base = Path::new(&name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cartridge")
                .to_owned();
            if lower.ends_with(".nes") || lower.ends_with(".gba") {
                return Ok((sys, base, bytes));
            }
            if fallback.is_none() {
                fallback = Some((sys, base, bytes));
            }
        }
        if let Some(found) = fallback {
            return Ok(found);
        }
        bail!("压缩包中未找到有效的 FC (.nes) 或 GBA (.gba) 卡带文件");
    }
    let bytes = std::fs::read(path).context("读取游戏卡带文件失败")?;
    let sys = if is_ines_header(&bytes) {
        ConsoleSystem::Nes
    } else if is_gba_rom_header(&bytes) || ext == "gba" {
        ConsoleSystem::Gba
    } else {
        bail!("无效的卡带文件（支持 .nes / .gba / .zip 及无后缀 FC/GBA 卡带）");
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cartridge")
        .to_owned();
    Ok((sys, name, bytes))
}

/// Shared handle to the dual-core retro console runtime (FC/NES + GBA).
#[derive(Clone)]
pub struct NesConsole {
    inner: Arc<Mutex<ConsoleInner>>,
    latest_frame: Arc<RwLock<(u32, u32, Arc<Vec<u8>>)>>,
    frame_seq: Arc<AtomicU64>,
    running_flag: Arc<AtomicBool>,
    frame_tx: broadcast::Sender<Arc<Vec<u8>>>,
}

impl Default for NesConsole {
    fn default() -> Self {
        Self::new(true)
    }
}

impl NesConsole {
    pub fn new(enable_audio: bool) -> Self {
        Self::new_with_save_root(enable_audio, default_save_root(), true)
    }

    /// Construct a deterministic headless instance for unit tests (no background thread, host audio,
    /// or disk persistence to the user's real home directory).
    pub fn new_headless_for_test() -> Self {
        Self::new_with_save_root(false, None, false)
    }

    /// Construct a headless instance backed by a dedicated save directory (for persistence tests).
    pub fn new_headless_with_save_dir(save_root: PathBuf) -> Self {
        Self::new_with_save_root(false, Some(save_root), false)
    }

    fn new_with_save_root(
        enable_audio: bool,
        save_root: Option<PathBuf>,
        spawn_thread: bool,
    ) -> Self {
        let inner = Arc::new(Mutex::new(ConsoleInner::new(enable_audio, save_root)));
        let blank = Arc::new(vec![0u8; NES_RGBA_LEN]);
        let latest_frame = Arc::new(RwLock::new((NES_WIDTH, NES_HEIGHT, blank)));
        let frame_seq = Arc::new(AtomicU64::new(0));
        let running_flag = Arc::new(AtomicBool::new(false));
        let (frame_tx, _) = broadcast::channel(4);

        let console = Self {
            inner,
            latest_frame,
            frame_seq,
            running_flag,
            frame_tx,
        };
        if spawn_thread {
            console.spawn_emulation_thread();
        }
        console
    }

    fn publish_frame(&self, width: u32, height: u32, rgba: Vec<u8>) {
        if let Ok(mut slot) = self.latest_frame.write() {
            *slot = (width, height, Arc::new(rgba));
        }
        self.frame_seq.fetch_add(1, Ordering::Release);
    }

    fn publish_filtered_frame(&self, filter: DisplayFilter, width: u32, height: u32, rgba: Vec<u8>) {
        if filter == DisplayFilter::Xbrz4x {
            let (ow, oh, up) = xbrz::upscale_4x_rgba(&rgba, width, height);
            self.publish_frame(ow, oh, up);
        } else {
            self.publish_frame(width, height, rgba);
        }
    }

    fn spawn_emulation_thread(&self) {
        let inner = self.inner.clone();
        let latest_frame = self.latest_frame.clone();
        let frame_seq = self.frame_seq.clone();
        let running_flag = self.running_flag.clone();
        let frame_tx = self.frame_tx.clone();

        let _ = std::thread::Builder::new()
            .name("qa-retro-60hz".into())
            .spawn(move || {
                let mut hi_res_guard: Option<WinHiResTimerGuard> = None;
                let mut next_tick = Instant::now();
                let mut ws_decimate = 0u64;
                loop {
                    if !running_flag.load(Ordering::Relaxed) {
                        hi_res_guard = None;
                        std::thread::sleep(Duration::from_millis(25));
                        next_tick = Instant::now();
                        continue;
                    }
                    if hi_res_guard.is_none() {
                        hi_res_guard = Some(WinHiResTimerGuard::acquire());
                    }
                    let (frame_opt, speed, base_us, filter) = {
                        let Ok(mut g) = inner.lock() else {
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        };
                        let sp = g.speed.clamp(0.5, 2.0);
                        let us = g.system.base_frame_us();
                        let flt = g.filter;
                        (g.step_one_display_frame(), sp, us, flt)
                    };
                    if let Some((w, h, rgba)) = frame_opt {
                        let (out_w, out_h, display_rgba) = if filter == DisplayFilter::Xbrz4x {
                            xbrz::upscale_4x_rgba(&rgba, w, h)
                        } else {
                            (w, h, rgba.clone())
                        };
                        let shared = Arc::new(display_rgba);
                        if let Ok(mut slot) = latest_frame.write() {
                            *slot = (out_w, out_h, shared);
                        }
                        frame_seq.fetch_add(1, Ordering::Release);

                        // Broadcast native-resolution PNG frames to remote mobile WebSocket peers at ~30 FPS
                        // only when at least one WebSocket peer is actually subscribed!
                        ws_decimate = ws_decimate.wrapping_add(1);
                        if frame_tx.receiver_count() > 0 && ws_decimate % 2 == 0 {
                            if let Ok(png) = encode_rgba_to_png_dims(&rgba, w, h) {
                                let _ = frame_tx.send(Arc::new(png));
                            }
                        }
                    }
                    let frame_us = (base_us / f64::from(speed)).round() as u64;
                    next_tick += Duration::from_micros(frame_us.max(4_000));
                    sleep_until_precise(next_tick);
                    let now = Instant::now();
                    if now > next_tick && now.duration_since(next_tick) > Duration::from_millis(80) {
                        next_tick = now;
                    }
                }
            });
    }

    pub fn subscribe_ws_frames(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.frame_tx.subscribe()
    }

    pub fn snapshot(&self) -> NesSnapshot {
        self.inner.lock().expect("nes lock").snapshot()
    }

    pub fn library_snapshot(&self) -> NesLibrarySnapshot {
        let (nes_dir, gba_dir, save_root) = {
            let mut g = self.inner.lock().expect("nes lock");
            if g.library_dir.is_none()
                && g.gba_library_dir.is_none()
                && let Some(ref root) = g.save_root
            {
                let cfg = load_library_config(root);
                g.library_dir = cfg.dir;
                g.gba_library_dir = cfg.gba_dir;
            }
            (
                g.library_dir.clone(),
                g.gba_library_dir.clone(),
                g.save_root.clone(),
            )
        };
        let (dir, gba_dir, roms) = scan_combined_libraries(
            nes_dir.as_deref(),
            gba_dir.as_deref(),
            save_root.as_deref(),
        );
        NesLibrarySnapshot { dir, gba_dir, roms }
    }

    pub fn set_library_dir(&self, raw_dir: &Path) -> Result<NesLibrarySnapshot> {
        self.set_library_dir_for_system(raw_dir, None)
    }

    pub fn set_library_dir_for_system(
        &self,
        raw_dir: &Path,
        explicit_system: Option<&str>,
    ) -> Result<NesLibrarySnapshot> {
        let clean = clean_path_display(raw_dir);
        let save_root = {
            let g = self.inner.lock().expect("nes lock");
            g.save_root.clone()
        };
        let (resolved, scanned) = scan_rom_directory(Path::new(&clean), save_root.as_deref())?;
        let is_gba_dir = match explicit_system {
            Some(s) if s.eq_ignore_ascii_case("gba") => true,
            Some(s) if s.eq_ignore_ascii_case("nes") || s.eq_ignore_ascii_case("fc") => false,
            _ => {
                let gba_cnt = scanned.iter().filter(|r| r.system == "gba").count();
                let nes_cnt = scanned.iter().filter(|r| r.system == "nes").count();
                gba_cnt > nes_cnt
            }
        };
        let (nes_dir, gba_dir) = {
            let mut g = self.inner.lock().expect("nes lock");
            if is_gba_dir {
                g.gba_library_dir = Some(resolved.clone());
            } else {
                g.library_dir = Some(resolved.clone());
            }
            (g.library_dir.clone(), g.gba_library_dir.clone())
        };
        if let Some(ref root) = save_root {
            save_library_config(
                root,
                &LibraryConfig {
                    dir: nes_dir.clone(),
                    gba_dir: gba_dir.clone(),
                },
            )?;
        }
        let (dir, gba_dir, all_roms) =
            scan_combined_libraries(nes_dir.as_deref(), gba_dir.as_deref(), save_root.as_deref());
        {
            let mut g = self.inner.lock().expect("nes lock");
            g.notice = Some(format!(
                "已载入{}卡带目录（当前库共 {} 款游戏）",
                if is_gba_dir { " GBA " } else { " FC " },
                all_roms.len()
            ));
        }
        Ok(NesLibrarySnapshot {
            dir,
            gba_dir,
            roms: all_roms,
        })
    }

    pub fn latest_frame_rgba(&self) -> (u64, u32, u32, Arc<Vec<u8>>) {
        let seq = self.frame_seq.load(Ordering::Acquire);
        let (w, h, data) = self
            .latest_frame
            .read()
            .map(|g| (g.0, g.1, g.2.clone()))
            .unwrap_or_else(|_| (NES_WIDTH, NES_HEIGHT, Arc::new(vec![0u8; NES_RGBA_LEN])));
        (seq, w, h, data)
    }

    /// Fast zero-copy check for embedded desktop frontends: returns `None` immediately via an
    /// atomic load when no new frame has been produced since `last_seq`.
    pub fn latest_frame_rgba_if_newer(&self, last_seq: u64) -> Option<(u64, u32, u32, Arc<Vec<u8>>)> {
        let seq = self.frame_seq.load(Ordering::Acquire);
        if seq == last_seq {
            return None;
        }
        let (w, h, data) = self
            .latest_frame
            .read()
            .map(|g| (g.0, g.1, g.2.clone()))
            .unwrap_or_else(|_| (NES_WIDTH, NES_HEIGHT, Arc::new(vec![0u8; NES_RGBA_LEN])));
        Some((seq, w, h, data))
    }

    pub fn render_frame_png(&self) -> Result<Vec<u8>> {
        let (_, w, h, rgba) = self.latest_frame_rgba();
        encode_rgba_to_png_dims(&rgba, w, h)
    }

    #[cfg(test)]
    pub(crate) fn current_sram_for_test(&self) -> Vec<u8> {
        let mut g = self.inner.lock().expect("nes lock");
        g.deck.sram().to_vec()
    }

    #[cfg(test)]
    pub(crate) fn p1_joypad_buttons_for_test(&self) -> (bool, bool, bool, bool) {
        use tetanes_core::input::{JoypadBtnState, Player};
        let mut g = self.inner.lock().expect("nes lock");
        let pad = g.deck.joypad_mut(Player::One);
        (
            pad.button(JoypadBtnState::A),
            pad.button(JoypadBtnState::B),
            pad.button(JoypadBtnState::RIGHT),
            pad.button(JoypadBtnState::START),
        )
    }

    pub fn load_demo(&self) -> Result<NesSnapshot> {
        let bytes = build_demo_nes_rom();
        self.load_rom_bytes("QuickAgent 2P 演示卡带", None, &bytes, true)
    }

    pub fn load_rom_path(&self, path: &Path) -> Result<NesSnapshot> {
        let clean = clean_path_display(path);
        let (sys, name, bytes) = load_cartridge_bytes_from_path(Path::new(&clean))?;
        match sys {
            ConsoleSystem::Nes => self.load_rom_bytes(&name, Some(clean), &bytes, false),
            ConsoleSystem::Gba => self.load_gba_rom_bytes(&name, Some(clean), bytes),
        }
    }

    fn load_gba_rom_bytes(
        &self,
        name: &str,
        rom_path: Option<String>,
        bytes: Vec<u8>,
    ) -> Result<NesSnapshot> {
        let mut g = self.inner.lock().expect("nes lock");
        g.flush_sram_if_dirty();
        let _ = g.deck.unload_rom();

        let bios_bytes = resolve_gba_bios(rom_path.as_deref().map(Path::new), g.save_root.as_deref())?;
        let save_store = g
            .save_root
            .as_ref()
            .map(|root| RomSaveStore::new(root, false, &bytes));
        let loaded_slots = save_store
            .as_ref()
            .map(RomSaveStore::load_all_slots)
            .unwrap_or([None, None, None, None]);
        let slot_count = loaded_slots.iter().filter(|s| s.is_some()).count();

        let core = GbaCore::load(bytes, bios_bytes, save_store.clone())?;
        let battery_backed = core.has_save_memory();

        g.system = ConsoleSystem::Gba;
        g.gba = Some(core);
        g.loaded = true;
        g.rom_name = name.to_owned();
        g.rom_path = rom_path;
        g.is_demo = false;
        g.paused = false;
        g.frame_count = 0;
        g.timed_presses.clear();
        g.p1_macro_queue.clear();
        g.dd2_smart_combo = None;
        g.p1_facing_right = true;
        g.save_slots = loaded_slots;
        g.save_store = save_store;
        g.battery_backed = battery_backed;
        g.last_saved_sram.clear();
        g.sram_sync_counter = 0;
        g.notice = Some(if slot_count > 0 {
            format!("已插入 GBA 卡带：{name}（已有 {slot_count} 个本地存档）")
        } else {
            format!("已插入 GBA 卡带：{name}")
        });

        let mut last_frame = None;
        for _ in 0..3 {
            if let Some(fb) = g.step_one_display_frame() {
                last_frame = Some(fb);
            }
        }
        if let Some((w, h, fb)) = last_frame {
            self.publish_filtered_frame(g.filter, w, h, fb);
        }
        self.running_flag.store(true, Ordering::Relaxed);
        Ok(g.snapshot())
    }

    fn load_rom_bytes(
        &self,
        name: &str,
        rom_path: Option<String>,
        bytes: &[u8],
        is_demo: bool,
    ) -> Result<NesSnapshot> {
        let mut g = self.inner.lock().expect("nes lock");
        // Persist any battery SRAM from the previously inserted cartridge before swapping.
        g.flush_sram_if_dirty();

        let mut cursor = Cursor::new(bytes);
        g.deck
            .load_rom(name, &mut cursor)
            .map_err(|e| anyhow!("载入红白机卡带失败：{e}"))?;
        let filter = g.filter;
        let speed = g.speed;
        g.deck.set_filter(filter.nes_video_filter());
        g.deck.set_frame_speed(speed);
        g.deck.set_sample_rate(AUDIO_SAMPLE_RATE);

        let battery_backed = g.deck.cart_battery_backed() == Some(true);
        let save_store = g
            .save_root
            .as_ref()
            .map(|root| RomSaveStore::new(root, is_demo, bytes));

        let mut restored_sram = false;
        if battery_backed
            && let Some(ref store) = save_store
            && let Some(sram_bytes) = store.load_sram()
        {
            let expected_len = g.deck.sram().len();
            if expected_len > 0 && sram_bytes.len() == expected_len {
                g.deck.set_sram(&sram_bytes);
                restored_sram = true;
            } else if let Err(err) = g.deck.load_sram(&mut Cursor::new(&sram_bytes)) {
                tracing::warn!("NES battery SRAM restore skipped ({name}): {err}");
            } else {
                restored_sram = true;
            }
        }
        let initial_sram = if battery_backed {
            g.deck.sram().to_vec()
        } else {
            Vec::new()
        };
        let loaded_slots = save_store
            .as_ref()
            .map(RomSaveStore::load_all_slots)
            .unwrap_or([None, None, None, None]);
        let slot_count = loaded_slots.iter().filter(|s| s.is_some()).count();

        g.system = ConsoleSystem::Nes;
        g.gba = None;
        g.loaded = true;
        g.rom_name = name.to_owned();
        g.rom_path = rom_path;
        g.is_demo = is_demo;
        g.paused = false;
        g.frame_count = 0;
        g.timed_presses.clear();
        g.p1_macro_queue.clear();
        g.dd2_smart_combo = None;
        g.p1_facing_right = true;
        g.save_slots = loaded_slots;
        g.save_store = save_store;
        g.battery_backed = battery_backed;
        g.last_saved_sram = initial_sram;
        g.sram_sync_counter = 0;

        let mut tags = Vec::new();
        if slot_count > 0 {
            tags.push(format!("已有 {slot_count} 个本地存档"));
        } else if restored_sram {
            tags.push("已恢复本地存档".to_owned());
        }
        g.notice = Some(if tags.is_empty() {
            format!("已插入卡带：{name}")
        } else {
            format!("已插入卡带：{name}（{}）", tags.join(" · "))
        });

        // Immediately warm up 3 frames so the first rendered frame is never solid black
        let mut last_frame = None;
        for _ in 0..3 {
            if let Some(fb) = g.step_one_display_frame() {
                last_frame = Some(fb);
            }
        }
        if let Some((w, h, fb)) = last_frame {
            self.publish_filtered_frame(g.filter, w, h, fb);
        }
        self.running_flag.store(true, Ordering::Relaxed);
        Ok(g.snapshot())
    }

    pub fn unload(&self) -> NesSnapshot {
        self.running_flag.store(false, Ordering::Relaxed);
        let mut g = self.inner.lock().expect("nes lock");
        let saved_sram = g.flush_sram_if_dirty();
        let _ = g.deck.unload_rom();
        g.gba = None;
        g.system = ConsoleSystem::Nes;
        g.loaded = false;
        g.rom_name.clear();
        g.rom_path = None;
        g.is_demo = false;
        g.paused = false;
        g.timed_presses.clear();
        g.p1_macro_queue.clear();
        g.dd2_smart_combo = None;
        g.p1_facing_right = true;
        g.save_slots = [None, None, None, None];
        g.save_store = None;
        g.battery_backed = false;
        g.last_saved_sram.clear();
        g.sram_sync_counter = 0;
        g.notice = Some(if saved_sram {
            "已弹出卡带（已保存本地存档）".into()
        } else {
            "已弹出卡带".into()
        });
        self.publish_frame(NES_WIDTH, NES_HEIGHT, vec![0u8; NES_RGBA_LEN]);
        g.snapshot()
    }

    pub fn set_pad_source(&self, player: u8, source: &str, mask: u16) {
        let p = if player == 2 { 2 } else { 1 };
        let mut g = self.inner.lock().expect("nes lock");
        if p == 1 {
            let left = (mask & NesButton::Left.mask()) != 0;
            let right = (mask & NesButton::Right.mask()) != 0;
            if right && !left {
                g.p1_facing_right = true;
            } else if left && !right {
                g.p1_facing_right = false;
            }
        }
        g.pad_sources.insert((p, source.to_owned()), mask);
        g.sync_joypads();
    }

    /// Enqueue a frame-exact P1 special-move macro calibrated at 60 Hz (auto-tracks P1 facing direction).
    pub fn trigger_macro(&self, name: &str) -> Result<NesSnapshot> {
        let mut g = self.inner.lock().expect("nes lock");
        if !g.loaded {
            bail!("请先载入卡带");
        }
        let ab = NesButton::A.mask() | NesButton::B.mask();
        let fwd = if g.p1_facing_right {
            NesButton::Right.mask()
        } else {
            NesButton::Left.mask()
        };
        g.p1_macro_queue.clear();
        g.dd2_smart_combo = None;
        let use_dd2_ram = g.system == ConsoleSystem::Nes && is_double_dragon_ii_name(&g.rom_name);
        match name {
            "jump" => {
                // Clean synchronized A+B jump (never mis-triggers a punch)
                for _ in 0..4 {
                    g.p1_macro_queue.push_back((ab, true));
                }
            }
            "hurricane" => {
                if use_dd2_ram {
                    g.dd2_smart_combo = Some(Dd2SmartCombo::Hurricane { phase: 0, timer: 0 });
                } else {
                    for _ in 0..4 {
                        g.p1_macro_queue.push_back((ab, true));
                    }
                    for _ in 0..12 {
                        g.p1_macro_queue.push_back((0, true));
                    }
                    for _ in 0..5 {
                        g.p1_macro_queue.push_back((ab, true));
                    }
                }
            }
            "hyper_knee" => {
                if use_dd2_ram {
                    g.dd2_smart_combo = Some(Dd2SmartCombo::RiseMove {
                        knee: true,
                        facing_right: g.p1_facing_right,
                        phase: 0,
                        timer: 0,
                    });
                } else {
                    for _ in 0..4 {
                        g.p1_macro_queue.push_back((ab, false));
                    }
                    for _ in 0..49 {
                        g.p1_macro_queue.push_back((0, false));
                    }
                    for _ in 0..6 {
                        g.p1_macro_queue.push_back((fwd | ab, false));
                    }
                }
            }
            "hyper_uppercut" => {
                if use_dd2_ram {
                    g.dd2_smart_combo = Some(Dd2SmartCombo::RiseMove {
                        knee: false,
                        facing_right: g.p1_facing_right,
                        phase: 0,
                        timer: 0,
                    });
                } else {
                    for _ in 0..4 {
                        g.p1_macro_queue.push_back((ab, false));
                    }
                    for _ in 0..49 {
                        g.p1_macro_queue.push_back((0, false));
                    }
                    for _ in 0..6 {
                        g.p1_macro_queue.push_back((ab, false));
                    }
                }
            }
            other => bail!("未知的出招宏：{other}"),
        }
        g.sync_joypads();
        Ok(g.snapshot())
    }

    pub fn remove_pad_source(&self, player: u8, source: &str) {
        let p = if player == 2 { 2 } else { 1 };
        let mut g = self.inner.lock().expect("nes lock");
        g.pad_sources.remove(&(p, source.to_owned()));
        g.sync_joypads();
    }

    /// Synchronously step `frames` frames (used in deterministic tests and AI step control).
    pub fn step_frames_sync(&self, frames: u32) -> Result<NesSnapshot> {
        let mut g = self.inner.lock().expect("nes lock");
        if !g.loaded {
            bail!("尚未插入卡带");
        }
        let was_paused = g.paused;
        g.paused = false;
        let mut last = None;
        for _ in 0..frames.clamp(1, 300) {
            if let Some(fb) = g.step_one_display_frame() {
                last = Some(fb);
            }
        }
        g.paused = was_paused;
        if let Some((w, h, fb)) = last {
            self.publish_filtered_frame(g.filter, w, h, fb);
        }
        Ok(g.snapshot())
    }

    pub fn press_for_frames(&self, player: u8, mask: u16, frames: u32) -> Result<NesSnapshot> {
        let p = if player == 2 { 2 } else { 1 };
        let mut g = self.inner.lock().expect("nes lock");
        if !g.loaded {
            bail!("请先载入卡带或演示卡带");
        }
        g.timed_presses.push(TimedPress {
            player: p,
            mask,
            frames_left: frames.clamp(1, 240),
        });
        g.sync_joypads();
        Ok(g.snapshot())
    }

    pub fn apply_action(&self, args: Value) -> Result<Value> {
        let action = args["action"]
            .as_str()
            .ok_or_else(|| anyhow!("missing required `action` field"))?;

        match action {
            "get_state" | "status" => Ok(serde_json::to_value(self.snapshot())?),
            "load_demo" => Ok(serde_json::to_value(self.load_demo()?)?),
            "load_rom" => {
                let raw = args["path"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `path` for load_rom"))?;
                Ok(serde_json::to_value(self.load_rom_path(Path::new(raw))?)?)
            }
            "unload" => Ok(serde_json::to_value(self.unload())?),
            "pause" | "toggle_pause" => {
                let mut g = self.inner.lock().expect("nes lock");
                let next = if action == "toggle_pause" {
                    !g.paused
                } else {
                    args["paused"].as_bool().unwrap_or(true)
                };
                g.paused = next;
                self.running_flag.store(g.loaded && !g.paused, Ordering::Relaxed);
                g.notice = Some(if next { "已暂停" } else { "继续运行" }.into());
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "reset" => {
                let hard = args["hard"].as_bool().unwrap_or(false);
                let mut g = self.inner.lock().expect("nes lock");
                if !g.loaded {
                    bail!("尚未插入卡带");
                }
                g.flush_sram_if_dirty();
                match g.system {
                    ConsoleSystem::Nes => {
                        g.deck.reset(if hard { ResetKind::Hard } else { ResetKind::Soft });
                    }
                    ConsoleSystem::Gba => {
                        if let Some(ref mut gba) = g.gba {
                            gba.reset();
                        }
                    }
                }
                g.frame_count = 0;
                g.paused = false;
                self.running_flag.store(true, Ordering::Relaxed);
                g.notice = Some(if hard { "已硬重启主机" } else { "已复位游戏" }.into());
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_options" => {
                let mut g = self.inner.lock().expect("nes lock");
                if let Some(m) = args["muted"].as_bool() {
                    g.muted = m;
                    if let Some(ref audio) = g.audio {
                        audio.set_muted(m);
                    }
                }
                if args["toggle_mute"].as_bool().unwrap_or(false) {
                    g.muted = !g.muted;
                    if let Some(ref audio) = g.audio {
                        audio.set_muted(g.muted);
                    }
                }
                let mut rerender_frame: Option<(DisplayFilter, u32, u32, Vec<u8>)> = None;
                if let Some(f) = args["filter"].as_str() {
                    let df = DisplayFilter::from_str(f);
                    // GBA is LCD; coerce NTSC CRT request to pixellate on GBA.
                    let effective = if g.system == ConsoleSystem::Gba && df == DisplayFilter::Ntsc {
                        DisplayFilter::Pixellate
                    } else {
                        df
                    };
                    g.filter = effective;
                    g.deck.set_filter(effective.nes_video_filter());
                    if g.loaded {
                        let raw = match g.system {
                            ConsoleSystem::Nes => {
                                Some((NES_WIDTH, NES_HEIGHT, g.deck.frame_buffer().to_vec()))
                            }
                            ConsoleSystem::Gba => g
                                .gba
                                .as_ref()
                                .map(|gba| (GBA_WIDTH, GBA_HEIGHT, gba.frame_rgba().to_vec())),
                        };
                        if let Some((w, h, fb)) = raw {
                            rerender_frame = Some((effective, w, h, fb));
                        }
                    }
                    g.notice = Some(match effective {
                        DisplayFilter::Xbrz4x => "已开启 xBRZ 4× 高清像素滤镜".into(),
                        DisplayFilter::Ntsc => "已切换 CRT NTSC 复古滤镜".into(),
                        DisplayFilter::Pixellate => "已切换原生锐利像素".into(),
                    });
                }
                if let Some(sp) = args["speed"].as_f64() {
                    let clamped = (sp as f32).clamp(0.5, 2.0);
                    g.speed = clamped;
                    g.deck.set_frame_speed(clamped);
                }
                let snap = g.snapshot();
                drop(g);
                if let Some((flt, w, h, fb)) = rerender_frame {
                    self.publish_filtered_frame(flt, w, h, fb);
                }
                Ok(serde_json::to_value(snap)?)
            }
            "save_state" => {
                let slot = args["slot"].as_u64().unwrap_or(0) as usize;
                if slot >= SAVE_SLOT_COUNT {
                    bail!("存档槽位必须在 0..{}", SAVE_SLOT_COUNT);
                }
                let mut g = self.inner.lock().expect("nes lock");
                if !g.loaded {
                    bail!("尚未插入卡带，无法即时存档");
                }
                let data = match g.system {
                    ConsoleSystem::Nes => {
                        let mut buf = Vec::new();
                        g.deck
                            .save_state(&mut buf)
                            .map_err(|e| anyhow!("即时存档失败：{e}"))?;
                        buf
                    }
                    ConsoleSystem::Gba => {
                        let gba = g
                            .gba
                            .as_ref()
                            .ok_or_else(|| anyhow!("GBA 核心未就绪"))?;
                        gba.save_state()?
                    }
                };
                let mut persisted = false;
                if let Some(ref store) = g.save_store {
                    store.save_slot(slot, &data)?;
                    persisted = true;
                }
                g.save_slots[slot] = Some(data);
                g.flush_sram_if_dirty();
                g.notice = Some(if persisted {
                    format!("已保存到本地存档槽位 {}", slot + 1)
                } else {
                    format!("已保存到即时存档槽位 {}", slot + 1)
                });
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "load_state" => {
                let slot = args["slot"].as_u64().unwrap_or(0) as usize;
                if slot >= SAVE_SLOT_COUNT {
                    bail!("存档槽位必须在 0..{}", SAVE_SLOT_COUNT);
                }
                let mut g = self.inner.lock().expect("nes lock");
                if !g.loaded {
                    bail!("尚未插入卡带，无法读档");
                }
                if g.save_slots[slot].is_none()
                    && let Some(ref store) = g.save_store
                {
                    g.save_slots[slot] = store.load_slot(slot);
                }
                let Some(data) = g.save_slots[slot].clone() else {
                    bail!("存档槽位 {} 为空", slot + 1);
                };
                let (w, h, fb) = match g.system {
                    ConsoleSystem::Nes => {
                        if let Err(primary_err) = g.deck.load_state(&mut Cursor::new(&data)) {
                            g.deck
                                .deserialize_state(&data)
                                .map_err(|_| anyhow!("即时读档失败：{primary_err}"))?;
                        }
                        g.flush_sram_if_dirty();
                        (NES_WIDTH, NES_HEIGHT, g.deck.frame_buffer().to_vec())
                    }
                    ConsoleSystem::Gba => {
                        let gba = g
                            .gba
                            .as_mut()
                            .ok_or_else(|| anyhow!("GBA 核心未就绪"))?;
                        let fb = gba.load_state(&data)?;
                        (GBA_WIDTH, GBA_HEIGHT, fb)
                    }
                };
                let expected = (w as usize) * (h as usize) * 4;
                if fb.len() >= expected {
                    self.publish_filtered_frame(g.filter, w, h, fb);
                }
                g.notice = Some(format!("已读取即时存档槽位 {}", slot + 1));
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "flush_sram" => {
                let mut g = self.inner.lock().expect("nes lock");
                if !g.loaded {
                    bail!("尚未插入卡带");
                }
                let saved = g.flush_sram_if_dirty();
                if saved {
                    g.notice = Some("已保存卡带电池存档".into());
                }
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "macro" => {
                let name = args["name"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `name` for macro"))?;
                Ok(serde_json::to_value(self.trigger_macro(name)?)?)
            }
            "press" => {
                let player = args["player"].as_u64().unwrap_or(1) as u8;
                let frames = args["frames"].as_u64().unwrap_or(12) as u32;
                let mask = if let Some(m) = args["mask"].as_u64() {
                    m as u16
                } else if let Some(arr) = args["buttons"].as_array() {
                    let names: Vec<String> = arr
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                    parse_button_list(&names)
                } else if let Some(s) = args["button"].as_str() {
                    NesButton::parse(s).map(NesButton::mask).unwrap_or(0)
                } else {
                    0
                };
                let snap = self.press_for_frames(player, mask, frames)?;
                Ok(json!({ "ok": true, "state": snap }))
            }
            "get_library" => Ok(serde_json::to_value(self.library_snapshot())?),
            "set_library_dir" => {
                let raw = args["dir"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `dir` for set_library_dir"))?;
                let sys = args["system"].as_str();
                Ok(serde_json::to_value(
                    self.set_library_dir_for_system(Path::new(raw), sys)?,
                )?)
            }
            "step_frames" => {
                let frames = args["frames"].as_u64().unwrap_or(10) as u32;
                Ok(serde_json::to_value(self.step_frames_sync(frames)?)?)
            }
            other => bail!("unknown nes action `{other}`"),
        }
    }
}

/// Global singleton NES console shared across HTTP routes, WebSocket netplay peers, and AI tools.
pub fn global_console() -> &'static NesConsole {
    static INSTANCE: OnceLock<NesConsole> = OnceLock::new();
    INSTANCE.get_or_init(|| NesConsole::new(true))
}

pub fn encode_rgba_to_png(rgba: &[u8]) -> Result<Vec<u8>> {
    encode_rgba_to_png_dims(rgba, NES_WIDTH, NES_HEIGHT)
}

pub fn encode_rgba_to_png_dims(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let needed = (width as usize) * (height as usize) * 4;
    if rgba.len() < needed {
        bail!("invalid retro RGBA buffer length: {} (expected {needed})", rgba.len());
    }
    let img = RgbaImage::from_raw(width, height, rgba[..needed].to_vec())
        .ok_or_else(|| anyhow!("failed to build RgbaImage ({width}x{height})"))?;
    let mut out = Cursor::new(Vec::with_capacity(24 * 1024));
    img.write_to(&mut out, ImageFormat::Png)
        .context("failed to encode retro frame PNG")?;
    Ok(out.into_inner())
}

/// Hybrid sleep + spin-yield pacing to prevent Windows 15.6 ms OS timer quantization jitter.
fn sleep_until_precise(deadline: Instant) {
    const SPIN_GUARD: Duration = Duration::from_micros(2_000);
    let now = Instant::now();
    if deadline <= now {
        return;
    }
    let rem = deadline - now;
    if rem > SPIN_GUARD {
        std::thread::sleep(rem - SPIN_GUARD);
    }
    while Instant::now() < deadline {
        std::thread::yield_now();
        std::hint::spin_loop();
    }
}

/// RAII guard requesting 1 ms multimedia timer granularity on Windows while the console is running.
struct WinHiResTimerGuard {
    #[cfg(windows)]
    active: bool,
}

impl WinHiResTimerGuard {
    fn acquire() -> Self {
        #[cfg(windows)]
        {
            #[link(name = "winmm")]
            unsafe extern "system" {
                fn timeBeginPeriod(uPeriod: u32) -> u32;
            }
            let active = unsafe { timeBeginPeriod(1) == 0 };
            Self { active }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }
}

impl Drop for WinHiResTimerGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.active {
            #[link(name = "winmm")]
            unsafe extern "system" {
                fn timeEndPeriod(uPeriod: u32) -> u32;
            }
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}

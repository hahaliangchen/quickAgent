//! Thread-safe NES/Famicom console runtime (`NesConsole`) driving `tetanes_core::ControlDeck`
//! at 60 Hz, supporting local keyboard, mobile WebSocket 2P netplay, AI co-op timed presses,
//! 4 instant save-state slots, NTSC CRT / crisp pixel video filters, and `.nes`/`.zip` cartridges.

use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex, OnceLock, RwLock,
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

use crate::arcade_macros::{build_arcade_macro_queue, detect_p1_facing_right_from_ram};
use crate::audio::{AUDIO_SAMPLE_RATE, NesAudioSink};
use crate::cartridge::{LoadedCartridge, clean_path_display, load_cartridge_from_path};
use crate::dd2_combo::{
    Dd2SmartCombo, FcMacroPlan, build_fc_macro_plan, is_double_dragon_ii_name,
    poll_dd2_smart_combo,
};
use crate::demo_rom::build_demo_nes_rom;
use crate::gba::{GBA_FRAME_US, GbaCore, resolve_gba_bios};
use crate::libretro::{LibretroCore, find_fbneo_core_path, missing_fbneo_core_guide};
use crate::model::{
    GBA_HEIGHT, GBA_WIDTH, NES_HEIGHT, NES_RGBA_LEN, NES_WIDTH, NesButton, NesLibrarySnapshot,
    NesSnapshot, NetplayStatus, SAVE_SLOT_COUNT, parse_button_list,
};
use crate::netplay::{
    NetplayRoomManager, encode_audio_packet, encode_video_packet,
};
use crate::netplay_client::NetplayGuestManager;
use crate::saves::{
    LibraryConfig, RomSaveStore, default_save_root, load_library_config, save_library_config,
    scan_combined_libraries, scan_rom_directory,
};
use crate::xbrz;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsoleSystem {
    Nes,
    Gba,
    Arcade,
}

impl ConsoleSystem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Nes => "nes",
            Self::Gba => "gba",
            Self::Arcade => "arcade",
        }
    }

    fn dimensions(self, arcade: Option<&LibretroCore>) -> (u32, u32) {
        match self {
            Self::Nes => (NES_WIDTH, NES_HEIGHT),
            Self::Gba => (GBA_WIDTH, GBA_HEIGHT),
            Self::Arcade => arcade.map(LibretroCore::dimensions).unwrap_or((320, 224)),
        }
    }

    fn base_frame_us(self, arcade: Option<&LibretroCore>) -> f64 {
        match self {
            Self::Nes => 16_639.26, // NTSC ~60.0988 Hz
            Self::Gba => GBA_FRAME_US, // GBA ~59.7275 Hz
            Self::Arcade => arcade.map(LibretroCore::base_frame_us).unwrap_or(16_666.67),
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

struct ConsoleInner {
    system: ConsoleSystem,
    deck: ControlDeck,
    gba: Option<GbaCore>,
    arcade: Option<LibretroCore>,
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
    /// Multi-source input map: `(player 1..=4, source_id) -> button_mask`.
    pad_sources: HashMap<(u8, String), u16>,
    timed_presses: Vec<TimedPress>,
    /// Frame-exact macro playback queues for 1P~4P: `(button_mask, allow_live_dpad)`.
    macro_queues: [VecDeque<(u16, bool)>; 4],
    /// Active read-only RAM state-machine combo for Double Dragon II (adapts to walk/stairs/knockdown).
    dd2_smart_combo: Option<Dd2SmartCombo>,
    /// Tracks each player's (`1P..=4P`) last horizontal facing direction (`true` = right, `false` = left).
    seat_facing_right: [bool; 4],
    save_slots: [Option<Vec<u8>>; SAVE_SLOT_COUNT],
    save_root: Option<PathBuf>,
    library_dir: Option<String>,
    gba_library_dir: Option<String>,
    arcade_library_dir: Option<String>,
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
            arcade: None,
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
            macro_queues: std::array::from_fn(|_| VecDeque::new()),
            dd2_smart_combo: None,
            seat_facing_right: [true; 4],
            save_slots: [None, None, None, None],
            library_dir: lib_cfg.dir,
            gba_library_dir: lib_cfg.gba_dir,
            arcade_library_dir: lib_cfg.arcade_dir,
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

    fn clear_loaded_state(&mut self) {
        let _ = self.deck.unload_rom();
        self.gba = None;
        self.arcade = None;
        self.system = ConsoleSystem::Nes;
        self.loaded = false;
        self.rom_name.clear();
        self.rom_path = None;
        self.is_demo = false;
        self.paused = false;
        self.frame_count = 0;
        self.timed_presses.clear();
        for q in &mut self.macro_queues {
            q.clear();
        }
        self.dd2_smart_combo = None;
        self.seat_facing_right = [true; 4];
        self.save_slots = [None, None, None, None];
        self.save_store = None;
        self.battery_backed = false;
        self.last_saved_sram.clear();
        self.sram_sync_counter = 0;
    }

    fn poll_dd2_smart_combo(&mut self, advance: bool) -> Option<(u16, bool)> {
        let ram = self.deck.wram();
        poll_dd2_smart_combo(&mut self.dd2_smart_combo, ram, advance)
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
        let idx = player.saturating_sub(1) as usize;
        if idx < 4
            && let Some(&(macro_mask, allow_dpad)) = self.macro_queues[idx].front()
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

    fn step_one_display_frame(&mut self, capture_audio: bool) -> Option<(u32, u32, Vec<u8>, Vec<f32>)> {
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
                for q in &mut self.macro_queues {
                    let _ = q.pop_front();
                }
                let _ = self.poll_dd2_smart_combo(true);

                let captured_audio = if capture_audio {
                    self.deck.audio_samples().to_vec()
                } else {
                    Vec::new()
                };
                if let Some(ref audio) = self.audio {
                    audio.push_samples(self.deck.audio_samples());
                }
                self.deck.clear_audio_samples();
                self.frame_count = self.frame_count.wrapping_add(1);
                self.sram_sync_counter = self.sram_sync_counter.wrapping_add(1);
                if self.battery_backed && self.sram_sync_counter % 60 == 0 {
                    self.flush_sram_if_dirty();
                }
                Some((
                    NES_WIDTH,
                    NES_HEIGHT,
                    self.deck.frame_buffer().to_vec(),
                    captured_audio,
                ))
            }
            ConsoleSystem::Gba => {
                let m1 = self.effective_pad_mask(1);
                let gba = self.gba.as_mut()?;
                match gba.step_frame(m1) {
                    Ok((rgba, samples)) => {
                        let out = rgba.to_vec();
                        let captured_audio = if capture_audio {
                            samples.to_vec()
                        } else {
                            Vec::new()
                        };
                        if let Some(ref audio) = self.audio {
                            audio.push_samples(samples);
                        }
                        for tp in &mut self.timed_presses {
                            tp.frames_left = tp.frames_left.saturating_sub(1);
                        }
                        self.timed_presses.retain(|tp| tp.frames_left > 0);
                        self.frame_count = self.frame_count.wrapping_add(1);
                        Some((GBA_WIDTH, GBA_HEIGHT, out, captured_audio))
                    }
                    Err(err) => {
                        self.paused = true;
                        self.notice = Some(format!("GBA 模拟运行暂停：{err}"));
                        None
                    }
                }
            }
            ConsoleSystem::Arcade => {
                let masks = [
                    self.effective_pad_mask(1),
                    self.effective_pad_mask(2),
                    self.effective_pad_mask(3),
                    self.effective_pad_mask(4),
                ];
                let rom_name = self.rom_name.clone();
                let arcade = self.arcade.as_mut()?;
                match arcade.step_frame(masks) {
                    Ok((w, h, rgba, samples)) => {
                        let out = rgba.to_vec();
                        let captured_audio = if capture_audio {
                            samples.to_vec()
                        } else {
                            Vec::new()
                        };
                        if let Some(ref audio) = self.audio {
                            audio.push_samples(samples);
                        }
                        let ram_facing =
                            detect_p1_facing_right_from_ram(&rom_name, arcade.system_ram_readonly());
                        if let Some(facing) = ram_facing {
                            self.seat_facing_right[0] = facing;
                        }
                        for tp in &mut self.timed_presses {
                            tp.frames_left = tp.frames_left.saturating_sub(1);
                        }
                        self.timed_presses.retain(|tp| tp.frames_left > 0);
                        for q in &mut self.macro_queues {
                            let _ = q.pop_front();
                        }
                        self.frame_count = self.frame_count.wrapping_add(1);
                        Some((w, h, out, captured_audio))
                    }
                    Err(err) => {
                        self.paused = true;
                        self.notice = Some(format!("街机模拟运行暂停：{err}"));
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
            if src.starts_with("ws:") || src.starts_with("np:") {
                if *p == 1 {
                    remote_p1 += 1;
                } else if *p == 2 {
                    remote_p2 += 1;
                }
            }
        }
        let (base_w, base_h) = self.system.dimensions(self.arcade.as_ref());
        let (frame_width, frame_height) = if self.filter == DisplayFilter::Xbrz4x {
            (base_w * 4, base_h * 4)
        } else {
            (base_w, base_h)
        };
        let arcade_core_available = find_fbneo_core_path().is_some();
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
            p3_mask: self.effective_pad_mask(3),
            p4_mask: self.effective_pad_mask(4),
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
            netplay: NetplayStatus::default(),
            arcade_core_available,
            arcade_core_hint: if arcade_core_available {
                None
            } else {
                Some(missing_fbneo_core_guide())
            },
            p1_facing_right: self.seat_facing_right[0],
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

/// Single-slot latest-frame-only mailbox decoupling xBRZ 4× CPU upscaling from the 60 Hz
/// emulation + audio thread so gameplay speed and audio never slow down on large arcade frames.
struct XbrzMailbox {
    pending: Mutex<Option<(u64, u32, u32, Arc<Vec<u8>>)>>,
    cv: Condvar,
    generation: AtomicU64,
}

impl XbrzMailbox {
    fn new() -> Self {
        Self {
            pending: Mutex::new(None),
            cv: Condvar::new(),
            generation: AtomicU64::new(1),
        }
    }

    fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut slot) = self.pending.lock() {
            *slot = None;
        }
    }

    fn submit_latest(&self, width: u32, height: u32, raw: Arc<Vec<u8>>) {
        let epoch = self.generation.load(Ordering::Acquire);
        if let Ok(mut slot) = self.pending.lock() {
            *slot = Some((epoch, width, height, raw));
            self.cv.notify_one();
        }
    }
}

/// Shared handle to the tri-core retro console runtime (FC/NES + GBA + FBNeo Arcade) + 1P~4P netplay.
#[derive(Clone)]
pub struct NesConsole {
    inner: Arc<Mutex<ConsoleInner>>,
    latest_frame: Arc<RwLock<(u32, u32, Arc<Vec<u8>>)>>,
    latest_raw_frame: Arc<RwLock<(u32, u32, Arc<Vec<u8>>)>>,
    frame_seq: Arc<AtomicU64>,
    running_flag: Arc<AtomicBool>,
    xbrz_mailbox: Arc<XbrzMailbox>,
    frame_tx: broadcast::Sender<Arc<Vec<u8>>>,
    raw_frame_tx: broadcast::Sender<Arc<Vec<u8>>>,
    audio_tx: broadcast::Sender<Arc<Vec<u8>>>,
    netplay_host: NetplayRoomManager,
    netplay_guest: NetplayGuestManager,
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
        let latest_frame = Arc::new(RwLock::new((NES_WIDTH, NES_HEIGHT, blank.clone())));
        let latest_raw_frame = Arc::new(RwLock::new((NES_WIDTH, NES_HEIGHT, blank)));
        let frame_seq = Arc::new(AtomicU64::new(0));
        let running_flag = Arc::new(AtomicBool::new(false));
        let xbrz_mailbox = Arc::new(XbrzMailbox::new());
        let (frame_tx, _) = broadcast::channel(4);
        let (raw_frame_tx, _) = broadcast::channel(2);
        let (audio_tx, _) = broadcast::channel(4);
        let netplay_host = NetplayRoomManager::new();
        let netplay_guest = NetplayGuestManager::new();

        let console = Self {
            inner,
            latest_frame,
            latest_raw_frame,
            frame_seq,
            running_flag,
            xbrz_mailbox,
            frame_tx,
            raw_frame_tx,
            audio_tx,
            netplay_host,
            netplay_guest,
        };
        if spawn_thread {
            console.spawn_xbrz_worker_thread();
            console.spawn_emulation_thread();
        }
        console
    }

    fn spawn_xbrz_worker_thread(&self) {
        let mailbox = self.xbrz_mailbox.clone();
        let latest_frame = self.latest_frame.clone();
        let frame_seq = self.frame_seq.clone();
        let _ = std::thread::Builder::new()
            .name("qa-retro-xbrz".into())
            .spawn(move || {
                loop {
                    let job = {
                        let Ok(mut guard) = mailbox.pending.lock() else {
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        };
                        while guard.is_none() {
                            guard = match mailbox.cv.wait(guard) {
                                Ok(g) => g,
                                Err(e) => e.into_inner(),
                            };
                        }
                        guard.take()
                    };
                    let Some((epoch, w, h, raw)) = job else {
                        continue;
                    };
                    if mailbox.generation.load(Ordering::Acquire) != epoch {
                        continue;
                    }
                    let (ow, oh, up) = xbrz::upscale_4x_rgba(&raw, w, h);
                    if mailbox.generation.load(Ordering::Acquire) == epoch {
                        if let Ok(mut slot) = latest_frame.write() {
                            *slot = (ow, oh, Arc::new(up));
                        }
                        frame_seq.fetch_add(1, Ordering::Release);
                    }
                }
            });
    }

    fn publish_frame(&self, width: u32, height: u32, rgba: Vec<u8>) {
        self.xbrz_mailbox.invalidate();
        let shared = Arc::new(rgba);
        if let Ok(mut slot) = self.latest_frame.write() {
            *slot = (width, height, shared);
        }
        self.frame_seq.fetch_add(1, Ordering::Release);
    }

    fn publish_filtered_frame(&self, filter: DisplayFilter, width: u32, height: u32, rgba: Vec<u8>) {
        self.xbrz_mailbox.invalidate();
        let raw_shared = Arc::new(rgba);
        if let Ok(mut raw_slot) = self.latest_raw_frame.write() {
            *raw_slot = (width, height, raw_shared.clone());
        }
        if filter == DisplayFilter::Xbrz4x {
            let (ow, oh, up) = xbrz::upscale_4x_rgba(&raw_shared, width, height);
            if let Ok(mut slot) = self.latest_frame.write() {
                *slot = (ow, oh, Arc::new(up));
            }
        } else if let Ok(mut slot) = self.latest_frame.write() {
            *slot = (width, height, raw_shared.clone());
        }
        let seq = self.frame_seq.fetch_add(1, Ordering::Release) + 1;
        if self.raw_frame_tx.receiver_count() > 0 {
            if let Ok(pkt) = encode_video_packet(seq as u32, width as u16, height as u16, &raw_shared) {
                let _ = self.raw_frame_tx.send(Arc::new(pkt));
            }
        }
    }

    fn spawn_emulation_thread(&self) {
        let inner = self.inner.clone();
        let latest_frame = self.latest_frame.clone();
        let latest_raw_frame = self.latest_raw_frame.clone();
        let frame_seq = self.frame_seq.clone();
        let running_flag = self.running_flag.clone();
        let xbrz_mailbox = self.xbrz_mailbox.clone();
        let frame_tx = self.frame_tx.clone();
        let raw_frame_tx = self.raw_frame_tx.clone();
        let audio_tx = self.audio_tx.clone();

        let _ = std::thread::Builder::new()
            .name("qa-retro-60hz".into())
            .spawn(move || {
                let mut hi_res_guard: Option<WinHiResTimerGuard> = None;
                let mut next_tick = Instant::now();
                let mut ws_decimate = 0u64;
                let mut netplay_seq = 0u32;
                let mut was_xbrz = false;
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
                    let want_audio = audio_tx.receiver_count() > 0;
                    let (frame_opt, speed, base_us, filter) = {
                        let Ok(mut g) = inner.lock() else {
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        };
                        let sp = g.speed.clamp(0.5, 2.0);
                        let us = g.system.base_frame_us(g.arcade.as_ref());
                        let flt = g.filter;
                        (g.step_one_display_frame(want_audio), sp, us, flt)
                    };
                    if let Some((w, h, rgba, audio_samples)) = frame_opt {
                        let raw_shared = Arc::new(rgba);
                        if let Ok(mut raw_slot) = latest_raw_frame.write() {
                            *raw_slot = (w, h, raw_shared.clone());
                        }
                        if filter == DisplayFilter::Xbrz4x {
                            was_xbrz = true;
                            // Offload xBRZ 4x to the dedicated latest-frame worker so the 60 Hz
                            // emulation + audio loop NEVER drops into slow motion on large arcade frames!
                            xbrz_mailbox.submit_latest(w, h, raw_shared.clone());
                        } else {
                            if was_xbrz {
                                xbrz_mailbox.invalidate();
                                was_xbrz = false;
                            }
                            if let Ok(mut slot) = latest_frame.write() {
                                *slot = (w, h, raw_shared.clone());
                            }
                            frame_seq.fetch_add(1, Ordering::Release);
                        }
                        netplay_seq = netplay_seq.wrapping_add(1);

                        // Broadcast lightweight compressed native frames to desktop netplay guests at 60 FPS
                        // (guests apply xBRZ 4x locally for zero extra bandwidth).
                        if raw_frame_tx.receiver_count() > 0 {
                            if let Ok(pkt) =
                                encode_video_packet(netplay_seq, w as u16, h as u16, &raw_shared)
                            {
                                let _ = raw_frame_tx.send(Arc::new(pkt));
                            }
                        }
                        if want_audio && !audio_samples.is_empty() {
                            let pkt =
                                encode_audio_packet(AUDIO_SAMPLE_RATE as u32, &audio_samples);
                            let _ = audio_tx.send(Arc::new(pkt));
                        }

                        // Broadcast native-resolution PNG frames to browser WebSocket peers at ~30 FPS
                        // only when at least one browser peer is subscribed.
                        ws_decimate = ws_decimate.wrapping_add(1);
                        if frame_tx.receiver_count() > 0 && ws_decimate % 2 == 0 {
                            if let Ok(png) = encode_rgba_to_png_dims(&raw_shared, w, h) {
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

    pub fn subscribe_netplay_raw_frames(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.raw_frame_tx.subscribe()
    }

    pub fn subscribe_netplay_audio(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.audio_tx.subscribe()
    }

    pub fn current_system_name(&self) -> String {
        self.inner
            .lock()
            .map(|g| g.system.as_str().to_owned())
            .unwrap_or_else(|_| "nes".into())
    }

    pub fn room_meta_for_netplay(&self) -> (bool, String, bool) {
        self.inner
            .lock()
            .map(|g| (g.loaded, g.rom_name.clone(), g.paused))
            .unwrap_or((false, String::new(), false))
    }

    pub fn encode_current_raw_video_packet(&self) -> Option<Vec<u8>> {
        let seq = self.frame_seq.load(Ordering::Acquire) as u32;
        let (w, h, raw) = self
            .latest_raw_frame
            .read()
            .ok()
            .map(|g| (g.0, g.1, g.2.clone()))?;
        encode_video_packet(seq, w as u16, h as u16, &raw).ok()
    }

    pub fn render_native_frame_png(&self) -> Result<Vec<u8>> {
        let (w, h, raw) = self
            .latest_raw_frame
            .read()
            .map(|g| (g.0, g.1, g.2.clone()))
            .unwrap_or_else(|_| (NES_WIDTH, NES_HEIGHT, Arc::new(vec![0u8; NES_RGBA_LEN])));
        encode_rgba_to_png_dims(&raw, w, h)
    }

    /// Apply the guest's local video filter (including xBRZ 4x) to a decoded native frame from the host.
    pub fn publish_guest_remote_frame(&self, width: u32, height: u32, raw_shared: Arc<Vec<u8>>) {
        self.xbrz_mailbox.invalidate();
        let filter = self
            .inner
            .lock()
            .map(|g| g.filter)
            .unwrap_or(DisplayFilter::Pixellate);
        if let Ok(mut raw_slot) = self.latest_raw_frame.write() {
            *raw_slot = (width, height, raw_shared.clone());
        }
        if filter == DisplayFilter::Xbrz4x {
            let (ow, oh, up) = xbrz::upscale_4x_rgba(&raw_shared, width, height);
            if let Ok(mut slot) = self.latest_frame.write() {
                *slot = (ow, oh, Arc::new(up));
            }
        } else if let Ok(mut slot) = self.latest_frame.write() {
            *slot = (width, height, raw_shared);
        }
        self.frame_seq.fetch_add(1, Ordering::Release);
    }

    /// Feed low-latency host PCM audio into the guest's local audio sink (respecting guest mute).
    pub fn push_guest_audio_samples(&self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        if let Ok(g) = self.inner.lock() {
            if !g.muted
                && let Some(ref audio) = g.audio
            {
                audio.push_samples(samples);
            }
        }
    }

    pub fn snapshot(&self) -> NesSnapshot {
        let (mut snap, seat_facing) = {
            let g = self.inner.lock().expect("nes lock");
            (g.snapshot(), g.seat_facing_right)
        };
        if let Some(guest) = self.netplay_guest.snapshot() {
            snap.loaded = guest.remote_loaded || guest.last_raw_frame.is_some();
            if !guest.remote_system.is_empty() {
                snap.system = guest.remote_system.clone();
            }
            snap.rom_name = if !guest.remote_rom_name.is_empty() {
                guest.remote_rom_name.clone()
            } else {
                format!("联机房间 {}", guest.target_addr)
            };
            snap.paused = guest.remote_paused;
            let (rw, rh) = guest
                .last_raw_frame
                .as_ref()
                .map(|(w, h, _)| (*w, *h))
                .unwrap_or_else(|| {
                    if snap.system == "gba" {
                        (GBA_WIDTH, GBA_HEIGHT)
                    } else {
                        (NES_WIDTH, NES_HEIGHT)
                    }
                });
            let (fw, fh) = if snap.filter == "xbrz4x" {
                (rw * 4, rh * 4)
            } else {
                (rw, rh)
            };
            snap.frame_width = fw;
            snap.frame_height = fh;
            snap.netplay = guest.to_netplay_status();
        } else {
            let np = self.netplay_host.status(&snap.system);
            if np.mode == "host" && (1..=4).contains(&np.host_seat) {
                snap.p1_facing_right = seat_facing[(np.host_seat - 1) as usize];
            }
            let mut r1 = snap.remote_p1_count;
            let mut r2 = snap.remote_p2_count;
            for peer in &np.peers {
                if peer.seat == 1 {
                    r1 = r1.max(1);
                } else if peer.seat == 2 {
                    r2 = r2.max(1);
                }
            }
            snap.remote_p1_count = r1;
            snap.remote_p2_count = r2;
            snap.netplay = np;
        }
        snap
    }

    pub fn library_snapshot(&self) -> NesLibrarySnapshot {
        let (nes_dir, gba_dir, arcade_dir, save_root) = {
            let mut g = self.inner.lock().expect("nes lock");
            if g.library_dir.is_none()
                && g.gba_library_dir.is_none()
                && g.arcade_library_dir.is_none()
                && let Some(ref root) = g.save_root
            {
                let cfg = load_library_config(root);
                g.library_dir = cfg.dir;
                g.gba_library_dir = cfg.gba_dir;
                g.arcade_library_dir = cfg.arcade_dir;
            }
            (
                g.library_dir.clone(),
                g.gba_library_dir.clone(),
                g.arcade_library_dir.clone(),
                g.save_root.clone(),
            )
        };
        let (dir, gba_dir, arcade_dir, roms) = scan_combined_libraries(
            nes_dir.as_deref(),
            gba_dir.as_deref(),
            arcade_dir.as_deref(),
            save_root.as_deref(),
        );
        NesLibrarySnapshot {
            dir,
            gba_dir,
            arcade_dir,
            roms,
        }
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
        let target_sys = match explicit_system {
            Some(s) if s.eq_ignore_ascii_case("arcade") || s.eq_ignore_ascii_case("fbneo") => {
                "arcade"
            }
            Some(s) if s.eq_ignore_ascii_case("gba") => "gba",
            Some(s) if s.eq_ignore_ascii_case("nes") || s.eq_ignore_ascii_case("fc") => "nes",
            _ => {
                let gba_cnt = scanned.iter().filter(|r| r.system == "gba").count();
                let nes_cnt = scanned.iter().filter(|r| r.system == "nes").count();
                let arc_cnt = scanned.iter().filter(|r| r.system == "arcade").count();
                if arc_cnt > gba_cnt && arc_cnt > nes_cnt {
                    "arcade"
                } else if gba_cnt > nes_cnt {
                    "gba"
                } else {
                    "nes"
                }
            }
        };
        let (nes_dir, gba_dir, arcade_dir) = {
            let mut g = self.inner.lock().expect("nes lock");
            match target_sys {
                "arcade" => g.arcade_library_dir = Some(resolved.clone()),
                "gba" => g.gba_library_dir = Some(resolved.clone()),
                _ => g.library_dir = Some(resolved.clone()),
            }
            (
                g.library_dir.clone(),
                g.gba_library_dir.clone(),
                g.arcade_library_dir.clone(),
            )
        };
        if let Some(ref root) = save_root {
            save_library_config(
                root,
                &LibraryConfig {
                    dir: nes_dir.clone(),
                    gba_dir: gba_dir.clone(),
                    arcade_dir: arcade_dir.clone(),
                },
            )?;
        }
        let (dir, gba_dir, arcade_dir, all_roms) = scan_combined_libraries(
            nes_dir.as_deref(),
            gba_dir.as_deref(),
            arcade_dir.as_deref(),
            save_root.as_deref(),
        );
        {
            let mut g = self.inner.lock().expect("nes lock");
            let label = match target_sys {
                "arcade" => " 街机 ",
                "gba" => " GBA ",
                _ => " FC ",
            };
            g.notice = Some(format!(
                "已载入{label}卡带目录（当前库共 {} 款游戏）",
                all_roms.len()
            ));
        }
        Ok(NesLibrarySnapshot {
            dir,
            gba_dir,
            arcade_dir,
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
        match load_cartridge_from_path(Path::new(&clean))? {
            LoadedCartridge::Nes { name, bytes } => {
                self.load_rom_bytes(&name, Some(clean), &bytes, false)
            }
            LoadedCartridge::Gba { name, bytes } => {
                self.load_gba_rom_bytes(&name, Some(clean), bytes)
            }
            LoadedCartridge::Arcade { name } => self.load_arcade_rom(&name, clean),
        }
    }

    fn clear_blank_screen_and_notify(&self) {
        self.publish_frame(NES_WIDTH, NES_HEIGHT, vec![0u8; NES_RGBA_LEN]);
        if let Ok(mut raw) = self.latest_raw_frame.write() {
            *raw = (NES_WIDTH, NES_HEIGHT, Arc::new(vec![0u8; NES_RGBA_LEN]));
        }
        self.netplay_host.notify_console_changed(self);
    }

    fn load_arcade_rom(&self, name: &str, rom_path: String) -> Result<NesSnapshot> {
        // Fail fast BEFORE interrupting any currently running FC/GBA game if FBNeo core is missing.
        let Some(core_path) = find_fbneo_core_path() else {
            bail!("{}", missing_fbneo_core_guide());
        };
        self.load_arcade_rom_with_core(name, rom_path, &core_path)
    }

    pub(crate) fn load_arcade_rom_with_core(
        &self,
        name: &str,
        rom_path: String,
        core_path: &Path,
    ) -> Result<NesSnapshot> {
        let save_root = self.inner.lock().expect("nes lock").save_root.clone();
        // Compute streaming 64 KiB FNV-1a save key BEFORE unloading old game (zero full-zip RAM spike).
        let save_store = match save_root.as_deref() {
            Some(root) => Some(RomSaveStore::from_path(root, Path::new(&rom_path))?),
            None => None,
        };

        self.netplay_guest.leave();
        self.running_flag.store(false, Ordering::Release);
        let mut g = self.inner.lock().expect("nes lock");
        g.flush_sram_if_dirty();
        // Fully clear previous loaded state before dropping/reloading FBNeo so a load error
        // NEVER leaves a half-zombie (`loaded = true`, stale `rom_name`, spinning thread) state.
        g.clear_loaded_state();

        let core = match LibretroCore::load_with_core(
            core_path,
            Path::new(&rom_path),
            save_root.as_deref(),
        ) {
            Ok(c) => c,
            Err(err) => {
                g.notice = Some(format!("载入街机 ROM 失败：{name}"));
                drop(g);
                self.clear_blank_screen_and_notify();
                return Err(err);
            }
        };
        let loaded_slots = save_store
            .as_ref()
            .map(RomSaveStore::load_all_slots)
            .unwrap_or([None, None, None, None]);
        let slot_count = loaded_slots.iter().filter(|s| s.is_some()).count();
        let core_label = core.core_name().to_owned();

        g.system = ConsoleSystem::Arcade;
        g.arcade = Some(core);
        g.loaded = true;
        g.rom_name = name.to_owned();
        g.rom_path = Some(rom_path);
        if g.filter == DisplayFilter::Ntsc {
            g.filter = DisplayFilter::Pixellate;
        }
        g.save_slots = loaded_slots;
        g.save_store = save_store;
        g.notice = Some(if slot_count > 0 {
            format!("已启动街机（{core_label}）：{name}（已有 {slot_count} 个本地存档）")
        } else {
            format!("已启动街机（{core_label}）：{name} · 按 C / Shift 投币，Enter 开始")
        });

        let mut last_frame = None;
        for _ in 0..3 {
            if let Some((w, h, fb, _)) = g.step_one_display_frame(false) {
                last_frame = Some((w, h, fb));
            }
        }
        let filter = g.filter;
        drop(g);
        if let Some((w, h, fb)) = last_frame {
            self.publish_filtered_frame(filter, w, h, fb);
        }
        self.running_flag.store(true, Ordering::Release);
        self.netplay_host.notify_console_changed(self);
        Ok(self.snapshot())
    }

    fn load_gba_rom_bytes(
        &self,
        name: &str,
        rom_path: Option<String>,
        bytes: Vec<u8>,
    ) -> Result<NesSnapshot> {
        let save_root = self.inner.lock().expect("nes lock").save_root.clone();
        // Resolve GBA BIOS & construct core BEFORE touching the currently running game.
        let bios_bytes = resolve_gba_bios(rom_path.as_deref().map(Path::new), save_root.as_deref())?;
        let save_store = save_root
            .as_ref()
            .map(|root| RomSaveStore::new(root, false, &bytes));
        let loaded_slots = save_store
            .as_ref()
            .map(RomSaveStore::load_all_slots)
            .unwrap_or([None, None, None, None]);
        let slot_count = loaded_slots.iter().filter(|s| s.is_some()).count();
        let core = GbaCore::load(bytes, bios_bytes, save_store.clone())?;
        let battery_backed = core.has_save_memory();

        self.netplay_guest.leave();
        self.running_flag.store(false, Ordering::Release);
        let mut g = self.inner.lock().expect("nes lock");
        g.flush_sram_if_dirty();
        g.clear_loaded_state();

        g.system = ConsoleSystem::Gba;
        g.gba = Some(core);
        g.loaded = true;
        g.rom_name = name.to_owned();
        g.rom_path = rom_path;
        g.save_slots = loaded_slots;
        g.save_store = save_store;
        g.battery_backed = battery_backed;
        g.notice = Some(if slot_count > 0 {
            format!("已插入 GBA 卡带：{name}（已有 {slot_count} 个本地存档）")
        } else {
            format!("已插入 GBA 卡带：{name}")
        });

        let mut last_frame = None;
        for _ in 0..3 {
            if let Some((w, h, fb, _)) = g.step_one_display_frame(false) {
                last_frame = Some((w, h, fb));
            }
        }
        let filter = g.filter;
        drop(g);
        if let Some((w, h, fb)) = last_frame {
            self.publish_filtered_frame(filter, w, h, fb);
        }
        self.running_flag.store(true, Ordering::Release);
        self.netplay_host.notify_console_changed(self);
        Ok(self.snapshot())
    }

    fn load_rom_bytes(
        &self,
        name: &str,
        rom_path: Option<String>,
        bytes: &[u8],
        is_demo: bool,
    ) -> Result<NesSnapshot> {
        self.netplay_guest.leave();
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
        g.arcade = None;
        g.loaded = true;
        g.rom_name = name.to_owned();
        g.rom_path = rom_path;
        g.is_demo = is_demo;
        g.paused = false;
        g.frame_count = 0;
        g.timed_presses.clear();
        for q in &mut g.macro_queues {
            q.clear();
        }
        g.dd2_smart_combo = None;
        g.seat_facing_right = [true; 4];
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
            if let Some((w, h, fb, _)) = g.step_one_display_frame(false) {
                last_frame = Some((w, h, fb));
            }
        }
        let filter_out = g.filter;
        drop(g);
        if let Some((w, h, fb)) = last_frame {
            self.publish_filtered_frame(filter_out, w, h, fb);
        }
        self.running_flag.store(true, Ordering::Relaxed);
        self.netplay_host.notify_console_changed(self);
        Ok(self.snapshot())
    }

    pub fn unload(&self) -> NesSnapshot {
        self.netplay_guest.leave();
        self.running_flag.store(false, Ordering::Release);
        let mut g = self.inner.lock().expect("nes lock");
        let saved_sram = g.flush_sram_if_dirty();
        g.clear_loaded_state();
        g.notice = Some(if saved_sram {
            "已弹出卡带（已保存本地存档）".into()
        } else {
            "已弹出卡带".into()
        });
        drop(g);
        self.clear_blank_screen_and_notify();
        self.snapshot()
    }

    pub fn set_pad_source(&self, player: u8, source: &str, mask: u16) {
        if source == "local" {
            if self.netplay_guest.is_guest() {
                if player == 1 {
                    let _ = self.netplay_guest.send_input(mask);
                }
                return;
            }
            if self.netplay_host.is_hosting() && player == 1 {
                let seat = self.netplay_host.host_seat();
                if !(1..=4).contains(&seat) {
                    self.remove_all_pad_sources_for("local");
                    return;
                }
                self.set_remote_pad_source(seat, source, mask);
                return;
            }
        }
        self.set_remote_pad_source(player, source, mask);
    }

    /// Direct seat-indexed (`1..=4`) pad source update used by remote netplay peers and resolved host input.
    pub fn set_remote_pad_source(&self, player: u8, source: &str, mask: u16) {
        let p = player.clamp(1, 4);
        let mut g = self.inner.lock().expect("nes lock");
        let left = (mask & NesButton::Left.mask()) != 0;
        let right = (mask & NesButton::Right.mask()) != 0;
        if right && !left {
            g.seat_facing_right[(p - 1) as usize] = true;
        } else if left && !right {
            g.seat_facing_right[(p - 1) as usize] = false;
        }
        g.pad_sources.insert((p, source.to_owned()), mask);
        g.sync_joypads();
    }

    pub fn remove_all_pad_sources_for(&self, source: &str) {
        let mut g = self.inner.lock().expect("nes lock");
        g.pad_sources.retain(|(_, s), _| s != source);
        g.sync_joypads();
    }

    /// Enqueue a frame-exact special-move macro for the local caller's active seat
    /// (forwards over WebSocket when acting as a netplay guest, routes to `host_seat` when hosting,
    /// and targets 1P in solo mode).
    pub fn trigger_macro(&self, name: &str) -> Result<NesSnapshot> {
        if self.netplay_guest.is_guest() {
            let _ = self.netplay_guest.send_macro(name);
            return Ok(self.snapshot());
        }
        let seat = if self.netplay_host.is_hosting() {
            self.netplay_host.host_seat()
        } else {
            1
        };
        if !(1..=4).contains(&seat) {
            return Ok(self.snapshot());
        }
        self.trigger_macro_for_seat(seat, name)
    }

    /// Enqueue a frame-exact special-move macro directly onto `seat` (`1..=4`) on the local console.
    pub fn trigger_macro_for_seat(&self, seat: u8, name: &str) -> Result<NesSnapshot> {
        let seat = seat.clamp(1, 4);
        let idx = (seat - 1) as usize;
        let mut g = self.inner.lock().expect("nes lock");
        if !g.loaded {
            bail!("请先载入卡带");
        }
        if g.system == ConsoleSystem::Arcade {
            if seat == 1 {
                let rom_name = g.rom_name.clone();
                if let Some(ref mut arcade) = g.arcade
                    && let Some(ram_facing) =
                        detect_p1_facing_right_from_ram(&rom_name, arcade.system_ram_readonly())
                {
                    g.seat_facing_right[0] = ram_facing;
                }
            }
            let seq = build_arcade_macro_queue(name, g.seat_facing_right[idx])?;
            g.macro_queues[idx].clear();
            if seat == 1 {
                g.dd2_smart_combo = None;
            }
            for step in seq {
                g.macro_queues[idx].push_back(step);
            }
            drop(g);
            return Ok(self.snapshot());
        }
        g.macro_queues[idx].clear();
        if seat == 1 {
            g.dd2_smart_combo = None;
        }
        let use_dd2_ram =
            seat == 1 && g.system == ConsoleSystem::Nes && is_double_dragon_ii_name(&g.rom_name);
        match build_fc_macro_plan(name, use_dd2_ram, g.seat_facing_right[idx])? {
            FcMacroPlan::Smart(combo) => g.dd2_smart_combo = Some(combo),
            FcMacroPlan::Queue(steps) => {
                for step in steps {
                    g.macro_queues[idx].push_back(step);
                }
            }
        }
        g.sync_joypads();
        drop(g);
        Ok(self.snapshot())
    }

    pub fn remove_pad_source(&self, player: u8, source: &str) {
        let p = player.clamp(1, 4);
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
        let want_audio = self.audio_tx.receiver_count() > 0;
        let mut last = None;
        let mut last_audio = Vec::new();
        for _ in 0..frames.clamp(1, 300) {
            if let Some((w, h, fb, aud)) = g.step_one_display_frame(want_audio) {
                last = Some((w, h, fb));
                if !aud.is_empty() {
                    last_audio = aud;
                }
            }
        }
        g.paused = was_paused;
        let filter = g.filter;
        drop(g);
        if let Some((w, h, fb)) = last {
            self.publish_filtered_frame(filter, w, h, fb);
        }
        if want_audio && !last_audio.is_empty() {
            let pkt = encode_audio_packet(AUDIO_SAMPLE_RATE as u32, &last_audio);
            let _ = self.audio_tx.send(Arc::new(pkt));
        }
        Ok(self.snapshot())
    }

    pub fn press_for_frames(&self, player: u8, mask: u16, frames: u32) -> Result<NesSnapshot> {
        if player == 1 {
            if self.netplay_guest.is_guest() {
                let _ = self.netplay_guest.send_press(mask, frames.clamp(1, 240));
                return Ok(self.snapshot());
            }
            if self.netplay_host.is_hosting() {
                let seat = self.netplay_host.host_seat();
                if !(1..=4).contains(&seat) {
                    return Ok(self.snapshot());
                }
                return self.press_for_seat_frames(seat, mask, frames);
            }
        }
        self.press_for_seat_frames(player, mask, frames)
    }

    /// Direct seat-indexed (`1..=4`) timed button press (used by local resolved seats and WS peers).
    pub fn press_for_seat_frames(&self, player: u8, mask: u16, frames: u32) -> Result<NesSnapshot> {
        let p = player.clamp(1, 4);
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
        drop(g);
        Ok(self.snapshot())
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
                {
                    let mut g = self.inner.lock().expect("nes lock");
                    let next = if action == "toggle_pause" {
                        !g.paused
                    } else {
                        args["paused"].as_bool().unwrap_or(true)
                    };
                    g.paused = next;
                    self.running_flag.store(
                        g.loaded && !g.paused && !self.netplay_guest.is_guest(),
                        Ordering::Relaxed,
                    );
                    g.notice = Some(if next { "已暂停" } else { "继续运行" }.into());
                }
                self.netplay_host.notify_console_changed(self);
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "reset" => {
                let hard = args["hard"].as_bool().unwrap_or(false);
                {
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
                        ConsoleSystem::Arcade => {
                            if let Some(ref mut arcade) = g.arcade {
                                arcade.reset();
                            }
                        }
                    }
                    g.frame_count = 0;
                    g.paused = false;
                    self.running_flag
                        .store(!self.netplay_guest.is_guest(), Ordering::Relaxed);
                    g.notice = Some(if hard { "已硬重启主机" } else { "已复位游戏" }.into());
                }
                self.netplay_host.notify_console_changed(self);
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "set_options" => {
                let is_guest = self.netplay_guest.is_guest();
                let mut rerender_frame: Option<(DisplayFilter, u32, u32, Arc<Vec<u8>>)> = None;
                {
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
                    if let Some(f) = args["filter"].as_str() {
                        let df = DisplayFilter::from_str(f);
                        let effective = if (g.system != ConsoleSystem::Nes || is_guest)
                            && df == DisplayFilter::Ntsc
                        {
                            DisplayFilter::Pixellate
                        } else {
                            df
                        };
                        g.filter = effective;
                        g.deck.set_filter(effective.nes_video_filter());
                        if is_guest {
                            if let Some((w, h, fb)) = self.netplay_guest.last_raw_frame() {
                                rerender_frame = Some((effective, w, h, fb));
                            }
                        } else if g.loaded {
                            let raw = match g.system {
                                ConsoleSystem::Nes => {
                                    Some((NES_WIDTH, NES_HEIGHT, g.deck.frame_buffer().to_vec()))
                                }
                                ConsoleSystem::Gba => g
                                    .gba
                                    .as_ref()
                                    .map(|gba| (GBA_WIDTH, GBA_HEIGHT, gba.frame_rgba().to_vec())),
                                ConsoleSystem::Arcade => g.arcade.as_ref().map(|arc| {
                                    let (w, h, fb) = arc.frame_rgba();
                                    (w, h, fb.to_vec())
                                }),
                            };
                            if let Some((w, h, fb)) = raw {
                                rerender_frame = Some((effective, w, h, Arc::new(fb)));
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
                }
                if let Some((flt, w, h, fb)) = rerender_frame {
                    if is_guest {
                        self.publish_guest_remote_frame(w, h, fb);
                    } else {
                        self.publish_filtered_frame(flt, w, h, fb.as_ref().clone());
                    }
                }
                Ok(serde_json::to_value(self.snapshot())?)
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
                    ConsoleSystem::Arcade => {
                        let arc = g
                            .arcade
                            .as_mut()
                            .ok_or_else(|| anyhow!("街机核心未就绪"))?;
                        arc.save_state()?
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
                drop(g);
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "load_state" => {
                let slot = args["slot"].as_u64().unwrap_or(0) as usize;
                if slot >= SAVE_SLOT_COUNT {
                    bail!("存档槽位必须在 0..{}", SAVE_SLOT_COUNT);
                }
                let (filter, w, h, fb) = {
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
                        ConsoleSystem::Arcade => {
                            let arc = g
                                .arcade
                                .as_mut()
                                .ok_or_else(|| anyhow!("街机核心未就绪"))?;
                            arc.load_state(&data)?
                        }
                    };
                    g.notice = Some(format!("已读取即时存档槽位 {}", slot + 1));
                    (g.filter, w, h, fb)
                };
                let expected = (w as usize) * (h as usize) * 4;
                if fb.len() >= expected {
                    self.publish_filtered_frame(filter, w, h, fb);
                }
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "flush_sram" => {
                {
                    let mut g = self.inner.lock().expect("nes lock");
                    if !g.loaded {
                        bail!("尚未插入卡带");
                    }
                    let saved = g.flush_sram_if_dirty();
                    if saved {
                        g.notice = Some("已保存卡带电池存档".into());
                    }
                }
                Ok(serde_json::to_value(self.snapshot())?)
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
            "netplay_start" => {
                self.netplay_guest.leave();
                let port = args["port"].as_u64().unwrap_or(0).min(u16::MAX as u64) as u16;
                let pin = args["pin"].as_str().map(str::to_owned);
                let max_players = args["max_players"]
                    .as_u64()
                    .map(|v| (v as u8).clamp(1, 4));
                let np = self.netplay_host.start_room(self.clone(), port, pin, max_players)?;
                {
                    let mut g = self.inner.lock().expect("nes lock");
                    g.notice = Some(format!(
                        "多人联机房间已开启（端口 {}，仅暴露游戏路由）",
                        np.port
                    ));
                }
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "netplay_stop" => {
                self.netplay_host.stop_room(self);
                {
                    let mut g = self.inner.lock().expect("nes lock");
                    g.notice = Some("已关闭联机房间并释放端口".into());
                }
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "netplay_assign_seat" => {
                let target = args["target"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `target` for netplay_assign_seat"))?;
                let seat = args["seat"]
                    .as_u64()
                    .ok_or_else(|| anyhow!("missing `seat` for netplay_assign_seat"))?
                    as u8;
                let _ = self.netplay_host.host_assign_seat(self, target, seat)?;
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "netplay_join" => {
                let addr = args["addr"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `addr` for netplay_join"))?;
                let pin = args["pin"].as_str();
                let name = args["name"].as_str();
                let seat = args["seat"].as_u64().map(|v| (v as u8).min(4));
                self.netplay_host.stop_room(self);
                self.running_flag.store(false, Ordering::Relaxed);
                let _ = self
                    .netplay_guest
                    .join(self.clone(), addr, pin, name, seat)?;
                {
                    let mut g = self.inner.lock().expect("nes lock");
                    g.notice = Some(format!("正在加入联机房间：{addr}"));
                }
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "netplay_leave" => {
                self.netplay_guest.leave();
                let (loaded, paused) = {
                    let mut g = self.inner.lock().expect("nes lock");
                    g.notice = Some("已退出联机房间，恢复单机模式".into());
                    (g.loaded, g.paused)
                };
                if loaded {
                    self.running_flag.store(!paused, Ordering::Relaxed);
                } else {
                    self.publish_frame(NES_WIDTH, NES_HEIGHT, vec![0u8; NES_RGBA_LEN]);
                }
                Ok(serde_json::to_value(self.snapshot())?)
            }
            "netplay_request_seat" => {
                let seat = args["seat"]
                    .as_u64()
                    .ok_or_else(|| anyhow!("missing `seat` for netplay_request_seat"))?
                    as u8;
                self.netplay_guest.request_seat(seat)?;
                Ok(serde_json::to_value(self.snapshot())?)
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

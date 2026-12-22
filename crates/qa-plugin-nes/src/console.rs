//! Thread-safe NES/Famicom console runtime (`NesConsole`) driving `tetanes_core::ControlDeck`
//! at 60 Hz, supporting local keyboard, mobile WebSocket 2P netplay, AI co-op timed presses,
//! 4 instant save-state slots, NTSC CRT / crisp pixel video filters, and `.nes`/`.zip` cartridges.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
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
use crate::model::{
    NES_HEIGHT, NES_RGBA_LEN, NES_WIDTH, NesButton, NesSnapshot, SAVE_SLOT_COUNT, parse_button_list,
};

struct TimedPress {
    player: u8,
    mask: u16,
    frames_left: u32,
}

struct ConsoleInner {
    deck: ControlDeck,
    audio: Option<NesAudioSink>,
    loaded: bool,
    rom_name: String,
    rom_path: Option<String>,
    is_demo: bool,
    paused: bool,
    muted: bool,
    filter: VideoFilter,
    speed: f32,
    frame_count: u64,
    /// Multi-source input map: `(player 1|2, source_id) -> button_mask`.
    pad_sources: HashMap<(u8, String), u16>,
    timed_presses: Vec<TimedPress>,
    save_slots: [Option<Vec<u8>>; SAVE_SLOT_COUNT],
    notice: Option<String>,
}

impl ConsoleInner {
    fn new(enable_audio: bool) -> Self {
        let mut deck = ControlDeck::with_config(
            Config::default()
                .with_filter(VideoFilter::Pixellate),
        );
        deck.set_sample_rate(AUDIO_SAMPLE_RATE);
        let audio = if enable_audio {
            Some(NesAudioSink::new())
        } else {
            None
        };
        Self {
            deck,
            audio,
            loaded: false,
            rom_name: String::new(),
            rom_path: None,
            is_demo: false,
            paused: false,
            muted: false,
            filter: VideoFilter::Pixellate,
            speed: 1.0,
            frame_count: 0,
            pad_sources: HashMap::new(),
            timed_presses: Vec::new(),
            save_slots: [None, None, None, None],
            notice: None,
        }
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
        mask
    }

    fn sync_joypads(&mut self) {
        let m1 = self.effective_pad_mask(1);
        let m2 = self.effective_pad_mask(2);
        apply_mask_to_pad(self.deck.joypad_mut(Player::One), m1);
        apply_mask_to_pad(self.deck.joypad_mut(Player::Two), m2);
    }

    fn step_one_display_frame(&mut self) -> Option<Vec<u8>> {
        if !self.loaded || self.paused {
            return None;
        }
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
        // Tick down AI timed presses
        for tp in &mut self.timed_presses {
            tp.frames_left = tp.frames_left.saturating_sub(1);
        }
        self.timed_presses.retain(|tp| tp.frames_left > 0);

        if let Some(ref audio) = self.audio {
            audio.push_samples(self.deck.audio_samples());
        }
        self.deck.clear_audio_samples();
        self.frame_count = self.frame_count.wrapping_add(1);
        Some(self.deck.frame_buffer().to_vec())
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
        NesSnapshot {
            loaded: self.loaded,
            rom_name: self.rom_name.clone(),
            rom_path: self.rom_path.clone(),
            is_demo: self.is_demo,
            paused: self.paused,
            muted: self.muted,
            filter: match self.filter {
                VideoFilter::Ntsc => "ntsc".into(),
                _ => "pixellate".into(),
            },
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
            audio_available: self.audio.as_ref().is_some_and(|a| a.is_available()),
            notice: self.notice.clone(),
        }
    }
}

fn apply_mask_to_pad(pad: &mut tetanes_core::input::Joypad, mask: u16) {
    for (btn, t_btn) in NesButton::ALL {
        pad.set_button(t_btn, (mask & btn.mask()) != 0);
    }
}

fn clean_path_display(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| raw.into_owned());
    stripped.replace('\\', "/")
}

fn load_nes_bytes_from_path(path: &Path) -> Result<(String, Vec<u8>)> {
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
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_owned();
            if name.to_ascii_lowercase().ends_with(".nes") {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes)?;
                let base = Path::new(&name)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("cartridge.nes")
                    .to_owned();
                return Ok((base, bytes));
            }
        }
        bail!("压缩包中未找到 .nes 红白机卡带文件");
    }
    let bytes = std::fs::read(path).context("读取 .nes 卡带文件失败")?;
    if bytes.len() < 16 || &bytes[0..4] != b"NES\x1A" {
        bail!("无效的 iNES (.nes) 卡带文件头（缺少 NES\\x1A 标识）");
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cartridge.nes")
        .to_owned();
    Ok((name, bytes))
}

/// Shared handle to the NES console runtime (cheap to clone across Axum handlers and AI tools).
#[derive(Clone)]
pub struct NesConsole {
    inner: Arc<Mutex<ConsoleInner>>,
    latest_rgba: Arc<RwLock<Arc<Vec<u8>>>>,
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
        let inner = Arc::new(Mutex::new(ConsoleInner::new(enable_audio)));
        let blank = Arc::new(vec![0u8; NES_RGBA_LEN]);
        let latest_rgba = Arc::new(RwLock::new(blank));
        let frame_seq = Arc::new(AtomicU64::new(0));
        let running_flag = Arc::new(AtomicBool::new(false));
        let (frame_tx, _) = broadcast::channel(4);

        let console = Self {
            inner,
            latest_rgba,
            frame_seq,
            running_flag,
            frame_tx,
        };
        console.spawn_emulation_thread();
        console
    }

    /// Construct a deterministic headless instance for unit tests (no background thread or host audio).
    pub fn new_headless_for_test() -> Self {
        let inner = Arc::new(Mutex::new(ConsoleInner::new(false)));
        let blank = Arc::new(vec![0u8; NES_RGBA_LEN]);
        let latest_rgba = Arc::new(RwLock::new(blank));
        let frame_seq = Arc::new(AtomicU64::new(0));
        let running_flag = Arc::new(AtomicBool::new(false));
        let (frame_tx, _) = broadcast::channel(4);
        Self {
            inner,
            latest_rgba,
            frame_seq,
            running_flag,
            frame_tx,
        }
    }

    fn spawn_emulation_thread(&self) {
        let inner = self.inner.clone();
        let latest_rgba = self.latest_rgba.clone();
        let frame_seq = self.frame_seq.clone();
        let running_flag = self.running_flag.clone();
        let frame_tx = self.frame_tx.clone();

        let _ = std::thread::Builder::new()
            .name("qa-nes-60hz".into())
            .spawn(move || {
                let frame_interval = Duration::from_micros(16_639); // NTSC ~60.098 Hz
                let mut next_tick = Instant::now();
                let mut ws_decimate = 0u64;
                loop {
                    if !running_flag.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(25));
                        next_tick = Instant::now();
                        continue;
                    }
                    let frame_opt = {
                        let Ok(mut g) = inner.lock() else {
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        };
                        g.step_one_display_frame()
                    };
                    if let Some(rgba) = frame_opt {
                        let shared = Arc::new(rgba);
                        if let Ok(mut slot) = latest_rgba.write() {
                            *slot = shared.clone();
                        }
                        frame_seq.fetch_add(1, Ordering::Release);

                        // Broadcast PNG frames to remote mobile WebSocket peers at ~30 FPS (every 2nd frame)
                        // only when at least one WebSocket peer is actually subscribed!
                        ws_decimate = ws_decimate.wrapping_add(1);
                        if frame_tx.receiver_count() > 0 && ws_decimate % 2 == 0 {
                            if let Ok(png) = encode_rgba_to_png(&shared) {
                                let _ = frame_tx.send(Arc::new(png));
                            }
                        }
                    }
                    next_tick += frame_interval;
                    let now = Instant::now();
                    if next_tick > now {
                        std::thread::sleep(next_tick - now);
                    } else if now.duration_since(next_tick) > Duration::from_millis(80) {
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

    pub fn latest_frame_rgba(&self) -> (u64, Arc<Vec<u8>>) {
        let seq = self.frame_seq.load(Ordering::Acquire);
        let data = self
            .latest_rgba
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| Arc::new(vec![0u8; NES_RGBA_LEN]));
        (seq, data)
    }

    pub fn render_frame_png(&self) -> Result<Vec<u8>> {
        let (_, rgba) = self.latest_frame_rgba();
        encode_rgba_to_png(&rgba)
    }

    pub fn load_demo(&self) -> Result<NesSnapshot> {
        let bytes = build_demo_nes_rom();
        self.load_rom_bytes("QuickAgent 2P 演示卡带", None, &bytes, true)
    }

    pub fn load_rom_path(&self, path: &Path) -> Result<NesSnapshot> {
        let clean = clean_path_display(path);
        let (name, bytes) = load_nes_bytes_from_path(Path::new(&clean))?;
        self.load_rom_bytes(&name, Some(clean), &bytes, false)
    }

    fn load_rom_bytes(
        &self,
        name: &str,
        rom_path: Option<String>,
        bytes: &[u8],
        is_demo: bool,
    ) -> Result<NesSnapshot> {
        let mut g = self.inner.lock().expect("nes lock");
        let mut cursor = Cursor::new(bytes);
        g.deck
            .load_rom(name, &mut cursor)
            .map_err(|e| anyhow!("载入红白机卡带失败：{e}"))?;
        let filter = g.filter;
        let speed = g.speed;
        g.deck.set_filter(filter);
        g.deck.set_frame_speed(speed);
        g.deck.set_sample_rate(AUDIO_SAMPLE_RATE);
        g.loaded = true;
        g.rom_name = name.to_owned();
        g.rom_path = rom_path;
        g.is_demo = is_demo;
        g.paused = false;
        g.frame_count = 0;
        g.timed_presses.clear();
        g.save_slots = [None, None, None, None];
        g.notice = Some(format!("已插入卡带：{name}"));

        // Immediately warm up 3 frames so the first rendered frame is never solid black
        let mut last_frame = None;
        for _ in 0..3 {
            if let Some(fb) = g.step_one_display_frame() {
                last_frame = Some(fb);
            }
        }
        if let Some(fb) = last_frame {
            if let Ok(mut slot) = self.latest_rgba.write() {
                *slot = Arc::new(fb);
            }
            self.frame_seq.fetch_add(1, Ordering::Release);
        }
        self.running_flag.store(true, Ordering::Relaxed);
        Ok(g.snapshot())
    }

    pub fn unload(&self) -> NesSnapshot {
        self.running_flag.store(false, Ordering::Relaxed);
        let mut g = self.inner.lock().expect("nes lock");
        let _ = g.deck.unload_rom();
        g.loaded = false;
        g.rom_name.clear();
        g.rom_path = None;
        g.is_demo = false;
        g.paused = false;
        g.timed_presses.clear();
        g.save_slots = [None, None, None, None];
        g.notice = Some("已弹出卡带".into());
        if let Ok(mut slot) = self.latest_rgba.write() {
            *slot = Arc::new(vec![0u8; NES_RGBA_LEN]);
        }
        self.frame_seq.fetch_add(1, Ordering::Release);
        g.snapshot()
    }

    pub fn set_pad_source(&self, player: u8, source: &str, mask: u16) {
        let p = if player == 2 { 2 } else { 1 };
        let mut g = self.inner.lock().expect("nes lock");
        g.pad_sources.insert((p, source.to_owned()), mask);
        g.sync_joypads();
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
        if let Some(fb) = last {
            if let Ok(mut slot) = self.latest_rgba.write() {
                *slot = Arc::new(fb);
            }
            self.frame_seq.fetch_add(1, Ordering::Release);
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
                g.deck.reset(if hard { ResetKind::Hard } else { ResetKind::Soft });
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
                if let Some(f) = args["filter"].as_str() {
                    let vf = if f.eq_ignore_ascii_case("ntsc") {
                        VideoFilter::Ntsc
                    } else {
                        VideoFilter::Pixellate
                    };
                    g.filter = vf;
                    g.deck.set_filter(vf);
                }
                if let Some(sp) = args["speed"].as_f64() {
                    let clamped = (sp as f32).clamp(0.5, 2.0);
                    g.speed = clamped;
                    g.deck.set_frame_speed(clamped);
                }
                Ok(serde_json::to_value(g.snapshot())?)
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
                let mut data = Vec::new();
                g.deck
                    .serialize_state(&mut data)
                    .map_err(|e| anyhow!("即时存档失败：{e}"))?;
                g.save_slots[slot] = Some(data);
                g.notice = Some(format!("已保存到即时存档槽位 {}", slot + 1));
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
                let Some(data) = g.save_slots[slot].clone() else {
                    bail!("存档槽位 {} 为空", slot + 1);
                };
                g.deck
                    .deserialize_state(&data)
                    .map_err(|e| anyhow!("即时读档失败：{e}"))?;
                g.notice = Some(format!("已读取即时存档槽位 {}", slot + 1));
                Ok(serde_json::to_value(g.snapshot())?)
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
    if rgba.len() < NES_RGBA_LEN {
        bail!("invalid NES RGBA buffer length: {}", rgba.len());
    }
    let img = RgbaImage::from_raw(NES_WIDTH, NES_HEIGHT, rgba[..NES_RGBA_LEN].to_vec())
        .ok_or_else(|| anyhow!("failed to build NES RgbaImage"))?;
    let mut out = Cursor::new(Vec::with_capacity(24 * 1024));
    img.write_to(&mut out, ImageFormat::Png)
        .context("failed to encode NES frame PNG")?;
    Ok(out.into_inner())
}

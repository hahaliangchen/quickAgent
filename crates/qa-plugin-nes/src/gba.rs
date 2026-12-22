//! Pure-Rust Game Boy Advance (GBA) emulator core adapter backed by `jgenesis`'s `gba-core`.
//!
//! Features:
//! - Cycle-accurate ARM7TDMI + GBA PPU (`240x160` RGBA, Mode 0-5, affine/Mode 7, alpha blending)
//! - Full GBA APU (4 PSG + Dual Direct Sound DMA FIFO) resampled to 44.1 kHz
//! - Automatic SRAM / Flash 64K & 128K / EEPROM / RTC persistence via `RomSaveStore`
//! - Full `bincode` save-states (excluding ROM payload via `PartialClone`)

use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use gba_config::{GbaAspectRatio, GbaInputs};
use gba_core::api::{GameBoyAdvanceEmulator, GbaAudioConfig, GbaEmulatorConfig};
use jgenesis_common::frontend::{
    AudioOutput, Color, ColorCorrection, EmulatorTrait, FrameSize, PartialClone,
    RenderFrameOptions, Renderer, SaveWriter, TickEffect,
};

use crate::audio::AUDIO_SAMPLE_RATE;
use crate::model::{GBA_HEIGHT, GBA_RGBA_LEN, GBA_WIDTH, NesButton};
use crate::saves::RomSaveStore;

/// Exact GBA BIOS size in bytes (16 KiB).
pub const GBA_BIOS_LEN: usize = 16 * 1024;
/// Exact GBA frame duration in microseconds (~59.7275 Hz).
pub const GBA_FRAME_US: f64 = 16_742.706;
/// Optional environment override pointing directly to a 16 KiB `gba_bios.bin`.
pub const GBA_BIOS_ENV: &str = "QUICKAGENT_GBA_BIOS";

/// Leading 12 bytes of the mandatory GBA header Nintendo logo at offset `0x04..0x10`.
const GBA_LOGO_PREFIX: [u8; 12] = [
    0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21, 0x3D, 0x84, 0x82, 0x0A,
];

/// Fast header check identifying a valid GBA cartridge (works even on extensionless ROM files).
pub fn is_gba_rom_header(bytes: &[u8]) -> bool {
    bytes.len() >= 0xC0 && bytes[0x04..0x10] == GBA_LOGO_PREFIX && bytes[0xB2] == 0x96
}

/// Locate a valid 16 KiB `gba_bios.bin` near the ROM or in the user's save root,
/// caching any discovered BIOS into `<save_root>/gba_bios.bin` for future standalone ROM loads.
pub fn resolve_gba_bios(rom_path: Option<&Path>, save_root: Option<&Path>) -> Result<Vec<u8>> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(env_path) = std::env::var(GBA_BIOS_ENV) {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed));
        }
    }
    if let Some(rp) = rom_path {
        if let Some(dir) = rp.parent() {
            candidates.push(dir.join("gba_bios.bin"));
            candidates.push(dir.join("bios.bin"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("gba_bios.bin"));
                candidates.push(parent.join("Binaries").join("gba_bios.bin"));
            }
        }
    }
    if let Some(root) = save_root {
        candidates.push(root.join("gba_bios.bin"));
    }

    for cand in candidates {
        if cand.is_file()
            && let Ok(bytes) = std::fs::read(&cand)
            && bytes.len() == GBA_BIOS_LEN
        {
            // Auto-cache into save_root so standalone .gba files work seamlessly later.
            if let Some(root) = save_root {
                let cached = root.join("gba_bios.bin");
                if cached != cand && !cached.is_file() {
                    let _ = std::fs::create_dir_all(root);
                    let _ = std::fs::write(&cached, &bytes);
                }
            }
            return Ok(bytes);
        }
    }

    bail!(
        "未找到 16 KB 的 GBA BIOS (gba_bios.bin)。请将 gba_bios.bin 放在卡带同目录或 ~/.quickagent/nes-saves/gba_bios.bin（也可设置环境变量 {GBA_BIOS_ENV}）"
    )
}

#[derive(Debug)]
struct GbaIoErr(String);

impl fmt::Display for GbaIoErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GbaIoErr {}

struct RgbaRenderer {
    rgba: Vec<u8>,
}

impl RgbaRenderer {
    fn new() -> Self {
        Self {
            rgba: vec![0u8; GBA_RGBA_LEN],
        }
    }
}

impl Renderer for RgbaRenderer {
    type Err = GbaIoErr;

    fn render_frame(
        &mut self,
        frame_buffer: &[Color],
        frame_size: FrameSize,
        _options: RenderFrameOptions,
    ) -> std::result::Result<(), Self::Err> {
        let pixels = (frame_size.width as usize).saturating_mul(frame_size.height as usize);
        let needed = pixels.saturating_mul(4);
        if self.rgba.len() != needed {
            self.rgba.resize(needed, 0);
        }
        for (dst, c) in self.rgba.chunks_exact_mut(4).zip(frame_buffer.iter().take(pixels)) {
            dst[0] = c.r;
            dst[1] = c.g;
            dst[2] = c.b;
            dst[3] = 255;
        }
        Ok(())
    }
}

struct GbaAudioCollector {
    samples: Vec<f32>,
}

impl GbaAudioCollector {
    fn new() -> Self {
        Self {
            samples: Vec::with_capacity(2048),
        }
    }
}

impl AudioOutput for GbaAudioCollector {
    type Err = GbaIoErr;

    fn push_sample(&mut self, sample_l: f64, sample_r: f64) -> std::result::Result<(), Self::Err> {
        let mono = ((sample_l + sample_r) * 0.5) as f32;
        self.samples.push(mono.clamp(-1.0, 1.0));
        Ok(())
    }
}

struct GbaSaveWriter {
    store: Option<RomSaveStore>,
}

impl GbaSaveWriter {
    fn new(store: Option<RomSaveStore>) -> Self {
        Self { store }
    }
}

impl SaveWriter for GbaSaveWriter {
    type Err = GbaIoErr;

    fn load_bytes(&mut self, extension: &str) -> std::result::Result<Vec<u8>, Self::Err> {
        let Some(ref store) = self.store else {
            return Err(GbaIoErr("no save store".into()));
        };
        if extension == "sav" {
            store
                .load_sram()
                .ok_or_else(|| GbaIoErr("save file not found".into()))
        } else {
            store
                .load_aux_file(extension)
                .ok_or_else(|| GbaIoErr(format!("aux file .{extension} not found")))
        }
    }

    fn persist_bytes(&mut self, extension: &str, bytes: &[u8]) -> std::result::Result<(), Self::Err> {
        let Some(ref store) = self.store else {
            return Ok(());
        };
        if extension == "sav" {
            store
                .save_sram(bytes)
                .map_err(|e| GbaIoErr(format!("{e:#}")))
        } else {
            store
                .save_aux_file(extension, bytes)
                .map_err(|e| GbaIoErr(format!("{e:#}")))
        }
    }

    fn load_serialized<D: bincode::Decode<()>>(
        &mut self,
        extension: &str,
    ) -> std::result::Result<D, Self::Err> {
        let bytes = self.load_bytes(extension)?;
        let (val, _) = bincode::decode_from_slice(&bytes, bincode::config::standard())
            .map_err(|e| GbaIoErr(format!("decode .{extension}: {e}")))?;
        Ok(val)
    }

    fn persist_serialized<E: bincode::Encode>(
        &mut self,
        extension: &str,
        data: E,
    ) -> std::result::Result<(), Self::Err> {
        let bytes = bincode::encode_to_vec(&data, bincode::config::standard())
            .map_err(|e| GbaIoErr(format!("encode .{extension}: {e}")))?;
        self.persist_bytes(extension, &bytes)
    }
}

pub fn mask_to_gba_inputs(mask: u16, frame_count: u64) -> GbaInputs {
    let turbo_pulse = (frame_count / 2) % 2 == 0;
    let turbo_a = (mask & NesButton::TurboA.mask()) != 0 && turbo_pulse;
    let turbo_b = (mask & NesButton::TurboB.mask()) != 0 && turbo_pulse;

    let mut inputs = GbaInputs::default();
    inputs.joypad.up = (mask & NesButton::Up.mask()) != 0;
    inputs.joypad.down = (mask & NesButton::Down.mask()) != 0;
    inputs.joypad.left = (mask & NesButton::Left.mask()) != 0;
    inputs.joypad.right = (mask & NesButton::Right.mask()) != 0;
    inputs.joypad.a = (mask & NesButton::A.mask()) != 0 || turbo_a;
    inputs.joypad.b = (mask & NesButton::B.mask()) != 0 || turbo_b;
    inputs.joypad.l = (mask & NesButton::L.mask()) != 0;
    inputs.joypad.r = (mask & NesButton::R.mask()) != 0;
    inputs.joypad.start = (mask & NesButton::Start.mask()) != 0;
    inputs.joypad.select = (mask & NesButton::Select.mask()) != 0;
    inputs
}

pub struct GbaCore {
    emu: GameBoyAdvanceEmulator,
    renderer: RgbaRenderer,
    audio: GbaAudioCollector,
    save_writer: GbaSaveWriter,
    frame_count: u64,
}

impl GbaCore {
    pub fn load(
        rom_bytes: Vec<u8>,
        bios_bytes: Vec<u8>,
        save_store: Option<RomSaveStore>,
    ) -> Result<Self> {
        let config = GbaEmulatorConfig {
            skip_bios_animation: true,
            aspect_ratio: GbaAspectRatio::SquarePixels,
            color_correction: ColorCorrection::None,
            frame_blending: false,
            forced_save_memory_type: None,
            audio: GbaAudioConfig::default(),
        };
        let mut save_writer = GbaSaveWriter::new(save_store);
        let mut emu = GameBoyAdvanceEmulator::create(rom_bytes, bios_bytes, config, &mut save_writer)
            .map_err(|e| anyhow!("载入 GBA 卡带失败：{e}"))?;
        emu.update_audio_output_frequency(AUDIO_SAMPLE_RATE as u64);

        Ok(Self {
            emu,
            renderer: RgbaRenderer::new(),
            audio: GbaAudioCollector::new(),
            save_writer,
            frame_count: 0,
        })
    }

    pub fn has_save_memory(&self) -> bool {
        self.emu.has_save_memory()
    }

    /// Run emulator ticks until a complete `240x160` RGBA frame is rendered.
    pub fn step_frame(&mut self, pad_mask: u16) -> Result<(&[u8], &[f32])> {
        self.audio.samples.clear();
        let inputs = mask_to_gba_inputs(pad_mask, self.frame_count);
        let mut guard = 0u32;
        loop {
            match self.emu.tick(
                &mut self.renderer,
                &mut self.audio,
                &inputs,
                &mut self.save_writer,
            ) {
                Ok(TickEffect::FrameRendered) => {
                    self.frame_count = self.frame_count.wrapping_add(1);
                    return Ok((&self.renderer.rgba, &self.audio.samples));
                }
                Ok(TickEffect::None) => {
                    guard += 1;
                    // Safety cap (~2M instructions per frame) so malformed ROMs never hang forever
                    if guard >= 2_500_000 {
                        let _ = self.emu.force_render(&mut self.renderer);
                        self.frame_count = self.frame_count.wrapping_add(1);
                        return Ok((&self.renderer.rgba, &self.audio.samples));
                    }
                }
                Err(err) => {
                    bail!("GBA 模拟运行异常：{err}");
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.emu.hard_reset(&mut self.save_writer);
        self.emu.update_audio_output_frequency(AUDIO_SAMPLE_RATE as u64);
        self.frame_count = 0;
    }

    pub fn save_state(&self) -> Result<Vec<u8>> {
        let state = self.emu.partial_clone();
        bincode::encode_to_vec(&state, bincode::config::standard())
            .context("序列化 GBA 即时存档失败")
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let (mut state, _): (GameBoyAdvanceEmulator, usize) =
            bincode::decode_from_slice(bytes, bincode::config::standard())
                .context("解析 GBA 即时存档失败")?;
        state.take_rom_from(&mut self.emu);
        self.emu = state;
        self.emu.update_audio_output_frequency(AUDIO_SAMPLE_RATE as u64);
        let _ = self.emu.force_render(&mut self.renderer);
        Ok(self.renderer.rgba.clone())
    }

    pub fn frame_rgba(&self) -> &[u8] {
        &self.renderer.rgba
    }

    pub fn dimensions() -> (u32, u32) {
        (GBA_WIDTH, GBA_HEIGHT)
    }
}

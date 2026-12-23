//! Cross-platform persistent storage for NES save states (`slot_0.sav`..`slot_3.sav`)
//! and battery-backed cartridge SRAM (`battery.srm`).
//!
//! Saves are keyed by a content hash of the ROM bytes so moving or renaming a ROM file
//! (including extensionless ROM files) keeps its saves intact without ever writing files
//! into the ROM folder or workspace repository.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::arcade_macros::{friendly_arcade_title, is_arcade_bios_stem};
use crate::gba::is_gba_rom_header;
use crate::model::{NesRomEntry, SAVE_SLOT_COUNT};

/// Environment variable override for the NES save root directory (useful for tests or custom setups).
pub const NES_SAVES_DIR_ENV: &str = "QUICKAGENT_NES_SAVES_DIR";

/// Resolve the default cross-platform NES saves directory:
/// 1. `QUICKAGENT_NES_SAVES_DIR` if set and non-empty
/// 2. `<USERPROFILE or HOME>/.quickagent/nes-saves`
/// 3. `<APPDATA>/QuickAgent/nes-saves` (Windows fallback)
pub fn default_save_root() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var(NES_SAVES_DIR_ENV) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
    {
        return Some(PathBuf::from(home).join(".quickagent").join("nes-saves"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(appdata).join("QuickAgent").join("nes-saves"));
    }
    None
}

/// Deterministic 64-bit FNV-1a content hash so saves follow the cartridge bytes rather than filename.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Streaming 64-bit FNV-1a hash + file size using a fixed 64 KiB buffer (avoids loading 50~90 MB
/// arcade `.zip` ROMs into memory just to compute a save key).
pub fn fnv1a_64_file(path: &Path) -> Result<(u64, u64)> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("无法打开卡带文件计算哈希：{}", clean_display(path)))?;
    let mut buf = [0u8; 64 * 1024];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut total: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        for &b in &buf[..n] {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    Ok((hash, total))
}

pub fn rom_save_key(is_demo: bool, rom_bytes: &[u8]) -> String {
    if is_demo {
        "builtin_demo".to_owned()
    } else {
        format!("rom_{:016x}", fnv1a_64(rom_bytes))
    }
}

pub fn rom_save_key_from_path(path: &Path) -> Result<(String, u64)> {
    let (hash, size) = fnv1a_64_file(path)?;
    Ok((format!("rom_{hash:016x}"), size))
}

/// Disk persistence handle bound to a single loaded cartridge.
#[derive(Debug, Clone)]
pub struct RomSaveStore {
    dir: PathBuf,
    rom_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SaveMeta {
    size_bytes: u64,
}

impl RomSaveStore {
    pub fn new(root: &Path, is_demo: bool, rom_bytes: &[u8]) -> Self {
        let key = rom_save_key(is_demo, rom_bytes);
        Self {
            dir: root.join(key),
            rom_size: rom_bytes.len() as u64,
        }
    }

    /// Construct a `RomSaveStore` by streaming the ROM file from disk (constant 64 KiB memory).
    pub fn from_path(root: &Path, path: &Path) -> Result<Self> {
        let (key, rom_size) = rom_save_key_from_path(path)?;
        Ok(Self {
            dir: root.join(key),
            rom_size,
        })
    }

    fn write_meta(&self) {
        let meta = SaveMeta {
            size_bytes: self.rom_size,
        };
        if let Ok(bytes) = serde_json::to_vec(&meta) {
            let _ = write_file_atomic(&self.dir.join("meta.json"), &bytes);
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn sram_path(&self) -> PathBuf {
        self.dir.join("battery.srm")
    }

    pub fn slot_path(&self, slot: usize) -> PathBuf {
        self.dir.join(format!("slot_{slot}.sav"))
    }

    pub fn load_sram(&self) -> Option<Vec<u8>> {
        let path = self.sram_path();
        match std::fs::read(&path) {
            Ok(bytes) if !bytes.is_empty() => Some(bytes),
            _ => None,
        }
    }

    pub fn save_sram(&self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        write_file_atomic(&self.sram_path(), data).context("写入卡带电池存档 (.srm) 失败")?;
        self.write_meta();
        Ok(())
    }

    pub fn load_slot(&self, slot: usize) -> Option<Vec<u8>> {
        if slot >= SAVE_SLOT_COUNT {
            return None;
        }
        let path = self.slot_path(slot);
        match std::fs::read(&path) {
            Ok(bytes) if !bytes.is_empty() => Some(bytes),
            _ => None,
        }
    }

    pub fn load_all_slots(&self) -> [Option<Vec<u8>>; SAVE_SLOT_COUNT] {
        std::array::from_fn(|i| self.load_slot(i))
    }

    pub fn save_slot(&self, slot: usize, data: &[u8]) -> Result<()> {
        if slot >= SAVE_SLOT_COUNT {
            return Ok(());
        }
        write_file_atomic(&self.slot_path(slot), data)
            .with_context(|| format!("写入即时存档槽位 {} 失败", slot + 1))?;
        self.write_meta();
        Ok(())
    }

    pub fn load_aux_file(&self, extension: &str) -> Option<Vec<u8>> {
        let safe = extension.trim_start_matches('.').replace(['/', '\\'], "_");
        if safe.is_empty() {
            return None;
        }
        match std::fs::read(self.dir.join(format!("aux.{safe}"))) {
            Ok(bytes) if !bytes.is_empty() => Some(bytes),
            _ => None,
        }
    }

    pub fn save_aux_file(&self, extension: &str, data: &[u8]) -> Result<()> {
        let safe = extension.trim_start_matches('.').replace(['/', '\\'], "_");
        if safe.is_empty() || data.is_empty() {
            return Ok(());
        }
        write_file_atomic(&self.dir.join(format!("aux.{safe}")), data)
            .with_context(|| format!("写入附属存档文件 (.{safe}) 失败"))?;
        self.write_meta();
        Ok(())
    }
}

/// Atomically write `data` to `path` across Windows / macOS / Linux without leaving half-written saves.
fn write_file_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建存档目录失败：{}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("save.bin");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}", std::process::id()));
    std::fs::write(&tmp_path, data)
        .with_context(|| format!("写入临时存档失败：{}", tmp_path.display()))?;

    #[cfg(windows)]
    {
        // On Windows, `std::fs::rename` fails when the destination already exists.
        // Move any existing save to `.bak` first so a crash mid-replace never loses data.
        let bak_path = path.with_file_name(format!(".{file_name}.bak.{}", std::process::id()));
        let had_existing = path.exists();
        if had_existing {
            let _ = std::fs::remove_file(&bak_path);
            let _ = std::fs::rename(path, &bak_path);
        }
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => {
                if had_existing {
                    let _ = std::fs::remove_file(&bak_path);
                }
                Ok(())
            }
            Err(err) => {
                // Roll back backup if possible
                if had_existing && !path.exists() && bak_path.exists() {
                    let _ = std::fs::rename(&bak_path, path);
                }
                let _ = std::fs::remove_file(&tmp_path);
                Err(err).with_context(|| format!("替换存档文件失败：{}", path.display()))
            }
        }
    }

    #[cfg(not(windows))]
    {
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err).with_context(|| format!("替换存档文件失败：{}", path.display()));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryConfig {
    pub dir: Option<String>,
    #[serde(default)]
    pub gba_dir: Option<String>,
    #[serde(default)]
    pub arcade_dir: Option<String>,
}

fn library_config_path(save_root: &Path) -> PathBuf {
    save_root.join("library.json")
}

pub fn load_library_config(save_root: &Path) -> LibraryConfig {
    let Ok(raw) = std::fs::read_to_string(library_config_path(save_root)) else {
        return LibraryConfig::default();
    };
    let mut cfg: LibraryConfig = serde_json::from_str(&raw).unwrap_or_default();
    cfg.dir = cfg.dir.filter(|s| !s.trim().is_empty());
    cfg.gba_dir = cfg.gba_dir.filter(|s| !s.trim().is_empty());
    cfg.arcade_dir = cfg.arcade_dir.filter(|s| !s.trim().is_empty());
    cfg
}

pub fn save_library_config(save_root: &Path, cfg: &LibraryConfig) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(cfg).context("序列化卡带目录配置失败")?;
    write_file_atomic(&library_config_path(save_root), &bytes).context("保存卡带目录配置失败")
}

struct ExistingSavesIndex {
    keys: HashSet<String>,
    sizes: HashSet<u64>,
    has_unknown_size: bool,
}

impl ExistingSavesIndex {
    fn might_match(&self, file_size: u64) -> bool {
        if self.keys.is_empty() {
            return false;
        }
        self.has_unknown_size || self.sizes.contains(&file_size)
    }
}

fn collect_existing_save_keys(save_root: Option<&Path>) -> ExistingSavesIndex {
    let mut idx = ExistingSavesIndex {
        keys: HashSet::new(),
        sizes: HashSet::new(),
        has_unknown_size: false,
    };
    let Some(root) = save_root else {
        return idx;
    };
    let Ok(entries) = std::fs::read_dir(root) else {
        return idx;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("rom_") {
            continue;
        }
        let has_any = std::fs::read_dir(&path)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| {
                let p = f.path();
                p.is_file()
                    && matches!(
                        p.extension().and_then(|e| e.to_str()),
                        Some("sav" | "srm")
                    )
            });
        if has_any {
            idx.keys.insert(name.to_owned());
            if let Ok(raw) = std::fs::read_to_string(path.join("meta.json"))
                && let Ok(meta) = serde_json::from_str::<SaveMeta>(&raw)
            {
                idx.sizes.insert(meta.size_bytes);
            } else {
                idx.has_unknown_size = true;
            }
        }
    }
    idx
}

fn clean_display(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| raw.into_owned());
    stripped.replace('\\', "/")
}

fn inspect_zip_system(path: &Path) -> &'static str {
    let Ok(file) = std::fs::File::open(path) else {
        return "arcade";
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return "nes";
    };
    let mut saw_any_file = false;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index_raw(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        saw_any_file = true;
        let lower = entry.name().to_ascii_lowercase();
        if lower.ends_with(".nes") {
            return "nes";
        }
        if lower.ends_with(".gba") {
            return "gba";
        }
    }
    if saw_any_file { "arcade" } else { "nes" }
}

fn scan_single_dir(dir: &Path, existing_saves: &ExistingSavesIndex) -> Result<Vec<NesRomEntry>> {
    let read = std::fs::read_dir(dir)
        .with_context(|| format!("无法读取卡带目录：{}", clean_display(dir)))?;
    let mut roms = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let meta_len = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if meta_len < 16 {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let mut hdr = [0u8; 0xC0];
        let read_len = std::fs::File::open(&path)
            .and_then(|mut f| {
                let mut total = 0;
                while total < hdr.len() {
                    let n = f.read(&mut hdr[total..])?;
                    if n == 0 {
                        break;
                    }
                    total += n;
                }
                Ok(total)
            })
            .unwrap_or(0);

        let is_ines = read_len >= 16 && &hdr[0..4] == b"NES\x1A";
        let is_gba = !is_ines
            && ((read_len >= 0xC0 && is_gba_rom_header(&hdr[..read_len])) || ext == "gba");

        if !is_ines && !is_gba && ext != "zip" {
            continue;
        }

        let zip_stem = file_name
            .strip_suffix(".zip")
            .or_else(|| file_name.strip_suffix(".ZIP"));
        if let Some(stem) = zip_stem
            && is_arcade_bios_stem(stem)
        {
            continue;
        }

        let (system, mapper, battery_backed) = if is_ines {
            let f6 = hdr[6];
            let f7 = hdr[7];
            let nes2 = (f7 & 0x0C) == 0x08;
            let mut m = ((f6 >> 4) | (f7 & 0xF0)) as u16;
            if nes2 {
                m |= ((hdr[8] & 0x0F) as u16) << 8;
            }
            ("nes", m, (f6 & 0x02) != 0)
        } else if is_gba {
            ("gba", 0, true)
        } else {
            (inspect_zip_system(&path), 0, false)
        };

        let has_save = if existing_saves.might_match(meta_len) {
            rom_save_key_from_path(&path)
                .map(|(key, _)| existing_saves.keys.contains(&key))
                .unwrap_or(false)
        } else {
            false
        };

        let display_name = if system == "arcade" {
            if let Some(stem) = zip_stem {
                friendly_arcade_title(stem)
            } else {
                file_name.to_owned()
            }
        } else {
            file_name
                .strip_suffix(".nes")
                .or_else(|| file_name.strip_suffix(".NES"))
                .or_else(|| file_name.strip_suffix(".gba"))
                .or_else(|| file_name.strip_suffix(".GBA"))
                .unwrap_or(file_name)
                .to_owned()
        };

        roms.push(NesRomEntry {
            name: display_name,
            path: clean_display(&path),
            system: system.to_owned(),
            size_bytes: meta_len,
            mapper,
            battery_backed,
            has_save,
        });
    }
    roms.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(roms)
}

/// Scan a local directory for FC/NES, GBA, or Arcade ROMs.
pub fn scan_rom_directory(dir: &Path, save_root: Option<&Path>) -> Result<(String, Vec<NesRomEntry>)> {
    if !dir.is_dir() {
        bail!("找不到卡带目录：{}", clean_display(dir));
    }
    let existing_saves = collect_existing_save_keys(save_root);
    let top_roms = scan_single_dir(dir, &existing_saves)?;
    if !top_roms.is_empty() {
        return Ok((clean_display(dir), top_roms));
    }
    for sub in [
        "roms", "ROMs", "Roms", "nes", "Binaries", "binaries", "gba", "GBA", "arcade", "Arcade",
        "fbneo", "FBNeo", "mame", "MAME", "neogeo", "cps", "pgm",
    ] {
        let candidate = dir.join(sub);
        if candidate.is_dir() {
            let sub_roms = scan_single_dir(&candidate, &existing_saves)?;
            if !sub_roms.is_empty() {
                return Ok((clean_display(&candidate), sub_roms));
            }
        }
    }
    Ok((clean_display(dir), top_roms))
}

/// Scan FC/NES, GBA, and Arcade directories (if configured), merging and deduplicating
/// all discovered cartridges into one unified sorted list.
pub fn scan_combined_libraries(
    nes_dir: Option<&str>,
    gba_dir: Option<&str>,
    arcade_dir: Option<&str>,
    save_root: Option<&Path>,
) -> (Option<String>, Option<String>, Option<String>, Vec<NesRomEntry>) {
    let mut resolved_nes = nes_dir.map(str::to_owned);
    let mut resolved_gba = gba_dir.map(str::to_owned);
    let mut resolved_arcade = arcade_dir.map(str::to_owned);
    let mut seen_paths = HashSet::new();
    let mut all = Vec::new();

    if let Some(d) = nes_dir
        && let Ok((res, roms)) = scan_rom_directory(Path::new(d), save_root)
    {
        resolved_nes = Some(res);
        for rom in roms {
            if seen_paths.insert(rom.path.clone()) {
                all.push(rom);
            }
        }
    }
    if let Some(d) = gba_dir
        && let Ok((res, roms)) = scan_rom_directory(Path::new(d), save_root)
    {
        resolved_gba = Some(res);
        for rom in roms {
            if seen_paths.insert(rom.path.clone()) {
                all.push(rom);
            }
        }
    }
    if let Some(d) = arcade_dir
        && let Ok((res, roms)) = scan_rom_directory(Path::new(d), save_root)
    {
        resolved_arcade = Some(res);
        for rom in roms {
            if seen_paths.insert(rom.path.clone()) {
                all.push(rom);
            }
        }
    }

    all.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    (resolved_nes, resolved_gba, resolved_arcade, all)
}

//! Cartridge path normalization, URI decoding, and zero-copy Arcade `.zip` detection.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::arcade_macros::{friendly_arcade_title, is_arcade_bios_stem};
use crate::gba::is_gba_rom_header;

/// Result of inspecting a local cartridge path.
/// For Arcade `.zip` romsets, we intentionally avoid loading 50~90 MB archives into RAM
/// because FBNeo reads from `path` directly (`need_fullpath = true`) and save keys use
/// streaming 64 KiB FNV-1a hashing.
pub enum LoadedCartridge {
    Nes { name: String, bytes: Vec<u8> },
    Gba { name: String, bytes: Vec<u8> },
    Arcade { name: String },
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

pub fn clean_path_display(p: &Path) -> String {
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

pub fn is_ines_header(bytes: &[u8]) -> bool {
    bytes.len() >= 16 && &bytes[0..4] == b"NES\x1A"
}

pub fn load_cartridge_from_path(path: &Path) -> Result<LoadedCartridge> {
    if !path.is_file() {
        bail!("找不到卡带文件：{}", clean_path_display(path));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "zip" {
        let stem = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("arcade");
        if is_arcade_bios_stem(stem) {
            bail!(
                "`{stem}.zip` 是街机主板 BIOS 文件，请点击具体的街机游戏 ROM（如 kof97.zip / kov.zip / dino.zip）启动"
            );
        }
        let file = std::fs::File::open(path).context("无法打开卡带压缩包")?;
        let mut archive = zip::ZipArchive::new(file).context("无效的 .zip 压缩包")?;
        let archive_len = archive.len();
        let mut fallback: Option<LoadedCartridge> = None;
        for i in 0..archive_len {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_owned();
            let lower = name.to_ascii_lowercase();
            // Peek contents only for potential FC/GBA cartridges (avoid decompressing large arcade ROMs)
            if lower.ends_with(".nes") || lower.ends_with(".gba") || archive_len <= 2 {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes)?;
                let base = Path::new(&name)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("cartridge")
                    .to_owned();
                let cart = if is_ines_header(&bytes) {
                    Some(LoadedCartridge::Nes { name: base, bytes })
                } else if is_gba_rom_header(&bytes) || lower.ends_with(".gba") {
                    Some(LoadedCartridge::Gba { name: base, bytes })
                } else {
                    None
                };
                if let Some(c) = cart {
                    if lower.ends_with(".nes") || lower.ends_with(".gba") {
                        return Ok(c);
                    }
                    if fallback.is_none() {
                        fallback = Some(c);
                    }
                }
            }
        }
        if let Some(found) = fallback {
            return Ok(found);
        }
        // Standard FBNeo / MAME arcade ROM archive (`.zip`) — never read the full zip into RAM!
        return Ok(LoadedCartridge::Arcade {
            name: friendly_arcade_title(stem),
        });
    }
    let bytes = std::fs::read(path).context("读取游戏卡带文件失败")?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cartridge")
        .to_owned();
    if is_ines_header(&bytes) {
        Ok(LoadedCartridge::Nes { name, bytes })
    } else if is_gba_rom_header(&bytes) || ext == "gba" {
        Ok(LoadedCartridge::Gba { name, bytes })
    } else {
        bail!("无效的卡带文件（支持 .nes / .gba / .zip 及无后缀 FC/GBA 卡带）");
    }
}

//! Pure-Rust FromSoftware DCX container decoder/encoder + dynamic local runtime bridge.
//!
//! Supports:
//! - `DFLT` (Zlib/DEFLATE — 100% pure Rust via `flate2`)
//! - `KRAK` (Oodle Kraken — dynamically calls user's local `oo2core_6_win64.dll` / `oo2core_8_win64.dll`)
//! - `ZSTD` (Zstandard — dynamically calls user's local `libzstd.dll` / `libzstd.so` / `libzstd.dylib`)
//!
//! Never bundles or redistributes proprietary game DLLs; discovers them on demand from
//! user-supplied game / WitchyBND / Smithbox folders.

use std::{
    ffi::c_void,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DcxCodec {
    None,
    Dflt,
    Krak { compression_level: u8 },
    Zstd { compression_level: u8 },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExternalToolchain {
    pub elden_ring_game_dir: Option<String>,
    pub oo2core_dll: Option<String>,
    pub libzstd_dll: Option<String>,
    pub witchybnd_exe: Option<String>,
    pub paramdex_path: Option<String>,
    pub modengine_dir: Option<String>,
}

/// Normalize path display cleanly across platforms (strip Windows `\\?\` prefix, use `/`).
pub fn clean_path_display(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|s| format!(r"\\{s}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(ToOwned::to_owned))
        .unwrap_or_else(|| raw.into_owned());
    stripped.replace('\\', "/")
}

/// Auto-discover local companion DLLs & tools (`oo2core_6_win64.dll`, `libzstd.dll`,
/// `WitchyBND.exe`, `Paramdex.zip` / `Paramdex/ER/Defs`, `ModEngine2`) from candidate roots.
pub fn discover_toolchain(extra_roots: &[PathBuf]) -> ExternalToolchain {
    let mut roots: Vec<PathBuf> = extra_roots.to_vec();
    for env_key in ["ELDEN_RING_DIR", "SOULSMOD_TOOLS_DIR"] {
        if let Ok(v) = std::env::var(env_key) {
            if !v.trim().is_empty() {
                roots.push(PathBuf::from(v));
            }
        }
    }
    // Common Windows Steam & user downloads locations (best-effort read-only probe)
    #[cfg(windows)]
    {
        for candidate in [
            r"C:\Program Files (x86)\Steam\steamapps\common\ELDEN RING\Game",
            r"D:\SteamLibrary\steamapps\common\ELDEN RING\Game",
            r"E:\SteamLibrary\steamapps\common\ELDEN RING\Game",
            r"D:\downloads",
        ] {
            let p = PathBuf::from(candidate);
            if p.exists() {
                roots.push(p);
            }
        }
    }

    let mut tc = ExternalToolchain::default();
    let mut visited = std::collections::HashSet::new();
    for root in roots {
        if !root.exists() {
            continue;
        }
        scan_dir_for_tools(&root, 0, 3, &mut tc, &mut visited);
        if tc.elden_ring_game_dir.is_some()
            && tc.oo2core_dll.is_some()
            && tc.libzstd_dll.is_some()
            && tc.witchybnd_exe.is_some()
            && tc.paramdex_path.is_some()
            && tc.modengine_dir.is_some()
        {
            break;
        }
    }
    tc
}

fn scan_dir_for_tools(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    tc: &mut ExternalToolchain,
    visited: &mut std::collections::HashSet<PathBuf>,
) {
    if depth > max_depth || !visited.insert(dir.to_path_buf()) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if path.is_file() {
            if tc.oo2core_dll.is_none()
                && (lower == "oo2core_6_win64.dll"
                    || lower == "oo2core_8_win64.dll"
                    || lower == "oo2core_9_win64.dll")
            {
                tc.oo2core_dll = Some(clean_path_display(&path));
            } else if tc.libzstd_dll.is_none()
                && (lower == "libzstd.dll" || lower == "libzstd.so" || lower == "libzstd.dylib")
            {
                tc.libzstd_dll = Some(clean_path_display(&path));
            } else if tc.witchybnd_exe.is_none() && lower == "witchybnd.exe" {
                tc.witchybnd_exe = Some(clean_path_display(&path));
            } else if tc.paramdex_path.is_none() && lower == "paramdex.zip" {
                tc.paramdex_path = Some(clean_path_display(&path));
            } else if tc.modengine_dir.is_none() && lower == "modengine2_launcher.exe" {
                if let Some(parent) = path.parent() {
                    tc.modengine_dir = Some(clean_path_display(parent));
                }
            } else if tc.elden_ring_game_dir.is_none() && lower == "eldenring.exe" {
                if let Some(parent) = path.parent() {
                    if parent.join("regulation.bin").is_file() {
                        tc.elden_ring_game_dir = Some(clean_path_display(parent));
                    }
                }
            }
        } else if path.is_dir() {
            // Check for unpacked Paramdex/ER/Defs or Smithbox PARAM/ER/Defs directory
            if lower == "paramdex" || lower == "param" {
                let er_defs = path.join("ER").join("Defs");
                if er_defs.is_dir()
                    && std::fs::read_dir(&er_defs)
                        .map(|mut rd| {
                            rd.any(|e| {
                                e.ok()
                                    .and_then(|de| de.path().extension().map(|x| x.eq_ignore_ascii_case("xml")))
                                    .unwrap_or(false)
                            })
                        })
                        .unwrap_or(false)
                {
                    // Prefer Smithbox newer PARAM/ER/Defs over older DSMapStudio/Paramdex.zip
                    if tc.paramdex_path.is_none() || lower == "param" {
                        tc.paramdex_path = Some(clean_path_display(&er_defs));
                    }
                }
            }
            // Only recurse into relevant tool folders when scanning broad folders like Downloads
            let hint = lower.contains("witchy")
                || lower.contains("smithbox")
                || lower.contains("dsmap")
                || lower.contains("modengine")
                || lower.contains("elden")
                || lower.contains("assets")
                || lower.contains("paramdex")
                || depth < 1;
            if hint && !lower.starts_with('.') && lower != "target" && lower != "node_modules" {
                subdirs.push(path);
            }
        }
    }
    for sub in subdirs {
        scan_dir_for_tools(&sub, depth + 1, max_depth, tc, visited);
    }
}

pub fn is_dcx(data: &[u8]) -> bool {
    data.len() >= 76 && &data[0..4] == b"DCX\0"
}

fn read_be_u32(data: &[u8], off: usize) -> Result<u32> {
    let slice: [u8; 4] = data
        .get(off..off + 4)
        .ok_or_else(|| anyhow!("DCX truncated at offset {off}"))?
        .try_into()?;
    Ok(u32::from_be_bytes(slice))
}

/// Decompress a FromSoftware `DCX\0` payload (or return raw bytes if not DCX).
pub fn decompress_dcx(data: &[u8], tc: &ExternalToolchain) -> Result<(Vec<u8>, DcxCodec)> {
    if !is_dcx(data) {
        return Ok((data.to_vec(), DcxCodec::None));
    }
    let dcs_off = read_be_u32(data, 8)? as usize;
    let dcp_off = read_be_u32(data, 12)? as usize;
    if data.get(dcs_off..dcs_off + 4) != Some(b"DCS\0") {
        bail!("DCX missing DCS header at 0x{dcs_off:x}");
    }
    let uncompressed_size = read_be_u32(data, dcs_off + 4)? as usize;
    let compressed_size = read_be_u32(data, dcs_off + 8)? as usize;

    if data.get(dcp_off..dcp_off + 4) != Some(b"DCP\0") {
        bail!("DCX missing DCP header at 0x{dcp_off:x}");
    }
    let codec_tag = data
        .get(dcp_off + 4..dcp_off + 8)
        .ok_or_else(|| anyhow!("DCX truncated at codec tag"))?;
    let dcp_size = read_be_u32(data, dcp_off + 8)? as usize;
    let level = data.get(dcp_off + 12).copied().unwrap_or(6);

    let dca_off = dcp_off + dcp_size;
    if data.get(dca_off..dca_off + 4) != Some(b"DCA\0") {
        bail!("DCX missing DCA header at 0x{dca_off:x}");
    }
    let dca_size = read_be_u32(data, dca_off + 4)? as usize;
    let payload_off = dca_off + dca_size;
    let payload_end = payload_off
        .checked_add(compressed_size)
        .ok_or_else(|| anyhow!("DCX compressed size overflow"))?;
    let payload = data
        .get(payload_off..payload_end.min(data.len()))
        .ok_or_else(|| anyhow!("DCX payload out of bounds"))?;

    match codec_tag {
        b"DFLT" => {
            let mut dec = ZlibDecoder::new(payload);
            let mut out = Vec::with_capacity(uncompressed_size);
            dec.read_to_end(&mut out)
                .context("DCX DFLT zlib decompress failed")?;
            Ok((out, DcxCodec::Dflt))
        }
        b"KRAK" => {
            let dll = tc.oo2core_dll.as_deref().ok_or_else(|| {
                anyhow!(
                    "DCX KRAK (Oodle Kraken) requires local oo2core_6_win64.dll (from Elden Ring/Game or WitchyBND)"
                )
            })?;
            let out = oodle_decompress(dll, payload, uncompressed_size)?;
            Ok((out, DcxCodec::Krak { compression_level: level }))
        }
        b"ZSTD" => {
            let dll = tc.libzstd_dll.as_deref().ok_or_else(|| {
                anyhow!(
                    "DCX ZSTD requires local libzstd.dll / libzstd.so (e.g. from WitchyBND folder)"
                )
            })?;
            let out = zstd_decompress(dll, payload, uncompressed_size)?;
            Ok((out, DcxCodec::Zstd { compression_level: level }))
        }
        other => bail!(
            "Unsupported DCX codec: {:?}",
            String::from_utf8_lossy(other)
        ),
    }
}

/// Compress bytes into a FromSoftware `DCX\0` container.
/// Uses pure-Rust `DFLT` (Zlib) by default when `ZSTD`/`KRAK` compressor is unavailable,
/// because Elden Ring's engine accepts `DFLT`, `KRAK`, and `ZSTD` DCX containers cleanly.
pub fn compress_dcx(raw: &[u8], codec: &DcxCodec, tc: &ExternalToolchain) -> Result<Vec<u8>> {
    match codec {
        DcxCodec::None => Ok(raw.to_vec()),
        DcxCodec::Zstd { compression_level } if tc.libzstd_dll.is_some() => {
            let dll = tc.libzstd_dll.as_deref().unwrap();
            let comp = zstd_compress(dll, raw, (*compression_level).clamp(1, 21) as i32)?;
            Ok(build_dcx_frame(b"ZSTD", *compression_level, raw.len(), &comp, true))
        }
        DcxCodec::Krak { compression_level } if tc.oo2core_dll.is_some() => {
            let dll = tc.oo2core_dll.as_deref().unwrap();
            if let Ok(comp) = oodle_compress(dll, raw, (*compression_level).clamp(1, 9) as i32) {
                return Ok(build_dcx_frame(b"KRAK", *compression_level, raw.len(), &comp, false));
            }
            compress_dflt(raw)
        }
        _ => compress_dflt(raw),
    }
}

fn compress_dflt(raw: &[u8]) -> Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw)?;
    let comp = enc.finish()?;
    Ok(build_dcx_frame(b"DFLT", 9, raw.len(), &comp, false))
}

fn build_dcx_frame(
    codec: &[u8; 4],
    level: u8,
    uncompressed_len: usize,
    compressed: &[u8],
    is_zstd: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(76 + compressed.len());
    out.extend_from_slice(b"DCX\0");
    out.extend_from_slice(&(0x0001_1000u32).to_be_bytes()); // version
    out.extend_from_slice(&(0x18u32).to_be_bytes()); // header size
    out.extend_from_slice(&(0x24u32).to_be_bytes()); // DCS offset? Wait: standard ER DCX layout:
    // Standard FromSoft DCX layout (76 bytes total):
    // 0x00: "DCX\0", 0x04: 0x00011000, 0x08: 0x18 (DCS off), 0x0C: 0x24 (DCP off),
    // 0x10: 0x24 (DCP size), 0x14: 0x4C (header end / payload off)
    out.clear();
    out.extend_from_slice(b"DCX\0");
    out.extend_from_slice(&(0x0001_1000u32).to_be_bytes());
    out.extend_from_slice(&(0x0000_0018u32).to_be_bytes()); // dcs_off = 0x18
    out.extend_from_slice(&(0x0000_0024u32).to_be_bytes()); // dcp_off = 0x24
    out.extend_from_slice(&(0x0000_0044u32).to_be_bytes()); // dca_off = 0x44
    out.extend_from_slice(&(0x0000_004Cu32).to_be_bytes()); // payload_off = 0x4C

    // DCS (12 bytes @ 0x18..0x24)
    out.extend_from_slice(b"DCS\0");
    out.extend_from_slice(&(uncompressed_len as u32).to_be_bytes());
    out.extend_from_slice(&(compressed.len() as u32).to_be_bytes());

    // DCP (32 bytes @ 0x24..0x44)
    out.extend_from_slice(b"DCP\0");
    out.extend_from_slice(codec);
    out.extend_from_slice(&(0x0000_0020u32).to_be_bytes()); // dcp_size = 32
    if is_zstd {
        out.extend_from_slice(&[level, 0, 0, 0]);
        out.extend_from_slice(&[0u8; 16]);
    } else if codec == b"KRAK" {
        out.extend_from_slice(&[level, 0, 0, 0]);
        out.extend_from_slice(&[0u8; 12]);
        out.extend_from_slice(&(0x0001_0100u32).to_be_bytes());
    } else {
        // DFLT
        out.extend_from_slice(&[level, 0, 0, 0]);
        out.extend_from_slice(&[0u8; 12]);
        out.extend_from_slice(&(0x0001_0100u32).to_be_bytes());
    }

    // DCA (8 bytes @ 0x44..0x4C)
    out.extend_from_slice(b"DCA\0");
    out.extend_from_slice(&(0x0000_0008u32).to_be_bytes());

    out.extend_from_slice(compressed);
    out
}

fn oodle_decompress(dll_path: &str, src: &[u8], uncompressed_size: usize) -> Result<Vec<u8>> {
    type OodleDecompressFn = unsafe extern "C" fn(
        *const u8,
        isize,
        *mut u8,
        isize,
        i32,
        i32,
        i32,
        *mut c_void,
        isize,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        isize,
        i32,
    ) -> isize;

    let mut out = vec![0u8; uncompressed_size];
    unsafe {
        let lib = libloading::Library::new(dll_path)
            .with_context(|| format!("failed to load Oodle DLL: {dll_path}"))?;
        let func: libloading::Symbol<OodleDecompressFn> = lib
            .get(b"OodleLZ_Decompress\0")
            .context("OodleLZ_Decompress symbol not found")?;
        let ret = func(
            src.as_ptr(),
            src.len() as isize,
            out.as_mut_ptr(),
            uncompressed_size as isize,
            1, // fuzzSafe = yes
            0, // checkCRC = no
            0, // verbosity = none
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            3, // threadPhase = unthreaded
        );
        if ret <= 0 || ret as usize != uncompressed_size {
            bail!(
                "OodleLZ_Decompress returned {ret} (expected {uncompressed_size})"
            );
        }
    }
    Ok(out)
}

fn oodle_compress(dll_path: &str, src: &[u8], level: i32) -> Result<Vec<u8>> {
    type OodleCompressFn = unsafe extern "C" fn(
        i32,
        *const u8,
        isize,
        *mut u8,
        i32,
        *const c_void,
        *const c_void,
        *const c_void,
        *mut c_void,
        isize,
    ) -> isize;
    // Kraken compressor id = 8
    let bound = src.len() + 274 * ((src.len() + 0x3FFFF) / 0x40000) + 64;
    let mut out = vec![0u8; bound];
    unsafe {
        let lib = libloading::Library::new(dll_path)?;
        let func: libloading::Symbol<OodleCompressFn> = lib.get(b"OodleLZ_Compress\0")?;
        let ret = func(
            8, // Kraken
            src.as_ptr(),
            src.len() as isize,
            out.as_mut_ptr(),
            level,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            0,
        );
        if ret <= 0 {
            bail!("OodleLZ_Compress failed: {ret}");
        }
        out.truncate(ret as usize);
    }
    Ok(out)
}

fn zstd_decompress(dll_path: &str, src: &[u8], uncompressed_size: usize) -> Result<Vec<u8>> {
    type ZstdDecompressFn = unsafe extern "C" fn(*mut c_void, usize, *const c_void, usize) -> usize;
    type ZstdIsErrorFn = unsafe extern "C" fn(usize) -> u32;

    let mut out = vec![0u8; uncompressed_size];
    unsafe {
        let lib = libloading::Library::new(dll_path)
            .with_context(|| format!("failed to load libzstd: {dll_path}"))?;
        let decompress: libloading::Symbol<ZstdDecompressFn> = lib
            .get(b"ZSTD_decompress\0")
            .context("ZSTD_decompress not found")?;
        let is_error: libloading::Symbol<ZstdIsErrorFn> = lib
            .get(b"ZSTD_isError\0")
            .context("ZSTD_isError not found")?;
        let ret = decompress(
            out.as_mut_ptr().cast(),
            out.len(),
            src.as_ptr().cast(),
            src.len(),
        );
        if is_error(ret) != 0 {
            bail!("ZSTD_decompress error code {ret}");
        }
        out.truncate(ret);
    }
    Ok(out)
}

fn zstd_compress(dll_path: &str, src: &[u8], level: i32) -> Result<Vec<u8>> {
    type ZstdBoundFn = unsafe extern "C" fn(usize) -> usize;
    type ZstdCompressFn =
        unsafe extern "C" fn(*mut c_void, usize, *const c_void, usize, i32) -> usize;
    type ZstdIsErrorFn = unsafe extern "C" fn(usize) -> u32;

    unsafe {
        let lib = libloading::Library::new(dll_path)?;
        let bound_fn: libloading::Symbol<ZstdBoundFn> = lib.get(b"ZSTD_compressBound\0")?;
        let compress: libloading::Symbol<ZstdCompressFn> = lib.get(b"ZSTD_compress\0")?;
        let is_error: libloading::Symbol<ZstdIsErrorFn> = lib.get(b"ZSTD_isError\0")?;
        let bound = bound_fn(src.len());
        let mut out = vec![0u8; bound];
        let ret = compress(
            out.as_mut_ptr().cast(),
            out.len(),
            src.as_ptr().cast(),
            src.len(),
            level,
        );
        if is_error(ret) != 0 {
            bail!("ZSTD_compress error code {ret}");
        }
        out.truncate(ret);
        Ok(out)
    }
}

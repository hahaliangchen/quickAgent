//! Pure-Rust Cross-Platform `libretro` C ABI Host (`qa-plugin-nes`) for FBNeo Arcade Core.
//!
//! Zero C build-time dependencies: dynamically loads standard `fbneo_libretro.{dll,so,dylib}`
//! via `libloading` at runtime, supporting:
//! - SNK Neo Geo MVS (KOF 97/98/2002, Metal Slug)
//! - IGS PGM (Knights of Valour / 三国战纪 4P, Oriental Legend / 西游释厄传)
//! - Capcom CPS1 / CPS2 / CPS3 (Cadillacs & Dinosaurs / 恐龙快打 3P, Warriors of Fate / 吞食天地2 3P,
//!   Captain Commando / 名将 4P, Street Fighter)
//!
//! Core lookup priority:
//! 1. `QUICKAGENT_LIBRETRO_CORE` env var (direct core file or directory)
//! 2. Executable-sibling `cores/` directory
//! 3. `~/.quickagent/cores/` (`USERPROFILE` on Windows, `HOME` on Unix)
//! 4. Standard OS RetroArch cores directory (if already installed)

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_double, c_float, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};

use anyhow::{Context, Result, anyhow, bail};
use libloading::Library;

use crate::audio::AUDIO_SAMPLE_RATE;
use crate::model::NesButton;

pub const LIBRETRO_CORE_ENV: &str = "QUICKAGENT_LIBRETRO_CORE";

// ── libretro C ABI constants ──────────────────────────────────────────────────

const RETRO_DEVICE_JOYPAD: c_uint = 1;
const RETRO_DEVICE_ID_JOYPAD_B: c_uint = 0;
const RETRO_DEVICE_ID_JOYPAD_Y: c_uint = 1;
const RETRO_DEVICE_ID_JOYPAD_SELECT: c_uint = 2;
const RETRO_DEVICE_ID_JOYPAD_START: c_uint = 3;
const RETRO_DEVICE_ID_JOYPAD_UP: c_uint = 4;
const RETRO_DEVICE_ID_JOYPAD_DOWN: c_uint = 5;
const RETRO_DEVICE_ID_JOYPAD_LEFT: c_uint = 6;
const RETRO_DEVICE_ID_JOYPAD_RIGHT: c_uint = 7;
const RETRO_DEVICE_ID_JOYPAD_A: c_uint = 8;
const RETRO_DEVICE_ID_JOYPAD_X: c_uint = 9;
const RETRO_DEVICE_ID_JOYPAD_L: c_uint = 10;
const RETRO_DEVICE_ID_JOYPAD_R: c_uint = 11;
const RETRO_DEVICE_ID_JOYPAD_MASK: c_uint = 256;

const RETRO_MEMORY_SYSTEM_RAM: c_uint = 2;

pub const RETRO_PIXEL_FORMAT_0RGB1555: u32 = 0;
pub const RETRO_PIXEL_FORMAT_XRGB8888: u32 = 1;
pub const RETRO_PIXEL_FORMAT_RGB565: u32 = 2;

const RETRO_ENVIRONMENT_EXPERIMENTAL: c_uint = 0x10000;
const RETRO_ENVIRONMENT_SET_ROTATION: c_uint = 1;
const RETRO_ENVIRONMENT_GET_OVERSCAN: c_uint = 2;
const RETRO_ENVIRONMENT_GET_CAN_DUPE: c_uint = 3;
const RETRO_ENVIRONMENT_SET_MESSAGE: c_uint = 6;
const RETRO_ENVIRONMENT_SHUTDOWN: c_uint = 7;
const RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY: c_uint = 9;
const RETRO_ENVIRONMENT_SET_PIXEL_FORMAT: c_uint = 10;
const RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS: c_uint = 11;
const RETRO_ENVIRONMENT_GET_VARIABLE: c_uint = 15;
const RETRO_ENVIRONMENT_SET_VARIABLES: c_uint = 16;
const RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE: c_uint = 17;
const RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME: c_uint = 18;
const RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE: c_uint = 23;
const RETRO_ENVIRONMENT_GET_LOG_INTERFACE: c_uint = 27;
const RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY: c_uint = 31;
const RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO: c_uint = 32;
const RETRO_ENVIRONMENT_SET_CONTROLLER_INFO: c_uint = 35;
const RETRO_ENVIRONMENT_SET_MEMORY_MAPS: c_uint = 36 | RETRO_ENVIRONMENT_EXPERIMENTAL;
const RETRO_ENVIRONMENT_SET_GEOMETRY: c_uint = 37;
const RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS: c_uint = 42 | RETRO_ENVIRONMENT_EXPERIMENTAL;
const RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS: c_uint = 44;
const RETRO_ENVIRONMENT_GET_INPUT_BITMASKS: c_uint = 51 | RETRO_ENVIRONMENT_EXPERIMENTAL;
const RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION: c_uint = 52;
const RETRO_ENVIRONMENT_SET_CORE_OPTIONS: c_uint = 53;
const RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL: c_uint = 54;
const RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY: c_uint = 55;
const RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER: c_uint = 56;
const RETRO_ENVIRONMENT_GET_LANGUAGE: c_uint = 39;

// ── libretro C ABI structs & function pointers ───────────────────────────────

#[repr(C)]
struct RetroSystemInfo {
    library_name: *const c_char,
    library_version: *const c_char,
    valid_extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RetroGameGeometry {
    base_width: c_uint,
    base_height: c_uint,
    max_width: c_uint,
    max_height: c_uint,
    aspect_ratio: c_float,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RetroSystemTiming {
    fps: c_double,
    sample_rate: c_double,
}

impl Default for RetroSystemTiming {
    fn default() -> Self {
        Self {
            fps: 60.0,
            sample_rate: AUDIO_SAMPLE_RATE as c_double,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RetroSystemAvInfo {
    geometry: RetroGameGeometry,
    timing: RetroSystemTiming,
}

#[repr(C)]
struct RetroGameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
struct RetroVariable {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct RetroMessage {
    msg: *const c_char,
    frames: c_uint,
}

type RetroEnvironmentCb = unsafe extern "C" fn(cmd: c_uint, data: *mut c_void) -> bool;
type RetroVideoRefreshCb =
    unsafe extern "C" fn(data: *const c_void, width: c_uint, height: c_uint, pitch: usize);
type RetroAudioSampleCb = unsafe extern "C" fn(left: i16, right: i16);
type RetroAudioSampleBatchCb = unsafe extern "C" fn(data: *const i16, frames: usize) -> usize;
type RetroInputPollCb = unsafe extern "C" fn();
type RetroInputStateCb =
    unsafe extern "C" fn(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16;

type FnSetEnvironment = unsafe extern "C" fn(RetroEnvironmentCb);
type FnSetVideoRefresh = unsafe extern "C" fn(RetroVideoRefreshCb);
type FnSetAudioSample = unsafe extern "C" fn(RetroAudioSampleCb);
type FnSetAudioSampleBatch = unsafe extern "C" fn(RetroAudioSampleBatchCb);
type FnSetInputPoll = unsafe extern "C" fn(RetroInputPollCb);
type FnSetInputState = unsafe extern "C" fn(RetroInputStateCb);
type FnInit = unsafe extern "C" fn();
type FnDeinit = unsafe extern "C" fn();
type FnGetSystemInfo = unsafe extern "C" fn(*mut RetroSystemInfo);
type FnGetSystemAvInfo = unsafe extern "C" fn(*mut RetroSystemAvInfo);
type FnSetControllerPortDevice = unsafe extern "C" fn(c_uint, c_uint);
type FnReset = unsafe extern "C" fn();
type FnRun = unsafe extern "C" fn();
type FnSerializeSize = unsafe extern "C" fn() -> usize;
type FnSerialize = unsafe extern "C" fn(*mut c_void, usize) -> bool;
type FnUnserialize = unsafe extern "C" fn(*const c_void, usize) -> bool;
type FnLoadGame = unsafe extern "C" fn(*const RetroGameInfo) -> bool;
type FnUnloadGame = unsafe extern "C" fn();
type FnGetMemoryData = unsafe extern "C" fn(c_uint) -> *mut c_void;
type FnGetMemorySize = unsafe extern "C" fn(c_uint) -> usize;

// ── Platform core path resolution ─────────────────────────────────────────────

pub fn platform_fbneo_filename() -> &'static str {
    #[cfg(windows)]
    {
        "fbneo_libretro.dll"
    }
    #[cfg(target_os = "macos")]
    {
        "fbneo_libretro.dylib"
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        "fbneo_libretro.so"
    }
}

pub fn default_cores_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
        .map(|home| PathBuf::from(home).join(".quickagent").join("cores"))
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn display_clean(path: &Path) -> String {
    strip_verbatim(path).to_string_lossy().replace('\\', "/")
}

/// Prepare a filesystem path for C `fopen`-based `libretro` cores (such as `fbneo_libretro.dll`).
/// On Windows, when a path contains non-ASCII characters (e.g. Chinese folder names like `桌面`),
/// falls back to the Win32 8.3 ASCII short path via `GetShortPathNameW` so ANSI `fopen` inside
/// prebuilt Windows DLLs can open it reliably.
pub fn path_for_c_libretro(path: &Path) -> String {
    let clean = strip_verbatim(path);
    #[cfg(windows)]
    {
        // FBNeo's Windows libretro core splits ROM directory/filename using native `\`
        // (`PATH_DEFAULT_SLASH_C()`); passing POSIX `/` leaves its archive search path empty!
        let native = PathBuf::from(clean.to_string_lossy().replace('/', "\\"));
        let raw = native.to_string_lossy().into_owned();
        if !raw.is_ascii() {
            if let Some(short) = windows_short_path_utf8(&native) {
                return short;
            }
        }
        raw
    }
    #[cfg(not(windows))]
    {
        clean.to_string_lossy().into_owned()
    }
}

/// Convert a filesystem path into a NUL-terminated `CString` suitable for C `fopen`-based
/// `libretro` cores. On Windows, if 8.3 short paths are disabled on a non-system volume (e.g.
/// `D:\街机\kof97.zip`), falls back to the active ANSI codepage (`CP_ACP`) via
/// `WideCharToMultiByte` so MinGW/MSVCRT `fopen` opens Chinese paths cleanly.
pub fn path_for_c_libretro_cstring(path: &Path) -> Result<CString> {
    let s = path_for_c_libretro(path);
    #[cfg(windows)]
    if !s.is_ascii() {
        if let Some(ansi) = windows_utf16_to_acp_bytes(Path::new(&s))
            && let Ok(cs) = CString::new(ansi)
        {
            return Ok(cs);
        }
    }
    CString::new(s).context("libretro 路径包含非法空字符")
}

#[cfg(windows)]
fn windows_utf16_to_acp_bytes(path: &Path) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WideCharToMultiByte(
            code_page: u32,
            dw_flags: u32,
            lp_wide_char_str: *const u16,
            cch_wide_char: i32,
            lp_multi_byte_str: *mut u8,
            cb_multi_byte: i32,
            lp_default_char: *const u8,
            lp_used_default_char: *mut i32,
        ) -> i32;
    }

    const CP_ACP: u32 = 0;
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() || wide.len() > i32::MAX as usize {
        return None;
    }
    let mut used_default: i32 = 0;
    let needed = unsafe {
        WideCharToMultiByte(
            CP_ACP,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            &mut used_default,
        )
    };
    if needed <= 0 || used_default != 0 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    used_default = 0;
    let written = unsafe {
        WideCharToMultiByte(
            CP_ACP,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            buf.as_mut_ptr(),
            needed,
            std::ptr::null(),
            &mut used_default,
        )
    };
    if written <= 0 || used_default != 0 {
        return None;
    }
    buf.truncate(written as usize);
    Some(buf)
}

#[cfg(windows)]
fn windows_short_path_utf8(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let needed = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return None;
    }
    let mut out = vec![0u16; needed as usize];
    let written = unsafe { GetShortPathNameW(wide.as_ptr(), out.as_mut_ptr(), needed) };
    if written == 0 || written >= needed {
        return None;
    }
    Some(String::from_utf16_lossy(&out[..written as usize]))
}

/// Pure core candidate resolution (separated for deterministic cross-platform unit testing).
pub fn resolve_core_path_from(
    env_override: Option<&Path>,
    exe_dir: Option<&Path>,
    home_cores_dir: Option<&Path>,
    extra_fallback_dirs: &[PathBuf],
    filename: &str,
) -> Option<PathBuf> {
    if let Some(p) = env_override {
        if p.is_file() {
            return Some(strip_verbatim(p));
        }
        let nested = p.join(filename);
        if nested.is_file() {
            return Some(strip_verbatim(&nested));
        }
    }
    if let Some(ed) = exe_dir {
        let candidate = ed.join("cores").join(filename);
        if candidate.is_file() {
            return Some(strip_verbatim(&candidate));
        }
    }
    if let Some(hc) = home_cores_dir {
        let candidate = hc.join(filename);
        if candidate.is_file() {
            return Some(strip_verbatim(&candidate));
        }
    }
    for dir in extra_fallback_dirs {
        let candidate = dir.join(filename);
        if candidate.is_file() {
            return Some(strip_verbatim(&candidate));
        }
    }
    None
}

fn platform_retroarch_fallback_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/lib/libretro"));
        dirs.push(PathBuf::from("/usr/lib/x86_64-linux-gnu/libretro"));
        dirs.push(PathBuf::from("/usr/lib/aarch64-linux-gnu/libretro"));
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(home).join(".config/retroarch/cores"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            dirs.push(
                PathBuf::from(home)
                    .join("Library/Application Support/RetroArch/cores"),
            );
        }
    }
    #[cfg(windows)]
    {
        dirs.push(PathBuf::from(r"C:\RetroArch-Win64\cores"));
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(appdata).join("RetroArch").join("cores"));
        }
    }
    dirs
}

/// Locate the platform FBNeo `libretro` dynamic library following the documented search order:
/// 1. `QUICKAGENT_LIBRETRO_CORE` env var
/// 2. Packaged app resources (`GROW_RESOURCES_DIR/cores/`, `<exe_dir>/cores/`, macOS `Contents/Resources/cores/`)
/// 3. `~/.quickagent/cores/` (`USERPROFILE` on Windows, `HOME` on Unix)
/// 4. Local repo/cwd `cores/` (for `cargo run` dev) & OS RetroArch fallback directories
pub fn find_fbneo_core_path() -> Option<PathBuf> {
    let fname = platform_fbneo_filename();
    let env_val = std::env::var(LIBRETRO_CORE_ENV)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));

    // Check explicit env override first
    if let Some(p) = resolve_core_path_from(env_val.as_deref(), None, None, &[], fname) {
        return Some(p);
    }

    // Check packaged app resource directories (Linux/Windows sibling `cores/`, macOS `Contents/Resources/cores/`)
    let mut bundle_dirs = Vec::new();
    if let Ok(res_dir) = std::env::var("GROW_RESOURCES_DIR")
        && !res_dir.trim().is_empty()
    {
        bundle_dirs.push(PathBuf::from(res_dir.trim()).join("cores"));
    }
    if let Some(ref ed) = exe_dir {
        bundle_dirs.push(ed.join("cores"));
        if let Some(parent) = ed.parent() {
            // macOS `QuickAgent.app/Contents/MacOS/../Resources/cores`
            bundle_dirs.push(parent.join("Resources").join("cores"));
        }
    }
    if let Some(p) = resolve_core_path_from(None, None, None, &bundle_dirs, fname) {
        return Some(p);
    }

    // Check user home `~/.quickagent/cores/`, dev workspace `<cwd>/cores/`, then RetroArch fallbacks
    let home_cores = default_cores_dir();
    let mut fallbacks = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        fallbacks.push(cwd.join("cores"));
        if let Some(parent) = cwd.parent() {
            fallbacks.push(parent.join("cores"));
        }
    }
    fallbacks.extend(platform_retroarch_fallback_dirs());
    resolve_core_path_from(None, None, home_cores.as_deref(), &fallbacks, fname)
}

/// Human-friendly placement guide shown when the user opens an arcade ROM without FBNeo installed.
pub fn missing_fbneo_core_guide() -> String {
    let fname = platform_fbneo_filename();
    let target = default_cores_dir()
        .map(|d| display_clean(&d.join(fname)))
        .unwrap_or_else(|| format!("~/.quickagent/cores/{fname}"));
    format!(
        "尚未安装街机核心 `{fname}`（FC / GBA 纯 Rust 双核不受影响）。\n\
        请将开源 FinalBurn Neo libretro 核心放入项目/程序同级 `cores/{fname}` 目录，\n\
        或放入：{target}，或设置环境变量 `{LIBRETRO_CORE_ENV}`。\n\
        （打包脚本会自动将项目根目录 `cores/` 下对应平台的核心打进安装包；Neo Geo 需 `neogeo.zip`，三国战纪/西游释厄传需 `pgm.zip`）"
    )
}

// ── Pixel conversion, rotation, audio resampling & RetroPad mapping ───────────

/// Convert a libretro framebuffer (`XRGB8888`, `RGB565`, or `0RGB1555`) with arbitrary row `pitch`
/// and optional `rotation` (`0`=0°, `1`=90° CCW, `2`=180°, `3`=270° CCW) into tightly-packed RGBA8888.
pub fn convert_libretro_frame_to_rgba(
    src: &[u8],
    width: u32,
    height: u32,
    pitch: usize,
    pixel_format: u32,
    rotation: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return None;
    }
    let bpp = if pixel_format == RETRO_PIXEL_FORMAT_XRGB8888 {
        4usize
    } else {
        2usize
    };
    let row_bytes = w.checked_mul(bpp)?;
    if pitch < row_bytes || src.len() < pitch.saturating_mul(h.saturating_sub(1)).saturating_add(row_bytes) {
        return None;
    }

    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_row = &src[y * pitch..y * pitch + row_bytes];
        let dst_row = &mut rgba[y * w * 4..(y + 1) * w * 4];
        match pixel_format {
            RETRO_PIXEL_FORMAT_XRGB8888 => {
                for (px, dst) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
                    let word = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
                    dst[0] = ((word >> 16) & 0xFF) as u8;
                    dst[1] = ((word >> 8) & 0xFF) as u8;
                    dst[2] = (word & 0xFF) as u8;
                    dst[3] = 255;
                }
            }
            RETRO_PIXEL_FORMAT_RGB565 => {
                for (px, dst) in src_row.chunks_exact(2).zip(dst_row.chunks_exact_mut(4)) {
                    let v = u16::from_ne_bytes([px[0], px[1]]);
                    let r5 = ((v >> 11) & 0x1F) as u8;
                    let g6 = ((v >> 5) & 0x3F) as u8;
                    let b5 = (v & 0x1F) as u8;
                    dst[0] = (r5 << 3) | (r5 >> 2);
                    dst[1] = (g6 << 2) | (g6 >> 4);
                    dst[2] = (b5 << 3) | (b5 >> 2);
                    dst[3] = 255;
                }
            }
            _ => {
                // RETRO_PIXEL_FORMAT_0RGB1555
                for (px, dst) in src_row.chunks_exact(2).zip(dst_row.chunks_exact_mut(4)) {
                    let v = u16::from_ne_bytes([px[0], px[1]]);
                    let r5 = ((v >> 10) & 0x1F) as u8;
                    let g5 = ((v >> 5) & 0x1F) as u8;
                    let b5 = (v & 0x1F) as u8;
                    dst[0] = (r5 << 3) | (r5 >> 2);
                    dst[1] = (g5 << 3) | (g5 >> 2);
                    dst[2] = (b5 << 3) | (b5 >> 2);
                    dst[3] = 255;
                }
            }
        }
    }

    match rotation & 3 {
        0 => Some((width, height, rgba)),
        1 => {
            // 90° CCW: (x, y) -> (y, w - 1 - x), dims become (h, w)
            let mut rot = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 4;
                    let dx = y;
                    let dy = w - 1 - x;
                    let di = (dy * h + dx) * 4;
                    rot[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                }
            }
            Some((height, width, rot))
        }
        2 => {
            // 180°
            let mut rot = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 4;
                    let di = ((h - 1 - y) * w + (w - 1 - x)) * 4;
                    rot[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                }
            }
            Some((width, height, rot))
        }
        _ => {
            // 270° CCW (90° CW): (x, y) -> (h - 1 - y, x), dims become (h, w)
            let mut rot = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 4;
                    let dx = h - 1 - y;
                    let dy = x;
                    let di = (dy * h + dx) * 4;
                    rot[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                }
            }
            Some((height, width, rot))
        }
    }
}

/// Map our unified 16-bit `NesButton` mask to a libretro `RETRO_DEVICE_ID_JOYPAD_*` bitmask.
pub fn nes_mask_to_retropad_mask(mask: u16) -> u16 {
    let mut out = 0u16;
    // Note FBNeo button convention:
    // RetroPad B (0) = Arcade A (J / 轻拳 / 攻击)
    // RetroPad A (8) = Arcade B (K / 轻脚 / 跳跃)
    // RetroPad Y (1) = Arcade C (U / 重拳 / 切道具)
    // RetroPad X (9) = Arcade D (I / 重脚 / 用道具)
    // RetroPad L (10) = Arcade 5th (Q)
    // RetroPad R (11) = Arcade 6th (E)
    // RetroPad Select (2) = Coin (C / Shift)
    // RetroPad Start (3) = Start (Enter)
    if (mask & NesButton::B.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_B;
    }
    if (mask & NesButton::Y.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_Y;
    }
    if (mask & (NesButton::Select.mask() | NesButton::Coin.mask())) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_SELECT;
    }
    if (mask & NesButton::Start.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_START;
    }
    if (mask & NesButton::Up.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_UP;
    }
    if (mask & NesButton::Down.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_DOWN;
    }
    if (mask & NesButton::Left.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_LEFT;
    }
    if (mask & NesButton::Right.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_RIGHT;
    }
    if (mask & NesButton::A.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_A;
    }
    if (mask & NesButton::X.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_X;
    }
    if (mask & NesButton::L.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_L;
    }
    if (mask & NesButton::R.mask()) != 0 {
        out |= 1 << RETRO_DEVICE_ID_JOYPAD_R;
    }
    out
}

/// Simple fractional linear resampler converting stereo `i16` core audio to 44.1 kHz mono `f32`.
pub struct MonoAudioResampler {
    in_rate: f64,
    out_rate: f64,
    phase: f64,
    prev: f32,
}

impl MonoAudioResampler {
    pub fn new(in_rate: f64, out_rate: f64) -> Self {
        Self {
            in_rate: if in_rate > 1_000.0 { in_rate } else { out_rate },
            out_rate,
            phase: 0.0,
            prev: 0.0,
        }
    }

    pub fn set_in_rate(&mut self, in_rate: f64) {
        if in_rate > 1_000.0 {
            self.in_rate = in_rate;
        }
    }

    pub fn push_stereo_i16(&mut self, interleaved: &[i16], out: &mut Vec<f32>) {
        let frames = interleaved.len() / 2;
        if frames == 0 {
            return;
        }
        // Fast path when core already outputs 44.1 kHz
        if (self.in_rate - self.out_rate).abs() < 25.0 {
            out.reserve(frames);
            for pair in interleaved.chunks_exact(2) {
                let mono = (f32::from(pair[0]) + f32::from(pair[1])) * (0.5 / 32768.0);
                out.push(mono);
                self.prev = mono;
            }
            return;
        }
        let step = self.in_rate / self.out_rate;
        let est = ((frames as f64) / step).ceil() as usize + 2;
        out.reserve(est);
        for pair in interleaved.chunks_exact(2) {
            let cur = (f32::from(pair[0]) + f32::from(pair[1])) * (0.5 / 32768.0);
            while self.phase < 1.0 {
                let frac = self.phase as f32;
                out.push(self.prev + (cur - self.prev) * frac);
                self.phase += step;
            }
            self.phase -= 1.0;
            self.prev = cur;
        }
    }
}

// ── Thread-local callback bridge ──────────────────────────────────────────────

struct CallbackContext {
    system_dir: CString,
    save_dir: CString,
    var_values: HashMap<String, CString>,
    pixel_format: u32,
    rotation: u32,
    av_info: RetroSystemAvInfo,
    pad_masks: [u16; 4],
    frame_width: u32,
    frame_height: u32,
    frame_rgba: Vec<u8>,
    frame_updated: bool,
    resampler: MonoAudioResampler,
    audio_out: Vec<f32>,
    shutdown_requested: bool,
    last_message: Option<String>,
}

thread_local! {
    static ACTIVE_CTX: Cell<*mut CallbackContext> = const { Cell::new(std::ptr::null_mut()) };
}

struct CtxScope {
    prev: *mut CallbackContext,
}

impl CtxScope {
    fn enter(ctx: &mut CallbackContext) -> Self {
        let prev = ACTIVE_CTX.with(|c| {
            let old = c.get();
            c.set(ctx as *mut CallbackContext);
            old
        });
        Self { prev }
    }
}

impl Drop for CtxScope {
    fn drop(&mut self) {
        ACTIVE_CTX.with(|c| c.set(self.prev));
    }
}

unsafe fn with_active_ctx<R>(f: impl FnOnce(&mut CallbackContext) -> R) -> Option<R> {
    let ptr = ACTIVE_CTX.with(Cell::get);
    if ptr.is_null() {
        return None;
    }
    Some(f(unsafe { &mut *ptr }))
}

unsafe extern "C" fn env_cb(cmd: c_uint, data: *mut c_void) -> bool {
    unsafe {
        with_active_ctx(|ctx| match cmd {
            RETRO_ENVIRONMENT_SET_ROTATION => {
                if !data.is_null() {
                    ctx.rotation = *(data as *const c_uint);
                }
                true
            }
            RETRO_ENVIRONMENT_GET_OVERSCAN => {
                if !data.is_null() {
                    *(data as *mut bool) = false;
                }
                true
            }
            RETRO_ENVIRONMENT_GET_CAN_DUPE => {
                if !data.is_null() {
                    *(data as *mut bool) = true;
                }
                true
            }
            RETRO_ENVIRONMENT_SET_MESSAGE => {
                if !data.is_null() {
                    let msg = &*(data as *const RetroMessage);
                    if !msg.msg.is_null() {
                        let s = CStr::from_ptr(msg.msg).to_string_lossy().trim().to_owned();
                        if !s.is_empty() {
                            tracing::debug!("libretro message: {s}");
                            ctx.last_message = Some(s);
                        }
                    }
                }
                true
            }
            RETRO_ENVIRONMENT_SHUTDOWN => {
                ctx.shutdown_requested = true;
                true
            }
            RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY => {
                if !data.is_null() {
                    *(data as *mut *const c_char) = ctx.system_dir.as_ptr();
                }
                true
            }
            RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => {
                if !data.is_null() {
                    *(data as *mut *const c_char) = ctx.save_dir.as_ptr();
                }
                true
            }
            RETRO_ENVIRONMENT_SET_PIXEL_FORMAT => {
                if data.is_null() {
                    return false;
                }
                let fmt = *(data as *const u32);
                if matches!(
                    fmt,
                    RETRO_PIXEL_FORMAT_0RGB1555
                        | RETRO_PIXEL_FORMAT_XRGB8888
                        | RETRO_PIXEL_FORMAT_RGB565
                ) {
                    ctx.pixel_format = fmt;
                    true
                } else {
                    false
                }
            }
            RETRO_ENVIRONMENT_GET_VARIABLE => {
                if data.is_null() {
                    return false;
                }
                let var = &mut *(data as *mut RetroVariable);
                if var.key.is_null() {
                    return false;
                }
                let key = CStr::from_ptr(var.key).to_string_lossy();
                if let Some(val) = ctx.var_values.get(key.as_ref()) {
                    var.value = val.as_ptr();
                    true
                } else {
                    var.value = std::ptr::null();
                    false
                }
            }
            RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE => {
                if !data.is_null() {
                    *(data as *mut bool) = false;
                }
                true
            }
            RETRO_ENVIRONMENT_SET_GEOMETRY => {
                if !data.is_null() {
                    ctx.av_info.geometry = *(data as *const RetroGameGeometry);
                }
                true
            }
            RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO => {
                if !data.is_null() {
                    let info = *(data as *const RetroSystemAvInfo);
                    ctx.av_info = info;
                    ctx.resampler.set_in_rate(info.timing.sample_rate);
                }
                true
            }
            RETRO_ENVIRONMENT_GET_INPUT_BITMASKS => true,
            RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION => {
                if !data.is_null() {
                    *(data as *mut c_uint) = 0;
                }
                true
            }
            RETRO_ENVIRONMENT_GET_LANGUAGE => {
                if !data.is_null() {
                    // RETRO_LANGUAGE_CHINESE_SIMPLIFIED = 12 (fallback English = 0)
                    *(data as *mut c_uint) = 0;
                }
                true
            }
            RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS
            | RETRO_ENVIRONMENT_SET_VARIABLES
            | RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME
            | RETRO_ENVIRONMENT_SET_CONTROLLER_INFO
            | RETRO_ENVIRONMENT_SET_MEMORY_MAPS
            | RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS
            | RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS
            | RETRO_ENVIRONMENT_SET_CORE_OPTIONS
            | RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL
            | RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY => true,
            RETRO_ENVIRONMENT_GET_LOG_INTERFACE
            | RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE
            | RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER => false,
            _ => false,
        })
        .unwrap_or(false)
    }
}

unsafe extern "C" fn video_refresh_cb(
    data: *const c_void,
    width: c_uint,
    height: c_uint,
    pitch: usize,
) {
    // `RETRO_HW_FRAME_BUFFER_VALID` is `(void*)-1`; ignore hardware-rendered sentinel & null dupe frames.
    const RETRO_HW_FRAME_BUFFER_VALID: usize = usize::MAX;
    if data.is_null()
        || (data as usize) == RETRO_HW_FRAME_BUFFER_VALID
        || width == 0
        || height == 0
    {
        return;
    }
    unsafe {
        let _ = with_active_ctx(|ctx| {
            let total_bytes = pitch.saturating_mul(height as usize);
            if total_bytes == 0 {
                return;
            }
            let src = std::slice::from_raw_parts(data as *const u8, total_bytes);
            if let Some((ow, oh, rgba)) = convert_libretro_frame_to_rgba(
                src,
                width,
                height,
                pitch,
                ctx.pixel_format,
                ctx.rotation,
            ) {
                ctx.frame_width = ow;
                ctx.frame_height = oh;
                ctx.frame_rgba = rgba;
                ctx.frame_updated = true;
            }
        });
    }
}

unsafe extern "C" fn audio_sample_cb(left: i16, right: i16) {
    unsafe {
        let _ = with_active_ctx(|ctx| {
            let pair = [left, right];
            ctx.resampler.push_stereo_i16(&pair, &mut ctx.audio_out);
        });
    }
}

unsafe extern "C" fn audio_sample_batch_cb(data: *const i16, frames: usize) -> usize {
    if data.is_null() || frames == 0 {
        return 0;
    }
    unsafe {
        let _ = with_active_ctx(|ctx| {
            let slice = std::slice::from_raw_parts(data, frames.saturating_mul(2));
            ctx.resampler.push_stereo_i16(slice, &mut ctx.audio_out);
        });
    }
    frames
}

unsafe extern "C" fn input_poll_cb() {}

unsafe extern "C" fn input_state_cb(
    port: c_uint,
    device: c_uint,
    index: c_uint,
    id: c_uint,
) -> i16 {
    if device != RETRO_DEVICE_JOYPAD || index != 0 || port >= 4 {
        return 0;
    }
    unsafe {
        with_active_ctx(|ctx| {
            let mask = ctx.pad_masks[port as usize];
            if id == RETRO_DEVICE_ID_JOYPAD_MASK {
                mask as i16
            } else if id < 16 && (mask & (1u16 << id)) != 0 {
                1
            } else {
                0
            }
        })
        .unwrap_or(0)
    }
}

// ── Process-wide Send-safe lease for non-reentrant C libretro cores ───────────
// Most C libretro cores (including FBNeo) store emulator state in process-global C statics,
// so two `LibretroCore` instances must never exist concurrently inside the same process.

struct GlobalLibretroLease;

impl GlobalLibretroLease {
    fn lock_pair() -> &'static (Mutex<bool>, Condvar) {
        static PAIR: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();
        PAIR.get_or_init(|| (Mutex::new(false), Condvar::new()))
    }

    fn acquire() -> Self {
        let (mu, cv) = Self::lock_pair();
        let mut active = mu.lock().unwrap_or_else(|e| e.into_inner());
        while *active {
            active = cv.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active = true;
        Self
    }
}

impl Drop for GlobalLibretroLease {
    fn drop(&mut self) {
        let (mu, cv) = Self::lock_pair();
        let mut active = mu.lock().unwrap_or_else(|e| e.into_inner());
        *active = false;
        cv.notify_one();
    }
}

// ── Loaded libretro core runtime ──────────────────────────────────────────────

pub struct LibretroCore {
    _lib: Library,
    fn_deinit: FnDeinit,
    fn_reset: FnReset,
    fn_run: FnRun,
    fn_serialize_size: FnSerializeSize,
    fn_serialize: FnSerialize,
    fn_unserialize: FnUnserialize,
    fn_unload_game: FnUnloadGame,
    fn_get_memory_data: FnGetMemoryData,
    fn_get_memory_size: FnGetMemorySize,
    ctx: Box<CallbackContext>,
    game_loaded: bool,
    core_name: String,
    // Dropped LAST (after `Drop::drop` runs `retro_unload_game` + `retro_deinit` and `_lib` drops).
    _global_lease: GlobalLibretroLease,
}

// `LibretroCore` is exclusively owned inside `Mutex<ConsoleInner>`; all libretro C calls run
// sequentially under that lock with an active `CtxScope`.
unsafe impl Send for LibretroCore {}

impl LibretroCore {
    pub fn load_fbneo(rom_path: &Path, save_root: Option<&Path>) -> Result<Self> {
        let Some(core_path) = find_fbneo_core_path() else {
            bail!("{}", missing_fbneo_core_guide());
        };
        Self::load_with_core(&core_path, rom_path, save_root)
    }

    pub fn load_with_core(
        core_path: &Path,
        rom_path: &Path,
        save_root: Option<&Path>,
    ) -> Result<Self> {
        let clean_core = strip_verbatim(core_path);
        let clean_rom = strip_verbatim(rom_path);
        if !clean_rom.is_file() {
            bail!("找不到街机 ROM 文件：{}", display_clean(&clean_rom));
        }

        // Acquire process-wide non-reentrant core lease BEFORE `dlopen`/`retro_init`.
        let _global_lease = GlobalLibretroLease::acquire();

        let system_dir_path = default_cores_dir()
            .map(|d| d.join("system"))
            .or_else(|| clean_rom.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let save_dir_path = save_root
            .map(|r| r.join("arcade-nvram"))
            .unwrap_or_else(|| system_dir_path.join("saves"));
        let _ = std::fs::create_dir_all(system_dir_path.join("fbneo"));
        let _ = std::fs::create_dir_all(&save_dir_path);

        let system_dir = path_for_c_libretro_cstring(&system_dir_path)
            .context("invalid arcade system directory path")?;
        let save_dir = path_for_c_libretro_cstring(&save_dir_path)
            .context("invalid arcade save directory path")?;

        let mut var_values = HashMap::new();
        for (k, v) in [
            ("fbneo-diagnostic-input", "None"),
            ("fbneo-frameskip", "disabled"),
            ("fbneo-cpu-speed-adjust", "100%"),
            ("fbneo-hiscores", "enabled"),
        ] {
            if let Ok(cs) = CString::new(v) {
                var_values.insert(k.to_owned(), cs);
            }
        }

        let mut ctx = Box::new(CallbackContext {
            system_dir,
            save_dir,
            var_values,
            pixel_format: RETRO_PIXEL_FORMAT_0RGB1555,
            rotation: 0,
            av_info: RetroSystemAvInfo::default(),
            pad_masks: [0; 4],
            frame_width: 320,
            frame_height: 224,
            frame_rgba: vec![0u8; 320 * 224 * 4],
            frame_updated: false,
            resampler: MonoAudioResampler::new(AUDIO_SAMPLE_RATE as f64, AUDIO_SAMPLE_RATE as f64),
            audio_out: Vec::with_capacity(2048),
            shutdown_requested: false,
            last_message: None,
        });

        let lib = unsafe { Library::new(&clean_core) }
            .with_context(|| format!("加载街机核心动态库失败：{}", display_clean(&clean_core)))?;

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let s: libloading::Symbol<'_, $ty> = unsafe { lib.get($name) }
                    .with_context(|| format!("核心缺少 libretro 符号 {}", String::from_utf8_lossy($name)))?;
                *s
            }};
        }

        let fn_set_env = sym!(b"retro_set_environment\0", FnSetEnvironment);
        let fn_set_video = sym!(b"retro_set_video_refresh\0", FnSetVideoRefresh);
        let fn_set_audio = sym!(b"retro_set_audio_sample\0", FnSetAudioSample);
        let fn_set_audio_batch = sym!(b"retro_set_audio_sample_batch\0", FnSetAudioSampleBatch);
        let fn_set_input_poll = sym!(b"retro_set_input_poll\0", FnSetInputPoll);
        let fn_set_input_state = sym!(b"retro_set_input_state\0", FnSetInputState);
        let fn_init = sym!(b"retro_init\0", FnInit);
        let fn_deinit = sym!(b"retro_deinit\0", FnDeinit);
        let fn_get_sys_info = sym!(b"retro_get_system_info\0", FnGetSystemInfo);
        let fn_get_av_info = sym!(b"retro_get_system_av_info\0", FnGetSystemAvInfo);
        let fn_set_port = sym!(b"retro_set_controller_port_device\0", FnSetControllerPortDevice);
        let fn_reset = sym!(b"retro_reset\0", FnReset);
        let fn_run = sym!(b"retro_run\0", FnRun);
        let fn_serialize_size = sym!(b"retro_serialize_size\0", FnSerializeSize);
        let fn_serialize = sym!(b"retro_serialize\0", FnSerialize);
        let fn_unserialize = sym!(b"retro_unserialize\0", FnUnserialize);
        let fn_load_game = sym!(b"retro_load_game\0", FnLoadGame);
        let fn_unload_game = sym!(b"retro_unload_game\0", FnUnloadGame);
        let fn_get_memory_data = sym!(b"retro_get_memory_data\0", FnGetMemoryData);
        let fn_get_memory_size = sym!(b"retro_get_memory_size\0", FnGetMemorySize);

        let core_name = {
            let _scope = CtxScope::enter(&mut ctx);
            unsafe {
                fn_set_env(env_cb);
                fn_set_video(video_refresh_cb);
                fn_set_audio(audio_sample_cb);
                fn_set_audio_batch(audio_sample_batch_cb);
                fn_set_input_poll(input_poll_cb);
                fn_set_input_state(input_state_cb);
                fn_init();
            }

            let mut sys_info = RetroSystemInfo {
                library_name: std::ptr::null(),
                library_version: std::ptr::null(),
                valid_extensions: std::ptr::null(),
                need_fullpath: true,
                block_extract: false,
            };
            unsafe { fn_get_sys_info(&mut sys_info) };
            let name = if !sys_info.library_name.is_null() {
                unsafe { CStr::from_ptr(sys_info.library_name) }
                    .to_string_lossy()
                    .into_owned()
            } else {
                "FBNeo".to_owned()
            };

            let c_rom_path = path_for_c_libretro_cstring(&clean_rom)
                .context("街机 ROM 路径包含非法空字符")?;
            let rom_bytes = if sys_info.need_fullpath {
                Vec::new()
            } else {
                std::fs::read(&clean_rom).context("读取街机 ROM 失败")?
            };
            let game_info = RetroGameInfo {
                path: c_rom_path.as_ptr(),
                data: if rom_bytes.is_empty() {
                    std::ptr::null()
                } else {
                    rom_bytes.as_ptr() as *const c_void
                },
                size: rom_bytes.len(),
                meta: std::ptr::null(),
            };

            let loaded = unsafe { fn_load_game(&game_info) };
            let format_load_err = |detail: Option<&str>| {
                let extra = detail
                    .map(|d| format!("\n核心提示：{d}"))
                    .unwrap_or_default();
                anyhow!(
                    "FBNeo 无法载入街机 ROM（{}）。{extra}\n请确认：\n\
                    1) ROM 为标准 FBNeo / MAME zip 压缩包；\n\
                    2) Neo Geo 游戏同目录有 `neogeo.zip`，IGS PGM（三国战纪/西游释厄传）同目录有 `pgm.zip`；\n\
                    3) 子版 ROM 需同目录放置对应的母版 ROM；\n\
                    4) Windows 下若目录含中文且卷未启用 8.3 短路径，建议将街机 ROM 移至纯英文路径（如 D:/arcade/）重试。",
                    display_clean(&clean_rom)
                )
            };
            if !loaded || ctx.shutdown_requested {
                if loaded {
                    unsafe { fn_unload_game() };
                }
                unsafe { fn_deinit() };
                return Err(format_load_err(ctx.last_message.as_deref()));
            }

            let mut av = RetroSystemAvInfo::default();
            unsafe { fn_get_av_info(&mut av) };
            ctx.av_info = av;
            if av.geometry.base_width == 0 || av.geometry.base_height == 0 {
                unsafe {
                    fn_unload_game();
                    fn_deinit();
                }
                return Err(format_load_err(ctx.last_message.as_deref()));
            }
            ctx.frame_width = av.geometry.base_width;
            ctx.frame_height = av.geometry.base_height;
            ctx.frame_rgba
                .resize((ctx.frame_width as usize) * (ctx.frame_height as usize) * 4, 0);
            ctx.resampler.set_in_rate(av.timing.sample_rate);
            for port in 0..4u32 {
                unsafe { fn_set_port(port, RETRO_DEVICE_JOYPAD) };
            }
            // Probe 1 frame immediately: FBNeo defers some missing-ROM/BIOS shutdowns to first `retro_run`.
            ctx.audio_out.clear();
            unsafe { fn_run() };
            if ctx.shutdown_requested {
                unsafe {
                    fn_unload_game();
                    fn_deinit();
                }
                return Err(format_load_err(ctx.last_message.as_deref()));
            }
            name
        };

        Ok(Self {
            _lib: lib,
            fn_deinit,
            fn_reset,
            fn_run,
            fn_serialize_size,
            fn_serialize,
            fn_unserialize,
            fn_unload_game,
            fn_get_memory_data,
            fn_get_memory_size,
            ctx,
            game_loaded: true,
            core_name,
            _global_lease,
        })
    }

    pub fn core_name(&self) -> &str {
        &self.core_name
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.ctx.frame_width.max(1), self.ctx.frame_height.max(1))
    }

    pub fn base_frame_us(&self) -> f64 {
        let fps = self.ctx.av_info.timing.fps;
        if fps.is_finite() && (20.0..=120.0).contains(&fps) {
            1_000_000.0 / fps
        } else {
            16_666.67
        }
    }

    pub fn frame_rgba(&self) -> (u32, u32, &[u8]) {
        (self.ctx.frame_width, self.ctx.frame_height, &self.ctx.frame_rgba)
    }

    /// Step one arcade frame with 1P~4P controller bitmasks.
    pub fn step_frame(&mut self, masks: [u16; 4]) -> Result<(u32, u32, &[u8], &[f32])> {
        for (i, m) in masks.iter().enumerate() {
            self.ctx.pad_masks[i] = nes_mask_to_retropad_mask(*m);
        }
        self.ctx.audio_out.clear();
        self.ctx.frame_updated = false;
        {
            let _scope = CtxScope::enter(&mut self.ctx);
            unsafe { (self.fn_run)() };
        }
        if self.ctx.shutdown_requested {
            return Err(anyhow!("街机核心已请求退出"));
        }
        Ok((
            self.ctx.frame_width,
            self.ctx.frame_height,
            &self.ctx.frame_rgba,
            &self.ctx.audio_out,
        ))
    }

    pub fn reset(&mut self) {
        let _scope = CtxScope::enter(&mut self.ctx);
        unsafe { (self.fn_reset)() };
    }

    pub fn save_state(&mut self) -> Result<Vec<u8>> {
        let _scope = CtxScope::enter(&mut self.ctx);
        let size = unsafe { (self.fn_serialize_size)() };
        if size == 0 {
            bail!("当前街机游戏不支持即时存档");
        }
        let mut buf = vec![0u8; size];
        let ok = unsafe { (self.fn_serialize)(buf.as_mut_ptr() as *mut c_void, buf.len()) };
        if !ok {
            bail!("街机即时存档序列化失败");
        }
        Ok(buf)
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
        if data.is_empty() {
            bail!("街机即时存档为空");
        }
        {
            let _scope = CtxScope::enter(&mut self.ctx);
            let ok = unsafe { (self.fn_unserialize)(data.as_ptr() as *const c_void, data.len()) };
            if !ok {
                bail!("街机即时读档失败（存档版本可能与当前核心不匹配）");
            }
            // Run 1 muted frame to refresh framebuffer immediately after unserialize
            self.ctx.audio_out.clear();
            unsafe { (self.fn_run)() };
        }
        Ok((
            self.ctx.frame_width,
            self.ctx.frame_height,
            self.ctx.frame_rgba.clone(),
        ))
    }

    /// Strictly read-only access to the arcade core's 68000 / main System RAM
    /// (`RETRO_MEMORY_SYSTEM_RAM`) for auto-facing detection (zero memory writes).
    pub fn system_ram_readonly(&mut self) -> &[u8] {
        let _scope = CtxScope::enter(&mut self.ctx);
        let ptr = unsafe { (self.fn_get_memory_data)(RETRO_MEMORY_SYSTEM_RAM) };
        let len = unsafe { (self.fn_get_memory_size)(RETRO_MEMORY_SYSTEM_RAM) };
        if ptr.is_null() || len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(ptr as *const u8, len) }
        }
    }
}

impl Drop for LibretroCore {
    fn drop(&mut self) {
        let _scope = CtxScope::enter(&mut self.ctx);
        if self.game_loaded {
            unsafe { (self.fn_unload_game)() };
            self.game_loaded = false;
        }
        unsafe { (self.fn_deinit)() };
    }
}

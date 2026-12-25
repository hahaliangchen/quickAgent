//! OS notifications, native dialogs, UI preferences, studio context, and cross-platform path helpers.

use super::*;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(not(windows))]
use std::process::Command;
use std::{
    path::PathBuf,
    process::Stdio,
};

/// Persisted desktop UI preferences stored in `desktop_data_dir()/iced-prefs.json`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiPrefs {
    #[serde(default)]
    pub dark: bool,
    #[serde(default)]
    pub theme_choice: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default = "default_sidebar_w")]
    pub sidebar_width: f32,
    #[serde(default = "default_right_panel_w")]
    pub right_panel_width: f32,
    #[serde(default)]
    pub prefer_left_panel: bool,
    #[serde(default)]
    pub active_workspace: Option<String>,
    #[serde(default)]
    pub office_recent_local: Vec<String>,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default)]
    pub snow_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub update_source_url: Option<String>,
    #[serde(default)]
    pub skipped_update_version: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_sidebar_w() -> f32 {
    crate::theme::DEFAULT_SIDEBAR_WIDTH
}

fn default_right_panel_w() -> f32 {
    crate::theme::DEFAULT_RIGHT_PANEL_WIDTH
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            dark: false,
            theme_choice: "light".into(),
            sidebar_collapsed: false,
            sidebar_width: default_sidebar_w(),
            right_panel_width: default_right_panel_w(),
            prefer_left_panel: false,
            active_workspace: None,
            office_recent_local: Vec::new(),
            notifications_enabled: true,
            download_dir: None,
            snow_enabled: false,
            auto_check_updates: true,
            update_source_url: None,
            skipped_update_version: None,
        }
    }
}

/// Native Win32 COM `IFileOpenDialog` picker (modern Explorer UI, native UTF-16LE Unicode,
/// zero PowerShell subprocesses — avoids CP936 mojibake and AV/Huorong HIPS alerts).
#[cfg(windows)]
fn pick_windows_shell_dialog(title: &str, folders: bool, multiselect: bool) -> Vec<String> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_ALL, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FILEOPENDIALOGOPTIONS, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM,
                FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SIGDN_FILESYSPATH,
            },
        },
        core::PCWSTR,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    unsafe fn shell_item_path(item: &IShellItem) -> Option<String> {
        let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        if pwstr.is_null() {
            return None;
        }
        let decoded = unsafe { pwstr.to_string() }.ok();
        unsafe {
            CoTaskMemFree(Some(pwstr.0 as *const std::ffi::c_void));
        }
        decoded
            .map(|s| strip_verbatim_prefix(s.trim()))
            .filter(|s| !s.is_empty())
    }

    unsafe {
        let init_hr = CoInitializeEx(
            None,
            COINIT(COINIT_APARTMENTTHREADED.0 | COINIT_DISABLE_OLE1DDE.0),
        );
        // Declared before COM interfaces so interfaces drop before CoUninitialize runs.
        let _com_guard = ComGuard(init_hr.is_ok());

        let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(
            &FileOpenDialog,
            None::<&windows::core::IUnknown>,
            CLSCTX_ALL,
        )
        else {
            return Vec::new();
        };
        if let Ok(opts) = dialog.GetOptions() {
            let mut flags = opts.0 | FOS_FORCEFILESYSTEM.0;
            if folders {
                flags |= FOS_PICKFOLDERS.0;
            }
            if multiselect {
                flags |= FOS_ALLOWMULTISELECT.0;
            }
            let _ = dialog.SetOptions(FILEOPENDIALOGOPTIONS(flags));
        }
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let _ = dialog.SetTitle(PCWSTR::from_raw(title_w.as_ptr()));

        if dialog.Show(None).is_err() {
            return Vec::new();
        }

        let mut results = Vec::new();
        if multiselect {
            if let Ok(items) = dialog.GetResults()
                && let Ok(count) = items.GetCount()
            {
                for idx in 0..count {
                    if let Ok(item) = items.GetItemAt(idx)
                        && let Some(path) = shell_item_path(&item)
                    {
                        results.push(path);
                    }
                }
            }
        } else if let Ok(item) = dialog.GetResult()
            && let Some(path) = shell_item_path(&item)
        {
            results.push(path);
        }
        results
    }
}

static MAIN_WINDOW_HWND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Remember the native main-window handle (Win32 `HWND` on Windows) so desktop
/// notifications can flash the taskbar button when the window is in the background
/// and reuse the real QuickAgent application icon.
pub fn register_main_window_hwnd(raw_hwnd: u64) {
    if raw_hwnd != 0 {
        MAIN_WINDOW_HWND.store(raw_hwnd, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Encode UTF-8 text into a NUL-terminated fixed-size UTF-16 buffer without
/// splitting surrogate pairs (used by Win32 `NOTIFYICONDATAW` fields).
pub(crate) fn encode_utf16_fixed<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0u16; N];
    if N <= 1 {
        return out;
    }
    let max_units = N - 1;
    let mut pos = 0usize;
    let mut buf = [0u16; 2];
    for ch in text.chars() {
        let encoded = ch.encode_utf16(&mut buf);
        if pos + encoded.len() > max_units {
            break;
        }
        for &unit in encoded.iter() {
            out[pos] = unit;
            pos += 1;
        }
    }
    out
}

/// Cross-platform best-effort desktop notification + subtle sound cue (`useTaskNotifications` parity).
pub fn send_desktop_notification(title: &str, body: &str) {
    let title = title.to_owned();
    let body = body.to_owned();
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        {
            let script = format!(
                "display notification \"{}\" with title \"{}\" sound name \"Glass\"",
                body.replace('"', "'"),
                title.replace('"', "'")
            );
            let _ = Command::new("osascript").args(["-e", &script]).status();
        }
        #[cfg(target_os = "linux")]
        {
            let _ = Command::new("notify-send")
                .args(["-a", "QuickAgent", &title, &body])
                .status();
            let sound_ok = Command::new("canberra-gtk-play")
                .args(["-i", "message-new-instant"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !sound_ok {
                let _ = Command::new("paplay")
                    .arg("/usr/share/sounds/freedesktop/stereo/message-new-instant.oga")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        #[cfg(windows)]
        {
            send_windows_native_notification(&title, &body);
        }
    });
}

#[cfg(windows)]
fn send_windows_native_notification(title: &str, body: &str) {
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_USER, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
        NOTIFYICONDATAW_0, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, FLASHW_ALL, FLASHW_TIMERNOFG, FLASHWINFO, FlashWindowEx,
        GetForegroundWindow, HICON, HWND_MESSAGE, ICON_BIG, IDI_APPLICATION, LoadIconW,
        MB_ICONASTERISK, SendMessageW, WM_GETICON,
    };

    static WIN_NOTIFY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _guard = WIN_NOTIFY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let raw_main = MAIN_WINDOW_HWND.load(std::sync::atomic::Ordering::Relaxed);
    let main_hwnd: HWND = raw_main as usize as HWND;

    unsafe {
        // 1. Flash the taskbar button when QuickAgent is not the foreground window.
        if !main_hwnd.is_null() && GetForegroundWindow() != main_hwnd {
            let fwi = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd: main_hwnd,
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                uCount: 5,
                dwTimeout: 0,
            };
            let _ = FlashWindowEx(&fwi);
        }

        // 2. Show a native Win32 Shell_NotifyIconW (NIF_INFO) system notification banner.
        // Works reliably for portable/unzipped EXEs on Win10/11 without Start Menu AppID registration.
        let class_w = encode_utf16_fixed::<16>("STATIC");
        let name_w = encode_utf16_fixed::<32>("QuickAgentNotify");
        let msg_hwnd = CreateWindowExW(
            0,
            class_w.as_ptr(),
            name_w.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        let tray_hwnd = if !msg_hwnd.is_null() {
            msg_hwnd
        } else {
            main_hwnd
        };

        let custom_icon: HICON = if !main_hwnd.is_null() {
            SendMessageW(main_hwnd, WM_GETICON, ICON_BIG as usize, 0) as usize as HICON
        } else {
            std::ptr::null_mut()
        };
        let hicon: HICON = if !custom_icon.is_null() {
            custom_icon
        } else {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        };

        let mut shown = false;
        if !tray_hwnd.is_null() {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = tray_hwnd;
            nid.uID = 0x5141_0001;
            nid.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
            nid.hIcon = hicon;
            nid.szTip = encode_utf16_fixed::<128>("QuickAgent");
            nid.szInfoTitle = encode_utf16_fixed::<64>(title);
            nid.szInfo = encode_utf16_fixed::<256>(body);
            nid.Anonymous = NOTIFYICONDATAW_0 { uTimeout: 5000 };
            if !custom_icon.is_null() {
                nid.hBalloonIcon = custom_icon;
                nid.dwInfoFlags = NIIF_USER;
            } else {
                nid.dwInfoFlags = NIIF_INFO;
            }

            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                shown = true;
                std::thread::sleep(Duration::from_millis(5500));
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
        if !msg_hwnd.is_null() {
            let _ = DestroyWindow(msg_hwnd);
        }
        // Fallback sound cue if Shell_NotifyIconW was unavailable.
        if !shown {
            MessageBeep(MB_ICONASTERISK);
        }
    }
}

/// Cross-platform native file picker dialog for Composer attachments (Linux / macOS / Windows).
pub fn pick_local_files_dialog() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"set chosen to choose file with prompt "选择要附加的文件" with multiple selections allowed
set out to ""
repeat with f in chosen
    set out to out & POSIX path of f & linefeed
end repeat
return out"#;
        if let Ok(out) = Command::new("osascript").args(["-e", script]).output() {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
            }
        }
        return Vec::new();
    }
    #[cfg(target_os = "linux")]
    {
        // Primary: native in-process XDG Desktop Portal dialog via `rfd` (zero `zenity`/`kdialog` needed).
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            return rfd::FileDialog::new()
                .set_title("选择要附加的文件")
                .pick_files()
                .map(|paths| {
                    paths
                        .into_iter()
                        .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
        }
        // Fallback for minimal environments without XDG Desktop Portal / D-Bus session.
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--multiple",
                "--separator=\n",
                "--title=选择要附加的文件",
            ])
            .output()
        {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
            }
        }
        if let Ok(out) = Command::new("kdialog")
            .args(["--getopenfilename", ".", "--multiple", "--separate-output"])
            .output()
        {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
            }
        }
        return Vec::new();
    }
    #[cfg(windows)]
    {
        return pick_windows_shell_dialog("选择要附加的文件", false, true);
    }
    #[allow(unreachable_code)]
    Vec::new()
}

/// Cross-platform native single-file picker dialog with custom title and extension filter
/// (Linux / macOS / Windows).
pub fn pick_local_file_dialog_with_filter(
    title: &str,
    filter_label: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = (filter_label, extensions);
        let escaped = title.replace('"', "'");
        let script = format!(r#"POSIX path of (choose file with prompt "{escaped}")"#);
        if let Ok(out) = Command::new("osascript").args(["-e", &script]).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(strip_verbatim_prefix(&s)));
                }
            }
        }
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if !extensions.is_empty() {
                dialog = dialog
                    .add_filter(filter_label, extensions)
                    .add_filter("All Files", &["*"]);
            }
            return dialog
                .pick_file()
                .map(|p| PathBuf::from(strip_verbatim_prefix(&p.to_string_lossy())));
        }
        if let Ok(out) = Command::new("zenity")
            .args(["--file-selection", &format!("--title={title}")])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(strip_verbatim_prefix(&s)));
                }
            }
        }
        if let Ok(out) = Command::new("kdialog")
            .args(["--getopenfilename", ".", "--title", title])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(strip_verbatim_prefix(&s)));
                }
            }
        }
        return None;
    }
    #[cfg(windows)]
    {
        let _ = (filter_label, extensions);
        return pick_windows_shell_dialog(title, false, false)
            .into_iter()
            .next()
            .map(PathBuf::from);
    }
    #[allow(unreachable_code)]
    None
}

/// Cross-platform native folder picker dialog for Workspace creation (Linux / macOS / Windows).
pub fn pick_local_folder_dialog() -> Option<String> {
    pick_local_folder_dialog_with_title("选择项目文件夹")
}

/// Cross-platform native folder picker dialog with custom prompt/title (Linux / macOS / Windows).
pub fn pick_local_folder_dialog_with_title(title: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let escaped = title.replace('"', "'");
        let script = format!(r#"POSIX path of (choose folder with prompt "{escaped}")"#);
        if let Ok(out) = Command::new("osascript").args(["-e", &script]).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(strip_verbatim_prefix(&s));
                }
            }
        }
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        // Primary: native in-process XDG Desktop Portal dialog via `rfd` (zero `zenity`/`kdialog` needed).
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            return rfd::FileDialog::new()
                .set_title(title)
                .pick_folder()
                .map(|dir| strip_verbatim_prefix(&dir.to_string_lossy()))
                .filter(|s| !s.is_empty());
        }
        // Fallback for minimal environments without XDG Desktop Portal / D-Bus session.
        let title_arg = format!("--title={title}");
        if let Ok(out) = Command::new("zenity")
            .args(["--file-selection", "--directory", &title_arg])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(strip_verbatim_prefix(&s));
                }
            }
        }
        if let Ok(out) = Command::new("kdialog")
            .args(["--getexistingdirectory", ".", "--title", title])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(strip_verbatim_prefix(&s));
                }
            }
        }
        return None;
    }
    #[cfg(windows)]
    {
        return pick_windows_shell_dialog(title, true, false).into_iter().next();
    }
    #[allow(unreachable_code)]
    None
}

fn ui_prefs_path() -> PathBuf {
    desktop_data_dir().join("iced-prefs.json")
}

pub fn load_ui_prefs() -> UiPrefs {
    let path = ui_prefs_path();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<UiPrefs>(&s).ok())
        .map(|mut p| {
            p.sidebar_width = p.sidebar_width.clamp(200.0, 420.0);
            p.right_panel_width = p.right_panel_width.clamp(300.0, 960.0);
            p
        })
        .unwrap_or_default()
}

pub fn save_ui_prefs(prefs: &UiPrefs) {
    let path = ui_prefs_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = std::fs::write(path, json);
    }
}

/// Studio view context attached by WebView plugins / Office Studio / SSH / Daily Report.
/// Wire-compatible with `frontend/src/plugins/studioContextText.ts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioViewContext {
    pub plugin: String,
    pub id: String,
    pub badge: String,
    pub detail: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedStudioViewContext {
    pub label: String,
    pub text: String,
}

pub fn format_studio_view_context(ctx: &StudioViewContext) -> String {
    let raw_label = if ctx.detail.trim().is_empty() {
        ctx.badge.trim().to_owned()
    } else {
        format!("{} · {}", ctx.badge.trim(), ctx.detail.trim())
    };
    let label = raw_label.replace('"', "'");
    format!(
        "<studio-view-context label=\"{label}\">\n{}\n</studio-view-context>",
        ctx.text.trim()
    )
}

pub fn split_studio_view_context(raw: &str) -> (Option<ParsedStudioViewContext>, String) {
    let trimmed = raw.trim_start();
    if let Some(after_open) = trimmed.strip_prefix("<studio-view-context")
        && let Some(gt_idx) = after_open.find('>')
    {
        let attrs = &after_open[..gt_idx];
        let rest = &after_open[gt_idx + 1..];
        if let Some(close_idx) = rest.find("</studio-view-context>") {
            let label = attrs
                .split("label=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("工作台视图上下文")
                .to_owned();
            let ctx_text = rest[..close_idx].trim().to_owned();
            let after_close = &rest[close_idx + "</studio-view-context>".len()..];
            let body = after_close.trim().to_owned();
            return (
                Some(ParsedStudioViewContext {
                    label,
                    text: ctx_text,
                }),
                body,
            );
        }
    }
    // Legacy bracket headers persisted before `<studio-view-context>` unified serialization:
    // `[当前视图上下文：<label>]\n<ctx>\n\n<user>`
    // `[外部原生工作台上下文 · <label>]\n<ctx>\n\n<user>`
    // `[当前工作台视图上下文 — <label>]\n<ctx>\n\n<user>`
    for prefix in [
        "[当前视图上下文：",
        "[当前视图上下文:",
        "[外部原生工作台上下文 · ",
        "[外部原生工作台上下文·",
        "[当前工作台视图上下文 — ",
        "[当前工作台视图上下文—",
    ] {
        if let Some(after_prefix) = trimmed.strip_prefix(prefix)
            && let Some(end_bracket) = after_prefix.find(']')
        {
            let label = after_prefix[..end_bracket].trim();
            let after_header = &after_prefix[end_bracket + 1..];
            let Some(rest) = after_header
                .strip_prefix("\r\n")
                .or_else(|| after_header.strip_prefix('\n'))
            else {
                continue;
            };
            let normalized_label = if label.is_empty() {
                "工作台视图上下文".to_owned()
            } else {
                label.to_owned()
            };
            let split_sep = rest
                .find("\r\n\r\n")
                .map(|i| (i, 4usize))
                .or_else(|| rest.find("\n\n").map(|i| (i, 2usize)));
            let (ctx_text, body) = match split_sep {
                Some((sep_idx, sep_len)) => (
                    rest[..sep_idx].trim().to_owned(),
                    rest[sep_idx + sep_len..].trim().to_owned(),
                ),
                None => (rest.trim().to_owned(), String::new()),
            };
            return (
                Some(ParsedStudioViewContext {
                    label: normalized_label,
                    text: ctx_text,
                }),
                body,
            );
        }
    }
    (None, raw.to_owned())
}

/// Strip leading studio view context metadata (both `<studio-view-context>` and legacy bracket
/// formats) so session titles, search rows, and turn headers display only the user's actual text.
pub fn strip_studio_view_context(raw: &str) -> String {
    let (ctx, body) = split_studio_view_context(raw);
    if !body.trim().is_empty() {
        return body;
    }
    if let Some(parsed) = ctx {
        if !parsed.label.trim().is_empty() {
            return parsed.label;
        }
        return parsed.text;
    }
    raw.trim().to_owned()
}

/// Strip Windows verbatim prefix (`\\?\UNC\`, `//?/UNC/`, `\\?\`, or `//?/`).
pub fn strip_verbatim_prefix(path: &str) -> String {
    quickagent_bridge::platform::strip_verbatim_prefix_str(path)
}

pub fn same_workspace_path(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && normalize_workspace_key(a) == normalize_workspace_key(b)
}

/// Normalize workspace paths for cross-platform equality comparison:
/// strips `\\?\`, converts `\` -> `/`, trims trailing `/` (except root `/` or `c:/`),
/// and lowercases Windows drive letters (and Windows paths on Windows).
pub fn normalize_workspace_key(path: &str) -> String {
    let path = path.trim();
    let stripped = if path.starts_with("file:///") || path.starts_with("FILE:///") {
        parse_clipboard_file_uri_list(path).into_iter().next().unwrap_or_default()
    } else {
        strip_verbatim_prefix(path)
    };
    let mut norm = stripped.replace('\\', "/");
    while norm.len() > 1 && norm.ends_with('/') {
        let bytes = norm.as_bytes();
        if norm.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            break;
        }
        norm.pop();
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        // Normalize Windows drive letter case on all platforms; full case-insensitivity on Windows.
        if cfg!(windows) {
            return norm.to_ascii_lowercase();
        }
        let drive = (bytes[0] as char).to_ascii_lowercase();
        return format!("{drive}{}", &norm[1..]);
    }
    norm
}

/// Parse a blueprint/code anchor (`path:line`, `path:line-end`, `C:\dir\file.rs:42`)
/// into its file path without truncating Windows drive letters.
pub fn parse_anchor_path(anchor: &str) -> &str {
    let trimmed = anchor.trim();
    if let Some((head, tail)) = trimmed.rsplit_once(':') {
        let looks_like_line = !tail.is_empty()
            && tail
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'-' || b == b'L' || b == b'l');
        let head_is_drive = head.len() == 1 && head.as_bytes()[0].is_ascii_alphabetic();
        if looks_like_line && !head_is_drive && !head.is_empty() {
            return head;
        }
    }
    trimmed
}

/// Parse an anchor like `src/app.rs:10-25` or `C:\proj\main.rs:42` into `(file_path, line_start, line_end)`.
pub fn parse_anchor_spec(anchor: &str) -> (String, usize, usize) {
    let trimmed = anchor.trim();
    let path = parse_anchor_path(trimmed);
    let mut start = 1usize;
    let mut end = 24usize;
    if path.len() < trimmed.len()
        && let Some(tail) = trimmed.strip_prefix(path).and_then(|s| s.strip_prefix(':'))
    {
        let clean = tail.trim_start_matches(['L', 'l']);
        if let Some((a, b)) = clean.split_once('-') {
            let a_num = a.trim_start_matches(['L', 'l']).parse::<usize>().ok();
            let b_num = b.trim_start_matches(['L', 'l']).parse::<usize>().ok();
            if let Some(s) = a_num.filter(|&v| v > 0) {
                start = s;
                end = b_num.unwrap_or(s).max(s);
            }
        } else if let Ok(s) = clean.parse::<usize>()
            && s > 0
        {
            start = s;
            end = s + 12;
        }
    }
    (path.replace('\\', "/"), start, end)
}

pub fn compute_doc_version(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("v1:{}:{hash:016x}", bytes.len())
}

pub fn resolve_workspace_file_within_root(workspace_root: &str, rel_path: &str) -> Result<PathBuf> {
    let root_clean = strip_verbatim_prefix(workspace_root);
    let root_canon = std::fs::canonicalize(&root_clean)
        .map(|p| PathBuf::from(strip_verbatim_prefix(&p.to_string_lossy())))
        .with_context(|| format!("工作区目录不存在：{root_clean}"))?;
    let rel_clean = strip_verbatim_prefix(rel_path);
    let candidate = if std::path::Path::new(&rel_clean).is_absolute() {
        PathBuf::from(&rel_clean)
    } else {
        root_canon.join(&rel_clean)
    };
    let target_canon = if candidate.exists() {
        std::fs::canonicalize(&candidate)
            .map(|p| PathBuf::from(strip_verbatim_prefix(&p.to_string_lossy())))?
    } else {
        let parent = candidate.parent().context("无效的目标文件路径")?;
        let file_name = candidate.file_name().context("无效的目标文件名")?;
        let parent_canon = std::fs::canonicalize(parent)
            .map(|p| PathBuf::from(strip_verbatim_prefix(&p.to_string_lossy())))?;
        parent_canon.join(file_name)
    };
    let root_key = normalize_workspace_key(&root_canon.to_string_lossy());
    let target_key = normalize_workspace_key(&target_canon.to_string_lossy());
    let in_bounds = target_key == root_key
        || target_key
            .strip_prefix(&root_key)
            .is_some_and(|rest| rest.starts_with('/'));
    if !in_bounds {
        bail!("安全限制：目标文件不在当前工作区目录内");
    }
    Ok(target_canon)
}

/// Exact React `reasoningEffort.ts` helper: selectable thinking levels declared by a model (excluding `none`).
pub fn available_efforts(supported: &[String]) -> Vec<String> {
    supported
        .iter()
        .filter(|lvl| !lvl.is_empty() && !lvl.eq_ignore_ascii_case("none"))
        .cloned()
        .collect()
}

/// Exact React `reasoningEffort.ts` helper: resolve valid effort for a model's declared capabilities.
pub fn resolve_effort(
    value: Option<&str>,
    supported: &[String],
    preferred: Option<&str>,
) -> String {
    let available = available_efforts(supported);
    if available.is_empty() {
        return String::new();
    }
    if let Some(v) = value
        && !v.is_empty()
        && available.iter().any(|l| l == v)
    {
        return v.to_owned();
    }
    if let Some(pref) = preferred
        && !pref.is_empty()
        && available.iter().any(|l| l == pref)
    {
        return pref.to_owned();
    }
    if available.iter().any(|l| l == "medium") {
        "medium".into()
    } else if available.iter().any(|l| l == "high") {
        "high".into()
    } else {
        available.first().cloned().unwrap_or_default()
    }
}

pub fn effort_word_zh(effort: &str) -> &str {
    match effort {
        "" => "默认",
        "none" => "关闭",
        "minimal" => "极简",
        "low" => "轻量",
        "medium" => "中等",
        "high" => "深度",
        "xhigh" => "超深度",
        "max" => "最大",
        other => other,
    }
}

pub fn effort_short_label(effort: &str) -> &str {
    match effort {
        "" => "",
        "none" => "Off",
        "minimal" => "Min",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "XHigh",
        "max" => "Max",
        other => other,
    }
}

pub fn parse_settings_summary(raw: &Value) -> SettingsSummary {
    let orchestrator_provider = raw["orchestrator_provider"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let orchestrator_model = raw["orchestrator_model"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let reasoning_effort = raw["reasoning_effort"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let fast_mode = raw["fast_mode"].as_bool().unwrap_or(false);
    let mut models = Vec::new();
    if let Some(providers) = raw["providers"].as_array() {
        for p in providers {
            let pid = p["id"].as_str().unwrap_or("").to_owned();
            let pname = p["display_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| p["name"].as_str().filter(|s| !s.is_empty()))
                .unwrap_or(&pid)
                .to_owned();
            let caps_map = p.get("model_capabilities").and_then(|v| v.as_object());
            if let Some(arr) = p["models"].as_array() {
                for m in arr {
                    let mid = m
                        .as_str()
                        .or_else(|| m["id"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    if !mid.is_empty() {
                        let cap = caps_map
                            .and_then(|map| map.get(&mid))
                            .or_else(|| m.get("capabilities"));
                        let reasoning_efforts: Vec<String> = cap
                            .and_then(|c| c.get("reasoning_efforts"))
                            .and_then(|v| v.as_array())
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|x| x.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let default_effort = cap
                            .and_then(|c| c.get("default_effort"))
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        let model_fast_mode = cap
                            .and_then(|c| c.get("fast_mode"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        models.push(ModelOption {
                            provider_id: pid.clone(),
                            provider_name: pname.clone(),
                            model_id: mid,
                            reasoning_efforts,
                            default_effort,
                            fast_mode: model_fast_mode,
                        });
                    }
                }
            }
        }
    }
    if let Some(bp) = raw.get("bundled_provider").and_then(|v| v.as_object()) {
        let pid = bp
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        let mid = bp
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        if !pid.is_empty()
            && !mid.is_empty()
            && !models
                .iter()
                .any(|m| m.provider_id == pid && m.model_id == mid)
        {
            let pname = bp
                .get("display_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&pid)
                .to_owned();
            let reasoning_efforts: Vec<String> = bp
                .get("reasoning_efforts")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let default_effort = bp
                .get("default_effort")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let fast_mode = bp
                .get("fast_mode")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            models.insert(
                0,
                ModelOption {
                    provider_id: pid,
                    provider_name: pname,
                    model_id: mid,
                    reasoning_efforts,
                    default_effort,
                    fast_mode,
                },
            );
        }
    }
    SettingsSummary {
        orchestrator_provider,
        orchestrator_model,
        reasoning_effort,
        fast_mode,
        models,
    }
}

/// Cross-platform OS file launcher (never flashes a console window on Windows).
fn project_directory(raw: &str) -> Result<PathBuf> {
    let clean = if raw.starts_with("file://") || raw.starts_with("FILE://") {
        let paths = parse_clipboard_file_uri_list(raw);
        anyhow::ensure!(paths.len() == 1, "项目路径无效");
        paths[0].clone()
    } else {
        strip_verbatim_prefix(raw)
    };
    Ok(PathBuf::from(clean))
}

#[cfg(any(windows, test))]
fn explorer_directory(raw: &str) -> String {
    strip_verbatim_prefix(raw).replace('/', "\\")
}

/// Reveal only; never hand an installer or an executable to its default application.
/// Run on a worker because the desktop file manager may need to start up.
pub fn reveal_workspace_entry(workspace: &str, raw_path: &str) -> Result<()> {
    let path = resolve_workspace_file_within_root(workspace, &raw_path.replace('\\', "/"))?;
    if path.is_dir() {
        return open_path_in_os(&path);
    }
    let parent = path.parent().filter(|dir| dir.is_dir()).context("文件所在目录不存在")?;
    if path.is_file() && select_in_file_manager(&path).is_ok() {
        return Ok(());
    }
    open_path_in_os(parent)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn select_in_file_manager(path: &std::path::Path) -> Result<()> {
    let uri = reqwest::Url::from_file_path(path).map_err(|_| anyhow::anyhow!("无效的文件路径"))?;
    // dbus-send separates array items with commas, even inside file URIs.
    let item = format!("array:string:{}", uri.as_str().replace(',', "%2C"));
    let status = Command::new("dbus-send")
        .args([
            "--session", "--print-reply", "--reply-timeout=2000",
            "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems", &item, "string:",
        ])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status()?;
    anyhow::ensure!(status.success(), "系统文件管理器不支持定位");
    Ok(())
}

pub fn reveal_project(raw: &str) -> Result<()> {
    let path = project_directory(raw)?;
    anyhow::ensure!(path.is_absolute() && path.is_dir(), "项目目录不存在或无法访问");
    #[cfg(any(windows, target_os = "macos"))]
    {
        if path.parent().is_none() {
            return open_path_in_os(&path);
        }
        return select_in_file_manager(&path);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    open_path_in_os(&path)
}

#[cfg(any(windows, target_os = "macos"))]
fn select_in_file_manager(path: &std::path::Path) -> Result<()> {
    #[cfg(windows)]
    let mut cmd = quickagent_bridge::platform::bg_command("explorer.exe");
    #[cfg(windows)]
    cmd.arg("/select,").arg(explorer_directory(&path.to_string_lossy()));
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/open");
    #[cfg(target_os = "macos")]
    cmd.arg("-R").arg(path);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

#[test]
fn reveal_project_paths() {
    for raw in [r"\\?\C:\项目 A", "C:/项目 A", "file:///C:/项目%20A"] {
        let path = project_directory(raw).unwrap();
        assert_eq!(explorer_directory(&path.to_string_lossy()), r"C:\项目 A");
    }
    assert_eq!(explorer_directory("c:/work/demo"), r"c:\work\demo");
    assert!(reveal_project("relative").is_err());
}

pub fn open_path_in_os(path: &std::path::Path) -> Result<()> {
    let clean = strip_verbatim_prefix(&path.to_string_lossy());
    #[cfg(windows)]
    {
        let win_path = clean.replace('/', "\\");
        let mut cmd = quickagent_bridge::platform::bg_command("explorer");
        cmd.arg(win_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&clean)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&clean)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(());
    }
}

/// Sanitize a user-pasted filesystem path across Windows / macOS / Linux:
/// - Strips hidden Unicode bidi/BOM control characters (e.g. `\u{202a}` inserted by Windows File Properties)
/// - Strips surrounding whitespace and matching quotes (`"C:\..."` from Windows "Copy as path")
/// - Decodes `file:///...` URIs (including `%20` and Windows `/C:/...`)
/// - Strips Windows `\\?\` verbatim prefixes
pub fn sanitize_user_input_path(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{feff}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
            )
        })
        .collect();
    let mut s = filtered.trim().to_string();
    loop {
        if s.len() >= 2
            && ((s.starts_with('"') && s.ends_with('"'))
                || (s.starts_with('\'') && s.ends_with('\'')))
        {
            s = s[1..s.len() - 1].trim().to_string();
        } else {
            break;
        }
    }
    if let Some(rest) = s
        .strip_prefix("file:///")
        .or_else(|| s.strip_prefix("FILE:///"))
    {
        let decoded = urlencoding::decode(rest)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| rest.to_string());
        let bytes = decoded.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            s = decoded;
        } else {
            s = format!("/{decoded}");
        }
    }
    strip_verbatim_prefix(s.trim())
}

/// Strip noisy HTTP status prefixes (`400 Bad Request::...`) so user-facing error banners stay readable.
pub fn clean_http_error_message(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((prefix, rest)) = trimmed.split_once("::") {
        let p = prefix.trim();
        if p.len() >= 3 && p.as_bytes()[0..3].iter().all(|b| b.is_ascii_digit()) {
            let clean = rest.trim();
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
    }
    trimmed.to_string()
}

#[test]
fn sanitize_user_input_path_handles_windows_quotes_bidi_and_uri() {
    assert_eq!(
        sanitize_user_input_path("\u{202a}\"C:\\Users\\anql\\Desktop\\1213062208\"\u{202c}"),
        r"C:\Users\anql\Desktop\1213062208"
    );
    assert_eq!(
        sanitize_user_input_path(r"\\?\C:\Users\anql\Desktop\case"),
        r"C:\Users\anql\Desktop\case"
    );
    assert_eq!(
        sanitize_user_input_path("file:///C:/Users/anql/Desktop/my%20case"),
        "C:/Users/anql/Desktop/my case"
    );
    assert_eq!(
        sanitize_user_input_path("  '/home/user/study.dcm'  "),
        "/home/user/study.dcm"
    );
    assert_eq!(
        clean_http_error_message("400 Bad Request::路径不存在：C:/foo"),
        "路径不存在：C:/foo"
    );
}

/// Minimal O(N) contiguous line-range diff patch helper.
#[allow(dead_code)]
#[derive(Serialize)]
pub struct LineEdit {
    pub start_line: usize,
    pub end_line: usize,
    pub lines: Vec<String>,
}

#[allow(dead_code)]
pub fn compute_line_edits(base: &str, next: &str) -> Vec<LineEdit> {
    let base_lf = base.replace("\r\n", "\n");
    let next_lf = next.replace("\r\n", "\n");
    if base_lf == next_lf {
        return Vec::new();
    }
    let old_lines: Vec<&str> = base_lf.split('\n').collect();
    let new_lines: Vec<&str> = next_lf.split('\n').collect();
    let min_len = old_lines.len().min(new_lines.len());
    let mut prefix = 0usize;
    while prefix < min_len && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < min_len - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    vec![LineEdit {
        start_line: prefix,
        end_line: old_lines.len() - suffix,
        lines: new_lines[prefix..new_lines.len() - suffix]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
    }]
}

#[cfg(test)]
mod notification_tests {
    use super::*;

    #[test]
    fn encode_utf16_fixed_preserves_chinese_and_never_splits_surrogate_pairs() {
        let buf = encode_utf16_fixed::<6>("任务🎉完成");
        // 2 BMP chars + 2 UTF-16 units for 🎉 = 4 units; 5th unit fits '完'; last slot is NUL.
        assert_eq!(buf[5], 0);
        let decoded = String::from_utf16(&buf[..5]).unwrap();
        assert_eq!(decoded, "任务🎉完");

        // Tighter buffer where 🎉 (2 UTF-16 units) cannot fit without splitting surrogate pair:
        let tight = encode_utf16_fixed::<4>("任务🎉");
        assert_eq!(tight[2], 0);
        assert_eq!(tight[3], 0);
        assert_eq!(String::from_utf16(&tight[..2]).unwrap(), "任务");
    }
}

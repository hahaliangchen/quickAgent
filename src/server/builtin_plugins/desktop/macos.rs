//! Native macOS backend using built-in macOS frameworks & CLI tools
//! (`osascript` JXA + CoreGraphics CGEvent, `screencapture`, `pbpaste`/`pbcopy`, `open`).
use super::*;
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const MAX_IMAGE: usize = visual_artifacts::MAX_ORIGINAL_BYTES;
const MAX_TEXT: usize = 64 * 1024;
const MAX_LIST: usize = 512 * 1024;

#[derive(Default)]
pub(super) struct MacOS;

fn trim(value: &str, limit: usize) -> String {
    value[..value.floor_char_boundary(limit)].to_owned()
}

fn parse_mac_id(id: &str) -> Option<(u32, u32)> {
    let rest = id.strip_prefix("mac-")?;
    let (p, i) = rest.split_once('-')?;
    let pid = p.parse::<u32>().ok().filter(|&n| n > 0)?;
    let idx = i.parse::<u32>().ok()?;
    Some((pid, idx))
}

async fn run_cmd(
    tool: &'static str,
    args: &[&str],
    envs: &[(&str, String)],
    stdin_data: Option<&str>,
    max_out: usize,
    timeout: Duration,
) -> Result<Vec<u8>> {
    let mut cmd = Command::new(tool);
    cmd.args(args)
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| {
        fault(
            "DESKTOP_BACKEND_FAILED",
            format!("could not launch {tool}: {e}"),
        )
    })?;
    if let Some(data) = stdin_data {
        let mut stdin = child.stdin.take().context("helper stdin is unavailable")?;
        stdin.write_all(data.as_bytes()).await?;
    }
    let stdout = child.stdout.take().context("helper stdout is unavailable")?;
    let stderr = child.stderr.take().context("helper stderr is unavailable")?;
    tokio::time::timeout(timeout, async {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut out_reader = stdout.take(max_out as u64 + 1);
        let mut err_reader = stderr.take(4096);
        let (r1, r2) = tokio::join!(
            out_reader.read_to_end(&mut out),
            err_reader.read_to_end(&mut err),
        );
        r1?;
        r2?;
        if out.len() > max_out {
            return Err(fault(
                "DESKTOP_OUTPUT_LIMIT",
                format!("{tool} exceeded output budget"),
            ));
        }
        let status = child.wait().await?;
        if !status.success() {
            let msg = String::from_utf8_lossy(&err).trim().to_owned();
            return Err(fault(
                "DESKTOP_BACKEND_FAILED",
                if msg.is_empty() {
                    format!("{tool} exited with {status} (check macOS Accessibility / Screen Recording permissions)")
                } else {
                    format!("{tool} failed: {}", trim(&msg, 240))
                },
            ));
        }
        Ok(out)
    })
    .await
    .map_err(|_| fault("DESKTOP_TIMEOUT", format!("{tool} did not finish in time")))?
}

const LIST_WINDOWS_JXA: &str = r#"
ObjC.import('CoreGraphics');
ObjC.import('AppKit');
var frontApp = $.NSWorkspace.sharedWorkspace.frontmostApplication;
var frontPid = frontApp ? Number(frontApp.processIdentifier) : -1;
var list = ObjC.deepUnwrap($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly | $.kCGWindowListExcludeDesktopElements, 0)) || [];
var counts = {};
var out = [];
for (var i = 0; i < list.length && out.length < 200; i++) {
  var w = list[i];
  if (Number(w.kCGWindowLayer || 0) !== 0) continue;
  var b = w.kCGWindowBounds || {};
  var width = Math.round(Number(b.Width || 0));
  var height = Math.round(Number(b.Height || 0));
  if (width < 40 || height < 30) continue;
  var pid = Number(w.kCGWindowOwnerPID || 0);
  if (pid <= 0) continue;
  var idx = counts[pid] || 0;
  counts[pid] = idx + 1;
  var owner = String(w.kCGWindowOwnerName || '');
  var title = String(w.kCGWindowName || owner);
  out.push({
    window_id: 'mac-' + pid + '-' + idx,
    cg_window_id: Number(w.kCGWindowNumber || 0),
    title: title.slice(0, 240),
    app_class: owner.slice(0, 240),
    x: Math.round(Number(b.X || 0)),
    y: Math.round(Number(b.Y || 0)),
    width: width,
    height: height,
    active: pid === frontPid && idx === 0,
    visible: true,
    pid: pid
  });
}
JSON.stringify(out);
"#;

const FOCUS_JXA: &str = r#"
ObjC.import('AppKit');
var pid = Number($.NSProcessInfo.processInfo.environment.objectForKey('QA_MAC_PID').js);
var app = $.NSRunningApplication.runningApplicationWithProcessIdentifier(pid);
if (!app) { throw new Error('process not found'); }
app.unhide;
app.activateWithOptions($.NSApplicationActivateIgnoringOtherApps);
'ok';
"#;

const CURSOR_JXA: &str = r#"
ObjC.import('CoreGraphics');
var ev = $.CGEventCreate(null);
var pt = $.CGEventGetLocation(ev);
JSON.stringify({ x: Math.round(pt.x), y: Math.round(pt.y) });
"#;

const MOUSE_JXA: &str = r#"
ObjC.import('CoreGraphics');
var env = $.NSProcessInfo.processInfo.environment;
var op = env.objectForKey('QA_MAC_OP').js;
var x = Number(env.objectForKey('QA_MAC_X').js);
var y = Number(env.objectForKey('QA_MAC_Y').js);
var toX = Number(env.objectForKey('QA_MAC_TOX').js || 0);
var toY = Number(env.objectForKey('QA_MAC_TOY').js || 0);
var delta = Number(env.objectForKey('QA_MAC_DELTA').js || 0);
function postMouse(type, px, py, btn) {
  var pt = $.CGPointMake(px, py);
  var ev = $.CGEventCreateMouseEvent(null, type, pt, btn);
  $.CGEventPost($.kCGHIDEventTap, ev);
}
if (op === 'move') {
  postMouse($.kCGEventMouseMoved, x, y, $.kCGMouseButtonLeft);
} else if (op === 'left_click') {
  postMouse($.kCGEventMouseMoved, x, y, $.kCGMouseButtonLeft);
  postMouse($.kCGEventLeftMouseDown, x, y, $.kCGMouseButtonLeft);
  postMouse($.kCGEventLeftMouseUp, x, y, $.kCGMouseButtonLeft);
} else if (op === 'right_click') {
  postMouse($.kCGEventMouseMoved, x, y, $.kCGMouseButtonRight);
  postMouse($.kCGEventRightMouseDown, x, y, $.kCGMouseButtonRight);
  postMouse($.kCGEventRightMouseUp, x, y, $.kCGMouseButtonRight);
} else if (op === 'double_click') {
  postMouse($.kCGEventMouseMoved, x, y, $.kCGMouseButtonLeft);
  for (var n = 1; n <= 2; n++) {
    var pt = $.CGPointMake(x, y);
    var down = $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseDown, pt, $.kCGMouseButtonLeft);
    $.CGEventSetIntegerValueField(down, $.kCGMouseEventClickState, n);
    $.CGEventPost($.kCGHIDEventTap, down);
    var up = $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseUp, pt, $.kCGMouseButtonLeft);
    $.CGEventSetIntegerValueField(up, $.kCGMouseEventClickState, n);
    $.CGEventPost($.kCGHIDEventTap, up);
    delay(0.03);
  }
} else if (op === 'scroll') {
  postMouse($.kCGEventMouseMoved, x, y, $.kCGMouseButtonLeft);
  var lines = Math.round(-delta / 40);
  if (lines === 0) lines = delta > 0 ? -3 : 3;
  var ev = $.CGEventCreateScrollWheelEvent(null, $.kCGScrollEventUnitLine, 1, lines);
  $.CGEventPost($.kCGHIDEventTap, ev);
} else if (op === 'drag') {
  postMouse($.kCGEventMouseMoved, x, y, $.kCGMouseButtonLeft);
  postMouse($.kCGEventLeftMouseDown, x, y, $.kCGMouseButtonLeft);
  delay(0.03);
  for (var i = 1; i <= 4; i++) {
    var ix = x + (toX - x) * (i / 4);
    var iy = y + (toY - y) * (i / 4);
    postMouse($.kCGEventLeftMouseDragged, ix, iy, $.kCGMouseButtonLeft);
    delay(0.015);
  }
  postMouse($.kCGEventLeftMouseUp, toX, toY, $.kCGMouseButtonLeft);
}
'ok';
"#;

const KEYBOARD_JXA: &str = r#"
ObjC.import('CoreGraphics');
var env = $.NSProcessInfo.processInfo.environment;
var mode = env.objectForKey('QA_MAC_KEY_MODE').js;
if (mode === 'text') {
  var text = env.objectForKey('QA_MAC_TEXT').js;
  for (var i = 0; i < text.length; i++) {
    var ch = text.charCodeAt(i);
    var down = $.CGEventCreateKeyboardEvent(null, 0, true);
    $.CGEventKeyboardSetUnicodeString(down, 1, Ref().set ? null : [ch]);
    $.CGEventPost($.kCGHIDEventTap, down);
    var up = $.CGEventCreateKeyboardEvent(null, 0, false);
    $.CGEventPost($.kCGHIDEventTap, up);
  }
} else {
  var keycode = Number(env.objectForKey('QA_MAC_KEYCODE').js);
  var flags = Number(env.objectForKey('QA_MAC_FLAGS').js || 0);
  var down = $.CGEventCreateKeyboardEvent(null, keycode, true);
  if (flags) $.CGEventSetFlags(down, flags);
  $.CGEventPost($.kCGHIDEventTap, down);
  var up = $.CGEventCreateKeyboardEvent(null, keycode, false);
  if (flags) $.CGEventSetFlags(up, flags);
  $.CGEventPost($.kCGHIDEventTap, up);
}
'ok';
"#;

fn map_mac_keycode(key: &str) -> Option<u16> {
    Some(match key {
        "a" => 0, "s" => 1, "d" => 2, "f" => 3, "h" => 4, "g" => 5, "z" => 6, "x" => 7,
        "c" => 8, "v" => 9, "b" => 11, "q" => 12, "w" => 13, "e" => 14, "r" => 15, "y" => 16,
        "t" => 17, "1" => 18, "2" => 19, "3" => 20, "4" => 21, "6" => 22, "5" => 23,
        "equal" => 24, "9" => 25, "7" => 26, "minus" => 27, "8" => 28, "0" => 29,
        "bracketright" => 30, "o" => 31, "u" => 32, "bracketleft" => 33, "i" => 34, "p" => 35,
        "Return" => 36, "l" => 37, "j" => 38, "k" => 40, "comma" => 43, "slash" => 44,
        "n" => 45, "m" => 46, "period" => 47, "Tab" => 48, "space" => 49, "BackSpace" => 51,
        "Escape" => 53, "F5" => 96, "F6" => 97, "F7" => 98, "F3" => 99, "F8" => 100,
        "F9" => 101, "F11" => 103, "F10" => 109, "F12" => 111, "Home" => 115, "Page_Up" => 116,
        "Delete" => 117, "F4" => 118, "End" => 119, "F2" => 120, "Page_Down" => 121,
        "F1" => 122, "Left" => 123, "Right" => 124, "Down" => 125, "Up" => 126,
        _ => return None,
    })
}

fn map_macos_app(app: &str) -> Option<&'static str> {
    Some(match app {
        "calc" | "org.gnome.Calculator.desktop" | "org.kde.kcalc.desktop" => "Calculator",
        "notepad" | "org.gnome.TextEditor.desktop" | "org.kde.kate.desktop" => "TextEdit",
        "chrome" | "chromium.desktop" => "Google Chrome",
        "firefox" | "firefox.desktop" => "Firefox",
        "safari" => "Safari",
        "msedge" => "Microsoft Edge",
        "explorer" | "finder" => "Finder",
        "wt" | "terminal" => "Terminal",
        "code" | "code.desktop" => "Visual Studio Code",
        "wechat" | "weixin" | "wechat.desktop" | "com.tencent.wechat.desktop" => "WeChat",
        "wps" | "wps-office-wps.desktop" => "wpsoffice",
        "obsidian" | "obsidian.desktop" => "Obsidian",
        "slack" => "Slack",
        "feishu" => "Lark",
        "dingtalk" => "DingTalk",
        "cloudmusic" | "netease-cloud-music.desktop" => "NeteaseMusic",
        "qqmusic" => "QQMusic",
        _ => return None,
    })
}

impl DesktopBackend for MacOS {
    async fn windows(&self) -> Result<Vec<Window>> {
        let out = run_cmd(
            "osascript",
            &["-l", "JavaScript", "-e", LIST_WINDOWS_JXA],
            &[],
            None,
            MAX_LIST,
            Duration::from_secs(4),
        )
        .await?;
        let rows: Vec<Value> = serde_json::from_slice(&out)
            .map_err(|e| fault("DESKTOP_BACKEND_FAILED", format!("invalid macOS window JSON: {e}")))?;
        let mut windows = Vec::with_capacity(rows.len());
        for r in rows {
            let pid = r["pid"].as_u64().and_then(|v| u32::try_from(v).ok());
            windows.push(Window {
                window_id: r["window_id"].as_str().unwrap_or("").to_owned(),
                title: r["title"].as_str().unwrap_or("").to_owned(),
                app_class: r["app_class"].as_str().unwrap_or("").to_owned(),
                x: r["x"].as_i64().unwrap_or(0) as i32,
                y: r["y"].as_i64().unwrap_or(0) as i32,
                width: r["width"].as_u64().unwrap_or(0) as u32,
                height: r["height"].as_u64().unwrap_or(0) as u32,
                active: r["active"].as_bool().unwrap_or(false),
                visible: r["visible"].as_bool().unwrap_or(true),
                pid,
            });
        }
        Ok(windows)
    }

    async fn screenshot(&self, window: Option<&Window>) -> Result<Vec<u8>> {
        let temp = tempfile::Builder::new().prefix("quickagent-mac-").tempdir()?;
        let path = temp.path().join("capture.png");
        let path_str = path.to_str().context("temp path not UTF-8")?;
        let region_arg;
        let args: Vec<&str> = if let Some(w) = window {
            region_arg = format!("{},{},{},{}", w.x, w.y, w.width, w.height);
            vec!["-x", "-t", "png", "-R", &region_arg, path_str]
        } else {
            vec!["-x", "-t", "png", path_str]
        };
        run_cmd("screencapture", &args, &[], None, 4096, Duration::from_secs(10)).await?;
        let bytes = tokio::fs::read(&path).await?;
        if bytes.len() > MAX_IMAGE {
            return Err(fault("DESKTOP_OUTPUT_LIMIT", "screenshot exceeded budget"));
        }
        // Normalize Retina 2x captures back to logical window dimensions so ruler coords match CGEvent 1:1.
        if let Some(w) = window {
            let target_w = w.width;
            let target_h = w.height;
            return tokio::task::spawn_blocking(move || {
                let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?;
                if img.width() == target_w && img.height() == target_h {
                    return Ok(bytes);
                }
                let resized = img.resize_exact(
                    target_w,
                    target_h,
                    image::imageops::FilterType::Triangle,
                );
                let mut out = std::io::Cursor::new(Vec::new());
                resized.write_to(&mut out, image::ImageFormat::Png)?;
                Ok::<_, anyhow::Error>(out.into_inner())
            })
            .await?;
        }
        Ok(bytes)
    }

    async fn cursor_position(&self) -> Result<Option<Point>> {
        let out = run_cmd(
            "osascript",
            &["-l", "JavaScript", "-e", CURSOR_JXA],
            &[],
            None,
            256,
            Duration::from_secs(3),
        )
        .await?;
        let val: Value = serde_json::from_slice(&out)?;
        Ok(Some(Point {
            x: val["x"].as_i64().unwrap_or(0) as i32,
            y: val["y"].as_i64().unwrap_or(0) as i32,
        }))
    }

    async fn restore_cursor(&self, point: Point) -> Result<()> {
        let _ = run_cmd(
            "osascript",
            &["-l", "JavaScript", "-e", MOUSE_JXA],
            &[
                ("QA_MAC_OP", "move".into()),
                ("QA_MAC_X", point.x.to_string()),
                ("QA_MAC_Y", point.y.to_string()),
            ],
            None,
            256,
            Duration::from_secs(3),
        )
        .await?;
        Ok(())
    }

    async fn clipboard_read(&self) -> Result<String> {
        let out = run_cmd("pbpaste", &[], &[], None, MAX_TEXT, Duration::from_secs(3)).await?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    async fn clipboard_write(&self, text: &str, cancel: &CancellationToken) -> Result<()> {
        guard::cancelled(cancel)?;
        run_cmd("pbcopy", &[], &[], Some(text), 256, Duration::from_secs(3)).await?;
        Ok(())
    }

    async fn focus(&self, window: &Window, cancel: &CancellationToken) -> Result<()> {
        guard::cancelled(cancel)?;
        let (pid, _) = parse_mac_id(&window.window_id)
            .ok_or_else(|| fault("INVALID_ARGUMENT", "invalid macOS window ID"))?;
        run_cmd(
            "osascript",
            &["-l", "JavaScript", "-e", FOCUS_JXA],
            &[("QA_MAC_PID", pid.to_string())],
            None,
            256,
            Duration::from_secs(4),
        )
        .await?;
        Ok(())
    }

    async fn notify(&self, title: &str, body: &str, cancel: &CancellationToken) -> Result<()> {
        guard::cancelled(cancel)?;
        let script = r#"
var app = Application.currentApplication();
app.includeStandardAdditions = true;
var env = $.NSProcessInfo.processInfo.environment;
app.displayNotification(env.objectForKey('QA_DESKTOP_BODY').js, { withTitle: env.objectForKey('QA_DESKTOP_TITLE').js });
"#;
        run_cmd(
            "osascript",
            &["-l", "JavaScript", "-e", script],
            &[
                ("QA_DESKTOP_TITLE", title.to_owned()),
                ("QA_DESKTOP_BODY", body.to_owned()),
            ],
            None,
            256,
            Duration::from_secs(5),
        )
        .await?;
        Ok(())
    }

    async fn open(&self, target: &guard::OpenTarget, cancel: &CancellationToken) -> Result<()> {
        guard::cancelled(cancel)?;
        match target {
            guard::OpenTarget::Url(url) => {
                run_cmd("open", &[url.as_str()], &[], None, 256, Duration::from_secs(5)).await?;
            }
            guard::OpenTarget::App(app) => {
                let name = map_macos_app(app).ok_or_else(|| {
                    fault("INVALID_TARGET", format!("application '{app}' is not mapped on macOS"))
                })?;
                run_cmd("open", &["-a", name], &[], None, 256, Duration::from_secs(5)).await?;
            }
        }
        Ok(())
    }

    async fn mouse(
        &self,
        window: &Window,
        point: Point,
        action: Pointer,
        cancel: &CancellationToken,
    ) -> Result<()> {
        guard::cancelled(cancel)?;
        let live = guard::window(&self.windows().await?, Some(&window.window_id), true)?;
        if live.pid != window.pid || live.app_class != window.app_class {
            return Err(fault("WINDOW_CHANGED", "window identity changed"));
        }
        let (op, to_x, to_y, delta) = match action {
            Pointer::Move => ("move", 0, 0, 0),
            Pointer::Click(3) => ("right_click", 0, 0, 0),
            Pointer::Click(_) => ("left_click", 0, 0, 0),
            Pointer::DoubleClick => ("double_click", 0, 0, 0),
            Pointer::Scroll(d) => ("scroll", 0, 0, d),
            Pointer::Drag(end) => ("drag", end.x, end.y, 0),
        };
        run_cmd(
            "osascript",
            &["-l", "JavaScript", "-e", MOUSE_JXA],
            &[
                ("QA_MAC_OP", op.into()),
                ("QA_MAC_X", point.x.to_string()),
                ("QA_MAC_Y", point.y.to_string()),
                ("QA_MAC_TOX", to_x.to_string()),
                ("QA_MAC_TOY", to_y.to_string()),
                ("QA_MAC_DELTA", delta.to_string()),
            ],
            None,
            256,
            Duration::from_secs(5),
        )
        .await?;
        Ok(())
    }

    async fn keyboard(
        &self,
        window: &Window,
        input: &Keyboard,
        cancel: &CancellationToken,
    ) -> Result<()> {
        guard::cancelled(cancel)?;
        let live = guard::window(&self.windows().await?, Some(&window.window_id), true)?;
        if live.pid != window.pid || live.app_class != window.app_class {
            return Err(fault("WINDOW_CHANGED", "window identity changed"));
        }
        match input {
            Keyboard::Text(text) => {
                // On macOS, typing via pbcopy+Cmd+V is far more reliable for Unicode/IME;
                // for plain ASCII text use System Events keystroke as clean fallback.
                let script = r#"
var env = $.NSProcessInfo.processInfo.environment;
Application('System Events').keystroke(env.objectForKey('QA_MAC_TEXT').js);
"#;
                run_cmd(
                    "osascript",
                    &["-l", "JavaScript", "-e", script],
                    &[("QA_MAC_TEXT", text.clone())],
                    None,
                    256,
                    Duration::from_secs(5),
                )
                .await?;
            }
            Keyboard::Key { modifiers, key } => {
                let code = map_mac_keycode(key)
                    .ok_or_else(|| fault("UNSAFE_KEY", "unsupported key on macOS"))?;
                let mut flags: u64 = 0;
                for m in modifiers {
                    match *m {
                        "ctrl" => flags |= 0x40000,   // kCGEventFlagMaskControl
                        "alt" => flags |= 0x80000,    // kCGEventFlagMaskAlternate
                        "shift" => flags |= 0x20000,  // kCGEventFlagMaskShift
                        "meta" | "super" => flags |= 0x100000, // kCGEventFlagMaskCommand
                        _ => return Err(fault("UNSAFE_KEY", "unsupported modifier")),
                    }
                }
                run_cmd(
                    "osascript",
                    &["-l", "JavaScript", "-e", KEYBOARD_JXA],
                    &[
                        ("QA_MAC_KEY_MODE", "key".into()),
                        ("QA_MAC_KEYCODE", code.to_string()),
                        ("QA_MAC_FLAGS", flags.to_string()),
                    ],
                    None,
                    256,
                    Duration::from_secs(5),
                )
                .await?;
            }
        }
        Ok(())
    }
}

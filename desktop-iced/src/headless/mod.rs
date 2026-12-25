//! Headless offscreen renderer & Playwright-like interactive runner for `quickagent-iced`.
//!
//! Uses `iced::advanced::renderer::Headless` (`iced_wgpu` GPU offscreen with automatic
//! `iced_tiny_skia` CPU fallback) + `iced_runtime::user_interface::UserInterface` to render
//! and interact with `QuickAgentApp` without creating any OS window or stealing desktop focus.
//!
//! Supported CLI modes:
//! - `quickagent-iced --headless [options]` — one-shot screenshot / tree dump / JSON action script
//! - `quickagent-iced --headless-repl [options]` — persistent stdin/stdout JSONL interactive session

mod session;
mod tree;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "../headless_word_test.rs"]
mod word_tests;

#[allow(unused_imports)]
pub use tree::TreeNode;
#[allow(unused_imports)]
use session::HeadlessSession;
#[cfg(test)]
#[allow(unused_imports)]
use tree::{crop_rgba, zoom_rgba_nearest};

use crate::QuickAgentApp;
#[cfg(test)]
#[allow(unused_imports)]
use crate::kernel::KernelClient;
use crate::state::{ActiveDock, ModalKind, ShortcutKey};
#[cfg(test)]
#[allow(unused_imports)]
use crate::state::Message;
use crate::theme::PaperTone;
use anyhow::{Context, Result, anyhow, bail};
use iced::keyboard::{Key, Modifiers, key::Named};
#[cfg(test)]
#[allow(unused_imports)]
use iced::{Event, Point, mouse};
use iced::Size;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Write;
use std::time::{Duration, Instant};
use tokio::io::AsyncBufReadExt as _;

pub const BUILTIN_PRESETS: &[&str] = &[
    "hero",
    "weather",
    "sky_dawn",
    "sky_day",
    "chat_weather_blocks",
    "sky_dusk",
    "sky_night",
    "rain_glass",
    "rain_drying",
    "winter_snow",
    "composer_multiline",
    "search",
    "chat_mode",
    "row_menu",
    "dark",
    "plan_open",
    "plan_chat",
    "flow",
    "flow_blueprint",
    "flow_blueprint_sky",
    "flow_many_turns",
    "perm_menu",
    "model_menu",
    "risk_confirm",
    "scroll_away",
    "right_changes",
    "right_preview",
    "tool_json_and_table",
    "shared_chat_main",
    "shared_chat_side",
    "chat_process_tool",
    "chat_process_reasoning",
    "chat_visual_reasoning",
    "chat_user_question",
    "chat_markdown_image",
    "right_markdown_image",
    "chat_history_prepend",
    "chat_disclosure_anchor",
    "user_attachment_message",
    "copied_file_reference",
    "queued_messages",
    "right_preview_tabs",
    "right_preview_image",
    "right_preview_editor",
    "right_large_diff",
    "settings_general",
    "settings_models",
    "settings_edit_provider",
    "settings_model_directory",
    "shell_setup",
    "settings_special",
    "history_modal",
    "history_dates",
    "image_lightbox",
    "workspace_modal",
    "observer",
    "observer_edge_tab",
    "code_chat_office",
    "blueprint",
    "blueprint_inspector",
    "blueprint_agent",
    "skill_workbench",
    "skill_workbench_diff",
    "git",
    "git_code_chat",
    "git_code_chat_sessions",
    "git_branches",
    "ssh",
    "ssh_terminal",
    "ssh_ai_terminal",
    "ssh_server_modal",
    "office",
    "db_studio",
    "db_studio_context",
    "db_diagnosis_ai_ppt",
    "interrupted",
    "office_g12",
    "warm_cotton",
    "plugins",
    "daily_report",
    "daily_report_picker",
    "daily_report_guide",
    "collapsed",
];

pub fn should_intercept(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--headless" | "--headless-repl" | "--headless-help" | "--list-presets"
        )
    })
}

#[derive(Debug, Default)]
struct CliConfig {
    repl: bool,
    help: bool,
    list_presets: bool,
    size: Option<Size>,
    scale: f32,
    backend: Option<String>,
    kernel_url: Option<String>,
    live_kernel: bool,
    cached_sidebar: bool,
    state: Option<String>,
    dock: Option<String>,
    theme: Option<String>,
    out: Option<String>,
    crop: Option<[f32; 4]>,
    zoom: u32,
    dump_tree: bool,
    tree_filter: Option<String>,
    script_path: Option<String>,
    settle_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HeadlessAction {
    State {
        name: String,
    },
    Dock {
        name: String,
    },
    Theme {
        name: String,
    },
    Modal {
        name: Option<String>,
    },
    Resize {
        width: f32,
        height: f32,
    },
    Scale {
        factor: f32,
    },
    Move {
        x: f32,
        y: f32,
    },
    Click {
        x: f32,
        y: f32,
        #[serde(default)]
        button: Option<String>,
    },
    Drag {
        from_x: f32,
        from_y: f32,
        to_x: f32,
        to_y: f32,
    },
    ClickText {
        text: String,
        #[serde(default)]
        index: usize,
        #[serde(default)]
        exact: bool,
    },
    Scroll {
        x: f32,
        y: f32,
        #[serde(default)]
        dx: f32,
        dy: f32,
    },
    Type {
        text: String,
    },
    Key {
        key: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        logo: bool,
    },
    Wait {
        ms: u64,
    },
    DumpTree {
        #[serde(default)]
        filter: Option<String>,
        #[serde(default)]
        kind: Option<String>,
    },
    FindText {
        text: String,
        #[serde(default)]
        exact: bool,
    },
    Screenshot {
        out: String,
        #[serde(default)]
        crop: Option<[f32; 4]>,
        #[serde(default)]
        zoom: Option<u32>,
    },
    Info {},
    Quit {},
}


pub fn run_cli(args: &[String]) -> Result<()> {
    let cfg = parse_cli_args(args)?;
    if cfg.help {
        print_help();
        return Ok(());
    }
    if cfg.list_presets {
        println!("{}", serde_json::to_string_pretty(&BUILTIN_PRESETS)?);
        return Ok(());
    }

    let rt = quickagent_bridge::memory_trim::runtime_builder()
        .build()
        .context("create tokio runtime for headless iced")?;

    rt.block_on(async move {
        let size = cfg.size.unwrap_or(Size::new(1420.0, 880.0));
        let scale = cfg.scale.clamp(1.0, 3.0);
        let mut session = HeadlessSession::new(
            size,
            scale,
            cfg.backend.as_deref(),
            None,
            cfg.settle_ms,
        )
        .await?;

        let remote = cfg.kernel_url.or_else(|| cfg.live_kernel.then(crate::kernel_url_override).flatten());
        if cfg.live_kernel || cfg.cached_sidebar || remote.is_some() {
            let start = Instant::now();
            session.startup_started = Some(start);
            if remote.is_none() {
                session.app.restore_sidebar_cache();
            }
            session.startup = json!({
                "cached_projects": session.app.state.projects.len(),
                "cached_tasks": session.app.state.tasks.len(),
                "cache_ms": start.elapsed().as_secs_f64() * 1000.0,
            });
            if cfg.live_kernel || remote.is_some() {
                session.pump_task(QuickAgentApp::connect_kernel(remote), Duration::from_millis(cfg.settle_ms.max(6000))).await;
                if let Some(error) = &session.app.state.connect_error { bail!("kernel startup failed: {error}"); }
                anyhow::ensure!(session.startup["sidebar_ms"].is_number(), "live sidebar did not load within the headless startup budget");
            }
        }

        if let Some(ref state_name) = cfg.state {
            session
                .exec_action(HeadlessAction::State {
                    name: state_name.clone(),
                })
                .await?;
        }
        if let Some(ref dock_name) = cfg.dock {
            session
                .exec_action(HeadlessAction::Dock {
                    name: dock_name.clone(),
                })
                .await?;
        }
        if let Some(ref theme_name) = cfg.theme {
            session
                .exec_action(HeadlessAction::Theme {
                    name: theme_name.clone(),
                })
                .await?;
        }

        if let Some(ref script_path) = cfg.script_path {
            let raw = std::fs::read_to_string(script_path)
                .with_context(|| format!("read headless action script: {script_path}"))?;
            let actions = parse_action_script(&raw)?;
            let mut results = Vec::with_capacity(actions.len());
            for action in actions {
                if matches!(action, HeadlessAction::Quit {}) {
                    break;
                }
                let res = session.exec_action(action).await?;
                results.push(res);
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "backend": session.backend_name(),
                    "size": [session.size.width, session.size.height],
                    "scale": session.scale,
                    "startup": session.startup,
                    "results": results,
                }))?
            );
            return Ok(());
        }

        if cfg.repl {
            let res = run_repl(&mut session).await;
            if cfg.live_kernel {
                crate::kernel::remove_runtime_port_file_if_owned();
            }
            return res;
        }

        let mut summary = json!({
            "ok": true,
            "backend": session.backend_name(),
            "size": [session.size.width, session.size.height],
            "scale": session.scale,
            "startup": session.startup,
        });

        if let Some(ref out) = cfg.out {
            let shot_res = session
                .exec_action(HeadlessAction::Screenshot {
                    out: out.clone(),
                    crop: cfg.crop,
                    zoom: (cfg.zoom > 1).then_some(cfg.zoom),
                })
                .await?;
            summary["screenshot"] = shot_res;
        }
        if cfg.dump_tree {
            let tree_res = session
                .exec_action(HeadlessAction::DumpTree {
                    filter: cfg.tree_filter.clone(),
                    kind: None,
                })
                .await?;
            summary["tree"] = tree_res;
        }
        if cfg.out.is_none() && !cfg.dump_tree {
            summary["info"] = session.exec_action(HeadlessAction::Info {}).await?;
        }

        println!("{}", serde_json::to_string_pretty(&summary)?);
        Ok(())
    })
}

async fn run_repl(session: &mut HeadlessSession) -> Result<()> {
    let mut studio3d_rx = session
        .app
        .state
        .client
        .as_ref()
        .is_some_and(|c| c.is_embedded())
        .then(quickagent_bridge::studio3d::listen);
    let base_url = session
        .app
        .state
        .client
        .as_ref()
        .map(|c| c.base_url.clone());

    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "{}",
        json!({
            "ready": true,
            "backend": session.backend_name(),
            "size": [session.size.width, session.size.height],
            "scale": session.scale,
            "base_url": base_url,
            "startup": session.startup,
        })
    )?;
    stdout.flush()?;
    drop(stdout);

    let mut stdin_lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    loop {
        tokio::select! {
            maybe_req = async {
                match studio3d_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(request) = maybe_req {
                    let task = session.app.update(crate::state::Message::Studio3D(
                        crate::state::Studio3DMessage::Agent(request),
                    ));
                    session.pump_task(task, Duration::from_secs(10)).await;
                } else {
                    studio3d_rx = None;
                }
            }
            next_line = stdin_lines.next_line() => {
                let Some(line) = next_line? else {
                    break;
                };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let response = match serde_json::from_str::<HeadlessAction>(trimmed) {
                    Ok(HeadlessAction::Quit {}) => {
                        println!("{}", json!({ "ok": true, "op": "quit" }));
                        break;
                    }
                    Ok(action) => match session.exec_action(action).await {
                        Ok(val) => json!({ "ok": true, "result": val }),
                        Err(err) => json!({ "ok": false, "error": format!("{err:#}") }),
                    },
                    Err(err) => json!({ "ok": false, "error": format!("invalid action JSON: {err}") }),
                };
                let mut out = std::io::stdout().lock();
                writeln!(out, "{response}")?;
                out.flush()?;
            }
        }
    }
    Ok(())
}


pub(super) fn parse_size(raw: &str) -> Result<Size> {
    let clean = raw.trim().to_ascii_lowercase();
    let (w, h) = clean
        .split_once('x')
        .or_else(|| clean.split_once(','))
        .ok_or_else(|| anyhow!("invalid --size `{raw}`, expected WxH e.g. 1420x880"))?;
    let width: f32 = w.trim().parse().context("parse width")?;
    let height: f32 = h.trim().parse().context("parse height")?;
    Ok(Size::new(width.max(320.0), height.max(240.0)))
}

pub(super) fn parse_crop(raw: &str) -> Result<[f32; 4]> {
    let parts: Vec<f32> = raw
        .split(',')
        .map(|p| p.trim().parse::<f32>())
        .collect::<std::result::Result<_, _>>()
        .with_context(|| format!("invalid --crop `{raw}`, expected x,y,w,h"))?;
    if parts.len() != 4 {
        bail!("invalid --crop `{raw}`, expected 4 numbers: x,y,w,h");
    }
    Ok([parts[0], parts[1], parts[2], parts[3]])
}

pub(super) fn parse_dock(raw: &str) -> Result<ActiveDock> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "home" | "chat" => Ok(ActiveDock::Home),
        "workbench" | "blueprint" | "flow" => Ok(ActiveDock::Workbench),
        "git" => Ok(ActiveDock::Git),
        "ssh" | "terminal" => Ok(ActiveDock::Ssh),
        "office" | "studio" => Ok(ActiveDock::Office),
        "plugins" | "skills" => Ok(ActiveDock::Plugins),
        "db" | "database" => Ok(ActiveDock::Database),
        "md" | "markdown" => Ok(ActiveDock::Markdown),
        "word" | "docx" => Ok(ActiveDock::Word),
        "excel" | "xlsx" => Ok(ActiveDock::Excel),
        "pdf" => Ok(ActiveDock::Pdf),
        "ppt" | "pptx" => Ok(ActiveDock::Ppt),
        "design" | "svg" | "vector" => Ok(ActiveDock::Design),
        "medical" | "dicom" | "dcm" => Ok(ActiveDock::Medical),
        "nes" | "fc" | "famicom" => Ok(ActiveDock::Nes),
        "studio3d" | "3d" | "blender" => Ok(ActiveDock::Studio3D),
        other => bail!("unknown dock `{other}` (expected home|workbench|git|ssh|office|plugins|design|medical|nes|studio3d)"),
    }
}

pub(super) fn parse_tone(raw: &str) -> Result<PaperTone> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light" | "white" | "pure_white" => Ok(PaperTone::PureWhite),
        "paper" | "warm" | "warm_cotton" => Ok(PaperTone::WarmCotton),
        "dark" | "flat_ink" => Ok(PaperTone::FlatInk),
        other => bail!("unknown theme `{other}` (expected light|paper|dark)"),
    }
}

pub(super) fn parse_modal(raw: &str) -> Result<ModalKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "weather" => Ok(ModalKind::Weather),
        "settings" => Ok(ModalKind::Settings),
        "history" => Ok(ModalKind::History),
        "add_project" | "workspace" => Ok(ModalKind::Workspace),
        "shell_setup" | "shell" => Ok(ModalKind::ShellSetup),
        other => bail!("unknown modal `{other}` (expected weather|settings|history|workspace|shell_setup)"),
    }
}

pub(super) fn parse_key(raw: &str) -> Key {
    match raw.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => Key::Named(Named::Enter),
        "escape" | "esc" => Key::Named(Named::Escape),
        "tab" => Key::Named(Named::Tab),
        "backspace" => Key::Named(Named::Backspace),
        "delete" | "del" => Key::Named(Named::Delete),
        "space" => Key::Named(Named::Space),
        "up" | "arrowup" => Key::Named(Named::ArrowUp),
        "down" | "arrowdown" => Key::Named(Named::ArrowDown),
        "left" | "arrowleft" => Key::Named(Named::ArrowLeft),
        "right" | "arrowright" => Key::Named(Named::ArrowRight),
        "home" => Key::Named(Named::Home),
        "end" => Key::Named(Named::End),
        "pageup" => Key::Named(Named::PageUp),
        "pagedown" => Key::Named(Named::PageDown),
        _ => Key::Character(raw.into()),
    }
}

pub(super) fn match_app_shortcut(key: &Key, mods: Modifiers) -> Option<ShortcutKey> {
    match key {
        Key::Named(Named::Escape) => Some(ShortcutKey::Escape),
        Key::Character(c) if mods.command() && c.eq_ignore_ascii_case("k") => {
            Some(ShortcutKey::FocusSearch)
        }
        Key::Character(c) if mods.command() && c.eq_ignore_ascii_case("f") => {
            Some(ShortcutKey::OpenHistory)
        }
        Key::Character(c) if !mods.command() && mods.alt() && mods.shift() && c.eq_ignore_ascii_case("p") => {
            Some(ShortcutKey::TogglePinActiveConversation)
        }
        _ => None,
    }
}

fn parse_action_script(raw: &str) -> Result<Vec<HeadlessAction>> {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<HeadlessAction>>(trimmed).context("parse JSON array script")
    } else if trimmed.starts_with('{') {
        if let Ok(obj) = serde_json::from_str::<Value>(trimmed)
            && let Some(arr) = obj.get("actions")
        {
            return serde_json::from_value::<Vec<HeadlessAction>>(arr.clone())
                .context("parse `actions` array from script object");
        }
        // Fallback: JSONL (one action object per line)
        let mut out = Vec::new();
        for (idx, line) in trimmed.lines().enumerate() {
            let l = line.trim();
            if l.is_empty() || l.starts_with("//") {
                continue;
            }
            let act: HeadlessAction = serde_json::from_str(l)
                .with_context(|| format!("parse JSONL action on line {}", idx + 1))?;
            out.push(act);
        }
        Ok(out)
    } else {
        bail!("headless script must be a JSON array, `{{\"actions\": [...]}}`, or JSONL")
    }
}

fn parse_cli_args(args: &[String]) -> Result<CliConfig> {
    let mut cfg = CliConfig {
        scale: 1.25,
        zoom: 1,
        settle_ms: 220,
        ..CliConfig::default()
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next_val = |idx: &mut usize, name: &str| -> Result<String> {
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| anyhow!("missing value for {name}"))
        };
        match flag {
            "--headless" => {}
            "--headless-repl" => cfg.repl = true,
            "--headless-help" | "-h" | "--help" => cfg.help = true,
            "--list-presets" => cfg.list_presets = true,
            "--size" => cfg.size = Some(parse_size(&next_val(&mut i, "--size")?)?),
            "--scale" => {
                let s = next_val(&mut i, "--scale")?;
                cfg.scale = s.parse::<f32>().with_context(|| format!("parse --scale `{s}`"))?;
            }
            "--backend" => cfg.backend = Some(next_val(&mut i, "--backend")?),
            "--kernel-url" => cfg.kernel_url = Some(next_val(&mut i, "--kernel-url")?),
            "--live-kernel" => cfg.live_kernel = true,
            "--cached-sidebar" => cfg.cached_sidebar = true,
            "--state" => cfg.state = Some(next_val(&mut i, "--state")?),
            "--dock" => cfg.dock = Some(next_val(&mut i, "--dock")?),
            "--theme" => cfg.theme = Some(next_val(&mut i, "--theme")?),
            "--out" => cfg.out = Some(next_val(&mut i, "--out")?),
            "--crop" => cfg.crop = Some(parse_crop(&next_val(&mut i, "--crop")?)?),
            "--zoom" => {
                let z = next_val(&mut i, "--zoom")?;
                cfg.zoom = z.parse::<u32>().with_context(|| format!("parse --zoom `{z}`"))?;
            }
            "--dump-tree" => cfg.dump_tree = true,
            "--tree-filter" => cfg.tree_filter = Some(next_val(&mut i, "--tree-filter")?),
            "--script" => cfg.script_path = Some(next_val(&mut i, "--script")?),
            "--settle-ms" => {
                let ms = next_val(&mut i, "--settle-ms")?;
                cfg.settle_ms = ms
                    .parse::<u64>()
                    .with_context(|| format!("parse --settle-ms `{ms}`"))?;
            }
            other => bail!("unknown headless flag `{other}` (run with --headless-help)"),
        }
        i += 1;
    }
    Ok(cfg)
}

fn print_help() {
    println!(
        r#"QuickAgent Iced Headless Renderer (zero-window offscreen UI inspector)

USAGE:
  quickagent-iced --headless [OPTIONS]
  quickagent-iced --headless-repl [OPTIONS]

OPTIONS:
  --state <preset>       Load a built-in UI state preset (see --list-presets)
  --dock <name>          Switch dock: home | workbench | git | ssh | office | plugins
  --theme <name>         Switch theme: light | paper | dark
  --size <WxH>           Logical viewport size (default: 1420x880)
  --scale <f32>          Device scale factor / DPI (default: 1.25)
  --backend <name>       Renderer backend: wgpu | tiny-skia (default: auto)
  --live-kernel      Start the desktop kernel (honors QUICKAGENT_KERNEL_URL)
  --cached-sidebar   Render the local cached sidebar without connecting
  --kernel-url <url>     Connect to an isolated QuickAgent kernel URL (optional)
  --out <path.png>       Save offscreen screenshot PNG
  --crop <x,y,w,h>       Optional logical crop rectangle for --out
  --zoom <N>             Optional nearest-neighbor zoom factor 1..8 (default: 1)
  --dump-tree            Output visible widget/text bounding boxes as JSON
  --tree-filter <text>   Filter --dump-tree output by text/id substring
  --script <file.json>   Execute a JSON array / JSONL script of UI actions
  --settle-ms <ms>       Async task settle budget per action (default: 220)
  --list-presets         List all built-in --state presets as JSON
  --headless-repl        Start persistent stdin/stdout JSONL interactive mode
  --headless-help        Show this help text

REPL / SCRIPT ACTIONS (JSON):
  {{"op":"state","name":"tool_json_and_table"}}
  {{"op":"dock","name":"workbench"}}
  {{"op":"theme","name":"dark"}}
  {{"op":"modal","name":"settings"}}
  {{"op":"resize","width":1280,"height":800}}
  {{"op":"scale","factor":1.5}}
  {{"op":"move","x":120,"y":60}}
  {{"op":"click","x":120,"y":60}}
  {{"op":"click_text","text":"模型设置"}}
  {{"op":"scroll","x":700,"y":400,"dy":-240}}
  {{"op":"type","text":"hello"}}
  {{"op":"key","key":"Escape"}}
  {{"op":"dump_tree","filter":"模型"}}
  {{"op":"find_text","text":"新会话"}}
  {{"op":"screenshot","out":"shot.png","crop":[0,0,400,300],"zoom":2}}
  {{"op":"quit"}}"#
    );
}


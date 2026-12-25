//! Offscreen `HeadlessSession` runtime driving `QuickAgentApp` without an OS window.

use super::tree::{TreeCollector, TreeNode, crop_rgba, zoom_rgba_nearest};
use super::{HeadlessAction, match_app_shortcut, parse_dock, parse_key, parse_modal, parse_tone};
use crate::QuickAgentApp;
use crate::kernel::KernelClient;
use crate::state::{ActiveDock, Message};
use crate::views::ui_font;
use anyhow::{Context, Result, anyhow};
use iced::advanced::renderer::Headless as _;
use iced::keyboard::{self, Key, Location, Modifiers, key::Named};
use iced::mouse;
use iced::{Event, Pixels, Point, Size, Task};
use iced_runtime::Action;
use iced_runtime::futures::futures::StreamExt as _;
use iced_runtime::user_interface::{self, UserInterface};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) struct HeadlessSession {
    pub(super) app: QuickAgentApp,
    renderer: iced::Renderer,
    ui_cache: Option<user_interface::Cache>,
    pub(super) size: Size,
    pub(super) scale: f32,
    cursor: mouse::Cursor,
    settle_ms: u64,
    pub(super) backend: String,
    pub(super) startup_started: Option<Instant>,
    pub(super) startup: Value,
}

impl HeadlessSession {
    pub(super) async fn new(
        size: Size,
        scale: f32,
        backend: Option<&str>,
        kernel_url: Option<&str>,
        settle_ms: u64,
    ) -> Result<Self> {
        let renderer = iced::Renderer::new(ui_font(), Pixels(16.0), backend)
            .await
            .ok_or_else(|| {
                anyhow!("failed to initialize headless iced renderer (backend={backend:?})")
            })?;
        let backend_name = renderer.name();

        let mut app = QuickAgentApp::boot_headless(size, scale);
        app.state.graphics.backend = if matches!(renderer, iced::Renderer::Secondary(_)) {
            "tiny-skia".into()
        } else {
            "离屏渲染".into()
        };
        app.state.graphics.adapter = "未查询窗口设备".into();
        let mut session = Self {
            app,
            renderer,
            ui_cache: Some(user_interface::Cache::new()),
            size,
            scale,
            cursor: mouse::Cursor::Unavailable,
            settle_ms,
            backend: backend_name,
            startup_started: None,
            startup: Value::Null,
        };

        if let Some(url) = kernel_url {
            let url_owned = url.to_owned();
            let client = tokio::task::spawn_blocking(move || KernelClient::connect_url(&url_owned))
                .await
                .map_err(|e| anyhow!("join kernel connect: {e}"))??;
            let task = session.app.update(Message::KernelConnected(Ok(Arc::new(client))));
            session.pump_task(task, Duration::from_millis(settle_ms.max(1500))).await;
        }

        // Perform an initial layout pass so widgets/scrollables are primed.
        session.sync_ui_events(&[], Duration::from_millis(80)).await;
        Ok(session)
    }

    pub(super) fn backend_name(&self) -> &str {
        &self.backend
    }

    pub(super) async fn exec_action(&mut self, action: HeadlessAction) -> Result<Value> {
        match action {
            HeadlessAction::State { name } => {
                let task = self.app.apply_preset(&name);
                // Rebuild widget tree cleanly after preset swap.
                self.ui_cache = Some(user_interface::Cache::new());
                self.pump_task(task, Duration::from_millis(self.settle_ms)).await;
                self.sync_ui_events(&[], Duration::from_millis(40)).await;
                Ok(json!({ "op": "state", "name": name }))
            }
            HeadlessAction::Dock { name } => {
                let dock = parse_dock(&name)?;
                let task = self.app.update(Message::SelectDock(dock));
                self.pump_task(task, Duration::from_millis(self.settle_ms)).await;
                self.sync_ui_events(&[], Duration::from_millis(40)).await;
                Ok(json!({ "op": "dock", "name": name }))
            }
            HeadlessAction::Theme { name } => {
                let tone = parse_tone(&name)?;
                let task = self.app.update(Message::SetTone(tone));
                self.pump_task(task, Duration::from_millis(self.settle_ms)).await;
                Ok(json!({ "op": "theme", "name": name }))
            }
            HeadlessAction::Modal { name } => {
                let task = match name.as_deref().map(str::trim) {
                    None | Some("") | Some("none") | Some("close") => {
                        self.app.update(Message::CloseModal)
                    }
                    Some(m) => {
                        let kind = parse_modal(m)?;
                        self.app.update(Message::OpenModal(kind))
                    }
                };
                self.pump_task(task, Duration::from_millis(self.settle_ms)).await;
                self.sync_ui_events(&[], Duration::from_millis(40)).await;
                Ok(json!({ "op": "modal", "name": name }))
            }
            HeadlessAction::Resize { width, height } => {
                self.size = Size::new(width.max(320.0), height.max(240.0));
                let task = self
                    .app
                    .update(Message::WindowResized(self.size.width, self.size.height));
                self.pump_task(task, Duration::from_millis(80)).await;
                self.sync_ui_events(&[], Duration::from_millis(40)).await;
                Ok(json!({ "op": "resize", "width": self.size.width, "height": self.size.height }))
            }
            HeadlessAction::Scale { factor } => {
                self.scale = factor.clamp(1.0, 3.0);
                let task = self.app.update(Message::WindowRescaled(self.scale));
                self.pump_task(task, Duration::from_millis(80)).await;
                Ok(json!({ "op": "scale", "factor": self.scale }))
            }
            HeadlessAction::Move { x, y } => {
                let pos = Point::new(x, y);
                self.cursor = mouse::Cursor::Available(pos);
                let ev = Event::Mouse(mouse::Event::CursorMoved { position: pos });
                self.sync_ui_events(&[ev], Duration::from_millis(self.settle_ms))
                    .await;
                Ok(json!({ "op": "move", "x": x, "y": y }))
            }
            HeadlessAction::Click { x, y, button } => {
                let btn = match button.as_deref().unwrap_or("left").to_ascii_lowercase().as_str() {
                    "right" => mouse::Button::Right,
                    "middle" => mouse::Button::Middle,
                    _ => mouse::Button::Left,
                };
                self.perform_click(Point::new(x, y), btn).await;
                Ok(json!({ "op": "click", "x": x, "y": y }))
            }
            HeadlessAction::Drag { from_x, from_y, to_x, to_y } => {
                let from = Point::new(from_x, from_y);
                self.cursor = mouse::Cursor::Available(from);
                self.sync_ui_events(&[Event::Mouse(mouse::Event::CursorMoved { position: from })], Duration::ZERO).await;
                self.sync_ui_events(&[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))], Duration::ZERO).await;
                for i in 1..=6 {
                    let t = i as f32 / 6.0;
                    let position = Point::new(from_x + (to_x - from_x) * t, from_y + (to_y - from_y) * t);
                    self.cursor = mouse::Cursor::Available(position);
                    self.sync_ui_events(&[Event::Mouse(mouse::Event::CursorMoved { position })], Duration::ZERO).await;
                }
                self.sync_ui_events(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))], Duration::ZERO).await;
                Ok(json!({ "op": "drag", "x": to_x, "y": to_y }))
            }
            HeadlessAction::ClickText { text, index, exact } => {
                let matches = self.find_text_nodes(&text, exact);
                let target = matches.get(index).ok_or_else(|| {
                    anyhow!(
                        "click_text({text:?}, index={index}) found {} matching node(s)",
                        matches.len()
                    )
                })?;
                let pt = Point::new(target.cx, target.cy);
                let clicked = target.clone();
                self.perform_click(pt, mouse::Button::Left).await;
                Ok(json!({
                    "op": "click_text",
                    "matched": clicked,
                    "total_matches": matches.len(),
                }))
            }
            HeadlessAction::Scroll { x, y, dx, dy } => {
                let pos = Point::new(x, y);
                self.cursor = mouse::Cursor::Available(pos);
                let events = [
                    Event::Mouse(mouse::Event::CursorMoved { position: pos }),
                    Event::Mouse(mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Pixels { x: dx, y: dy },
                    }),
                ];
                self.sync_ui_events(&events, Duration::from_millis(self.settle_ms))
                    .await;
                Ok(json!({ "op": "scroll", "x": x, "y": y, "dx": dx, "dy": dy }))
            }
            HeadlessAction::Type { text } => {
                let mut events = Vec::with_capacity(text.chars().count() * 2);
                for ch in text.chars() {
                    let s: iced::advanced::graphics::core::SmolStr = ch.to_string().into();
                    events.push(Event::Keyboard(keyboard::Event::KeyPressed {
                        key: Key::Character(s.clone()),
                        modified_key: Key::Character(s.clone()),
                        physical_key: keyboard::key::Physical::Unidentified(
                            keyboard::key::NativeCode::Unidentified,
                        ),
                        location: Location::Standard,
                        modifiers: Modifiers::empty(),
                        text: Some(s.clone()),
                        repeat: false,
                    }));
                    events.push(Event::Keyboard(keyboard::Event::KeyReleased {
                        key: Key::Character(s.clone()),
                        modified_key: Key::Character(s),
                        physical_key: keyboard::key::Physical::Unidentified(
                            keyboard::key::NativeCode::Unidentified,
                        ),
                        location: Location::Standard,
                        modifiers: Modifiers::empty(),
                    }));
                }
                self.sync_ui_events(&events, Duration::from_millis(self.settle_ms))
                    .await;
                Ok(json!({ "op": "type", "chars": text.chars().count() }))
            }
            HeadlessAction::Key {
                key,
                ctrl,
                shift,
                alt,
                logo,
            } => {
                let mut mods = Modifiers::empty();
                if ctrl {
                    mods |= Modifiers::CTRL;
                }
                if shift {
                    mods |= Modifiers::SHIFT;
                }
                if alt {
                    mods |= Modifiers::ALT;
                }
                if logo {
                    mods |= Modifiers::LOGO;
                }
                let parsed_key = parse_key(&key);
                // Mirror app-level subscription shortcuts when modifiers are set.
                if let Some(shortcut) = match_app_shortcut(&parsed_key, mods) {
                    let task = self.app.update(Message::KeyShortcut(shortcut));
                    self.pump_task(task, Duration::from_millis(self.settle_ms)).await;
                }
                let text = match &parsed_key {
                    Key::Character(c) if !ctrl && !alt && !logo => Some(c.clone()),
                    Key::Named(Named::Space) if !ctrl && !alt && !logo => Some(" ".into()),
                    _ => None,
                };
                let events = [
                    Event::Keyboard(keyboard::Event::ModifiersChanged(mods)),
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: parsed_key.clone(),
                        modified_key: parsed_key.clone(),
                        physical_key: keyboard::key::Physical::Unidentified(
                            keyboard::key::NativeCode::Unidentified,
                        ),
                        location: Location::Standard,
                        modifiers: mods,
                        text,
                        repeat: false,
                    }),
                    Event::Keyboard(keyboard::Event::KeyReleased {
                        key: parsed_key.clone(),
                        modified_key: parsed_key,
                        physical_key: keyboard::key::Physical::Unidentified(
                            keyboard::key::NativeCode::Unidentified,
                        ),
                        location: Location::Standard,
                        modifiers: mods,
                    }),
                ];
                self.sync_ui_events(&events, Duration::from_millis(self.settle_ms))
                    .await;
                Ok(json!({ "op": "key", "key": key }))
            }
            HeadlessAction::Wait { ms } => {
                tokio::time::sleep(Duration::from_millis(ms.min(10_000))).await;
                self.sync_ui_events(&[], Duration::from_millis(40)).await;
                Ok(json!({ "op": "wait", "ms": ms }))
            }
            HeadlessAction::DumpTree { filter, kind } => {
                let mut nodes = self.collect_tree();
                if let Some(ref k) = kind {
                    let kl = k.to_ascii_lowercase();
                    nodes.retain(|n| n.kind == kl);
                }
                if let Some(ref f) = filter {
                    let fl = f.to_ascii_lowercase();
                    nodes.retain(|n| {
                        n.text
                            .as_deref()
                            .is_some_and(|t| t.to_ascii_lowercase().contains(&fl))
                            || n.id
                                .as_deref()
                                .is_some_and(|id| id.to_ascii_lowercase().contains(&fl))
                    });
                }
                Ok(json!({
                    "count": nodes.len(),
                    "nodes": nodes,
                }))
            }
            HeadlessAction::FindText { text, exact } => {
                let nodes = self.find_text_nodes(&text, exact);
                Ok(json!({
                    "query": text,
                    "count": nodes.len(),
                    "matches": nodes,
                }))
            }
            HeadlessAction::Screenshot { out, crop, zoom } => {
                let (w, h, bytes) = self.capture_png(&out, crop, zoom.unwrap_or(1))?;
                Ok(json!({
                    "op": "screenshot",
                    "out": out,
                    "pixel_width": w,
                    "pixel_height": h,
                    "bytes": bytes,
                    "scale": self.scale,
                    "backend": self.backend,
                }))
            }
            HeadlessAction::Info {} => Ok(json!({
                "backend": self.backend,
                "size": [self.size.width, self.size.height],
                "scale": self.scale,
                "tone": format!("{:?}", self.app.state.tone),
                "active_dock": format!("{:?}", self.app.state.active_dock),
                "right_open": self.app.state.right_open,
                "active_modal": self.app.state.active_modal.map(|m| format!("{m:?}")),
                "kernel_connected": self.app.state.client.is_some(),
                "base_url": self.app.state.client.as_ref().map(|c| c.base_url.as_str()),
                "studio3d_revision": self.app.state.studio3d.edit_revision,
                "studio3d_notice": self.app.state.studio3d.notice.as_deref(),
                "studio3d_error": self.app.state.studio3d.error.as_deref(),
                "studio3d_download_dir": crate::kernel::strip_verbatim_prefix(
                    &self.app.state.effective_download_dir().to_string_lossy()
                ).replace('\\', "/"),
            })),
            HeadlessAction::Quit {} => Ok(json!({ "op": "quit" })),
        }
    }

    pub(super) async fn perform_click(&mut self, pos: Point, button: mouse::Button) {
        self.cursor = mouse::Cursor::Available(pos);
        // Move first so hover/overlay state settles, then press & release.
        let move_ev = [Event::Mouse(mouse::Event::CursorMoved { position: pos })];
        self.sync_ui_events(&move_ev, Duration::from_millis(20)).await;
        let click_evs = [
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ];
        self.sync_ui_events(&click_evs, Duration::from_millis(self.settle_ms))
            .await;
    }

    pub(super) async fn sync_ui_events(&mut self, events: &[Event], task_budget: Duration) {
        let mut clipboard = iced_runtime::core::clipboard::Null;
        let cache = self
            .ui_cache
            .take()
            .unwrap_or_else(user_interface::Cache::new);
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let mut messages = Vec::new();
        let _ = ui.update(
            events,
            self.cursor,
            &mut self.renderer,
            &mut clipboard,
            &mut messages,
        );
        self.ui_cache = Some(ui.into_cache());

        let mut tasks = Vec::new();
        for msg in messages {
            tasks.push(self.app.update(msg));
        }
        // The headless runner does not install the native window event subscription.
        for event in events {
            if self.app.state.active_dock == ActiveDock::Database
                && let Some(message) = QuickAgentApp::db_window_event(event)
            {
                tasks.push(self.app.update(message));
            }
            if self.app.state.resizing_side.is_some()
                && let Some(message) = QuickAgentApp::panel_drag_event(event)
            {
                tasks.push(self.app.update(message));
            }
        }
        if !tasks.is_empty() {
            self.pump_task(Task::batch(tasks), task_budget).await;
        }
    }

    pub(super) async fn pump_task(&mut self, initial: Task<Message>, budget: Duration) {
        let mut queue: VecDeque<Task<Message>> = VecDeque::new();
        queue.push_back(initial);
        let deadline = Instant::now() + budget;
        let mut steps = 0usize;

        while let Some(task) = queue.pop_front() {
            if steps >= 64 || Instant::now() >= deadline {
                break;
            }
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while steps < 64 {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let next_item = tokio::time::timeout(remaining, stream.next()).await;
                let Ok(Some(action)) = next_item else {
                    break;
                };
                steps += 1;
                match action {
                    Action::Output(msg) => {
                        let sidebar_ready = matches!(&msg, Message::StartupSidebar(Ok(_)));
                        let follow = self.app.update(msg);
                        if sidebar_ready && let Some(start) = self.startup_started.take() {
                            self.startup["sidebar_ms"] = json!(start.elapsed().as_secs_f64() * 1000.0);
                            self.startup["projects"] = json!(self.app.state.projects.len());
                            self.startup["tasks"] = json!(self.app.state.tasks.len());
                        }
                        queue.push_back(follow);
                    }
                    Action::Widget(mut op) => {
                        let cache = self
                            .ui_cache
                            .take()
                            .unwrap_or_else(user_interface::Cache::new);
                        let mut ui = UserInterface::build(
                            self.app.view(),
                            self.size,
                            cache,
                            &mut self.renderer,
                        );
                        ui.operate(&self.renderer, op.as_mut());
                        self.ui_cache = Some(ui.into_cache());
                    }
                    Action::Reload => {
                        self.ui_cache = Some(user_interface::Cache::new());
                    }
                    Action::Exit => return,
                    _ => {}
                }
            }
        }
    }

    pub(super) fn collect_tree(&mut self) -> Vec<TreeNode> {
        let mut clipboard = iced_runtime::core::clipboard::Null;
        let cache = self
            .ui_cache
            .take()
            .unwrap_or_else(user_interface::Cache::new);
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let mut ignored = Vec::new();
        let _ = ui.update(
            &[],
            self.cursor,
            &mut self.renderer,
            &mut clipboard,
            &mut ignored,
        );
        let mut collector = TreeCollector::new();
        ui.operate(&self.renderer, &mut collector);
        self.ui_cache = Some(ui.into_cache());
        collector.nodes
    }

    pub(super) fn find_text_nodes(&mut self, query: &str, exact: bool) -> Vec<TreeNode> {
        let all = self.collect_tree();
        let q = query.trim();
        let ql = q.to_ascii_lowercase();
        let mut exact_hits = Vec::new();
        let mut partial_hits = Vec::new();
        for node in all {
            if node.kind != "text" {
                continue;
            }
            let Some(ref t) = node.text else {
                continue;
            };
            if t == q {
                exact_hits.push(node);
            } else if !exact && t.to_ascii_lowercase().contains(&ql) {
                partial_hits.push(node);
            }
        }
        if !exact_hits.is_empty() {
            exact_hits
        } else {
            partial_hits
        }
    }

    pub(super) fn capture_png(
        &mut self,
        out_path: &str,
        crop_logical: Option<[f32; 4]>,
        zoom: u32,
    ) -> Result<(u32, u32, usize)> {
        let mut clipboard = iced_runtime::core::clipboard::Null;
        let palette = self.app.state.tone.palette();
        let theme = self.app.theme();

        let phys_w = (self.size.width * self.scale).round().max(1.0) as u32;
        let phys_h = (self.size.height * self.scale).round().max(1.0) as u32;

        // Two-pass offscreen draw ensures lazy disk-backed image handles (`Handle::from_path`)
        // finish decoding & uploading into the WGPU image atlas before the final readback.
        for pass in 0..2 {
            let cache = self
                .ui_cache
                .take()
                .unwrap_or_else(user_interface::Cache::new);
            let mut ui =
                UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
            let mut ignored = Vec::new();
            let _ = ui.update(
                &[],
                self.cursor,
                &mut self.renderer,
                &mut clipboard,
                &mut ignored,
            );
            ui.draw(
                &mut self.renderer,
                &theme,
                &iced::advanced::renderer::Style {
                    text_color: crate::theme::rgba(palette.ink_1),
                },
                self.cursor,
            );
            self.ui_cache = Some(ui.into_cache());
            if pass == 0 {
                let _ = self.renderer.screenshot(
                    Size::new(phys_w.min(64), phys_h.min(64)),
                    self.scale,
                    palette.bg_paper,
                );
            }
        }

        let raw_rgba = self
            .renderer
            .screenshot(Size::new(phys_w, phys_h), self.scale, palette.bg_paper);

        let (mut w, mut h, mut rgba) = (phys_w, phys_h, raw_rgba);
        if let Some([cx, cy, cw, ch]) = crop_logical {
            let px = (cx * self.scale).round().max(0.0) as u32;
            let py = (cy * self.scale).round().max(0.0) as u32;
            let pw = (cw * self.scale).round().max(1.0) as u32;
            let ph = (ch * self.scale).round().max(1.0) as u32;
            (w, h, rgba) = crop_rgba(&rgba, w, h, px, py, pw, ph);
        }
        let zoom_clamped = zoom.clamp(1, 8);
        if zoom_clamped > 1 {
            (w, h, rgba) = zoom_rgba_nearest(&rgba, w, h, zoom_clamped);
        }

        let path = Path::new(out_path);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create parent dirs for {}", path.display()))?;
        }
        let mut encoded = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut encoded, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().context("write PNG header")?;
            writer.write_image_data(&rgba).context("write PNG data")?;
        }
        std::fs::write(path, &encoded)
            .with_context(|| format!("write screenshot PNG to {}", path.display()))?;
        Ok((w, h, encoded.len()))
    }
}


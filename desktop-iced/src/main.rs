#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub use qa_iced_core::{ansi, font_engine, icons, math_format, theme, workspace_columns};
pub use qa_iced_kernel::{gpu_guard, weather};
pub use qa_iced_state::state;
pub use qa_iced_ui::{code_editor, markdown_view, preview_syntax, selection_toolbar, terminal_widget, text_cache, widgets};
mod app;
mod executor;
mod headless;
mod kernel;
mod tool_format;
mod views;

use icons::{BrandWatermarkCrop, brand_watermark};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse;
use iced::widget::{
    container, row, space, stack, text_editor,
};
use iced::{
    Alignment, Element, Event, Length, Padding, Size, Subscription, Task, Theme,
    event, stream, time, window,
};
use kernel::*;
use state::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use text_cache::MacTextCache;
use theme::{PaperTone, flat_surface};
use views::ui_font;
use workspace_columns::*;


fn install_crash_log_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log_path = desktop_data_dir().join("iced-crash.log");
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("unnamed");
        let bt = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "=== quickagent-iced panic @ unix={ts} thread={thread_name} ===\n{info}\n{bt}\n\n"
        );
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            use std::io::Write;
            let _ = file.write_all(entry.as_bytes());
        }
        prev(info);
    }));
}

fn main() -> iced::Result {
    quickagent_bridge::memory_trim::configure_allocator();
    qa_iced_kernel::register_restart_command_hook(gpu_guard::reset_command);
    init_process_storage_env();
    install_crash_log_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if headless::should_intercept(&args) {
        if let Err(err) = headless::run_cli(&args) {
            eprintln!("quickagent-iced headless error: {err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    gpu_guard::prepare_gui_backend(&desktop_data_dir());

    #[cfg(target_os = "linux")]
    icons::ensure_linux_desktop_icon();
    #[cfg(windows)]
    icons::set_windows_app_user_model_id();

    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut win_settings = window::Settings {
        size: Size::new(1240.0, 760.0),
        min_size: Some(Size::new(920.0, 600.0)),
        position: window::Position::Centered,
        icon: icons::app_window_icon(),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    {
        win_settings.platform_specific.application_id = "com.grow.agent".to_string();
    }

    let result = iced::application(QuickAgentApp::boot, QuickAgentApp::update, QuickAgentApp::view)
        .executor::<executor::Executor>()
        .title("QuickAgent")
        .theme(QuickAgentApp::theme)
        .subscription(QuickAgentApp::subscription)
        .antialiasing(true)
        .window(win_settings)
        .default_font(ui_font())
        .run();
    remove_runtime_port_file_if_owned();
    if let Err(ref err) = result {
        gpu_guard::record_run_error(&desktop_data_dir(), &format!("{err:?}"));
        #[cfg(windows)]
        if matches!(err, iced::Error::GraphicsCreationFailed(_))
            && gpu_guard::recover(&desktop_data_dir(), "图形接口初始化失败")
        {
            return Ok(());
        }
    }
    result
}

pub(crate) struct QuickAgentApp {
    pub(crate) state: AppRuntime,
    pub(crate) text_cache: MacTextCache,
    pub(crate) headless_preset: Option<String>,
    pub(crate) persist_ui_prefs: bool,
    pub(crate) lsp: Arc<qa_lsp::LspManager>,
    pub(crate) terminal: Arc<qa_terminal::TerminalManager>,
    sidebar_cache: Option<app::sidebar_cache::SidebarCache>,
}

impl QuickAgentApp {
    pub(crate) fn boot_headless(size: Size, scale_factor: f32) -> Self {
        let mut app = Self::boot_inner(false, size, scale_factor);
        app.state.hero_mode = true;
        app
    }

    fn boot() -> (Self, Task<Message>) {
        let remote = kernel_url_override();
        let mut app = Self::boot_inner(true, Size::new(1240.0, 760.0), 1.0);
        if remote.is_none() {
            app.restore_sidebar_cache();
        }

        let sync_dpi = window::oldest()
            .and_then(window::scale_factor)
            .map(Message::WindowRescaled);

        let sync_size = window::oldest()
            .and_then(window::size)
            .map(|s| Message::WindowResized(s.width, s.height));

        let sync_monitor = window::oldest()
            .and_then(window::monitor_size)
            .map(Message::WindowMonitorDetected);

        #[cfg(windows)]
        let sync_win_icon = window::oldest()
            .and_then(|id| window::raw_id::<Message>(id))
            .then(|raw_hwnd| {
                icons::apply_windows_taskbar_icon(raw_hwnd);
                Task::none()
            });
        #[cfg(not(windows))]
        let sync_win_icon = Task::none();

        let weather = app.update_weather(weather::Action::Check);
        (
            app,
            Task::batch([
                sync_dpi,
                sync_size,
                sync_monitor,
                sync_win_icon,
                Self::connect_kernel(remote),
                weather,
            ]),
        )
    }

    pub(crate) fn connect_kernel(remote: Option<String>) -> Task<Message> {
        Task::perform(
            async move { KernelClient::connect(remote).await.map(Arc::new).map_err(|e| format!("{e:#}")) },
            Message::KernelConnected,
        )
    }

    pub(crate) fn restore_sidebar_cache(&mut self) {
        let (cache, snapshot) = app::sidebar_cache::SidebarCache::load(&desktop_data_dir());
        self.state.projects = snapshot.projects;
        self.state.tasks = snapshot.tasks;
        self.sidebar_cache = Some(cache);
    }

    fn save_sidebar_cache(&mut self) -> Task<Message> {
        self.sidebar_cache.as_mut().map_or_else(Task::none, |cache| {
            cache.save(&self.state.projects, &self.state.tasks).discard()
        })
    }

    fn boot_inner(load_prefs: bool, size: Size, scale_factor: f32) -> Self {
        let prefs = if load_prefs {
            load_ui_prefs()
        } else {
            UiPrefs::default()
        };
        let tone = match prefs.theme_choice.as_str() {
            "paper" => PaperTone::WarmCotton,
            "dark" => PaperTone::FlatInk,
            _ if prefs.dark => PaperTone::FlatInk,
            _ => PaperTone::PureWhite,
        };
        let scale_factor = scale_factor.clamp(1.0, 3.0);

        let memory_diag = MemoryDiagnosticsState::default();

        let weather = weather::Weather::load(load_prefs, prefs.snow_enabled);
        let state = AppRuntime {
            client: None,
            connect_error: None,
            send_error: None,
            server_info: None,
            settings_summary: None,
            full_settings: None,
            settings_draft: SettingsDraftState::default(),
            shell_status: None,
            shell_setup: ShellSetupUiState::default(),
            plugins_inventory: None,
            studio_catalog: build_studio_catalog(&[]),
            office_recents: Vec::new(),
            office_filter: "all".into(),
            office_search: String::new(),
            studio_home_slot: None,
            studio_home_search: String::new(),
            pending_delete_office_path: None,
            markdown_studio: MarkdownStudioState::default(),
            word_studio: WordStudioState::default(),
            excel_studio: ExcelStudioState::default(),
            pdf_studio: PdfStudioState::default(),
            ppt_studio: PptStudioState::default(),
            design_studio: DesignStudioState::default(),
            medical_studio: MedicalStudioState::default(),
            nes_studio: NesStudioState::default(),
            studio3d: {
                let mut st = Studio3DState::default();
                if load_prefs {
                    st.project.previous = project::recovery_files(&desktop_data_dir().join("studio3d-recovery"));
                }
                st
            },
            last_office_dock: None,
            nes_auto_paused_on_leave: false,
            external_studio_context: None,
            dismissed_external_studio_ctx: None,

            scale_factor,
            window_width: size.width.max(1.0),
            window_height: size.height.max(480.0),
            sidebar_width: prefs.sidebar_width.max(MIN_SIDEBAR_WIDTH),
            right_panel_width: prefs.right_panel_width.max(MIN_INSPECTOR_WIDTH),
            prefer_left_panel: prefs.prefer_left_panel,
            splits: PanelSplits::default(),
            resizing_side: None,
            hovered_resizer: None,
            last_light_tone: if tone.is_dark() {
                PaperTone::PureWhite
            } else {
                tone
            },
            tone,
            window_pinned: false,
            art_intensity: ArtIntensity::Balanced,
            stamp_layout: StampLayout::None,
            veined_logo: true,
            graphics: gpu_guard::Graphics::current(),
            snow: views::snow_effect::SnowState::new(weather.effect() == weather::Scene::Snow),
            weather,

            active_dock: ActiveDock::Home,
            chat_sub_view: ChatSubView::Transcript,
            right_open: false,
            inspector_tab: InspectorTab::Preview,
            active_modal: None,
            settings_tab: SettingsTab::General,
            confirm_dialog: None,
            rename_dialog: None,
            toasts: Vec::new(),
            next_toast_id: 1,

            sidebar_mode: SidebarMode::Code,
            sidebar_collapsed: prefs.sidebar_collapsed,
            sidebar_search_open: false,
            hovered_sidebar_row: None,
            open_row_menu: None,
            projects: Vec::new(),
            tasks: Vec::new(),
            collapsed_projects: HashSet::new(),
            sidebar_search: String::new(),
            search_snippets: HashMap::new(),
            show_archived: false,
            selected_workspace: prefs.active_workspace,
            switching_project: None,
            download_dir: prefs.download_dir.unwrap_or_default(),
            data_dir_draft: if load_prefs {
                configured_custom_data_dir()
                    .map(|p| display_storage_path(&p))
                    .unwrap_or_default()
            } else {
                String::new()
            },
            pending_data_dir_restart: None,
            migrating_data_dir: false,
            new_project_path: String::new(),
            new_project_title: String::new(),

            active_task_id: None,
            hero_mode: true,
            loading_task: false,
            events: EventIndex::default(),
            main_stream_cursor: Arc::new(std::sync::atomic::AtomicI64::new(-1)),
            transcript_cursor: TranscriptCursor::default(),
            transcript_blocks: Default::default(),
            local_files: Default::default(),
            cached_changes: Vec::new(),
            cached_approvals: Vec::new(),
            dismissed_approvals: HashSet::new(),
            submitted_approvals: HashSet::new(),
            cached_plan: Vec::new(),
            cached_notes: Vec::new(),
            event_tree: Default::default(),
            cached_context: None,
            cached_visuals: Vec::new(),
            visual_cache_paths: HashMap::new(),
            pending_visual_downloads: HashSet::new(),
            failed_visual_downloads: HashMap::new(),
            user_attachment_paths: HashMap::new(),
            dismissed_notes: HashSet::new(),
            expanded_tools: HashSet::new(),
            tool_details: HashMap::new(),
            pending_tool_details: HashSet::new(),
            toggled_json_paths: HashSet::new(),
            expanded_process: HashSet::new(),
            plan_expanded: None,
            chat_history_start: None,
            chat_has_more_history: false,
            chat_oldest_seq: None,
            loading_earlier_chat: false,
            main_chat_polling: false,
            refresh_tick_count: 0,
            chat_scrolled_away: false,
            chat_disclosure_revision: 0,

            select_mode: false,
            select_editor: text_editor::Content::new(),

            draft: String::new(),
            draft_editor: text_editor::Content::new(),
            session_drafts: HashMap::new(),
            prompt_queues: Default::default(),
            composer_attachments: Vec::new(),
            pending_user_messages: Vec::new(),
            pending_thumbnail_paths: Default::default(),
            new_chat_permission: DEFAULT_PERMISSION_MODE.into(),
            saving_permissions: HashSet::new(),
            saving_models: HashSet::new(),
            model_picker: ModelPickerPopoverState::default(),
            workspace_menu_open: false,
            model_menu_open: false,
            perm_menu_open: false,
            risk_confirm_target: None,
            risk_acknowledged: false,
            slash_commands: Vec::new(),
            file_suggestions: Vec::new(),
            sending: false,

            workspace_files: Vec::new(),
            workspace_files_root: None,
            session_inspectors: Default::default(),
            open_preview_tabs: Vec::new(),
            active_preview_idx: 0,
            editor_overview: false,
            editor_collapsed_folders: Default::default(),
            editor: EditorUiState::default(),
            git_changes_stack: vertical_split(0.36),

            workbench_mode: WorkbenchMode::Blueprint,
            skill_wb: SkillWorkbenchState::default(),
            flow: FlowUiState::default(),
            observer: ObserverUiState::default(),
            code_chat: CodeChatDockState::default(),
            blueprint: BlueprintUiState {
                zoom: 1.0,
                view_kg_mode: true,
                ..BlueprintUiState::default()
            },
            git: GitUiState::default(),
            daily: DailyReportUiState::default(),
            ssh: SshUiState {
                sftp_dir: "/".into(),
                ..SshUiState::default()
            },
            db: DbStudioState::default(),
            skill_install_path: String::new(),
            active_plugin_page: None,
            history_query: String::new(),
            history_tab: HistoryTab::All,
            history_scope: HistoryScope::All,
            history_messages: Vec::new(),
            history_media: Vec::new(),
            history_calendar: HistoryCalendarData::default(),
            history_month: String::new(),
            history_selected_date: None,
            lightbox: None,
            image_menu_anchor: iced::Point::ORIGIN,
            image_menu: None,
            memory_diag,
            usage_stats: UsageStatsState::default(),
            import_ui: ImportUiState::default(),
            app_update: AppUpdateState {
                auto_check: prefs.auto_check_updates,
                source_url: prefs.update_source_url.unwrap_or_default(),
                skipped_version: prefs.skipped_update_version,
                status: UpdateStatus::Idle,
                install_target: current_install_target().ok(),
                last_error: None,
            },
            skill_market: SkillMarketUiState::default(),
        };

        let text_cache = MacTextCache::new(tone, scale_factor);
        Self {
            state,
            text_cache,
            headless_preset: None,
            persist_ui_prefs: load_prefs,
            lsp: Arc::new(qa_lsp::LspManager::new()),
            terminal: Arc::new(qa_terminal::TerminalManager::new()),
            sidebar_cache: None,
        }
    }

    pub(crate) fn apply_preset(&mut self, preset: &str) -> Task<Message> {
        // Reset transient UI drawers/modals/menus so switching presets inside one
        // headless session produces clean, deterministic renders.
        self.state.active_dock = ActiveDock::Home;
        self.state.chat_sub_view = ChatSubView::Transcript;
        self.state.prompt_queues.clear();
        self.state.sidebar_mode = SidebarMode::Code;
        self.state.sidebar_collapsed = false;
        self.state.sidebar_search_open = false;
        self.state.sidebar_search.clear();
        self.state.open_row_menu = None;
        self.state.active_modal = None;
        self.state.confirm_dialog = None;
        self.state.rename_dialog = None;
        self.state.right_open = false;
        self.state.observer.open = false;
        self.state.code_chat.open = false;
        self.state.lightbox = None;
        self.state.workspace_menu_open = false;
        self.state.model_menu_open = false;
        self.state.model_picker.target = None;
        self.state.model_picker.focused_model = None;
        self.state.perm_menu_open = false;
        self.state.code_chat.perm_menu_open = false;
        self.state.risk_confirm_target = None;
        self.state.plan_expanded = None;
        self.state.weather = weather::Weather::default();
        self.state.snow.set_enabled(false);
        self.state.tone = PaperTone::PureWhite;
        self.text_cache
            .sync_display(self.state.tone, self.state.scale_factor);

        self.headless_preset = Some(preset.to_owned());
        self.update(Message::ApplyStartupPreset)
    }

    pub(crate) fn theme(&self) -> Theme {
        self.state.tone.iced_theme()
    }

    pub(crate) fn panel_drag_event(event: &Event) -> Option<Message> {
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::ResizeDragMove(position.x)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(window::Event::Unfocused) => Some(Message::EndResize),
            _ => None,
        }
    }

    pub(crate) fn ppt_present_key_event(event: &Event) -> Option<Message> {
        let Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) = event else {
            return None;
        };
        match key {
            Key::Named(Named::ArrowLeft | Named::PageUp) => {
                Some(Message::Ppt(PptMessage::PrevSlide))
            }
            Key::Named(Named::ArrowRight | Named::PageDown | Named::Space | Named::Enter) => {
                Some(Message::Ppt(PptMessage::NextSlide))
            }
            Key::Named(Named::Escape) => Some(Message::Ppt(PptMessage::TogglePresent)),
            Key::Character(c) if c.eq_ignore_ascii_case("n") => {
                Some(Message::Ppt(PptMessage::TogglePresentNotes))
            }
            _ => None,
        }
    }

    pub(crate) fn db_window_event(event: &Event) -> Option<Message> {
        let message = match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => DbMessage::Pointer(position.x, position.y),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(window::Event::Unfocused) => DbMessage::EndResize,
            _ => return None,
        };
        Some(Message::Db(message))
    }

    fn design_key_event(event: &Event, status: event::Status) -> Option<Message> {
        let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
            return None;
        };
        if modifiers.command() {
            if matches!(key, Key::Named(Named::Enter)) {
                return Some(Message::Design(DesignMessage::PenPathToSelection));
            }
            if let Key::Character(c) = key {
                if c.eq_ignore_ascii_case("j") && status == event::Status::Ignored {
                    return Some(Message::Design(DesignMessage::SelectionCopyToNewLayer));
                }
                if c.eq_ignore_ascii_case("z") {
                    return Some(Message::Design(if modifiers.shift() {
                        DesignMessage::Redo
                    } else {
                        DesignMessage::Undo
                    }));
                }
                if c.eq_ignore_ascii_case("y") {
                    return Some(Message::Design(DesignMessage::Redo));
                }
                if c.eq_ignore_ascii_case("s") {
                    return Some(Message::Design(DesignMessage::Save));
                }
                if status == event::Status::Ignored {
                    if c.eq_ignore_ascii_case("d") {
                        return Some(Message::Design(DesignMessage::DuplicateSelected));
                    }
                    if c.eq_ignore_ascii_case("a") {
                        return Some(Message::Design(DesignMessage::SelectAllLayers));
                    }
                    if c.eq_ignore_ascii_case("c") {
                        return Some(Message::Design(DesignMessage::CopySelected));
                    }
                    if c.eq_ignore_ascii_case("v") {
                        return Some(Message::Design(DesignMessage::PasteClipboard));
                    }
                    if c.as_str() == "]" {
                        return Some(Message::Design(if modifiers.shift() {
                            DesignMessage::BringToFront
                        } else {
                            DesignMessage::BringForward
                        }));
                    }
                    if c.as_str() == "[" {
                        return Some(Message::Design(if modifiers.shift() {
                            DesignMessage::SendToBack
                        } else {
                            DesignMessage::SendBackward
                        }));
                    }
                    if c.as_str() == "0" {
                        return Some(Message::Design(DesignMessage::ZoomReset));
                    }
                    if c.as_str() == "=" || c.as_str() == "+" {
                        return Some(Message::Design(DesignMessage::ZoomIn));
                    }
                    if c.as_str() == "-" {
                        return Some(Message::Design(DesignMessage::ZoomOut));
                    }
                }
            }
            return None;
        }
        if status != event::Status::Ignored {
            return None;
        }
        let step = if modifiers.shift() { 10.0 } else { 1.0 };
        let msg = match key {
            Key::Named(Named::Escape) => DesignMessage::CancelCropDraft,
            Key::Named(Named::Enter) => DesignMessage::PenFinish { closed: false },
            Key::Named(Named::Delete | Named::Backspace) => DesignMessage::DeleteSelected,
            Key::Named(Named::ArrowLeft) => DesignMessage::NudgeSelected { dx: -step, dy: 0.0 },
            Key::Named(Named::ArrowRight) => DesignMessage::NudgeSelected { dx: step, dy: 0.0 },
            Key::Named(Named::ArrowUp) => DesignMessage::NudgeSelected { dx: 0.0, dy: -step },
            Key::Named(Named::ArrowDown) => DesignMessage::NudgeSelected { dx: 0.0, dy: step },
            Key::Character(c) => match c.to_ascii_lowercase().as_str() {
                "v" => DesignMessage::SelectTool(DesignTool::Select),
                "a" => DesignMessage::SelectTool(DesignTool::DirectSelect),
                "c" => DesignMessage::SelectTool(DesignTool::Crop),
                "k" => DesignMessage::SelectTool(DesignTool::MagicWand),
                "p" => DesignMessage::SelectTool(DesignTool::Pen),
                "n" => DesignMessage::SelectTool(DesignTool::Pencil),
                "r" => DesignMessage::SelectTool(DesignTool::Rect),
                "o" => DesignMessage::SelectTool(DesignTool::Ellipse),
                "l" => DesignMessage::SelectTool(DesignTool::Line),
                "t" => DesignMessage::SelectTool(DesignTool::Text),
                "b" => DesignMessage::SelectTool(DesignTool::Brush),
                "w" => DesignMessage::SelectTool(DesignTool::LassoFill),
                "e" => DesignMessage::SelectTool(DesignTool::Eraser),
                "h" => DesignMessage::SelectTool(DesignTool::Hand),
                "m" => DesignMessage::ToggleMirrorView,
                "[" => DesignMessage::AdjustBrushRadius(-2.0),
                "]" => DesignMessage::AdjustBrushRadius(2.0),
                "x" => DesignMessage::SwapFillStroke,
                _ => return None,
            },
            _ => return None,
        };
        Some(Message::Design(msg))
    }

    fn nes_key_event(event: &Event, status: event::Status) -> Option<Message> {
        if status != event::Status::Ignored {
            return None;
        }
        let (key, physical_key, pressed, repeat) = match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                repeat,
                ..
            }) if !modifiers.command() && !modifiers.alt() => (key, *physical_key, true, *repeat),
            Event::Keyboard(keyboard::Event::KeyReleased {
                key, physical_key, ..
            }) => (key, *physical_key, false, false),
            _ => return None,
        };
        use keyboard::key::{Code, Physical};
        if pressed {
            match (physical_key, key) {
                (Physical::Code(Code::F5), _) | (_, Key::Named(Named::F5)) => {
                    return Some(Message::Nes(NesMessage::SaveSlot(0)));
                }
                (Physical::Code(Code::F8), _) | (_, Key::Named(Named::F8)) => {
                    return Some(Message::Nes(NesMessage::LoadSlot(0)));
                }
                _ => {}
            }
        }
        // Canonicalize physical key code first so Windows Chinese IME never swallows game keys,
        // and forward to `update_nes` for live custom keybindings & interactive rebinding.
        let code_str: Option<String> = match physical_key {
            Physical::Code(c) => Some(format!("{c:?}")),
            _ => match key {
                Key::Named(Named::Enter) => Some("Enter".into()),
                Key::Named(Named::Space) => Some("Space".into()),
                Key::Named(Named::Escape) => Some("Escape".into()),
                Key::Named(Named::Shift) => Some("ShiftLeft".into()),
                Key::Named(Named::ArrowUp) => Some("ArrowUp".into()),
                Key::Named(Named::ArrowDown) => Some("ArrowDown".into()),
                Key::Named(Named::ArrowLeft) => Some("ArrowLeft".into()),
                Key::Named(Named::ArrowRight) => Some("ArrowRight".into()),
                Key::Character(ch) if ch.len() == 1 => {
                    let b = ch.as_bytes()[0];
                    if b.is_ascii_alphabetic() {
                        Some(format!("Key{}", (b as char).to_ascii_uppercase()))
                    } else if b.is_ascii_digit() {
                        Some(format!("Digit{}", b as char))
                    } else {
                        match b as char {
                            ',' => Some("Comma".into()),
                            '.' => Some("Period".into()),
                            ';' => Some("Semicolon".into()),
                            '\'' => Some("Quote".into()),
                            '/' => Some("Slash".into()),
                            '[' => Some("BracketLeft".into()),
                            ']' => Some("BracketRight".into()),
                            '-' => Some("Minus".into()),
                            '=' => Some("Equal".into()),
                            _ => None,
                        }
                    }
                }
                _ => None,
            },
        };
        code_str.map(|code| {
            Message::Nes(NesMessage::RawKey {
                code,
                pressed,
                repeat,
            })
        })
    }

    fn subscription(&self) -> Subscription<Message> {
        let win_and_keys = event::listen_with(|ev, _status, _id| match ev {
            Event::Window(window::Event::Rescaled(scale)) => Some(Message::WindowRescaled(scale)),
            Event::Window(window::Event::Resized(size)) => {
                Some(Message::WindowResized(size.width, size.height))
            }
            Event::Window(window::Event::Focused) => Some(Message::WindowFocus(true)),
            Event::Window(window::Event::Unfocused) => Some(Message::WindowFocus(false)),
            Event::Window(window::Event::FileDropped(path)) => {
                let norm = strip_verbatim_prefix(&path.to_string_lossy()).replace('\\', "/");
                Some(Message::AttachmentsPicked(vec![norm]))
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => match key {
                Key::Named(Named::Escape) => Some(Message::KeyShortcut(ShortcutKey::Escape)),
                Key::Named(Named::F1) => Some(Message::KeyShortcut(ShortcutKey::CommandPalette)),
                Key::Character(ref c) if modifiers.command() && modifiers.alt() && c.eq_ignore_ascii_case("p") => {
                    Some(Message::ToggleWindowPin)
                }
                Key::Character(ref c) if !modifiers.command() && modifiers.alt() && modifiers.shift() && c.eq_ignore_ascii_case("p") => {
                    Some(Message::KeyShortcut(ShortcutKey::TogglePinActiveConversation))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.alt() && c.eq_ignore_ascii_case("b") => {
                    Some(Message::KeyShortcut(ShortcutKey::ToggleRightAiPanel))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.shift() && c.eq_ignore_ascii_case("p") => {
                    Some(Message::KeyShortcut(ShortcutKey::CommandPalette))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.shift() && c.eq_ignore_ascii_case("o") => {
                    Some(Message::KeyShortcut(ShortcutKey::GotoSymbol))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.shift() && c.eq_ignore_ascii_case("e") => {
                    Some(Message::KeyShortcut(ShortcutKey::ToggleEditorMode))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.shift() && c.eq_ignore_ascii_case("f") => {
                    Some(Message::KeyShortcut(ShortcutKey::GlobalSearch))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.shift() && c.eq_ignore_ascii_case("m") => {
                    Some(Message::KeyShortcut(ShortcutKey::ToggleProblems))
                }
                Key::Character(ref c) if modifiers.command() && modifiers.shift() && c.eq_ignore_ascii_case("t") => {
                    Some(Message::KeyShortcut(ShortcutKey::ReopenClosedTab))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("p") => {
                    Some(Message::KeyShortcut(ShortcutKey::QuickOpen))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("g") => {
                    Some(Message::KeyShortcut(ShortcutKey::GotoLine))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("b") => {
                    Some(Message::KeyShortcut(ShortcutKey::ToggleLeftSidebar))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c == "`" => {
                    Some(Message::KeyShortcut(ShortcutKey::ToggleTerminal))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("j") => {
                    Some(Message::KeyShortcut(ShortcutKey::ToggleBottomPanel))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("w") => {
                    Some(Message::KeyShortcut(ShortcutKey::CloseActiveTab))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c == "1" => {
                    Some(Message::KeyShortcut(ShortcutKey::FocusPane(1)))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c == "2" => {
                    Some(Message::KeyShortcut(ShortcutKey::FocusPane(2)))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("k") => {
                    Some(Message::KeyShortcut(ShortcutKey::FocusSearch))
                }
                Key::Character(ref c) if modifiers.command() && !modifiers.shift() && !modifiers.alt() && c.eq_ignore_ascii_case("f") => {
                    Some(Message::KeyShortcut(ShortcutKey::OpenHistory))
                }
                _ => None,
            },
            _ => None,
        });

        // Adaptive refresh: fast 1.2s poll while focused & running; relaxed 4s poll when
        // unfocused/minimized (reduces background Iced/wgpu DX12 wakeups while SSE streams);
        // zero-overhead gentle 8s sync when idle.
        let active_work = self.state.is_active_running()
            || self.state.any_task_running()
            || self.state.sending
            || self.state.code_chat_is_running()
            || self.state.code_chat.sending
            || [PermissionTarget::Main, PermissionTarget::CodeChat].into_iter()
                .any(|target| self.state.visible_pending(target).next().is_some())
            || self.state.blueprint.agent.running
            || self.state.blueprint.agent.sending;
        let poll_interval = if active_work {
            if self.state.graphics.paused {
                Duration::from_secs(4)
            } else {
                Duration::from_millis(1200)
            }
        } else {
            Duration::from_secs(8)
        };
        let ticker = time::every(poll_interval).map(|_| Message::RefreshTick);
        let mem_ticker = time::every(Duration::from_secs(10)).map(|_| Message::MemoryTick);

        let mut subscriptions = vec![win_and_keys, ticker, mem_ticker];
        if self.state.client.as_ref().is_some_and(|c| c.is_embedded()) {
            // No polling or mirrored document: hand each RPC to the ordinary Elm update loop.
            subscriptions.push(Subscription::run(|| {
                iced::futures::stream::unfold(quickagent_bridge::studio3d::listen(), |mut rx| async move {
                    let request = rx.recv().await?;
                    Some((Message::Studio3D(Studio3DMessage::Agent(request)), rx))
                })
            }));
        }
        if self.persist_ui_prefs && self.state.studio3d.needs_backup() {
            subscriptions.push(time::every(Duration::from_secs(30))
                .map(|_| Message::Studio3D(Studio3DMessage::Project(ProjectAction::Autosave))));
        }
        subscriptions.extend(self.local_file_subscriptions());
        if self.state.active_dock == ActiveDock::Home
            && (self.state.editor_overview || self.state.right_open)
            && !self.state.open_preview_tabs.is_empty()
        {
            subscriptions.push(
                time::every(Duration::from_millis(350))
                    .map(|_| Message::Editor(EditorMessage::LspPollEvents)),
            );
        }
        if self.state.active_dock == ActiveDock::Home
            && self.state.editor_overview
            && self.state.editor.bottom_panel_open
            && self.state.editor.bottom_tab == EditorBottomTab::Terminal
            && !self.state.editor.terminal_tabs.is_empty()
        {
            subscriptions.push(
                time::every(Duration::from_millis(50))
                    .map(|_| Message::Editor(EditorMessage::TerminalPoll)),
            );
        }
        if self.state.is_active_running()
            && !self.state.loading_task
            && let (Some(client), Some(task_id)) = (
                self.state.client.clone(),
                self.state.active_task_id.clone(),
            )
        {
            subscriptions.push(task_sse_subscription(
                client,
                task_id,
                Arc::clone(&self.state.main_stream_cursor),
            ));
        }
        if self.state.active_dock == ActiveDock::Database {
            subscriptions.push(event::listen_with(|ev, _status, _id| Self::db_window_event(&ev)));
        }
        if self.state.active_dock == ActiveDock::Ppt && self.state.ppt_studio.presenting {
            subscriptions.push(event::listen_with(|ev, _status, _id| {
                Self::ppt_present_key_event(&ev)
            }));
        }
        if self.state.active_dock == ActiveDock::Design {
            subscriptions.push(event::listen_with(|ev, status, _id| {
                Self::design_key_event(&ev, status)
            }));
            if self.state.design_studio.reveal_anim.is_some() {
                subscriptions.push(
                    time::every(Duration::from_millis(33))
                        .map(|_| Message::Design(DesignMessage::RevealTick)),
                );
            }
        }
        if self.state.active_dock == ActiveDock::Medical && self.state.medical_studio.cine_playing {
            subscriptions.push(
                time::every(Duration::from_millis(160))
                    .map(|_| Message::Medical(MedicalMessage::CineTick)),
            );
        }
        if self.state.active_dock == ActiveDock::Studio3D && self.state.studio3d.timeline_playing {
            let ms = (1000 / self.state.studio3d.scene.timeline.fps.clamp(1, 60)) as u64;
            subscriptions.push(
                time::every(Duration::from_millis(ms.max(16)))
                    .map(|_| Message::Studio3D(crate::state::Studio3DMessage::TimelineTick)),
            );
        }
        if self.state.active_dock == ActiveDock::Nes {
            subscriptions.push(event::listen_with(|ev, status, _id| {
                Self::nes_key_event(&ev, status)
            }));
            let netplay_mode = self.state.nes_studio.snapshot.netplay.mode.as_str();
            let is_guest = netplay_mode == "guest";
            if (self.state.nes_studio.snapshot.loaded && !self.state.nes_studio.snapshot.paused)
                || is_guest
            {
                let embedded = self
                    .state
                    .client
                    .as_ref()
                    .is_some_and(|c| c.is_embedded());
                if embedded {
                    // VSync-locked zero-HTTP polling for silky-smooth 60 FPS without timer jitter.
                    subscriptions
                        .push(window::frames().map(|_| Message::Nes(NesMessage::FrameTick)));
                } else {
                    subscriptions.push(
                        time::every(Duration::from_millis(16))
                            .map(|_| Message::Nes(NesMessage::FrameTick)),
                    );
                }
            }
            if netplay_mode == "host" || is_guest {
                subscriptions.push(
                    time::every(Duration::from_millis(500))
                        .map(|_| Message::Nes(NesMessage::NetplayPoll)),
                );
            }
        }
        if self.state.resizing_side.is_some() {
            let drag_sub = event::listen_with(|ev, _status, _id| Self::panel_drag_event(&ev));
            subscriptions.push(drag_sub);
        }
        if !self.state.graphics.first_frame {
            subscriptions.push(window::frames().map(|_| Message::FirstFrame));
        }
        if self.persist_ui_prefs && (self.state.weather.station.is_some()
            || !matches!(self.state.weather.scene, weather::Scene::Off | weather::Scene::Auto))
        {
            subscriptions.push(time::every(std::time::Duration::from_secs(60))
                .map(|_| Message::Weather(weather::Action::Check)));
        }
        if !self.state.graphics.paused && self.state.active_dock == ActiveDock::Home {
            let cpu = self.state.graphics.software();
            if self.state.snow.enabled {
                subscriptions.push(time::every(views::snow_effect::frame_period(cpu)).map(|_| Message::SnowTick));
            } else if !cpu && (self.state.weather.effect() == weather::Scene::Rain
                || self.state.weather.ui.glass.moisture > 0.0)
            {
                subscriptions.push(time::every(weather::RAIN_PERIOD).map(|_| Message::SnowTick));
            }
        }
        Subscription::batch(subscriptions)
    }


    pub(crate) fn view(&self) -> Element<'_, Message> {
        let p = self.state.tone.palette();
        self.text_cache
            .sync_display(self.state.tone, self.state.scale_factor);

        // Layer 0: Solid pure paper backdrop (0 gradients, 0 shadows)
        let paper_base: Element<'_, Message> = container(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
            .into();

        // Layer 2: Strict React 4-column full-height workspace shell (NO redundant TopBar!)
        let main_surface: Element<'_, Message> = match self.state.active_dock {
            ActiveDock::Home => views::chat::view_chat_area(&self.state, p, &self.text_cache),
            ActiveDock::Workbench => views::workbenches::view_workbench_shell(&self.state, p),
            ActiveDock::Git => views::workbenches::view_git(&self.state, p),
            ActiveDock::Ssh => views::ssh::view_ssh(&self.state, p),
            ActiveDock::Office => views::office::view_office_hub(&self.state, p),
            ActiveDock::Plugins => views::extra_views::view_skills(&self.state, p, &self.text_cache),
            ActiveDock::Database => views::db::view_db(&self.state, p),
            ActiveDock::Markdown => views::office::view_markdown_studio(&self.state, p, &self.text_cache),
            ActiveDock::Word => views::office::view_word_studio(&self.state, p),
            ActiveDock::Excel => views::office::view_excel_studio(&self.state, p),
            ActiveDock::Pdf => views::office::view_pdf_studio(&self.state, p),
            ActiveDock::Ppt => views::office::view_ppt_studio(&self.state, p),
            ActiveDock::Design => views::office::view_design_studio(&self.state, p),
            ActiveDock::Medical => views::office::view_medical_studio(&self.state, p),
            ActiveDock::Nes => views::office::view_nes_studio(&self.state, p),
            ActiveDock::Studio3D => views::office::view_studio3d(&self.state, p),
        };

        let make_resizer = |side: ResizeSide| views::panel_resizer(&self.state, side, p);

        use views::horizontal_viewport::horizontal_viewport;
        let columns = self.state.workspace_columns();
        let home = self.state.active_dock == ActiveDock::Home;
        let overview = home && self.state.editor_overview;
        let mut body_row = row![views::sidebar::view_dock(&self.state, p)]
            .spacing(0)
            .height(Length::Fill);

        if home {
            let hide_overview_left = overview && self.state.editor.left_sidebar_hidden;
            if !hide_overview_left {
                let collapsed = self.state.sidebar_collapsed && !overview;
                let left = if overview {
                    views::right_panel::view_editor_explorer(&self.state, p)
                } else {
                    views::sidebar::view_sidebar(&self.state, p, &self.text_cache)
                };
                body_row = body_row.push(horizontal_viewport(
                    "workspace-left", columns.left,
                    if collapsed { COLLAPSED_WIDTH } else { MIN_SIDEBAR_WIDTH }, false, left,
                ));
                if !collapsed {
                    body_row = body_row.push(make_resizer(ResizeSide::Left));
                }
            }
        }

        let (center, right) = if overview {
            let right_ai = (!self.state.editor.right_ai_hidden).then_some(main_surface);
            (
                views::right_panel::view_editor_overview(&self.state, &self.terminal, p, &self.text_cache),
                right_ai,
            )
        } else {
            let right = if home && !self.state.hero_mode && self.state.right_open {
                Some(views::right_panel::view_right_inspector(&self.state, &self.terminal, p, &self.text_cache))
            } else if self.state.supports_code_chat_dock() && self.state.code_chat.open {
                Some(views::right_panel::view_code_chat_dock(&self.state, p, &self.text_cache))
            } else {
                None
            };
            (main_surface, right)
        };
        body_row = body_row.push(horizontal_viewport(
            "workspace-center", columns.center, MIN_CENTER_LAYOUT, self.state.prefer_left_panel, center,
        ));
        if let Some(right) = right {
            body_row = body_row.push(make_resizer(ResizeSide::Right));
            body_row = body_row.push(horizontal_viewport(
                "workspace-right", columns.right,
                if home { MIN_INSPECTOR_WIDTH } else { MIN_COMPANION_WIDTH }, true, right,
            ));
        }

        let foreground: Element<'_, Message> = container(body_row)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();

        let mut layers: Vec<Element<'_, Message>> = vec![paper_base];
        if !home && self.state.stamp_layout != StampLayout::None {
            layers.push(self.view_watermark_layer());
        }
        layers.push(foreground);

        if self.state.supports_code_chat_dock() && !self.state.code_chat.open {
            layers.push(views::right_panel::view_code_chat_launcher(&self.state, p));
        }

        if let Some(mp) = views::chat::view_model_picker_overlay(&self.state, p) {
            layers.push(mp);
        }
        if let Some(qo) = views::editor::view_quick_open_overlay(&self.state, p) {
            layers.push(qo);
        }
        if let Some(modal) = views::extra_views::view_modal_overlay(&self.state, p) {
            layers.push(modal);
        }
        if let Some(ssh_modal) = views::extra_views::view_ssh_server_modal_overlay(&self.state, p) {
            layers.push(ssh_modal);
        }
        if let Some(rename) = views::sidebar::view_rename_overlay(&self.state, p) {
            layers.push(rename);
        }
        if let Some(risk) = views::chat::view_risk_confirm_overlay(&self.state, p) {
            layers.push(risk);
        }
        if let Some(confirm) = views::extra_views::view_confirm_overlay(&self.state, p) {
            layers.push(confirm);
        }
        if let Some(lb) = views::extra_views::view_image_lightbox_overlay(&self.state, p) {
            layers.push(lb);
        }
        if let Some(approval) = views::chat::view_outside_approval(&self.state, p) {
            layers.push(approval);
        }
        if let Some(toasts) = views::extra_views::view_toasts(&self.state, p) {
            layers.push(toasts);
        }

        // Observe window coordinates before scrollables translate the right-click.
        layers.push(views::ui::image_menu::anchor_layer());
        if self.state.image_menu.is_some() {
            layers.push(views::ui::image_menu::popup(&self.state, p));
        }
        if let Some(tree_menu) = views::editor::view_tree_context_menu(&self.state, p) {
            layers.push(tree_menu);
        }
        if let Some(code_menu) = views::editor::view_code_context_menu(&self.state, p) {
            layers.push(code_menu);
        }
        if let Some(tab_menu) = views::editor::view_tab_context_menu(&self.state, p) {
            layers.push(tab_menu);
        }
        stack(layers).into()
    }


    fn view_watermark_layer(&self) -> Element<'_, Message> {
        let dark = self.state.tone.is_dark();
        let veined = self.state.veined_logo;
        let alpha = self.state.art_intensity.opacity(dark);
        let softer = alpha * 0.65;
        match self.state.stamp_layout {
            StampLayout::None => space().into(),
            StampLayout::DiagonalCorners => {
                let tr = container(brand_watermark(
                    BrandWatermarkCrop::TopRightCornerBleed,
                    veined,
                    dark,
                    204.0,
                    alpha,
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::End)
                .align_y(Alignment::Start);

                let bl = container(brand_watermark(
                    BrandWatermarkCrop::BottomLeftCornerBleed,
                    veined,
                    dark,
                    176.0,
                    softer,
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
                .align_y(Alignment::End);

                stack![tr, bl].into()
            }
            StampLayout::SingleCorner => container(brand_watermark(
                BrandWatermarkCrop::BottomLeftCornerBleed,
                veined,
                dark,
                196.0,
                alpha,
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::End)
            .into(),
            StampLayout::StationeryScatter => {
                let tr = container(brand_watermark(
                    BrandWatermarkCrop::TopRightCornerBleed,
                    veined,
                    dark,
                    196.0,
                    alpha,
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::End)
                .align_y(Alignment::Start);

                let mid = container(brand_watermark(
                    BrandWatermarkCrop::Full,
                    veined,
                    dark,
                    116.0,
                    softer,
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding {
                    right: 328.0,
                    bottom: 132.0,
                    ..Padding::ZERO
                })
                .align_x(Alignment::End)
                .align_y(Alignment::End);

                let bl = container(brand_watermark(
                    BrandWatermarkCrop::BottomLeftCornerBleed,
                    veined,
                    dark,
                    172.0,
                    alpha,
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
                .align_y(Alignment::End);

                stack![tr, mid, bl].into()
            }
        }
    }
}

struct SseSubKey {
    base_url: String,
    task_id: String,
    client: Arc<KernelClient>,
    cursor: Arc<std::sync::atomic::AtomicI64>,
}

impl std::hash::Hash for SseSubKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.base_url.hash(state);
        self.task_id.hash(state);
    }
}

fn task_sse_subscription(
    client: Arc<KernelClient>,
    task_id: String,
    cursor: Arc<std::sync::atomic::AtomicI64>,
) -> Subscription<Message> {
    let key = SseSubKey {
        base_url: client.base_url.clone(),
        task_id,
        client,
        cursor,
    };
    Subscription::run_with(key, |k| {
        let client = Arc::clone(&k.client);
        let task_id = k.task_id.clone();
        let cursor = Arc::clone(&k.cursor);
        stream::channel(
            64,
            move |mut output: iced_runtime::futures::futures::channel::mpsc::Sender<Message>| async move {
            use iced_runtime::futures::futures::{SinkExt as _, StreamExt as _};
            use std::sync::atomic::Ordering;

            loop {
                let since = cursor.load(Ordering::Relaxed);
                let Ok(mut events) = client.subscribe_task_events(&task_id, since).await else {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                };
                let mut batch = Vec::new();
                let mut deadline = None;
                loop {
                    let next = if let Some(due) = deadline {
                        tokio::time::timeout_at(due, events.next()).await.ok()
                    } else {
                        Some(events.next().await)
                    };
                    let ended = matches!(next, Some(None));
                    let failed = matches!(next, Some(Some(Err(_))));
                    if let Some(Some(Ok(event))) = next {
                        if let Ok(event) = decode_event(event) {
                            batch.push(event);
                            deadline.get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_millis(35));
                        }
                        if batch.len() < 64 { continue; }
                    }
                    deadline = None;
                    if let Some(seq) = batch.last().map(|event| event.seq) {
                        if output.send(Message::TaskEventsDelta {
                            task_id: task_id.clone(),
                            task: None,
                            events: std::mem::take(&mut batch),
                            reset: false,
                            high_water: Some(seq),
                        }).await.is_err() {
                            return;
                        }
                        cursor.fetch_max(seq, Ordering::Relaxed);
                    }
                    if ended {
                        let _ = output.send(Message::TaskStreamEnded(task_id.clone())).await;
                        std::future::pending::<()>().await;
                    }
                    if failed { break; }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        })
    })
}

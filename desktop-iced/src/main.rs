#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod ansi;
mod app;
mod executor;
mod font_engine;
mod gpu_guard;
mod headless;
mod icons;
mod kernel;
mod markdown_view;
mod math_format;
mod preview_syntax;
mod state;
mod text_cache;
mod theme;
mod tool_format;
mod views;
mod widgets;
mod workspace_columns;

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

    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut win_settings = window::Settings {
        size: Size::new(1420.0, 880.0),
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
    if let Err(ref err) = result {
        gpu_guard::record_run_error(&desktop_data_dir(), err);
    }
    result
}

pub(crate) struct QuickAgentApp {
    pub(crate) state: AppRuntime,
    pub(crate) text_cache: MacTextCache,
    pub(crate) headless_preset: Option<String>,
    pub(crate) persist_ui_prefs: bool,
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
        let mut app = Self::boot_inner(true, Size::new(1420.0, 880.0), 1.0);
        if remote.is_none() {
            app.restore_sidebar_cache();
        }

        let sync_dpi = window::oldest()
            .and_then(window::scale_factor)
            .map(Message::WindowRescaled);

        let sync_size = window::oldest()
            .and_then(window::size)
            .map(|s| Message::WindowResized(s.width, s.height));

        (app, Task::batch([sync_dpi, sync_size, Self::connect_kernel(remote)]))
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

        let state = AppRuntime {
            client: None,
            connect_error: None,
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
            markdown_studio: MarkdownStudioState::default(),
            word_studio: WordStudioState::default(),
            excel_studio: ExcelStudioState::default(),
            pdf_studio: PdfStudioState::default(),
            ppt_studio: PptStudioState::default(),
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
            art_intensity: ArtIntensity::Balanced,
            stamp_layout: StampLayout::DiagonalCorners,
            veined_logo: true,

            active_dock: ActiveDock::Home,
            chat_sub_view: ChatSubView::Transcript,
            right_open: false,
            inspector_tab: InspectorTab::Changes,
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
            download_dir: prefs.download_dir.unwrap_or_default(),
            new_project_path: String::new(),
            new_project_title: String::new(),

            active_task_id: None,
            hero_mode: true,
            loading_task: false,
            events: EventIndex::default(),
            main_stream_cursor: Arc::new(std::sync::atomic::AtomicI64::new(-1)),
            transcript_cursor: TranscriptCursor::default(),
            transcript_blocks: Default::default(),
            cached_changes: Vec::new(),
            cached_approvals: Vec::new(),
            cached_plan: Vec::new(),
            cached_notes: Vec::new(),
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

            selected_diff_path: String::new(),
            active_diff: None,
            workspace_files: Vec::new(),
            workspace_files_root: None,
            open_preview_tabs: Vec::new(),
            active_preview_idx: 0,
            editor_overview: false,
            editor_changes_open: false,
            editor_collapsed_folders: Default::default(),
            editor_stack: vertical_split(0.70),
            git_changes_stack: vertical_split(0.36),
            inspector_changes_stack: vertical_split(0.61),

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
            memory_diag,
            usage_stats: UsageStatsState::default(),
        };

        let text_cache = MacTextCache::new(tone, scale_factor);
        Self {
            state,
            text_cache,
            headless_preset: None,
            persist_ui_prefs: load_prefs,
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

    pub(crate) fn db_window_event(event: &Event) -> Option<Message> {
        let message = match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => DbMessage::Pointer(position.x, position.y),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(window::Event::Unfocused) => DbMessage::EndResize,
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Enter), modifiers, .. })
                if modifiers.command() => DbMessage::Shortcut,
            _ => return None,
        };
        Some(Message::Db(message))
    }

    fn subscription(&self) -> Subscription<Message> {
        let win_and_keys = event::listen_with(|ev, _status, _id| match ev {
            Event::Window(window::Event::Rescaled(scale)) => Some(Message::WindowRescaled(scale)),
            Event::Window(window::Event::Resized(size)) => {
                Some(Message::WindowResized(size.width, size.height))
            }
            Event::Window(window::Event::Focused) => Some(Message::RefreshStudioContexts),
            Event::Window(window::Event::FileDropped(path)) => {
                let norm = strip_verbatim_prefix(&path.to_string_lossy()).replace('\\', "/");
                Some(Message::AttachmentsPicked(vec![norm]))
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => match key {
                Key::Named(Named::Escape) => Some(Message::KeyShortcut(ShortcutKey::Escape)),
                Key::Character(ref c) if modifiers.command() && c.eq_ignore_ascii_case("k") => {
                    Some(Message::KeyShortcut(ShortcutKey::FocusSearch))
                }
                Key::Character(ref c) if modifiers.command() && c.eq_ignore_ascii_case("f") => {
                    Some(Message::KeyShortcut(ShortcutKey::OpenHistory))
                }
                _ => None,
            },
            _ => None,
        });

        // Adaptive refresh: fast 1.2s poll ONLY while a task is actively running;
        // zero-overhead gentle 8s sync when idle.
        let poll_interval = if self.state.is_active_running()
            || self.state.sending
            || self.state.code_chat_is_running()
            || self.state.code_chat.sending
            || [PermissionTarget::Main, PermissionTarget::CodeChat].into_iter()
                .any(|target| self.state.visible_pending(target).next().is_some())
            || self.state.blueprint.agent.running
            || self.state.blueprint.agent.sending
        {
            Duration::from_millis(1200)
        } else {
            Duration::from_secs(8)
        };
        let ticker = time::every(poll_interval).map(|_| Message::RefreshTick);
        let mem_ticker = time::every(Duration::from_secs(10)).map(|_| Message::MemoryTick);

        let mut subscriptions = vec![win_and_keys, ticker, mem_ticker];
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
        if self.state.resizing_side.is_some() {
            let drag_sub = event::listen_with(|ev, _status, _id| Self::panel_drag_event(&ev));
            subscriptions.push(drag_sub);
        }
        Subscription::batch(subscriptions)
    }


    pub(crate) fn view(&self) -> Element<'_, Message> {
        gpu_guard::note_view_rendered();
        let p = self.state.tone.palette();
        self.text_cache
            .sync_display(self.state.tone, self.state.scale_factor);

        // Layer 0: Solid pure paper backdrop (0 gradients, 0 shadows)
        let paper_base: Element<'_, Message> = container(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
            .into();

        // Layer 1: Razor-sharp native-AA hair-veined QuickAgent 4-leaf watermark at true diagonal edges
        let art_layer = self.view_watermark_layer();

        // Layer 2: Strict React 4-column full-height workspace shell (NO redundant TopBar!)
        let main_surface: Element<'_, Message> = match self.state.active_dock {
            ActiveDock::Home => views::chat::view_chat_area(&self.state, p, &self.text_cache),
            ActiveDock::Workbench => views::workbenches::view_workbench_shell(&self.state, p),
            ActiveDock::Git => views::workbenches::view_git(&self.state, p),
            ActiveDock::Ssh => views::ssh::view_ssh(&self.state, p),
            ActiveDock::Office => views::office::view_office_hub(&self.state, p),
            ActiveDock::Plugins => views::extra_views::view_skills(&self.state, p),
            ActiveDock::Database => views::db::view_db(&self.state, p),
            ActiveDock::Markdown => views::office::view_markdown_studio(&self.state, p, &self.text_cache),
            ActiveDock::Word => views::office::view_word_studio(&self.state, p),
            ActiveDock::Excel => views::office::view_excel_studio(&self.state, p),
            ActiveDock::Pdf => views::office::view_pdf_studio(&self.state, p),
            ActiveDock::Ppt => views::office::view_ppt_studio(&self.state, p),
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

        let (center, right) = if overview {
            (views::right_panel::view_editor_overview(&self.state, p, &self.text_cache), Some(main_surface))
        } else {
            let right = if home && !self.state.hero_mode && self.state.right_open {
                Some(views::right_panel::view_right_inspector(&self.state, p, &self.text_cache))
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

        let mut layers: Vec<Element<'_, Message>> = vec![paper_base, art_layer, foreground];

        if self.state.supports_code_chat_dock() && !self.state.code_chat.open {
            layers.push(views::right_panel::view_code_chat_launcher(&self.state, p));
        }

        if let Some(mp) = views::chat::view_model_picker_overlay(&self.state, p) {
            layers.push(mp);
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
        if let Some(toasts) = views::extra_views::view_toasts(&self.state, p) {
            layers.push(toasts);
        }

        stack(layers).into()
    }


    fn view_watermark_layer(&self) -> Element<'_, Message> {
        let dark = self.state.tone.is_dark();
        let veined = self.state.veined_logo;
        let alpha = self.state.art_intensity.opacity(dark);
        let softer = alpha * 0.65;
        match self.state.stamp_layout {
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

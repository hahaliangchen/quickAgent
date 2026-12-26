//! Central Elm-architecture state, `Message` definitions, and runtime orchestration.

mod approvals;
mod compact_text;
mod db;
mod db_diagnosis;
mod design_studio;
mod medical_studio;
mod nes_studio;
mod soulsmod_studio;
mod studio3d;
mod editor;
mod event_index;
mod excel_studio;
mod markdown_studio;
mod message;
mod pdf_studio;
mod ppt_studio;
mod ssh;
mod studio_common;
mod studio_context;
mod substates;
mod transcript;
mod types;
mod word_studio;

pub use approvals::ApprovalKey;
pub use compact_text::CompactText;
pub use db::*;
pub use db_diagnosis::*;
pub use design_studio::*;
pub use medical_studio::*;
pub use nes_studio::*;
pub use soulsmod_studio::*;
pub use studio3d::*;
pub use editor::*;
pub use event_index::EventIndex;
pub use excel_studio::*;
pub use markdown_studio::*;
pub use message::*;
pub use pdf_studio::*;
pub use ppt_studio::*;
pub use ssh::*;
pub use studio_common::*;
pub use substates::*;
pub use transcript::*;
pub use types::*;
pub use word_studio::*;

use crate::kernel::*;
use crate::theme::PaperTone;
use crate::workspace_columns::{COLLAPSED_WIDTH, MIN_CENTER_LAYOUT, MIN_COMPANION_WIDTH, MIN_INSPECTOR_WIDTH, WorkspaceColumns};
use iced::widget::text_editor;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Local file availability is current workspace state, not part of the undo history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFileSnapshot {
    pub workspace: String,
    pub missing: HashSet<String>,
    pub image: Option<(iced::widget::Id, Option<std::path::PathBuf>)>,
}

pub fn merge_context_usage(
    prev: Option<ContextUsageSummary>,
    delta: ContextUsageSummary,
) -> ContextUsageSummary {
    let Some(base) = prev else {
        return delta;
    };
    let (used, budget, percent) = if delta.budget > 0 {
        (delta.used, delta.budget, delta.percent)
    } else {
        (base.used, base.budget, base.percent)
    };
    let input_tokens = base.input_tokens.saturating_add(delta.input_tokens);
    let output_tokens = base.output_tokens.saturating_add(delta.output_tokens);
    let cache_read_tokens = base.cache_read_tokens.saturating_add(delta.cache_read_tokens);
    let cache_write_tokens = base
        .cache_write_tokens
        .saturating_add(delta.cache_write_tokens);
    let cache_hit_rate = crate::kernel::compute_cache_hit_rate(cache_read_tokens, input_tokens)
        .or(base.cache_hit_rate)
        .or(delta.cache_hit_rate);
    ContextUsageSummary {
        used,
        budget,
        percent,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
        cache_hit_rate,
        cost_cny: base.cost_cny + delta.cost_cny,
        cost_usd: base.cost_usd + delta.cost_usd,
        retired_cny: base.retired_cny.max(delta.retired_cny),
        retired_usd: base.retired_usd.max(delta.retired_usd),
        latest_cost: delta.latest_cost.or(base.latest_cost),
        turns_counted: base.turns_counted.saturating_add(delta.turns_counted),
    }
}

#[derive(Debug, Clone)]
pub struct PanelSplits {
    pub flow_right_width: f32,
    pub blueprint_left_width: f32,
    pub blueprint_right_width: f32,
    pub blueprint_modules_outline_width: f32,
    pub skill_left_width: f32,
    pub git_left_width: f32,
    pub git_inner_ratio: f32,
    pub git_branches_ratio: f32,
    pub ssh_left_width: f32,
    pub ssh_sftp_ratio: f32,
    pub daily_right_width: f32,
    pub daily_guide_ratio: f32,
    pub plugins_split_ratio: f32,
}

impl Default for PanelSplits {
    fn default() -> Self {
        Self {
            flow_right_width: 310.0,
            blueprint_left_width: 242.0,
            blueprint_right_width: 340.0,
            blueprint_modules_outline_width: 296.0,
            skill_left_width: 248.0,
            git_left_width: 248.0,
            git_inner_ratio: 0.50,
            git_branches_ratio: 0.40,
            ssh_left_width: 272.0,
            ssh_sftp_ratio: 0.50,
            daily_right_width: 318.0,
            daily_guide_ratio: 0.50,
            plugins_split_ratio: 0.50,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedPrompt {
    pub text: String,
    pub attachments: Vec<String>,
    pub context: Option<String>,
}

#[derive(Default)]
pub struct PromptQueue {
    pub items: Vec<QueuedPrompt>,
    pub collapsed: bool,
    pub paused: bool,
}

#[derive(Debug)]
pub struct PendingUserMessage {
    pub request_id: String,
    pub target: PermissionTarget,
    pub session: Option<String>,
    pub body: String,
    pub badge: Option<String>,
    pub attachments: Vec<UserAttachmentInfo>,
    pub receipt: Option<SendReceipt>,
    pub detached: bool,
}

impl PendingUserMessage {
    pub fn new(request_id: String, target: PermissionTarget, session: Option<String>, prompt: &str, paths: &[String]) -> Self {
        let (context, mut body) = split_studio_view_context(prompt);
        let badge = context.map(|ctx| if ctx.label.is_empty() { truncate_chars(&ctx.text, 48) } else { ctx.label });
        let mut attachments = Vec::new();
        for path in paths {
            if copied_file_link(path).is_some() {
                if !body.is_empty() {
                    body.push_str("\n\n");
                }
                body.push_str(path);
            } else {
                attachments.push(UserAttachmentInfo {
                    name: workspace_basename(path), is_image: is_image_path(path),
                    attachment_id: String::new(), local_path: Some(path.into()),
                });
            }
        }
        Self { request_id, target, session, body, badge, attachments, receipt: None, detached: false }
    }

    fn matches_event(&self, ev: &AgentEventItem) -> bool {
        if !matches!(ev.event_type.as_str(), "user/message" | "user/interjection") {
            return false;
        }
        if let Some(id) = ev.data["requestId"].as_str() {
            return id == self.request_id;
        }
        // Older kernels still identify the admitted turn / interjection in the POST response.
        self.receipt.as_ref().is_some_and(|receipt| {
            if ev.event_type == "user/interjection" {
                receipt.seq == Some(ev.seq)
            } else {
                receipt.turn.is_some_and(|turn| ev.data["turn"].as_u64() == Some(turn))
            }
        })
    }
}

#[derive(Default)]
pub struct EventTreeState {
    pub task: String,
    pub generation: u64,
    pub path: Vec<serde_json::Value>,
    pub page: serde_json::Value,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum TreeAction {
    Open(String),
    Go(serde_json::Value),
    Back,
    Refresh,
    Loaded(u64, Result<serde_json::Value,String>),
}

pub struct AppRuntime {
    pub client: Option<Arc<KernelClient>>,
    pub boot_state: KernelBootState,
    pub connect_error: Option<String>,
    pub send_error: Option<String>,
    pub server_info: Option<ServerInfo>,
    pub settings_summary: Option<SettingsSummary>,
    pub full_settings: Option<FullSettingsData>,
    pub settings_draft: SettingsDraftState,
    pub shell_status: Option<ShellEnvStatus>,
    pub shell_setup: ShellSetupUiState,
    pub plugins_inventory: Option<PluginsInventory>,
    pub studio_catalog: Vec<StudioModuleCard>,
    pub office_recents: Vec<OfficeRecentDoc>,
    pub office_filter: String,
    pub office_search: String,
    /// When `Some(slot_id)` (e.g. `"design"`, `"word"`), `ActiveDock::Office` renders that
    /// application's dedicated Recent Files + Create New start screen instead of the 8-app Hub.
    pub studio_home_slot: Option<String>,
    pub studio_home_search: String,
    /// Inline two-step delete confirmation target path on a Studio Start Page.
    pub pending_delete_office_path: Option<String>,
    pub markdown_studio: MarkdownStudioState,
    pub word_studio: WordStudioState,
    pub excel_studio: ExcelStudioState,
    pub pdf_studio: PdfStudioState,
    pub ppt_studio: PptStudioState,
    pub design_studio: DesignStudioState,
    pub medical_studio: MedicalStudioState,
    pub nes_studio: NesStudioState,
    pub soulsmod_studio: SoulsModStudioState,
    pub studio3d: Studio3DState,
    /// Most recently active concrete Office Studio app (Word/Excel/Design/NES/etc.) so switching
    /// back from Home/Code/Git resumes where the user left off instead of dropping them at the hub.
    pub last_office_dock: Option<ActiveDock>,
    /// True when NES gameplay was automatically paused upon leaving the NES dock so the player
    /// never dies while working on Home/Code, and seamlessly resumes upon returning.
    pub nes_auto_paused_on_leave: bool,
    pub external_studio_context: Option<ExternalStudioContext>,
    pub dismissed_external_studio_ctx: Option<String>,

    // Visual & prefs
    pub scale_factor: f32,
    pub window_width: f32,
    pub window_height: f32,
    pub sidebar_width: f32,
    pub right_panel_width: f32,
    pub prefer_left_panel: bool,
    pub splits: PanelSplits,
    pub resizing_side: Option<ResizeSide>,
    pub hovered_resizer: Option<ResizeSide>,
    pub tone: PaperTone,
    pub last_light_tone: PaperTone,
    pub window_pinned: bool,
    pub art_intensity: ArtIntensity,
    pub stamp_layout: StampLayout,
    pub veined_logo: bool,
    pub graphics: crate::gpu_guard::Graphics,
    pub weather: crate::weather::Weather,
    pub snow: crate::views::snow_effect::SnowState,

    // Navigation & overlays
    pub active_dock: ActiveDock,
    pub chat_sub_view: ChatSubView,
    pub right_open: bool,
    pub inspector_tab: InspectorTab,
    pub active_modal: Option<ModalKind>,
    pub settings_tab: SettingsTab,
    pub confirm_dialog: Option<ConfirmDialogState>,
    pub rename_dialog: Option<RenameDialogState>,
    pub toasts: Vec<ToastNotice>,
    pub next_toast_id: u64,

    // Sidebar & projects
    pub sidebar_mode: SidebarMode,
    pub sidebar_collapsed: bool,
    pub sidebar_search_open: bool,
    pub hovered_sidebar_row: Option<RowMenuTarget>,
    pub open_row_menu: Option<RowMenuTarget>,
    pub projects: Vec<ProjectItem>,
    pub tasks: Vec<TaskItem>,
    pub collapsed_projects: HashSet<String>,
    pub sidebar_search: String,
    pub search_snippets: HashMap<String, String>,
    pub show_archived: bool,
    pub selected_workspace: Option<String>,
    pub switching_project: Option<SessionSwitch>,
    pub new_project_path: String,
    pub new_project_title: String,

    // Active conversation
    pub active_task_id: Option<String>,
    pub hero_mode: bool,
    pub loading_task: bool,
    pub events: EventIndex,
    pub main_stream_cursor: Arc<std::sync::atomic::AtomicI64>,
    pub transcript_cursor: TranscriptCursor,
    pub transcript_blocks: std::sync::Arc<Vec<TranscriptBlock>>,
    pub local_files: HashMap<PermissionTarget, Arc<LocalFileSnapshot>>,
    pub cached_changes: Vec<TurnChangeSummary>,
    pub cached_approvals: Vec<PendingApproval>,
    pub dismissed_approvals: HashSet<ApprovalKey>,
    pub submitted_approvals: HashSet<ApprovalKey>,
    pub cached_plan: Vec<PlanStepItem>,
    pub cached_notes: Vec<NoteProposalItem>,
    pub event_tree: EventTreeState,
    pub cached_context: Option<ContextUsageSummary>,
    pub cached_visuals: Vec<VisualEvidenceItem>,
    pub visual_cache_paths: HashMap<String, std::path::PathBuf>,
    pub pending_visual_downloads: HashSet<String>,
    pub failed_visual_downloads: HashMap<String, (usize, i64)>,
    pub user_attachment_paths: HashMap<String, Option<std::path::PathBuf>>,
    pub dismissed_notes: HashSet<String>,
    pub expanded_tools: HashSet<i64>,
    pub tool_details: HashMap<i64, CompactText>,
    pub pending_tool_details: HashSet<i64>,
    pub toggled_json_paths: HashSet<String>,
    pub expanded_process: HashSet<i64>,
    pub plan_expanded: Option<bool>,
    pub chat_history_start: Option<usize>,
    pub chat_has_more_history: bool,
    pub chat_oldest_seq: Option<i64>,
    pub loading_earlier_chat: bool,
    pub main_chat_polling: bool,
    pub refresh_tick_count: u64,
    pub chat_scrolled_away: bool,
    pub chat_disclosure_revision: u64,

    // Native free text selection mode (real mouse-drag selectable text_editor!)
    pub select_mode: bool,
    pub select_editor: text_editor::Content,

    // Composer (G08 multiline adaptive text_editor + hero workspace switcher)
    pub draft: String,
    pub draft_editor: text_editor::Content,
    pub session_drafts: HashMap<MainDraftKey, ComposerDraft>,
    pub prompt_queues: HashMap<(PermissionTarget, String), PromptQueue>,
    pub composer_attachments: Vec<String>,
    pub pending_user_messages: Vec<PendingUserMessage>,
    pub pending_thumbnail_paths: HashMap<String, std::path::PathBuf>,
    pub new_chat_permission: String,
    pub saving_permissions: HashSet<String>,
    pub saving_models: HashSet<String>,
    pub model_picker: ModelPickerPopoverState,
    pub workspace_menu_open: bool,
    pub model_menu_open: bool,
    pub perm_menu_open: bool,
    pub risk_confirm_target: Option<(PermissionTarget, Option<String>)>,
    pub risk_acknowledged: bool,
    pub slash_commands: Vec<(String, String)>,
    pub file_suggestions: Vec<String>,
    pub sending: bool,

    // Right inspector state (G07 multi-tab file preview + #L line highlight)
    pub workspace_files: Vec<String>,
    pub workspace_files_root: Option<String>,
    pub session_inspectors: HashMap<MainDraftKey, SessionInspector>,
    pub open_preview_tabs: Vec<OpenPreviewTab>,
    pub active_preview_idx: usize,
    pub editor_overview: bool,
    pub editor_collapsed_folders: std::collections::BTreeSet<String>,
    pub editor: EditorUiState,
    pub git_changes_stack: iced::widget::pane_grid::State<bool>,


    // Workbenches & modals
    pub workbench_mode: WorkbenchMode,
    pub skill_wb: SkillWorkbenchState,
    pub flow: FlowUiState,
    pub observer: ObserverUiState,
    pub code_chat: CodeChatDockState,
    pub blueprint: BlueprintUiState,
    pub git: GitUiState,
    pub daily: DailyReportUiState,
    pub ssh: SshUiState,
    pub db: DbStudioState,
    pub skill_install_path: String,
    pub active_plugin_page: Option<String>,
    pub history_query: String,
    pub history_tab: HistoryTab,
    pub history_scope: HistoryScope,
    pub history_messages: Vec<HistoryMessageItem>,
    pub history_media: Vec<HistoryMediaItem>,
    pub history_calendar: HistoryCalendarData,
    pub history_month: String,
    pub history_selected_date: Option<String>,
    pub lightbox: Option<LightboxState>,
    pub image_menu_anchor: iced::Point,
    pub image_menu: Option<crate::kernel::DownloadAssetSource>,
    pub memory_diag: MemoryDiagnosticsState,
    pub usage_stats: UsageStatsState,
    pub import_ui: ImportUiState,
    pub download_dir: String,
    pub data_dir_draft: String,
    pub pending_data_dir_restart: Option<String>,
    pub migrating_data_dir: bool,
    pub app_update: AppUpdateState,
    pub skill_market: SkillMarketUiState,
}

impl AppRuntime {
    /// Returns true if any recent tool block in either the main or side chat transcript
    /// matches `prefix` (e.g. `"design__"`, `"word__"`, `"studio3d__"`).
    pub fn has_recent_tool_prefix(&self, prefix: &str) -> bool {
        let matches_prefix = |blocks: &[TranscriptBlock]| {
            blocks.iter().rev().take(48).any(|blk| match blk {
                TranscriptBlock::Tool { name, .. } => name.starts_with(prefix),
                _ => false,
            })
        };
        matches_prefix(&self.transcript_blocks) || matches_prefix(&self.code_chat.blocks)
    }

    pub fn daily_report_available(&self) -> bool {
        self.plugins_inventory
            .as_ref()
            .is_some_and(|inventory| inventory.daily_report_available)
    }

    pub fn set_draft(&mut self, next: impl Into<String>) {
        self.draft = next.into();
        self.draft_editor = text_editor::Content::with_text(&self.draft);
    }

    pub fn main_draft_key(&self) -> MainDraftKey {
        self.active_task_id.clone().map_or(
            MainDraftKey::New(self.sidebar_mode),
            MainDraftKey::Session,
        )
    }

    pub fn switch_main_draft(&mut self, mode: SidebarMode, task_id: Option<String>) {
        let previous = self.main_draft_key();
        self.sidebar_mode = mode;
        self.active_task_id = task_id;
        let next = self.main_draft_key();
        if next != previous {
            self.switch_inspector(&previous, &next);
            let draft = ComposerDraft {
                text: std::mem::take(&mut self.draft),
                attachments: std::mem::take(&mut self.composer_attachments),
            };
            if !draft.text.is_empty() || !draft.attachments.is_empty() {
                self.session_drafts.insert(previous, draft);
            }
            let draft = self.session_drafts.remove(&next).unwrap_or_default();
            self.set_draft(draft.text);
            self.composer_attachments = draft.attachments;
        }
        self.file_suggestions.clear();
        self.perm_menu_open = false;
        self.model_menu_open = false;
    }

    pub fn side_draft_key(&self) -> MainDraftKey {
        self.code_chat.task_id.clone().map_or(
            MainDraftKey::New(self.code_chat.mode.unwrap_or(SidebarMode::Code)),
            MainDraftKey::Session,
        )
    }

    pub fn composer_origin(&self, target: PermissionTarget) -> ComposerOrigin {
        let draft = match target {
            PermissionTarget::Main => self.main_draft_key(),
            PermissionTarget::CodeChat => self.side_draft_key(),
        };
        let new_side_generation = if target == PermissionTarget::CodeChat && matches!(draft, MainDraftKey::New(_)) {
            self.code_chat.new_draft_generation
        } else {
            0
        };
        ComposerOrigin { target, draft, new_side_generation }
    }

    pub fn switch_side_draft(&mut self, mode: SidebarMode, task_id: Option<String>) {
        let previous = self.side_draft_key();
        self.code_chat.mode = Some(mode);
        self.code_chat.task_id = task_id;
        let next = self.side_draft_key();
        if previous != next {
            let draft = ComposerDraft {
                text: std::mem::take(&mut self.code_chat.draft),
                attachments: std::mem::take(&mut self.code_chat.attachments),
            };
            if !draft.text.is_empty() || !draft.attachments.is_empty() {
                self.code_chat.session_drafts.insert(previous, draft);
            }
            let draft = self.code_chat.session_drafts.remove(&next).unwrap_or_default();
            self.set_code_chat_draft(draft.text);
            self.code_chat.attachments = draft.attachments;
        }
        self.code_chat.file_suggestions.clear();
        self.code_chat.perm_menu_open = false;
        self.code_chat.model_menu_open = false;
    }

    pub fn composer_workspace(&self, target: PermissionTarget) -> String {
        match target {
            PermissionTarget::Main => self.active_workspace(),
            PermissionTarget::CodeChat if self.code_chat.task_id.is_some() => self.transcript_workspace(target),
            PermissionTarget::CodeChat => self.active_workspace(),
        }
    }

    pub fn estimate_composer_height(&self, composer_width: f32) -> f32 {
        let usable_w = (composer_width - 36.0).max(200.0);
        let chars_per_line = (usable_w / 10.5).max(20.0) as usize;
        let mut visual_lines = 0usize;
        for line in self.draft.split('\n') {
            let count = line.chars().count();
            visual_lines += (count / chars_per_line) + 1;
        }
        let lines = visual_lines.max(1);
        let raw_h = 16.0 + (lines as f32) * 21.5;
        raw_h.clamp(44.0, 180.0)
    }

    pub fn active_preview_tab(&self) -> Option<&OpenPreviewTab> {
        self.open_preview_tabs.get(self.active_preview_idx)
    }

    pub fn active_preview_tab_mut(&mut self) -> Option<&mut OpenPreviewTab> {
        self.open_preview_tabs.get_mut(self.active_preview_idx)
    }

    pub fn supports_code_chat_dock(&self) -> bool {
        matches!(
            self.active_dock,
            ActiveDock::Git
                | ActiveDock::Ssh
                | ActiveDock::Office
                | ActiveDock::Plugins
                | ActiveDock::Database
                | ActiveDock::Markdown
                | ActiveDock::Word
                | ActiveDock::Excel
                | ActiveDock::Pdf
                | ActiveDock::Ppt
                | ActiveDock::Design
                | ActiveDock::Medical
                | ActiveDock::Nes
                | ActiveDock::Studio3D
                | ActiveDock::SoulsMod
        ) || (self.active_dock == ActiveDock::Workbench
            && self.workbench_mode == WorkbenchMode::Flows)
    }

    pub fn code_chat_is_running(&self) -> bool {
        let Some(tid) = self.code_chat.task_id.as_deref() else {
            return false;
        };
        self.tasks
            .iter()
            .find(|t| t.task_id == tid)
            .map(|t| matches!(t.status.as_str(), "running" | "queued" | "in_progress"))
            .unwrap_or(false)
    }

    /// Derive the live `StudioViewContext` badge & prompt snippet for the active non-chat workbench.
    pub fn active_studio_context(&self) -> Option<StudioContextTag> {
        studio_context::derive_active_studio_context(self)
    }

    /// Return a short label (current ROM / document / connection name) if the given Office Studio
    /// app currently has an active in-memory session or open document.
    pub fn running_office_summary(&self, slot_id: &str) -> Option<String> {
        fn basename_or(path: Option<&str>, fallback: &str) -> String {
            if let Some(p) = path.map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(name) = std::path::Path::new(p).file_name().and_then(|n| n.to_str()) {
                    if !name.is_empty() {
                        return name.to_owned();
                    }
                }
            }
            let fb = fallback.trim();
            if fb.is_empty() { "进行中".to_owned() } else { fb.to_owned() }
        }
        let is_last = self.last_office_dock.and_then(ActiveDock::office_slot_id) == Some(slot_id);
        match slot_id {
            "nes" => {
                if self.nes_studio.snapshot.loaded {
                    Some(self.nes_studio.snapshot.rom_name.clone())
                } else if is_last {
                    Some("主机待机".into())
                } else {
                    None
                }
            }
            "word" => {
                if self.word_studio.file_path.is_some() || is_last {
                    Some(basename_or(
                        self.word_studio.file_path.as_deref(),
                        &self.word_studio.document.title,
                    ))
                } else {
                    None
                }
            }
            "excel" => {
                if self.excel_studio.file_path.is_some() || is_last {
                    Some(basename_or(
                        self.excel_studio.file_path.as_deref(),
                        &self.excel_studio.title,
                    ))
                } else {
                    None
                }
            }
            "ppt" => {
                if self.ppt_studio.current_path.is_some() || is_last {
                    Some(basename_or(
                        self.ppt_studio.current_path.as_deref(),
                        "演示文稿",
                    ))
                } else {
                    None
                }
            }
            "pdf" => {
                if self.pdf_studio.file_path.is_some() || is_last {
                    Some(basename_or(
                        self.pdf_studio.file_path.as_deref(),
                        &self.pdf_studio.title,
                    ))
                } else {
                    None
                }
            }
            "markdown" => {
                if self.markdown_studio.file_path.is_some() || is_last {
                    Some(basename_or(
                        self.markdown_studio.file_path.as_deref(),
                        &self.markdown_studio.doc_title,
                    ))
                } else {
                    None
                }
            }
            "database" => {
                if let Some(ref target) = self.db.target {
                    match target {
                        DbTarget::Saved(id) => self
                            .db
                            .connections
                            .iter()
                            .find(|c| c.id == *id)
                            .map(|c| c.name.clone())
                            .or_else(|| Some("已连接数据库".into())),
                        _ => Some("本地数据库".into()),
                    }
                } else if !self.db.tabs.is_empty() || is_last {
                    Some("查询工作区".into())
                } else {
                    None
                }
            }
            "design" => {
                if self.design_studio.current_path.is_some()
                    || self.design_studio.dirty
                    || is_last
                {
                    Some(basename_or(
                        self.design_studio.current_path.as_deref(),
                        &self.design_studio.doc.artboard.name,
                    ))
                } else {
                    None
                }
            }
            "medical" => {
                if let Some(ref snap) = self.medical_studio.snapshot {
                    if snap.studies.is_empty() && snap.loaded_root.is_none() && !is_last {
                        None
                    } else {
                        Some(basename_or(snap.loaded_root.as_deref(), "DICOM 病例"))
                    }
                } else if is_last {
                    Some("医学工作台".into())
                } else {
                    None
                }
            }
            "studio3d" => {
                if self.studio3d.project.path.is_some()
                    || self.studio3d.current_file_path.is_some()
                    || !self.studio3d.undo_stack.is_empty()
                    || is_last
                {
                    Some(basename_or(
                        self.studio3d.project.path.as_ref().and_then(|p| p.to_str())
                            .or(self.studio3d.current_file_path.as_deref()),
                        &self.studio3d.scene.title,
                    ))
                } else {
                    None
                }
            }
            "soulsmod" => {
                if let Some(s) = self.soulsmod_studio.running_summary() {
                    Some(s)
                } else if is_last {
                    Some("魂游 Mod 工坊".into())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// List all currently active/open Office Studio apps, with `last_office_dock` prioritized first.
    pub fn running_office_apps(&self) -> Vec<(ActiveDock, &'static str, &'static str, String)> {
        const ORDER: [ActiveDock; 11] = [
            ActiveDock::Studio3D,
            ActiveDock::SoulsMod,
            ActiveDock::Nes,
            ActiveDock::Word,
            ActiveDock::Excel,
            ActiveDock::Ppt,
            ActiveDock::Pdf,
            ActiveDock::Markdown,
            ActiveDock::Database,
            ActiveDock::Design,
            ActiveDock::Medical,
        ];
        let mut out = Vec::new();
        for dock in ORDER {
            if let (Some(slot), Some(title)) = (dock.office_slot_id(), dock.office_app_title())
                && let Some(detail) = self.running_office_summary(slot)
            {
                out.push((dock, slot, title, detail));
            }
        }
        if let Some(last) = self.last_office_dock
            && let Some(pos) = out.iter().position(|(d, ..)| *d == last)
            && pos > 0
        {
            let item = out.remove(pos);
            out.insert(0, item);
        }
        out
    }

    pub fn active_workspace(&self) -> String {
        if let Some(tid) = &self.active_task_id {
            if let Some(t) = self.tasks.iter().find(|x| &x.task_id == tid) {
                if let Some(ws) = &t.workspace {
                    if !ws.trim().is_empty() {
                        return ws.clone();
                    }
                }
            }
        }
        if let Some(ws) = &self.selected_workspace {
            if !ws.trim().is_empty() {
                return ws.clone();
            }
        }
        if let Some(p) = self.projects.first() {
            return p.path.clone();
        }
        std::env::current_dir()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_else(|_| ".".into())
    }

    /// Workspace directory where the currently active session stores its files:
    /// - Bound code sessions return their task workspace;
    /// - General `chat` sessions (`kind == "chat"` with `workspace == None`) return
    ///   the cross-platform `chat-assets` directory instead of leaking the last code repo.
    pub fn active_session_workspace(&self) -> String {
        if let Some(t) = self.active_task() {
            if let Some(ws) = t.workspace.as_deref().filter(|w| !w.trim().is_empty()) {
                return ws.to_owned();
            }
            if t.kind.as_deref() == Some("chat") {
                return crate::kernel::strip_verbatim_prefix(
                    &crate::kernel::chat_assets_dir().to_string_lossy(),
                )
                .replace('\\', "/");
            }
        }
        self.active_workspace()
    }

    /// The side transcript must never resolve a relative link against the main task.
    pub fn transcript_workspace(&self, target: PermissionTarget) -> String {
        match target {
            PermissionTarget::Main => self.active_session_workspace(),
            PermissionTarget::CodeChat => self
                .composer_task(target)
                .map(|task| {
                    if let Some(ws) = task.workspace.as_deref().filter(|ws| !ws.trim().is_empty()) {
                        ws.to_owned()
                    } else if task.kind.as_deref() == Some("chat") {
                        crate::kernel::strip_verbatim_prefix(
                            &crate::kernel::chat_assets_dir().to_string_lossy(),
                        )
                        .replace('\\', "/")
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default(),
        }
    }

    /// The main stream may feed both surfaces when they show the same session.
    pub fn sync_side_transcript_from_main(&mut self, task_id: &str, reset: bool) {
        if self.active_task_id.as_deref() != Some(task_id)
            || self.code_chat.task_id.as_deref() != Some(task_id)
            || (!reset && self.code_chat.events.tail > self.events.tail)
        {
            return;
        }
        if reset || !self.events.extends(&self.code_chat.events) {
            self.code_chat.clear_transcript_disclosures();
        }
        self.code_chat.events = self.events.clone();
        self.code_chat.transcript_cursor = self.transcript_cursor.clone();
        self.code_chat.blocks = self.transcript_blocks.clone();
        self.code_chat.cached_context = self.cached_context;
        self.code_chat.evidence.changes.clone_from(&self.cached_changes);
        self.code_chat.evidence.approvals.clone_from(&self.cached_approvals);
        self.code_chat.evidence.plan.clone_from(&self.cached_plan);
        self.code_chat.evidence.visuals.clone_from(&self.cached_visuals);
    }

    pub fn chat_history_start(&self) -> usize {
        let total = self.transcript_blocks.len();
        self.chat_history_start
            .filter(|&start| start <= total)
            .unwrap_or_else(|| earlier_chat_start(&self.transcript_blocks, total, 80))
    }

    pub fn latest_question(&self, target: PermissionTarget) -> Option<(i64, &UserQuestion)> {
        let blocks = match target {
            PermissionTarget::Main => &self.transcript_blocks,
            PermissionTarget::CodeChat => &self.code_chat.blocks,
        };
        for block in blocks.iter().rev() {
            match block {
                TranscriptBlock::User { .. } => return None,
                TranscriptBlock::Assistant { seq, text, question, .. } if question.is_some() || !text.trim().is_empty() => {
                    return question.as_ref().map(|question| (*seq, question));
                }
                _ => {}
            }
        }
        None
    }

    pub fn visible_pending(&self, target: PermissionTarget) -> impl Iterator<Item = &PendingUserMessage> {
        self.pending_user_messages.iter().filter(move |pending| {
            !pending.detached && pending.target == target && pending.session.as_deref() == self.permission_task(target)
        })
    }

    /// Confirm only messages from this session, in the same update as the durable snapshot.
    pub fn reconcile_pending(&mut self, task_id: &str, events: &[AgentEventItem]) {
        self.pending_user_messages.retain(|pending| {
            if pending.session.as_deref() != Some(task_id) { return true; }
            let Some(event) = events.iter().rev().find(|ev| pending.matches_event(ev)) else { return true; };
            for (saved, local) in extract_user_attachments(event).iter().zip(&pending.attachments) {
                if saved.is_image && saved.name == local.name
                    && let Some(key) = saved.download_url(task_id)
                    && let Some(path) = &local.local_path
                {
                    self.pending_thumbnail_paths.insert(key, path.clone());
                }
            }
            false
        });
    }

    pub fn prompt_queue(&self, target: PermissionTarget) -> Option<&PromptQueue> {
        self.prompt_queues.get(&(target, self.permission_task(target).unwrap_or_default().to_owned()))
    }

    pub fn prompt_queue_mut(&mut self, target: PermissionTarget, session: Option<&str>) -> &mut PromptQueue {
        self.prompt_queues.entry((target, session.unwrap_or_default().to_owned())).or_default()
    }

    pub fn composer_has_content(&self, target: PermissionTarget) -> bool {
        match target {
            PermissionTarget::Main => !self.draft.trim().is_empty() || !self.composer_attachments.is_empty(),
            PermissionTarget::CodeChat => !self.code_chat.draft.trim().is_empty() || !self.code_chat.attachments.is_empty(),
        }
    }

    pub fn visible_external_studio_context(&self) -> Option<&ExternalStudioContext> {
        let ext = self.external_studio_context.as_ref()?;
        let key = format!("{}:{}", ext.plugin_id, ext.updated_at_ms);
        if self.dismissed_external_studio_ctx.as_deref() == Some(key.as_str()) {
            None
        } else {
            Some(ext)
        }
    }

    /// Cursor / VS Code Copilot-style active file card metadata for the Main composer.
    /// Returns `(rel_path, basename, optional_line_badge, attached)` when an editor file is visible.
    pub fn active_editor_file_chip(&self) -> Option<(String, String, Option<String>, bool)> {
        if self.active_dock != ActiveDock::Home || !(self.editor_overview || self.right_open) {
            return None;
        }
        let tab = self.active_preview_tab()?;
        let path = tab.path.clone();
        let name = crate::kernel::workspace_basename(&path);
        let line_badge = if tab.is_image {
            None
        } else if let Some(_sel) = tab.code.primary_selection_text().filter(|s| !s.trim().is_empty()) {
            let p = tab.code.selections().primary();
            let s = p.start().line + 1;
            let e = p.end().line + 1;
            Some(if s == e { format!("L{s}") } else { format!("L{s}-{e}") })
        } else if let Some((s, e)) = tab.highlight_lines {
            Some(if s == e { format!("L{s}") } else { format!("L{s}-{e}") })
        } else {
            let cur_1 = tab.code.cursor_pos().line + 1;
            (cur_1 > 1).then(|| format!("L{cur_1}"))
        };
        let attached = self.editor.dismissed_context_file.as_deref() != Some(path.as_str());
        Some((path, name, line_badge, attached))
    }

    fn active_editor_context_wire(&self) -> Option<String> {
        let (path, name, line_badge, attached) = self.active_editor_file_chip()?;
        if !attached {
            return None;
        }
        let tab = self.active_preview_tab()?;
        let badge = match &line_badge {
            Some(loc) => format!("{name}:{loc}"),
            None => name,
        };
        let mut prompt = format!("当前编辑器打开文件：{path}");
        if let Some(loc) = &line_badge {
            prompt.push_str(&format!("（聚焦位置：{loc}）"));
        }
        if !tab.is_image
            && let Some(sel) = tab.code.primary_selection_text().filter(|s| !s.trim().is_empty())
        {
            let excerpt: String = sel.chars().take(1200).collect();
            prompt.push_str(&format!("\n用户当前选中代码：\n```\n{excerpt}\n```"));
        }
        let diags = self.editor.diagnostics_for_file(&path);
        if !diags.is_empty() {
            let summary: Vec<String> = diags
                .iter()
                .take(4)
                .map(|d| format!("L{} [{}] {}", d.line, d.severity.label(), d.message.lines().next().unwrap_or("")))
                .collect();
            prompt.push_str(&format!("\n当前文件 LSP 诊断：{}", summary.join("；")));
        }
        Some(crate::kernel::format_studio_view_context(
            &crate::kernel::StudioViewContext {
                plugin: "editor".into(),
                id: format!("editor:{path}"),
                badge,
                detail: path,
                text: prompt,
            },
        ))
    }

    pub fn take_composer(&mut self, target: PermissionTarget) -> QueuedPrompt {
        let context = match target {
            PermissionTarget::Main => {
                let mut blocks = Vec::new();
                if let Some(editor_wire) = self.active_editor_context_wire() {
                    blocks.push(editor_wire);
                }
                if let Some(ctx) = self.visible_external_studio_context() {
                    blocks.push(crate::kernel::format_studio_view_context(
                        &crate::kernel::StudioViewContext {
                            plugin: ctx.plugin_id.clone(),
                            id: ctx.plugin_id.clone(),
                            badge: ctx.badge.clone(),
                            detail: ctx.detail.clone(),
                            text: ctx.prompt_text.clone(),
                        },
                    ));
                }
                (!blocks.is_empty()).then(|| format!("{}\n\n", blocks.join("\n\n")))
            }
            PermissionTarget::CodeChat => self
                .active_studio_context()
                .map(|ctx| {
                    let wire = crate::kernel::format_studio_view_context(&crate::kernel::StudioViewContext {
                        plugin: ctx.id.clone(),
                        id: ctx.id.clone(),
                        badge: ctx.badge.clone(),
                        detail: ctx.detail.clone(),
                        text: ctx.prompt_text.clone(),
                    });
                    format!("{wire}\n\n")
                }),
        };
        let (text, attachments) = match target {
            PermissionTarget::Main => {
                let text = std::mem::take(&mut self.draft);
                self.set_draft("");
                (text, std::mem::take(&mut self.composer_attachments))
            }
            PermissionTarget::CodeChat => {
                let text = std::mem::take(&mut self.code_chat.draft);
                self.set_code_chat_draft("");
                (text, std::mem::take(&mut self.code_chat.attachments))
            }
        };
        QueuedPrompt { text, attachments, context }
    }

    /// Rewrite any mirrored `[AI] <server_id>:` prompt prefixes once `ssh.servers` finishes loading.
    pub fn resolve_ssh_term_server_prefixes(&mut self) {
        self.ssh.resolve_term_server_prefixes();
    }

    /// Mirror AI `ssh__*` tool calls (`ssh__exec`, `ssh__list_dir`, `ssh__read_file`,
    /// `ssh__tail_log`, `ssh__write_file`, `ssh__edit_file`, `ssh__upload`, `ssh__download`)
    /// from a transcript into the SSH terminal pane (and keep SFTP state synced) so the user sees
    /// every live AI remote operation directly inside the SSH workbench.
    pub fn mirror_ssh_blocks_to_terminal(
        &mut self,
        task_id: &str,
        blocks: &[TranscriptBlock],
    ) -> SshFollowAction {
        self.ssh
            .mirror_blocks_to_terminal(task_id, blocks, self.active_dock == ActiveDock::Ssh)
    }
}


impl AppRuntime {

    pub fn recall_prompt(&mut self, target: PermissionTarget, item: QueuedPrompt) {
        let (draft, attachments) = match target {
            PermissionTarget::Main => (&self.draft, &mut self.composer_attachments),
            PermissionTarget::CodeChat => (&self.code_chat.draft, &mut self.code_chat.attachments),
        };
        let text = if item.text.trim().is_empty() { draft.clone() }
            else if draft.trim().is_empty() { item.text }
            else { format!("{}\n{draft}", item.text) };
        for path in item.attachments {
            if !attachments.contains(&path) {
                attachments.push(path);
            }
        }
        match target {
            PermissionTarget::Main => self.set_draft(text),
            PermissionTarget::CodeChat => self.set_code_chat_draft(text),
        }
    }

    pub fn permission_task(&self, target: PermissionTarget) -> Option<&str> {
        match target {
            PermissionTarget::Main => self.active_task_id.as_deref(),
            PermissionTarget::CodeChat => self.code_chat.task_id.as_deref(),
        }
    }

    pub fn permission_mode(&self, target: PermissionTarget) -> &str {
        if let Some(id) = self.permission_task(target) {
            self.tasks.iter().find(|task| task.task_id == id)
                .and_then(|task| task.permission_mode.as_deref())
                .filter(|mode| known_permission_mode(mode))
                .unwrap_or(DEFAULT_PERMISSION_MODE)
        } else {
            match target {
                PermissionTarget::Main => self.new_chat_permission.as_str(),
                PermissionTarget::CodeChat => self.code_chat.new_chat_permission
                    .as_deref().unwrap_or(DEFAULT_PERMISSION_MODE),
            }
        }
    }

    /// Keep older in-flight list/poll replies from rolling back a saved model.
    pub fn retain_newer_generation(&self, incoming: &mut TaskItem) {
        if let Some(current) = self.tasks.iter().find(|task| task.task_id == incoming.task_id)
            && current.updated_at > incoming.updated_at
        {
            incoming.workspace.clone_from(&current.workspace);
            incoming.model.clone_from(&current.model);
            incoming.provider_name.clone_from(&current.provider_name);
            incoming.reasoning_effort.clone_from(&current.reasoning_effort);
            incoming.fast_mode = current.fast_mode;
            incoming.updated_at = current.updated_at;
        }
    }

    pub fn apply_saved_generation(&mut self, task: TaskItem) {
        if let Some(current) = self.tasks.iter_mut().find(|current| current.task_id == task.task_id) {
            if task.updated_at >= current.updated_at {
                current.model = task.model;
                current.provider_name = task.provider_name;
                current.reasoning_effort = task.reasoning_effort;
                current.fast_mode = task.fast_mode;
                current.updated_at = task.updated_at;
            }
        } else {
            self.tasks.push(task);
        }
    }

    pub fn upsert_permission_task(&mut self, task: TaskItem, saved: bool) {
        if let Some(slot) = self.tasks.iter_mut().find(|slot| slot.task_id == task.task_id) {
            if saved || slot.permission_mode.is_none() {
                slot.permission_mode = task.permission_mode;
            }
        } else if saved || self.active_task_id.as_deref() == Some(task.task_id.as_str())
            || self.code_chat.task_id.as_deref() == Some(task.task_id.as_str())
        {
            self.tasks.push(task);
        }
    }

    pub fn permission_saving(&self, target: PermissionTarget) -> bool {
        self.permission_task(target).is_some_and(|id| self.saving_permissions.contains(id))
    }

    pub fn active_task(&self) -> Option<&TaskItem> {
        let tid = self.active_task_id.as_deref()?;
        self.tasks.iter().find(|t| t.task_id == tid)
    }

    pub fn is_active_running(&self) -> bool {
        self.active_task()
            .map(|t| matches!(t.status.as_str(), "running" | "queued" | "in_progress" | "cancelling"))
            .unwrap_or(false)
    }

    pub fn any_task_running(&self) -> bool {
        self.tasks.iter().any(|t| {
            matches!(
                t.status.as_str(),
                "running" | "queued" | "in_progress" | "cancelling"
            )
        })
    }

    /// Pick the best currently running top-level task for the side AI drawer to follow live.
    /// Inside Creative/Office Studios, prioritizes running `chat` sessions (e.g. live drawing/MCP)
    /// over unrelated background code sessions.
    pub fn preferred_live_side_task_id(&self) -> Option<String> {
        let prefer_chat = matches!(
            self.active_dock,
            ActiveDock::Design
                | ActiveDock::Medical
                | ActiveDock::Nes
                | ActiveDock::Studio3D
                | ActiveDock::SoulsMod
                | ActiveDock::Word
                | ActiveDock::Excel
                | ActiveDock::Pdf
                | ActiveDock::Ppt
                | ActiveDock::Markdown
                | ActiveDock::Office
        );
        let is_live = |t: &&TaskItem| {
            matches!(t.status.as_str(), "running" | "queued" | "in_progress")
                && t.parent_task_id.is_none()
                && !matches!(t.kind.as_deref(), Some("archivist" | "observer"))
        };
        if prefer_chat {
            if let Some(t) = self
                .tasks
                .iter()
                .filter(is_live)
                .filter(|t| t.kind.as_deref() == Some("chat") || t.workspace.is_none())
                .max_by_key(|t| t.updated_at)
            {
                return Some(t.task_id.clone());
            }
        }
        self.tasks
            .iter()
            .filter(is_live)
            .max_by_key(|t| t.updated_at)
            .map(|t| t.task_id.clone())
    }

    pub fn reset_chat_history(&mut self) {
        self.events = EventIndex::default();
        self.main_stream_cursor
            .store(-1, std::sync::atomic::Ordering::Relaxed);
        self.transcript_cursor = TranscriptCursor::default();
        self.transcript_blocks = Default::default();
        self.chat_history_start = None;
        self.chat_has_more_history = false;
        self.chat_oldest_seq = None;
        self.loading_earlier_chat = false;
        self.expanded_tools = HashSet::new();
        self.tool_details = HashMap::new();
        self.pending_tool_details = HashSet::new();
        self.toggled_json_paths = HashSet::new();
        self.expanded_process = HashSet::new();
        self.select_mode = false;
        self.select_editor = text_editor::Content::new();
        self.refresh_derived_event_caches(&[]);
    }

    pub fn sync_main_stream_cursor(&self) {
        self.main_stream_cursor.store(
            self.events.cursor().unwrap_or(-1),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Reuse projected blocks on append. A server compaction or replacement
    /// requires a rebuild, even when the most recent sequence has not changed.
    fn append_main_transcript(&mut self, events: &[AgentEventItem]) {
        // If both views share this exact projection, temporarily release the
        // mirror so a normal append does not trigger a whole-history COW clone.
        let mirrored = self.code_chat.open
            && self.active_task_id.is_some()
            && self.active_task_id == self.code_chat.task_id
            && std::sync::Arc::ptr_eq(&self.transcript_blocks, &self.code_chat.blocks);
        if mirrored {
            self.code_chat.blocks = Default::default();
        }
        extend_transcript(std::sync::Arc::make_mut(&mut self.transcript_blocks),
            &mut self.transcript_cursor, events);
        if mirrored {
            self.code_chat.blocks = self.transcript_blocks.clone();
        }
    }

    pub fn apply_chat_events(&mut self, events: Vec<AgentEventItem>) -> bool {
        let next = EventIndex::new(&events);
        let Some(from) = next.changed_from(&self.events) else {
            return false;
        };
        if from == 0 {
            self.transcript_blocks = Default::default();
            self.transcript_cursor = TranscriptCursor::default();
        }
        self.append_main_transcript(&events[from..]);
        self.events = next;
        self.sync_main_stream_cursor();
        self.refresh_derived_event_caches(&events);
        true
    }

    /// Apply an incremental delta slice (`?after_seq=` or SSE) without re-hashing
    /// or re-projecting already cached history. Falls back to full `apply_chat_events`
    /// on server `reset` (e.g. after Rewind) or legacy kernels that ignore `after_seq`.
    pub fn apply_chat_events_delta(
        &mut self,
        events: Vec<AgentEventItem>,
        reset: bool,
        high_water: Option<i64>,
    ) -> bool {
        if reset {
            self.reset_chat_history();
            let changed = self.apply_chat_events(events);
            self.events.note_high_water(high_water);
            self.sync_main_stream_cursor();
            return changed || high_water.is_some();
        }
        let cur_tail = self.events.tail.unwrap_or(-1);
        // Legacy kernel fallback ONLY: older kernels ignore `?after_seq=` and return a full
        // history slice starting at/before `self.events.head` without `high_water` metadata.
        // Modern incremental deltas (`high_water.is_some()` or partial slices starting after
        // `head`) may overlap `cur_tail` when SSE and fallback polling race; filter duplicates
        // cleanly without ever wiping prior transcript history.
        let is_legacy_full_snapshot = high_water.is_none()
            && events
                .first()
                .is_some_and(|e| self.events.head.is_some_and(|h| e.seq <= h));
        if is_legacy_full_snapshot {
            let changed = self.apply_chat_events(events);
            self.events.note_high_water(high_water);
            self.sync_main_stream_cursor();
            return changed;
        }
        let fresh: Vec<AgentEventItem> = events.into_iter().filter(|e| e.seq > cur_tail).collect();
        self.events.note_high_water(high_water);
        if fresh.is_empty() {
            self.sync_main_stream_cursor();
            return false;
        }
        self.append_main_transcript(&fresh);
        self.events.extend(&fresh, high_water);
        self.sync_main_stream_cursor();
        self.merge_derived_event_caches(&fresh);
        true
    }

    /// Prepend an earlier history page loaded on demand via `before_seq` while keeping
    /// the current tail, live `high_water` cursor, and latest plan/context intact.
    pub fn prepend_earlier_chat_events(
        &mut self,
        events: Vec<AgentEventItem>,
        has_more: bool,
        oldest_seq: Option<i64>,
    ) -> usize {
        let cur_head = self.events.head;
        let older: Vec<AgentEventItem> = events
            .into_iter()
            .filter(|e| cur_head.is_none_or(|h| e.seq < h))
            .collect();
        self.chat_has_more_history = has_more;
        if let Some(seq) = oldest_seq.or_else(|| older.first().map(|e| e.seq)) {
            self.chat_oldest_seq = Some(self.chat_oldest_seq.map_or(seq, |cur| cur.min(seq)));
        }
        if older.is_empty() {
            return 0;
        }
        let mut older_blocks = Vec::new();
        let mut cursor = TranscriptCursor::default();
        extend_transcript(&mut older_blocks, &mut cursor, &older);
        let added = older_blocks.len();

        let mirrored = self.code_chat.open
            && self.active_task_id.is_some()
            && self.active_task_id == self.code_chat.task_id
            && std::sync::Arc::ptr_eq(&self.transcript_blocks, &self.code_chat.blocks);
        if mirrored {
            self.code_chat.blocks = Default::default();
        }
        let blocks = std::sync::Arc::make_mut(&mut self.transcript_blocks);
        blocks.splice(0..0, older_blocks);
        if mirrored {
            self.code_chat.blocks = self.transcript_blocks.clone();
        }
        self.events.prepend(&older);
        self.chat_history_start = Some(0);

        // Merge older changes/visuals/notes ahead of existing tail evidence without clobbering latest plan/context.
        let mut older_changes = extract_turn_changes(&older);
        for tc in std::mem::take(&mut self.cached_changes) {
            if !older_changes.iter().any(|c| c.turn == tc.turn) {
                older_changes.push(tc);
            }
        }
        self.cached_changes = older_changes;

        let tid = self.active_task_id.as_deref().unwrap_or("");
        let mut older_visuals = extract_visual_evidence(&older, tid);
        for v in std::mem::take(&mut self.cached_visuals) {
            if !older_visuals.iter().any(|o| o.task_id == v.task_id && o.artifact_id == v.artifact_id) {
                older_visuals.push(v);
            }
        }
        self.cached_visuals = older_visuals;

        let mut older_notes = extract_note_proposals(&older);
        for n in std::mem::take(&mut self.cached_notes) {
            if !older_notes.iter().any(|o| o.call_id == n.call_id) {
                older_notes.push(n);
            }
        }
        self.cached_notes = older_notes;

        // New page responses already include the entire session. For a legacy
        // endpoint, merge only the strictly older events, in chronological order.
        if !self.events.has_session_metrics && let Some(prefix) = extract_context_usage(&older) {
            self.cached_context = Some(match self.cached_context {
                Some(tail) => merge_context_usage(Some(prefix), tail),
                None => prefix,
            });
        }
        if self.cached_plan.is_empty() {
            self.cached_plan = extract_latest_plan(&older);
        }
        if self.select_mode {
            self.sync_select_editor();
        }
        added
    }

    fn refresh_derived_event_caches(&mut self, events: &[AgentEventItem]) {
        self.cached_changes = extract_turn_changes(events);
        self.cached_approvals = extract_pending_approvals(events);
        self.cached_plan = extract_latest_plan(events);
        self.cached_notes = extract_note_proposals(events);
        self.cached_context = extract_context_usage(events);
        let tid = self.active_task_id.as_deref().unwrap_or("");
        self.cached_visuals = extract_visual_evidence(events, tid);
        if self.select_mode {
            self.sync_select_editor();
        }
    }

    fn merge_derived_event_caches(&mut self, delta: &[AgentEventItem]) {
        merge_transcript_evidence(
            delta, self.transcript_cursor.turn, self.active_task_id.as_deref().unwrap_or_default(),
            &mut self.cached_changes, &mut self.cached_approvals, &mut self.cached_plan, &mut self.cached_visuals,
        );

        // 4. Project note proposals
        for note in extract_note_proposals(delta) {
            if !self.cached_notes.iter().any(|n| n.call_id == note.call_id) {
                self.cached_notes.push(note);
            }
        }

        // 5. Context usage & cost accumulation
        if let Some(delta_ctx) = extract_context_usage(delta) {
            self.cached_context = Some(merge_context_usage(self.cached_context, delta_ctx));
        }


        if self.select_mode {
            self.sync_select_editor();
        }
    }

    pub fn sync_select_editor(&mut self) {
        let mut buf = String::new();
        for blk in self.transcript_blocks.iter() {
            match blk {
                TranscriptBlock::User { text, .. } => {
                    buf.push_str("【用户】\n");
                    buf.push_str(text);
                    buf.push_str("\n\n");
                }
                TranscriptBlock::Assistant { text, .. } if !text.trim().is_empty() => {
                    buf.push_str("【QuickAgent】\n");
                    buf.push_str(text);
                    buf.push_str("\n\n");
                }
                TranscriptBlock::Tool {
                    meta,
                    name,
                    result_preview,
                    ..
                } if !result_preview.is_empty() => {
                    buf.push_str(&format!("[工具: {} ({name})]\n{result_preview}\n\n", meta.title));
                }
                _ => {}
            }
        }
        self.select_editor = text_editor::Content::with_text(&buf);
    }

    pub fn composer_task(&self, target: PermissionTarget) -> Option<&TaskItem> {
        let id = self.permission_task(target)?;
        self.tasks.iter().find(|task| task.task_id == id)
    }

    pub fn composer_generation(&self, target: PermissionTarget) -> ChatGeneration {
        let mut pick = if self.permission_task(target).is_some() {
            let Some(task) = self.composer_task(target) else { return ChatGeneration::default(); };
            ChatGeneration {
                provider: task.provider_name.clone().unwrap_or_default(),
                model: task.model.clone(),
                effort: task.reasoning_effort.clone().unwrap_or_default(),
                fast: task.fast_mode,
            }
        } else if let Some(summary) = &self.settings_summary {
            ChatGeneration {
                provider: summary.orchestrator_provider.clone(),
                model: summary.orchestrator_model.clone(),
                effort: summary.reasoning_effort.clone(),
                fast: summary.fast_mode,
            }
        } else {
            return ChatGeneration::default();
        };
        if let Some(option) = self.generation_capability(&pick) {
            pick.provider = option.provider_id.clone();
            pick.effort = resolve_effort(
                Some(&pick.effort), &option.reasoning_efforts, option.default_effort.as_deref(),
            );
            pick.fast &= option.fast_mode;
        }
        pick
    }

    pub fn generation_capability(&self, pick: &ChatGeneration) -> Option<&ModelOption> {
        let mut matches = self.settings_summary.as_ref()?.models.iter().filter(|option| {
            option.model_id == pick.model
                && (pick.provider.is_empty() || option.provider_id == pick.provider)
        });
        let first = matches.next()?;
        (matches.next().is_none()).then_some(first)
    }

    /// Resuming a saved conversation lets the kernel use its stored configuration.
    /// The first send carries the draft selection even if saving defaults is still in flight.
    pub fn new_turn_generation(&self, target: PermissionTarget) -> Option<ChatGeneration> {
        if self.permission_task(target).is_none() {
            return self.settings_summary.as_ref().map(|_| self.composer_generation(target));
        }
        self.composer_task(target)
            .filter(|task| task.status == "draft" && !task.model.is_empty())
            .map(|_| self.composer_generation(target))
    }

    pub fn model_saving(&self, target: PermissionTarget) -> bool {
        self.permission_task(target).is_some_and(|id| self.saving_models.contains(id))
    }

    /// Resolve the Observer's active `(provider, model)` (falling back to main orchestrator model)
    /// and its valid reasoning effort strictly against that model's declared capabilities.
    pub fn resolved_observer_model_and_effort(&self) -> (String, String, bool, String) {
        let cfg = self.observer.state.as_ref().map(|s| &s.config);
        let explicit_p = cfg
            .and_then(|c| c.provider.as_deref())
            .filter(|s| !s.trim().is_empty());
        let explicit_m = cfg
            .and_then(|c| c.model.as_deref())
            .filter(|s| !s.trim().is_empty());
        let is_follow_main = explicit_m.is_none();
        let (prov, model) = if let Some(m) = explicit_m {
            (explicit_p.unwrap_or("").to_owned(), m.to_owned())
        } else {
            let main = self.composer_generation(PermissionTarget::Main);
            (main.provider, main.model)
        };
        let eff_raw = cfg
            .and_then(|c| c.reasoning_effort.as_deref())
            .filter(|s| !s.trim().is_empty());
        let main = is_follow_main.then(|| self.composer_generation(PermissionTarget::Main));
        let effort = if let Some(opt) = self
            .settings_summary
            .as_ref()
            .and_then(|s| s.find_model(&prov, &model))
        {
            resolve_effort(
                eff_raw.or_else(|| main.as_ref().map(|pick| pick.effort.as_str())),
                &opt.reasoning_efforts,
                opt.default_effort.as_deref(),
            )
        } else {
            eff_raw.unwrap_or("").to_owned()
        };
        (prov, model, is_follow_main, effort)
    }

    pub fn set_code_chat_draft(&mut self, text: impl Into<String>) {
        let s = text.into();
        self.code_chat.draft_editor = text_editor::Content::with_text(&s);
        self.code_chat.draft = s;
    }

    /// True when the active session is a normal user session that can bind a Blueprint Observer.
    pub fn can_observe_active_task(&self) -> bool {
        if self.hero_mode {
            return false;
        }
        let Some(task) = self.active_task() else {
            return false;
        };
        let title = task.title.as_deref().unwrap_or("");
        !title.starts_with("[观察者]")
    }

    /// Whether the loaded Observer state indicates the Observer is actively engaged on this session
    /// (global switch enabled with linked observer, active autonomous goal, or observer currently running).
    pub fn observer_session_is_active(obs: &ObserverStateResponse) -> bool {
        obs.link.goal.enabled
            || obs.observer_status == "running"
            || (obs.config.enabled && obs.link.observer_task_id.is_some())
    }

    /// Whether the Blueprint Observer is switched ON for the currently active session (`watched_task_id`).
    pub fn observer_enabled_for_active(&self) -> bool {
        if !self.can_observe_active_task() {
            return false;
        }
        let Some(tid) = self.active_task_id.as_deref() else {
            return false;
        };
        if let Some(&explicit) = self.observer.enabled_sessions.get(tid) {
            return explicit;
        }
        self.observer
            .state
            .as_ref()
            .map(Self::observer_session_is_active)
            .unwrap_or(false)
    }

    /// Active `draft_next` / `need_user` ghost suggestion for the main composer when idle.
    pub fn active_observer_ghost(&self) -> Option<&ObserverSuggestion> {
        if self.is_active_running() {
            return None;
        }
        let obs = self.observer.state.as_ref()?;
        let sug = obs.link.latest_suggestion.as_ref()?;
        if !sug.should_interject || sug.interject.trim().is_empty() {
            return None;
        }
        if !matches!(sug.action.as_str(), "draft_next" | "need_user") {
            return None;
        }
        if obs.link.dismissed_suggestion_ids.iter().any(|id| id == &sug.id) {
            return None;
        }
        Some(sug)
    }

    pub fn observer_is_running(&self) -> bool {
        if self.observer.sending {
            return true;
        }
        if self.observer.state.as_ref().is_some_and(|s| {
            matches!(
                s.observer_status.as_str(),
                "running" | "queued" | "in_progress"
            )
        }) {
            return true;
        }
        let Some(obs_tid) = self
            .observer
            .state
            .as_ref()
            .and_then(|s| s.link.observer_task_id.as_deref())
        else {
            return false;
        };
        self.tasks
            .iter()
            .find(|t| t.task_id == obs_tid)
            .map(|t| t.is_running())
            .unwrap_or(false)
    }

    pub fn effective_download_dir(&self) -> std::path::PathBuf {
        let configured = self.download_dir.trim();
        crate::kernel::effective_download_dir((!configured.is_empty()).then_some(configured))
    }

    pub fn push_toast(&mut self, text: impl Into<String>, is_error: bool) -> u64 {
        self.push_toast_with_dir(text, is_error, None)
    }

    pub fn push_toast_with_dir(
        &mut self,
        text: impl Into<String>,
        is_error: bool,
        open_dir: Option<std::path::PathBuf>,
    ) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastNotice {
            id,
            text: text.into(),
            is_error,
            open_dir,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        id
    }

    pub fn workspace_columns(&self) -> WorkspaceColumns {
        let home = self.active_dock == ActiveDock::Home;
        let collapsed = home && self.sidebar_collapsed && !self.editor_overview;
        let inspector = home && (self.editor_overview || (!self.hero_mode && self.right_open));
        let companion = self.supports_code_chat_dock() && self.code_chat.open;
        WorkspaceColumns::fit(
            self.window_width,
            if collapsed { COLLAPSED_WIDTH } else { 0.0 },
            (home && !collapsed).then_some(self.sidebar_width),
            if inspector {
                Some(self.right_panel_width)
            } else if companion {
                Some(self.right_panel_width.max(MIN_COMPANION_WIDTH))
            } else {
                None
            },
            self.prefer_left_panel,
        )
    }

    /// The chat and editor keep a stable layout width when the visible column becomes a sliver.
    pub fn center_content_width(&self) -> f32 {
        let columns = self.workspace_columns();
        if self.editor_overview && self.active_dock == ActiveDock::Home {
            return (columns.right.max(MIN_INSPECTOR_WIDTH) - 52.0).max(200.0);
        }
        let avail = (columns.center.max(MIN_CENTER_LAYOUT) - 64.0).min(860.0);
        (avail / 8.0).floor() * 8.0
    }

    pub fn switchable_session(&self) -> Option<&TaskItem> {
        let task = self.active_task()?;
        (self.sidebar_mode == SidebarMode::Code
            && !self.hero_mode
            && !task.is_chat()
            && matches!(task.kind.as_deref(), None | Some("" | "code"))
            && task.parent_task_id.as_deref().unwrap_or_default().is_empty()
            && task
                .workspace
                .as_deref()
                .is_some_and(|ws| !ws.trim().is_empty()))
        .then_some(task)
    }

    pub fn switch_blocked(&self) -> bool {
        self.switching_project.is_some()
            || self.loading_task
            || self.sending
            || self.is_active_running()
            || self.active_task().is_some_and(|t| t.awaiting_approval)
            || (self.code_chat.task_id == self.active_task_id && self.code_chat.sending)
    }

    pub fn valid_switch(&self, change: &SessionSwitch) -> bool {
        !self.switch_blocked()
            && self.switchable_session().is_some_and(|task| {
                task.task_id == change.task_id && task.workspace.as_ref() == Some(&change.old_path)
            })
            && !change.target_path.trim().is_empty()
            && !same_workspace_path(&change.old_path, &change.target_path)
            && self.projects.iter().any(|p| p.path == change.target_path)
    }
}

#[cfg(test)]
mod observer_state_tests {
    use super::*;

    #[test]
    fn observer_session_is_active_for_goal_and_running_status() {
        let mut obs = ObserverStateResponse::default();
        obs.config.enabled = false;
        obs.link.watched_task_id = "task_main_1".to_owned();
        obs.link.observer_task_id = Some("task_obs_1".to_owned());
        assert!(!AppRuntime::observer_session_is_active(&obs));

        obs.link.goal.enabled = true;
        obs.link.goal.status = "active".to_owned();
        assert!(AppRuntime::observer_session_is_active(&obs));

        obs.link.goal.enabled = false;
        obs.observer_status = "running".to_owned();
        assert!(AppRuntime::observer_session_is_active(&obs));

        obs.observer_status = "completed".to_owned();
        obs.config.enabled = true;
        assert!(AppRuntime::observer_session_is_active(&obs));
    }

    #[test]
    fn settings_draft_observer_config_load_and_reset() {
        let mut draft = SettingsDraftState::default();
        let cfg = ObserverConfig {
            enabled: true,
            auto_inspect: true,
            auto_apply_blueprint: false,
            provider: Some("deepseek-design".to_owned()),
            model: Some("deepseek-v4.1-flash-1214".to_owned()),
            reasoning_effort: Some("high".to_owned()),
            fast_mode: true,
        };
        draft.load_observer_config(&cfg);
        assert!(draft.observer_config_loaded);
        assert!(!draft.observer_dirty);
        assert_eq!(draft.observer_provider, "deepseek-design");
        assert_eq!(draft.observer_model, "deepseek-v4.1-flash-1214");
        assert_eq!(draft.observer_effort, "high");
        assert!(draft.observer_fast_mode);

        draft.observer_model = "other".to_owned();
        draft.observer_fast_mode = false;
        draft.observer_dirty = true;
        draft.reset_observer_from_saved();
        assert!(!draft.observer_dirty);
        assert_eq!(draft.observer_model, "deepseek-v4.1-flash-1214");
        assert!(draft.observer_fast_mode);
    }
}


//! Sub-domain workbench & overlay state structs.

use super::*;
use crate::kernel::*;
use iced::widget::text_editor;

// =========================================================================
// SUB-STATES FOR WORKBENCHES & MODALS
// =========================================================================

#[derive(Default)]
pub struct BlueprintAgentState {
    pub open: bool,
    pub task_id: Option<String>,
    pub blocks: Vec<TranscriptBlock>,
    pub draft: String,
    pub sending: bool,
    pub running: bool,
}

#[derive(Default)]
pub struct BlueprintUiState {
    pub tab: Option<BlueprintTab>,
    pub summary: Option<BlueprintStateSummary>,
    pub kg: Option<BlueprintKgResponse>,
    pub workspace_root: String,
    pub view_kg_mode: bool,
    pub active_namespace: String,
    pub active_graph_id: String,
    pub selected_node_id: Option<String>,
    pub highlight_turn: Option<FlowBlueprintHighlight>,
    pub highlight_enabled: bool,
    pub node_source: String,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub inspector_mode: BlueprintInspectorMode,
    pub scope_query: String,
    pub scope_namespace: String,
    pub impact_report: String,
    pub impact_loading: bool,
    pub entity_id: String,
    pub entity_name: String,
    pub entity_kind: String,
    pub entity_file: String,
    pub entity_summary: String,
    pub edge_source: String,
    pub edge_target: String,
    pub edge_relation: String,
    pub pb_id: String,
    pub pb_title: String,
    pub pb_trigger: String,
    pub pb_summary: String,
    pub pb_code: String,
    pub selected_module_ns: Option<String>,
    pub module_ns: String,
    pub module_code: String,
    pub module_editor: text_editor::Content,
    pub module_error: String,
    pub module_saving: bool,
    pub inbox_filter: String,
    pub agent: BlueprintAgentState,
    pub new_graph_title: String,
    pub loading: bool,
    pub status_banner: String,
}

#[derive(Default)]
pub struct GitUiState {
    pub tab: Option<GitTab>,
    pub workspace: String,
    pub snapshot: Option<GitSnapshot>,
    pub repo_files: Vec<String>,
    pub filter: String,
    pub commit_message: String,
    pub selected_commit: Option<GitCommitDetail>,
    pub selection_revision: u64,
    pub active_diff_title: String,
    pub active_diff_text: String,
    pub active_file_path: String,
    pub active_file_text: String,
    pub active_file_editor: text_editor::Content,
    pub active_file_version: String,
    pub active_file_dirty: bool,
    pub active_file_saving: bool,
    pub active_file_image: Option<std::path::PathBuf>,
    pub active_file_is_svg: bool,
    pub loading: bool,
}

impl GitUiState {
    pub fn close_diff(&mut self) {
        self.selection_revision = self.selection_revision.wrapping_add(1);
        self.active_diff_title.clear();
        self.active_diff_text.clear();
    }
}

#[derive(Default)]
pub struct DailyReportUiState {
    pub tab: Option<DailyReportTab>,
    pub snapshot: Option<DailyReportSnapshot>,
    pub calendar_month: String,
    pub draft_date: String,
    pub draft_project: String,
    pub project_picker_open: bool,
    pub project_filter: String,
    pub draft_work: String,
    pub work_editor: text_editor::Content,
    pub draft_problems: String,
    pub problems_editor: text_editor::Content,
    pub draft_remark: String,
    pub remark_editor: text_editor::Content,
    pub draft_overtime: u32,
    pub draft_leave: u32,
    pub draft_reimbursement: String,
    pub draft_reimbursement_reason: String,
    pub draft_report_id: Option<String>,
    pub guide_text: String,
    pub guide_editor: text_editor::Content,
    pub guide_dirty: bool,
    pub auth_url: String,
    pub auth_user: String,
    pub auth_pass: String,
    pub auth_token: String,
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowBlueprintHighlight {
    pub task_id: String,
    pub turn: usize,
}

#[derive(Default)]
pub struct FlowUiState {
    pub frames: Vec<TaskFrameItem>,
    pub task_id: Option<String>,
    pub turn_statuses: Vec<BlueprintTurnStatus>,
    pub turn_status_error: Option<String>,
    pub selected_turn: Option<usize>,
    pub selected_frame_id: Option<String>,
    pub loading: bool,
}

#[derive(Default)]
pub struct ObserverUiState {
    pub open: bool,
    pub state: Option<ObserverStateResponse>,
    pub blocks: Vec<TranscriptBlock>,
    pub cached_context: Option<ContextUsageSummary>,
    pub draft: String,
    pub loading: bool,
    pub sending: bool,
    pub model_menu_open: bool,
    /// Per-session explicit toggle state keyed by `watched_task_id`.
    pub enabled_sessions: std::collections::HashMap<String, bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodeChatScope {
    #[default]
    All,
    CurrentApp,
    Workspace,
    Chat,
}

#[derive(Debug, Clone)]
pub struct StudioContextTag {
    pub id: String,
    pub badge: String,
    pub detail: String,
    pub prompt_text: String,
}

#[derive(Clone, Debug, Default)]
pub struct EditableProvider {
    pub id: String,
    pub display_name: String,
    pub url: String,
    pub api_type: String,
    pub api_key_input: String,
    pub has_api_key: bool,
    pub preset_vendor: String,
    pub cost_multiplier_input: String,
    pub models: Vec<String>,
    pub model_discovery: ModelDiscovery,
    pub model_filter: String,
    pub model_page: usize,
    pub manual_model: String,
}

#[derive(Clone, Debug, Default)]
pub enum ModelDiscovery {
    #[default]
    Idle,
    Loading(u64),
    Ready(Vec<String>),
    Failed(String),
}

impl EditableProvider {
    pub fn invalidate_model_discovery(&mut self) {
        self.model_discovery = ModelDiscovery::Idle;
        self.model_filter.clear();
        self.model_page = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialPickerSlot {
    VisualProvider,
    VisualModel,
    DelegateProvider,
    DelegateModel,
    BlueprintArchivistProvider,
    BlueprintArchivistModel,
    ObserverProvider,
    ObserverModel,
    HermitCrabTeacherProvider,
    HermitCrabTeacherModel,
}

#[derive(Default)]
pub struct SettingsDraftState {
    pub dirty: bool,
    pub saving: bool,
    pub bash_path: String,
    pub pwsh_path: String,
    pub web_search_provider: String,
    pub visual_provider: String,
    pub visual_model: String,
    pub delegate_provider: String,
    pub delegate_model: String,
    pub blueprint_archivist_provider: String,
    pub blueprint_archivist_model: String,
    pub blueprint_archivist_effort: String,
    pub blueprint_archivist_mode: String,
    pub hermitcrab_teacher_provider: String,
    pub hermitcrab_teacher_model: String,
    pub hermitcrab_teacher_mode: String,
    pub observer_provider: String,
    pub observer_model: String,
    pub observer_effort: String,
    pub observer_fast_mode: bool,
    pub observer_config_loaded: bool,
    pub observer_dirty: bool,
    pub saved_observer_config: Option<ObserverConfig>,
    pub special_picker_open: Option<SpecialPickerSlot>,
    pub special_picker_filter: String,
    pub providers: Vec<EditableProvider>,
    pub editing_provider_idx: Option<usize>,
    pub model_request_id: u64,
}

impl SettingsDraftState {
    pub fn load_from(&mut self, fs: &FullSettingsData) {
        self.dirty = false;
        self.saving = false;
        self.bash_path = fs.bash_path.clone();
        self.pwsh_path = fs.pwsh_path.clone();
        self.web_search_provider = fs.web_search_provider.clone();
        self.visual_provider = fs.visual_provider.clone();
        self.visual_model = fs.visual_model.clone();
        self.delegate_provider = fs.delegate_provider.clone();
        self.delegate_model = fs.delegate_model.clone();
        self.blueprint_archivist_provider = fs.blueprint_archivist_provider.clone();
        self.blueprint_archivist_model = fs.blueprint_archivist_model.clone();
        self.blueprint_archivist_effort = fs.blueprint_archivist_effort.clone();
        self.blueprint_archivist_mode = if fs.blueprint_archivist_mode.trim().is_empty() {
            "existing_only".to_owned()
        } else {
            fs.blueprint_archivist_mode.clone()
        };
        self.hermitcrab_teacher_provider = fs.hermitcrab_teacher_provider.clone();
        self.hermitcrab_teacher_model = fs.hermitcrab_teacher_model.clone();
        self.hermitcrab_teacher_mode = if fs.hermitcrab_teacher_mode.trim().is_empty() {
            "ask_when_uncertain".to_owned()
        } else {
            fs.hermitcrab_teacher_mode.clone()
        };
        self.reset_observer_from_saved();
        self.special_picker_open = None;
        self.special_picker_filter.clear();
        self.providers = fs
            .providers
            .iter()
            .map(|p| {
                let mult = if (p.cost_multiplier - 1.0).abs() < 1e-6 || p.cost_multiplier <= 0.0 {
                    String::new()
                } else {
                    format!("{}", p.cost_multiplier)
                };
                let vendor = p
                    .explicit_preset_vendor
                    .clone()
                    .or_else(|| p.preset_vendor.clone())
                    .unwrap_or_default();
                EditableProvider {
                    id: p.id.clone(),
                    display_name: p.display_name.clone(),
                    url: p.url.clone(),
                    api_type: p.api_type.clone(),
                    api_key_input: String::new(),
                    has_api_key: p.has_api_key,
                    preset_vendor: vendor,
                    cost_multiplier_input: mult,
                    models: p.models.clone(),
                    ..EditableProvider::default()
                }
            })
            .collect();
        self.editing_provider_idx = None;
    }

    pub fn load_observer_config(&mut self, cfg: &ObserverConfig) {
        self.saved_observer_config = Some(cfg.clone());
        self.observer_config_loaded = true;
        self.observer_dirty = false;
        self.observer_provider = cfg.provider.clone().unwrap_or_default();
        self.observer_model = cfg.model.clone().unwrap_or_default();
        self.observer_effort = cfg.reasoning_effort.clone().unwrap_or_default();
        self.observer_fast_mode = cfg.fast_mode;
    }

    pub fn reset_observer_from_saved(&mut self) {
        self.observer_dirty = false;
        if let Some(cfg) = self.saved_observer_config.clone() {
            self.observer_provider = cfg.provider.unwrap_or_default();
            self.observer_model = cfg.model.unwrap_or_default();
            self.observer_effort = cfg.reasoning_effort.unwrap_or_default();
            self.observer_fast_mode = cfg.fast_mode;
        }
    }
}

#[derive(Clone, Debug)]
pub struct LightboxItem {
    pub title: String,
    pub subtitle: String,
    pub path: std::path::PathBuf,
    pub task_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LightboxState {
    pub items: Vec<LightboxItem>,
    pub index: usize,
    pub zoom: f32,
}

#[derive(Clone, Debug, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        latest_version: String,
    },
    Available(crate::kernel::UpdateReleaseInfo),
    Installing {
        release: crate::kernel::UpdateReleaseInfo,
        progress: crate::kernel::UpdateDownloadProgress,
    },
    Error(String),
}

#[derive(Clone, Debug)]
pub struct AppUpdateState {
    pub auto_check: bool,
    pub source_url: String,
    pub skipped_version: Option<String>,
    pub status: UpdateStatus,
    pub install_target: Option<crate::kernel::InstallTargetInfo>,
    pub last_error: Option<String>,
}

impl Default for AppUpdateState {
    fn default() -> Self {
        Self {
            auto_check: true,
            source_url: String::new(),
            skipped_version: None,
            status: UpdateStatus::Idle,
            install_target: None,
            last_error: None,
        }
    }
}

impl AppUpdateState {
    pub fn has_pending_badge(&self) -> bool {
        matches!(
            &self.status,
            UpdateStatus::Available(info)
                if self.skipped_version.as_deref() != Some(info.version.as_str())
        )
    }

    pub fn is_installing(&self) -> bool {
        matches!(self.status, UpdateStatus::Installing { .. })
    }

    pub fn pending_version(&self) -> Option<&str> {
        match &self.status {
            UpdateStatus::Available(info)
                if self.skipped_version.as_deref() != Some(info.version.as_str()) =>
            {
                Some(info.version.as_str())
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkillsHubTab {
    #[default]
    Installed,
    Market,
    Plugins,
    Runtime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillHubSelection {
    Skill(String),
    Market(String),
    Package(String),
    Mcp(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkillScopeFilter {
    #[default]
    All,
    Global,
    Project,
    External,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkillInstallTarget {
    #[default]
    Global,
    Project,
}

impl SkillInstallTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Project => "project",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SkillMarketUiState {
    pub tab: SkillsHubTab,
    pub scope_filter: SkillScopeFilter,
    pub install_target: SkillInstallTarget,
    pub installed_skills: Vec<crate::kernel::InstalledSkillEntry>,
    pub global_root: String,
    pub expanded_preview: Option<String>,
    pub selected: Option<SkillHubSelection>,
    pub query: String,
    pub add_panel_open: bool,
    pub sources: Vec<crate::kernel::SkillMarketSource>,
    pub active_source_id: String,
    pub market_items: Vec<crate::kernel::MarketSkillItem>,
    pub market_loading: bool,
    pub market_error: Option<String>,
    pub market_query: String,
    pub installing_slug: Option<String>,
    pub add_source_open: bool,
    pub new_source_name: String,
    pub new_source_url: String,
    pub new_source_branch: String,
}

#[derive(Default)]
pub struct ShellSetupUiState {
    pub manual_open: bool,
    pub manual_path: String,
    pub busy: bool,
    pub log_text: String,
    pub error: String,
}

#[derive(Default)]
pub struct SkillWorkbenchState {
    pub query: String,
    pub selected_task_id: Option<String>,
    pub loading_programs: bool,
    pub load_error: String,
    pub programs: Vec<(usize, String)>,
    pub selected_turn_idx: usize,
    pub drafts: Vec<WorkflowDraftItem>,
    pub active_draft_id: Option<String>,
    pub draft_files: Vec<WorkflowDraftFile>,
    pub selected_file_path: Option<String>,
    pub code_tab: SkillCodeTab,
    pub creating_draft: bool,
}

#[derive(Default)]
pub struct TranscriptEvidence {
    pub changes: Vec<TurnChangeSummary>,
    pub approvals: Vec<PendingApproval>,
    pub plan: Vec<PlanStepItem>,
    pub visuals: Vec<VisualEvidenceItem>,
}

impl TranscriptEvidence {
    fn from_events(events: &[AgentEventItem], task_id: &str) -> Self {
        Self {
            changes: extract_turn_changes(events),
            approvals: extract_pending_approvals(events),
            plan: extract_latest_plan(events),
            visuals: extract_visual_evidence(events, task_id),
        }
    }
}

pub(super) fn merge_transcript_evidence(
    delta: &[AgentEventItem], turn: usize, task_id: &str,
    changes: &mut Vec<TurnChangeSummary>, approvals: &mut Vec<PendingApproval>,
    plan_steps: &mut Vec<PlanStepItem>, visuals: &mut Vec<VisualEvidenceItem>,
) {
    // 1. Per-turn file changes
    let has_changes = delta.iter().any(|ev| {
        matches!(
            ev.event_type.as_str(),
            "workspace/changes" | "changes/updated" | "turn/changes"
        )
    });
    if has_changes {
        let mut by_turn: std::collections::BTreeMap<usize, TurnChangeSummary> = changes
            .drain(..)
            .map(|c| (c.turn, c))
            .collect();
        let mut current_turn = turn.max(1);
        for ev in delta {
            if ev.event_type == "turn/start" || ev.event_type == "user/message" {
                if let Some(t) = ev.data["turn"].as_u64() {
                    current_turn = (t as usize).max(1);
                }
            }
            if matches!(
                ev.event_type.as_str(),
                "workspace/changes" | "changes/updated" | "turn/changes"
            ) {
                let turn = ev.data["turn"]
                    .as_u64()
                    .map(|v| (v as usize).max(1))
                    .unwrap_or(current_turn);
                if let Some(arr) = ev.data["files"].as_array() {
                    let files: Vec<_> = arr
                        .iter()
                        .filter_map(|file| {
                            let path = file["path"].as_str()?;
                            recorded_change_is_visible(path).then(|| FileChangeEntry {
                                path: path.to_owned(),
                                added: file["added"].as_u64().unwrap_or(0) as usize,
                                deleted: file["deleted"].as_u64().unwrap_or(0) as usize,
                                reverted: file["reverted"].as_bool().unwrap_or(false),
                            })
                        })
                        .collect();
                    if files.is_empty() {
                        by_turn.remove(&turn);
                    } else {
                        let undo_available = ev.data["undo_available"].as_bool().unwrap_or(false);
                        by_turn.insert(
                            turn,
                            TurnChangeSummary {
                                turn,
                                files,
                                undo_available,
                            },
                        );
                    }
                }
            }
        }
        *changes = by_turn.into_values().collect();
    }

    // 2. Pending approvals
    let decided: HashSet<&str> = delta
        .iter()
        .filter(|e| e.event_type == "approval/decision")
        .filter_map(|e| e.data["call_id"].as_str())
        .collect();
    if !decided.is_empty() {
        approvals
            .retain(|a| !decided.contains(a.call_id.as_str()));
    }
    for req in extract_pending_approvals(delta) {
        if !approvals
            .iter()
            .any(|a| a.call_id == req.call_id)
        {
            approvals.push(req);
        }
    }

    // 3. Plan steps (scoped to current turn; a fresh turn/start clears stale completed plans)
    let saw_turn_start = delta.iter().any(|ev| ev.event_type == "turn/start");
    let plan = extract_latest_plan(delta);
    if !plan.is_empty() {
        *plan_steps = plan;
    } else if saw_turn_start {
        plan_steps.clear();
    }

    // 6. Visual evidence thumbnails
    for item in extract_visual_evidence(delta, task_id) {
        let exists = visuals.iter().any(|v| {
            v.task_id == item.task_id
                && v.artifact_id == item.artifact_id
                && v.call_id == item.call_id
        });
        if !exists {
            visuals.push(item);
        }
    }
}

#[derive(Default)]
pub struct CodeChatDockState {
    pub events: EventIndex,
    pub transcript_cursor: TranscriptCursor,
    pub open: bool,
    pub mode: Option<SidebarMode>,
    pub task_id: Option<String>,
    pub blocks: std::sync::Arc<Vec<TranscriptBlock>>,
    pub cached_context: Option<ContextUsageSummary>,
    pub evidence: TranscriptEvidence,
    pub expanded_process: HashSet<i64>,
    pub expanded_tools: HashSet<i64>,
    pub tool_details: HashMap<i64, CompactText>,
    pub pending_tool_details: HashSet<i64>,
    pub toggled_json_paths: HashSet<String>,
    pub plan_expanded: Option<bool>,
    pub history_start: Option<usize>,
    pub disclosure_revision: u64,
    pub draft: String,
    pub draft_editor: text_editor::Content,
    pub attachments: Vec<String>,
    pub file_suggestions: Vec<String>,
    pub session_drafts: HashMap<MainDraftKey, ComposerDraft>,
    pub new_draft_generation: u64,
    pub perm_menu_open: bool,
    pub model_menu_open: bool,
    pub sending: bool,
    pub sessions_open: bool,
    pub session_scope: CodeChatScope,
    pub session_query: String,
    pub dismissed_context_id: Option<String>,
    pub new_chat_permission: Option<String>,
}

impl CodeChatDockState {
    pub fn reset_history(&mut self) {
        self.events = EventIndex::default();
        self.transcript_cursor = TranscriptCursor::default();
        self.blocks = Default::default();
        self.cached_context = None;
        self.evidence = TranscriptEvidence::default();
        self.clear_transcript_disclosures();
    }

    pub(super) fn clear_transcript_disclosures(&mut self) {
        self.expanded_process.clear();
        self.expanded_tools.clear();
        self.tool_details = HashMap::new();
        self.pending_tool_details.clear();
        self.toggled_json_paths.clear();
        self.plan_expanded = None;
        self.history_start = None;
        self.disclosure_revision = self.disclosure_revision.wrapping_add(1);
    }

    pub fn history_start(&self) -> usize {
        let end = self.blocks.len();
        self.history_start.filter(|&start| start <= end)
            .unwrap_or_else(|| earlier_chat_start(&self.blocks, end, 80))
    }

    pub fn apply_events(&mut self, events: Vec<AgentEventItem>) -> bool {
        let next = EventIndex::new(&events);
        let Some(from) = next.changed_from(&self.events) else {
            return false;
        };
        if from == 0 {
            self.blocks = Default::default();
            self.transcript_cursor = TranscriptCursor::default();
            self.clear_transcript_disclosures();
        }
        super::transcript::extend_transcript(std::sync::Arc::make_mut(&mut self.blocks), &mut self.transcript_cursor, &events[from..]);
        self.cached_context = extract_context_usage(&events);
        self.evidence = TranscriptEvidence::from_events(&events, self.task_id.as_deref().unwrap_or_default());
        self.events = next;
        true
    }

    pub fn apply_events_delta(
        &mut self,
        events: Vec<AgentEventItem>,
        reset: bool,
        high_water: Option<i64>,
    ) -> bool {
        if reset {
            self.reset_history();
            let changed = self.apply_events(events);
            self.events.note_high_water(high_water);
            return changed || high_water.is_some();
        }
        let cur_tail = self.events.tail.unwrap_or(-1);
        // Legacy kernel fallback ONLY: older kernels ignore `?after_seq=` and return a full
        // history slice starting at/before `self.events.head` without `high_water` metadata.
        let is_legacy_full_snapshot = high_water.is_none()
            && events
                .first()
                .is_some_and(|e| self.events.head.is_some_and(|h| e.seq <= h));
        if is_legacy_full_snapshot {
            let changed = self.apply_events(events);
            self.events.note_high_water(high_water);
            return changed;
        }
        let fresh: Vec<AgentEventItem> = events.into_iter().filter(|e| e.seq > cur_tail).collect();
        self.events.note_high_water(high_water);
        if fresh.is_empty() {
            return false;
        }
        super::transcript::extend_transcript(std::sync::Arc::make_mut(&mut self.blocks), &mut self.transcript_cursor, &fresh);
        self.events.extend(&fresh, high_water);
        merge_transcript_evidence(
            &fresh, self.transcript_cursor.turn, self.task_id.as_deref().unwrap_or_default(),
            &mut self.evidence.changes, &mut self.evidence.approvals, &mut self.evidence.plan,
            &mut self.evidence.visuals,
        );
        if let Some(delta_ctx) = extract_context_usage(&fresh) {
            self.cached_context = Some(merge_context_usage(self.cached_context, delta_ctx));
        }
        true
    }
}

pub fn vertical_split(ratio: f32) -> iced::widget::pane_grid::State<bool> {
    use iced::widget::pane_grid::{Axis, Configuration, State};
    State::with_configuration(Configuration::Split {
        axis: Axis::Horizontal,
        ratio,
        a: Box::new(Configuration::Pane(true)),
        b: Box::new(Configuration::Pane(false)),
    })
}

/// Non-visible inspectors own their tabs (including edits and undo history), not copies.
pub struct SessionInspector {
    open: bool,
    mode: InspectorTab,
    tabs: Vec<OpenPreviewTab>,
    selected: usize,
    explorer: bool,
    overview: bool,
}

impl AppRuntime {
    pub(super) fn switch_inspector(&mut self, previous: &MainDraftKey, next: &MainDraftKey) {
        let tabs = std::mem::take(&mut self.open_preview_tabs);
        if self.right_open || self.editor_overview || !tabs.is_empty() || self.inspector_tab != InspectorTab::Preview {
            self.session_inspectors.insert(previous.clone(), SessionInspector {
                open: self.right_open,
                mode: self.inspector_tab,
                tabs,
                selected: self.active_preview_idx,
                explorer: self.editor.right_show_explorer,
                overview: self.editor_overview,
            });
        }
        let saved = self.session_inspectors.remove(next);
        self.right_open = saved.as_ref().is_some_and(|s| s.open);
        self.inspector_tab = saved.as_ref().map_or(InspectorTab::Preview, |s| s.mode);
        self.observer.open = self.right_open && self.inspector_tab == InspectorTab::Observer;
        self.editor_overview = saved.as_ref().is_some_and(|s| s.overview);
        self.active_preview_idx = saved.as_ref().map_or(0, |s| s.selected);
        // Search matches, file operations and quick-open results refer to the old document/tree.
        self.editor = EditorUiState {
            right_show_explorer: saved.as_ref().is_some_and(|s| s.explorer),
            font_size: self.editor.font_size,
            word_wrap: self.editor.word_wrap,
            ..Default::default()
        };
        if let Some(saved) = saved {
            self.open_preview_tabs = saved.tabs;
        }
    }

    /// Paths are not identities: two sessions may have a tab for the same relative file.
    pub fn preview_by_id_mut(&mut self, id: &iced::widget::Id) -> Option<&mut OpenPreviewTab> {
        self.open_preview_tabs.iter_mut()
            .chain(self.session_inspectors.values_mut().flat_map(|s| &mut s.tabs))
            .find(|tab| &tab.id == id)
    }
}

/// The snapshot belongs to one file tab. A fresh request ID distinguishes two
/// turns for the same path, including responses arriving after a tab was closed.
#[derive(Debug)]
pub struct PreviewDiff {
    pub turn: usize,
    pub request: iced::widget::Id,
    pub visible: bool,
    pub split: bool,
    pub result: Option<Result<std::sync::Arc<Vec<DiffRenderLine>>, String>>,
}

impl PreviewDiff {
    pub fn pending(turn: usize) -> Self {
        Self {
            turn,
            request: iced::widget::Id::unique(),
            visible: true,
            split: false,
            result: None,
        }
    }
}

impl OpenPreviewTab {
    pub fn visible_diff(&self) -> Option<&PreviewDiff> {
        self.diff.as_ref().filter(|diff| diff.visible)
    }

    /// A regular file link uses the newest non-reverted edit of this exact file.
    pub fn latest_change<'a>(&self, changes: &'a [TurnChangeSummary]) -> Option<(usize, &'a str)> {
        if self.is_image {
            return None;
        }
        changes.iter().rev().find_map(|summary| {
            summary.files.iter().find(|file| {
                !file.reverted && (file.path == self.path || file.path.replace('\\', "/") == self.path)
            }).map(|file| (summary.turn, file.path.as_str()))
        })
    }
}

#[derive(Debug)]
pub struct OpenPreviewTab {
    pub diff: Option<PreviewDiff>,
    pub id: iced::widget::Id,
    pub path: String,
    pub doc: Option<WorkspaceDoc>,
    pub highlight_lines: Option<(usize, usize)>,
    pub is_image: bool,
    pub is_svg: bool,
    pub image_path: Option<std::path::PathBuf>,
    pub markdown_source: bool,

    pub code: qa_editor_core::CodeDocument,
    pub is_preview: bool,
    pub disk_fingerprint: Option<(u64, u64)>,
    pub disk_conflict: Option<String>,
    pub dirty: bool,
    pub saving: bool,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeSide {
    /// Home left session sidebar
    Left,
    /// Right inspector / observer / companion CodeChatDock
    Right,
    /// Home FlowView right frame inspector
    FlowRight,
    /// Blueprint Canvas left KG rail
    BlueprintLeft,
    /// Blueprint Canvas right Inspector / Agent dock
    BlueprintRight,
    /// Blueprint Modules tab right SWC outline
    BlueprintModulesOutline,
    /// SkillWorkbench left session rail
    SkillLeft,
    /// Git left repository file tree
    GitLeft,
    /// Git Changes & Commits middle vs right diff split
    GitInnerSplit,
    /// Git Branches vs Stash split
    GitBranchesSplit,
    /// SSH left servers rail
    SshLeft,
    /// SSH SFTP remote files vs preview split
    #[allow(dead_code)]
    SshSftpSplit,
    /// Daily Report Compose left form vs right calendar/history rail
    DailyRight,
    /// Daily Report Guide markdown editor vs live preview split
    DailyGuideSplit,
    /// Plugins MCP servers vs builtin runtime plugins split
    PluginsSplit,
}

#[derive(Debug, Clone, Default)]
pub struct ImportUiState {
    pub loading: bool,
    pub sources: Vec<crate::kernel::ImportSourceSummary>,
    pub pending_reviews: Vec<crate::kernel::PendingReviewItem>,
    pub pending_count: usize,
    pub preview: Option<crate::kernel::ImportPreview>,
    pub preview_loading: Option<crate::kernel::ImportSourceId>,
    pub applying: bool,
    pub selected_mcp: HashSet<String>,
    pub selected_projects: HashSet<String>,
    pub selected_sessions: HashSet<String>,
    pub selected_rules: HashSet<String>,
    pub selected_skills: HashSet<String>,
    pub selected_hooks: HashSet<String>,
    pub error: Option<String>,
}

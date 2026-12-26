//! Modular Elm-architecture update handlers and helpers for `QuickAgentApp`.

mod demo_presets;
mod local_files;
mod update_app_update;
mod update_blueprint;
mod update_chat;
mod update_chat_actions;
mod update_chat_send;
mod update_chat_stream;
mod update_event_tree;
mod update_db;
mod update_db_diagnosis;
mod update_design;
mod update_design_coach;
mod update_design_mouse;
mod update_design_pen;
mod update_design_poster;
mod update_design_proto;
mod update_design_region;
mod update_design_transform;
mod update_code_editor;
mod update_editor;
mod update_editor_tabs;
mod update_lsp;
mod update_terminal;
mod update_excel;
mod update_git_daily;
mod update_import;
mod update_markdown;
mod update_medical;
mod update_nes;
mod update_pdf;
mod update_plugins;
mod settings_sanitize;
mod update_settings;
mod update_ppt;
mod update_preview;
pub(crate) const SIDEBAR_TASK_LIMIT: usize = 200;
mod update_shell;
mod update_shortcuts;
mod update_soulsmod;
mod update_studio3d;
mod session_switch;
mod update_ssh;
mod update_word;
mod update_weather;
#[cfg(test)]
mod tests;

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use crate::theme::PaperTone;
use iced::Task;
use serde_json::json;
use std::time::Duration;

impl QuickAgentApp {
    pub(super) fn persist_prefs(&self) {
        if !self.persist_ui_prefs {
            return;
        }
        let mut prefs = load_ui_prefs();
        prefs.theme_choice = match self.state.tone {
            PaperTone::PureWhite => "light".into(),
            PaperTone::WarmCotton => "paper".into(),
            PaperTone::FlatInk => "dark".into(),
        };
        prefs.dark = self.state.tone.is_dark();
        prefs.sidebar_collapsed = self.state.sidebar_collapsed;
        prefs.sidebar_width = self.state.sidebar_width;
        prefs.right_panel_width = self.state.right_panel_width;
        prefs.prefer_left_panel = self.state.prefer_left_panel;
        prefs.active_workspace = self.state.selected_workspace.clone();
        let dl = self.state.download_dir.trim();
        prefs.download_dir = (!dl.is_empty()).then(|| strip_verbatim_prefix(dl));
        prefs.snow_enabled = self.state.weather.scene == crate::weather::Scene::Snow;
        prefs.auto_check_updates = self.state.app_update.auto_check;
        let us = self.state.app_update.source_url.trim();
        prefs.update_source_url = (!us.is_empty()).then(|| us.to_owned());
        prefs.skipped_update_version = self.state.app_update.skipped_version.clone();
        save_ui_prefs(&prefs);
    }

    pub(super) fn save_chat_generation(
        &mut self, target: PermissionTarget, pick: ChatGeneration, change_model: bool,
    ) -> Task<Message> {
        let Some(task_id) = self.state.permission_task(target).map(str::to_owned) else {
            return self.save_generation_defaults(pick, change_model);
        };
        if self.composer_running(target) || self.composer_busy(target) {
            return self.notify_toast("请在当前会话空闲时调整模型设置", false);
        }
        let Some(client) = self.state.client.clone() else {
            return self.notify_toast("本地内核尚未连接，无法保存会话模型", true);
        };
        if !self.state.saving_models.insert(task_id.clone()) {
            return Task::none();
        }
        let mut body = json!({"fast_mode":pick.fast});
        if change_model {
            body["model"] = json!(pick.model);
            body["provider"] = json!(pick.provider);
            body["reasoning_effort"] = json!(pick.effort);
        }
        Task::perform(
            async move {
                let id = task_id.clone();
                let result = tokio::task::spawn_blocking(move || {
                    client.update_task_generation(&id, body).map_err(|err| format!("{err:#}"))
                }).await.unwrap_or_else(|err| Err(err.to_string()));
                Message::ModelSaved { task_id, result }
            },
            |message| message,
        )
    }

    pub(super) fn save_generation_defaults(&mut self, pick: ChatGeneration, change_model: bool) -> Task<Message> {
        if let Some(settings) = &mut self.state.settings_summary {
            if change_model {
                settings.orchestrator_provider.clone_from(&pick.provider);
                settings.orchestrator_model.clone_from(&pick.model);
                settings.reasoning_effort.clone_from(&pick.effort);
            }
            settings.fast_mode = pick.fast;
        }
        let Some(client) = self.state.client.clone() else { return Task::none(); };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client.set_generation_options(
                        change_model.then_some(pick.provider.as_str()),
                        change_model.then_some(pick.model.as_str()),
                        change_model.then_some(pick.effort.as_str()),
                        Some(pick.fast),
                    ).map_err(|err| format!("无法保存默认模型：{err:#}"))?;
                    Ok(if change_model { format!("已切换默认模型：{}", pick.model) }
                        else if pick.fast { "已开启请求加速".into() } else { "已关闭请求加速".into() })
                }).await.unwrap_or_else(|err| Err(err.to_string()))
            },
            Message::ApprovalDecided,
        )
    }

    pub(super) fn with_model_selection(&self, mut pick: ChatGeneration, provider: String, model: String, effort: String) -> ChatGeneration {
        pick.provider = provider;
        pick.model = model;
        pick.effort = effort;
        if let Some(capability) = self.state.generation_capability(&pick) {
            pick.effort = resolve_effort(Some(&pick.effort), &capability.reasoning_efforts, capability.default_effort.as_deref());
            pick.fast &= capability.fast_mode;
        }
        pick
    }

    pub(super) fn save_permission_mode(&mut self, target: PermissionTarget, mode: String) -> Task<Message> {
        let Some(task_id) = self.state.permission_task(target).map(str::to_owned) else {
            match target {
                PermissionTarget::Main => self.state.new_chat_permission = mode,
                PermissionTarget::CodeChat => self.state.code_chat.new_chat_permission = Some(mode),
            }
            return Task::none();
        };
        let Some(client) = self.state.client.clone() else {
            return self.notify_toast("本地内核尚未连接，无法保存会话权限", true);
        };
        if !self.state.saving_permissions.insert(task_id.clone()) {
            return Task::none();
        }
        Task::perform(
            async move {
                let id = task_id.clone();
                let result = tokio::task::spawn_blocking(move || {
                    client.update_permission(&id, &mode).map_err(|err| format!("{err:#}"))
                })
                .await
                .unwrap_or_else(|err| Err(err.to_string()));
                (task_id, result)
            },
            |(task_id, result)| Message::PermissionSaved { task_id, result },
        )
    }

    // Sessions opened from history or just created may not be in the sidebar response yet.
    pub(super) fn load_permission_task(&self, task_id: String) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        if self.state.tasks.iter().any(|task| task.task_id == task_id && task.permission_mode.is_some() && !task.model.is_empty()) {
            return Task::none();
        }
        Task::perform(
            async move { tokio::task::spawn_blocking(move || client.get_task(&task_id).ok()).await.ok().flatten() },
            Message::PermissionTaskLoaded,
        )
    }

    pub(super) fn notify_toast(&mut self, msg: impl Into<String>, is_error: bool) -> Task<Message> {
        let id = self.state.push_toast(msg, is_error);
        let ttl_ms = if is_error { 8500 } else { 3200 };
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(ttl_ms)).await;
                id
            },
            Message::DismissToast,
        )
    }

    pub(super) fn notify_toast_with_dir(
        &mut self,
        msg: impl Into<String>,
        open_dir: std::path::PathBuf,
    ) -> Task<Message> {
        let id = self.state.push_toast_with_dir(msg, false, Some(open_dir));
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(5500)).await;
                id
            },
            Message::DismissToast,
        )
    }


    pub(crate) fn update(&mut self, msg: Message) -> Task<Message> {
        let prev_dock = self.state.active_dock;
        let task = match msg {
            Message::EventTree(action) => self.update_event_tree(action),
            Message::Weather(action) => self.update_weather(action),
            Message::Import(message) => self.update_import(message),
            Message::SkillHub(message) => self.update_skill_hub(message),
            Message::Db(message) => self.update_db(message),
            Message::Markdown(message) => self.update_markdown(message),
            Message::Word(message) => self.update_word(message),
            Message::Excel(message) => self.update_excel(message),
            Message::Pdf(message) => self.update_pdf(message),
            Message::Ppt(message) => self.update_ppt(message),
            Message::Design(message) => self.update_design(message),
            Message::Medical(message) => self.update_medical(message),
            Message::Nes(message) => self.update_nes(message),
            Message::SoulsMod(message) => self.update_soulsmod(message),
            Message::Studio3D(message) => self.update_studio3d(message),
            msg @ (
                Message::KernelConnected(..)
                | Message::RetryConnectKernel
                | Message::StartupSidebar(..)
                | Message::StartupInfo(..)
                | Message::StartupSettings(..)
                | Message::SettingsSummaryRefreshed(..)
                | Message::StartupCommands(..)
                | Message::StartupPlugins(..)
                | Message::ApplyStartupPreset
                | Message::RefreshTick
                | Message::TasksRefreshed(..)
                | Message::ProjectsRefreshed(..)
                | Message::WindowRescaled(..)
                | Message::WindowResized(..)
                | Message::WindowMonitorDetected(..)
                | Message::HoverResizer(..)
                | Message::StartResize(..)
                | Message::ResizeDragMove(..)
                | Message::EndResize
                | Message::ResetPanelWidth(..)
                | Message::ToggleTheme
                | Message::ToggleWindowPin
                | Message::SetTone(..)
                | Message::FirstFrame
                | Message::RendererDetected(..)
                | Message::SetRenderer(..)
                | Message::WindowFocus(..)
                | Message::ToggleSnowEffect
                | Message::SnowTick
                | Message::ToggleSidebarCollapsed
                | Message::ToggleSidebarSearch
                | Message::SetSidebarMode(..)
                | Message::HoverSidebarRow(..)
                | Message::ToggleRowMenu(..)
                | Message::OpenRenameDialog(..)
                | Message::RevealProject(..)
                | Message::RenameDraftChanged(..)
                | Message::CloseRenameDialog
                | Message::SubmitRenameDialog
                | Message::RenameDone(..)
                | Message::TriggerDebugShot
                | Message::DebugShotCaptured(..)
                | Message::CycleArtIntensity
                | Message::CycleStampLayout
                | Message::ToggleVeinedLogo
                | Message::SelectDock(..)
                | Message::SelectOfficeDockSmart
                | Message::SelectChatSubView(..)
                | Message::ToggleRightPanel
                | Message::SelectInspectorTab(..)
                | Message::ObserverOpenTab
                | Message::ObserverToggleSessionEnabled
                | Message::OpenSettingsTab(..)
                | Message::OpenModal(..)
                | Message::CloseModal
                | Message::RequestConfirm(..)
                | Message::CancelConfirm
                | Message::ExecuteConfirm
                | Message::DismissToast(..)
                | Message::CopyToClipboard(..)
            | Message::CopyCompactText(..)
                | Message::OpenRuntimeLogsDir
                | Message::OpenLink(..)
                | Message::OpenVisualLoaded { .. }
                | Message::SidebarSearchChanged(..)
                | Message::SidebarSearchResults(..)
                | Message::ToggleArchivedSessions
                | Message::ToggleProjectCollapsed(..)
                | Message::SelectWorkspace(..)
                | Message::StartNewChat
                | Message::PickWorkspaceFolder
                | Message::WorkspaceFolderPicked(..)
                | Message::KeyShortcut(..)
                | Message::CloseLightbox
                | Message::LightboxStep(..)
                | Message::LightboxZoom(..)
                | Message::SettingsDownloadDirChanged(..)
                | Message::PickDownloadDir
                | Message::DownloadDirPicked(..)
                | Message::ResetDownloadDir
                | Message::OpenDownloadDir
                | Message::SettingsDataDirChanged(..)
                | Message::PickDataDir
                | Message::DataDirPicked(..)
                | Message::ApplyDataDir
                | Message::DataDirApplied(..)
                | Message::ResetDataDir
                | Message::OpenDataDir
                | Message::RelaunchApp
                | Message::OpenDirInOs(..)
                | Message::ImageMenuAnchor(..)
                | Message::ImageMenu(..)
                | Message::ImageMenuAction(..)
                | Message::ImageCopied(..)
                | Message::DownloadAsset(..)
                | Message::AssetDownloadFinished(..)
            ) => self.update_shell(msg),
            msg @ (
                Message::CheckForUpdates { .. }
                | Message::UpdatesChecked { .. }
                | Message::StartAppUpdate
                | Message::AppUpdateProgress(..)
                | Message::AppUpdateApplied(..)
                | Message::SkipAvailableUpdate
                | Message::OpenReleasePage(..)
                | Message::SettingsUpdateSourceChanged(..)
                | Message::SettingsToggleAutoCheckUpdates
                | Message::SettingsResetUpdateSource
            ) => self.update_app_update(msg),
            msg @ (
                Message::SelectTask(..)
                | Message::TaskEventsLoaded { .. }
                | Message::TaskEventsPageLoaded { .. }
                | Message::EarlierTaskEventsLoaded { .. }
                | Message::TaskPolled { .. }
                | Message::TaskEventsDelta { .. }
                | Message::TaskStreamEnded(..)
                | Message::OpenUserAttachment { .. }
                | Message::UserAttachmentLoaded { .. }
                | Message::VisualArtifactCached { .. }
                | Message::SelectEditorAction(..)
                | Message::ChatScrolled { .. }
                | Message::ChatScrollUp { .. }
                | Message::LoadEarlierChat
                | Message::ScrollChatToBottom
            ) => self.update_chat_stream(msg),
            msg @ (
                Message::DraftEditorAction(..)
                | Message::PasteComposer(..)
                | Message::ComposerPasteResolved { .. }
                | Message::PickAttachment
                | Message::ComposerFilesPicked(..)
                | Message::AttachmentsPicked(..)
                | Message::RemoveAttachment(..)
                | Message::QueuePrompt
                | Message::SendStarterPrompt(..)
                | Message::SendPrompt
                | Message::DismissSendError
                | Message::ResumeInterruptedTask
                | Message::QueueAction(..)
                | Message::ComposerSent { .. }
                | Message::CancelRunningTask
            ) => self.update_chat_send(msg),
            msg @ (
                Message::SideTranscript(..)
                | Message::TranscriptMutationDone(..)
                | Message::ToggleToolExpand(..)
                | Message::ToolDetailLoaded { .. }
                | Message::ToggleJsonNode(..)
                | Message::ToggleProcessExpand(..)
                | Message::TogglePlanExpand
                | Message::DecideApproval(..)
                | Message::DismissApproval(..)
                | Message::ApprovalSubmitted(..)
                | Message::ApprovalDecided(..)
                | Message::RewindDone(..)
                | Message::AcceptNoteProposal(..)
                | Message::DismissNoteProposal(..)
                | Message::WorkspaceFileMatches(..)
                | Message::CompleteComposer(..)
                | Message::TogglePermMenu
                | Message::SelectPermissionMode(..)
                | Message::PermissionSaved { .. }
                | Message::PermissionTaskLoaded(..)
                | Message::ToggleRiskAcknowledge
                | Message::CancelRiskConfirm
                | Message::ConfirmFullAccess
                | Message::AnswerQuestion(..)
                | Message::SelectDiffFile(..)
                | Message::DiffLoaded { .. }
            ) => self.update_chat_actions(msg),
            Message::SessionSwitched(change, result) => self.session_switched(change, result),
            msg @ (
                Message::PinTask(..)
                | Message::ArchiveTask(..)
                | Message::ToggleTaskApp(..)
                | Message::NewProjectPathChanged(..)
                | Message::NewProjectTitleChanged(..)
                | Message::AddProjectSubmit
                | Message::ProjectAdded(..)
                | Message::ToggleWorkspaceMenu
                | Message::OpenModelPicker(..)
                | Message::CloseModelPicker
                | Message::FocusModelInPicker(..)
                | Message::CommitModelSelection { .. }
                | Message::ToggleFastMode(..)
                | Message::SelectModel(..)
                | Message::ModelSaved { .. }
            ) => self.update_chat(msg),
            msg @ (
                Message::LoadWorkspaceFiles
                | Message::LocalFilesChecked(..)
                | Message::WorkspaceFilesLoaded { .. }
                | Message::PreviewFile(..)
                | Message::PreviewFileAt { .. }
                | Message::SelectPreviewTab(..)
                | Message::ClosePreviewTab(..)
                | Message::RefreshActivePreviewTab
                | Message::WorkspaceDocLoaded(..)
                | Message::TogglePreviewMarkdown
                | Message::ToggleEditorOverview
                | Message::ToggleEditorChanges
                | Message::ToggleEditorFolder(..)
                | Message::ToggleDiffLayout
                | Message::EditorPage(..)
                | Message::PreviewEditorAction(..)
                | Message::PreviewSaveActiveFile
                | Message::PreviewFileSaved(..)
                | Message::Editor(..)
                | Message::LoadTaskFrames
                | Message::TaskFramesLoaded(..)
                | Message::BlueprintTaskTurnsLoaded { .. }
                | Message::SelectFlowTurn(..)
                | Message::SelectFlowFrame(..)
            ) => self.update_preview(msg),
            msg @ (
                Message::ObserverStateLoaded(..)
                | Message::ObserverEventsLoaded { .. }
                | Message::ObserverDraftChanged(..)
                | Message::ObserverInspectNow
                | Message::ObserverSendChat
                | Message::ObserverToggleAutoInspect
                | Message::ObserverDismissSuggestion(..)
                | Message::ObserverAcceptGhost
                | Message::ObserverDismissGhost
                | Message::ObserverGoalAction { .. }
                | Message::ObserverInterjectSuggestion(..)
                | Message::ObserverActionDone(..)
                | Message::SelectBlueprintTab(..)
                | Message::OpenBlueprintTurn { .. }
                | Message::ShowBlueprintTurn { .. }
                | Message::ToggleBlueprintTurnHighlight
                | Message::LoadBlueprint
                | Message::BlueprintLoaded(..)
                | Message::BlueprintSelectKg(..)
                | Message::BlueprintSelectWorkspace(..)
                | Message::SelectBlueprintGraph(..)
                | Message::BlueprintGraphLoaded(..)
                | Message::SelectBlueprintNode(..)
                | Message::BlueprintNodeSourceLoaded(..)
                | Message::BlueprintAutoLayout
                | Message::BlueprintZoom(..)
                | Message::BlueprintPan(..)
                | Message::BlueprintResetView
                | Message::BlueprintMoveNode { .. }
                | Message::BlueprintCommitLayout
                | Message::BlueprintSetInspectorMode(..)
                | Message::BlueprintFieldChanged(..)
                | Message::BlueprintSaveEntity
                | Message::BlueprintAddEdge
                | Message::BlueprintRemoveEdge(..)
                | Message::BlueprintDeleteRelation(..)
                | Message::BlueprintLoadImpact(..)
                | Message::BlueprintImpactLoaded(..)
                | Message::BlueprintSavePlaybook
                | Message::BlueprintOpenModule(..)
                | Message::BlueprintModuleEditorAction(..)
                | Message::BlueprintSaveModule
                | Message::BlueprintModuleSaved(..)
                | Message::BlueprintToggleAgentDock
                | Message::BlueprintAgentDraftChanged(..)
                | Message::BlueprintAgentSend(..)
                | Message::BlueprintAgentSent { .. }
                | Message::BlueprintAgentEventsLoaded { .. }
                | Message::BlueprintAgentStop
                | Message::BlueprintAgentReset
                | Message::BlueprintNewGraphTitleChanged(..)
                | Message::BlueprintCreateGraph
                | Message::BlueprintVerify
                | Message::BlueprintSetInboxFilter(..)
                | Message::BlueprintApplyAllInbox
                | Message::BlueprintUndoInbox(..)
                | Message::BlueprintSetInboxStatus(..)
                | Message::BlueprintSaveInboxAsPlaybook(..)
                | Message::BlueprintOpenInboxSession(..)
                | Message::BlueprintDeleteInbox(..)
                | Message::BlueprintActionDone(..)
            ) => self.update_blueprint(msg),
            msg @ (
                Message::SelectGitTab(..)
                | Message::LoadGit
                | Message::GitLoaded(..)
                | Message::GitFilterChanged(..)
                | Message::GitCommitMsgChanged(..)
                | Message::GitStageFile(..)
                | Message::GitUnstageFile(..)
                | Message::GitStageAll
                | Message::GitCommitSubmit
                | Message::GitCheckout(..)
                | Message::GitFetch
                | Message::GitPull
                | Message::GitPush
                | Message::GitStashPush
                | Message::GitStashApply(..)
                | Message::GitStashPop(..)
                | Message::GitStashDrop(..)
                | Message::GitSelectCommit(..)
                | Message::GitCommitDetailLoaded(..)
                | Message::GitSelectWorkingDiff(..)
                | Message::GitSelectCommitFile(..)
                | Message::GitCloseDiff
                | Message::GitResizeChanges(..)
                | Message::GitDiffLoaded(..)
                | Message::GitSelectRepoFile(..)
                | Message::GitRepoFileLoaded(..)
                | Message::GitEditorAction(..)
                | Message::GitSaveActiveFile
                | Message::GitFileSaved(..)
                | Message::GitSendFileToChat(..)
                | Message::GitOpDone(..)
                | Message::SelectDailyReportTab(..)
                | Message::LoadDailyReport
                | Message::DailyReportLoaded(..)
                | Message::DailyReportFieldChanged(..)
                | Message::DailyReportToggleProjectPicker
                | Message::DailyReportProjectFilterChanged(..)
                | Message::DailyReportPickProject(..)
                | Message::DailyReportWorkAction(..)
                | Message::DailyReportProblemsAction(..)
                | Message::DailyReportRemarkAction(..)
                | Message::DailyReportGuideAction(..)
                | Message::DailyReportSetOvertime(..)
                | Message::DailyReportSetLeave(..)
                | Message::DailyReportShiftMonth(..)
                | Message::DailyReportSelectDate(..)
                | Message::DailyReportLoadHistoryRow(..)
                | Message::DailyReportCarryYesterday
                | Message::DailyReportSaveDraft
                | Message::DailyReportSubmit
                | Message::DailyReportSaveGuide
                | Message::DailyReportLogin
                | Message::DailyReportLogout
                | Message::DailyReportOpDone(..)
            ) => self.update_git_daily(msg),
            msg @ (
                Message::SelectSshTab(..)
                | Message::LoadSsh
                | Message::SshLoaded(..)
                | Message::SshAiStreamTailLoaded(..)
                | Message::SshAiStreamRawLoaded(..)
                | Message::SshToggleFollowAi
                | Message::SshToggleSftpPanel
                | Message::SshToggleOmz
                | Message::SshNewHumanTab(..)
                | Message::SshSelectTermTab(..)
                | Message::SshCloseTermTab(..)
                | Message::SelectSshServer(..)
                | Message::SshHistoryLoaded(..)
                | Message::SshTestServer(..)
                | Message::SshSftpList(..)
                | Message::SshSftpLoaded(..)
                | Message::SshSftpPreview(..)
                | Message::SshSftpPreviewLoaded(..)
                | Message::SshCloseSftpPreview
                | Message::SshSftpRemove(..)
                | Message::SshOpenServerModal(..)
                | Message::SshCloseServerModal
                | Message::SshModalFieldChanged(..)
                | Message::SshSaveServerModal
                | Message::SshTermInputChanged(..)
                | Message::SshTermHistoryStep(..)
                | Message::SshTermClear
                | Message::SshOpenWebTerminal
                | Message::SshTermRun
                | Message::SshTermCommandDone(..)
                | Message::SshSftpMkdirDraftChanged(..)
                | Message::SshSftpMkdirSubmit
                | Message::SshSftpUploadPick
                | Message::SshSftpUploadFiles(..)
                | Message::SshSftpDownload(..)
                | Message::SshOpDone(..)
            ) => self.update_ssh(msg),
            msg @ (
                Message::LoadOfficeRecents
                | Message::OfficeRecentsLoaded(..)
                | Message::OpenStudioHome(..)
                | Message::CloseStudioHome
                | Message::SetStudioHomeSearch(..)
                | Message::StudioHomeCreateNew { .. }
                | Message::RequestDeleteOfficeFile(..)
                | Message::ConfirmDeleteOfficeFile(..)
                | Message::CancelDeleteOfficeFile
                | Message::OfficeFileDeleted(..)
                | Message::SetOfficeFilter(..)
                | Message::SetOfficeSearch(..)
                | Message::OpenOfficePath(..)
                | Message::OpenOfficeInWebEditor { .. }
                | Message::PickLocalOfficeFile
                | Message::LocalOfficeFilesPicked(..)
                | Message::OpenPluginWebPage { .. }
                | Message::OpenPluginNativeUi { .. }
                | Message::NativeUiOpened(..)
                | Message::StudioContextsLoaded(..)
                | Message::RefreshStudioContexts
                | Message::DismissExternalStudioContext(..)
                | Message::StudioContextCleared
                | Message::RevealOfficeFolder(..)
                | Message::LoadPluginsInventory
                | Message::PluginsInventoryLoaded(..)
                | Message::ToggleSkillPackage(..)
                | Message::ReloadSkillPackage(..)
                | Message::SkillInstallPathChanged(..)
                | Message::InstallSkillPackage
                | Message::OpenPluginPage(..)
                | Message::SkillOpDone(..)
            ) => self.update_plugins(msg),
            msg @ (
                Message::SelectSettingsTab(..)
                | Message::OpenMemoryDiagnostics
                | Message::MemoryTick
                | Message::RefreshMemoryDiagnostics
                | Message::ReclaimIdleMemory
                | Message::FrontendMemorySampled(..)
                | Message::MemoryDiagnosticsLoaded(..)
                | Message::RefreshUsageStats
                | Message::SelectUsageRange(..)
                | Message::SelectUsagePieMode(..)
                | Message::SelectUsageBarMode(..)
                | Message::UsageStatsLoaded { .. }
                | Message::FullSettingsLoaded(..)
                | Message::ObserverConfigLoaded(..)
                | Message::ShellStatusLoaded(..)
                | Message::DetectShellNow
                | Message::HistoryQueryChanged(..)
                | Message::SelectHistoryTab(..)
                | Message::SelectHistoryScope(..)
                | Message::SearchHistorySubmit
                | Message::HistoryLoaded(..)
                | Message::JumpToHistoryTask(..)
                | Message::ToggleCodeChatDock
                | Message::OpenCodeChatDock
                | Message::CodeChatSetMode(..)
                | Message::CodeChatToggleSessions
                | Message::CodeChatSessionQueryChanged(..)
                | Message::CodeChatSessionScopeChanged(..)
                | Message::CodeChatNewSession
                | Message::CodeChatSelectTask(..)
                | Message::CodeChatEventsLoaded { .. }
                | Message::CodeChatEventsDelta { .. }
                | Message::SideTreePage { .. }
                | Message::CodeChatEditorAction(..)
                | Message::CodeChatTogglePermMenu
                | Message::CodeChatPickAttachment
                | Message::CodeChatRemoveAttachment(..)
                | Message::CodeChatDismissContext(..)
                | Message::CodeChatOpenInMain(..)
                | Message::CodeChatQueuePrompt
                | Message::CodeChatInterjectPrompt
                | Message::CodeChatSend
                | Message::CodeChatStop
                | Message::SelectWorkbenchMode(..)
                | Message::SkillWbLoadDrafts
                | Message::SkillWbDraftsLoaded(..)
                | Message::SkillWbQueryChanged(..)
                | Message::SkillWbSelectTask(..)
                | Message::SkillWbProgramsLoaded { .. }
                | Message::SkillWbSelectTurn(..)
                | Message::SkillWbSelectCodeTab(..)
                | Message::SkillWbSelectFile(..)
                | Message::SkillWbDraftFilesLoaded { .. }
                | Message::SkillWbCreateDraft(..)
                | Message::SkillWbDraftCreated(..)
                | Message::SkillWbOpenDraftChat(..)
                | Message::SkillWbDraftChatOpened(..)
                | Message::SkillWbDistillToBlueprint(..)
                | Message::SettingsEditProvider(..)
                | Message::SettingsAddProvider
                | Message::SettingsActivateVendor(..)
                | Message::SettingsResetVendorUrl(..)
                | Message::SettingsTogglePresetModel(..)
                | Message::SettingsResearchPricing(..)
                | Message::SettingsDeleteProvider(..)
                | Message::SettingsProviderField(..)
                | Message::SettingsDiscoverModels(..)
                | Message::SettingsModelsDiscovered(..)
                | Message::SettingsModelFilter(..)
                | Message::SettingsModelPage(..)
                | Message::SettingsManualModel(..)
                | Message::SettingsAddManualModel(..)
                | Message::SettingsToggleModel(..)
                | Message::SettingsSetSpecialModel(..)
                | Message::SettingsSetBlueprintArchivistMode(..)
                | Message::SettingsSetBlueprintArchivistEffort(..)
                | Message::SettingsSetHermitCrabTeacherMode(..)
                | Message::SettingsSetObserverEffort(..)
                | Message::SettingsToggleObserverFastMode
                | Message::SettingsToggleSpecialPicker(..)
                | Message::SettingsSpecialPickerFilter(..)
                | Message::SettingsSetWebSearch(..)
                | Message::SettingsShellPathChanged(..)
                | Message::SettingsDiscard
                | Message::SettingsSave
                | Message::SettingsSaved(..)
                | Message::ShellSetupToggleManual
                | Message::ShellSetupManualPathChanged(..)
                | Message::ShellSetupDetectManual
                | Message::ShellSetupStartInstall
                | Message::ShellSetupInstallResult(..)
                | Message::ShellSetupCancelInstall
                | Message::HistoryCalendarLoaded(..)
                | Message::HistoryShiftMonth(..)
                | Message::HistorySelectDate(..)
                | Message::OpenLightbox { .. }
            ) => self.update_settings(msg),
        };
        let new_dock = self.state.active_dock;
        if prev_dock == ActiveDock::Studio3D && new_dock != ActiveDock::Studio3D {
            self.state.studio3d.clear_transients();
            self.state.studio3d.extend_selection = false;
        }
        if new_dock.is_office_studio_app() {
            self.state.last_office_dock = Some(new_dock);
        }
        let mut extra = Vec::new();
        if prev_dock == ActiveDock::Nes && new_dock != ActiveDock::Nes {
            extra.push(self.on_leave_nes_dock());
        } else if prev_dock != ActiveDock::Nes && new_dock == ActiveDock::Nes {
            extra.push(self.on_enter_nes_dock());
        }
        if extra.is_empty() {
            task
        } else {
            extra.insert(0, task);
            Task::batch(extra)
        }
    }
}

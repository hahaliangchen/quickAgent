//! Settings, modal, observer, and blueprint headless screenshot presets.

#[allow(unused_imports)]
use crate::QuickAgentApp;
#[allow(unused_imports)]
use crate::{tool_format, views};
#[allow(unused_imports)]
use crate::kernel::*;
#[allow(unused_imports)]
use crate::state::*;
#[allow(unused_imports)]
use crate::theme::PaperTone;
#[allow(unused_imports)]
use iced::widget::{operation, scrollable, text_editor};
use iced::Task;
#[allow(unused_imports)]
use serde_json::json;
#[allow(unused_imports)]
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn try_apply_settings_and_blueprint_preset(
        &mut self,
        shot_state: Option<&str>,
        tasks_out: &mut Vec<Task<Message>>,
    ) -> bool {
        match shot_state {
                    Some("settings_general") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.settings_tab = SettingsTab::General;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                    }
                    Some("settings_models") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.settings_tab = SettingsTab::Models;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                    }
                    Some("settings_usage") | Some("settings_usage_7d") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::Last7Days;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::Last7Days));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_usage_today") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::Today;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::Today));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_usage_30d") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::Last30Days;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::Last30Days));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_usage_all") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::All;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::All));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_edit_provider") => {
                        self.state.settings_tab = SettingsTab::Models;
                        self.state.settings_draft.dirty = true;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                    }
                    Some("shell_setup") => {
                        self.state.shell_setup.manual_open = true;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::ShellSetup)));
                    }
                    Some("settings_model_directory") => {
                        let provider = ProviderEntry {
                            id: "example".into(),
                            display_name: "示例提供商".into(),
                            url: "https://models.example.test/v1".into(),
                            api_type: "openai-responses".into(),
                            models: vec!["gpt-4o".into()],
                            has_api_key: true,
                            ..ProviderEntry::default()
                        };
                        let settings = FullSettingsData {
                            raw: json!({
                                "revision": "demo",
                                "providers": [{
                                    "id": provider.id, "display_name": provider.display_name,
                                    "url": provider.url, "api_type": provider.api_type,
                                    "models": provider.models, "has_api_key": provider.has_api_key,
                                }],
                                "orchestrator_provider": provider.id,
                                "orchestrator_model": "gpt-4o",
                            }),
                            orchestrator_provider: provider.id.clone(),
                            orchestrator_model: "gpt-4o".into(),
                            providers: vec![provider],
                            ..FullSettingsData::default()
                        };
                        self.state.settings_draft.load_from(&settings);
                        self.state.full_settings = Some(settings);
                        self.state.settings_draft.editing_provider_idx = Some(0);
                        self.state.settings_draft.providers[0].model_discovery =
                            ModelDiscovery::Ready(vec!["gpt-4.1".into(), "gpt-4o".into(), "o4-mini".into()]);
                        self.state.active_modal = Some(ModalKind::Settings);
                        self.state.settings_tab = SettingsTab::Models;
                    }
                    Some("settings_vendors_relay") => {
                        let openai_relay = ProviderEntry {
                            id: "openai".into(),
                            display_name: "OpenAI (中转站)".into(),
                            url: "https://relay.example.test/v1".into(),
                            api_type: "openai-responses".into(),
                            models: vec!["gpt-6.3-astra".into(), "gpt-6.2-sol".into()],
                            has_api_key: true,
                            preset_vendor: Some("openai".into()),
                            explicit_preset_vendor: Some("openai".into()),
                            official_base_url: Some("https://api.openai.com/v1".into()),
                            is_relay: true,
                            cost_multiplier: 1.0,
                            model_spec_sources: std::collections::HashMap::from([
                                ("gpt-6.3-astra".into(), "official".into()),
                                ("gpt-6.2-sol".into(), "official".into()),
                            ]),
                            model_costs: std::collections::HashMap::from([
                                (
                                    "gpt-6.3-astra".into(),
                                    crate::kernel::ModelCostEntry {
                                        input: 8.0,
                                        output: 40.0,
                                        cache_read: Some(0.4),
                                        cache_write: None,
                                        currency: "USD".into(),
                                        source: Some("OpenAI 官方规格".into()),
                                        updated_at: None,
                                    },
                                ),
                                (
                                    "gpt-6.2-sol".into(),
                                    crate::kernel::ModelCostEntry {
                                        input: 2.0,
                                        output: 10.0,
                                        cache_read: Some(0.1),
                                        cache_write: None,
                                        currency: "USD".into(),
                                        source: Some("OpenAI 官方规格".into()),
                                        updated_at: None,
                                    },
                                ),
                            ]),
                            model_capabilities: std::collections::HashMap::from([
                                (
                                    "gpt-6.3-astra".into(),
                                    crate::kernel::ModelCapSummary {
                                        context_window: Some(1_050_000),
                                        max_output_tokens: Some(128_000),
                                        reasoning_efforts: vec![
                                            "low".into(),
                                            "medium".into(),
                                            "high".into(),
                                            "xhigh".into(),
                                            "max".into(),
                                        ],
                                        default_effort: Some("medium".into()),
                                        fast_mode: true,
                                    },
                                ),
                                (
                                    "gpt-6.2-sol".into(),
                                    crate::kernel::ModelCapSummary {
                                        context_window: Some(1_050_000),
                                        max_output_tokens: Some(128_000),
                                        reasoning_efforts: vec![
                                            "low".into(),
                                            "medium".into(),
                                            "high".into(),
                                            "xhigh".into(),
                                            "max".into(),
                                        ],
                                        default_effort: Some("medium".into()),
                                        fast_mode: true,
                                    },
                                ),
                            ]),
                        };
                        let deepseek = ProviderEntry {
                            id: "deepseek".into(),
                            display_name: "DeepSeek".into(),
                            url: "https://api.deepseek.com/v1".into(),
                            api_type: "openai-completions".into(),
                            models: vec!["deepseek-flash".into(), "deepseek-v4-pro".into()],
                            has_api_key: true,
                            preset_vendor: Some("deepseek".into()),
                            explicit_preset_vendor: Some("deepseek".into()),
                            official_base_url: Some("https://api.deepseek.com/v1".into()),
                            is_relay: false,
                            cost_multiplier: 1.0,
                            model_spec_sources: std::collections::HashMap::from([
                                ("deepseek-flash".into(), "official".into()),
                                ("deepseek-v4-pro".into(), "official".into()),
                            ]),
                            model_costs: std::collections::HashMap::from([
                                (
                                    "deepseek-flash".into(),
                                    crate::kernel::ModelCostEntry {
                                        input: 2.0,
                                        output: 6.0,
                                        cache_read: Some(0.2),
                                        cache_write: None,
                                        currency: "CNY".into(),
                                        source: Some("DeepSeek 官方规格".into()),
                                        updated_at: None,
                                    },
                                ),
                                (
                                    "deepseek-v4-pro".into(),
                                    crate::kernel::ModelCostEntry {
                                        input: 9.0,
                                        output: 27.0,
                                        cache_read: Some(0.9),
                                        cache_write: None,
                                        currency: "CNY".into(),
                                        source: Some("DeepSeek 官方规格".into()),
                                        updated_at: None,
                                    },
                                ),
                            ]),
                            model_capabilities: std::collections::HashMap::from([
                                (
                                    "deepseek-flash".into(),
                                    crate::kernel::ModelCapSummary {
                                        context_window: Some(1_048_576),
                                        max_output_tokens: Some(393_216),
                                        reasoning_efforts: vec![
                                            "none".into(),
                                            "low".into(),
                                            "high".into(),
                                            "max".into(),
                                        ],
                                        default_effort: Some("high".into()),
                                        fast_mode: false,
                                    },
                                ),
                            ]),
                        };
                        let settings = FullSettingsData {
                            raw: json!({
                                "revision": "demo",
                                "orchestrator_provider": "openai",
                                "orchestrator_model": "gpt-6.3-astra",
                            }),
                            vendor_presets: vec![crate::kernel::VendorPresetInfo {
                                id: "openai".into(),
                                name: "OpenAI".into(),
                                default_base_url: "https://api.openai.com/v1".into(),
                                default_api_type: "openai-responses".into(),
                                model_ids: vec![
                                    "gpt-6.3-astra".into(),
                                    "gpt-6.3-sol".into(),
                                    "gpt-6.2-astra".into(),
                                    "gpt-6.2-sol".into(),
                                    "gpt-6.1-terra".into(),
                                    "gpt-5.4".into(),
                                ],
                            }],
                            model_presets: std::collections::HashMap::from([
                                (
                                    "gpt-6.3-astra".into(),
                                    crate::kernel::ModelPresetInfo {
                                        id: "gpt-6.3-astra".into(),
                                        vendor_id: "openai".into(),
                                        context_window: 1_050_000,
                                        max_output_tokens: 128_000,
                                        reasoning_efforts: vec![
                                            "low".into(),
                                            "medium".into(),
                                            "high".into(),
                                            "xhigh".into(),
                                            "max".into(),
                                        ],
                                        default_effort: Some("medium".into()),
                                        fast_mode: true,
                                        cost: Some(crate::kernel::ModelCostEntry {
                                            input: 8.0,
                                            output: 40.0,
                                            cache_read: Some(0.4),
                                            cache_write: None,
                                            currency: "USD".into(),
                                            source: None,
                                            updated_at: None,
                                        }),
                                    },
                                ),
                                (
                                    "gpt-6.2-sol".into(),
                                    crate::kernel::ModelPresetInfo {
                                        id: "gpt-6.2-sol".into(),
                                        vendor_id: "openai".into(),
                                        context_window: 1_050_000,
                                        max_output_tokens: 128_000,
                                        reasoning_efforts: vec![
                                            "low".into(),
                                            "medium".into(),
                                            "high".into(),
                                            "xhigh".into(),
                                            "max".into(),
                                        ],
                                        default_effort: Some("medium".into()),
                                        fast_mode: true,
                                        cost: Some(crate::kernel::ModelCostEntry {
                                            input: 2.0,
                                            output: 10.0,
                                            cache_read: Some(0.1),
                                            cache_write: None,
                                            currency: "USD".into(),
                                            source: None,
                                            updated_at: None,
                                        }),
                                    },
                                ),
                            ]),
                            orchestrator_provider: "openai".into(),
                            orchestrator_model: "gpt-6.3-astra".into(),
                            reasoning_effort: "medium".into(),
                            providers: vec![openai_relay, deepseek],
                            ..FullSettingsData::default()
                        };
                        self.state.settings_draft.load_from(&settings);
                        self.state.full_settings = Some(settings);
                        self.state.active_modal = Some(ModalKind::Settings);
                        self.state.settings_tab = SettingsTab::Models;
                    }
                    Some("settings_update_available") => {
                        self.state.app_update.install_target = Some(crate::kernel::InstallTargetInfo {
                            install_root: std::path::PathBuf::from("/opt/QuickAgent-portable"),
                            executable_path: std::path::PathBuf::from("/opt/QuickAgent-portable/quickagent-iced"),
                            can_self_replace: true,
                            reason: None,
                        });
                        self.state.app_update.status = UpdateStatus::Available(
                            crate::kernel::UpdateReleaseInfo {
                                version: "0.2.2".into(),
                                current_version: crate::kernel::CURRENT_APP_VERSION.into(),
                                notes: "- 新增固定 6 大官方厂商卡片（支持中转站 URL 与官方规格解耦）\n- 新增跨平台应用内自动更新（GitHub Release + 内网源 + SHA-256 校验）\n- 优化 Linux/Windows 内存占用与冷启动速度".into(),
                                published_at: "2026-12-22T02:00:00Z".into(),
                                release_page_url: "https://github.com/quickagent-lab/quickagent/releases/tag/v0.2.2".into(),
                                asset_name: "QuickAgent-0.2.2-Linux-x86_64-portable.tar.gz".into(),
                                download_url: "https://github.com/quickagent-lab/quickagent/releases/download/v0.2.2/QuickAgent-0.2.2-Linux-x86_64-portable.tar.gz".into(),
                                expected_sha256: Some("a".repeat(64)),
                                asset_size: Some(48 * 1024 * 1024),
                                archive_kind: crate::kernel::UpdateArchiveKind::TarGz,
                                source_url: crate::kernel::DEFAULT_GITHUB_RELEASE_API.into(),
                            },
                        );
                        self.state.active_modal = Some(ModalKind::Settings);
                        self.state.settings_tab = SettingsTab::General;
                    }
                    Some("dock_update_available") => {
                        self.state.app_update.install_target = Some(crate::kernel::InstallTargetInfo {
                            install_root: std::path::PathBuf::from("/opt/QuickAgent-portable"),
                            executable_path: std::path::PathBuf::from("/opt/QuickAgent-portable/quickagent-iced"),
                            can_self_replace: true,
                            reason: None,
                        });
                        self.state.app_update.status = UpdateStatus::Available(
                            crate::kernel::UpdateReleaseInfo {
                                version: "0.2.3".into(),
                                current_version: crate::kernel::CURRENT_APP_VERSION.into(),
                                notes: "左侧 Dock 一键下载更新与圆环进度展示".into(),
                                published_at: "2026-12-24T03:00:00Z".into(),
                                release_page_url: "https://github.com/quickagent-lab/quickagent/releases/tag/v0.2.3".into(),
                                asset_name: "QuickAgent-0.2.3-Linux-x86_64-portable.tar.gz".into(),
                                download_url: "https://github.com/quickagent-lab/quickagent/releases/download/v0.2.3/QuickAgent-0.2.3-Linux-x86_64-portable.tar.gz".into(),
                                expected_sha256: Some("a".repeat(64)),
                                asset_size: Some(117 * 1024 * 1024),
                                archive_kind: crate::kernel::UpdateArchiveKind::TarGz,
                                source_url: crate::kernel::DEFAULT_GITHUB_RELEASE_API.into(),
                            },
                        );
                    }
                    Some("dock_update_downloading") => {
                        self.state.app_update.install_target = Some(crate::kernel::InstallTargetInfo {
                            install_root: std::path::PathBuf::from("/opt/QuickAgent-portable"),
                            executable_path: std::path::PathBuf::from("/opt/QuickAgent-portable/quickagent-iced"),
                            can_self_replace: true,
                            reason: None,
                        });
                        self.state.app_update.status = UpdateStatus::Installing {
                            release: crate::kernel::UpdateReleaseInfo {
                                version: "0.2.3".into(),
                                current_version: crate::kernel::CURRENT_APP_VERSION.into(),
                                notes: "左侧 Dock 一键下载更新与圆环进度展示".into(),
                                published_at: "2026-12-24T03:00:00Z".into(),
                                release_page_url: "https://github.com/quickagent-lab/quickagent/releases/tag/v0.2.3".into(),
                                asset_name: "QuickAgent-0.2.3-Linux-x86_64-portable.tar.gz".into(),
                                download_url: "https://github.com/quickagent-lab/quickagent/releases/download/v0.2.3/QuickAgent-0.2.3-Linux-x86_64-portable.tar.gz".into(),
                                expected_sha256: Some("a".repeat(64)),
                                asset_size: Some(117 * 1024 * 1024),
                                archive_kind: crate::kernel::UpdateArchiveKind::TarGz,
                                source_url: crate::kernel::DEFAULT_GITHUB_RELEASE_API.into(),
                            },
                            progress: crate::kernel::UpdateDownloadProgress {
                                phase: crate::kernel::UpdateDownloadPhase::Downloading,
                                downloaded_bytes: 75 * 1024 * 1024,
                                total_bytes: Some(117 * 1024 * 1024),
                            },
                        };
                    }
                    Some("settings_special") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        if self.state.full_settings.is_none() {
                            let providers = vec![
                                ProviderEntry {
                                    id: "deepseek".into(),
                                    display_name: "DeepSeek 官方".into(),
                                    url: "https://api.deepseek.com/v1".into(),
                                    api_type: "openai-chat".into(),
                                    models: vec!["deepseek-v4-pro".into(), "deepseek-flash".into()],
                                    has_api_key: true,
                                    ..ProviderEntry::default()
                                },
                                ProviderEntry {
                                    id: "deepseek-self".into(),
                                    display_name: "DeepSeek 中转".into(),
                                    url: "https://proxy.example.test/v1".into(),
                                    api_type: "openai-chat".into(),
                                    models: vec!["deepseek-v4-pro".into(), "deepseek-flash".into()],
                                    has_api_key: true,
                                    ..ProviderEntry::default()
                                },
                                ProviderEntry {
                                    id: "subapi".into(),
                                    display_name: "SubAPI".into(),
                                    url: "https://sub.example.test/v1".into(),
                                    api_type: "openai-responses".into(),
                                    models: vec!["gpt-6.1-sol".into(), "gpt-6.2-sol".into()],
                                    has_api_key: true,
                                    ..ProviderEntry::default()
                                },
                            ];
                            let settings = FullSettingsData {
                                raw: json!({
                                    "revision": "demo",
                                    "orchestrator_provider": "subapi",
                                    "orchestrator_model": "gpt-6.2-sol",
                                    "visual_tool_provider": "subapi",
                                    "visual_tool_model": "gpt-6.1-sol",
                                    "web_search_provider": "deepseek",
                                }),
                                orchestrator_provider: "subapi".into(),
                                orchestrator_model: "gpt-6.2-sol".into(),
                                visual_provider: "subapi".into(),
                                visual_model: "gpt-6.1-sol".into(),
                                web_search_provider: "deepseek".into(),
                                providers,
                                ..FullSettingsData::default()
                            };
                            self.state.settings_draft.load_from(&settings);
                            self.state.full_settings = Some(settings);
                            self.state.active_modal = Some(ModalKind::Settings);
                            self.state.settings_tab = SettingsTab::SpecialModels;
                        } else {
                            self.state.settings_tab = SettingsTab::SpecialModels;
                            tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                        }
                    }
                    Some("history_modal") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::History)));
                        tasks_out.push(self.update(Message::SearchHistorySubmit));
                    }
                    Some("history_dates") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.history_tab = HistoryTab::Dates;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::History)));
                    }
                    Some("image_lightbox") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        let icon_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("assets/icons/icon.png");
                        self.state.lightbox = Some(LightboxState {
                            items: vec![
                                LightboxItem {
                                    title: "QuickAgent 风起.png".into(),
                                    subtitle: "25 KB · 视觉证据预览".into(),
                                    path: icon_path.clone(),
                                    task_id: self.state.tasks.first().map(|t| t.task_id.clone()),
                                },
                                LightboxItem {
                                    title: "第二张示例图.png".into(),
                                    subtitle: "图集切换示例".into(),
                                    path: icon_path,
                                    task_id: None,
                                },
                            ],
                            index: 0,
                            zoom: 1.0,
                        });
                    }
                    Some("workspace_modal") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Workspace)));
                    }
                    Some("observer") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            self.state.observer.enabled_sessions.insert(id.clone(), true);
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.right_open = true;
                        self.state.inspector_tab = InspectorTab::Observer;
                        self.state.observer.open = true;
                        tasks_out.push(self.load_observer_state());
                        tasks_out.push(self.update(Message::OpenModelPicker(ModelPickerTarget::Observer)));
                    }
                    Some("observer_edge_tab") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            self.state.observer.enabled_sessions.insert(id.clone(), true);
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.right_open = false;
                        self.state.observer.open = false;
                    }
                    Some("code_chat_office") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Office)));
                        self.state.code_chat.open = true;
                        self.state.right_panel_width = 410.0;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            tasks_out.push(self.update(Message::CodeChatSelectTask(
                                first.task_id.clone(),
                            )));
                        }
                        tasks_out.push(self.update(Message::OpenModelPicker(ModelPickerTarget::CodeChat)));
                    }
                    Some("blueprint") => {
                        self.state.workbench_mode = WorkbenchMode::Blueprint;
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Workbench)));
                    }
                    Some("blueprint_inspector")
                    | Some("blueprint_agent")
                    | Some("blueprint_modules")
                    | Some("blueprint_inbox") => {
                        let mode_tag = shot_state.as_deref().unwrap_or("blueprint_inspector");
                        let show_agent = mode_tag == "blueprint_agent";
                        self.state.active_dock = ActiveDock::Workbench;
                        self.state.workbench_mode = WorkbenchMode::Blueprint;
                        self.state.blueprint.view_kg_mode = true;
                        self.state.blueprint.active_namespace.clear();
                        self.state.blueprint.tab = Some(match mode_tag {
                            "blueprint_modules" => BlueprintTab::Modules,
                            "blueprint_inbox" => BlueprintTab::Inbox,
                            _ => BlueprintTab::Canvas,
                        });
                        self.state.blueprint.active_graph_id.clear();
                        self.state.blueprint.zoom = 0.72;
                        self.state.blueprint.pan_x = 10.0;
                        self.state.blueprint.pan_y = 18.0;
                        self.state.blueprint.selected_node_id = Some("blueprint-store".into());
                        self.state.blueprint.inspector_mode = BlueprintInspectorMode::Entities;
                        self.state.blueprint.impact_report = "目标实体：blueprint-store\n\n上游调用方 (2)：\n  • agent-service:routes (1 跳 · calls)\n  • observer-daemon:apply (1 跳 · composes)\n\n下游依赖 (1)：\n  • knowledge-graph:index (1 跳 · guards)\n\n红线不变量 (1)：\n  ! 写入前必须通过 SWC 语法校验并保留 Undo 快照".into();
                        self.state.blueprint.node_source = "export class BlueprintStore extends WorkspaceStore {\n  static anchors = [\n    'src/server/builtin_plugins/blueprint/store.rs:18',\n    'src/server/builtin_plugins/blueprint/routes.rs:95',\n  ];\n  static rules = ['落盘前必须 SWC 校验并保留撤销快照'];\n  graph = new KnowledgeGraph();\n\n  async applyObserverNote(note) {\n    this.validateSwcModules(note.modules);\n    return this.graph.rebuild();\n  }\n}".into();
                        let sample_module_code = "import { WorkspaceStore } from './core/store.js';\nimport { KnowledgeGraph } from './plugin/kg.js';\n\n/**\n * 蓝图持久化与原子撤销仓库\n */\nexport class BlueprintStore extends WorkspaceStore {\n  static anchors = [\n    'src/server/builtin_plugins/blueprint/store.rs:18',\n    'src/server/builtin_plugins/blueprint/routes.rs:95',\n  ];\n  static rules = [\n    '落盘前必须通过 SWC 语法校验',\n    '自动应用观察者提案必须写入撤销快照',\n  ];\n\n  graph = new KnowledgeGraph();\n  schemaVersion = 2;\n\n  async applyObserverNote(note) {\n    // 验证模块语法后原子写入\n    return this.graph.indexModules(note.modules);\n  }\n\n  undoSubmission(id) {\n    return this.restoreSnapshot(id);\n  }\n}\n";
                        self.state.blueprint.selected_module_ns = Some("plugin.blueprint".into());
                        self.state.blueprint.module_ns = "plugin.blueprint".into();
                        self.state.blueprint.module_code = sample_module_code.into();
                        self.state.blueprint.module_editor =
                            iced::widget::text_editor::Content::with_text(sample_module_code);
                        self.state.blueprint.module_error.clear();
                        self.state.blueprint.summary = Some(BlueprintStateSummary {
                            graphs: vec![
                                ("core-arch".into(), "核心运行时与蓝图闭环".into()),
                                ("desktop-ui".into(), "Iced 纯纸桌面端渲染链路".into()),
                            ],
                            playbooks: vec![BlueprintPlaybookSummary {
                                id: "pb-iced-verify".into(),
                                title: "Iced 桌面端实机 GPU 截图验收路径".into(),
                                trigger: "修改 desktop-iced UI 或蓝图视图后".into(),
                                summary: "cargo test → cargo build → QUICKAGENT_SHOT_STATE 逐像素审图".into(),
                                steps_count: 4,
                                anchor_count: 3,
                                ..Default::default()
                            }],
                            inbox: vec![
                                BlueprintInboxItem {
                                    id: "obs-sub-001".into(),
                                    title: "蓝图路由强制同源 Sec-Fetch-Site 校验".into(),
                                    kind: "blueprint".into(),
                                    trigger: "在原生客户端新增 /api/blueprint/* 写接口调用时".into(),
                                    status: "applied".into(),
                                    summary: "所有 /api/blueprint/* 路由都挂了 local_browser 中间件，POST/PUT/DELETE 必须携带 Sec-Fetch-Site: same-origin，否则稳定返回 403。".into(),
                                    anchor_files: vec![
                                        "src/server/builtin_plugins/blueprint/routes.rs".into(),
                                        "desktop-iced/src/kernel.rs".into(),
                                    ],
                                    source_task_id: Some("task-bp-audit".into()),
                                    source_task_title: "核查蓝图与观察者客户端实现".into(),
                                    created_at: "2026-12-01T08:23:05+08:00".into(),
                                    merged_playbook_id: Some("pb-iced-verify".into()),
                                    environment: vec!["所有蓝图 HTTP 写请求必须开启 same_origin = true".into()],
                                    pitfalls: vec![
                                        "POST /api/blueprint/observer/chat 请求体字段名为 message 而非 prompt".into(),
                                        "ObserverLink 已忽略字段名为 dismissed_ids 而非 dismissed_suggestion_ids".into(),
                                    ],
                                    verify_commands: vec!["cd desktop-iced && cargo test".into()],
                                    modules_count: 1,
                                    relations_count: 2,
                                },
                                BlueprintInboxItem {
                                    id: "obs-sub-002".into(),
                                    title: "JS 类蓝图模块 SWC 语法校验与 VM 预加载约定".into(),
                                    kind: "module".into(),
                                    trigger: "新增或重构 .quickagent/blueprint/modules/*.js 类蓝图时".into(),
                                    status: "pending".into(),
                                    summary: "可执行 JS 模块按命名空间映射文件路径，支持 extends 与属性实例化组合（new ClassName()），并自动在 run_js VM 中挂载为 BP.<ns>.<Class>。".into(),
                                    anchor_files: vec![
                                        "src/server/builtin_plugins/blueprint/js_modules.rs".into(),
                                        "src/server/builtin_plugins/blueprint/knowledge_graph.rs".into(),
                                    ],
                                    source_task_id: Some("task-js-bp".into()),
                                    source_task_title: "可执行 JS 类蓝图与知识图谱升级".into(),
                                    created_at: "2026-12-01T08:15:00+08:00".into(),
                                    merged_playbook_id: None,
                                    environment: vec!["单模块大小上限 512 KB，仅允许纯 JS（ES2022）".into()],
                                    pitfalls: vec!["暂仅支持具名 import { A } from './...'，避免 default/namespace 导入".into()],
                                    verify_commands: vec!["cargo test blueprint".into()],
                                    modules_count: 2,
                                    relations_count: 1,
                                },
                            ],
                            drifted_playbooks: 0,
                            drifted_ports: 0,
                        });
                        self.state.blueprint.selected_node_id = Some("concept-pricing".into());
                        self.state.blueprint.node_source.clear();
                        self.state.blueprint.kg = Some(BlueprintKgResponse {
                            primary_graph_id: Some("core-arch".into()),
                            kg: KgGraph {
                                namespaces: vec![
                                    "server.routes".into(),
                                    "plugin.blueprint".into(),
                                    "plugin.observer".into(),
                                    "plugin.kg".into(),
                                ],
                                nodes: vec![
                                    KgNode {
                                        id: "agent-service".into(),
                                        name: "AgentService".into(),
                                        namespace: "server.routes".into(),
                                        kind: "service".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["runtime".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("server/routes.js".into()),
                                        extends: None,
                                        summary: "统一 HTTP/SSE 会话与工作区路由入口".into(),
                                        anchors: vec!["src/server/agent_service/routes.rs:42".into()],
                                        rules: Vec::new(),
                                        properties: vec![KgProperty {
                                            name: "store".into(),
                                            kind: "class_ref".into(),
                                            value: "new BlueprintStore()".into(),
                                            class_ref: Some("BlueprintStore".into()),
                                        }],
                                        ports: vec![KgPort {
                                            id: "dispatch".into(),
                                            name: "dispatch".into(),
                                            direction: "in".into(),
                                            signature: "dispatch(req)".into(),
                                            summary: "分发请求至内核服务".into(),
                                            line_start: 12,
                                            line_end: 28,
                                        }],
                                        provenance: Vec::new(),
                                        x: Some(36.0),
                                        y: Some(36.0),
                                    },
                                    KgNode {
                                        id: "blueprint-store".into(),
                                        name: "BlueprintStore".into(),
                                        namespace: "plugin.blueprint".into(),
                                        kind: "store".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["storage".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("plugin/blueprint.js".into()),
                                        extends: Some("WorkspaceStore".into()),
                                        summary: "蓝图持久化、JS 模块校验与撤销快照仓库".into(),
                                        anchors: vec![
                                            "src/server/builtin_plugins/blueprint/store.rs:18".into(),
                                            "src/server/builtin_plugins/blueprint/routes.rs:95".into(),
                                        ],
                                        rules: vec!["落盘前必须 SWC 校验并保留撤销快照".into()],
                                        properties: vec![
                                            KgProperty {
                                                name: "graph".into(),
                                                kind: "class_ref".into(),
                                                value: "new KnowledgeGraph()".into(),
                                                class_ref: Some("KnowledgeGraph".into()),
                                            },
                                            KgProperty {
                                                name: "schemaVersion".into(),
                                                kind: "value".into(),
                                                value: "2".into(),
                                                class_ref: None,
                                            },
                                        ],
                                        ports: vec![
                                            KgPort {
                                                id: "applyObserverNote".into(),
                                                name: "applyObserverNote".into(),
                                                direction: "both".into(),
                                                signature: "async applyObserverNote(note)".into(),
                                                summary: "校验并原子写入观察者提案".into(),
                                                line_start: 18,
                                                line_end: 24,
                                            },
                                            KgPort {
                                                id: "undoSubmission".into(),
                                                name: "undoSubmission".into(),
                                                direction: "both".into(),
                                                signature: "undoSubmission(id)".into(),
                                                summary: "按快照撤销自动应用".into(),
                                                line_start: 26,
                                                line_end: 30,
                                            },
                                        ],
                                        provenance: Vec::new(),
                                        x: Some(346.0),
                                        y: Some(92.0),
                                    },
                                    KgNode {
                                        id: "observer-daemon".into(),
                                        name: "ObserverDaemon".into(),
                                        namespace: "plugin.observer".into(),
                                        kind: "service".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["runtime".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("plugin/observer.js".into()),
                                        extends: None,
                                        summary: "内核常驻只读观察者守护进程".into(),
                                        anchors: vec!["src/server/builtin_plugins/blueprint/observer_daemon.rs:12".into()],
                                        rules: vec!["只读观察者严禁触发写工具".into()],
                                        properties: vec![KgProperty {
                                            name: "store".into(),
                                            kind: "class_ref".into(),
                                            value: "new BlueprintStore()".into(),
                                            class_ref: Some("BlueprintStore".into()),
                                        }],
                                        ports: vec![KgPort {
                                            id: "triggerInspect".into(),
                                            name: "triggerInspect".into(),
                                            direction: "in".into(),
                                            signature: "async triggerInspect(taskId)".into(),
                                            summary: "轮次结束后自动旁观巡检".into(),
                                            line_start: 10,
                                            line_end: 22,
                                        }],
                                        provenance: Vec::new(),
                                        x: Some(36.0),
                                        y: Some(218.0),
                                    },
                                    KgNode {
                                        id: "knowledge-graph".into(),
                                        name: "KnowledgeGraph".into(),
                                        namespace: "plugin.kg".into(),
                                        kind: "module".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["knowledge-graph".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("plugin/kg.js".into()),
                                        extends: None,
                                        summary: "SWC AST 类图、语义边与相似类检索索引".into(),
                                        anchors: vec!["src/server/builtin_plugins/blueprint/knowledge_graph.rs:1".into()],
                                        rules: Vec::new(),
                                        properties: Vec::new(),
                                        ports: vec![KgPort {
                                            id: "indexModules".into(),
                                            name: "indexModules".into(),
                                            direction: "in".into(),
                                            signature: "indexModules(modules)".into(),
                                            summary: "聚合 AST 与语义关系边".into(),
                                            line_start: 8,
                                            line_end: 19,
                                        }],
                                        provenance: Vec::new(),
                                        x: Some(346.0),
                                        y: Some(274.0),
                                    },
                                    KgNode { id: "concept-pricing".into(), name: "折扣规则".into(), namespace: "decision.pricing".into(), kind: "concept".into(), entity_kind: Some("policy".into()), tags: vec!["pricing".into(), "approval".into()], domain: "decision".into(), summary: "折扣超过阈值时需要负责人审批".into(), anchors: vec!["https://docs.example.test/discount-policy".into()], x: Some(36.0), y: Some(402.0), ..Default::default() },
                                    KgNode { id: "doc-contract".into(), name: "客户合同".into(), namespace: "docs.sales".into(), kind: "document".into(), entity_kind: Some("document".into()), tags: vec!["sales".into()], domain: "docs".into(), anchors: vec!["doc://contracts/customer-v2".into()], summary: "客户续约条款与折扣上限".into(), x: Some(346.0), y: Some(402.0), ..Default::default() },
                                    KgNode { id: "decision-discount".into(), name: "季度定价决策".into(), namespace: "decision.q4".into(), kind: "decision".into(), entity_kind: Some("decision".into()), tags: vec!["q4".into()], domain: "decision".into(), summary: "采用分级折扣并每季度复核".into(), anchors: vec!["https://example.test/pricing".into()], x: Some(36.0), y: Some(532.0), ..Default::default() },
                                ],
                                edges: vec![
                                    KgEdge {
                                        id: "e-calls-1".into(),
                                        source_entity: "agent-service".into(),
                                        source_port: "dispatch".into(),
                                        target_entity: "blueprint-store".into(),
                                        target_port: "applyObserverNote".into(),
                                        relation: "calls".into(),
                                        label: "calls".into(),
                                        invariant: None,
                                        severity: "info".into(),
                                        origin: "semantic".into(),
                                        provenance: Vec::new(),
                                    },
                                    KgEdge {
                                        id: "e-comp-1".into(),
                                        source_entity: "observer-daemon".into(),
                                        source_port: "store".into(),
                                        target_entity: "blueprint-store".into(),
                                        target_port: "".into(),
                                        relation: "composes".into(),
                                        label: "composes".into(),
                                        invariant: None,
                                        severity: "info".into(),
                                        origin: "ast".into(),
                                        provenance: Vec::new(),
                                    },
                                    KgEdge {
                                        id: "e-knowledge-1".into(), source_entity: "concept-pricing".into(), target_entity: "doc-contract".into(), relation: "references".into(), label: String::new(), ..Default::default()
                                    },
                                    KgEdge {
                                        id: "e-knowledge-2".into(), source_entity: "decision-discount".into(), target_entity: "concept-pricing".into(), relation: "defines".into(), label: String::new(), ..Default::default()
                                    },
                                    KgEdge {
                                        id: "e-guard-1".into(),
                                        source_entity: "blueprint-store".into(),
                                        source_port: "graph".into(),
                                        target_entity: "knowledge-graph".into(),
                                        target_port: "indexModules".into(),
                                        relation: "guards".into(),
                                        label: "guards".into(),
                                        invariant: Some("SWC 校验后才重建索引".into()),
                                        severity: "warn".into(),
                                        origin: "ast".into(),
                                        provenance: Vec::new(),
                                    },
                                ],
                                similar_pairs: vec![SimilarClassHint {
                                    a: "plugin.blueprint.BlueprintStore".into(),
                                    b: "plugin.observer.ObserverDaemon".into(),
                                    reason: "共享蓝图路由锚点文件，建议复查职责边界".into(),
                                    shared_anchors: vec!["src/server/builtin_plugins/blueprint/routes.rs".into()],
                                }],
                                module_count: 3,
                                playbook_count: 1,
                            },
                            modules: vec![
                                BlueprintModule {
                                    namespace: "plugin.blueprint".into(),
                                    rel_file: "plugin/blueprint.js".into(),
                                    code: sample_module_code.into(),
                                    class_names: vec!["BlueprintStore".into()],
                                },
                                BlueprintModule {
                                    namespace: "plugin.observer".into(),
                                    rel_file: "plugin/observer.js".into(),
                                    code: "import { BlueprintStore } from './blueprint.js';\n\nexport class ObserverDaemon {\n  static anchors = ['src/server/builtin_plugins/blueprint/observer_daemon.rs:12'];\n  static rules = ['只读观察者严禁触发写工具'];\n  store = new BlueprintStore();\n\n  async triggerInspect(taskId) {\n    return this.store.applyObserverNote({ taskId });\n  }\n}\n".into(),
                                    class_names: vec!["ObserverDaemon".into()],
                                },
                                BlueprintModule {
                                    namespace: "plugin.kg".into(),
                                    rel_file: "plugin/kg.js".into(),
                                    code: "export class KnowledgeGraph {\n  static anchors = ['src/server/builtin_plugins/blueprint/knowledge_graph.rs:1'];\n  indexModules(modules) {\n    return modules.length;\n  }\n}\n".into(),
                                    class_names: vec!["KnowledgeGraph".into()],
                                },
                            ],
                            module_errors: Vec::new(),
                        });
                        if show_agent {
                            self.state.blueprint.agent.open = true;
                            self.state.blueprint.agent.blocks = vec![
                                TranscriptBlock::User {
                                    seq: 1,
                                    turn: 1,
                                    text: "分析 BlueprintStore 的影响面，并校验所有红线约束是否完整。".into(),
                                    studio_badge: None,
                                    attachments: Vec::new(),
                                    interjection: false,
                                },
                                TranscriptBlock::Tool {
                                    seq: 2,
                                    call_id: "bp-c1".into(),
                                    name: "blueprint__search".into(),
                                    meta: tool_format::classify_tool(
                                        "blueprint__search",
                                        &json!({"query": "BlueprintStore"}),
                                        &json!({"ok": true}),
                                        "done",
                                        Some(38),
                                    ),
                                    status: "done".into(),
                                    full_args: Default::default(),
                                    full_result: Default::default(),
                                detail_seq: None,
                                    result_preview: String::new(),
                                },
                                TranscriptBlock::Assistant {
                                    seq: 3,
                                    turn: 1,
                                    text: "已核对 4 个可执行 JS 类实体与 3 条关系边：\n1. BlueprintStore 受 AgentService 与 ObserverDaemon 共同依赖；\n2. 下游 KnowledgeGraph 具备 guards 守卫边；\n3. 所有锚点文件均存在且无漂移，画布已同步更新。".into(),
                                    reasoning: String::new(),
                                    streaming: false,
                                    tool_progress: None,
                                    question: None,
                                },
                            ];
                        }
                    }
            _ => return false,
        }
        true
    }
}
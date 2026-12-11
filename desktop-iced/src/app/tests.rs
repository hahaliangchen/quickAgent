//! Unit tests for QuickAgentApp permissions, chat continuation, and queues.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Size;
use serde_json::json;
use std::sync::Arc;

#[cfg(test)]
mod permission_tests {
    use super::*;

    fn chat(id: &str, mode: Option<&str>) -> TaskItem {
        serde_json::from_value(json!({"task_id": id, "permission_mode": mode})).unwrap()
    }

    fn model_task(id: &str, provider: &str, model: &str, status: &str, updated_at: i64) -> TaskItem {
        serde_json::from_value(json!({
            "task_id": id, "status": status, "provider_name": provider, "model": model,
            "updated_at": updated_at, "reasoning_effort": "high", "fast_mode": true,
        })).unwrap()
    }

    #[test]
    fn daily_report_page_requires_kernel_capability() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let open = || Message::OpenPluginPage(Some("daily-report".into()));
        let _ = app.update(open());
        assert!(app.state.active_plugin_page.is_none());

        app.state.plugins_inventory = Some(PluginsInventory {
            daily_report_available: true,
            ..Default::default()
        });
        let _ = app.update(open());
        assert_eq!(app.state.active_plugin_page.as_deref(), Some("daily-report"));
    }

    #[test]
    fn main_drafts_follow_code_chat_and_old_sessions_independently() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.tasks = vec![
            TaskItem { task_id: "old-code".into(), kind: Some("code".into()), ..Default::default() },
            TaskItem {
                task_id: "old-chat".into(), kind: Some("chat".into()),
                workspace: Some("chat-assets".into()), ..Default::default()
            },
        ];
        app.state.set_draft("new code");
        app.state.composer_attachments.push("code.png".into());
        let _ = app.update(Message::SetSidebarMode(SidebarMode::Chat));
        assert!(app.state.draft.is_empty());
        assert!(app.state.composer_attachments.is_empty());
        app.state.set_draft("new chat");
        let _ = app.update(Message::StartNewChat);
        assert_eq!(app.state.draft, "new chat");
        let _ = app.update(Message::SelectTask("old-chat".into()));
        assert_eq!(app.state.sidebar_mode, SidebarMode::Chat);
        assert!(app.state.draft.is_empty());
        app.state.set_draft("old chat follow-up");
        let _ = app.update(Message::StartNewChat);
        assert_eq!(app.state.draft, "new chat");
        let _ = app.update(Message::SetSidebarMode(SidebarMode::Code));
        assert_eq!(app.state.draft, "new code");
        assert_eq!(app.state.composer_attachments, ["code.png"]);
        let _ = app.update(Message::SelectTask("old-code".into()));
        assert!(app.state.draft.is_empty());
        assert!(app.state.composer_attachments.is_empty());
        let _ = app.update(Message::StartNewChat);
        assert_eq!(app.state.draft, "new code");
        let _ = app.update(Message::SelectTask("old-chat".into()));
        assert_eq!(app.state.sidebar_mode, SidebarMode::Chat);
        assert_eq!(app.state.draft, "old chat follow-up");
        let _ = app.update(Message::StartNewChat);
        assert_eq!(app.state.draft, "new chat");
        assert!(app.state.composer_attachments.is_empty());
    }

    #[test]
    fn delayed_clipboard_attachment_returns_to_its_originating_draft() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let origin = app.state.composer_origin(PermissionTarget::Main);
        let _ = app.update(Message::SetSidebarMode(SidebarMode::Chat));
        let _ = app.update(Message::ComposerPasteResolved {
            origin, files: vec!["late.png".into()], fallback_text: None,
        });
        assert!(app.state.composer_attachments.is_empty());
        let _ = app.update(Message::SetSidebarMode(SidebarMode::Code));
        assert_eq!(app.state.composer_attachments, ["late.png"]);
    }

    #[test]
    fn side_drafts_keep_their_attachments_and_autocomplete_separate() {
        use PermissionTarget::{CodeChat, Main};
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.set_draft("main draft");
        let _ = app.update(Message::CodeChatSelectTask("side-a".into()));
        app.state.set_code_chat_draft("first line\n  @sr");
        let origin = app.state.composer_origin(CodeChat);
        let workspace = app.state.composer_workspace(CodeChat);
        let suggestions = || Message::WorkspaceFileMatches(origin.clone(), workspace.clone(), "sr".into(), vec!["src/main.rs".into()]);
        let _ = app.update(suggestions());
        assert_eq!(app.state.code_chat.file_suggestions, ["src/main.rs"]);
        let _ = app.update(Message::CompleteComposer(CodeChat, "@src/main.rs ".into()));
        assert_eq!(app.state.code_chat.draft, "first line\n  @src/main.rs ");
        assert!(app.state.code_chat.file_suggestions.is_empty());
        let _ = app.update(Message::CodeChatSelectTask("side-b".into()));
        let _ = app.update(suggestions());
        let _ = app.update(Message::ComposerFilesPicked(origin, vec!["side.png".into()]));
        let main = app.state.composer_origin(Main);
        let _ = app.update(Message::ComposerFilesPicked(main, vec!["main.png".into()]));
        assert!(app.state.code_chat.attachments.is_empty() && app.state.code_chat.file_suggestions.is_empty());
        let _ = app.update(Message::CodeChatSelectTask("side-a".into()));
        assert_eq!(app.state.code_chat.draft, "first line\n  @src/main.rs ");
        assert_eq!(app.state.code_chat.attachments, ["side.png"]);
        assert_eq!(app.state.draft, "main draft");
        assert_eq!(app.state.composer_attachments, ["main.png"]);
    }

    #[test]
    fn changing_the_new_chat_model_does_not_change_saved_models_or_resume_options() {
        use PermissionTarget::{CodeChat, Main};
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.settings_summary = Some(SettingsSummary::default());
        let _ = app.update(Message::TasksRefreshed(vec![
            model_task("old", "original", "original-model", "completed", 10),
            model_task("side", "side-provider", "side-model", "draft", 10),
        ]));
        let _ = app.update(Message::CommitModelSelection {
            target: ModelPickerTarget::Main, provider: "deepseek".into(),
            model: "deepseek-flash".into(), effort: "low".into(),
        });
        assert_eq!(app.state.new_turn_generation(Main).unwrap().model, "deepseek-flash");
        let _ = app.update(Message::SelectTask("old".into()));
        let _ = app.update(Message::CodeChatSelectTask("side".into()));
        let _ = app.update(Message::OpenModelPicker(ModelPickerTarget::Main));
        let old = app.state.composer_generation(Main);
        assert_eq!((&*old.provider, &*old.model, &*old.effort, old.fast),
            ("original", "original-model", "high", true));
        assert_eq!(app.state.model_picker.focused_model, Some((old.provider, old.model)));
        assert_eq!(app.state.new_turn_generation(Main), None);
        let side = app.state.new_turn_generation(CodeChat).unwrap();
        assert_eq!((&*side.provider, &*side.model), ("side-provider", "side-model"));
        app.state.active_task_id = None;
        assert_eq!(app.state.composer_generation(Main).model, "deepseek-flash");
    }

    #[test]
    fn saved_model_updates_only_its_session_and_survives_an_older_list_reply() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let old = model_task("old", "original", "original-model", "completed", 10);
        let other = model_task("other", "other", "other-model", "completed", 10);
        let _ = app.update(Message::TasksRefreshed(vec![old.clone(), other.clone()]));
        let _ = app.update(Message::SelectTask("other".into()));
        app.state.saving_models.insert("old".into());
        let _ = app.update(Message::ModelSaved {
            task_id: "old".into(), result: Ok(model_task("old", "new", "new-model", "completed", 11)),
        });
        let _ = app.update(Message::TasksRefreshed(vec![old, other]));
        assert!(app.state.saving_models.is_empty());
        assert_eq!(app.state.composer_generation(PermissionTarget::Main).model, "other-model");
        let _ = app.update(Message::SelectTask("old".into()));
        assert_eq!(app.state.composer_generation(PermissionTarget::Main).model, "new-model");
    }

    #[test]
    fn restores_permissions_independently_from_the_kernel_after_restart() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let _ = app.update(Message::TasksRefreshed(vec![
            chat("main", Some("full_access")),
            chat("companion", Some("auto_review")),
            chat("legacy", None),
            chat("unknown", Some("future_mode")),
        ]));
        let _ = app.update(Message::SelectTask("main".into()));
        let _ = app.update(Message::CodeChatSelectTask("companion".into()));
        assert_eq!(app.state.permission_mode(PermissionTarget::Main), "full_access");
        assert_eq!(app.state.permission_mode(PermissionTarget::CodeChat), "auto_review");
        for id in ["legacy", "unknown"] {
            let _ = app.update(Message::SelectTask(id.into()));
            assert_eq!(app.state.permission_mode(PermissionTarget::Main), "ask");
        }
        let _ = app.update(Message::StartNewChat);
        let _ = app.update(Message::CodeChatNewSession);
        assert_eq!(app.state.permission_mode(PermissionTarget::Main), "ask");
        assert_eq!(app.state.permission_mode(PermissionTarget::CodeChat), "ask");
    }

    #[test]
    fn confirming_full_access_cannot_apply_to_a_different_session() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let _ = app.update(Message::SelectTask("first".into()));
        let _ = app.update(Message::SelectPermissionMode(PermissionTarget::Main, "full_access".into()));
        assert!(app.state.risk_confirm_target.is_some());
        let _ = app.update(Message::StartNewChat);
        let _ = app.update(Message::ToggleRiskAcknowledge);
        let _ = app.update(Message::ConfirmFullAccess);
        assert!(app.state.risk_confirm_target.is_none());
        assert_eq!(app.state.permission_mode(PermissionTarget::Main), "ask");
    }
}

#[cfg(test)]
mod chat_continuation_tests {
    use super::*;

    fn event(seq: i64, event_type: &str, data: serde_json::Value) -> AgentEventItem {
        AgentEventItem { seq, time: 0, event_type: event_type.into(), data }
    }

    #[test]
    fn expanded_history_output_is_released_on_close_or_session_change() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let task_id = "old-session".to_owned();
        app.state.active_task_id = Some(task_id.clone());
        let preview = event(2, "tool/result", json!({
            "callId":"read-1", "output":"preview", "truncated":true, "detail_seq":2
        }));
        let call = event(1, "tool/call", json!({"name":"io.read", "callId":"read-1"}));
        assert!(app.state.apply_chat_events(vec![call, preview]));
        let raw = json!({"lines": "完整输出\n".repeat(2000)});
        let full = compact_tool_result(&event(2, "tool/result", json!({"output":raw})));
        let loaded = || Message::ToolDetailLoaded {
            task_id: task_id.clone(), seq: 1, detail_seq: 2, result: Ok(full.clone()),
        };
        let _ = app.update(Message::ToggleToolExpand(1));
        app.state.pending_tool_details.insert(1);
        let _ = app.update(loaded());
        let text = app.state.tool_details[&1].to_string_lossy();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap(), raw);
        let _ = app.update(Message::ToggleToolExpand(1));
        assert!(app.state.tool_details.is_empty());
        let _ = app.update(loaded());
        assert!(app.state.tool_details.is_empty());

        let _ = app.update(Message::ToggleToolExpand(1));
        app.state.pending_tool_details.insert(1);
        let _ = app.update(loaded());
        let _ = app.update(Message::SelectTask("new-session".into()));
        let _ = app.update(loaded());
        assert!(app.state.tool_details.is_empty() && app.state.expanded_tools.is_empty());
        assert!(app.state.transcript_blocks.is_empty());
    }

    #[test]
    fn side_transcript_disclosures_and_lazy_results_do_not_leak_across_tasks() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let events = || vec![
            event(1, "tool/call", json!({"name":"io.read", "callId":"read-1"})),
            event(2, "tool/result", json!({"callId":"read-1", "output":"preview", "truncated":true, "detail_seq":2})),
        ];
        app.state.active_task_id = Some("main".into());
        app.state.apply_chat_events(events());
        let _ = app.update(Message::CodeChatSelectTask("side".into()));
        let _ = app.update(Message::CodeChatEventsLoaded { task_id: "side".into(), events: events() });
        let _ = app.update(Message::SideTranscript("side".into(), SideTranscriptAction::ToggleProcess(1)));
        let _ = app.update(Message::SideTranscript("side".into(), SideTranscriptAction::ToggleTool(1)));
        let _ = app.update(Message::SideTranscript("side".into(), SideTranscriptAction::ToggleJson("1.root".into())));
        let _ = app.update(Message::SideTranscript("side".into(), SideTranscriptAction::TogglePlan(false)));
        assert!(app.state.code_chat.expanded_process.contains(&1));
        assert!(app.state.code_chat.expanded_tools.contains(&1));
        assert!(app.state.code_chat.toggled_json_paths.contains("1.root"));
        assert_eq!(app.state.code_chat.plan_expanded, Some(false));
        assert!(app.state.expanded_process.is_empty() && app.state.expanded_tools.is_empty());
        assert!(app.state.toggled_json_paths.is_empty() && app.state.plan_expanded.is_none());
        assert_eq!(app.state.chat_disclosure_revision, 0);

        let loaded = || SideTranscriptAction::ToolDetailLoaded { seq: 1, detail_seq: 2,
            result: Ok(compact_tool_result(&event(2, "tool/result", json!({"output":"full"})))),
        };
        app.state.code_chat.pending_tool_details.insert(1);
        let _ = app.update(Message::SideTranscript("side".into(), loaded()));
        assert!(app.state.code_chat.tool_details.contains_key(&1));
        assert!(app.state.tool_details.is_empty());

        let _ = app.update(Message::CodeChatSelectTask("other".into()));
        let _ = app.update(Message::CodeChatEventsLoaded { task_id: "other".into(), events: events() });
        assert!(app.state.code_chat.expanded_process.is_empty() && app.state.code_chat.toggled_json_paths.is_empty());
        let _ = app.update(Message::SideTranscript("other".into(), SideTranscriptAction::ToggleTool(1)));
        app.state.code_chat.pending_tool_details.insert(1);
        let _ = app.update(Message::SideTranscript("side".into(), loaded()));
        assert!(app.state.code_chat.tool_details.is_empty());
        assert!(app.state.code_chat.pending_tool_details.contains(&1));
    }

    #[test]
    fn side_transcript_evidence_tracks_snapshot_delta_and_reset() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_task_id = Some("main".into());
        app.state.code_chat.task_id = Some("side".into());
        let events = vec![
            event(1, "turn/start", json!({"turn":1})),
            event(2, "plan/updated", json!({"steps":[{"title":"Read", "status":"running"}]})),
            event(3, "workspace/changes", json!({"turn":1,"files":[{"path":"side.rs","added":3}]})),
            event(4, "tool/result", json!({"callId":"image-1","artifact_id":"pic"})),
        ];
        let _ = app.update(Message::CodeChatEventsLoaded { task_id: "side".into(), events });
        let side = &app.state.code_chat.evidence;
        assert_eq!(side.plan.len(), 1);
        assert_eq!(side.changes[0].files[0].path, "side.rs");
        assert_eq!(side.visuals[0].task_id, "side");
        assert!(app.state.cached_plan.is_empty() && app.state.cached_changes.is_empty() && app.state.cached_visuals.is_empty());

        let _ = app.update(Message::CodeChatEventsDelta { task_id: "side".into(), reset: false, high_water: Some(6), events: vec![
            event(5, "workspace/changes", json!({"turn":1,"files":[{"path":"side.rs","reverted":true}]})),
            event(6, "turn/start", json!({"turn":2})),
        ] });
        let side = &app.state.code_chat.evidence;
        assert!(side.changes[0].files[0].reverted && side.plan.is_empty());
        assert_eq!(side.visuals.len(), 1);
        let _ = app.update(Message::CodeChatEventsDelta {
            task_id: "side".into(), reset: true, high_water: Some(0), events: vec![],
        });
        let side = &app.state.code_chat.evidence;
        assert!(side.changes.is_empty() && side.visuals.is_empty());
    }

    #[test]
    fn side_transcript_shares_main_history_and_survives_session_switch() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_task_id = Some("same".into());
        app.state.code_chat.task_id = Some("same".into());
        app.state.code_chat.open = true;
        let _ = app.update(Message::TaskEventsLoaded { task_id: "same".into(), events: vec![
            event(1, "user/message", json!({"text":"first"})),
        ] });
        assert!(std::sync::Arc::ptr_eq(&app.state.transcript_blocks, &app.state.code_chat.blocks));
        let shared = std::sync::Arc::as_ptr(&app.state.transcript_blocks);
        let _ = app.update(Message::TaskEventsDelta {
            task_id: "same".into(), task: None, reset: false, high_water: Some(2),
            events: vec![event(2, "user/message", json!({"text":"second"}))],
        });
        assert!(std::sync::Arc::ptr_eq(&app.state.transcript_blocks, &app.state.code_chat.blocks));
        assert_eq!(std::sync::Arc::as_ptr(&app.state.transcript_blocks), shared);
        assert_eq!(app.state.transcript_blocks.len(), 2);
        let _ = app.update(Message::SelectTask("different".into()));
        assert!(app.state.transcript_blocks.is_empty());
        assert_eq!(app.state.code_chat.blocks.len(), 2);
    }

    #[test]
    fn main_reset_replaces_mirrored_side_evidence_and_disclosures() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_task_id = Some("same".into());
        app.state.code_chat.task_id = Some("same".into());
        app.state.code_chat.open = true;
        let _ = app.update(Message::TaskEventsLoaded { task_id: "same".into(), events: vec![
            event(1, "workspace/changes", json!({"turn":1,"files":[{"path":"same.rs","added":3}]})),
            event(2, "assistant/message", json!({"text":"before reset"})),
        ] });
        assert_eq!(app.state.code_chat.evidence.changes.len(), 1);
        app.state.code_chat.expanded_process.insert(2);

        let _ = app.update(Message::TaskEventsDelta { task_id: "same".into(), task: None,
            reset: true, high_water: Some(1), events: vec![event(1, "turn/start", json!({"turn":1}))],
        });
        assert_eq!(app.state.code_chat.events.tail, Some(1));
        assert!(app.state.code_chat.evidence.changes.is_empty());
        assert!(app.state.code_chat.expanded_process.is_empty());
    }

    #[test]
    fn continuing_chat_keeps_history_scroll_and_polling_appends_new_events() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let task_id = "existing-session".to_string();
        app.state.active_task_id = Some(task_id.clone());
        let first = event(1, "user/message", json!({"text":"earlier message"}));
        let tool = event(2, "tool/call", json!({"name":"io.read", "callId":"read-1"}));
        assert!(app.state.apply_chat_events(vec![first.clone(), tool.clone()]));
        app.state.chat_history_start = Some(0);
        app.state.chat_scrolled_away = true;
        app.state.expanded_process.insert(2);

        let _ = app.update(Message::ComposerSent {
            task_id: task_id.clone(), target: PermissionTarget::Main, session: Some(task_id.clone()),
            request_id: "test-send".into(), result: Ok(SendReceipt::default()), item: QueuedPrompt { text: "follow-up".into(), attachments: Vec::new(), context: None },
            queue_index: None,
        });
        assert!(!app.state.loading_task);
        assert_eq!(app.state.chat_history_start, Some(0));
        assert!(app.state.chat_scrolled_away && app.state.expanded_process.contains(&2));
        assert_eq!(app.state.events.fingerprint().0, 2);
        assert_eq!(app.state.transcript_blocks.len(), 2);
        let result = event(3, "tool/result", json!({"callId":"read-1", "output":"done"}));
        let next = event(4, "user/message", json!({"text":"follow-up"}));
        let snapshot = vec![first.clone(), tool, result, next];
        let _ = app.update(Message::TaskPolled {
            task_id: task_id.clone(), task: None, events: Some(snapshot),
        });
        assert!(matches!(&app.state.transcript_blocks[0], TranscriptBlock::User { text, .. } if text == "earlier message"));
        assert!(matches!(&app.state.transcript_blocks[1], TranscriptBlock::Tool { status, .. } if status == "done"));
        assert!(matches!(&app.state.transcript_blocks[2], TranscriptBlock::User { text, .. } if text == "follow-up"));
        for events in [None, Some(vec![first])] {
            let _ = app.update(Message::TaskPolled { task_id: task_id.clone(), task: None, events });
            assert_eq!(app.state.transcript_blocks.len(), 3);
        }
    }

    #[test]
    fn accepted_prompt_stays_visible_until_its_turn_arrives_on_an_older_kernel() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let item = QueuedPrompt { text: "first prompt".into(), attachments: Vec::new(), context: None };
        let target = PermissionTarget::Main;
        app.state.pending_user_messages.push(PendingUserMessage::new("local".into(), target, None, &item.text, &[]));
        let _ = app.update(Message::ComposerSent {
            target, session: None, task_id: "new-session".into(), request_id: "local".into(),
            item, queue_index: None, result: Ok(SendReceipt { turn: Some(1), seq: None }),
        });
        assert!(!app.state.loading_task);
        assert_eq!(app.state.active_task_id.as_deref(), Some("new-session"));
        assert_eq!(app.state.visible_pending(target).count(), 1);
        let _ = app.update(Message::TaskPolled {
            task_id: "new-session".into(), task: None,
            events: Some(vec![event(1, "turn/start", json!({"turn":1}))]),
        });
        assert_eq!(app.state.visible_pending(target).count(), 1);
        let _ = app.update(Message::TaskPolled {
            task_id: "new-session".into(), task: None,
            events: Some(vec![event(1, "turn/start", json!({"turn":1})),
                event(2, "user/message", json!({"turn":1,"text":"first prompt"}))]),
        });
        assert_eq!(app.state.visible_pending(target).count(), 0);
        assert_eq!(app.state.transcript_blocks.len(), 1);
    }

    #[test]
    fn queue_keeps_attachments_and_isolated_drafts_in_both_composers() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        use PermissionTarget::{CodeChat, Main};
        app.state.active_task_id = Some("a".into());
        app.state.code_chat.task_id = Some("b".into());
        app.state.composer_attachments = vec!["a.png".into()];
        app.state.set_code_chat_draft("伴随消息");
        app.state.code_chat.attachments = vec!["b.png".into()];
        let _ = app.update(Message::QueuePrompt);
        let _ = app.update(Message::CodeChatQueuePrompt);
        assert!(!app.state.composer_has_content(Main));
        assert!(!app.state.composer_has_content(CodeChat));
        assert_eq!(app.state.prompt_queue(Main).unwrap().items[0].attachments, ["a.png"]);
        app.state.active_task_id = Some("switched".into());
        assert!(app.state.prompt_queue(Main).is_none());
        app.state.active_task_id = Some("a".into());
        app.state.set_code_chat_draft("新草稿");
        app.state.code_chat.attachments = vec!["b.png".into(), "new.png".into()];
        let _ = app.update(Message::QueueAction(CodeChat, QueueAction::Edit(0)));
        assert_eq!(app.state.code_chat.draft, "伴随消息\n新草稿");
        assert_eq!(app.state.code_chat.attachments, ["b.png", "new.png"]);
        assert!(app.state.prompt_queue(CodeChat).unwrap().items.is_empty());
    }

    #[test]
    fn failed_queue_send_restores_original_session_without_overwriting_new_draft() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        use PermissionTarget::Main;
        app.state.active_task_id = Some("other".into());
        app.state.set_draft("新草稿");
        app.state.composer_attachments = vec!["new.png".into()];
        let item = QueuedPrompt { text: "queued".into(), attachments: vec!["queued.png".into()], context: None };
        let _ = app.update(Message::ComposerSent {
            target: Main, session: Some("original".into()), task_id: "original".into(),
            request_id: "test-failed-send".into(),
            item: item.clone(), queue_index: Some(0), result: Err("network error".into()),
        });
        assert!(app.state.prompt_queue(Main).is_none());
        assert_eq!(app.state.draft, "新草稿");
        assert_eq!(app.state.composer_attachments, ["new.png"]);
        app.state.active_task_id = Some("original".into());
        let queue = app.state.prompt_queue(Main).unwrap();
        assert_eq!(queue.items, [item]);
        assert!(queue.paused);
    }

    #[test]
    fn clicking_an_answer_keeps_the_composer_draft_and_ignores_duplicate_or_stale_clicks() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_task_id = Some("question-chat".into());
        app.state.client = Some(Arc::new(KernelClient::test_client()));
        app.state.tasks.push(serde_json::from_value(json!({"task_id":"question-chat","status":"completed"})).unwrap());
        app.state.set_draft("My own draft");
        let reply = event(2, "assistant/message", json!({
            "message":{"content":"What next?"},
            "user_question":{"question":"What next?","options":[
                {"label":"Option A","recommended":true}, {"label":"Option B"},
            ]}
        }));
        assert!(app.state.apply_chat_events(vec![reply.clone()]));
        let _ = app.update(Message::AnswerQuestion(PermissionTarget::Main, "wrong-chat".into(), 2, 0));
        assert!(app.state.visible_pending(PermissionTarget::Main).next().is_none());
        for _ in 0..2 {
            let _ = app.update(Message::AnswerQuestion(PermissionTarget::Main, "question-chat".into(), 2, 1));
        }
        assert_eq!(app.state.draft, "My own draft");
        let messages: Vec<_> = app.state.visible_pending(PermissionTarget::Main).map(|pending| pending.body.as_str()).collect();
        assert_eq!(messages, ["Option B"]);
        let answer = event(3, "user/message", json!({"text":"My own answer"}));
        assert!(app.state.apply_chat_events(vec![reply, answer]));
        assert!(app.state.latest_question(PermissionTarget::Main).is_none());
    }

    #[test]
    fn copied_file_reference_does_not_enter_the_text_editor() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let token = "[plan.md](file;file:///home/dev/plan.md)";
        let _ = app.update(Message::ComposerPasteResolved {
            origin: app.state.composer_origin(PermissionTarget::Main),
            files: Vec::new(), fallback_text: Some(format!("{token} 请核对")),
        });
        assert_eq!(app.state.draft.trim(), "请核对");
        assert_eq!(app.state.composer_attachments, [token]);
    }

    #[test]
    fn merge_special_model_settings_preserves_advanced_fields_when_unchanged() {
        let existing = serde_json::json!({
            "provider": "",
            "model": "",
            "reasoning_effort": "low",
            "context_window": 131072
        });
        let unchanged = crate::app::update_plugins_settings::merge_special_model_settings(
            Some(&existing),
            "",
            "",
        );
        assert_eq!(unchanged["reasoning_effort"], "low");
        assert_eq!(unchanged["context_window"], 131072);

        let changed_model = crate::app::update_plugins_settings::merge_special_model_settings(
            Some(&existing),
            "deepseek",
            "deepseek-chat",
        );
        assert_eq!(changed_model["provider"], "deepseek");
        assert_eq!(changed_model["model"], "deepseek-chat");
        assert!(changed_model.get("reasoning_effort").is_none());
        assert_eq!(changed_model["context_window"], 131072);
    }

    #[test]
    fn apply_orchestrator_fallback_auto_selects_first_compatible_model_and_preserves_valid() {
        let make_provider = |id: &str, api_type: &str, models: &[&str]| EditableProvider {
            id: id.into(),
            api_type: api_type.into(),
            models: models.iter().map(|m| (*m).to_owned()).collect(),
            ..EditableProvider::default()
        };

        // 1. Fresh install (empty orchestrator) skips unsupported api_type and selects first agent model.
        let providers = vec![
            make_provider("img-only", "openai-images", &["gpt-image-1"]),
            make_provider("openai", "openai-completions", &["gpt-4o", "gpt-4o-mini"]),
        ];
        let mut payload = serde_json::json!({
            "orchestrator_provider": null,
            "orchestrator_model": null,
            "reasoning_effort": "high",
            "fast_mode": true
        });
        crate::app::update_plugins_settings::apply_orchestrator_fallback(
            payload.as_object_mut().unwrap(),
            "",
            "",
            &providers,
        );
        assert_eq!(payload["orchestrator_provider"], "openai");
        assert_eq!(payload["orchestrator_model"], "gpt-4o");
        assert_eq!(payload["reasoning_effort"], "");
        assert_eq!(payload["fast_mode"], false);

        // 2. Existing valid selection is preserved untouched (including reasoning_effort & fast_mode).
        let mut preserved = serde_json::json!({
            "orchestrator_provider": "openai",
            "orchestrator_model": "gpt-4o-mini",
            "reasoning_effort": "medium",
            "fast_mode": true
        });
        crate::app::update_plugins_settings::apply_orchestrator_fallback(
            preserved.as_object_mut().unwrap(),
            "openai",
            "gpt-4o-mini",
            &providers,
        );
        assert_eq!(preserved["orchestrator_provider"], "openai");
        assert_eq!(preserved["orchestrator_model"], "gpt-4o-mini");
        assert_eq!(preserved["reasoning_effort"], "medium");
        assert_eq!(preserved["fast_mode"], true);

        // 3. Deleting the active provider falls back to another compatible provider, or clears when none left.
        let mut deleted_active = serde_json::json!({
            "orchestrator_provider": "removed",
            "orchestrator_model": "old-model",
            "reasoning_effort": "high",
            "fast_mode": true
        });
        crate::app::update_plugins_settings::apply_orchestrator_fallback(
            deleted_active.as_object_mut().unwrap(),
            "removed",
            "old-model",
            &providers,
        );
        assert_eq!(deleted_active["orchestrator_provider"], "openai");
        assert_eq!(deleted_active["orchestrator_model"], "gpt-4o");
        assert_eq!(deleted_active["reasoning_effort"], "");
        assert_eq!(deleted_active["fast_mode"], false);

        let mut none_left = serde_json::json!({
            "orchestrator_provider": "openai",
            "orchestrator_model": "gpt-4o",
            "reasoning_effort": "high",
            "fast_mode": true
        });
        crate::app::update_plugins_settings::apply_orchestrator_fallback(
            none_left.as_object_mut().unwrap(),
            "openai",
            "gpt-4o",
            &[make_provider("img-only", "openai-images", &["gpt-image-1"])],
        );
        assert!(none_left["orchestrator_provider"].is_null());
        assert!(none_left["orchestrator_model"].is_null());
        assert_eq!(none_left["reasoning_effort"], "");
        assert_eq!(none_left["fast_mode"], false);
    }

    #[test]
    fn memory_diagnostics_combines_frontend_backend_and_opens_tab() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let fe = crate::kernel::sample_self_memory()
            .expect("native self memory sampling must work on Linux/Windows/macOS");
        assert!(fe.rss_bytes > 0);
        app.state.memory_diag.record_frontend_sample(crate::kernel::SelfProcessMemory {
            pid: 1001,
            rss_bytes: 100 * 1024 * 1024,
            peak_rss_bytes: 120 * 1024 * 1024,
            pss_bytes: Some(90 * 1024 * 1024),
            threads: Some(8),
        });
        let report = crate::kernel::MemoryDiagnosticsReport {
            sampled_at_ms: 1_796_261_234_567,
            platform: "linux".into(),
            warn_threshold_bytes: 512 * 1024 * 1024,
            alert: false,
            backend: crate::kernel::BackendMemoryInfo {
                pid: 2002,
                rss_bytes: 40 * 1024 * 1024,
                peak_rss_bytes: 60 * 1024 * 1024,
                pss_bytes: Some(36 * 1024 * 1024),
                threads: Some(12),
                active_tasks: 2,
            },
            plugins: vec![crate::kernel::PluginMemoryInfo {
                id: "db".into(),
                pid: 3003,
                port: Some(41234),
                rss_bytes: 5 * 1024 * 1024,
                peak_rss_bytes: 5 * 1024 * 1024,
                pss_bytes: Some(4 * 1024 * 1024),
                threads: Some(3),
            }],
            plugins_total_rss_bytes: 5 * 1024 * 1024,
            plugins_peak_rss_bytes: 5 * 1024 * 1024,
            total_rss_bytes: 45 * 1024 * 1024,
            total_peak_rss_bytes: 65 * 1024 * 1024,
            total_peak_at_ms: 1_796_261_200_000,
        };
        let _ = app.update(Message::MemoryDiagnosticsLoaded(Ok(report)));
        assert!(app.state.memory_diag.combined_rss_bytes >= 45 * 1024 * 1024);
        assert!(app.state.memory_diag.compact_pill_label().is_some());

        let _ = app.update(Message::OpenMemoryDiagnostics);
        assert_eq!(app.state.active_modal, Some(ModalKind::Settings));
        assert_eq!(app.state.settings_tab, SettingsTab::Diagnostics);
    }

    #[test]
    fn usage_stats_tab_tracks_range_ignores_stale_results_and_renders() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let _ = app.update(Message::OpenSettingsTab(SettingsTab::Usage));
        assert_eq!(app.state.active_modal, Some(ModalKind::Settings));
        assert_eq!(app.state.settings_tab, SettingsTab::Usage);
        assert_eq!(app.state.usage_stats.range, UsageRange::All);

        let report_all = UsageStatsReport {
            range: "all".into(),
            bucket_granularity: "month".into(),
            generated_at_ms: 1_796_867_000_000,
            request_count: 10,
            session_count: 2,
            input_tokens: 1_000_000,
            uncached_input_tokens: 150_000,
            cached_tokens: 850_000,
            cache_write_tokens: 0,
            output_tokens: 50_000,
            reasoning_tokens: 12_000,
            total_tokens: 1_050_000,
            cache_hit_pct: 85.0,
            costs: vec![
                UsageCurrencyCost {
                    currency: "USD".into(),
                    amount: 12.34,
                    request_count: 8,
                },
                UsageCurrencyCost {
                    currency: "CNY".into(),
                    amount: 5.67,
                    request_count: 2,
                },
            ],
            unpriced_requests: 0,
            first_timestamp_ms: Some(1_796_800_000_000),
            last_timestamp_ms: Some(1_796_867_000_000),
            models: vec![ModelUsageItem {
                provider: "subapi".into(),
                model: "gpt-6.2-sol".into(),
                request_count: 8,
                session_count: 2,
                input_tokens: 900_000,
                uncached_input_tokens: 100_000,
                cached_tokens: 800_000,
                cache_write_tokens: 0,
                output_tokens: 40_000,
                reasoning_tokens: 12_000,
                total_tokens: 940_000,
                cache_hit_pct: 88.9,
                costs: vec![UsageCurrencyCost {
                    currency: "USD".into(),
                    amount: 12.34,
                    request_count: 8,
                }],
                unpriced_requests: 0,
                last_used_ms: 1_796_867_000_000,
            }],
            series: vec![],
            daily: vec![DailyUsageItem {
                date: "2026-12-10".into(),
                request_count: 10,
                input_tokens: 1_000_000,
                cached_tokens: 850_000,
                output_tokens: 50_000,
                total_tokens: 1_050_000,
                cache_hit_pct: 85.0,
                costs: vec![UsageCurrencyCost {
                    currency: "USD".into(),
                    amount: 12.34,
                    request_count: 8,
                }],
            }],
        };

        let _ = app.update(Message::UsageStatsLoaded {
            range: UsageRange::All,
            result: Ok(report_all.clone()),
        });
        assert_eq!(
            app.state.usage_stats.report.as_ref().map(|r| r.cache_hit_pct),
            Some(85.0)
        );

        // Switching range ignores stale responses from an earlier range.
        let _ = app.update(Message::SelectUsageRange(UsageRange::Last7Days));
        assert_eq!(app.state.usage_stats.range, UsageRange::Last7Days);
        let _ = app.update(Message::UsageStatsLoaded {
            range: UsageRange::All,
            result: Err("stale error".into()),
        });
        assert!(app.state.usage_stats.last_error.is_none());
        assert_eq!(app.state.usage_stats.report.as_ref(), Some(&report_all));

        // Ensure view builds cleanly across both pie & bar chart modes.
        let _ = app.view();
        let _ = app.update(Message::SelectUsagePieMode(UsagePieMode::ByComposition));
        let _ = app.update(Message::SelectUsageBarMode(UsageBarMode::ByModel));
        assert_eq!(app.state.usage_stats.pie_mode, UsagePieMode::ByComposition);
        assert_eq!(app.state.usage_stats.bar_mode, UsageBarMode::ByModel);
        let _ = app.view();
    }

    #[test]
    fn ssh_auto_jumps_on_new_live_call_links_code_chat_and_ignores_history_replay() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let task_id = "task-ssh-auto".to_owned();
        app.state.active_dock = ActiveDock::Home;
        app.state.active_task_id = Some(task_id.clone());

        let ssh_event = |seq: i64, cmd: &str| AgentEventItem {
            seq,
            time: seq * 1000,
            event_type: "tool/call".into(),
            data: serde_json::json!({
                "callId": format!("call-{seq}"),
                "name": "ssh__exec",
                "arguments": serde_json::json!({
                    "server_id": "srv-201",
                    "command": cmd,
                    "cwd": "/opt/rag-go"
                }).to_string()
            }),
        };

        // 1. Historical replay via TaskEventsLoaded must NOT jump to SSH dock.
        let history = vec![ssh_event(10, "ls -la")];
        let _ = app.update(Message::TaskEventsLoaded {
            task_id: task_id.clone(),
            events: history.clone(),
        });
        assert_eq!(app.state.active_dock, ActiveDock::Home);
        assert!(!app.state.code_chat.open);

        // 2. A newly observed live ssh__exec in TaskPolled auto-jumps to ActiveDock::Ssh,
        //    selects srv-201 + AI tab, and opens & links CodeChatDock to the session.
        let mut turn2 = history.clone();
        turn2.push(ssh_event(12, "ps aux | grep lightrag"));
        let _ = app.update(Message::TaskPolled {
            task_id: task_id.clone(),
            task: None,
            events: Some(turn2.clone()),
        });
        assert_eq!(app.state.active_dock, ActiveDock::Ssh);
        assert_eq!(app.state.ssh.selected_id.as_deref(), Some("srv-201"));
        assert_eq!(
            app.state.ssh.active_term_tab.as_deref(),
            Some("ai:task-ssh-auto:srv-201")
        );
        assert!(app.state.code_chat.open);
        assert_eq!(
            app.state.code_chat.task_id.as_deref(),
            Some("task-ssh-auto")
        );

        // 3. If the user manually returns to Home mid-turn, subsequent calls on the
        //    same (task, server) do NOT re-hijack focus.
        app.state.active_dock = ActiveDock::Home;
        let mut turn2_more = turn2.clone();
        turn2_more.push(ssh_event(14, "ss -ltnpH"));
        let _ = app.update(Message::TaskPolled {
            task_id: task_id.clone(),
            task: None,
            events: Some(turn2_more.clone()),
        });
        assert_eq!(app.state.active_dock, ActiveDock::Home);

        // 4. Starting a new turn resets auto-open dedup; follow_ai=false suppresses jumping.
        app.state.ssh.reset_auto_open_for_new_turn(&task_id);
        app.state.ssh.follow_ai = false;
        let mut turn3 = turn2_more.clone();
        turn3.push(ssh_event(16, "uptime"));
        let _ = app.update(Message::TaskPolled {
            task_id: task_id.clone(),
            task: None,
            events: Some(turn3),
        });
        assert_eq!(app.state.active_dock, ActiveDock::Home);
    }

    #[test]
    fn undo_turn_changes_refreshes_cached_changes_for_completed_task() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let task_id = "task-undo-card".to_owned();
        app.state.active_task_id = Some(task_id.clone());
        app.state.tasks.push(TaskItem {
            task_id: task_id.clone(),
            status: "cancelled".into(),
            ..Default::default()
        });

        let initial = vec![
            event(
                1,
                "workspace/changes",
                json!({
                    "turn": 1,
                    "undo_available": true,
                    "files": [{"path": "frontend/src/App.tsx", "added": 5, "deleted": 1, "reverted": false}]
                }),
            ),
        ];
        let _ = app.update(Message::TaskEventsLoaded {
            task_id: task_id.clone(),
            events: initial.clone(),
        });
        assert_eq!(app.state.cached_changes.len(), 1);
        assert!(app.state.cached_changes[0].undo_available);
        assert!(!app.state.cached_changes[0].files[0].reverted);

        // After UndoTurnChanges posts, backend appends reverted workspace/changes event and
        // ApprovalDecided forces poll_main_chat even though status is cancelled (non-running).
        let mut after_undo = initial;
        after_undo.push(event(
            2,
            "workspace/changes",
            json!({
                "turn": 1,
                "undo_available": false,
                "reverted": true,
                "files": [{"path": "frontend/src/App.tsx", "added": 5, "deleted": 1, "reverted": true}]
            }),
        ));
        let _ = app.update(Message::TaskPolled {
            task_id,
            task: None,
            events: Some(after_undo),
        });
        assert_eq!(app.state.cached_changes.len(), 1);
        assert!(!app.state.cached_changes[0].undo_available);
        assert!(app.state.cached_changes[0].files[0].reverted);
    }

    #[test]
    fn aborted_turn_and_task_polled_without_events_still_clear_running_state() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 820.0), 1.0);
        let task_id = "task-abort-sync".to_owned();
        app.state.active_task_id = Some(task_id.clone());
        app.state.tasks = vec![TaskItem {
            task_id: task_id.clone(),
            status: "running".into(),
            ..Default::default()
        }];
        assert!(app.state.is_active_running());

        let _ = app.update(Message::TaskPolled {
            task_id: task_id.clone(),
            task: Some(TaskItem {
                task_id: task_id.clone(),
                status: "cancelled".into(),
                ..Default::default()
            }),
            events: None,
        });
        assert!(
            !app.state.is_active_running(),
            "terminal task status must still apply when events payload is None"
        );

        let aborted_events = vec![
            event(1, "user/message", json!({"text": "run check"})),
            event(2, "turn/end", json!({"turn": 1, "reason": {"kind": "aborted"}})),
        ];
        assert!(app.state.apply_chat_events(aborted_events));
        assert!(app.state.transcript_blocks.iter().any(|b| matches!(
            b,
            TranscriptBlock::TurnError { message, interrupted: true, .. } if message == "本轮对话已停止"
        )));
    }

    #[test]
    fn archivist_status_delta_updates_flow_turn_without_reloading_flow() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 820.0), 1.0);
        let task_id = "task-blueprint-live".to_owned();
        app.state.active_task_id = Some(task_id.clone());
        app.state.flow.task_id = Some(task_id.clone());
        app.state.flow.turn_statuses = vec![BlueprintTurnStatus {
            turn: 2, status: "summarizing".into(), ..Default::default()
        }];

        let _ = app.update(Message::TaskEventsDelta {
            task_id,
            task: None,
            events: vec![event(17, "blueprint/archivist_status", json!({
                "turn": 2, "status": "applied", "details": {
                    "touched_nodes": ["app.Auth"], "touched_edges": ["auth->store"],
                    "undo_id": "undo-1", "summary": "Merged verified auth facts"
                }
            }))],
            reset: false,
            high_water: Some(18),
        });

        let turn = app.state.flow.turn_statuses.iter().find(|turn| turn.turn == 2).unwrap();
        assert_eq!(turn.status, "applied");
        assert_eq!(turn.touched_nodes, ["app.Auth"]);
        assert_eq!(turn.touched_edges, ["auth->store"]);
        assert_eq!(turn.undo_id.as_deref(), Some("undo-1"));
        assert_eq!(turn.summary, "Merged verified auth facts");
    }

    #[test]
    fn incremental_task_events_delta_appends_updates_caches_and_recovers_on_reset() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 820.0), 1.0);
        let task_id = "task-inc-delta".to_owned();
        app.state.active_task_id = Some(task_id.clone());
        app.state.tasks = vec![TaskItem {
            task_id: task_id.clone(),
            status: "running".into(),
            ..Default::default()
        }];

        // Initial load
        let _ = app.update(Message::TaskEventsLoaded {
            task_id: task_id.clone(),
            events: vec![
                event(1, "user/message", json!({"turn": 1, "text": "hello"})),
                event(2, "plan/updated", json!({"turn": 1, "steps": [{"id": "s1", "title": "Step 1", "status": "in_progress"}]})),
            ],
        });
        assert_eq!(app.state.events.cursor(), Some(2));
        assert_eq!(app.state.cached_plan.len(), 1);
        assert_eq!(app.state.cached_plan[0].status, "in_progress");

        // Lock chat_history_start as dispatch_composer does on follow-up send.
        app.state.chat_history_start = Some(0);
        let initial_blocks = app.state.transcript_blocks.len();
        assert!(initial_blocks >= 1);

        // Incremental delta arrives
        let _ = app.update(Message::TaskEventsDelta {
            task_id: task_id.clone(),
            task: None,
            events: vec![
                event(3, "assistant/delta", json!({"turn": 1, "step": 1, "text": "working..."})),
                event(4, "plan/updated", json!({"turn": 1, "steps": [{"id": "s1", "title": "Step 1", "status": "done"}]})),
                event(5, "workspace/changes", json!({"turn": 1, "undo_available": true, "files": [{"path": "src/main.rs", "added": 3, "deleted": 1}]})),
            ],
            reset: false,
            high_water: Some(6),
        });
        assert_eq!(app.state.events.tail, Some(5));
        assert_eq!(app.state.events.cursor(), Some(6));
        assert_eq!(app.state.cached_plan[0].status, "done");
        assert_eq!(app.state.cached_changes.len(), 1);
        assert_eq!(app.state.cached_changes[0].files[0].path, "src/main.rs");
        let blocks_after_first_delta = app.state.transcript_blocks.len();
        assert!(blocks_after_first_delta >= 2);

        // Overlapping SSE + fallback poll race: an in-flight poll returns events starting at seq=3
        // (`<= cur_tail=5`) with `high_water`. Must NEVER wipe prior history (`seq=1` user message)!
        let _ = app.update(Message::TaskEventsDelta {
            task_id: task_id.clone(),
            task: None,
            events: vec![
                event(3, "assistant/delta", json!({"turn": 1, "step": 1, "text": "working..."})),
                event(4, "plan/updated", json!({"turn": 1, "steps": [{"id": "s1", "title": "Step 1", "status": "done"}]})),
            ],
            reset: false,
            high_water: Some(4),
        });
        assert_eq!(app.state.events.tail, Some(5));
        assert_eq!(app.state.transcript_blocks.len(), blocks_after_first_delta);
        assert!(matches!(
            app.state.transcript_blocks.first(),
            Some(TranscriptBlock::User { text, .. }) if text == "hello"
        ));

        // Partially overlapping delta (`seq=4..=7`) appends only strictly newer `seq=7` without wiping history.
        let _ = app.update(Message::TaskEventsDelta {
            task_id: task_id.clone(),
            task: None,
            events: vec![
                event(4, "plan/updated", json!({"turn": 1, "steps": [{"id": "s1", "title": "Step 1", "status": "done"}]})),
                event(7, "user/message", json!({"turn": 2, "text": "follow up"})),
            ],
            reset: false,
            high_water: Some(7),
        });
        assert_eq!(app.state.events.tail, Some(7));
        assert!(matches!(
            app.state.transcript_blocks.first(),
            Some(TranscriptBlock::User { text, .. }) if text == "hello"
        ));
        assert!(app.state.transcript_blocks.iter().any(|b| matches!(
            b,
            TranscriptBlock::User { text, .. } if text == "follow up"
        )));

        // Server-triggered reset (e.g. after Rewind) rebuilds cleanly and clears chat_history_start.
        app.state.chat_history_start = Some(2);
        let _ = app.update(Message::TaskEventsDelta {
            task_id: task_id.clone(),
            task: None,
            events: vec![event(1, "user/message", json!({"turn": 1, "text": "hello"}))],
            reset: true,
            high_water: Some(1),
        });
        assert_eq!(app.state.events.tail, Some(1));
        assert_eq!(app.state.events.cursor(), Some(1));
        assert_eq!(app.state.chat_history_start, None);
        assert!(app.state.cached_changes.is_empty());
        assert!(app.state.cached_plan.is_empty());
    }

    #[test]
    fn project_added_closes_modal_selects_workspace_and_starts_new_session() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_modal = Some(ModalKind::Workspace);
        app.state.sidebar_mode = SidebarMode::Chat;
        app.state.active_task_id = Some("old-task".into());
        app.state.hero_mode = false;
        app.state.new_project_path = r"D:\Oy中文项目".into();
        app.state.new_project_title = "Oy中文项目".into();

        // Failure keeps modal open & preserves user input with error toast.
        let _ = app.update(Message::ProjectAdded(Err("directory does not exist".into())));
        assert_eq!(app.state.active_modal, Some(ModalKind::Workspace));
        assert_eq!(app.state.new_project_path, r"D:\Oy中文项目");
        assert!(app.state.toasts.last().is_some_and(|t| t.is_error && t.text.contains("directory does not exist")));

        // Success closes modal, switches to Code mode + new workspace, and enters a fresh hero session.
        let created = ProjectItem {
            path: "D:/Oy中文项目".into(),
            title: "Oy中文项目".into(),
        };
        let _ = app.update(Message::ProjectAdded(Ok((created.clone(), vec![created]))));
        assert_eq!(app.state.active_modal, None);
        assert!(app.state.new_project_path.is_empty());
        assert!(app.state.new_project_title.is_empty());
        assert_eq!(app.state.sidebar_mode, SidebarMode::Code);
        assert_eq!(app.state.selected_workspace.as_deref(), Some("D:/Oy中文项目"));
        assert_eq!(app.state.active_task_id, None);
        assert!(app.state.hero_mode);
        assert!(app.state.toasts.last().is_some_and(|t| !t.is_error && t.text.contains("Oy中文项目")));
    }

    #[test]
    fn workspace_folder_picked_updates_auto_title_on_repick_and_preserves_custom_title() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let _ = app.update(Message::WorkspaceFolderPicked(Some(r"D:\Oy中文项目".into())));
        assert_eq!(app.state.new_project_path, r"D:\Oy中文项目");
        assert_eq!(app.state.new_project_title, "Oy中文项目");

        // Re-picking a different folder updates auto-derived title.
        let _ = app.update(Message::WorkspaceFolderPicked(Some(r"D:\enterpriseProject\my-app".into())));
        assert_eq!(app.state.new_project_path, r"D:\enterpriseProject\my-app");
        assert_eq!(app.state.new_project_title, "my-app");

        // Custom user-edited title is preserved when re-picking.
        app.state.new_project_title = "我的自定义项目名".into();
        let _ = app.update(Message::WorkspaceFolderPicked(Some(r"D:\other\repo".into())));
        assert_eq!(app.state.new_project_path, r"D:\other\repo");
        assert_eq!(app.state.new_project_title, "我的自定义项目名");
    }
}

#[cfg(test)]
mod architecture_guard_tests {
    use std::path::Path;

    fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn download_dir_setting_updates_effective_path_and_download_toast_exposes_open_dir() {
        use crate::QuickAgentApp;
        use crate::kernel::{DownloadedAsset, default_download_dir};
        use crate::state::Message;
        use iced::Size;

        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let custom = tempfile::tempdir().expect("temp download dir");
        let custom_str = custom.path().to_string_lossy().into_owned();

        let _ = app.update(Message::SettingsDownloadDirChanged(custom_str.clone()));
        assert_eq!(app.state.download_dir, custom_str);
        assert_eq!(app.state.effective_download_dir(), custom.path());

        let saved_file = custom.path().join("generated.png");
        let _ = app.update(Message::AssetDownloadFinished(Ok(DownloadedAsset {
            saved_path: saved_file,
            download_dir: custom.path().to_path_buf(),
            file_name: "generated.png".into(),
            already_in_dir: false,
        })));
        let toast = app.state.toasts.last().expect("download toast pushed");
        assert!(!toast.is_error);
        assert!(toast.text.contains("generated.png"));
        assert_eq!(toast.open_dir.as_deref(), Some(custom.path()));

        let _ = app.update(Message::ResetDownloadDir);
        assert!(app.state.download_dir.is_empty());
        assert_eq!(app.state.effective_download_dir(), default_download_dir());
    }

    #[test]
    fn rewind_confirm_dialog_opens_and_cancels_cleanly() {
        use crate::QuickAgentApp;
        use crate::state::{ConfirmAction, ConfirmDialogState, Message};
        use iced::Size;

        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let _ = app.update(Message::RequestConfirm(ConfirmDialogState {
            title: "确认回退到第 2 轮之前？".into(),
            body: "将撤销该轮及之后所有轮次的工作区文件改动与对话记录，并把本条消息填回输入框。此操作不可撤销。".into(),
            confirm_label: "确认回退".into(),
            action: ConfirmAction::RewindToTurn("task-1".into(), 2),
        }));
        let dlg = app.state.confirm_dialog.as_ref().expect("confirm dialog open");
        assert_eq!(dlg.confirm_label, "确认回退");
        assert!(matches!(dlg.action, ConfirmAction::RewindToTurn(ref tid, 2) if tid == "task-1"));

        let _ = app.update(Message::CancelConfirm);
        assert!(app.state.confirm_dialog.is_none());
    }

    #[test]
    fn add_project_error_preserves_inputs_and_shows_toast_while_success_selects_workspace() {
        use crate::QuickAgentApp;
        use crate::kernel::ProjectItem;
        use crate::state::{Message, ModalKind};
        use iced::Size;

        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.active_modal = Some(ModalKind::Workspace);
        app.state.new_project_path = r"D:\中文目录\behance项目".into();
        app.state.new_project_title = "behance项目".into();

        // Failure keeps user inputs and modal open, and surfaces an error toast.
        let _ = app.update(Message::ProjectAdded(Err("工作区目录不存在".into())));
        assert_eq!(app.state.active_modal, Some(ModalKind::Workspace));
        assert_eq!(app.state.new_project_path, r"D:\中文目录\behance项目");
        assert_eq!(app.state.new_project_title, "behance项目");
        assert!(
            app.state
                .toasts
                .iter()
                .any(|t| t.is_error && t.text.contains("工作区目录不存在"))
        );

        // Success clears inputs, closes modal, registers project, and selects it.
        let created = ProjectItem {
            path: r"D:\中文目录\behance项目".into(),
            title: "behance项目".into(),
        };
        let _ = app.update(Message::ProjectAdded(Ok((
            created.clone(),
            vec![created.clone()],
        ))));
        assert!(app.state.active_modal.is_none());
        assert!(app.state.new_project_path.is_empty());
        assert!(app.state.new_project_title.is_empty());
        assert_eq!(
            app.state.selected_workspace.as_deref(),
            Some(r"D:\中文目录\behance项目")
        );
        assert_eq!(app.state.projects.len(), 1);
    }

    #[test]
    fn settings_research_pricing_closes_modal_and_prefills_provider_models() {
        use crate::QuickAgentApp;
        use crate::kernel::{FullSettingsData, ModelCostEntry, ProviderEntry};
        use crate::state::{ActiveDock, Message, ModalKind};
        use iced::Size;
        use std::collections::HashMap;

        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let mut costs = HashMap::new();
        costs.insert(
            "gpt-6.2-sol".into(),
            ModelCostEntry {
                input: 2.5,
                output: 15.0,
                cache_read: Some(0.25),
                cache_write: None,
                currency: "USD".into(),
                source: Some("https://openai.com/api/pricing/".into()),
                updated_at: Some("2026-12-08".into()),
            },
        );
        assert_eq!(
            costs["gpt-6.2-sol"].compact_rate_summary(),
            "入 $2.50 / 出 $15 / 缓 $0.25 (每1M) · 2026-12-08"
        );
        app.state.full_settings = Some(FullSettingsData {
            providers: vec![ProviderEntry {
                id: "openai".into(),
                display_name: "OpenAI".into(),
                url: "https://api.openai.com/v1".into(),
                api_type: "openai-responses".into(),
                models: vec!["gpt-6.2-sol".into(), "gpt-5.4-mini".into()],
                has_api_key: true,
                model_costs: costs,
            }],
            ..Default::default()
        });
        app.state.active_modal = Some(ModalKind::Settings);
        let _ = app.update(Message::SettingsResearchPricing(Some("openai".into())));
        assert!(app.state.active_modal.is_none());
        assert_eq!(app.state.active_dock, ActiveDock::Home);
        assert!(app.state.draft.contains("pricing.update"));
        assert!(app.state.draft.contains("gpt-6.2-sol"));
        assert!(app.state.draft.contains("gpt-5.4-mini"));
    }

    #[test]
    fn no_desktop_iced_source_exceeds_2000_lines() {
        const MAX_LINES: usize = 2000;
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);
        assert!(!files.is_empty(), "desktop-iced/src should contain Rust sources");

        let mut offenders = Vec::new();
        for path in files {
            let content = std::fs::read_to_string(&path).expect("read .rs source");
            let line_count = content.lines().count();
            if line_count >= MAX_LINES {
                let rel = path
                    .strip_prefix(&src_dir)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                offenders.push(format!("{rel}: {line_count} lines (limit < {MAX_LINES})"));
            }
        }
        offenders.sort();
        assert!(
            offenders.is_empty(),
            "desktop-iced source files must stay strictly under {MAX_LINES} lines:\n{}",
            offenders.join("\n")
        );
    }
}


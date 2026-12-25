use super::changes_card::{changes_before_user, file_row_action, inline_changes_for_latest_turn, view_changes_card};
use super::process_row::{TranscriptRow, process_summary, transcript_rows};
use crate::kernel::{FileChangeEntry, TurnChangeSummary};
use crate::state::TranscriptBlock;

fn thought(seq: i64, reasoning: &str, text: &str) -> TranscriptBlock {
    TranscriptBlock::Assistant { seq, turn: 1, text: text.into(), reasoning: reasoning.into(), streaming: true, tool_progress: None, question: None }
}

fn tool(seq: i64, path: &str, status: &str) -> TranscriptBlock {
    let args = serde_json::json!({"path": path});
    let meta = crate::tool_format::classify_tool("io.read", &args, &serde_json::Value::Null, status, None);
    TranscriptBlock::Tool {
        seq, call_id: format!("call-{seq}"), name: "io.read".into(), meta, status: status.into(),
        full_args: args.to_string().into(), full_result: Default::default(),
        detail_seq: None, result_preview: String::new(),
    }
}

#[test]
fn folded_tool_summary_keeps_the_end_of_a_long_path() {
    let path = format!("desktop-iced/{}/final_marker.rs", "nested/".repeat(24));
    let summary = process_summary(&[tool(1, &path, "running")], true).0;
    assert!(summary.ends_with(&path), "{summary}");
}

#[test]
fn folded_row_tracks_current_tool_or_reasoning_and_keeps_answer_visible() {
    let mut blocks = vec![thought(1, "Earlier thought", ""), tool(2, "a.rs", "done"), tool(3, "latest.rs", "running")];
    assert!(process_summary(&blocks, true).0.contains("latest.rs"));
    blocks.push(thought(4, "First line\nCurrent thought", ""));
    assert_eq!(process_summary(&blocks, true), ("Current thought".into(), true));
    blocks.push(thought(5, "Final thought", "The final answer"));

    let collapsed = transcript_rows(&blocks, &Default::default(), false);
    assert!(matches!(collapsed[0], TranscriptRow::Process { key: 1, .. }));
    assert!(matches!(collapsed.last(), Some(TranscriptRow::Body(TranscriptBlock::Assistant { seq: 5, .. }))));
    assert_eq!(collapsed.len(), 4); // Header, two independent evidence slots, answer.
    let expanded = transcript_rows(&blocks, &[1].into(), false);
    assert!(expanded.iter().any(|row| matches!(row, TranscriptRow::Detail {
        block: TranscriptBlock::Assistant { seq: 5, .. }, show_body: false,
    })));
    assert_eq!(expanded.len(), collapsed.len() + blocks.len());
}

#[test]
fn intermediate_assistant_text_stays_visible_between_tool_runs() {
    let blocks = vec![
        thought(1, "", "我先确认模块入口"),
        tool(2, "a.rs", "done"),
        tool(3, "b.rs", "done"),
        thought(4, "", "已定位完成，开始修改"),
        tool(5, "c.rs", "running"),
    ];
    let rows = transcript_rows(&blocks, &Default::default(), true);
    // Opening progress message is visible directly as a Body row
    assert!(matches!(rows[0], TranscriptRow::Body(TranscriptBlock::Assistant { seq: 1, .. })));
    // Mid-turn progress message is ALSO visible as a Body row after the first folded tool group
    assert!(rows.iter().any(|r| matches!(r, TranscriptRow::Body(TranscriptBlock::Assistant { seq: 4, .. }))));
    // Final running tool chunk stays live
    assert!(rows.iter().any(|r| matches!(r, TranscriptRow::Process { key: 5, live: true, .. })));
}

#[test]
fn live_tool_progress_shows_even_when_assistant_has_opening_text_and_new_turn_clears_stale_plan() {
    use crate::kernel::{AgentEventItem, extract_latest_plan};
    let streaming_with_text = TranscriptBlock::Assistant {
        seq: 1,
        turn: 2,
        text: "我会把 Excel 界面改成中文".into(),
        reasoning: String::new(),
        streaming: true,
        tool_progress: Some("正在编写执行脚本… (12.4 KB)".into()),
        question: None,
    };
    assert_eq!(
        process_summary(&[streaming_with_text], true),
        ("正在编写执行脚本… (12.4 KB)".into(), true)
    );
    let events = vec![
        AgentEventItem {
            seq: 1,
            time: 0,
            event_type: "plan/updated".into(),
            data: serde_json::json!({"steps":[{"id":"a","title":"旧任务","status":"done"}]}),
        },
        AgentEventItem {
            seq: 2,
            time: 1,
            event_type: "turn/start".into(),
            data: serde_json::json!({"turn": 2}),
        },
    ];
    assert!(extract_latest_plan(&events).is_empty());
    assert_eq!(extract_latest_plan(&events[..1]).len(), 1);
}

fn user(seq: i64, turn: usize) -> TranscriptBlock {
    TranscriptBlock::User {
        seq,
        turn,
        text: format!("turn {turn}"),
        studio_badge: None,
        attachments: vec![],
        interjection: false,
    }
}

fn edited_turn(turn: usize, count: usize) -> TurnChangeSummary {
    TurnChangeSummary {
        turn,
        files: (0..count).map(|i| FileChangeEntry {
            path: format!("src/file_{i}.rs"),
            added: 10,
            deleted: 2,
            reverted: false,
        }).collect(),
        undo_available: true,
    }
}

#[test]
fn inline_changes_card_hides_previous_turn_edits_after_readonly_turn() {
    let turn7_changes = edited_turn(7, 1);
    // Same turn -> show inline card.
    assert_eq!(
        inline_changes_for_latest_turn(
            &[user(1, 7)],
            std::slice::from_ref(&turn7_changes),
            false,
        )
        .map(|c| c.turn),
        Some(7)
    );
    // Subsequent read-only turn 8 with no new changes -> must NOT re-pop turn 7 card!
    assert!(
        inline_changes_for_latest_turn(
            &[user(1, 7), user(2, 8)],
            std::slice::from_ref(&turn7_changes),
            false,
        )
        .is_none()
    );
    // Pending new user prompt -> hide previous card immediately.
    assert!(
        inline_changes_for_latest_turn(
            &[user(1, 7)],
            std::slice::from_ref(&turn7_changes),
            true,
        )
        .is_none()
    );
    // Once turn 8 records its own edit -> show turn 8 card.
    let turn8_changes = edited_turn(8, 1);
    assert_eq!(
        inline_changes_for_latest_turn(
            &[user(1, 7), user(2, 8)],
            &[turn7_changes, turn8_changes],
            false,
        )
        .map(|c| c.turn),
        Some(8)
    );
}

#[test]
fn historical_cards_close_at_the_next_user_not_an_interjection_or_page_start() {
    let mut interjection = user(3, 2);
    if let TranscriptBlock::User { interjection, .. } = &mut interjection {
        *interjection = true;
    }
    let blocks = [
        user(1, 1), tool(2, "a.rs", "done"), interjection, thought(4, "", "answer"),
        user(5, 2), user(6, 3), user(7, 4),
    ];
    let changes = [edited_turn(1, 1), edited_turn(3, 1), edited_turn(4, 1)];
    let cards = |start: usize| {
        let mut visible_turn = None;
        transcript_rows(&blocks[start..], &Default::default(), true)
            .into_iter()
            .filter_map(|row| {
                let TranscriptRow::Body(block) = row else { return None };
                let summary = changes_before_user(&mut visible_turn, block, &changes)?;
                let TranscriptBlock::User { seq, .. } = block else { panic!("not a user boundary") };
                Some((*seq, summary.turn))
            })
            .collect::<Vec<_>>()
    };
    // Even while turn 4 is running, turns 1 and 3 retain their own cards, but 2 was read-only.
    assert_eq!(cards(0), [(5, 1), (7, 3)]);
    assert_eq!(cards(4), [(7, 3)]);
}

#[test]
fn empty_and_fully_reverted_cards_are_hidden_in_history_and_at_the_tail() {
    let mut reverted = edited_turn(2, 1);
    reverted.files[0].reverted = true;
    let changes = [edited_turn(1, 0), reverted];
    let blocks = [user(1, 1), user(2, 2), user(3, 3)];
    let mut visible = None;
    for block in &blocks {
        assert!(changes_before_user(&mut visible, block, &changes).is_none());
    }
    assert!(inline_changes_for_latest_turn(&blocks[..2], &changes, false).is_none());
}

#[test]
fn edited_paths_open_code_diffs_but_preview_images_and_plugin_documents() {
    use crate::state::Message;
    let path = "src/lib.rs";
    let (label, row, open) = file_row_action(7, path, false);
    assert_eq!(label, "编辑");
    assert!(matches!(row, Some(Message::SelectDiffFile(7, p)) if p == path));
    assert!(matches!(open, Some(Message::PreviewFile(p)) if p == path));
    for path in [r"C:\assets\logo.PNG", r"\\?\C:\docs\report.xlsx", "docs/spec.pdf", "清透水彩.png"] {
        let (_, row, open) = file_row_action(7, path, false);
        assert!(matches!(row, Some(Message::PreviewFile(p)) if p == path));
        assert!(matches!(open, Some(Message::PreviewFile(p)) if p == path));
        assert!(matches!(file_row_action(7, path, true), ("已删除", None, None)));
    }
    assert!(matches!(file_row_action(7, path, true),
        ("已删除", Some(Message::SelectDiffFile(7, p)), None) if p == path));
}

#[test]
fn edited_files_card_builds_rows_beyond_the_visible_viewport() {
    use iced::advanced::widget::Tree;

    fn has_list(tree: &Tree, count: usize) -> bool {
        tree.children.len() == count || tree.children.iter().any(|child| has_list(child, count))
    }

    let summary = edited_turn(7, 12);
    let palette = crate::theme::PaperTone::PureWhite.palette();
    let card = view_changes_card(&summary, Some("task"), None, 600.0, false, palette);
    assert!(has_list(&Tree::new(card.as_widget()), summary.files.len()));
}

#[test]
fn turn_end_nested_reason_error_surfaces_in_transcript_and_marks_running_tools_error() {
    use crate::kernel::AgentEventItem;
    use crate::state::{TranscriptBlock, TranscriptCursor, extend_transcript};
    use serde_json::json;

    let build = |events: &[AgentEventItem]| {
        let mut blocks = Vec::new();
        let mut cursor = TranscriptCursor::default();
        extend_transcript(&mut blocks, &mut cursor, events);
        blocks
    };

    let events = vec![
        AgentEventItem {
            seq: 1,
            time: 1000,
            event_type: "user/message".into(),
            data: json!({"turn": 1, "content": "帮我检查一下服务"}),
        },
        AgentEventItem {
            seq: 2,
            time: 1001,
            event_type: "tool/call".into(),
            data: json!({"turn": 1, "callId": "c1", "name": "session_diagnostics", "arguments": "{}"}),
        },
        AgentEventItem {
            seq: 3,
            time: 7000,
            event_type: "turn/end".into(),
            data: json!({
                "turn": 1,
                "reason": {
                    "kind": "error",
                    "error": {
                        "message": "model request failed: HTTP 404 Not Found: model `bad-model` does not exist",
                        "code": "WORKER_FAILED"
                    }
                }
            }),
        },
    ];
    let blocks = build(&events);
    let err_block = blocks.iter().find_map(|b| match b {
        TranscriptBlock::TurnError { message, interrupted, .. } => Some((message.as_str(), *interrupted)),
        _ => None,
    });
    assert_eq!(
        err_block,
        Some((
            "model request failed: HTTP 404 Not Found: model `bad-model` does not exist",
            false
        ))
    );
    let tool_status = blocks.iter().find_map(|b| match b {
        TranscriptBlock::Tool { status, .. } => Some(status.as_str()),
        _ => None,
    });
    assert_eq!(tool_status, Some("error"));

    // Even if `reason.kind == "error"` has no message field, a fallback TurnError must still appear.
    let bare_fail = vec![AgentEventItem {
        seq: 1,
        time: 1000,
        event_type: "turn/end".into(),
        data: json!({"turn": 1, "reason": {"kind": "error"}}),
    }];
    let bare_blocks = build(&bare_fail);
    assert!(bare_blocks.iter().any(|b| matches!(
        b,
        TranscriptBlock::TurnError { interrupted: false, message, .. } if message.contains("本轮执行失败")
    )));
}

#[test]
fn latest_turn_summary_seq_stops_at_user_boundary_and_skips_questions() {
    use super::transcript::latest_turn_assistant_body_seq;
    use crate::state::UserQuestion;

    let q = UserQuestion {
        question: "Pick one?".into(),
        options: vec![],
    };
    let blocks = vec![
        user(1, 1),
        thought(2, "", "turn 1 summary"),
        user(3, 2),
        thought(4, "thinking", ""),
        TranscriptBlock::Assistant {
            seq: 5,
            turn: 2,
            text: "question text".into(),
            reasoning: String::new(),
            streaming: false,
            tool_progress: None,
            question: Some(q),
        },
    ];
    // Turn 2 has no plain assistant body yet, so it must NOT fall back to turn 1's summary.
    assert_eq!(latest_turn_assistant_body_seq(&blocks), None);

    let mut with_summary = blocks;
    with_summary.push(thought(6, "", "opening"));
    with_summary.push(tool(7, "a.rs", "done"));
    with_summary.push(thought(8, "", "final summary"));
    with_summary.push(tool(9, "b.rs", "done"));
    assert_eq!(latest_turn_assistant_body_seq(&with_summary), Some(8));
}

#[test]
fn historical_turn_duration_is_available_for_each_assistant_turn() {
    use super::{compute_historical_turn_duration_badge, TurnDurationKind};
    use super::transcript::assistant_body_seqs_by_turn;
    use crate::kernel::AgentEventItem;
    use crate::state::{EventIndex, TranscriptBlock};
    use serde_json::json;

    let events = vec![
        AgentEventItem {
            seq: 1,
            event_type: "turn/start".into(),
            time: 1_000,
            data: json!({"turn": 1}),
        },
        AgentEventItem {
            seq: 2,
            event_type: "turn/end".into(),
            time: 3_000,
            data: json!({"turn": 1}),
        },
        AgentEventItem {
            seq: 3,
            event_type: "turn/start".into(),
            time: 4_000,
            data: json!({"turn": 2}),
        },
        AgentEventItem {
            seq: 4,
            event_type: "turn/end".into(),
            time: 8_500,
            data: json!({"turn": 2}),
        },
    ];
    let index = EventIndex::new(&events);
    assert_eq!(index.turn_duration_ms(1), Some(2_000));
    assert_eq!(index.turn_duration_ms(2), Some(4_500));

    let blocks = vec![
        TranscriptBlock::Assistant {
            seq: 10,
            turn: 1,
            text: "第一轮回答".into(),
            reasoning: String::new(),
            streaming: false,
            tool_progress: None,
            question: None,
        },
        TranscriptBlock::Assistant {
            seq: 20,
            turn: 2,
            text: "第二轮回答".into(),
            reasoning: String::new(),
            streaming: false,
            tool_progress: None,
            question: None,
        },
    ];
    let summaries = assistant_body_seqs_by_turn(&blocks);
    assert_eq!(summaries.get(&1), Some(&10));
    assert_eq!(summaries.get(&2), Some(&20));
    let badge = compute_historical_turn_duration_badge(1, &index).unwrap();
    assert_eq!(badge.kind, TurnDurationKind::Completed);
    assert_eq!(badge.label, "耗时 2s");
}

#[test]
fn turn_duration_badge_formats_running_and_terminal_states() {
    use super::{TurnDurationKind, compute_turn_duration_badge};
    use crate::state::EventIndex;

    let mut events = EventIndex::default();
    events.turn_start_time = Some(1000);
    events.turn_end_time = Some(170_000);

    let completed = compute_turn_duration_badge(false, "completed", &events, false).unwrap();
    assert_eq!(completed.kind, TurnDurationKind::Completed);
    assert_eq!(completed.label, "耗时 2m 49s");

    let running = compute_turn_duration_badge(true, "running", &events, false).unwrap();
    assert_eq!(running.kind, TurnDurationKind::Running);
    assert_eq!(running.label, "进行中 2m 49s");

    let failed = compute_turn_duration_badge(false, "failed", &events, false).unwrap();
    assert_eq!(failed.kind, TurnDurationKind::Failed);
    assert_eq!(failed.label, "已失败 · 2m 49s");

    let interrupted = compute_turn_duration_badge(false, "interrupted", &events, false).unwrap();
    assert_eq!(interrupted.kind, TurnDurationKind::Interrupted);
    assert_eq!(interrupted.label, "已中断 · 2m 49s");

    let cancelled = compute_turn_duration_badge(false, "cancelled", &events, false).unwrap();
    assert_eq!(cancelled.kind, TurnDurationKind::Cancelled);
    assert_eq!(cancelled.label, "已取消 · 2m 49s");

    let mut short = EventIndex::default();
    short.turn_start_time = Some(1000);
    short.turn_end_time = Some(1500);
    assert!(compute_turn_duration_badge(false, "completed", &short, false).is_none());
}

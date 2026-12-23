//! Transcript projection, turn grouping, and O(1) fingerprinted transcript cursor.

use super::*;
use crate::kernel::*;
use crate::tool_format::{ToolDisplayMeta, classify_tool};
use serde_json::Value;
use std::collections::HashMap;

/// Split adjacent strong-emphasis titles without changing literal Markdown code.
pub fn normalize_reasoning(raw: &str) -> std::borrow::Cow<'_, str> {
    if !raw.contains("****") {
        return raw.into();
    }

    let mut fence: Option<(char, usize)> = None;
    let mut inline_ticks = 0;
    let mut splits = Vec::new();
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let run = marker.map_or(0, |c| trimmed.bytes().take_while(|&b| b == c as u8).count());
        if let Some((c, len)) = fence {
            if marker == Some(c) && run >= len && trimmed[run..].trim().is_empty() {
                fence = None;
            }
        } else if inline_ticks == 0 && run >= 3 {
            fence = marker.map(|c| (c, run));
        } else if inline_ticks != 0 || (!line.starts_with("    ") && !line.starts_with('\t')) {
            let bytes = line.as_bytes();
            let mut i = 0;
            let mut strong_start = None;
            let mut pending = None;
            while i < bytes.len() {
                let c = bytes[i];
                match c {
                    b'\\' if inline_ticks == 0 => i += 2,
                    b'`' => {
                        let count = bytes[i..].iter().take_while(|&&b| b == c).count();
                        if inline_ticks == 0 {
                            inline_ticks = count;
                        } else if inline_ticks == count {
                            inline_ticks = 0;
                        }
                        i += count;
                    }
                    b'*' if inline_ticks == 0 => {
                        let count = bytes[i..].iter().take_while(|&&b| b == c).count();
                        let has_title = strong_start.is_some_and(|start| {
                            let title: &str = &line[start..i];
                            !title.is_empty() && title.trim() == title
                        });
                        match (count, has_title) {
                            (2 | 4, true) => {
                                if let Some(split) = pending.take() {
                                    splits.push(offset + split);
                                }
                                pending = (count == 4).then_some(i + 2);
                                strong_start = (count == 4).then_some(i + 4);
                            }
                            (2, false) if strong_start.is_none() => strong_start = Some(i + 2),
                            _ => {
                                pending = None;
                                strong_start = None;
                            }
                        }
                        i += count;
                    }
                    _ => i += 1,
                }
            }
        }
        offset += line.len();
    }
    if splits.is_empty() {
        return raw.into();
    }
    let mut normalized = String::with_capacity(raw.len() + splits.len() * 2);
    let mut start = 0;
    for split in splits {
        normalized.push_str(&raw[start..split]);
        normalized.push_str("\n\n");
        start = split;
    }
    normalized.push_str(&raw[start..]);
    normalized.into()
}

fn append_reasoning_delta(buf: &mut String, delta: &str) {
    buf.push_str(delta);
    if let std::borrow::Cow::Owned(normalized) = normalize_reasoning(buf) {
        *buf = normalized;
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum TranscriptBlock {
    User {
        seq: i64,
        turn: usize,
        text: String,
        studio_badge: Option<String>,
        attachments: Vec<UserAttachmentInfo>,
        interjection: bool,
    },
    Assistant {
        seq: i64,
        turn: usize,
        text: String,
        reasoning: String,
        streaming: bool,
        tool_progress: Option<String>,
        question: Option<UserQuestion>,
    },
    Tool {
        seq: i64,
        call_id: String,
        name: String,
        meta: ToolDisplayMeta,
        status: String,
        full_args: CompactText,
        full_result: CompactText,
        detail_seq: Option<i64>,
        result_preview: String,
    },
    Subagent {
        seq: i64,
        task_id: String,
        title: String,
        status: String,
        summary: String,
    },
    ObserverCard {
        seq: i64,
        title: String,
        reason: String,
        severity: String,
    },
    TurnError {
        seq: i64,
        message: String,
        interrupted: bool,
    },
}

impl TranscriptBlock {
    pub fn seq(&self) -> i64 {
        match self {
            Self::User { seq, .. } | Self::Assistant { seq, .. } | Self::Tool { seq, .. }
            | Self::Subagent { seq, .. } | Self::ObserverCard { seq, .. } | Self::TurnError { seq, .. } => *seq,
        }
    }
}

#[cfg(test)]
mod chat_history_tests {
    use super::*;

    #[test]
    fn compact_tool_text_is_lossless_and_expands_to_full_json() {
        let args = serde_json::json!({"path":"src/中文.rs"});
        let result = serde_json::json!({"records":(0..1000)
            .map(|i| serde_json::json!({"line":i,"text":"示例数据与重复属性 QuickAgent"}))
            .collect::<Vec<_>>()});
        let raw = stringify_payload(&result);
        let compact: CompactText = raw.clone().into();
        let CompactText::Compressed { bytes, .. } = &compact else {
            panic!("fixture did not compress");
        };
        println!("CompactText: {} -> {} bytes", raw.len(), bytes.len());
        assert!(bytes.len() < raw.len() / 6);
        assert_eq!(compact.len(), raw.len());
        assert_eq!(compact.to_string_lossy(), raw);
        assert_eq!(compact.value(), result);
        let events = [
            AgentEventItem { seq: 1, time: 0, event_type: "tool/call".into(),
                data: serde_json::json!({"callId":"c", "name":"io.read", "input":args}) },
            AgentEventItem { seq: 2, time: 0, event_type: "tool/result".into(),
                data: serde_json::json!({"callId":"c", "output":result, "duration_ms":1250}) },
        ];
        let blocks = build_transcript_blocks(&events);
        let [TranscriptBlock::Tool { meta, status, full_result, .. }] = &blocks[..] else {
            panic!("missing tool block");
        };
        assert_eq!(status, "done");
        assert!(meta.summary.contains("中文.rs"));
        assert!(meta.duration_label.is_some());
        assert_eq!(full_result.value(), result);
        assert!(matches!(CompactText::from("短文本".to_owned()), CompactText::Raw(_)));
    }

    #[test]
    fn pages_begin_at_complete_turns_even_after_a_tool_heavy_turn() {
        let mut blocks = Vec::new();
        for turn in 1..=30 {
            blocks.push(TranscriptBlock::User {
                seq: turn as i64, turn, text: "question".into(), studio_badge: None,
                attachments: Vec::new(), interjection: false,
            });
            let steps = if turn == 30 { 96 } else { 11 };
            for _ in 0..steps {
                blocks.push(TranscriptBlock::Assistant {
                    seq: turn as i64, turn, text: "reply".into(), reasoning: String::new(), streaming: false, tool_progress: None, question: None,
                });
            }
        }
        let start = earlier_chat_start(&blocks, blocks.len(), 80);
        let earlier = earlier_chat_start(&blocks, start, 0);
        assert!(matches!(blocks[start], TranscriptBlock::User { turn: 23, .. }));
        assert!(matches!(blocks[earlier], TranscriptBlock::User { turn: 15, .. }));
        assert_eq!(earlier_chat_start(&blocks, 24, 0), 0);
    }

    #[test]
    fn repetition_reset_is_scoped_to_the_interrupted_attempt() {
        let ev = |seq, frame: &str, mut data: Value| {
            data["task_node_id"] = Value::String(frame.into());
            AgentEventItem {seq, time:0, event_type:"assistant/delta".into(), data}
        };
        let mut blocks = Vec::new();
        let mut cursor = TranscriptCursor::default();
        extend_transcript(&mut blocks, &mut cursor, &[
            ev(1,"a",serde_json::json!({"text":"partial","reasoning":"stale"})),
            ev(2,"b",serde_json::json!({"text":"parallel"})),
            ev(3,"a",serde_json::json!({"reset":true,"reason":"REPETITION_LOOP","retry_attempt":2})),
        ]);
        assert!(matches!(&blocks[1], TranscriptBlock::Assistant { tool_progress:Some(p), .. } if p.contains("2/3")));
        extend_transcript(&mut blocks, &mut cursor, &[ev(4,"a",serde_json::json!({"text":"fresh"}))]);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(&blocks[0], TranscriptBlock::Assistant {text,..} if text=="parallel"));
        assert!(matches!(&blocks[1], TranscriptBlock::Assistant {text,reasoning,tool_progress:None,..} if text=="fresh" && reasoning.is_empty()));
        extend_transcript(&mut blocks, &mut cursor, &[ev(5,"a",serde_json::json!({"reset":true}))]);
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn reasoning_titles_split_across_deltas_and_in_history() {
        let first = "**Checking apiTail**";
        let second = "**Searching response handlers**";
        let expected = format!("{first}\n\n{second}");
        let event = |seq, event_type: &str, data| AgentEventItem {
            seq, time: 0, event_type: event_type.into(), data,
        };
        let deltas = [
            event(1, "assistant/delta", serde_json::json!({"reasoning":first})),
            event(2, "assistant/delta", serde_json::json!({"reasoning":"**Searching response"})),
            event(3, "assistant/delta", serde_json::json!({"reasoning":" handlers**"})),
        ];
        let history = [event(1, "assistant/message", serde_json::json!({
            "message":{"content":[{"type":"reasoning","text":first},{"type":"thinking","text":second}]}
        }))];
        let glued_history = [event(1, "assistant", serde_json::json!({"reasoning":format!("{first}{second}")}))];
        for events in [&deltas[..], &history[..], &glued_history[..]] {
            let blocks = build_transcript_blocks(events);
            assert!(matches!(&blocks[..], [TranscriptBlock::Assistant { reasoning, .. }] if reasoning == &expected));
        }
    }

    #[test]
    fn reasoning_normalization_preserves_code_rules_and_unpaired_markers() {
        for raw in [
            "```js\n**A****B**\n```", "~~~~\n**A****B**\n~~~~",
            "    **A****B**", "`**A****B**`", "****\n***\n---", "**A****B", "**A**** B**",
            r"\**A****B**",
        ] {
            assert_eq!(normalize_reasoning(raw), raw);
        }
        assert_eq!(normalize_reasoning("**A****B****C**"), "**A**\n\n**B**\n\n**C**");
    }

    #[test]
    fn assistant_delta_handles_empty_text_with_reasoning_and_tool_progress() {
        let ev = |seq: i64, event_type: &str, data: Value| AgentEventItem {
            seq,
            time: seq * 1000,
            event_type: event_type.into(),
            data,
        };
        let events = vec![
            // Backend sends `"text": ""` alongside non-empty `"reasoning"`
            ev(
                1,
                "assistant/delta",
                serde_json::json!({"text": "", "reasoning": "**Checking test setup**", "tool_progress": null}),
            ),
            // Backend sends streaming `run_js` byte progress with empty text & reasoning
            ev(
                2,
                "assistant/delta",
                serde_json::json!({"text": "", "reasoning": "", "tool_progress": [{"name": "run_js", "argument_bytes": 2048}]}),
            ),
            // Subsequent tool/call closes streaming block & clears stale tool_progress
            ev(
                3,
                "tool/call",
                serde_json::json!({"callId": "c1", "name": "read_file", "arguments": "{\"path\":\"src/main.rs\"}"}),
            ),
            // Backend sends `"reasoning": ""` alongside non-empty `"text"`
            ev(
                4,
                "assistant/delta",
                serde_json::json!({"text": "已完成修改", "reasoning": "", "tool_progress": null}),
            ),
        ];

        let blocks = build_transcript_blocks(&events);
        assert_eq!(blocks.len(), 3);
        match &blocks[0] {
            TranscriptBlock::Assistant {
                text,
                reasoning,
                streaming,
                tool_progress,
                ..
            } => {
                assert!(text.is_empty());
                assert_eq!(reasoning, "**Checking test setup**");
                assert!(!streaming);
                assert!(tool_progress.is_none());
            }
            other => panic!("expected Assistant block, got {other:?}"),
        }
        match &blocks[2] {
            TranscriptBlock::Assistant {
                text,
                reasoning,
                streaming,
                ..
            } => {
                assert_eq!(text, "已完成修改");
                assert!(reasoning.is_empty());
                assert!(*streaming);
            }
            other => panic!("expected streaming text Assistant block, got {other:?}"),
        }

        // Before tool/call arrives, live streaming tool_progress must be preserved
        let live_blocks = build_transcript_blocks(&events[..2]);
        assert_eq!(live_blocks.len(), 1);
        match &live_blocks[0] {
            TranscriptBlock::Assistant {
                reasoning,
                streaming,
                tool_progress,
                ..
            } => {
                assert_eq!(reasoning, "**Checking test setup**");
                assert!(*streaming);
                assert_eq!(tool_progress.as_deref(), Some("正在编写执行脚本… (2.0 KB)"));
            }
            other => panic!("expected live Assistant block, got {other:?}"),
        }
    }
}

/// Keep complete user turns. The initial view additionally has a minimum block count;
/// subsequent pages only add a fixed number of turns, avoiding a large layout burst.
pub fn earlier_chat_start(blocks: &[TranscriptBlock], end: usize, min_blocks: usize) -> usize {
    let mut turns = 0;
    for (index, block) in blocks[..end].iter().enumerate().rev() {
        if matches!(block, TranscriptBlock::User { interjection: false, .. }) {
            turns += 1;
            if turns >= 8 && end - index >= min_blocks {
                return index;
            }
        }
    }
    0
}

pub(super) fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

fn parse_json_payload(v: Option<&Value>) -> Value {
    match v {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if (trimmed.starts_with('{') && trimmed.ends_with('}'))
                || (trimmed.starts_with('[') && trimmed.ends_with(']'))
            {
                serde_json::from_str::<Value>(trimmed).unwrap_or_else(|_| Value::String(s.clone()))
            } else {
                Value::String(s.clone())
            }
        }
        Some(other) => other.clone(),
    }
}

fn tool_result_value(ev: &AgentEventItem) -> Value {
    let msg_text = ev.message_text();
    let raw_result_opt = ev
        .data
        .get("output")
        .or_else(|| ev.data.get("result"))
        .or_else(|| ev.data.get("content"))
        .or_else(|| ev.data.get("meta").and_then(|m| m.get("result")))
        .or_else(|| ev.data.get("summary"))
        .or_else(|| ev.data.get("error"));
    if !msg_text.trim().is_empty() {
        let t = msg_text.trim();
        if (t.starts_with('{') && t.ends_with('}'))
            || (t.starts_with('[') && t.ends_with(']'))
        {
            serde_json::from_str::<Value>(t)
                .unwrap_or_else(|_| Value::String(msg_text.clone()))
        } else {
            Value::String(msg_text.clone())
        }
    } else {
        parse_json_payload(raw_result_opt)
    }
}

pub fn compact_tool_result(event: &AgentEventItem) -> CompactText {
    stringify_payload(&tool_result_value(event)).into()
}

fn stringify_payload(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

/// Project raw `AgentEventItem` stream into display-ready `TranscriptBlock`s
/// (supports streaming `assistant/delta`, reasoning, tool call+result pairing,
/// subagents, interjections, observer cards, and turn errors).
pub fn build_transcript_blocks(events: &[AgentEventItem]) -> Vec<TranscriptBlock> {
    let mut blocks = Vec::new();
    extend_transcript(&mut blocks, &mut TranscriptCursor::default(), events);
    blocks
}

#[derive(Clone, Default)]
pub struct TranscriptCursor {
    tool_indices: HashMap<String, usize>,
    streams: HashMap<(u64, u64, String), usize>,
    pub(crate) turn: usize,
}

fn format_tool_progress_bytes(bytes: u64) -> String {
    if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn parse_tool_progress_label(data: &Value) -> Option<String> {
    let entries = data.get("tool_progress").and_then(Value::as_array)?;
    let last = entries.last()?;
    let name = last.get("name").and_then(Value::as_str).unwrap_or("tool");
    let bytes = last.get("argument_bytes").and_then(Value::as_u64).unwrap_or(0);
    if bytes == 0 && name.is_empty() {
        return None;
    }
    if name == "run_js" {
        Some(format!("正在编写执行脚本… ({})", format_tool_progress_bytes(bytes)))
    } else {
        Some(format!("正在准备工具 {name}… ({})", format_tool_progress_bytes(bytes)))
    }
}

fn non_empty_str<'a>(v: Option<&'a Value>) -> &'a str {
    v.and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("")
}

pub fn extend_transcript(
    blocks: &mut Vec<TranscriptBlock>,
    cursor: &mut TranscriptCursor,
    events: &[AgentEventItem],
) {
    let tool_index_by_call = &mut cursor.tool_indices;
    let mut turn = cursor.turn;
    for ev in events {
        let et = ev.event_type.as_str();
        match et {
            "turn/start" => {
                cursor.streams.clear();
                turn = ev
                    .data
                    .get("turn")
                    .and_then(|v| v.as_u64())
                    .map(|t| (t as usize).max(1))
                    .unwrap_or_else(|| turn + 1);
            }
            "user" | "user/message" | "user/interjection" => {
                let is_interj = et == "user/interjection";
                if !is_interj {
                    if let Some(t) = ev.data.get("turn").and_then(|v| v.as_u64()) {
                        turn = (t as usize).max(1);
                    } else if turn == 0 {
                        turn = 1;
                    }
                }
                let raw = {
                    let from_msg = ev.message_text();
                    if !from_msg.trim().is_empty() {
                        from_msg
                    } else {
                        ev.data
                            .get("text")
                            .or_else(|| ev.data.get("prompt"))
                            .or_else(|| ev.data.get("content"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string()
                    }
                };
                let (studio_ctx, clean) = split_studio_view_context(&raw);
                let studio_badge = studio_ctx.map(|c| {
                    if !c.label.is_empty() {
                        c.label
                    } else {
                        truncate_chars(&c.text, 48)
                    }
                });
                let mut attachments = extract_user_attachments(ev);
                let clean = if attachments.is_empty() {
                    let (text, legacy) = split_legacy_user_attachments(clean);
                    attachments = legacy;
                    text
                } else {
                    clean
                };
                if !clean.trim().is_empty() || !attachments.is_empty() {
                    blocks.push(TranscriptBlock::User {
                        seq: ev.seq,
                        turn,
                        text: clean,
                        studio_badge,
                        attachments,
                        interjection: is_interj,
                    });
                }
            }
            "assistant/delta" | "assistant/reasoning" | "reasoning/delta" => {
                let key = (
                    ev.data["turn"].as_u64().unwrap_or(turn as u64),
                    ev.data["step"].as_u64().unwrap_or_default(),
                    ev.data["task_node_id"].as_str().unwrap_or_default().to_owned(),
                );
                if ev.data["reset"] == true {
                    // Reset only this attempt. Concurrent frames can stream into the same chat.
                    if let Some(index) = cursor.streams.remove(&key)
                        && matches!(blocks.get(index), Some(TranscriptBlock::Assistant { streaming: true, .. }))
                    {
                        blocks.remove(index);
                        for slot in tool_index_by_call.values_mut().chain(cursor.streams.values_mut()) {
                            if *slot > index { *slot -= 1; }
                        }
                    }
                    if let Some(attempt) = ev.data["retry_attempt"].as_u64() {
                        let cause = if ev.data["reason"] == "REPETITION_LOOP" { "模型输出重复" } else { "连接中断" };
                        cursor.streams.insert(key, blocks.len());
                        blocks.push(TranscriptBlock::Assistant {
                            seq: ev.seq, turn, text: String::new(), reasoning: String::new(), streaming: true,
                            tool_progress: Some(format!("{cause}，正在重试当前步骤（{attempt}/3）…")), question: None,
                        });
                    }
                    continue;
                }
                let channel_is_reasoning = et != "assistant/delta"
                    || ev.data.get("channel").and_then(|v| v.as_str()) == Some("reasoning");
                let raw_delta = non_empty_str(ev.data.get("delta"));
                let text_delta = {
                    let explicit = non_empty_str(ev.data.get("text"));
                    if !explicit.is_empty() {
                        explicit
                    } else if !channel_is_reasoning {
                        raw_delta
                    } else {
                        ""
                    }
                };
                let reasoning_delta = {
                    let explicit = non_empty_str(ev.data.get("reasoning"));
                    let alt = non_empty_str(ev.data.get("reasoning_delta"));
                    if !explicit.is_empty() {
                        explicit
                    } else if !alt.is_empty() {
                        alt
                    } else if channel_is_reasoning {
                        raw_delta
                    } else {
                        ""
                    }
                };
                let progress_label = parse_tool_progress_label(&ev.data);
                if text_delta.is_empty() && reasoning_delta.is_empty() && progress_label.is_none() {
                    continue;
                }
                if let Some(index) = cursor.streams.get(&key)
                    && let Some(TranscriptBlock::Assistant {
                        text, reasoning, streaming, tool_progress, ..
                    }) = blocks.get_mut(*index)
                {
                    if *streaming {
                        if !reasoning_delta.is_empty() {
                            append_reasoning_delta(reasoning, reasoning_delta);
                        }
                        if !text_delta.is_empty() {
                            text.push_str(text_delta);
                        }
                        if let Some(progress) = progress_label {
                            *tool_progress = Some(progress);
                        } else if !text_delta.is_empty() {
                            *tool_progress = None;
                        }
                        continue;
                    }
                }
                cursor.streams.insert(key, blocks.len());
                blocks.push(TranscriptBlock::Assistant {
                    seq: ev.seq,
                    turn,
                    text: text_delta.to_string(),
                    reasoning: normalize_reasoning(reasoning_delta).into_owned(),
                    streaming: true,
                    tool_progress: progress_label,
                    question: None,
                });
            }
            "assistant" | "assistant/message" => {
                let question: Option<UserQuestion> = serde_json::from_value(ev.data["user_question"].clone()).ok()
                    .filter(|question: &UserQuestion| !question.options.is_empty());
                let msg = ev.message_text();
                let mut reason = String::new();
                if let Some(parts) = ev.data["message"]["content"].as_array() {
                    for part in parts {
                        if matches!(part["type"].as_str(), Some("reasoning" | "thinking")) {
                            if let Some(r) = part["text"].as_str().filter(|r| !r.trim().is_empty()) {
                                if !reason.is_empty() && !reason.ends_with("\n\n") && !r.starts_with("\n\n") {
                                    reason.push_str(if reason.ends_with('\n') || r.starts_with('\n') { "\n" } else { "\n\n" });
                                }
                                reason.push_str(r);
                            }
                        }
                    }
                }
                if reason.is_empty() {
                    if let Some(r) = ev
                        .data
                        .get("reasoning")
                        .and_then(|v| v.as_str())
                        .or_else(|| ev.data["message"]["reasoning_content"].as_str())
                    {
                        reason = r.to_string();
                    }
                }
                if let std::borrow::Cow::Owned(normalized) = normalize_reasoning(&reason) {
                    reason = normalized;
                }
                // Replace preceding streaming bubble if present
                if let Some(TranscriptBlock::Assistant {
                    text,
                    reasoning,
                    streaming,
                    tool_progress,
                    seq,
                    question: current_question,
                    ..
                }) = blocks.last_mut()
                {
                    if *streaming {
                        if !msg.is_empty() {
                            *text = msg;
                        }
                        if !reason.is_empty() {
                            *reasoning = reason;
                        }
                        *streaming = false;
                        *tool_progress = None;
                        *seq = ev.seq;
                        *current_question = question;
                        continue;
                    }
                }
                if !msg.trim().is_empty() || !reason.trim().is_empty() {
                    blocks.push(TranscriptBlock::Assistant {
                        seq: ev.seq,
                        turn,
                        text: msg,
                        reasoning: reason,
                        streaming: false,
                        tool_progress: None,
                        question,
                    });
                }
            }
            "tool/call" | "tool_call" | "call/start" => {
                // Close any preceding streaming assistant block so stale `tool_progress` clears
                // as soon as the tool actually starts executing.
                if let Some(TranscriptBlock::Assistant {
                    streaming,
                    tool_progress,
                    ..
                }) = blocks.last_mut()
                {
                    if *streaming {
                        *streaming = false;
                        *tool_progress = None;
                    }
                }
                let call_id = ev
                    .data
                    .get("callId")
                    .or_else(|| ev.data.get("call_id"))
                    .or_else(|| ev.data.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let name = ev
                    .data
                    .get("name")
                    .or_else(|| ev.data.get("tool"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool")
                    .to_string();
                let args_val = parse_json_payload(
                    ev.data
                        .get("input")
                        .or_else(|| ev.data.get("arguments"))
                        .or_else(|| ev.data.get("args")),
                );
                let full_args = stringify_payload(&args_val).into();
                let meta = classify_tool(&name, &args_val, &Value::Null, "running", None);
                let idx = blocks.len();
                blocks.push(TranscriptBlock::Tool {
                    seq: ev.seq,
                    call_id: call_id.clone(),
                    name,
                    meta,
                    status: "running".into(),
                    full_args,
                    full_result: CompactText::default(),
                    detail_seq: None,
                    result_preview: String::new(),
                });
                if !call_id.is_empty() {
                    tool_index_by_call.insert(call_id, idx);
                }
            }
            "tool/result" | "tool_result" | "call/end" => {
                let call_id = ev
                    .data
                    .get("message")
                    .and_then(|m| {
                        m.get("source")
                            .and_then(|s| s.get("callId").or_else(|| s.get("call_id")))
                            .or_else(|| m.get("toolCallId"))
                            .or_else(|| m.get("tool_call_id"))
                    })
                    .or_else(|| ev.data.get("callId"))
                    .or_else(|| ev.data.get("call_id"))
                    .or_else(|| ev.data.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let is_err = ev
                    .data
                    .get("message")
                    .and_then(|m| m.get("isError").or_else(|| m.get("is_error")))
                    .and_then(|v| v.as_bool())
                    == Some(true)
                    || ev.data.get("error").is_some()
                    || ev.data.get("isError").and_then(|v| v.as_bool()) == Some(true)
                    || ev.data.get("is_error").and_then(|v| v.as_bool()) == Some(true)
                    || ev.data.get("ok").and_then(|v| v.as_bool()) == Some(false);
                let result_val = tool_result_value(ev);
                let duration_ms = ev
                    .data
                    .get("meta")
                    .and_then(|m| m.get("durationMs").or_else(|| m.get("duration_ms")))
                    .or_else(|| ev.data.get("durationMs"))
                    .or_else(|| ev.data.get("duration_ms"))
                    .and_then(|v| v.as_u64());
                let full_result = stringify_payload(&result_val);
                let result_preview = truncate_chars(&full_result, 420);
                if let Some(&idx) = tool_index_by_call.get(&call_id) {
                    if let Some(TranscriptBlock::Tool {
                        name,
                        meta,
                        status,
                        full_args,
                        result_preview: rp,
                        full_result: fr,
                        detail_seq,
                        ..
                    }) = blocks.get_mut(idx)
                    {
                        let is_ask_user_pause = matches!(name.as_str(), "ask_user" | "request_input")
                            && result_val.get("code").and_then(|v| v.as_str()) == Some("NEEDS_USER");
                        let new_status = if is_err && !is_ask_user_pause { "error" } else { "done" };
                        *status = new_status.into();
                        *meta = classify_tool(name, &full_args.value(), &result_val, new_status, duration_ms);
                        *rp = result_preview;
                        *fr = full_result.into();
                        *detail_seq = (ev.data["truncated"].as_bool() == Some(true))
                            .then(|| ev.data["detail_seq"].as_i64().unwrap_or(ev.seq));
                        continue;
                    }
                }
            }
            "subagent/start" | "subagent/end" | "subagent/spawn" => {
                let task_id = ev
                    .data
                    .get("agent_id")
                    .or_else(|| ev.data.get("taskId"))
                    .or_else(|| ev.data.get("task_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = ev
                    .data
                    .get("name")
                    .or_else(|| ev.data.get("title"))
                    .or_else(|| ev.data.get("role"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("子代理任务")
                    .to_string();
                let status = if et == "subagent/end" {
                    "done"
                } else {
                    "running"
                }
                .to_string();
                let summary = ev
                    .data
                    .get("report")
                    .or_else(|| ev.data.get("summary"))
                    .or_else(|| ev.data.get("prompt"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                blocks.push(TranscriptBlock::Subagent {
                    seq: ev.seq,
                    task_id,
                    title,
                    status,
                    summary: truncate_chars(&summary, 200),
                });
            }
            "observer/review"
            | "observer/suggestion"
            | "observer/plan_review"
            | "observer/progress_review"
            | "observer/retrospective" => {
                let default_title = match et {
                    "observer/plan_review" => "观察者 · 计划评审",
                    "observer/progress_review" => "观察者 · 进度巡检",
                    "observer/retrospective" => "观察者 · 回合复盘",
                    _ => "观察者复盘建议",
                };
                let title = ev
                    .data
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(default_title)
                    .to_string();
                let reason = ev
                    .data
                    .get("summary")
                    .or_else(|| ev.data.get("reason"))
                    .or_else(|| ev.data.get("verdict"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let severity = ev
                    .data
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("info")
                    .to_string();
                blocks.push(TranscriptBlock::ObserverCard {
                    seq: ev.seq,
                    title,
                    reason,
                    severity,
                });
            }
            "turn/end" | "task/error" | "error" => {
                if let Some(TranscriptBlock::Assistant {
                    streaming,
                    tool_progress,
                    ..
                }) = blocks.last_mut()
                {
                    *streaming = false;
                    *tool_progress = None;
                }
                let reason_kind = ev
                    .data
                    .get("reason")
                    .and_then(|v| v.as_str().or_else(|| v.get("kind").and_then(|k| k.as_str())));
                let is_error_reason = matches!(reason_kind, Some("error" | "failed"))
                    || matches!(ev.event_type.as_str(), "task/error" | "error");
                for blk in blocks.iter_mut() {
                    if let TranscriptBlock::Tool {
                        name,
                        meta,
                        status,
                        full_args,
                        ..
                    } = blk
                    {
                        if status == "running" {
                            let terminal = if is_error_reason { "error" } else { "done" };
                            *status = terminal.into();
                            *meta = classify_tool(name, &full_args.value(), &Value::Null, terminal, None);
                        }
                    }
                }
                let err = ev
                    .data
                    .pointer("/reason/error/message")
                    .and_then(|v| v.as_str())
                    .or_else(|| ev.data.pointer("/reason/error").and_then(|v| v.as_str()))
                    .or_else(|| ev.data.pointer("/reason/message").and_then(|v| v.as_str()))
                    .or_else(|| ev.data.pointer("/error/message").and_then(|v| v.as_str()))
                    .or_else(|| ev.data.get("error").and_then(|v| v.as_str()))
                    .or_else(|| ev.data.get("message").and_then(|v| v.as_str()))
                    .map(str::trim)
                    .unwrap_or("");
                let err_code = ev
                    .data
                    .pointer("/reason/error/code")
                    .and_then(|v| v.as_str())
                    .or_else(|| ev.data.get("code").and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|c| !c.is_empty() && *c != "WORKER_FAILED");
                let interrupted = ev
                    .data
                    .get("interrupted")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || matches!(reason_kind, Some("interrupted" | "aborted"));
                if !err.is_empty() || interrupted || is_error_reason {
                    let message = if !err.is_empty() {
                        match err_code {
                            Some(code) if !err.contains(code) => format!("[{code}] {err}"),
                            _ => err.to_string(),
                        }
                    } else if reason_kind == Some("aborted") {
                        "本轮对话已停止".into()
                    } else if is_error_reason {
                        "本轮执行失败（未返回具体错误详情，可在诊断日志中查看）".into()
                    } else {
                        "本轮对话已中断".into()
                    };
                    blocks.push(TranscriptBlock::TurnError {
                        seq: ev.seq,
                        message,
                        interrupted,
                    });
                }
            }
            _ => {}
        }
    }

    cursor.turn = turn;
}

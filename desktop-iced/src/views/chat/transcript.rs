use crate::icons::{UiIcon, ui_icon};
use crate::state::{AppRuntime, Message, PermissionTarget, SideTranscriptAction, TranscriptBlock};
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::chat_viewport;
use crate::views::{leaf_primary_btn, semibold_font};
use iced::widget::{Id, button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use std::collections::BTreeMap;

use super::changes_card::{changes_before_user, inline_changes_for_latest_turn, view_changes_card};
use super::chat_scroll_id;
use super::message_blocks::{MessageBlockContext, view_conversation_user, view_message_block};
use super::plan_and_media::view_plan_progress;
use super::process_row::{TranscriptRow, transcript_rows, view_process_header};
use super::{compute_turn_duration_badge, view_turn_duration_badge};

pub(super) fn latest_turn_assistant_body_seq(blocks: &[TranscriptBlock]) -> Option<i64> {
    for blk in blocks.iter().rev() {
        match blk {
            TranscriptBlock::Assistant {
                seq,
                text,
                question,
                ..
            } => {
                if question.is_none() && !text.trim().is_empty() {
                    return Some(*seq);
                }
            }
            TranscriptBlock::User { .. } => break,
            _ => {}
        }
    }
    None
}

pub(super) fn assistant_body_seqs_by_turn(
    blocks: &[TranscriptBlock],
) -> BTreeMap<usize, i64> {
    let mut result = BTreeMap::new();
    for block in blocks {
        if let TranscriptBlock::Assistant {
            turn,
            seq,
            text,
            question,
            ..
        } = block
            && question.is_none()
            && !text.trim().is_empty()
        {
            result.insert(*turn, *seq);
        }
    }
    result
}

/// Draw the session selected by `target`; the caller owns headers and composer chrome.
pub(in crate::views) fn view_chat_transcript<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cache: &MacTextCache,
    target: PermissionTarget,
    content_w: f32,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let main = target == PermissionTarget::Main;
    let side = &app.code_chat;
    let task_id = app.permission_task(target);
    let active_task = app.composer_task(target);
    let markdown_workspace = app.transcript_workspace(target);
    let (blocks, expanded_process, expanded_tools, tool_details, pending_tool_details, toggled_json_paths,
        visuals, changes, approvals, start_idx, running, events) = if main {
        (&app.transcript_blocks, &app.expanded_process, &app.expanded_tools, &app.tool_details,
            &app.pending_tool_details, &app.toggled_json_paths, &app.cached_visuals,
            &app.cached_changes, &app.cached_approvals, app.chat_history_start(), app.is_active_running(), &app.events)
    } else {
        (&side.blocks, &side.expanded_process, &side.expanded_tools, &side.tool_details,
            &side.pending_tool_details, &side.toggled_json_paths, &side.evidence.visuals,
            &side.evidence.changes, &side.evidence.approvals, side.history_start(), app.code_chat_is_running(), &side.events)
    };
    let active_status = active_task.map(|t| t.status.as_str()).unwrap_or("");
    let pending_items: Vec<_> = app.visible_pending(target).collect();
    let has_pending = !pending_items.is_empty();
    let finished_badge = (!running && !has_pending)
        .then(|| compute_turn_duration_badge(false, active_status, events, app.client.is_some()))
        .flatten();
    let latest_summary_seq = finished_badge
        .as_ref()
        .and_then(|_| latest_turn_assistant_body_seq(blocks));
    let duration_summary_seqs = assistant_body_seqs_by_turn(blocks);
    let historical_duration_badges: BTreeMap<i64, super::TurnDurationBadge> =
        duration_summary_seqs
            .iter()
            .filter_map(|(turn, seq)| {
                super::compute_historical_turn_duration_badge(*turn, events)
                    .map(|badge| (*seq, badge))
            })
            .collect();
    let widget_id = |suffix: &str| if main { format!("chat-{suffix}") }
        else { format!("code-chat-{}-{suffix}", task_id.unwrap_or_default()) };

    let mut stream = column![]
        .spacing(18)
        .width(Length::Fixed(content_w))
        .padding(Padding {
            top: 6.0,
            right: 4.0,
            bottom: 14.0,
            left: 0.0,
        });

    if main && app.loading_task {
        stream = stream.push(
            text("正在加载会话事件…")
                .size(13.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }

    // Keep the marker's height when the first page is reached so existing rows stay put.
    let has_remote_earlier = main && app.chat_has_more_history;
    let history_marker: Element<'a, Message> = if main && start_idx == 0 && app.loading_earlier_chat {
        text("正在加载更早的对话…")
            .size(11.5)
            .shaping(text::Shaping::Advanced)
            .color(ink3)
            .into()
    } else if start_idx > 0 || has_remote_earlier {
        button(text("加载更早的对话").size(11.5).shaping(text::Shaping::Advanced))
            .padding([2, 8]).style(ghost_button(ink3, ink1))
            .on_press(Message::LoadEarlierChat).into()
    } else {
        space::vertical().height(Length::Fixed(1.0)).into()
    };
    stream = stream.push(container(history_marker).width(Length::Fill)
        .height(Length::Fixed(24.0)).align_x(Alignment::Center).align_y(Alignment::Center));

    // Use standard `column!` instead of `iced::widget::keyed_column` because
    // iced_widget 0.14.2's `keyed::Column::diff` calls `child.as_widget().diff(tree)`
    // directly without checking `tree.tag`, panicking with "Downcast on stateless state"
    // whenever keys shift or conversations switch between stateless/stateful rows.
    let mut history = column![].spacing(18).width(Length::Fill);
    let rows = transcript_rows(
        &blocks[start_idx..], expanded_process,
        running && app.visible_pending(target).next().is_none(),
    );
    let open_calls: std::collections::HashSet<_> = rows.iter().filter_map(|entry| match entry {
        TranscriptRow::Detail { block: TranscriptBlock::Tool { seq, call_id, .. }, .. }
            if expanded_tools.contains(seq) => Some(call_id.as_str()),
        _ => None,
    }).collect();
    // When a picture is visible inside an open detail card, omit it from the outside strips.
    let mut outside_visuals: std::collections::HashSet<_> = visuals.iter()
        .filter(|v| v.call_id.as_deref().is_some_and(|id| open_calls.contains(id)))
        .map(|v| (&v.task_id, &v.artifact_id)).collect();
    let block_context = MessageBlockContext {
        app, target, task_id, markdown_workspace: &markdown_workspace, cache, content_w, p, main,
        expanded_tools, tool_details, pending_tool_details, toggled_json_paths, visuals,
        latest_summary_seq,
        finished_duration_badge: finished_badge.as_ref(),
        historical_duration_badges: &historical_duration_badges,
    };
    // The outer viewport crops the center below its layout minimum. Keep the
    // file actions inside its visible edge while there is room for a full row.
    let card_w = if main && !app.editor_overview {
        let visible = app.workspace_columns().center;
        let crop = (crate::workspace_columns::MIN_CENTER_LAYOUT - visible).max(0.0);
        (content_w - (crop - 24.0).max(0.0)).max(232.0).min(content_w)
    } else {
        content_w
    };
    let change_card = |summary| {
        let files = app.local_files.get(&target)
            .filter(|snapshot| snapshot.workspace == markdown_workspace);
        let card = view_changes_card(summary, task_id, files.map(|s| &s.missing), card_w, app.tone.is_dark(), p);
        let edge = if app.prefer_left_panel { Alignment::End } else { Alignment::Start };
        container(card).width(Length::Fill).align_x(edge)
    };
    let mut visible_turn = None;
    for entry in rows {
        let (blk, detail, show_body, evidence_only) = match entry {
            TranscriptRow::Process { key, items, live } => {
                history = history.push(view_process_header(key, items, live, content_w, expanded_process.contains(&key), app.tone.is_dark(), Id::from(widget_id(&format!("process-{key}"))), p));
                continue;
            }
            TranscriptRow::Detail { block, show_body } => (block, true, show_body, false),
            TranscriptRow::Body(block) => {
                if let Some(summary) = changes_before_user(&mut visible_turn, block, changes) {
                    history = history.push(change_card(summary));
                }
                (block, false, true, false)
            }
            TranscriptRow::Evidence(block) => (block, false, false, true),
        };
        if let Some(rendered) = view_message_block(
            &block_context, blk, detail, show_body, evidence_only, &widget_id, &mut outside_visuals,
        ) {
            history = history.push(rendered);
        }
    }
    for pending in pending_items {
        history = history.push(view_conversation_user(
            app, task_id, &markdown_workspace, &pending.body, pending.badge.as_deref(), &pending.attachments, None, content_w, p, cache,
            widget_id(&format!("user-pending-{}", pending.request_id)), main,
        ));
    }
    if start_idx < blocks.len() || has_pending {
        stream = stream.push(history);
    }

    // Only the last turn needs the task completion gate; earlier turns closed at user boundaries.
    if !running && active_task.is_some_and(|task| crate::kernel::show_finished_task_changes(&task.status))
        && let Some(latest_turn) = inline_changes_for_latest_turn(blocks, changes, has_pending)
    {
        stream = stream.push(change_card(latest_turn));
    }

    if !blocks.is_empty()
        && latest_summary_seq.is_none()
        && let Some(badge) = finished_badge.as_ref()
    {
        stream = stream.push(
            container(view_turn_duration_badge(badge, p, true))
                .width(Length::Fixed(content_w))
                .align_x(Alignment::Start),
        );
    }

    // T11 · Inline NoteProposals (AGENTS.md suggestions)
    for note in app.cached_notes.iter().filter(|_| main) {
        if app.dismissed_notes.contains(&note.call_id) {
            continue;
        }
        stream = stream.push(
            container(
                column![
                    row![
                        container(ui_icon(UiIcon::Doc, 13.5, rgba(p.brand_deep)))
                            .width(Length::Fixed(24.0))
                            .height(Length::Fixed(24.0))
                            .align_x(Alignment::Center)
                            .align_y(Alignment::Center)
                            .style(move |_| flat_surface(p.brand_soft, leaf_stamp_radius())),
                        text("提议写入项目规则 (AGENTS.md)")
                            .size(12.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(rgba(p.brand_deep)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text(note.note.clone())
                        .size(13.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    row![
                        leaf_primary_btn(
                            "采纳写入",
                            p,
                            Message::AcceptNoteProposal(note.call_id.clone(), note.note.clone()),
                        ),
                        button(
                            text("忽略")
                                .size(12.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        )
                        .padding([6, 10])
                        .style(ghost_button(ink3, ink1))
                        .on_press(Message::DismissNoteProposal(note.call_id.clone())),
                    ]
                    .spacing(10),
                ]
                .spacing(9),
            )
            .padding(Padding::from([14, 16]))
            .width(Length::Fixed(content_w))
            .style(move |_| flat_surface(p.brand_mist, 18.0.into())),
        );
    }

    for ap in approvals {
        let key = crate::state::ApprovalKey::new(task_id.unwrap_or_default(), ap);
        if !app.submitted_approvals.contains(&key) {
            stream = stream.push(super::approval::approval_card(ap, key, target, p, false));
        }
    }

    let centered_stream = container(stream)
        .width(Length::Fill)
        .align_x(Alignment::Center);
    if main {
        return chat_viewport::preserve_chat_viewport(
            paper_scroll(centered_stream, p)
                .id(chat_scroll_id())
                .anchor_bottom()
                .on_scroll(|vp| Message::ChatScrolled { distance_from_bottom: vp.absolute_offset().y })
                .width(Length::Fill)
                .height(Length::Fill),
            app.chat_disclosure_revision,
            (app.chat_history_start(), app.events.head),
            app.chat_scrolled_away,
            app.active_task_id.clone(),
        );
    }

    let session = task_id.unwrap_or_default().to_owned();
    let scroll_content: Element<'a, Message> = centered_stream.into();
    let scroll_content = scroll_content.map({
        let session = session.clone();
        move |msg| side_transcript_message(&session, msg)
    });
    let scroll = chat_viewport::preserve_side_chat_viewport(
        paper_scroll(scroll_content, p)
            .id(Id::from(widget_id("scroll")))
            .anchor_bottom()
            .width(Length::Fill)
            .height(Length::Fill),
        side.disclosure_revision,
        (side.history_start(), side.events.head),
        session.clone(),
    );
    let mut body = column![scroll].spacing(8).width(Length::Fill).height(Length::Fill);
    let side_running_badge = running
        .then(|| compute_turn_duration_badge(true, active_status, events, app.client.is_some()))
        .flatten();
    if !side.evidence.plan.is_empty() {
        let plan = view_plan_progress(
            &side.evidence.plan, side.plan_expanded, running, side_running_badge.as_ref(), p, app.tone, content_w,
            |expanded| Message::SideTranscript(session, SideTranscriptAction::TogglePlan(expanded)),
        );
        body = body.push(container(paper_scroll(plan, p).height(Length::Shrink))
            .width(Length::Fill).max_height(260.0).align_x(Alignment::Center));
    } else if let Some(badge) = side_running_badge.as_ref() {
        body = body.push(
            container(
                row![space::horizontal(), view_turn_duration_badge(badge, p, true)]
                    .width(Length::Fixed(content_w))
                    .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .align_x(Alignment::Center),
        );
    }
    body.into()
}

pub(super) fn side_transcript_message(task_id: &str, msg: Message) -> Message {
    let action = match msg {
        Message::ToggleProcessExpand(seq) => SideTranscriptAction::ToggleProcess(seq),
        Message::ToggleToolExpand(seq) => SideTranscriptAction::ToggleTool(seq),
        Message::ToggleJsonNode(path) => SideTranscriptAction::ToggleJson(path),
        Message::LoadEarlierChat => SideTranscriptAction::LoadEarlier,
        Message::OpenLink(link) => SideTranscriptAction::OpenLink(link, false),
        Message::PreviewFile(link) => SideTranscriptAction::OpenLink(link, true),
        Message::SelectDiffFile(turn, path) => SideTranscriptAction::OpenDiff(turn, path),
        other => return other,
    };
    Message::SideTranscript(task_id.to_owned(), action)
}

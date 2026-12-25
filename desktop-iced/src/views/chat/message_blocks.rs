use crate::icons::{UiIcon, material_file_icon, ui_icon};
use crate::kernel::{FileOpenKind, VisualEvidenceItem, classify_file_open_kind, workspace_basename};
use crate::markdown_view::{MarkdownMedia, render_markdown_with_weather, render_reasoning_with_weather};
use crate::state::{
    AppRuntime, CompactText, ConfirmAction, ConfirmDialogState, Message, PermissionTarget,
    TranscriptBlock, UserQuestion,
};
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::ui::view_studio_context_chip;
use crate::views::{bold_font, semibold_font, status_color};
use crate::widgets::leaf_dot;
use iced::widget::{Id, button, column, container, image, row, space, svg, text};
use iced::{Alignment, Color, ContentFit, Element, Length, Padding};
use std::collections::{BTreeMap, HashMap, HashSet};

use super::composer::{attachment_type_label, composer_tip, view_user_text};
use super::plan_and_media::view_visual_evidence_strip;
use super::{TurnDurationBadge, truncate_single_line, view_turn_duration_badge};

pub(super) struct MessageBlockContext<'a, 'view> {
    pub(super) app: &'a AppRuntime,
    pub(super) target: PermissionTarget,
    pub(super) task_id: Option<&'view str>,
    pub(super) markdown_workspace: &'view str,
    pub(super) cache: &'view MacTextCache,
    pub(super) content_w: f32,
    pub(super) p: Palette,
    pub(super) main: bool,
    pub(super) expanded_tools: &'a HashSet<i64>,
    pub(super) tool_details: &'a HashMap<i64, CompactText>,
    pub(super) pending_tool_details: &'a HashSet<i64>,
    pub(super) toggled_json_paths: &'a HashSet<String>,
    pub(super) visuals: &'a [VisualEvidenceItem],
    pub(super) latest_summary_seq: Option<i64>,
    pub(super) finished_duration_badge: Option<&'view TurnDurationBadge>,
    pub(super) historical_duration_badges: &'view BTreeMap<i64, TurnDurationBadge>,
}

pub(super) fn view_message_block<'a>(
    ctx: &MessageBlockContext<'a, '_>,
    blk: &'a TranscriptBlock,
    detail: bool,
    show_body: bool,
    evidence_only: bool,
    widget_id: impl FnOnce(&str) -> String,
    outside_visuals: &mut HashSet<(&'a String, &'a String)>,
) -> Option<Element<'a, Message>> {
    let MessageBlockContext {
        app, target, task_id, markdown_workspace, cache, content_w, p, main,
        expanded_tools, tool_details, pending_tool_details, toggled_json_paths, visuals,
        latest_summary_seq, finished_duration_badge, historical_duration_badges,
    } = *ctx;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let coral = rgba(p.coral);
    let mut rendered: Option<Element<'a, Message>> = None;
    let seq = blk.seq();
    match blk {
        TranscriptBlock::User {
            turn,
            text: body,
            studio_badge,
            attachments,
            ..
        } => {
            rendered = Some(view_conversation_user(
                app, task_id, markdown_workspace, body, studio_badge.as_deref(), attachments, main.then_some(*turn), content_w, p, cache,
                widget_id(&format!("user-{seq}")), main,
            ));
        }
        TranscriptBlock::Assistant {
            text: body,
            reasoning,
            streaming,
            tool_progress,
            question,
            ..
        } => {
            let weather_active = main && crate::views::weather::ambience::is_active(app);
            let mut acol = column![].spacing(10);
            if detail && !reasoning.trim().is_empty() {
                acol = acol.push(
                    container(render_reasoning_with_weather(
                        reasoning, (content_w - 28.0).max(160.0), p, weather_active, cache,
                        MarkdownMedia { workspace: markdown_workspace, document: None, visual_cache: Some(&app.visual_cache_paths), task_id },
                    ))
                    .padding(Padding { left: 20.0, ..Padding::ZERO }),
                );
            }
            if detail && *streaming && let Some(progress) = tool_progress {
                acol = acol.push(
                    container(
                        row![
                            leaf_dot(6.0, brand),
                            text(progress.clone())
                                .size(12.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(rgba(p.brand_deep)),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding { left: 20.0, ..Padding::ZERO }),
                );
            }

            if show_body && let Some(question) = question {
                acol = acol.push(view_user_question(app, target, seq, question, p));
            } else if show_body && !body.trim().is_empty() {
                acol = acol.push(render_markdown_with_weather(
                    body,
                    (content_w - 8.0).max(100.0),
                    p,
                    weather_active,
                    cache,
                    MarkdownMedia { workspace: markdown_workspace, document: None, visual_cache: Some(&app.visual_cache_paths), task_id },
                    |code| Message::CopyToClipboard(code, "已复制代码块".into()),
                    Message::OpenLink,
                ));
                let mut footer_row = row![
                    button(
                        row![
                            ui_icon(UiIcon::Copy, 12.5, ink3),
                            text("复制")
                                .size(10.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([3, 7])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_solid,
                        ink1,
                        6.0.into(),
                    ))
                    .on_press(Message::CopyToClipboard(
                        body.clone(),
                        "已复制助手回复".into(),
                    )),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                if *streaming {
                    footer_row = footer_row.push(
                        text(if let Some(progress) = tool_progress {
                            format!("● {progress}")
                        } else {
                            "● 输出中…".into()
                        })
                        .size(11.0)
                        .shaping(text::Shaping::Advanced)
                        .color(brand),
                    );
                } else if let Some(badge) = if latest_summary_seq == Some(seq) {
                    finished_duration_badge
                } else {
                    historical_duration_badges.get(&seq)
                } {
                    footer_row = footer_row.push(view_turn_duration_badge(badge, p, true));
                }
                acol = acol.push(footer_row);
            }
            if (detail && (!reasoning.trim().is_empty() || (*streaming && tool_progress.is_some())))
                || (show_body && (question.is_some() || !body.trim().is_empty()))
            {
                rendered = Some(acol.into());
            }
        }
        TranscriptBlock::Tool {
            seq,
            call_id,
            name,
            meta,
            status,
            full_args,
            full_result,
            detail_seq,
            ..
        } => {
            let open = !evidence_only && expanded_tools.contains(seq);
            let mut evidence = (!call_id.is_empty() && (open || evidence_only)).then(|| {
                visuals.iter().filter(|v| v.call_id.as_deref() == Some(call_id.as_str()))
                    .filter(|v| !evidence_only || outside_visuals.insert((&v.task_id, &v.artifact_id)))
                    .collect::<Vec<_>>()
            }).filter(|items| !items.is_empty()).map(|items| {
                view_visual_evidence_strip(app, &items, if open { content_w - 28.0 } else { content_w }, p)
            });
            if evidence_only {
                rendered = evidence;
            } else {
                let loaded = tool_details.get(seq);
                let preview_only = detail_seq.is_some() && loaded.is_none();
                rendered = Some(crate::tool_format::view_tool_block(
                    *seq, name, meta, status, full_args, loaded.unwrap_or(full_result),
                    preview_only, pending_tool_details.contains(seq),
                    open, evidence.take(), toggled_json_paths, content_w, p, app.tone.is_dark(),
                    visuals.iter().any(|v| v.call_id.as_deref() == Some(call_id.as_str())),
                ));
            }
        }
        TranscriptBlock::Subagent {
            task_id,
            title,
            status,
            summary,
            ..
        } => {
            let mut r = row![
                leaf_dot(8.0, status_color(status, p)),
                column![
                    text(format!("子代理 · {title}"))
                        .size(13.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    text(summary.clone())
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                ]
                .spacing(3),
                space::horizontal(),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if !task_id.is_empty() {
                r = r.push(
                    button(
                        text("查看子会话 →")
                            .size(11.5)
                            .font(bold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(rgba(p.brand_deep)),
                    )
                    .padding([5, 12])
                    .style(flat_button(
                        p.brand_soft,
                        p.bg_tint_hover,
                        rgba(p.brand_deep),
                        leaf_dual_radius(),
                    ))
                    .on_press(Message::SelectTask(task_id.clone())),
                );
            }
            rendered = Some(
                container(r)
                    .padding(Padding::from([12, 16]))
                    .width(Length::Fixed(content_w))
                    .style(move |_| flat_surface(p.bg_tint_solid, 18.0.into())).into(),
            );
        }
        TranscriptBlock::ObserverCard {
            title,
            reason,
            severity,
            ..
        } => {
            let bg = if severity == "warn" || severity == "high" {
                p.coral_soft
            } else {
                p.ochre_soft
            };
            rendered = Some(
                container(
                    column![
                        text(format!("◈ 蓝图观察者 · {title}"))
                            .size(12.5)
                            .font(bold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                        text(reason.clone())
                            .size(12.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    ]
                    .spacing(4),
                )
                .padding(Padding::from([12, 16]))
                .width(Length::Fixed(content_w))
                .style(move |_| flat_surface(bg, 16.0.into())).into(),
            );
        }
        TranscriptBlock::TurnError {
            message,
            interrupted,
            ..
        } => {
            let bg = if *interrupted {
                p.ochre_soft
            } else {
                p.coral_soft
            };
            let body: Element<'a, Message> = if *interrupted {
                text(message.clone())
                    .size(12.5)
                    .shaping(text::Shaping::Advanced)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .color(ink1)
                    .into()
            } else {
                column![
                    row![
                        text("执行失败")
                            .size(12.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                        iced::widget::Space::new().width(Length::Fill),
                        button(
                            row![
                                ui_icon(UiIcon::Folder, 12.0, coral),
                                text("日志目录")
                                    .size(11.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(coral),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .padding([2, 8])
                        .style(flat_button(
                            Color::TRANSPARENT,
                            p.bg_paper,
                            coral,
                            6.0.into(),
                        ))
                        .on_press(Message::OpenRuntimeLogsDir),
                        button(
                            row![
                                ui_icon(UiIcon::Copy, 12.0, coral),
                                text("复制错误")
                                    .size(11.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(coral),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .padding([2, 8])
                        .style(flat_button(
                            Color::TRANSPARENT,
                            p.bg_paper,
                            coral,
                            6.0.into(),
                        ))
                        .on_press(Message::CopyToClipboard(
                            message.clone(),
                            "已复制错误信息".into(),
                        )),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    text(message.clone())
                        .size(12.5)
                        .shaping(text::Shaping::Advanced)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .color(coral),
                ]
                .spacing(6)
                .width(Length::Fill)
                .into()
            };
            rendered = Some(
                container(body)
                    .padding(Padding::from([10, 14]))
                    .width(Length::Fixed(content_w))
                    .style(move |_| flat_surface(bg, 14.0.into()))
                    .into(),
            );
        }
    }
    rendered
}

pub(crate) fn view_copied_file_link<'a>(
    token: &str, remove: Option<Message>, p: Palette,
) -> Option<Element<'a, Message>> {
    let (uri, target) = crate::kernel::copied_file_link(token)?;
    let name = workspace_basename(&target.path);
    let link = button(row![
        material_file_icon(&target.path, 16.0),
        text(name.clone()).size(12.5).font(semibold_font())
            .shaping(text::Shaping::Advanced).wrapping(text::Wrapping::WordOrGlyph),
    ].spacing(5).align_y(Alignment::Center))
        .padding([2, 4])
        .style(ghost_button(rgba(p.brand_deep), rgba(p.ink_1)))
        .on_press(Message::PreviewFile(uri.to_owned()));
    let mut chip = row![composer_tip(link, target.path, p)].spacing(2).align_y(Alignment::Center);
    if let Some(remove) = remove {
        chip = chip.push(composer_tip(
            button(ui_icon(UiIcon::Close, 12.0, rgba(p.ink_3))).padding(3)
                .style(ghost_button(rgba(p.ink_3), rgba(p.ink_1))).on_press(remove),
            format!("移除 {name}"), p,
        ));
    }
    Some(chip.into())
}

pub(crate) fn view_user_attachments<'a>(
    app: &AppRuntime, task_id: Option<&str>, attachments: &[crate::kernel::UserAttachmentInfo],
    width: f32, p: Palette,
) -> Element<'a, Message> {
    view_user_attachment_cards(app, task_id, attachments, width, None, p)
}

fn view_user_attachment_cards<'a>(
    app: &AppRuntime, task_id: Option<&str>, attachments: &[crate::kernel::UserAttachmentInfo],
    width: f32, widget_prefix: Option<&str>, p: Palette,
) -> Element<'a, Message> {
    let task_id = task_id.unwrap_or_default();
    let ink = rgba(p.ink_1);
    let muted = rgba(p.ink_3);
    let active = rgba(p.brand_deep);
    let mut cards = row![].spacing(8).align_y(Alignment::Center);
    for (index, attachment) in attachments.iter().enumerate() {
        let name = workspace_basename(&attachment.name);
        let label = truncate_single_line(&name, 22);
        let path = attachment.local_path.as_ref().or_else(|| {
            let key = attachment.download_url(task_id)?;
            app.user_attachment_paths.get(&key).and_then(Option::as_ref)
                .or_else(|| app.pending_thumbnail_paths.get(&key))
        });
        let caption = text(label).size(11.5).font(semibold_font())
            .wrapping(text::Wrapping::None).shaping(text::Shaping::Advanced).color(ink);
        let body: Element<'a, Message> = if attachment.is_image {
            let thumb: Element<'a, Message> = match path {
                Some(path) if matches!(classify_file_open_kind(&name), FileOpenKind::Image { is_svg: true }) => {
                    svg(svg::Handle::from_path(path)).width(Length::Fill).height(Length::Fill)
                        .content_fit(ContentFit::Contain).into()
                }
                Some(path) => image(image::Handle::from_path(path)).width(Length::Fill).height(Length::Fill)
                    .content_fit(ContentFit::Contain).into(),
                None => material_file_icon(&name, 26.0),
            };
            column![
                container(thumb).id(Id::from(match widget_prefix {
                    Some(prefix) => format!("{prefix}-attachment-image-{index}"),
                    None => format!("user-attachment-image-{index}"),
                }))
                    .width(Length::Fill).height(Length::Fixed(92.0))
                    .align_x(Alignment::Center).align_y(Alignment::Center),
                container(caption).clip(true),
            ].spacing(5).align_x(Alignment::Center).width(Length::Fixed(140.0)).into()
        } else {
            row![
                material_file_icon(&name, 24.0),
                column![caption, text(attachment_type_label(&name)).size(10.0)
                    .shaping(text::Shaping::Advanced).color(muted)].spacing(2),
            ].spacing(7).align_y(Alignment::Center).into()
        };
        let action = Message::OpenUserAttachment { task_id: task_id.to_owned(), attachment: attachment.clone() };
        let card = button(body).padding([6, 8]).style(flat_button(p.bg_paper, p.bg_tint_hover, active, 8.0.into()))
            .on_press(action);
        let card: Element<'a, Message> = match path.filter(|_| attachment.is_image) {
            Some(path) => crate::views::ui::image_menu::target(card, crate::kernel::DownloadAssetSource::LocalFile {
                path: path.to_path_buf(), suggested_name: Some(name.clone()),
            }),
            None => card.into(),
        };
        cards = cards.push(composer_tip(card, name, p));
    }
    paper_scroll_x(cards, p).width(Length::Fixed(width)).into()
}

pub(super) fn view_conversation_user<'a>(
    app: &AppRuntime, task_id: Option<&str>, workspace: &str, body: &str, studio_badge: Option<&str>,
    attachments: &[crate::kernel::UserAttachmentInfo], turn: Option<usize>,
    content_w: f32, p: Palette, cache: &MacTextCache, row_id: String, main: bool,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let _brand = rgba(p.brand);
    let bubble_max_w = (content_w * 0.78).max(260.0).min(content_w - 4.0);
    let bubble_text_w = (bubble_max_w - 36.0).max(100.0);
    let (parsed_ctx, parsed_body) = if studio_badge.is_none() {
        crate::kernel::split_studio_view_context(body)
    } else {
        (None, body.to_owned())
    };
    let effective_badge: Option<String> = studio_badge
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| parsed_ctx.map(|c| c.label));
    let clean_body = parsed_body;

    let mut stack_col = column![].spacing(5).align_x(Alignment::End);
    if let Some(badge) = effective_badge {
        stack_col = stack_col.push(view_studio_context_chip(&badge, p));
    }

    let mut ucol = column![].spacing(8);
    if !attachments.is_empty() {
        ucol = ucol.push(view_user_attachment_cards(
            app, task_id, attachments, bubble_text_w, (!main).then_some(row_id.as_str()), p,
        ));
    }
    if !clean_body.trim().is_empty() || attachments.is_empty() {
        ucol = ucol.push(view_user_text(&clean_body, bubble_text_w, p, cache, workspace));
    }

    let has_body = !clean_body.trim().is_empty();
    let mut user_actions = row![].spacing(8).align_y(Alignment::Center);
    if has_body {
        user_actions = user_actions.push(
            button(
                row![
                    ui_icon(UiIcon::Copy, 12.5, ink3),
                    text("复制")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([2, 6])
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_solid,
                ink1,
                6.0.into(),
            ))
            .on_press(Message::CopyToClipboard(
                clean_body,
                "已复制消息内容".into(),
            )),
        );
    }
    if let Some(turn) = turn {
        let rewind_tid = task_id
            .or(app.active_task_id.as_deref())
            .unwrap_or_default()
            .to_owned();
        let rewind_running = app
            .tasks
            .iter()
            .find(|t| t.task_id == rewind_tid)
            .is_some_and(|t| {
                matches!(
                    t.status.as_str(),
                    "running" | "queued" | "in_progress" | "cancelling"
                )
            });
        let (confirm_body, confirm_label) = if rewind_running {
            (
                format!(
                    "当前任务正在运行。确认后将先停止正在进行的任务，再撤销第 {turn} 轮及之后所有轮次的工作区文件改动与对话记录，并把本条消息填回输入框。此操作不可撤销。"
                ),
                "停止并回退",
            )
        } else {
            (
                "将撤销该轮及之后所有轮次的工作区文件改动与对话记录，并把本条消息填回输入框。此操作不可撤销。".into(),
                "确认回退",
            )
        };
        user_actions = user_actions.push(
            button(
                row![
                    ui_icon(UiIcon::Rewind, 12.5, ink3),
                    text("回退")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([2, 6])
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_solid,
                ink1,
                6.0.into(),
            ))
            .on_press(Message::RequestConfirm(ConfirmDialogState {
                title: format!("确认回退到第 {turn} 轮之前？"),
                body: confirm_body,
                confirm_label: confirm_label.into(),
                action: ConfirmAction::RewindToTurn(rewind_tid, turn),
            })),
        );
    }

    stack_col = stack_col
        .push(
            container(ucol)
                .padding(Padding::from([12, 18]))
                .max_width(bubble_max_w)
                .style(move |_| flat_surface(p.bg_user, arch_radius())),
        )
        .push(user_actions);

    container(stack_col).id(Id::from(row_id)).width(Length::Fill).align_x(Alignment::End).into()
}

pub(crate) fn view_user_question<'a>(
    app: &'a AppRuntime, target: PermissionTarget, seq: i64, question: &'a UserQuestion, p: Palette,
) -> Element<'a, Message> {
    let ink = rgba(p.ink_1);
    let muted = rgba(p.ink_2);
    let accent = rgba(p.brand_deep);
    let session = app.permission_task(target);
    let enabled = session.is_some()
        && app.composer_task(target).is_some_and(|task| task.status == "completed" && task.parent_task_id.is_none())
        && app.latest_question(target).is_some_and(|(latest, _)| latest == seq)
        && app.visible_pending(target).next().is_none()
        && !app.permission_saving(target) && !app.model_saving(target);
    let line = |label: &'a str, size, color| text(label).size(size).color(color)
        .shaping(text::Shaping::Advanced).wrapping(text::Wrapping::WordOrGlyph);
    let mut body = column![
        line("请你决定", 11.5, accent).font(semibold_font()),
        line(&question.question, 15.0, ink).font(semibold_font()),
    ].spacing(8);
    for (index, option) in question.options.iter().enumerate() {
        let mut title = row![line(&option.label, 13.0, ink).font(semibold_font())]
            .spacing(8).align_y(Alignment::Center);
        if option.recommended {
            title = title.push(container(line("推荐", 10.5, accent))
                .padding([2, 6]).style(move |_| flat_surface(p.brand_soft, 5.0.into())));
        }
        let mut copy = column![title].spacing(4).width(Length::Fill);
        if !option.description.is_empty() {
            copy = copy.push(line(&option.description, 12.0, muted));
        }
        let choice = row![copy, ui_icon(UiIcon::ArrowRight, 13.0, if enabled { accent } else { muted })]
            .spacing(8).align_y(Alignment::Center);
        let mut control = button(choice).padding([9, 11]).width(Length::Fill)
            .style(flat_button(p.bg_paper, p.bg_tint_hover, ink, 7.0.into()));
        if enabled && let Some(session) = session {
            control = control.on_press(Message::AnswerQuestion(target, session.to_owned(), seq, index));
        }
        body = body.push(control);
    }
    container(body).padding(14).width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())).into()
}

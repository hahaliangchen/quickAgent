//! Right Tonal Inspector (`预览 | 变更` — exact React `CodexRightPanel.tsx`),
//! interactive `FlowView` canvas, and detachable `BlueprintObserver` drawer —
//! all in Pure Paper Flat style.

use crate::icons::{UiIcon, tool_icon_badge, ui_icon};
use crate::markdown_view::{MarkdownMedia, render_markdown};
use crate::state::*;
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::{
    bold_font, leaf_primary_btn, mono_font, semibold_font,
};
use crate::widgets::leaf_dot;
use crate::workspace_columns::MIN_INSPECTOR_WIDTH;
use iced::widget::{
    button, column, container, row, space, text, text_input,
};
use iced::{Alignment, Element, Length, Padding};


// T16 · SESSION-BOUND BLUEPRINT OBSERVER TAB (`BlueprintObserverHost`)
// =========================================================================

use crate::views::ui::truncate_label as truncate_tab_label;

pub(super) fn view_observer_body<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let content_w = (app.workspace_columns().right.max(MIN_INSPECTOR_WIDTH) - 56.0).max(220.0);

    let cfg = app.observer.state.as_ref().map(|s| &s.config);
    let auto_on = cfg.map(|c| c.auto_inspect).unwrap_or(true);
    let obs_running = app.observer_is_running();

    // Bound session title (explicitly tied to watched_task_id)
    let bound_title = app
        .active_task()
        .and_then(|t| {
            t.title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| (!t.prompt.trim().is_empty()).then_some(t.prompt.as_str()))
        })
        .map(|s| truncate_tab_label(s.lines().next().unwrap_or(s), 26))
        .unwrap_or_else(|| "当前会话".to_string());

    // Resolve Observer's active model (dedicated observer model, or fallback to main orchestrator model)
    // and its valid per-model reasoning effort strictly against declared capabilities.
    let (_obs_prov, obs_model, obs_follow_main, obs_effort) =
        app.resolved_observer_model_and_effort();
    let active_model_text = if obs_model.is_empty() {
        "选择模型".to_string()
    } else if obs_follow_main {
        format!("{} (主)", truncate_tab_label(&obs_model, 16))
    } else {
        truncate_tab_label(&obs_model, 20)
    };

    let mut top_col = column![].spacing(8);

    // 1. Bound session + Auto-Inspect + Inspect Now controls
    let bound_banner = container(
        row![
            leaf_dot(6.5, if obs_running { rgba(p.ochre) } else { brand }),
            column![
                text("蓝图观察者 · 绑定当前会话")
                    .size(11.5)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                text(bound_title)
                    .size(10.5)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .spacing(1)
            .width(Length::Fill),
            button(
                text(if auto_on { "自动巡检: 开" } else { "自动巡检: 关" })
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(if auto_on { p.brand_ink } else { ink2 }),
            )
            .padding([4, 9])
            .style(flat_button(
                if auto_on { brand } else { p.bg_tint_solid },
                p.bg_tint_hover,
                if auto_on { p.brand_ink } else { ink1 },
                capsule_cut_radius(),
            ))
            .on_press(Message::ObserverToggleAutoInspect),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 11])
    .style(move |_| flat_surface(p.bg_paper, 12.0.into()));
    top_col = top_col.push(bound_banner);

    // 2. Active Model Picker trigger + Action buttons + Context/Cost badge
    let mut obs_m_row = row![
        leaf_dot(5.5, brand),
        text(active_model_text)
            .size(11.0)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if !obs_effort.is_empty() {
        obs_m_row = obs_m_row.push(
            text(crate::kernel::effort_word_zh(&obs_effort).to_string())
                .size(10.0)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }
    obs_m_row = obs_m_row.push(ui_icon(UiIcon::ChevronDown, 10.0, ink3));

    let model_btn = button(obs_m_row)
        .padding([5, 9])
        .style(flat_button(
            if app.model_picker.target == Some(ModelPickerTarget::Observer) {
                p.brand_soft
            } else {
                p.bg_paper
            },
            p.bg_tint_hover,
            ink1,
            capsule_cut_radius(),
        ))
        .on_press(Message::OpenModelPicker(ModelPickerTarget::Observer));

    let mut action_row = row![
        model_btn,
        space::horizontal(),
        leaf_primary_btn("立即巡检", p, Message::ObserverInspectNow),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if app.is_active_running() {
        action_row = action_row.push(
            button(
                text("停主任务")
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(coral),
            )
            .padding([6, 9])
            .style(flat_button(
                p.coral_soft,
                p.bg_tint_hover,
                coral,
                capsule_cut_radius(),
            ))
            .on_press(Message::CancelRunningTask),
        );
    }
    top_col = top_col.push(action_row);

    if let Some(ctx) = &app.observer.cached_context {
        top_col = top_col.push(
            row![
                text("观察者消耗")
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                crate::views::chat::view_context_usage_pill(ctx, p, app.tone.ring_track(), true),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }

    // 3. Observer Model & Per-Model Thinking Level selector now renders via floating `view_model_picker_overlay`!

    // 3b. Persistent Goal Proxy Status Bar (when goal status != idle)
    if let Some(obs) = &app.observer.state
        && obs.link.goal.status != "idle"
    {
        let goal = &obs.link.goal;
        let (status_label, badge_color, bar_bg) = match goal.status.as_str() {
            "active" => ("代理中", brand_deep, p.brand_soft),
            "paused" => ("已暂停", rgba(p.ochre), p.ochre_soft),
            "need_user" => ("等待你确认", rgba(p.ochre), p.ochre_soft),
            "done" => ("已完成", brand_deep, p.brand_soft),
            _ => (goal.status.as_str(), ink2, p.bg_tint_solid),
        };
        let mut goal_header = row![
            leaf_dot(6.0, badge_color),
            text(status_label)
                .size(11.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(badge_color),
            text(format!("{}/{} 轮", goal.auto_turns_used, goal.max_auto_turns))
                .size(10.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            space::horizontal(),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if goal.status == "active" {
            goal_header = goal_header.push(
                button(
                    text("暂停")
                        .size(10.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                )
                .padding([3, 8])
                .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, 6.0.into()))
                .on_press(Message::ObserverGoalAction {
                    op: "pause".into(),
                    goal: None,
                    max_auto_turns: None,
                }),
            );
        } else if (goal.status == "paused" || goal.status == "need_user")
            && !goal.text.trim().is_empty()
        {
            goal_header = goal_header.push(
                button(
                    text("继续")
                        .size(10.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(p.brand_ink),
                )
                .padding([3, 8])
                .style(flat_button(brand, brand_deep, p.brand_ink, 6.0.into()))
                .on_press(Message::ObserverGoalAction {
                    op: "resume".into(),
                    goal: None,
                    max_auto_turns: None,
                }),
            );
        }
        goal_header = goal_header.push(
            button(
                text("清除")
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            )
            .padding([3, 6])
            .style(ghost_button(ink3, ink1))
            .on_press(Message::ObserverGoalAction {
                op: "clear".into(),
                goal: None,
                max_auto_turns: None,
            }),
        );
        let mut goal_col = column![goal_header].spacing(4);
        if !goal.text.trim().is_empty() {
            goal_col = goal_col.push(
                text(format!("目标：{}", goal.text.trim()))
                    .size(11.0)
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            );
        }
        if !goal.reason.trim().is_empty() {
            goal_col = goal_col.push(
                text(goal.reason.trim().to_owned())
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            );
        }
        top_col = top_col.push(
            container(goal_col)
                .padding(Padding::from([8, 10]))
                .width(Length::Fill)
                .style(move |_| flat_surface(bar_bg, 10.0.into())),
        );
    }

    // 4. Suggestion card (if unhandled suggestion exists)
    if let Some(obs) = &app.observer.state
        && let Some(sug) = &obs.link.latest_suggestion
        && !obs.link.dismissed_suggestion_ids.iter().any(|id| id == &sug.id)
    {
        top_col = top_col.push(
            container(
                column![
                    row![
                        leaf_dot(
                            6.5,
                            if sug.severity == "high" || sug.severity == "blocker" {
                                coral
                            } else {
                                brand
                            },
                        ),
                        text(format!("{} · {}", sug.title, sug.severity))
                            .size(12.5)
                            .font(bold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                    text(sug.reason.clone())
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    row![
                        if sug.action == "draft_next" {
                            leaf_primary_btn(
                                "填入输入框 (Tab)",
                                p,
                                Message::ObserverAcceptGhost,
                            )
                        } else {
                            leaf_primary_btn(
                                "注入主会话纠偏",
                                p,
                                Message::ObserverInterjectSuggestion(if sug.interject.is_empty() {
                                    sug.reason.clone()
                                } else {
                                    sug.interject.clone()
                                }),
                            )
                        },
                        button(
                            text("忽略")
                                .size(11.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        )
                        .padding([6, 8])
                        .style(ghost_button(ink3, ink1))
                        .on_press(Message::ObserverDismissSuggestion(sug.id.clone())),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            )
            .padding(Padding::from([12, 14]))
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_paper, 14.0.into())),
        );
    }

    // 5. Live Observer Conversation Transcript (`link.observer_task_id`)
    let transcript_area: Element<'a, Message> = if app.observer.blocks.is_empty() && !obs_running {
        container(
            container(
                column![
                    ui_icon(UiIcon::Doc, 22.0, ink3),
                    text("观察者已绑定当前会话")
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    text("点击「立即巡检」对照蓝图审查主会话，或在下方直接向观察者提问")
                        .size(11.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .padding(20)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .style(move |_| flat_surface(p.bg_paper, 14.0.into())),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        let mut stream = column![].spacing(9).width(Length::Fill);
        let start = app.observer.blocks.len().saturating_sub(36);
        for blk in &app.observer.blocks[start..] {
            match blk {
                TranscriptBlock::User { text: body, .. } if !body.trim().is_empty() => {
                    stream = stream.push(
                        container(
                            text(body.clone())
                                .size(12.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                        )
                        .padding([8, 11])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_user, 12.0.into())),
                    );
                }
                TranscriptBlock::Tool { meta, status, .. } => {
                    let is_err = status == "error";
                    let short_sum = truncate_tab_label(&meta.summary, 28);
                    stream = stream.push(
                        container(
                            row![
                                tool_icon_badge(meta.icon, app.tone.is_dark(), is_err),
                                text(meta.title.clone())
                                    .size(11.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(if is_err { coral } else { ink1 }),
                                text(short_sum)
                                    .size(10.5)
                                    .font(mono_font())
                                    .color(ink3),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                        )
                        .padding([4, 8])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                    );
                }
                TranscriptBlock::Assistant { text: body, .. } if !body.trim().is_empty() => {
                    stream = stream.push(render_markdown(
                        body,
                        content_w,
                        p,
                        cache,
                        MarkdownMedia { workspace: &app.active_workspace(), document: None, visual_cache: None, task_id: None },
                        |code| Message::CopyToClipboard(code, "已复制代码".into()),
                        Message::OpenLink,
                    ));
                }
                _ => {}
            }
        }
        if obs_running {
            stream = stream.push(
                row![
                    leaf_dot(6.0, brand),
                    text("观察者正在巡检并分析…")
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        paper_scroll(stream, p)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    };

    // 6. Observer Chat Input
    let input_box = container(
        row![
            text_input("向观察者提问或下达巡检指示…", &app.observer.draft)
                .on_input(Message::ObserverDraftChanged)
                .on_submit(Message::ObserverSendChat)
                .size(12.5)
                .padding([4, 0])
                .style(borderless_input(p)),
            leaf_primary_btn("发送", p, Message::ObserverSendChat),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([9, 12]))
    .style(move |_| flat_surface(p.bg_paper, composer_radius()));

    container(
        column![top_col, transcript_area, input_box]
            .spacing(10)
            .height(Length::Fill)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding {
        top: 2.0,
        right: 14.0,
        bottom: 14.0,
        left: 14.0,
    })
    .into()
}


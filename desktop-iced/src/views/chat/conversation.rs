use crate::icons::{UiIcon, ui_icon};
use crate::state::{AppRuntime, ChatSubView, InspectorTab, Message, PermissionTarget};
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::{semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, stack, text, text_editor, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use super::composer::view_composer;
use super::plan_and_media::view_plan_progress;
use super::transcript::view_chat_transcript;
use super::{compute_turn_duration_badge, view_conversation_header, view_turn_duration_badge};

pub(super) fn view_conversation<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let content_w = app.center_content_width();
    let active_task = app.active_task();

    let top_header = view_conversation_header(app, p);

    // FlowView shares the exact same 48px `CodexHeader` (matching React `AgentPage.tsx`)
    if app.chat_sub_view == ChatSubView::Flow {
        let centered_composer = container(
            container(view_composer(app, p, "输入指令、@ 引用源码或 / 唤醒技能，回车发送…", cache))
                .width(Length::Fixed(content_w)),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .padding(Padding { bottom: 14.0, ..Padding::ZERO });
        return column![
            top_header,
            crate::views::right_panel::view_flow_canvas(app, p, cache),
            centered_composer,
        ]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    // Read-only selection mode (kept accessible via shortcut if needed, no noisy header button)
    if app.select_mode {
        let editor = text_editor(&app.select_editor)
            .on_action(Message::SelectEditorAction)
            .height(Length::Fill)
            .font(ui_font())
            .size(14.5)
            .padding(18)
            .style(move |_theme, _status| text_editor::Style {
                background: Background::Color(p.bg_tint_solid),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 20.0.into(),
                },
                placeholder: ink3,
                value: ink1,
                selection: p.brand_soft,
            });

        let centered_select_body = container(
            column![editor]
                .width(Length::Fixed(content_w))
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center);
        let centered_composer = container(
            container(view_composer(app, p, "输入指令，@ 引用源码 / 唤醒技能…", cache))
                .width(Length::Fixed(content_w)),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .padding(Padding {
            bottom: 14.0,
            ..Padding::ZERO
        });

        return column![top_header, centered_select_body, centered_composer]
            .spacing(10)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    // Bottom seat: PlanProgress (variant="dock") sits directly above Composer (or Subagent read-only bar)
    let mut composer_seat = column![].spacing(8).width(Length::Fill);

    let is_running = app.is_active_running();
    let active_status = active_task.map(|t| t.status.as_str()).unwrap_or("");
    let running_badge = is_running
        .then(|| compute_turn_duration_badge(true, active_status, &app.events, app.client.is_some()))
        .flatten();

    if !app.cached_plan.is_empty() {
        let docked_plan = container(view_plan_progress(
            &app.cached_plan,
            app.plan_expanded,
            is_running,
            running_badge.as_ref(),
            p,
            app.tone,
            content_w,
            |_| Message::TogglePlanExpand,
        ))
        .width(Length::Fill)
        .align_x(Alignment::Center);
        composer_seat = composer_seat.push(docked_plan);
    } else if let Some(badge) = running_badge.as_ref() {
        let running_row = container(
            row![space::horizontal(), view_turn_duration_badge(badge, p, true)]
                .width(Length::Fixed(content_w))
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center);
        composer_seat = composer_seat.push(running_row);
    }

    let is_subagent = active_task
        .and_then(|t| t.parent_task_id.as_deref())
        .is_some();

    if is_subagent {
        let parent_id = active_task
            .and_then(|t| t.parent_task_id.clone())
            .unwrap_or_default();
        let sub_bar = container(
            row![
                leaf_dot(7.0, brand),
                text("正在查看子代理任务的只读记录")
                    .size(12.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                space::horizontal(),
                button(
                    text("返回主会话")
                        .size(12.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced),
                )
                .padding([6, 14])
                .style(flat_button(p.brand_soft, p.bg_tint_hover, rgba(p.brand_deep), capsule_cut_radius()))
                .on_press(Message::SelectTask(parent_id)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([10, 16]))
        .width(Length::Fixed(content_w))
        .style(move |_| flat_surface(p.bg_tint_solid, arch_radius()));

        composer_seat = composer_seat.push(
            container(sub_bar)
                .width(Length::Fill)
                .align_x(Alignment::Center),
        );
    } else {
        let centered_composer = container(
            container(view_composer(
                app,
                p,
                "输入指令、@ 引用源码或 / 唤醒技能，回车发送…",
                cache,
            ))
            .width(Length::Fixed(content_w)),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center);
        composer_seat = composer_seat.push(centered_composer);
    }

    let bottom_seat = container(composer_seat)
        .width(Length::Fill)
        .padding(Padding {
            top: 4.0,
            right: 0.0,
            bottom: 14.0,
            left: 0.0,
        });

    let scroll_pane = view_chat_transcript(app, p, cache, PermissionTarget::Main, content_w);

    // T08 · Floating `ScrollToBottom` button when scrolled up away from the newest line.
    // Keep `stack![scroll_pane, jump_slot]` unconditional so `scroll_pane` always stays at
    // `Stack -> Child[0]` and Iced never destroys/resets `scrollable::State` back to y=0!
    let jump_slot: Element<'a, Message> = if app.chat_scrolled_away {
        let jump_btn = tooltip(
            button(
                container(ui_icon(UiIcon::ArrowDown, 15.0, ink1))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .style(flat_button(
                p.bg_tint_solid,
                p.bg_tint_hover,
                ink1,
                999.0.into(),
            ))
            .on_press(Message::ScrollChatToBottom),
            container(
                text("回到底部")
                    .size(11.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            )
            .padding([5, 10])
            .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
            tooltip::Position::Top,
        )
        .gap(6);

        container(jump_btn)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding(Padding {
                bottom: 10.0,
                ..Padding::ZERO
            })
            .into()
    } else {
        container(space())
            .width(Length::Fixed(0.0))
            .height(Length::Fixed(0.0))
            .into()
    };

    // Right-edge persistent Blueprint Observer small Tab:
    // Visible ONLY when Observer is switched ON for this session (and not currently showing the Observer tab in right panel).
    // Disappears completely when the top-right Observer toggle switch is turned OFF.
    // Kept at a constant index inside `stack!` so `scroll_pane` stays at `Child[0]` and never resets scroll.
    let observer_slot: Element<'a, Message> = if app.observer_enabled_for_active()
        && !(app.right_open && app.inspector_tab == InspectorTab::Observer)
    {
        let has_suggestion = app
            .observer
            .state
            .as_ref()
            .and_then(|s| {
                s.link.latest_suggestion.as_ref().map(|sug| {
                    !s.link
                        .dismissed_suggestion_ids
                        .iter()
                        .any(|id| id == &sug.id)
                })
            })
            .unwrap_or(false);
        let obs_busy = app.observer.loading || app.observer_is_running();
        let dot_color = if obs_busy || has_suggestion {
            rgba(p.ochre)
        } else {
            brand
        };
        let (tab_bg, tab_hover, tab_fg) = if has_suggestion {
            (p.ochre_soft, p.bg_tint_hover, rgba(p.ochre))
        } else {
            (p.brand_soft, p.bg_tint_hover, rgba(p.brand_deep))
        };
        let tab_radius = iced::border::Radius {
            top_left: 12.0,
            top_right: 0.0,
            bottom_right: 0.0,
            bottom_left: 12.0,
        };
        let edge_tab = tooltip(
            button(
                column![
                    leaf_dot(6.5, dot_color),
                    text("观")
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(tab_fg),
                    text("察")
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(tab_fg),
                    text("者")
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(tab_fg),
                ]
                .spacing(2)
                .align_x(Alignment::Center),
            )
            .padding([10, 8])
            .style(flat_button(tab_bg, tab_hover, tab_fg, tab_radius))
            .on_press(Message::ObserverOpenTab),
            container(
                text(if has_suggestion {
                    "打开观察者侧边栏（有待确认建议）"
                } else if obs_busy {
                    "观察者正在巡检当前会话…"
                } else {
                    "展开当前会话的观察者侧边栏"
                })
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            )
            .padding([5, 10])
            .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
            tooltip::Position::Left,
        )
        .gap(6);

        container(edge_tab)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Center)
            .into()
    } else {
        container(space())
            .width(Length::Fixed(0.0))
            .height(Length::Fixed(0.0))
            .into()
    };

    let rain = crate::views::weather::ambience::rainfall(app);
    let transcript_area: Element<'a, Message> = stack![scroll_pane, rain, jump_slot, observer_slot]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    column![top_header, transcript_area, bottom_seat]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

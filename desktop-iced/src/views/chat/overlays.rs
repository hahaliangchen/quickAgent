use crate::icons::{
    UiIcon, ui_icon,
};
use crate::state::*;
use crate::theme::*;
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use crate::workspace_columns::{DOCK_WIDTH, SPLITTER_WIDTH};
use iced::widget::{
    button, column, container, mouse_area, row, space, stack, text,
};
use iced::{Alignment, Background, Color, Element, Length, Padding};

use super::{floating_picker_style, truncate_single_line};

pub fn view_model_picker_overlay<'a>(
    app: &'a AppRuntime,
    p: Palette,
) -> Option<Element<'a, Message>> {
    let target = app.model_picker.target?;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let dark = app.tone.is_dark();
    let floating_card_style = move |_: &iced::Theme| floating_picker_style(p, dark);
    let hairline = floating_picker_style(p, dark).border.color;

    let (active_prov, active_model, active_effort, active_fast, obs_follow_main) = match target {
        ModelPickerTarget::Main | ModelPickerTarget::CodeChat => {
            let target = if target == ModelPickerTarget::Main { PermissionTarget::Main } else { PermissionTarget::CodeChat };
            let active = app.composer_generation(target);
            (active.provider, active.model, active.effort, active.fast, false)
        }
        ModelPickerTarget::Observer => {
            let (prov, mid, follow, eff) = app.resolved_observer_model_and_effort();
            let fast = app
                .observer
                .state
                .as_ref()
                .map(|s| s.config.fast_mode)
                .unwrap_or(false);
            (prov, mid, eff, fast, follow)
        }
    };

    // Left Card: Model List
    let mut left_col = column![
        container(
            row![
                text(match target {
                    ModelPickerTarget::Observer => "观察者模型",
                    _ => "模型选择",
                })
                .size(11.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
                space::horizontal(),
                button(ui_icon(UiIcon::Close, 12.0, ink3))
                    .padding(2)
                    .style(ghost_button(ink3, ink1))
                    .on_press(Message::CloseModelPicker),
            ]
            .align_y(Alignment::Center),
        )
        .padding(Padding {
            top: 2.0,
            right: 4.0,
            bottom: 4.0,
            left: 8.0,
        }),
    ]
    .spacing(3);

    let mut list_col = column![].spacing(2);

    // Observer-specific "Follow Main Session Model" top option
    if target == ModelPickerTarget::Observer {
        let main = app.composer_generation(PermissionTarget::Main);
        let main_m = if main.model.is_empty() { "未配置" } else { &main.model };
        let mut r = row![
            text("跟随主会话模型")
                .size(12.5)
                .font(if obs_follow_main { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if obs_follow_main { ink1 } else { ink2 }),
            text(truncate_single_line(main_m, 14))
                .size(11.0)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            space::horizontal(),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if obs_follow_main {
            r = r.push(ui_icon(UiIcon::Check, 13.0, brand));
        }
        list_col = list_col.push(
            button(r)
                .width(Length::Fill)
                .padding([7, 10])
                .style(flat_button(
                    if obs_follow_main { p.brand_soft } else { Color::TRANSPARENT },
                    p.bg_tint_hover,
                    ink1,
                    10.0.into(),
                ))
                .on_press(Message::CommitModelSelection {
                    target: ModelPickerTarget::Observer,
                    provider: String::new(),
                    model: String::new(),
                    effort: String::new(),
                }),
        );
    }

    let mut focused_opt: Option<&crate::kernel::ModelOption> = None;

    if let Some(summary) = &app.settings_summary {
        let mut provider_order: Vec<&str> = Vec::new();
        for m in &summary.models {
            if !provider_order.contains(&m.provider_name.as_str()) {
                provider_order.push(m.provider_name.as_str());
            }
        }
        let multi_provider = provider_order.len() > 1;
        for prov in provider_order {
            let group_has_bundled = summary
                .models
                .iter()
                .any(|m| m.provider_name == prov && m.provider_id.starts_with("builtin-"));
            if multi_provider || group_has_bundled {
                list_col = list_col.push(
                    container(
                        text(prov)
                            .size(10.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding(Padding {
                        top: 6.0,
                        right: 8.0,
                        bottom: 2.0,
                        left: 10.0,
                    }),
                );
            }
            for m in summary.models.iter().filter(|m| m.provider_name == prov) {
                let is_cur = !obs_follow_main
                    && m.provider_id == active_prov
                    && m.model_id == active_model;
                let is_focused = app
                    .model_picker
                    .focused_model
                    .as_ref()
                    .is_some_and(|(fp, fm)| fp == &m.provider_id && fm == &m.model_id);
                if is_focused {
                    focused_opt = Some(m);
                }
                let model_efforts = crate::kernel::available_efforts(&m.reasoning_efforts);
                let has_efforts = !model_efforts.is_empty();

                // Show active effort on active model, or model's own default effort on other reasoning models
                let row_effort_tag = if is_cur {
                    if active_effort.is_empty() {
                        String::new()
                    } else {
                        crate::kernel::effort_word_zh(&active_effort).to_string()
                    }
                } else if has_efforts {
                    let def = crate::kernel::resolve_effort(
                        None,
                        &m.reasoning_efforts,
                        m.default_effort.as_deref(),
                    );
                    if def.is_empty() {
                        String::new()
                    } else {
                        crate::kernel::effort_word_zh(&def).to_string()
                    }
                } else {
                    String::new()
                };

                let mut r = row![
                    text(truncate_single_line(&m.model_id, 22))
                        .size(12.5)
                        .font(if is_cur || is_focused {
                            semibold_font()
                        } else {
                            ui_font()
                        })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(if is_cur || is_focused { ink1 } else { ink2 }),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                if !row_effort_tag.is_empty() {
                    r = r.push(
                        text(row_effort_tag)
                            .size(11.0)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(if is_cur { brand_deep } else { ink3 }),
                    );
                }
                if m.fast_mode {
                    r = r.push(
                        text("⚡")
                            .size(10.5)
                            .shaping(text::Shaping::Advanced)
                            .color(rgba(p.ochre)),
                    );
                }
                r = r.push(space::horizontal());
                if is_cur {
                    r = r.push(ui_icon(UiIcon::Check, 13.0, brand));
                }
                if has_efforts {
                    r = r.push(
                        text("›")
                            .size(15.0)
                            .font(semibold_font())
                            .color(if is_focused { brand_deep } else { ink3 }),
                    );
                }

                let row_msg = if has_efforts {
                    Message::FocusModelInPicker(m.provider_id.clone(), m.model_id.clone())
                } else {
                    Message::CommitModelSelection {
                        target,
                        provider: m.provider_id.clone(),
                        model: m.model_id.clone(),
                        effort: String::new(),
                    }
                };

                list_col = list_col.push(
                    button(r)
                        .width(Length::Fill)
                        .padding([7, 10])
                        .style(flat_button(
                            if is_focused {
                                p.brand_soft
                            } else if is_cur {
                                p.bg_tint_solid
                            } else {
                                Color::TRANSPARENT
                            },
                            p.bg_tint_hover,
                            ink1,
                            10.0.into(),
                        ))
                        .on_press(row_msg),
                );
            }
        }
    }

    left_col = left_col.push(
        container(paper_scroll(list_col, p))
            .max_height(310.0)
            .width(Length::Fill),
    );

    // Subtle hairline divider
    left_col = left_col.push(
        container(space())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| flat_surface(hairline, 0.0.into())),
    );

    // Fast mode toggle (when active/focused model supports `fast_mode`)
    let fast_supported = focused_opt
        .or_else(|| {
            app.settings_summary
                .as_ref()
                .and_then(|s| s.find_model(&active_prov, &active_model))
        })
        .is_some_and(|m| m.fast_mode);
    if fast_supported {
        let knob = container(space())
            .width(Length::Fixed(12.0))
            .height(Length::Fixed(12.0))
            .style(move |_| flat_surface(Color::WHITE, 999.0.into()));
        let track = container(knob)
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(16.0))
            .padding(2)
            .align_x(if active_fast {
                Alignment::End
            } else {
                Alignment::Start
            })
            .align_y(Alignment::Center)
            .style(move |_| {
                flat_surface(
                    if active_fast { brand } else { p.bg_tint_hover },
                    999.0.into(),
                )
            });
        left_col = left_col.push(
            button(
                row![
                    text("⚡ 请求加速")
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    track,
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 10.0.into()))
            .on_press(Message::ToggleFastMode(target)),
        );
    }

    // Footer link to Model Provider Settings
    left_col = left_col.push(
        button(
            row![
                text("配置模型提供商…")
                    .size(12.0)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                space::horizontal(),
                text("›").size(15.0).font(semibold_font()).color(ink3),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 10])
        .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 10.0.into()))
        .on_press(Message::OpenSettingsTab(SettingsTab::Models)),
    );

    let main_card = container(left_col)
        .width(Length::Fixed(286.0))
        .padding(Padding::from([10, 8]))
        .style(floating_card_style);

    // Attached Right Sub-Card: Exact Thinking Levels for the Focused Model
    let mut popover_pair = row![main_card].spacing(8).align_y(match target {
        ModelPickerTarget::Observer => Alignment::Start,
        _ => Alignment::End,
    });

    if let Some(m) = focused_opt {
        let efforts = crate::kernel::available_efforts(&m.reasoning_efforts);
        if !efforts.is_empty() {
            let is_same_as_active =
                !obs_follow_main && m.provider_id == active_prov && m.model_id == active_model;
            let resolved_for_focused = crate::kernel::resolve_effort(
                if is_same_as_active {
                    Some(active_effort.as_str())
                } else {
                    None
                },
                &m.reasoning_efforts,
                m.default_effort.as_deref(),
            );

            let mut eff_col = column![
                container(
                    column![
                        text(truncate_single_line(&m.model_id, 20))
                            .size(12.0)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                        text(format!("思考等级（{} 档可选）", efforts.len()))
                            .size(10.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    ]
                    .spacing(1),
                )
                .padding(Padding {
                    top: 2.0,
                    right: 6.0,
                    bottom: 6.0,
                    left: 8.0,
                }),
            ]
            .spacing(3);

            for lvl in efforts {
                let is_picked = is_same_as_active && active_effort == lvl;
                let is_default = m.default_effort.as_deref() == Some(lvl.as_str())
                    || (m.default_effort.is_none() && resolved_for_focused == lvl);
                let mut r = row![
                    text(crate::kernel::effort_word_zh(&lvl).to_string())
                        .size(12.5)
                        .font(if is_picked { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(if is_picked { ink1 } else { ink2 }),
                    text(crate::kernel::effort_short_label(&lvl).to_string())
                        .size(11.0)
                        .font(mono_font())
                        .wrapping(text::Wrapping::None)
                        .color(ink3),
                    space::horizontal(),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                if is_picked {
                    r = r.push(ui_icon(UiIcon::Check, 13.0, brand));
                } else if is_default {
                    r = r.push(
                        text("默认")
                            .size(10.0)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    );
                }

                eff_col = eff_col.push(
                    button(r)
                        .width(Length::Fill)
                        .padding([7, 10])
                        .style(flat_button(
                            if is_picked {
                                p.brand_soft
                            } else {
                                Color::TRANSPARENT
                            },
                            p.bg_tint_hover,
                            ink1,
                            10.0.into(),
                        ))
                        .on_press(Message::CommitModelSelection {
                            target,
                            provider: m.provider_id.clone(),
                            model: m.model_id.clone(),
                            effort: lvl,
                        }),
                );
            }

            let sub_card = container(eff_col)
                .width(Length::Fixed(204.0))
                .padding(Padding::from([10, 8]))
                .style(floating_card_style);
            popover_pair = popover_pair.push(sub_card);
        }
    }

    // Position the floating popover cleanly over the triggering composer/panel without shifting layout
    let positioned: Element<'a, Message> = match target {
        ModelPickerTarget::Main => {
            let columns = app.workspace_columns();
            let (left_offset, right_offset) = if app.editor_overview {
                (app.window_width - columns.right + 12.0, 12.0)
            } else {
                let left_splitter = if app.sidebar_collapsed { 0.0 } else { SPLITTER_WIDTH };
                let right_space = if columns.right > 0.0 { columns.right + SPLITTER_WIDTH + 8.0 } else { 24.0 };
                (DOCK_WIDTH + columns.left + left_splitter, right_space)
            };
            container(popover_pair)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .padding(Padding {
                    top: 20.0,
                    right: right_offset,
                    bottom: 84.0,
                    left: left_offset,
                })
                .into()
        }
        ModelPickerTarget::CodeChat => container(popover_pair)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::End)
            .padding(Padding {
                top: 20.0,
                right: 18.0,
                bottom: 86.0,
                left: 20.0,
            })
            .into(),
        ModelPickerTarget::Observer => container(popover_pair)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: 152.0,
                right: 18.0,
                bottom: 20.0,
                left: 20.0,
            })
            .into(),
    };

    // Click-outside transparent backdrop
    let backdrop = button(space().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(0)
        .style(|_, _| button::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            ..button::Style::default()
        })
        .on_press(Message::CloseModelPicker);

    Some(
        stack![backdrop, positioned]
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    )
}

/// Exact React `RiskConfirmation` dialog when switching permission mode to `full_access`.
pub fn view_risk_confirm_overlay<'a>(
    app: &'a AppRuntime,
    p: Palette,
) -> Option<Element<'a, Message>> {
    if app.risk_confirm_target.is_none() {
        return None;
    }
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let coral = rgba(p.coral);
    let brand = rgba(p.brand);

    let ack = app.risk_acknowledged;
    let check_box = button(
        row![
            container(if ack {
                ui_icon(UiIcon::Check, 12.0, Color::WHITE)
            } else {
                space().into()
            })
            .width(Length::Fixed(18.0))
            .height(Length::Fixed(18.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| {
                flat_surface(
                    if ack { brand } else { p.bg_tint_hover },
                    6.0.into(),
                )
            }),
            text("我了解，之后不用再问")
                .size(12.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        ]
        .spacing(9)
        .align_y(Alignment::Center),
    )
    .padding([6, 2])
    .style(ghost_button(ink1, ink1))
    .on_press(Message::ToggleRiskAcknowledge);

    let confirm_btn: Element<'a, Message> = if ack {
        button(
            text("切换")
                .size(12.5)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(Color::WHITE),
        )
        .padding([8, 18])
        .style(flat_button(coral, ink1, Color::WHITE, leaf_dual_radius()))
        .on_press(Message::ConfirmFullAccess)
        .into()
    } else {
        container(
            text("切换")
                .size(12.5)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        )
        .padding([8, 18])
        .style(move |_| flat_surface(p.bg_tint_hover, leaf_dual_radius()))
        .into()
    };

    let card = container(
        column![
            row![
                container(ui_icon(UiIcon::Bolt, 16.0, coral))
                    .width(Length::Fixed(32.0))
                    .height(Length::Fixed(32.0))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .style(move |_| flat_surface(p.coral_soft, leaf_stamp_radius())),
                text("切换到完全权限？")
                    .size(16.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                button(ui_icon(UiIcon::Close, 15.0, ink3))
                    .padding(4)
                    .style(ghost_button(ink3, ink1))
                    .on_press(Message::CancelRiskConfirm),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            text("之后 agent 会直接运行命令、打开浏览器，不再逐条询问。命令以你的系统账户运行；敏感凭据与宿主保护规则仍然生效。只需要确认这一次。")
                .size(13.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            check_box,
            row![
                space::horizontal(),
                button(
                    text("取消")
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([8, 16])
                .style(flat_button(
                    p.bg_tint_solid,
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::CancelRiskConfirm),
                confirm_btn,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(14),
    )
    .width(Length::Fixed(430.0))
    .padding(Padding::from([20, 24]))
    .style(move |_| flat_surface(p.bg_paper, 22.0.into()));

    let scrim = Color::from_rgba8(14, 24, 21, 0.36);
    Some(
        mouse_area(
            container(card)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| flat_surface(scrim, 0.0.into())),
        )
        .on_press(Message::CancelRiskConfirm)
        .into(),
    )
}


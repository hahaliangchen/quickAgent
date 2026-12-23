//! Interactive `FlowView` canvas in Pure Paper Flat style:
//! - Automatic task-plan & sub-agent branching (parallel branch grid with fan-out/converge connectors)
//! - Specialized `★ 最终回复` hero node distinct from muted intermediate `阶段进展`
//! - Full Markdown right drawer synced 1:1 with the main Chat renderer (clickable file links, code blocks, copy)

use crate::icons::{UiIcon, ui_icon};
use crate::markdown_view::{MarkdownMedia, render_markdown, render_reasoning};
use crate::state::*;
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::chat::view_user_text;
use crate::views::{bold_font, mono_font, panel_resizer, semibold_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Vector};

use super::flow_edges::{
    FlowEdgeSpec, RowOutgoingEdge, branch_col_center_ratio, edge_style_for_status,
    view_bezier_band, view_branch_row_with_edges, view_linear_connector, with_card_ports,
};
use super::flow_model::{FlowBranchLane, FlowCardNode, build_flow_turns, plain_snippet};

fn status_dot_color(status: &str, p: Palette) -> Color {
    match status {
        "running" => rgba(p.ochre),
        "failed" => rgba(p.coral),
        "interrupted" => rgba(p.ochre),
        "pending" => rgba(p.ink_4),
        _ => rgba(p.brand),
    }
}

fn status_zh(status: &str) -> &'static str {
    match status {
        "running" => "进行中",
        "failed" => "失败",
        "interrupted" => "已中断",
        "pending" => "待开始",
        _ => "已完成",
    }
}

fn is_branch_selected(branch: &FlowBranchLane, selected_id: Option<&str>) -> bool {
    let Some(sel) = selected_id else {
        return false;
    };
    branch.node.id == sel || branch.children.iter().any(|c| c.id == sel)
}

fn view_edge_legend<'a>(has_subagent: bool, p: Palette) -> Element<'a, Message> {
    let ink3 = rgba(p.ink_3);
    let item = |color: Color, dashed: bool, label: &'static str| -> Element<'a, Message> {
        let swatch: Element<'a, Message> = if dashed {
            text("┄")
                .size(13.0)
                .font(bold_font())
                .color(color)
                .into()
        } else {
            leaf_dot(6.5, color)
        };
        row![
            swatch,
            text(label)
                .size(10.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    };

    let mut legend = row![
        item(rgba(p.brand), false, "已完成"),
        item(rgba(p.ochre), true, "进行中"),
        item(rgba(p.ink_4), true, "待开始"),
        item(rgba(p.coral), true, "异常/中断"),
    ]
    .spacing(14)
    .align_y(Alignment::Center);

    if has_subagent {
        let sub_c = if p.bg_paper.r < 0.5 {
            Color::from_rgb8(0x6B, 0xA3, 0xFF)
        } else {
            Color::from_rgb8(0x3B, 0x82, 0xF6)
        };
        legend = legend.push(item(sub_c, false, "子代理分支"));
    }

    container(legend)
        .padding([5, 12])
        .style(move |_| flat_surface(p.bg_paper, 999.0.into()))
        .into()
}

fn flow_elevation_shadow(p: Palette) -> Shadow {
    if p.bg_paper.r < 0.5 {
        Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.36),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 12.0,
        }
    } else {
        Shadow {
            color: Color::from_rgba8(p.ink_1[0], p.ink_1[1], p.ink_1[2], 0.085),
            offset: Vector::new(0.0, 1.5),
            blur_radius: 10.0,
        }
    }
}

fn flow_elevated_bg(p: Palette) -> Color {
    if p.bg_paper.r < 0.5 {
        Color { a: 1.0, ..p.bg_code }
    } else {
        Color::WHITE
    }
}

fn flow_card_style(
    bg: Color,
    border_color: Color,
    border_width: f32,
    radius: iced::border::Radius,
    weather_active: bool,
    p: Palette,
) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: border_width,
            radius,
        },
        shadow: if weather_active {
            flow_elevation_shadow(p)
        } else {
            Shadow::default()
        },
        ..container::Style::default()
    }
}

fn view_standard_node<'a>(
    node: &FlowCardNode,
    is_sel: bool,
    weather_active: bool,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let dot_c = status_dot_color(node.status, p);

    let is_progress = node.kind == "progress";
    let base_bg = if is_sel {
        p.brand_soft
    } else if weather_active {
        flow_elevated_bg(p)
    } else if node.kind == "request" {
        p.bg_user
    } else if node.kind == "plan_hub" {
        p.brand_mist
    } else {
        p.bg_tint_solid
    };
    let hover_bg = if is_sel {
        p.brand_soft
    } else if weather_active {
        p.brand_mist
    } else {
        p.bg_tint_hover
    };
    let border_c = if is_sel && weather_active {
        brand
    } else {
        Color::TRANSPARENT
    };
    let border_w = if is_sel && weather_active { 1.5 } else { 0.0 };
    let shadow = if weather_active {
        flow_elevation_shadow(p)
    } else {
        Shadow::default()
    };
    let eyebrow_c = match node.kind {
        "request" | "plan_hub" => brand_deep,
        "error" => rgba(p.coral),
        _ => ink3,
    };

    let mut header = row![
        leaf_dot(6.5, dot_c),
        text(node.kind_label)
            .size(10.5)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(eyebrow_c),
        space::horizontal(),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if node.kind == "plan_hub" {
        header = header.push(
            container(
                text(node.summary.clone())
                    .size(10.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([2, 8])
            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
        );
    } else if !node.tools.is_empty() {
        header = header.push(
            container(
                text(format!("{} 次工具", node.tools.len()))
                    .size(10.0)
                    .font(mono_font())
                    .color(brand_deep),
            )
            .padding([2, 7])
            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
        );
    }

    let mut inner = column![
        header,
        text(node.title.clone())
            .size(if is_progress { 12.5 } else { 13.5 })
            .font(if is_progress { semibold_font() } else { semibold_font() })
            .shaping(text::Shaping::Advanced)
            .color(if is_progress { ink2 } else { ink1 }),
    ]
    .spacing(5)
    .width(Length::Fill);

    if node.kind != "plan_hub"
        && !node.summary.is_empty()
        && node.summary != node.title
        && !node.summary.starts_with(node.title.trim_end_matches('…'))
    {
        inner = inner.push(
            text(node.summary.clone())
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }

    button(inner)
        .width(Length::Fill)
        .padding(Padding::from(if is_progress { [10, 14] } else { [12, 16] }))
        .style(move |_theme, status| {
            let fill = match status {
                button::Status::Hovered | button::Status::Pressed => hover_bg,
                _ => base_bg,
            };
            button::Style {
                background: Some(Background::Color(fill)),
                text_color: ink1,
                border: Border {
                    color: border_c,
                    width: border_w,
                    radius: 15.0.into(),
                },
                shadow,
                ..button::Style::default()
            }
        })
        .on_press(Message::SelectFlowFrame(Some(node.id.clone())))
        .into()
}

fn view_branch_card<'a>(
    branch: &FlowBranchLane,
    selected_id: Option<&str>,
    weather_active: bool,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let dot_c = status_dot_color(branch.node.status, p);
    let is_branch_sel = selected_id == Some(branch.node.id.as_str());
    let is_subagent = branch.node.kind == "subagent";

    let badge_text = if is_subagent {
        "子代理".to_owned()
    } else {
        format!("分支 {}", branch.index)
    };
    let status_pill_bg = match branch.node.status {
        "done" => p.brand_soft,
        "running" => p.ochre_soft,
        "failed" | "interrupted" => p.coral_soft,
        _ => p.bg_tint_solid,
    };
    let status_pill_fg = match branch.node.status {
        "done" => brand_deep,
        "failed" | "interrupted" => rgba(p.coral),
        "running" => ink1,
        _ => ink3,
    };

    let header_btn = button(
        column![
            row![
                leaf_dot(6.5, dot_c),
                container(
                    text(badge_text)
                        .size(10.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(if is_subagent { brand_deep } else { ink2 }),
                )
                .padding([1, 6])
                .style(move |_| flat_surface(
                    if is_subagent { p.brand_soft } else { p.bg_tint_solid },
                    999.0.into(),
                )),
                space::horizontal(),
                container(
                    text(status_zh(branch.node.status))
                        .size(10.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(status_pill_fg),
                )
                .padding([1, 7])
                .style(move |_| flat_surface(status_pill_bg, 999.0.into())),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(branch.node.title.clone())
                .size(13.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            if !branch.node.summary.is_empty() {
                Element::from(
                    text(branch.node.summary.clone())
                        .size(11.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
            } else {
                space().height(Length::Fixed(0.0)).into()
            },
        ]
        .spacing(5)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([10, 12]))
    .style(flat_button(
        if is_branch_sel { p.brand_soft } else { Color::TRANSPARENT },
        p.bg_tint_hover,
        ink1,
        12.0.into(),
    ))
    .on_press(Message::SelectFlowFrame(Some(branch.node.id.clone())));

    let mut card_col = column![header_btn].spacing(6).width(Length::Fill);

    if !branch.node.substeps.is_empty() {
        let mut sub_col = column![].spacing(3).padding(Padding::from([0, 10]));
        for (stitle, sst) in branch.node.substeps.iter().take(4) {
            sub_col = sub_col.push(
                row![
                    leaf_dot(4.5, status_dot_color(sst, p)),
                    text(plain_snippet(stitle, 34))
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        card_col = card_col.push(sub_col);
    }

    if !branch.children.is_empty() {
        let mut steps_col = column![].spacing(4).padding(Padding::from([0, 8]));
        let visible_limit = 5usize;
        for child in branch.children.iter().take(visible_limit) {
            let child_sel = selected_id == Some(child.id.as_str());
            let c_dot = status_dot_color(child.status, p);
            let mut crow = row![
                leaf_dot(5.0, c_dot),
                text(plain_snippet(&child.title, 28))
                    .size(11.0)
                    .font(if child.kind == "progress" {
                        semibold_font()
                    } else {
                        semibold_font()
                    })
                    .shaping(text::Shaping::Advanced)
                    .color(if child.kind == "progress" { ink3 } else { ink1 }),
                space::horizontal(),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if !child.tools.is_empty() {
                crow = crow.push(
                    text(format!("{}工具", child.tools.len()))
                        .size(9.5)
                        .font(mono_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                );
            }
            steps_col = steps_col.push(
                button(crow)
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(flat_button(
                        if child_sel { p.brand_soft } else { p.bg_tint_solid },
                        p.bg_tint_hover,
                        ink1,
                        8.0.into(),
                    ))
                    .on_press(Message::SelectFlowFrame(Some(child.id.clone()))),
            );
        }
        if branch.children.len() > visible_limit {
            let extra = branch.children.len() - visible_limit;
            steps_col = steps_col.push(
                button(
                    text(format!("+ 另有 {extra} 步（点击查看全部分支详情）"))
                        .size(10.0)
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                )
                .width(Length::Fill)
                .padding([3, 8])
                .style(ghost_button(brand_deep, ink1))
                .on_press(Message::SelectFlowFrame(Some(branch.node.id.clone()))),
            );
        }
        card_col = card_col.push(steps_col);
    }

    let tool_count = branch.node.tools.len();
    let step_count = branch.children.len();
    if tool_count > 0 || step_count > 0 {
        card_col = card_col.push(
            container(
                row![
                    text(format!("{step_count} 步 · {tool_count} 次工具"))
                        .size(10.0)
                        .font(mono_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                    space::horizontal(),
                ]
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([0, 12])),
        );
    }

    let bg = if weather_active {
        flow_elevated_bg(p)
    } else {
        p.bg_paper
    };
    let (border_c, border_w) = if is_branch_sel {
        (brand, 1.6)
    } else if branch.node.status == "running" {
        (rgba(p.ochre), 1.4)
    } else if weather_active {
        (Color::TRANSPARENT, 0.0)
    } else {
        (p.bg_tint_hover, 1.0)
    };

    container(card_col)
        .width(Length::Fill)
        .padding(Padding {
            top: 4.0,
            right: 4.0,
            bottom: 10.0,
            left: 4.0,
        })
        .style(move |_| flow_card_style(bg, border_c, border_w, 16.0.into(), weather_active, p))
        .into()
}

fn view_final_reply_hero<'a>(
    node: &FlowCardNode,
    turn_summary: String,
    is_sel: bool,
    weather_active: bool,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    let bg = if is_sel {
        p.brand_soft
    } else if weather_active {
        flow_elevated_bg(p)
    } else {
        p.brand_mist
    };
    let (border_c, border_w) = if is_sel {
        (brand_deep, if weather_active { 1.6 } else { 2.0 })
    } else if weather_active {
        (Color::TRANSPARENT, 0.0)
    } else {
        (brand, 1.5)
    };
    let action_pill_bg = if weather_active && !is_sel {
        p.bg_tint_solid
    } else {
        p.bg_paper
    };

    let header = row![
        container(
            row![
                leaf_dot(6.0, Color::WHITE),
                text("最终回复")
                    .size(11.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(Color::WHITE),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([3, 10])
        .style(move |_| flat_surface(brand, 999.0.into())),
        text(turn_summary)
            .size(11.0)
            .font(mono_font())
            .shaping(text::Shaping::Advanced)
            .color(brand_deep),
        space::horizontal(),
        button(
            text("复制")
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        )
        .padding([3, 9])
        .style(flat_button(action_pill_bg, p.bg_tint_hover, ink1, 999.0.into()))
        .on_press(Message::CopyToClipboard(
            node.full_detail.clone(),
            "已复制最终回复".into(),
        )),
        button(
            text("对话视图")
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        )
        .padding([3, 9])
        .style(flat_button(action_pill_bg, p.bg_tint_hover, ink1, 999.0.into()))
        .on_press(Message::SelectChatSubView(ChatSubView::Transcript)),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    let body_btn = button(
        column![
            text(node.title.clone())
                .size(14.5)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            if !node.summary.is_empty()
                && node.summary != node.title
                && !node.summary.starts_with(node.title.trim_end_matches('…'))
            {
                Element::from(
                    text(node.summary.clone())
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
            } else {
                space().height(Length::Fixed(0.0)).into()
            },
            row![
                text(if is_sel {
                    "右侧抽屉已同步展示完整 Markdown 回复"
                } else {
                    "点击在右侧查看与对话同步的完整 Markdown 回复 →"
                })
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
                space::horizontal(),
                if !node.reasoning.trim().is_empty() {
                    Element::from(
                        text("含思考过程")
                            .size(10.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                } else {
                    space().into()
                },
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(7)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([4, 2]))
    .style(ghost_button(ink1, ink1))
    .on_press(Message::SelectFlowFrame(Some(node.id.clone())));

    container(column![header, body_btn].spacing(9).width(Length::Fill))
        .width(Length::Fill)
        .padding(Padding::from([14, 18]))
        .style(move |_| flow_card_style(bg, border_c, border_w, 18.0.into(), weather_active, p))
        .into()
}

pub fn view_flow_canvas<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let weather_active = crate::views::weather::ambience::is_active(app);
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ink4 = rgba(p.ink_4);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let ochre = rgba(p.ochre);

    let turns = build_flow_turns(app);
    let shown = app
        .flow
        .selected_turn
        .and_then(|t| turns.iter().find(|g| g.turn == t))
        .or_else(|| turns.last());

    // Top bar matching React `FlowView.tsx`
    let mut top_bar = row![
        text("流程图")
            .size(14.5)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(task) = &app.active_task_id {
        top_bar = top_bar.push(crate::views::event_tree::launch(task,p));
    }
    if !turns.is_empty() {
        let mut picker = row![].spacing(4).align_y(Alignment::Center);
        for g in &turns {
            let active = shown.is_some_and(|s| s.turn == g.turn);
            let archive = app.flow.turn_statuses.iter().find(|item| item.turn == g.turn);
            let mut picker_label = row![text(format!("第 {} 轮", g.turn))]
                .spacing(5)
                .align_y(Alignment::Center);
            if let Some(archive) = archive {
                let status_color = match archive.status.as_str() {
                    "applied" | "completed" => brand,
                    "failed" | "interrupted" => coral,
                    "queued" | "summarizing" => ochre,
                    _ => ink4,
                };
                picker_label = picker_label.push(leaf_dot(5.0, status_color));
                let touched = archive.touched_nodes.len() + archive.touched_edges.len();
                if touched > 0 {
                    picker_label = picker_label.push(
                        text(touched.to_string())
                            .size(10.0)
                            .font(mono_font())
                            .color(status_color),
                    );
                }
            }
            picker = picker.push(
                button(picker_label)
                    .padding([4, 10])
                    .style(flat_button(
                        if active { brand } else { p.bg_tint_solid },
                        p.bg_tint_hover,
                        if active { p.brand_ink } else { ink2 },
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::SelectFlowTurn(Some(g.turn))),
            );
        }
        // Let the status and action controls take their natural width before sizing the picker.
        let scroll_style = paper_scrollbar_style(p);
        top_bar = top_bar.push(
            paper_scroll_x(picker, p)
                .id("flow-turn-picker")
                .width(Length::Fill)
                .anchor_right()
                .spacing(2)
                .style(move |theme, status| {
                    let mut style = scroll_style(theme, status);
                    if let scrollable::Status::Active {
                        is_horizontal_scrollbar_disabled: false,
                        ..
                    } = status
                    {
                        let [r, g, b, _] = p.ink_3;
                        style.horizontal_rail.scroller.background =
                            Background::Color(Color::from_rgba8(r, g, b, 0.28));
                    }
                    style
                }),
        );
    } else {
        top_bar = top_bar.push(space::horizontal());
    }

    if let Some(g) = shown {
        let state_lbl = status_zh(g.status);
        let sum = if !g.branches.is_empty() {
            format!(
                "{state_lbl} · {} 分支 · {} 步 · {} 次工具",
                g.branches.len(),
                g.steps_count,
                g.tools_count
            )
        } else if g.tools_count > 0 {
            format!("{state_lbl} · {} 步 · {} 次工具", g.steps_count, g.tools_count)
        } else {
            format!("{state_lbl} · {} 步", g.steps_count)
        };
        top_bar = top_bar.push(
            text(sum)
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
        if let Some(archivist) = app.flow.turn_statuses.iter().find(|item| item.turn == g.turn) {
            let status = match archivist.status.as_str() {
                "queued" | "summarizing" => "处理中",
                "completed" | "applied" => "已归档",
                "failed" => "归档失败",
                "interrupted" => "归档已中断",
                "skipped" => "无需归档",
                _ => "待归档",
            };
            top_bar = top_bar.push(
                text(format!("知识图谱：{status}"))
                    .size(11.0)
                    .shaping(text::Shaping::Advanced)
                    .color(if archivist.status == "failed" { coral } else { ink3 }),
            );
            if (!archivist.touched_nodes.is_empty() || !archivist.touched_edges.is_empty())
                && let Some(task_id) = app.flow.task_id.clone()
            {
                top_bar = top_bar.push(
                    button(text("查看图谱").size(11.0).font(semibold_font()))
                        .padding([4, 9])
                        .style(flat_button(
                            p.brand_soft,
                            p.bg_tint_hover,
                            brand_deep,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::OpenBlueprintTurn {
                            task_id,
                            turn: g.turn,
                        }),
                );
            }
        }
    }

    if let Some(g) = shown
        && let Some(final_node) = &g.final_reply
    {
        let is_viewing_final =
            app.flow.selected_frame_id.as_deref() == Some(final_node.id.as_str());
        top_bar = top_bar.push(
            button(
                text(if is_viewing_final {
                    "已展开最终回复"
                } else {
                    "查看最终回复"
                })
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(if is_viewing_final { p.brand_ink } else { brand_deep }),
            )
            .padding([4, 10])
            .style(flat_button(
                if is_viewing_final { brand } else { p.brand_soft },
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::SelectFlowFrame(Some(final_node.id.clone()))),
        );
    }

    if app.is_active_running() {
        top_bar = top_bar.push(
            container(
                row![
                    leaf_dot(6.0, brand),
                    text("运行中")
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 9])
            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
        );
    }

    let Some(turn_group) = shown else {
        return container(
            column![
                top_bar,
                container(
                    column![
                        ui_icon(UiIcon::Doc, 26.0, ink3),
                        text("当前会话暂无可展示的执行流程")
                            .size(13.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    ]
                    .spacing(10)
                    .align_x(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            ]
            .spacing(12)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([10, 22]))
        .into();
    };

    let selected_id = app.flow.selected_frame_id.as_deref();
    let has_drawer = selected_id
        .and_then(|id| turn_group.find_node(id))
        .is_some();

    // Responsive flow widths: linear trunk stays readable (560px), branch grid stays balanced.
    // For 4 branches, prefer a symmetrical 2x2 grid (or 4-col on ultra-wide) instead of 3+1.
    let trunk_w = 560.0_f32;
    let branch_count = turn_group.branches.len();
    let branch_cols = if branch_count == 4 {
        if !has_drawer && app.window_width >= 1560.0 {
            4usize
        } else {
            2usize
        }
    } else if branch_count >= 3 && !has_drawer && app.window_width >= 1260.0 {
        3usize
    } else if branch_count >= 2 {
        2usize
    } else {
        1usize
    };
    let branch_gap = 14.0_f32;
    let grid_w = if branch_cols >= 4 {
        1040.0_f32
    } else if branch_cols == 3 {
        860.0_f32
    } else if branch_cols == 2 {
        700.0_f32
    } else {
        trunk_w
    };

    let mut flow_col = column![]
        .spacing(0)
        .align_x(Alignment::Center)
        .width(Length::Fixed(grid_w))
        .padding(Padding::from([18, 0]));

    let mut has_prev = false;
    let mut prev_status: &str = "done";

    let has_after_req = !turn_group.pre_nodes.is_empty()
        || turn_group.plan_hub.is_some()
        || !turn_group.post_nodes.is_empty()
        || turn_group.final_reply.is_some()
        || turn_group.end_node.is_some();
    let next_after_req_status = turn_group
        .pre_nodes
        .first()
        .map(|n| n.status)
        .or_else(|| turn_group.plan_hub.as_ref().map(|h| h.status))
        .or_else(|| turn_group.post_nodes.first().map(|n| n.status))
        .or_else(|| turn_group.final_reply.as_ref().map(|f| f.status))
        .or_else(|| turn_group.end_node.as_ref().map(|e| e.status))
        .unwrap_or("done");

    // 1. User Request node
    if let Some(req) = &turn_group.request {
        let is_sel = selected_id == Some(req.id.as_str());
        let bot = has_after_req.then(|| (edge_style_for_status(next_after_req_status, "step", p).0, is_sel));
        flow_col = flow_col.push(
            container(with_card_ports(view_standard_node(req, is_sel, weather_active, p), None, bot, p))
                .width(Length::Fixed(trunk_w)),
        );
        has_prev = true;
        prev_status = req.status;
    }

    // 2. Pre-plan / linear nodes
    let pre_len = turn_group.pre_nodes.len();
    let has_after_pre = turn_group.plan_hub.is_some()
        || !turn_group.post_nodes.is_empty()
        || turn_group.final_reply.is_some()
        || turn_group.end_node.is_some();
    for (idx, node) in turn_group.pre_nodes.iter().enumerate() {
        let is_sel = selected_id == Some(node.id.as_str());
        let top = has_prev.then(|| (edge_style_for_status(node.status, node.kind, p).0, is_sel));
        if has_prev {
            flow_col = flow_col.push(view_linear_connector(node.status, is_sel, trunk_w, 28.0, p));
        }
        let next_st = if idx + 1 < pre_len {
            Some(turn_group.pre_nodes[idx + 1].status)
        } else if has_after_pre {
            turn_group
                .plan_hub
                .as_ref()
                .map(|h| h.status)
                .or_else(|| turn_group.post_nodes.first().map(|n| n.status))
                .or_else(|| turn_group.final_reply.as_ref().map(|f| f.status))
                .or_else(|| turn_group.end_node.as_ref().map(|e| e.status))
        } else {
            None
        };
        let bot = next_st.map(|st| (edge_style_for_status(st, "step", p).0, is_sel));
        flow_col = flow_col.push(
            container(with_card_ports(view_standard_node(node, is_sel, weather_active, p), top, bot, p))
                .width(Length::Fixed(trunk_w)),
        );
        has_prev = true;
        prev_status = node.status;
    }

    // 3. Task Plan Hub + Smooth 2x HiDPI Analytic-AA Cubic Bézier Branching
    if let Some(hub) = &turn_group.plan_hub {
        let hub_sel = selected_id == Some(hub.id.as_str());
        let top = has_prev.then(|| (edge_style_for_status(hub.status, hub.kind, p).0, hub_sel));
        if has_prev {
            flow_col = flow_col.push(view_linear_connector(hub.status, hub_sel, trunk_w, 28.0, p));
        }
        let rows: Vec<&[FlowBranchLane]> = turn_group.branches.chunks(branch_cols).collect();
        let hub_bot = rows.first().and_then(|first_row| {
            let emph = hub_sel || first_row.iter().any(|b| is_branch_selected(b, selected_id));
            let c = first_row
                .iter()
                .find(|b| is_branch_selected(b, selected_id))
                .or_else(|| first_row.first())
                .map(|b| edge_style_for_status(b.node.status, b.node.kind, p).0)?;
            Some((c, emph))
        });
        flow_col = flow_col.push(
            container(with_card_ports(view_standard_node(hub, hub_sel, weather_active, p), top, hub_bot, p))
                .width(Length::Fixed(trunk_w)),
        );

        let has_downstream = !turn_group.post_nodes.is_empty()
            || turn_group.final_reply.is_some()
            || turn_group.end_node.is_some();
        let final_sel = turn_group
            .final_reply
            .as_ref()
            .is_some_and(|f| selected_id == Some(f.id.as_str()));

        if let Some(first_row) = rows.first() {
            let fan_out_edges: Vec<FlowEdgeSpec> = first_row
                .iter()
                .enumerate()
                .map(|(ci, branch)| {
                    let (color, dashed) =
                        edge_style_for_status(branch.node.status, branch.node.kind, p);
                    let to_x = branch_col_center_ratio(
                        ci,
                        first_row.len(),
                        branch_cols,
                        grid_w,
                        branch_gap,
                    );
                    FlowEdgeSpec {
                        from_x: 0.5,
                        to_x,
                        color,
                        dashed,
                        emphasized: hub_sel || is_branch_selected(branch, selected_id),
                    }
                })
                .collect();
            flow_col = flow_col.push(view_bezier_band(
                fan_out_edges,
                grid_w,
                if first_row.len() >= 2 { 54.0 } else { 28.0 },
                p,
            ));
        }

        let row_count = rows.len();
        for (ri, chunk) in rows.iter().enumerate() {
            let is_last_row = ri + 1 == row_count;
            let render_ported_branch = |branch: &FlowBranchLane| -> Element<'a, Message> {
                let b_sel = is_branch_selected(branch, selected_id);
                let b_color = edge_style_for_status(branch.node.status, branch.node.kind, p).0;
                let top_p = Some((b_color, b_sel || (ri == 0 && hub_sel)));
                // Outgoing bottom port socket is welded directly onto each card's own actual bottom
                // border by `view_branch_row_with_edges`, so unequal card heights stay compact & natural.
                with_card_ports(view_branch_card(branch, selected_id, weather_active, p), top_p, None, p)
            };

            let (outgoing, gap_h) = if !is_last_row {
                let next_chunk = rows[ri + 1];
                let mut edges = Vec::new();
                if next_chunk.len() == 1 {
                    let target = &next_chunk[0];
                    let target_sel = is_branch_selected(target, selected_id);
                    for (pi, pbranch) in chunk.iter().enumerate() {
                        let (color, dashed) =
                            edge_style_for_status(target.node.status, target.node.kind, p);
                        edges.push(RowOutgoingEdge {
                            from_col: pi,
                            to_x: 0.5,
                            color,
                            dashed,
                            emphasized: target_sel || is_branch_selected(pbranch, selected_id),
                        });
                    }
                } else if chunk.len() == 3 && next_chunk.len() == 2 {
                    let pairs = [(0usize, 0usize), (1, 0), (1, 1), (2, 1)];
                    for (pi, ci) in pairs {
                        let pbranch = &chunk[pi];
                        let target = &next_chunk[ci];
                        let to_x = branch_col_center_ratio(ci, 2, branch_cols, grid_w, branch_gap);
                        let (color, dashed) =
                            edge_style_for_status(target.node.status, target.node.kind, p);
                        edges.push(RowOutgoingEdge {
                            from_col: pi,
                            to_x,
                            color,
                            dashed,
                            emphasized: is_branch_selected(pbranch, selected_id)
                                || is_branch_selected(target, selected_id),
                        });
                    }
                } else {
                    for (ci, target) in next_chunk.iter().enumerate() {
                        let src_idx = ci.min(chunk.len().saturating_sub(1));
                        let pbranch = &chunk[src_idx];
                        let to_x = branch_col_center_ratio(
                            ci,
                            next_chunk.len(),
                            branch_cols,
                            grid_w,
                            branch_gap,
                        );
                        let (color, dashed) =
                            edge_style_for_status(target.node.status, target.node.kind, p);
                        edges.push(RowOutgoingEdge {
                            from_col: src_idx,
                            to_x,
                            color,
                            dashed,
                            emphasized: is_branch_selected(target, selected_id)
                                || is_branch_selected(pbranch, selected_id),
                        });
                    }
                    for pi in next_chunk.len()..chunk.len() {
                        let pbranch = &chunk[pi];
                        let target_idx = next_chunk.len() - 1;
                        let target = &next_chunk[target_idx];
                        let to_x = branch_col_center_ratio(
                            target_idx,
                            next_chunk.len(),
                            branch_cols,
                            grid_w,
                            branch_gap,
                        );
                        let (color, dashed) =
                            edge_style_for_status(pbranch.node.status, pbranch.node.kind, p);
                        edges.push(RowOutgoingEdge {
                            from_col: pi,
                            to_x,
                            color,
                            dashed,
                            emphasized: is_branch_selected(pbranch, selected_id)
                                || is_branch_selected(target, selected_id),
                        });
                    }
                }
                (edges, 48.0_f32)
            } else if has_downstream {
                let edges: Vec<RowOutgoingEdge> = chunk
                    .iter()
                    .enumerate()
                    .map(|(ci, branch)| {
                        let (color, dashed) =
                            edge_style_for_status(branch.node.status, branch.node.kind, p);
                        RowOutgoingEdge {
                            from_col: ci,
                            to_x: 0.5,
                            color,
                            dashed,
                            emphasized: final_sel || is_branch_selected(branch, selected_id),
                        }
                    })
                    .collect();
                (edges, if chunk.len() >= 2 { 54.0 } else { 28.0 })
            } else {
                (Vec::new(), 0.0)
            };

            let row_cards: Vec<Element<'a, Message>> =
                chunk.iter().map(render_ported_branch).collect();
            flow_col = flow_col.push(view_branch_row_with_edges(
                row_cards,
                outgoing,
                gap_h,
                branch_cols,
                grid_w,
                branch_gap,
                p,
            ));
        }

        has_prev = !has_downstream;
        prev_status = hub.status;
    }

    // 4. Post-branch nodes (wrap-up steps / errors)
    let post_len = turn_group.post_nodes.len();
    let has_after_post = turn_group.final_reply.is_some() || turn_group.end_node.is_some();
    for (idx, node) in turn_group.post_nodes.iter().enumerate() {
        let is_sel = selected_id == Some(node.id.as_str());
        let top = Some((edge_style_for_status(node.status, node.kind, p).0, is_sel));
        if has_prev {
            flow_col = flow_col.push(view_linear_connector(node.status, is_sel, trunk_w, 28.0, p));
        }
        let next_st = if idx + 1 < post_len {
            Some(turn_group.post_nodes[idx + 1].status)
        } else if has_after_post {
            turn_group
                .final_reply
                .as_ref()
                .map(|f| f.status)
                .or_else(|| turn_group.end_node.as_ref().map(|e| e.status))
        } else {
            None
        };
        let bot = next_st.map(|st| (edge_style_for_status(st, "step", p).0, is_sel));
        flow_col = flow_col.push(
            container(with_card_ports(view_standard_node(node, is_sel, weather_active, p), top, bot, p))
                .width(Length::Fixed(trunk_w)),
        );
        has_prev = true;
        prev_status = node.status;
    }

    // 5. Specialized `★ 最终回复` Hero Node
    if let Some(final_node) = &turn_group.final_reply {
        let is_sel = selected_id == Some(final_node.id.as_str());
        let top_c = edge_style_for_status(final_node.status, "step", p).0;
        let top = if has_prev || turn_group.plan_hub.is_some() {
            Some((top_c, is_sel))
        } else {
            None
        };
        if has_prev {
            flow_col =
                flow_col.push(view_linear_connector(final_node.status, is_sel, trunk_w, 30.0, p));
        }
        let bot = turn_group
            .end_node
            .as_ref()
            .map(|end| (edge_style_for_status(end.status, "step", p).0, false));
        let turn_sum = format!(
            "{} · {} 步 · {} 次工具",
            status_zh(turn_group.status),
            turn_group.steps_count,
            turn_group.tools_count
        );
        flow_col = flow_col.push(
            container(with_card_ports(
                view_final_reply_hero(final_node, turn_sum, is_sel, weather_active, p),
                top,
                bot,
                p,
            ))
            .width(Length::Fixed(trunk_w)),
        );
        has_prev = true;
        prev_status = final_node.status;
    }

    // 6. Compact End Pill
    if let Some(end) = &turn_group.end_node {
        let end_top = (edge_style_for_status(end.status, "step", p).0, false);
        if has_prev {
            flow_col = flow_col.push(view_linear_connector(end.status, false, trunk_w, 26.0, p));
        }
        let _ = prev_status;
        let dot_c = status_dot_color(end.status, p);
        let (bg, fg) = match end.status {
            "failed" => (p.coral_soft, coral),
            "running" | "interrupted" => (p.ochre_soft, ink1),
            _ => (p.brand_soft, brand_deep),
        };
        flow_col = flow_col.push(with_card_ports(
            container(
                row![
                    leaf_dot(6.5, dot_c),
                    text(end.title.clone())
                        .size(12.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(fg),
                    text(format!("· {}", end.summary))
                        .size(11.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([6, 16])
            .style(move |_| flow_card_style(bg, Color::TRANSPARENT, 0.0, 999.0.into(), weather_active, p))
            .into(),
            Some(end_top),
            None,
            p,
        ));
    }

    // 7. Knowledge-graph archive summary card (if present)
    if let Some(archive) = app
        .flow
        .turn_statuses
        .iter()
        .find(|item| item.turn == turn_group.turn)
    {
        let (label, color) = match archive.status.as_str() {
            "queued" | "summarizing" => ("图谱归档处理中", ochre),
            "applied" | "completed" => ("图谱已归档", brand),
            "failed" => ("图谱归档失败", coral),
            "interrupted" => ("图谱归档已中断", coral),
            "skipped" => ("本轮无需更新图谱", ink3),
            _ => ("等待图谱归档", ink3),
        };
        let touched = archive.touched_nodes.len() + archive.touched_edges.len();
        let summary = plain_snippet(&archive.summary, 96);
        let mut result_row = row![
            leaf_dot(6.0, color),
            text(label).size(11.5).font(semibold_font()).color(color),
            text(format!(
                "{} 节点 · {} 关系",
                archive.touched_nodes.len(),
                archive.touched_edges.len()
            ))
            .size(10.5)
            .color(ink3),
            space::horizontal(),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        if archive.status == "applied" && touched > 0
            && let Some(task_id) = app
                .flow
                .task_id
                .clone()
                .or_else(|| app.active_task_id.clone())
        {
            result_row = result_row.push(
                button(text("查看图谱").size(10.5).font(semibold_font()))
                    .padding([4, 8])
                    .style(flat_button(
                        p.brand_soft,
                        p.bg_tint_hover,
                        brand_deep,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::OpenBlueprintTurn {
                        task_id,
                        turn: turn_group.turn,
                    }),
            );
        }
        let mut result_content = column![result_row].spacing(5).width(Length::Fill);
        if !summary.is_empty() {
            result_content = result_content.push(
                text(summary)
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            );
        }
        flow_col = flow_col
            .push(space().height(Length::Fixed(10.0)))
            .push(
                container(result_content)
                    .width(Length::Fixed(trunk_w))
                    .padding([9, 12])
                    .style(move |_| {
                        let bg = if weather_active {
                            flow_elevated_bg(p)
                        } else {
                            p.bg_tint_solid
                        };
                        flow_card_style(bg, Color::TRANSPARENT, 0.0, 12.0.into(), weather_active, p)
                    }),
            );
    }

    let stage_scroll = paper_scroll(
        container(flow_col)
            .width(Length::Fill)
            .align_x(Alignment::Center),
        p,
    )
    .width(Length::Fill)
    .height(Length::Fill);

    let stage_body: Element<'a, Message> = if !turn_group.branches.is_empty() {
        let has_subagent = turn_group.branches.iter().any(|b| b.node.kind == "subagent");
        column![
            stage_scroll,
            container(
                row![view_edge_legend(has_subagent, p), space::horizontal()]
                    .align_y(Alignment::Center),
            )
            .padding(Padding {
                top: 4.0,
                right: 12.0,
                bottom: 10.0,
                left: 12.0,
            }),
        ]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        stage_scroll.into()
    };

    let stage = container(stage_body)
        .width(Length::Fill)
        .height(Length::Fill);

    let selected_node = selected_id.and_then(|id| turn_group.find_node(id));

    let body_area: Element<'a, Message> = if let Some(sel) = selected_node {
        let workspace = app.active_workspace();
        let task_id = app.active_task_id.as_deref();
        let drawer_w = app.splits.flow_right_width.max(320.0);
        let drawer_md_w = (drawer_w - 56.0).max(200.0);

        let is_final = sel.kind == "final_reply";
        let kind_badge: Element<'a, Message> = if is_final {
            container(
                row![
                    leaf_dot(6.0, Color::WHITE),
                    text("最终回复")
                        .size(11.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(Color::WHITE),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 10])
            .style(move |_| flat_surface(brand, 999.0.into()))
            .into()
        } else {
            row![
                leaf_dot(6.0, status_dot_color(sel.status, p)),
                text(sel.kind_label)
                    .size(11.5)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        };

        let mut drawer_hdr = row![kind_badge, space::horizontal()]
            .spacing(6)
            .align_y(Alignment::Center);

        if !sel.full_detail.trim().is_empty() {
            drawer_hdr = drawer_hdr.push(
                button(
                    text("复制")
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([3, 9])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 999.0.into()))
                .on_press(Message::CopyToClipboard(
                    sel.full_detail.clone(),
                    format!("已复制{}", sel.kind_label),
                )),
            );
        }
        if matches!(sel.kind, "final_reply" | "progress" | "reply" | "request") {
            drawer_hdr = drawer_hdr.push(
                button(
                    text("对话")
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                )
                .padding([3, 9])
                .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 999.0.into()))
                .on_press(Message::SelectChatSubView(ChatSubView::Transcript)),
            );
        }
        drawer_hdr = drawer_hdr.push(
            button(ui_icon(UiIcon::Close, 14.0, ink3))
                .padding(3)
                .style(ghost_button(ink3, ink1))
                .on_press(Message::SelectFlowFrame(None)),
        );

        let mut dcol = column![drawer_hdr].spacing(10);

        if !matches!(sel.kind, "final_reply" | "progress" | "reply") {
            dcol = dcol.push(
                text(sel.title.clone())
                    .size(14.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            );
        }

        if matches!(sel.kind, "final_reply" | "progress" | "reply") {
            // 1:1 synced rich Markdown body (clickable file links, code highlighting, tables, headings)
            let mut md_col = column![].spacing(10).width(Length::Fill);
            if !sel.reasoning.trim().is_empty() {
                md_col = md_col.push(
                    container(
                        column![
                            text("思考过程")
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                            render_reasoning(
                                &sel.reasoning,
                                (drawer_md_w - 16.0).max(160.0),
                                p,
                                cache,
                                MarkdownMedia {
                                    workspace: &workspace,
                                    document: None,
                                    visual_cache: Some(&app.visual_cache_paths),
                                    task_id,
                                },
                            ),
                        ]
                        .spacing(5),
                    )
                    .padding(Padding::from([10, 12]))
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
                );
            }
            if !sel.full_detail.trim().is_empty() {
                md_col = md_col.push(render_markdown(
                    &sel.full_detail,
                    drawer_md_w,
                    p,
                    cache,
                    MarkdownMedia {
                        workspace: &workspace,
                        document: None,
                        visual_cache: Some(&app.visual_cache_paths),
                        task_id,
                    },
                    |code| Message::CopyToClipboard(code, "已复制代码块".into()),
                    Message::OpenLink,
                ));
            }
            dcol = dcol.push(paper_scroll(md_col, p).height(Length::Fill));
        } else if sel.kind == "request" {
            let req_body = view_user_text(&sel.full_detail, drawer_md_w, p, cache, &workspace);
            dcol = dcol.push(
                container(paper_scroll(req_body, p).height(Length::Fill))
                    .padding(12)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| flat_surface(p.bg_user, 12.0.into())),
            );
        } else if sel.kind == "branch" || sel.kind == "plan_hub" {
            let mut bcol = column![].spacing(8).width(Length::Fill);
            if !sel.full_detail.trim().is_empty() && sel.kind == "branch" {
                bcol = bcol.push(
                    container(
                        text(sel.full_detail.clone())
                            .size(12.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                );
            }
            if !sel.substeps.is_empty() {
                let mut scol = column![
                    text(if sel.kind == "plan_hub" {
                        "任务分支清单"
                    } else {
                        "子步骤"
                    })
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                ]
                .spacing(5);
                for (stitle, sst) in &sel.substeps {
                    scol = scol.push(
                        row![
                            leaf_dot(5.5, status_dot_color(sst, p)),
                            text(stitle.clone())
                                .size(12.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                            space::horizontal(),
                            text(status_zh(sst))
                                .size(10.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    );
                }
                bcol = bcol.push(
                    container(scol)
                        .padding([9, 11])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                );
            }
            if let Some(lane) = turn_group.branch_for_node(&sel.id)
                && !lane.children.is_empty()
            {
                bcol = bcol.push(
                    text(format!("分支内步骤（{}）", lane.children.len()))
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
                for child in &lane.children {
                    bcol = bcol.push(
                        button(
                            column![
                                row![
                                    leaf_dot(5.5, status_dot_color(child.status, p)),
                                    text(child.title.clone())
                                        .size(12.0)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink1),
                                    space::horizontal(),
                                    if !child.tools.is_empty() {
                                        Element::from(
                                            text(format!("{} 次工具", child.tools.len()))
                                                .size(10.0)
                                                .font(mono_font())
                                                .color(brand_deep),
                                        )
                                    } else {
                                        space().into()
                                    },
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center),
                                if !child.summary.is_empty() && child.summary != child.title {
                                    Element::from(
                                        text(child.summary.clone())
                                            .size(11.0)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink3),
                                    )
                                } else {
                                    space().height(Length::Fixed(0.0)).into()
                                },
                            ]
                            .spacing(3)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 10.0.into()))
                        .on_press(Message::SelectFlowFrame(Some(child.id.clone()))),
                    );
                }
            }
            dcol = dcol.push(paper_scroll(bcol, p).height(Length::Fill));
        } else if !sel.tools.is_empty() {
            let mut tcol = column![].spacing(6);
            for (title, summary, st) in &sel.tools {
                let st_c = status_dot_color(st, p);
                tcol = tcol.push(
                    container(
                        column![
                            row![
                                leaf_dot(6.0, st_c),
                                text(title.clone())
                                    .size(12.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink1),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                            if !summary.is_empty() {
                                Element::from(
                                    text(summary.clone())
                                        .size(11.0)
                                        .font(mono_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink3),
                                )
                            } else {
                                space().into()
                            },
                        ]
                        .spacing(3),
                    )
                    .padding(Padding::from([8, 10]))
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                );
            }
            dcol = dcol.push(paper_scroll(tcol, p).height(Length::Fill));
        } else if !sel.full_detail.is_empty() {
            let body = render_markdown(
                &sel.full_detail,
                drawer_md_w,
                p,
                cache,
                MarkdownMedia {
                    workspace: &workspace,
                    document: None,
                    visual_cache: Some(&app.visual_cache_paths),
                    task_id,
                },
                |code| Message::CopyToClipboard(code, "已复制代码块".into()),
                Message::OpenLink,
            );
            dcol = dcol.push(paper_scroll(body, p).height(Length::Fill));
        }

        let drawer = container(dcol)
            .width(Length::Fixed(drawer_w))
            .height(Length::Fill)
            .padding(14)
            .style(move |_| {
                let (bg, border_c, border_w) = if weather_active {
                    (flow_elevated_bg(p), Color::TRANSPARENT, 0.0)
                } else {
                    (p.bg_paper, p.bg_tint_hover, 1.0)
                };
                flow_card_style(bg, border_c, border_w, 18.0.into(), weather_active, p)
            });

        row![
            stage,
            panel_resizer(app, ResizeSide::FlowRight, p),
            drawer,
        ]
        .spacing(2)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        stage.into()
    };

    container(
        column![top_bar, body_area]
            .spacing(10)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding {
        top: 6.0,
        right: 18.0,
        bottom: 14.0,
        left: 18.0,
    })
    .into()
}

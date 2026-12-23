//! Built-in Engineering Workbenches in Pure-Paper Flat Poster Style:
//! 1. Blueprint Workbench (interactive Canvas + MiniMap + Inspector + Playbooks + Inbox)
//! 2. Git Workbench (Commit Graph Canvas + Working Tree Stage/Commit/Branch/Stash + Recursive Files)
//! 3. Daily Report Workbench (Monthly Calendar + History Load/Update + 3-Part Editor + Guide + Auth)

use crate::icons::{DockIcon, UiIcon, dock_icon, ui_icon};
use crate::kernel::workspace_basename;
use crate::state::*;
use crate::theme::*;
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::{
    bold_font, leaf_primary_btn, mono_font, panel_resizer, semibold_font, ui_font,
};
use crate::widgets::leaf_dot;
use iced::widget::canvas::Canvas;
use iced::widget::{
    button, column, container, row, space, text, text_editor, text_input,
};
use iced::{
    Alignment, Color, Element, Length, Padding,
};

use super::blueprint_drawer::*;
use super::blueprint_graph::*;
use super::daily_report::daily_editor_style;

pub fn view_blueprint<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let tab = app.blueprint.tab.unwrap_or(BlueprintTab::Canvas);
    let ws = app.active_workspace();
    let chat_graph_workspace = app.tasks.iter().find(|task| task.is_chat()).and_then(|task| task.workspace.clone());
    let graph_workspace = if !app.blueprint.workspace_root.trim().is_empty() {
        app.blueprint.workspace_root.clone()
    } else if matches!(app.sidebar_mode, SidebarMode::Chat) {
        chat_graph_workspace.clone().unwrap_or_else(|| ws.clone())
    } else { ws.clone() };
    let ws_name = if matches!(app.sidebar_mode, SidebarMode::Chat) && graph_workspace == chat_graph_workspace.clone().unwrap_or_default() {
        "个人知识图谱".to_string()
    } else if graph_workspace.trim().is_empty() {
        "未选择知识空间".to_string()
    } else {
        workspace_basename(&graph_workspace)
    };

    let playbooks_count = app
        .blueprint
        .summary
        .as_ref()
        .map(|s| s.playbooks.len())
        .unwrap_or(0);
    let inbox_count = app
        .blueprint
        .summary
        .as_ref()
        .map(|s| s.inbox.len())
        .unwrap_or(0);
    let pending_inbox_count = app
        .blueprint
        .summary
        .as_ref()
        .map(|s| s.inbox.iter().filter(|i| i.status == "pending").count())
        .unwrap_or(0);
    let graphs_count = app
        .blueprint
        .summary
        .as_ref()
        .map(|s| s.graphs.len())
        .unwrap_or(0);
    let kg_nodes_count = app
        .blueprint
        .kg
        .as_ref()
        .map(|k| k.kg.nodes.len())
        .unwrap_or(0);
    let modules_count = app
        .blueprint
        .kg
        .as_ref()
        .map(|k| k.modules.len())
        .unwrap_or(0);

    // 1. Left Blueprint Navigation Rail (aligned to React `blueprint/page.tsx` KG + JS Modules + Graphs + Playbooks + Inbox)
    let mut rail_col = column![].spacing(14);

    // Opened Projects section
    if !app.projects.is_empty() || chat_graph_workspace.is_some() {
        let mut pcol = column![
            row![
                typo::eyebrow("知识空间", p),
                space::horizontal(),
                container(
                    text(app.projects.len().to_string())
                        .size(11.0)
                        .font(mono_font())
                        .color(ink3),
                )
                .padding([1, 7])
                .style(move |_| flat_surface(p.bg_paper, 999.0.into())),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(4);

        if let Some(chat_root) = chat_graph_workspace.as_ref() {
            let active = *chat_root == graph_workspace;
            pcol = pcol.push(button(text("个人 / 聊天图谱").size(12.0).font(if active { semibold_font() } else { ui_font() }).color(if active { ink1 } else { ink2 }))
                .width(Length::Fill).padding([6, 9]).style(flat_button(if active { p.bg_paper } else { Color::TRANSPARENT }, p.bg_tint_hover, ink1, 8.0.into()))
                .on_press(Message::BlueprintSelectWorkspace(chat_root.clone())));
        }
        for prj in &app.projects {
            let active = prj.path == graph_workspace;
            let name = if prj.title.trim().is_empty() {
                workspace_basename(&prj.path)
            } else {
                prj.title.clone()
            };
            pcol = pcol.push(
                button(
                    row![
                        ui_icon(UiIcon::Folder, 13.5, if active { brand } else { ink3 }),
                        text(name)
                            .size(12.0)
                            .font(if active { semibold_font() } else { ui_font() })
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(if active { ink1 } else { ink2 }),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding([6, 9])
                .style(flat_button(
                    if active { p.brand_soft } else { Color::TRANSPARENT },
                    p.bg_tint_hover,
                    ink1,
                    9.0.into(),
                ))
                .on_press(Message::BlueprintSelectWorkspace(prj.path.clone())),
            );
        }
        rail_col = rail_col.push(pcol);
    }

    if let Some(task)=app.active_task().filter(|t| t.workspace.as_deref()==Some(graph_workspace.as_str())) {
        rail_col=rail_col.push(crate::views::event_tree::launch(&task.task_id,p));
    }
    // Unified Knowledge Graph & Namespaces section
    {
        let kg_all_active = tab == BlueprintTab::Canvas
            && app.blueprint.view_kg_mode
            && app.blueprint.active_namespace.is_empty();
        let mut kg_col = column![
            row![
                typo::eyebrow("知识图谱", p),
                space::horizontal(),
                container(
                    text(kg_nodes_count.to_string())
                        .size(11.0)
                        .font(mono_font())
                        .color(if kg_all_active { brand_deep } else { ink3 }),
                )
                .padding([1, 7])
                .style(move |_| {
                    flat_surface(
                        if kg_all_active { p.brand_soft } else { p.bg_paper },
                        999.0.into(),
                    )
                }),
            ]
            .align_y(Alignment::Center),
            button(
                row![
                    leaf_dot(6.5, if kg_all_active { brand } else { rgba(p.ink_4) }),
                    text("全部知识实体")
                        .size(13.0)
                        .line_height(1.45)
                        .font(if kg_all_active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if kg_all_active { ink1 } else { ink2 }),
                ]
                .spacing(7)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([6, 9])
            .style(flat_button(
                if kg_all_active { p.brand_soft } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                9.0.into(),
            ))
            .on_press(Message::BlueprintSelectKg(String::new())),
        ]
        .spacing(4);

        if let Some(kg) = &app.blueprint.kg {
            for ns in &kg.kg.namespaces {
                let ns_active = tab == BlueprintTab::Canvas
                    && app.blueprint.view_kg_mode
                    && app.blueprint.active_namespace == *ns;
                let ns_count = kg
                    .kg
                    .nodes
                    .iter()
                    .filter(|n| n.namespace == *ns)
                    .count();
                kg_col = kg_col.push(
                    button(
                        row![
                            text("›")
                                .size(11.0)
                                .color(if ns_active { brand_deep } else { ink3 }),
                            text(ns.clone())
                                .size(11.4)
                                .font(mono_font())
                                .wrapping(text::Wrapping::None)
                                .color(if ns_active { ink1 } else { ink2 })
                                .width(Length::Fill),
                            text(ns_count.to_string())
                                .size(10.0)
                                .font(mono_font())
                                .color(ink3),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([4, 9])
                    .style(flat_button(
                        if ns_active { p.brand_soft } else { Color::TRANSPARENT },
                        p.bg_tint_hover,
                        ink1,
                        8.0.into(),
                    ))
                    .on_press(Message::BlueprintSelectKg(ns.clone())),
                );
            }
        }
        rail_col = rail_col.push(kg_col);
    }

    // Executable JS Blueprint Modules section
    {
        let mut mcol = column![
            row![
                typo::eyebrow("可执行 JS 模块", p),
                space::horizontal(),
                container(
                    text(modules_count.to_string())
                        .size(11.0)
                        .font(mono_font())
                        .color(ink3),
                )
                .padding([1, 7])
                .style(move |_| flat_surface(p.bg_paper, 999.0.into())),
                button(ui_icon(UiIcon::Plus, 13.0, brand_deep))
                    .padding([2, 4])
                    .style(ghost_button(brand_deep, ink1))
                    .on_press(Message::BlueprintOpenModule(None)),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        ]
        .spacing(4);

        if let Some(kg) = &app.blueprint.kg {
            if kg.modules.is_empty() {
                mcol = mcol.push(
                    text("暂无 JS 类模块（点击 + 新建）")
                        .size(11.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
            } else {
                for m in &kg.modules {
                    let active = tab == BlueprintTab::Modules
                        && app.blueprint.selected_module_ns.as_deref() == Some(m.namespace.as_str());
                    mcol = mcol.push(
                        button(
                            row![
                                container(
                                    text("JS")
                                        .size(9.0)
                                        .font(mono_font())
                                        .color(brand_deep),
                                )
                                .padding([1, 4])
                                .style(move |_| flat_surface(p.brand_soft, 4.0.into())),
                                text(m.namespace.clone())
                                    .size(11.4)
                                    .font(mono_font())
                                    .wrapping(text::Wrapping::None)
                                    .color(if active { ink1 } else { ink2 })
                                    .width(Length::Fill),
                                text(format!("{} 类", m.class_names.len()))
                                    .size(9.8)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([5, 8])
                        .style(flat_button(
                            if active { p.bg_paper } else { Color::TRANSPARENT },
                            p.bg_tint_hover,
                            ink1,
                            8.0.into(),
                        ))
                        .on_press(Message::BlueprintOpenModule(Some(m.namespace.clone()))),
                    );
                }
            }
        }
        rail_col = rail_col.push(mcol);
    }

    // Legacy custom Graphs section
    let mut gcol = column![
        row![
            typo::eyebrow("自定义画布", p),
            space::horizontal(),
            container(
                text(graphs_count.to_string())
                    .size(11.0)
                    .font(mono_font())
                    .color(ink3),
            )
            .padding([1, 7])
            .style(move |_| flat_surface(p.bg_paper, 999.0.into())),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(4);

    if let Some(summary) = &app.blueprint.summary {
        if summary.graphs.is_empty() {
            gcol = gcol.push(
                text("尚未构建画布")
                    .size(11.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            );
        } else {
            for (gid, gtitle) in &summary.graphs {
                let active = tab == BlueprintTab::Canvas
                    && !app.blueprint.view_kg_mode
                    && app.blueprint.active_graph_id == *gid;
                gcol = gcol.push(
                    button(
                        row![
                            leaf_dot(6.0, if active { brand } else { rgba(p.ink_4) }),
                            text(gtitle.clone())
                                .size(12.0)
                                .font(if active { semibold_font() } else { ui_font() })
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(if active { ink1 } else { ink2 }),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([6, 9])
                    .style(flat_button(
                        if active { p.brand_soft } else { Color::TRANSPARENT },
                        p.bg_tint_hover,
                        ink1,
                        9.0.into(),
                    ))
                    .on_press(Message::SelectBlueprintGraph(gid.clone())),
                );
            }
        }
    }

    // Inline create graph input inside rail
    gcol = gcol.push(
        container(
            row![
                text_input("新建画布名称…", &app.blueprint.new_graph_title)
                    .on_input(Message::BlueprintNewGraphTitleChanged)
                    .on_submit(Message::BlueprintCreateGraph)
                    .size(11.5)
                    .padding([3, 0])
                    .style(borderless_input(p)),
                button(ui_icon(UiIcon::Plus, 13.0, brand_deep))
                    .padding([2, 4])
                    .style(ghost_button(brand_deep, ink1))
                    .on_press(Message::BlueprintCreateGraph),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
    );
    rail_col = rail_col.push(gcol);

    // Shortcuts to Playbooks & Observer Inbox
    let nav_shortcut = |target: BlueprintTab, label: &'static str, count: usize, highlight: bool| {
        let active = tab == target;
        button(
            row![
                text(label)
                    .size(12.0)
                    .font(if active { semibold_font() } else { ui_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if active { ink1 } else { ink2 }),
                space::horizontal(),
                container(
                    text(count.to_string())
                        .size(10.0)
                        .font(mono_font())
                        .color(if highlight {
                            rgba(p.ochre)
                        } else if active {
                            brand_deep
                        } else {
                            ink3
                        }),
                )
                .padding([1, 6])
                .style(move |_| {
                    flat_surface(
                        if highlight {
                            p.ochre_soft
                        } else if active {
                            p.brand_soft
                        } else {
                            p.bg_paper
                        },
                        999.0.into(),
                    )
                }),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([7, 10])
        .style(flat_button(
            if active { p.brand_soft } else { Color::TRANSPARENT },
            p.bg_tint_hover,
            ink1,
            9.0.into(),
        ))
        .on_press(Message::SelectBlueprintTab(target))
    };

    rail_col = rail_col.push(
        column![
            nav_shortcut(BlueprintTab::Playbooks, "最短路径 Playbook", playbooks_count, false),
            nav_shortcut(
                BlueprintTab::Inbox,
                "观察者呈报",
                inbox_count,
                pending_inbox_count > 0,
            ),
        ]
        .spacing(4),
    );

    let left_rail = container(
        column![
            container(
                row![
                    dock_icon(DockIcon::Workbench, 16.0, brand),
                    text("通用知识图谱")
                        .size(14.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .height(Length::Fixed(48.0))
            .align_y(Alignment::Center),
            paper_scroll(rail_col, p).height(Length::Fill),
        ]
        .spacing(4)
        .height(Length::Fill),
    )
    .width(Length::Fixed(app.splits.blueprint_left_width))
    .height(Length::Fill)
    .padding(Padding {
        top: 0.0,
        right: 12.0,
        bottom: 14.0,
        left: 14.0,
    })
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 2. Right Top 52px Header (matching CodexHeader & GitHeader)
    let seg_btn = |target: BlueprintTab, label: &'static str| {
        let active = tab == target;
        button(
            text(label)
                .size(11.5)
                .font(if active { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if active { ink1 } else { ink3 }),
        )
        .padding([4, 11])
        .style(flat_button(
            if active { p.bg_paper } else { Color::TRANSPARENT },
            if active { p.bg_paper } else { p.bg_tint_hover },
            ink1,
            7.0.into(),
        ))
        .on_press(Message::SelectBlueprintTab(target))
    };

    let mode_switch = container(
        row![
            seg_btn(BlueprintTab::Canvas, "知识图谱"),
            seg_btn(BlueprintTab::Modules, "JS 模块"),
            seg_btn(BlueprintTab::Playbooks, "最短路径"),
            seg_btn(BlueprintTab::Inbox, "观察者呈报"),
        ]
        .spacing(2),
    )
    .padding(3)
    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into()));

    let top_title = row![
        ui_icon(UiIcon::Folder, 14.5, brand_deep),
        text(ws_name.clone()).size(13.0).font(semibold_font())
            .shaping(text::Shaping::Advanced).color(ink1),
    ].spacing(7).align_y(Alignment::Center);
    let header_actions = row![
        button(text("自动排版").size(11.5).shaping(text::Shaping::Advanced).color(ink2))
            .padding([5, 11]).style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
            .on_press(Message::BlueprintAutoLayout),
        button(text("校验图谱").size(11.5).wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced).color(ink2))
            .padding([5, 11]).style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
            .on_press(Message::BlueprintVerify),
        button(row![
            ui_icon(UiIcon::Chat, 12.5, if app.blueprint.agent.open { p.brand_ink } else { brand_deep }),
            text("图谱助手").size(11.5).font(semibold_font()).wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if app.blueprint.agent.open { p.brand_ink } else { brand_deep }),
        ].spacing(5).align_y(Alignment::Center))
            .padding([5, 12]).style(flat_button(
                if app.blueprint.agent.open { brand } else { p.brand_soft },
                if app.blueprint.agent.open { brand_deep } else { p.bg_tint_hover },
                if app.blueprint.agent.open { p.brand_ink } else { brand_deep }, capsule_cut_radius(),
            )).on_press(Message::BlueprintToggleAgentDock),
        leaf_primary_btn("刷新", p, Message::LoadBlueprint),
    ].spacing(8).align_y(Alignment::Center);
    let top_header_body: Element<'a, Message> = if app.window_width < 1100.0 {
        column![
            row![top_title, space::horizontal(), mode_switch].align_y(Alignment::Center),
            row![space::horizontal(), header_actions].align_y(Alignment::Center),
        ].spacing(2).width(Length::Fill).into()
    } else {
        row![top_title, mode_switch, space::horizontal(), header_actions]
            .spacing(10).align_y(Alignment::Center).width(Length::Fill).into()
    };
    let top_header = container(top_header_body)
        .height(Length::Fixed(if app.window_width < 1100.0 { 72.0 } else { 52.0 }))
        .width(Length::Fill)
        .padding(Padding::from([0, 18]))
        .align_y(Alignment::Center);

    // 3. Main Content Body per Tab
    let body: Element<'a, Message> = match tab {
        BlueprintTab::Canvas => {
            if let Some(kg) = app.blueprint.kg.as_ref().filter(|k| !k.kg.nodes.is_empty()) {
                let highlight_toggle: Element<'a, Message> =
                    if let Some(highlight) = &app.blueprint.highlight_turn {
                        let label = if app.blueprint.highlight_enabled {
                            format!("清除第 {} 轮高亮", highlight.turn)
                        } else {
                            format!("高亮第 {} 轮", highlight.turn)
                        };
                        button(text(label).size(10.8).font(semibold_font()))
                            .padding([4, 8])
                            .style(flat_button(
                                if app.blueprint.highlight_enabled { p.ochre_soft } else { p.bg_tint_solid },
                                p.bg_tint_hover,
                                ink1,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::ToggleBlueprintTurnHighlight)
                            .into()
                    } else {
                        space().into()
                    };
                let zoom_summary = text(format!("{} 个实体 · {} 条关系", kg.kg.nodes.len(), kg.kg.edges.len()))
                    .size(11.2).wrapping(text::Wrapping::None).shaping(text::Shaping::Advanced).color(ink3);
                let scope_filter = container(
                    text_input("筛选类型 / 领域 / 标签", &app.blueprint.scope_query)
                        .on_input(|value| Message::BlueprintFieldChanged(BlueprintField::ScopeQuery, value))
                        .size(11.0)
                        .padding([3, 2])
                        .style(borderless_input(p)),
                )
                .padding([2, 9])
                .width(Length::Fixed(192.0))
                .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into()));
                let reset_view = button(text("重置视角").size(11.0).wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced).color(ink2))
                    .padding([3, 9]).style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
                    .on_press(Message::BlueprintResetView);
                let zoom_out = button(text("−").size(13.0).color(ink2)).padding([3, 9])
                    .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
                    .on_press(Message::BlueprintZoom((app.blueprint.zoom - 0.15).max(0.45)));
                let zoom_label = text(format!("{:.0}%", app.blueprint.zoom * 100.0)).size(11.0).font(mono_font()).color(ink3);
                let zoom_in = button(text("+").size(13.0).color(ink2)).padding([3, 9])
                    .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
                    .on_press(Message::BlueprintZoom((app.blueprint.zoom + 0.15).min(2.0)));
                let zoom_bar: Element<'a, Message> = if app.window_width < 1100.0 {
                    column![
                        row![zoom_summary, scope_filter].spacing(6).width(Length::Fill),
                        row![highlight_toggle, reset_view, space::horizontal(), zoom_out, zoom_label, zoom_in]
                            .spacing(6).align_y(Alignment::Center),
                    ].spacing(4).into()
                } else {
                    row![zoom_summary, scope_filter, space::horizontal(), highlight_toggle, reset_view, zoom_out, zoom_label, zoom_in]
                        .spacing(6).align_y(Alignment::Center).into()
                };

                let right_drawer: Element<'a, Message> = if app.blueprint.agent.open {
                    view_blueprint_agent_dock(app, p)
                } else {
                    view_blueprint_inspector_drawer(app, kg, p)
                };

                let mut canvas_col = column![zoom_bar].spacing(8).height(Length::Fill);

                if !kg.module_errors.is_empty() {
                    canvas_col = canvas_col.push(
                        container(
                            row![
                                text(format!(
                                    "JS 模块解析错误 ({}): {}",
                                    kg.module_errors.len(),
                                    kg.module_errors.first().cloned().unwrap_or_default()
                                ))
                                .size(11.2)
                                .font(mono_font())
                                .shaping(text::Shaping::Advanced)
                                .color(coral)
                                .width(Length::Fill),
                            ]
                            .align_y(Alignment::Center),
                        )
                        .padding([7, 12])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.coral_soft, 10.0.into())),
                    );
                }

                if let Some(pair) = kg.kg.similar_pairs.first() {
                    let merge_prompt = format!(
                        "知识图谱检测到相似类 {} 与 {}（原因：{}），请检查是否需要合并或抽取基类，并更新对应 JS 蓝图模块。",
                        pair.a, pair.b, pair.reason
                    );
                    let ochre = rgba(p.ochre);
                    canvas_col = canvas_col.push(
                        container(
                            row![
                                leaf_dot(6.0, ochre),
                                text(format!(
                                    "相似类提示 ({})：{} ↔ {} · {}",
                                    kg.kg.similar_pairs.len(),
                                    pair.a,
                                    pair.b,
                                    pair.reason
                                ))
                                .size(11.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink2)
                                .width(Length::Fill),
                                button(
                                    text("交由助手复核 ↗")
                                        .size(10.8)
                                        .font(semibold_font())
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced)
                                        .color(brand_deep),
                                )
                                .padding([3, 9])
                                .style(flat_button(
                                    p.bg_paper,
                                    p.bg_tint_hover,
                                    brand_deep,
                                    capsule_cut_radius(),
                                ))
                                .on_press(Message::BlueprintAgentSend(Some(merge_prompt))),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        )
                        .padding([6, 12])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                    );
                }


                let graph_canvas: Element<'a, Message> = container(
                    Canvas::new(BlueprintCanvas {
                        graph: &kg.kg,
                        selected_id: app.blueprint.selected_node_id.as_deref(),
                        highlight_turn: if app.blueprint.highlight_enabled {
                            app.blueprint.highlight_turn.as_ref()
                        } else { None },
                        zoom: app.blueprint.zoom,
                        pan_x: app.blueprint.pan_x,
                        pan_y: app.blueprint.pan_y,
                        scope_query: &app.blueprint.scope_query,
                        scope_namespace: &app.blueprint.scope_namespace,
                        tone: app.tone,
                        p,
                    })
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
                .into();
                let graph_and_inspector: Element<'a, Message> = if app.window_width < 1100.0 {
                    paper_scroll(
                        column![
                            container(graph_canvas).width(Length::Fill).height(Length::Fixed(460.0)),
                            container(right_drawer).width(Length::Fill).height(Length::Fixed(380.0)),
                        ].spacing(8),
                        p,
                    )
                    .height(Length::Fill)
                    .into()
                } else {
                    row![
                        graph_canvas,
                        panel_resizer(app, ResizeSide::BlueprintRight, p),
                        right_drawer,
                    ]
                    .spacing(0)
                    .height(Length::Fill)
                    .into()
                };
                canvas_col = canvas_col.push(graph_and_inspector);
                canvas_col.into()
            } else {
                // Exact React `blueprint/page.tsx` Empty Hero
                container(
                    column![
                        container(dock_icon(DockIcon::Workbench, 32.0, brand))
                            .width(Length::Fixed(60.0))
                            .height(Length::Fixed(60.0))
                            .align_x(Alignment::Center)
                            .align_y(Alignment::Center)
                            .style(move |_| flat_surface(p.brand_soft, leaf_stamp_radius())),
                        text(if app.blueprint.loading {
                            "正在加载知识图谱…"
                        } else {
                            "当前知识空间暂无知识图谱"
                        })
                        .size(17.5)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                        text("在同一张图中连接代码实体、文档、数据、决策、流程与运营事实。")
                            .size(12.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                        row![
                            leaf_primary_btn(
                                "启动全项目蓝图分析 ↗",
                                p,
                                Message::BlueprintAgentSend(Some(
                                    "梳理当前知识空间中的代码、文档、数据和决策，并补全带来源的知识关系。".into()
                                )),
                            ),
                            button(
                                text("新建 JS 类模块")
                                    .size(12.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand_deep),
                            )
                            .padding([8, 16])
                            .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, capsule_cut_radius()))
                            .on_press(Message::BlueprintOpenModule(None)),
                            button(
                                text("刷新状态")
                                    .size(12.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            )
                            .padding([8, 16])
                            .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, capsule_cut_radius()))
                            .on_press(Message::LoadBlueprint),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(12)
                    .align_x(Alignment::Center)
                    .max_width(520.0),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| flat_surface(p.bg_tint_panel, 18.0.into()))
                .into()
            }
        }
        BlueprintTab::Modules => {
            let active_mod = app
                .blueprint
                .kg
                .as_ref()
                .and_then(|k| {
                    app.blueprint
                        .selected_module_ns
                        .as_deref()
                        .and_then(|ns| k.modules.iter().find(|m| m.namespace == ns))
                });
            let rel_preview = if app.blueprint.module_ns.trim().is_empty() {
                ".quickagent/blueprint/modules/<namespace>.js".to_string()
            } else {
                format!(
                    ".quickagent/blueprint/modules/{}.js",
                    app.blueprint.module_ns.trim().replace('.', "/")
                )
            };

            let mut header_bar = row![
                column![
                    typo::title("可执行 JS 类蓝图模块", TitleLevel::H3, p),
                    text(rel_preview)
                        .size(12.0)
                        .font(mono_font())
                        .color(ink3),
                ]
                .spacing(3),
                space::horizontal(),
                button(
                    text("新建模块")
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([6, 12])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
                .on_press(Message::BlueprintOpenModule(None)),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if let Some(existing_ns) = app.blueprint.selected_module_ns.clone() {
                header_bar = header_bar.push(
                    button(
                        text("删除模块")
                            .size(11.5)
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .padding([6, 12])
                    .style(flat_button(Color::TRANSPARENT, p.coral_soft, coral, capsule_cut_radius()))
                    .on_press(Message::RequestConfirm(ConfirmDialogState {
                        title: format!("删除 JS 蓝图模块「{existing_ns}」？"),
                        body: "删除后将移除 .quickagent/blueprint/modules 下对应的 JS 文件并重建知识图谱。".into(),
                        confirm_label: "确认删除".into(),
                        action: ConfirmAction::DeleteBlueprintModule(existing_ns),
                    })),
                );
            }

            header_bar = header_bar.push(leaf_primary_btn(
                if app.blueprint.module_saving {
                    "校验保存中…"
                } else {
                    "SWC 校验并保存"
                },
                p,
                Message::BlueprintSaveModule,
            ));

            let mut meta_row = row![
                typo::field_label("命名空间", p),
                container(
                    text_input("例如 plugin.blueprint 或 core.auth", &app.blueprint.module_ns)
                        .on_input(|v| Message::BlueprintFieldChanged(BlueprintField::ModuleNamespace, v))
                        .size(13.0)
                        .font(mono_font())
                        .padding([6, 10])
                        .style(borderless_input(p)),
                )
                .width(Length::Fixed(248.0))
                .style(move |_| flat_surface(p.bg_paper, 8.0.into())),
            ]
            .spacing(10)
            .align_y(Alignment::Center);

            if let Some(m) = active_mod {
                for cname in &m.class_names {
                    meta_row = meta_row.push(
                        container(
                            text(format!("class {cname}"))
                                .size(10.8)
                                .font(mono_font())
                                .color(brand_deep),
                        )
                        .padding([3, 8])
                        .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
                    );
                }
            }

            let mut mod_col = column![
                header_bar,
                container(meta_row)
                    .padding([10, 14])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_panel, 12.0.into())),
            ]
            .spacing(10)
            .width(Length::Fill)
            .height(Length::Fill);

            if !app.blueprint.module_error.is_empty() {
                mod_col = mod_col.push(
                    container(
                        text(format!("SWC 语法校验失败：{}", app.blueprint.module_error))
                            .size(11.5)
                            .font(mono_font())
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .padding([9, 13])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.coral_soft, 10.0.into())),
                );
            }

            let editor_pane = container(
                text_editor(&app.blueprint.module_editor)
                    .placeholder("export class ExampleService {\n  static anchors = ['src/main.rs:1'];\n  static rules = ['声明业务红线'];\n}")
                    .on_action(Message::BlueprintModuleEditorAction)
                    .font(mono_font())
                    .size(13.0)
                    .padding(14)
                    .height(Length::Fill)
                    .style(daily_editor_style(p.bg_tint_solid, p)),
            )
            .width(Length::Fill)
            .height(Length::Fill);

            // Right-side parsed class outline for the active namespace
            let ns_trim = app.blueprint.module_ns.trim();
            let mut outline_col = column![
                text("SWC 解析大纲")
                    .size(12.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            ]
            .spacing(8);

            let ns_nodes: Vec<&crate::kernel::KgNode> = app
                .blueprint
                .kg
                .as_ref()
                .map(|k| {
                    k.kg.nodes
                        .iter()
                        .filter(|n| !ns_trim.is_empty() && n.namespace == ns_trim)
                        .collect()
                })
                .unwrap_or_default();

            if ns_nodes.is_empty() {
                outline_col = outline_col.push(
                    text("保存模块后将自动解析类继承、属性组合、方法签名、代码锚点与红线约束，并挂载为 BP.<namespace>.<Class>。")
                        .size(11.3)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
            } else {
                for node in ns_nodes {
                    let mut ccol = column![
                        row![
                            text(format!("class {}", node.name))
                                .size(12.0)
                                .font(mono_font())
                                .color(ink1),
                            space::horizontal(),
                            container(
                                text("BP")
                                    .size(9.5)
                                    .font(mono_font())
                                    .color(brand_deep),
                            )
                            .padding([1, 6])
                            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
                        ]
                        .align_y(Alignment::Center),
                    ]
                    .spacing(4);

                    if let Some(ext) = node.extends.as_deref().filter(|s| !s.is_empty()) {
                        ccol = ccol.push(
                            text(format!("◆ extends {ext}"))
                                .size(10.6)
                                .font(mono_font())
                                .color(brand_deep),
                        );
                    }
                    if !node.summary.is_empty() {
                        ccol = ccol.push(
                            text(node.summary.clone())
                                .size(11.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        );
                    }
                    for prop in &node.properties {
                        let line = if let Some(cref) = prop.class_ref.as_deref() {
                            format!("• {} : {} (组合)", prop.name, cref)
                        } else {
                            format!("• {} = {}", prop.name, prop.value)
                        };
                        ccol = ccol.push(
                            text(line)
                                .size(10.5)
                                .font(mono_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        );
                    }
                    for pt in &node.ports {
                        let sig = if !pt.signature.is_empty() {
                            pt.signature.clone()
                        } else {
                            format!("{}()", pt.name)
                        };
                        ccol = ccol.push(
                            text(format!("fn {sig}"))
                                .size(10.5)
                                .font(mono_font())
                                .color(brand_deep),
                        );
                    }
                    for rule in &node.rules {
                        ccol = ccol.push(
                            text(format!("! {rule}"))
                                .size(10.6)
                                .shaping(text::Shaping::Advanced)
                                .color(coral),
                        );
                    }
                    outline_col = outline_col.push(
                        container(ccol)
                            .padding([10, 12])
                            .width(Length::Fill)
                            .style(move |_| flat_surface(p.bg_paper, 12.0.into())),
                    );
                }
            }

            let outline_pane = container(paper_scroll(outline_col, p).height(Length::Fill))
                .width(Length::Fixed(app.splits.blueprint_modules_outline_width))
                .height(Length::Fill)
                .padding(12)
                .style(move |_| flat_surface(p.bg_tint_panel, 14.0.into()));

            mod_col = mod_col.push(
                row![
                    editor_pane,
                    panel_resizer(app, ResizeSide::BlueprintModulesOutline, p),
                    outline_pane,
                ]
                .spacing(2)
                .width(Length::Fill)
                .height(Length::Fill),
            );

            mod_col = mod_col.push(
                text("语法约定：使用纯 ES2022 JS，支持 export class / extends / 属性组合（prop = new Class()）/ static anchors / static rules；保存后自动预加载为 BP.<namespace>.<Class>。")
                    .size(11.0)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            );

            mod_col.into()
        }
        BlueprintTab::Playbooks => {
            let mut col = column![].spacing(10);
            if let Some(summary) = &app.blueprint.summary {
                if summary.drifted_playbooks > 0 {
                    col = col.push(
                        container(
                            text(format!(
                                "检测到 {} 份最短路径存在源码锚点漂移，建议同步校验",
                                summary.drifted_playbooks
                            ))
                            .size(12.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                        )
                        .padding(Padding::from([10, 14]))
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.coral_soft, 12.0.into())),
                    );
                }
                if summary.playbooks.is_empty() {
                    col = col.push(
                        container(
                            column![
                                ui_icon(UiIcon::Doc, 24.0, ink3),
                                text("暂无最短路径 Playbook")
                                    .size(13.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                                text("可从历史成功会话或观察者呈报中提炼可复用的最短执行路径。")
                                    .size(12.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                            ]
                            .spacing(8)
                            .align_x(Alignment::Center),
                        )
                        .padding(40)
                        .width(Length::Fill)
                        .align_x(Alignment::Center)
                        .style(move |_| flat_surface(p.bg_tint_panel, 16.0.into())),
                    );
                }
                for pb in &summary.playbooks {
                    col = col.push(
                        container(
                            column![
                                row![
                                    leaf_dot(7.0, brand),
                                    text(pb.title.clone())
                                        .size(13.5)
                                        .font(bold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink1),
                                    space::horizontal(),
                                    container(
                                        text(format!("{} 步 · {} 锚点", pb.steps_count, pb.anchor_count))
                                            .size(11.0)
                                            .font(mono_font())
                                            .color(ink2),
                                    )
                                    .padding([2, 8])
                                    .style(move |_| flat_surface(p.bg_paper, 999.0.into())),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                                text(pb.summary.clone())
                                    .size(12.5)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                                row![
                                    button(
                                        text("按路径执行 ↗")
                                            .size(11.5)
                                            .font(semibold_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(brand_deep),
                                    )
                                    .padding([5, 12])
                                    .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, capsule_cut_radius()))
                                    .on_press(Message::SendStarterPrompt(format!(
                                        "按 Playbook「{}」执行：\n{}",
                                        pb.title, pb.summary
                                    ))),
                                    button(
                                        text("删除")
                                            .size(11.5)
                                            .shaping(text::Shaping::Advanced)
                                            .color(coral),
                                    )
                                    .padding([5, 9])
                                    .style(flat_button(Color::TRANSPARENT, p.coral_soft, coral, capsule_cut_radius()))
                                    .on_press(Message::RequestConfirm(ConfirmDialogState {
                                        title: "删除最短路径？".into(),
                                        body: format!("确认删除「{}」？", pb.title),
                                        confirm_label: "删除".into(),
                                        action: ConfirmAction::DeleteBlueprintPlaybook(pb.id.clone()),
                                    })),
                                ]
                                .spacing(8),
                            ]
                            .spacing(8),
                        )
                        .padding(Padding::from([14, 16]))
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_tint_solid, 16.0.into())),
                    );
                }
            }
            paper_scroll(col, p).height(Length::Fill).into()
        }
        BlueprintTab::Inbox => {
            let filter_key = app.blueprint.inbox_filter.as_str();
            let filter_chip = |key: &'static str, label: &'static str| {
                let active = filter_key == key;
                button(
                    text(label)
                        .size(11.0)
                        .font(if active { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(if active { brand_deep } else { ink2 }),
                )
                .padding([4, 10])
                .style(flat_button(
                    if active { p.brand_soft } else { p.bg_tint_solid },
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::BlueprintSetInboxFilter(key.into()))
            };

            let mut col = column![
                row![
                    column![
                        typo::title("观察者战地呈报收件箱", TitleLevel::H3, p),
                        typo::caption(
                            "自动应用条目保留快照，可随时一键撤销；待处理条目可交由蓝图 AI 整理或直接合入。",
                            p,
                        ),
                    ]
                    .spacing(3),
                    space::horizontal(),
                    leaf_primary_btn("全部合入蓝图", p, Message::BlueprintApplyAllInbox),
                ]
                .align_y(Alignment::Center),
                row![
                    filter_chip("", "全部"),
                    filter_chip("pending", "待处理"),
                    filter_chip("applied", "已自动应用"),
                    filter_chip("merged", "已合入"),
                    filter_chip("dismissed", "已忽略"),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(10);

            if let Some(summary) = &app.blueprint.summary {
                let filtered: Vec<&crate::kernel::BlueprintInboxItem> = summary
                    .inbox
                    .iter()
                    .filter(|it| filter_key.is_empty() || it.status == filter_key)
                    .collect();

                if filtered.is_empty() {
                    col = col.push(
                        container(
                            column![
                                ui_icon(UiIcon::Doc, 24.0, ink3),
                                text(if summary.inbox.is_empty() {
                                    "暂无观察者呈报"
                                } else {
                                    "当前筛选状态下暂无呈报条目"
                                })
                                .size(13.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                                text("观察者在主会话轮次结束后自动复盘，提炼的避坑红线、JS 模块与验收命令会汇总于此。")
                                    .size(12.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                            ]
                            .spacing(8)
                            .align_x(Alignment::Center),
                        )
                        .padding(40)
                        .width(Length::Fill)
                        .align_x(Alignment::Center)
                        .style(move |_| flat_surface(p.bg_tint_panel, 16.0.into())),
                    );
                }

                for item in filtered {
                    let (status_text, status_tone) = match item.status.as_str() {
                        "applied" => ("已自动应用", TextTone::Success),
                        "merged" => ("已合入蓝图", TextTone::Success),
                        "dismissed" => ("已忽略", TextTone::Tertiary),
                        _ => ("待处理", TextTone::Warning),
                    };

                    let mut header_row = row![
                        typo::status_pill(status_text, status_tone, p),
                        typo::inline_code(item.kind.clone(), p),
                        typo::title(item.title.clone(), TitleLevel::H4, p).width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center);

                    if item.modules_count > 0 || item.relations_count > 0 {
                        header_row = header_row.push(typo::status_pill(
                            format!("{} 模块 · {} 关系", item.modules_count, item.relations_count),
                            TextTone::Success,
                            p,
                        ));
                    }
                    if !item.created_at.is_empty() {
                        let ts_short = item
                            .created_at
                            .chars()
                            .take(16)
                            .collect::<String>()
                            .replace('T', " ");
                        header_row = header_row.push(
                            text(ts_short)
                                .size(11.5)
                                .font(mono_font())
                                .color(ink3),
                        );
                    }

                    let mut card_col = column![header_row].spacing(8);

                    if !item.trigger.trim().is_empty() {
                        card_col = card_col.push(
                            row![
                                typo::field_label("适用场景：", p),
                                typo::secondary(item.trigger.clone(), p),
                            ]
                            .spacing(2)
                            .align_y(Alignment::Center),
                        );
                    }
                    if !item.summary.trim().is_empty() {
                        card_col = card_col.push(typo::body(item.summary.clone(), p));
                    }

                    // Origin strip: stacked non-colliding metadata rows so long session titles
                    // never crush the right-side playbook badge into a 1-char vertical tower.
                    if item.source_task_id.is_some() || item.merged_playbook_id.is_some() {
                        let mut origin_col = column![].spacing(5).width(Length::Fill);
                        if let Some(tid) = item.source_task_id.clone() {
                            let raw_title = if !item.source_task_title.trim().is_empty() {
                                item.source_task_title.trim().to_owned()
                            } else {
                                tid.chars().take(18).collect::<String>()
                            };
                            let clipped: String = if raw_title.chars().count() > 86 {
                                let mut s: String = raw_title.chars().take(85).collect();
                                s.push('…');
                                s
                            } else {
                                raw_title
                            };
                            origin_col = origin_col.push(
                                row![
                                    container(
                                        text("战地来源")
                                            .size(10.5)
                                            .font(semibold_font())
                                            .wrapping(text::Wrapping::None)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink3),
                                    )
                                    .width(Length::Fixed(56.0)),
                                    button(
                                        text(format!("{clipped} ↗"))
                                            .size(10.8)
                                            .font(semibold_font())
                                            .wrapping(text::Wrapping::WordOrGlyph)
                                            .shaping(text::Shaping::Advanced)
                                            .color(brand_deep),
                                    )
                                    .padding([3, 10])
                                    .width(Length::Fill)
                                    .style(flat_button(
                                        p.bg_paper,
                                        p.brand_soft,
                                        brand_deep,
                                        8.0.into(),
                                    ))
                                    .on_press(Message::BlueprintOpenInboxSession(tid.clone())),
                                    crate::views::event_tree::launch(&tid,p),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center)
                                .width(Length::Fill),
                            );
                        }
                        if let Some(pb_id) = item.merged_playbook_id.as_deref() {
                            origin_col = origin_col.push(
                                row![
                                    container(
                                        text("关联路径")
                                            .size(10.5)
                                            .font(semibold_font())
                                            .wrapping(text::Wrapping::None)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink3),
                                    )
                                    .width(Length::Fixed(56.0)),
                                    container(
                                        text(pb_id)
                                            .size(10.5)
                                            .font(mono_font())
                                            .wrapping(text::Wrapping::None)
                                            .color(ink2),
                                    )
                                    .padding([2, 9])
                                    .style(move |_| flat_surface(p.bg_paper, 999.0.into())),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center)
                                .width(Length::Fill),
                            );
                        }
                        card_col = card_col.push(origin_col);
                    }

                    // Structured details grid (anchors, pitfalls, verify commands)
                    if !item.anchor_files.is_empty()
                        || !item.pitfalls.is_empty()
                        || !item.verify_commands.is_empty()
                    {
                        let mut detail_box = column![].spacing(5);
                        if !item.anchor_files.is_empty() {
                            detail_box = detail_box.push(
                                text(format!("锚点文件：{}", item.anchor_files.join("  ·  ")))
                                    .size(10.8)
                                    .font(mono_font())
                                    .color(ink2),
                            );
                        }
                        for pf in item.pitfalls.iter().take(3) {
                            detail_box = detail_box.push(
                                text(format!("红线 / 避坑：{pf}"))
                                    .size(11.2)
                                    .shaping(text::Shaping::Advanced)
                                    .color(coral),
                            );
                        }
                        for cmd in item.verify_commands.iter().take(2) {
                            detail_box = detail_box.push(
                                text(format!("验收命令：$ {cmd}"))
                                    .size(10.8)
                                    .font(mono_font())
                                    .color(brand_deep),
                            );
                        }
                        card_col = card_col.push(
                            container(detail_box)
                                .padding([8, 11])
                                .width(Length::Fill)
                                .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                        );
                    }

                    // Action bar (matching React ObserverInboxView)
                    let merge_prompt = format!(
                        "请核实源码并将观察者呈报「{}」整理合入当前项目蓝图（JS 类模块、关系边或最短路径）：\n场景：{}\n摘要：{}\n锚点：{}",
                        item.title,
                        item.trigger,
                        item.summary,
                        item.anchor_files.join(", ")
                    );
                    let mut actions = row![
                        button(
                            text("交由蓝图 AI 整理合入 ↗")
                                .size(11.3)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([5, 11])
                        .style(flat_button(
                            p.brand_soft,
                            p.bg_tint_hover,
                            brand_deep,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::BlueprintAgentSend(Some(merge_prompt))),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center);

                    if item.status == "pending" {
                        actions = actions.push(
                            button(
                                text("直接存为最短路径")
                                    .size(11.3)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            )
                            .padding([5, 11])
                            .style(flat_button(
                                p.bg_paper,
                                p.bg_tint_hover,
                                ink1,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::BlueprintSaveInboxAsPlaybook(item.id.clone())),
                        );
                    }

                    if item.status == "applied" {
                        actions = actions.push(
                            button(
                                text("撤销自动应用")
                                    .size(11.3)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(coral),
                            )
                            .padding([5, 11])
                            .style(flat_button(
                                p.coral_soft,
                                p.bg_tint_hover,
                                coral,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::BlueprintUndoInbox(item.id.clone())),
                        );
                    }

                    if item.status == "pending" {
                        actions = actions.push(
                            button(
                                text("忽略")
                                    .size(11.2)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                            )
                            .padding([5, 9])
                            .style(flat_button(
                                Color::TRANSPARENT,
                                p.bg_tint_hover,
                                ink1,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::BlueprintSetInboxStatus(
                                item.id.clone(),
                                "dismissed".into(),
                            )),
                        );
                    } else {
                        actions = actions.push(
                            button(
                                text("恢复待处理")
                                    .size(11.2)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            )
                            .padding([5, 9])
                            .style(flat_button(
                                Color::TRANSPARENT,
                                p.bg_tint_hover,
                                ink1,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::BlueprintSetInboxStatus(
                                item.id.clone(),
                                "pending".into(),
                            )),
                        );
                    }

                    actions = actions.push(space::horizontal()).push(
                        button(
                            text("删除")
                                .size(11.2)
                                .shaping(text::Shaping::Advanced)
                                .color(coral),
                        )
                        .padding([5, 9])
                        .style(flat_button(
                            Color::TRANSPARENT,
                            p.coral_soft,
                            coral,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::BlueprintDeleteInbox(item.id.clone())),
                    );

                    card_col = card_col.push(actions);

                    col = col.push(
                        container(card_col)
                            .padding(Padding::from([14, 16]))
                            .width(Length::Fill)
                            .style(move |_| flat_surface(p.bg_tint_solid, 16.0.into())),
                    );
                }
            }
            paper_scroll(col, p).height(Length::Fill).into()
        }
    };

    let mut right_col = column![top_header]
        .spacing(6)
        .width(Length::Fill)
        .height(Length::Fill);
    if !app.blueprint.status_banner.is_empty() {
        right_col = right_col.push(
            container(
                text(app.blueprint.status_banner.clone())
                    .size(12.0)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding(Padding::from([8, 14]))
            .width(Length::Fill)
            .style(move |_| flat_surface(p.brand_mist, 10.0.into())),
        );
    }
    right_col = right_col.push(
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 4.0,
                right: 18.0,
                bottom: 14.0,
                left: 18.0,
            }),
    );

    row![
        left_rail,
        panel_resizer(app, ResizeSide::BlueprintLeft, p),
        right_col,
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}


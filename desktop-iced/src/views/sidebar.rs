//! Phase 1 (`T02` + `T03`): Pure-Paper 48px `CodexDock` (strict React 6+2 spec)
//! and 1:1 React-aligned `Sidebar` (zero TopBar, zero Notes/Memory leftovers).

use crate::icons::{DockIcon, UiIcon, brand_mark, dock_icon, ui_icon};
use crate::kernel::{compact_relative_time, filter_and_sort_tasks, group_projects, workspace_basename};
use crate::state::*;
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::{bold_font, mono_font, semibold_font, status_color, ui_font};
use crate::widgets::leaf_dot;
use cosmic_text::Weight as CosmicWeight;
use iced::widget::{button, column, container, mouse_area, row, space, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Length, Padding};

fn truncate_display_width(s: &str, max_units: usize) -> String {
    let mut used = 0usize;
    let mut out = String::new();
    for ch in s.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > max_units {
            out.push('…');
            return out;
        }
        used += w;
        out.push(ch);
    }
    out
}

fn short_model_name(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}

fn paper_tooltip<'a, M: 'a>(
    target: impl Into<Element<'a, M>>,
    tip: impl Into<String>,
    p: Palette,
) -> Element<'a, M> {
    let fg = rgba(p.ink_1);
    tooltip(
        target,
        container(
            text(tip.into())
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(fg),
        )
        .padding([5, 10])
        .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
        tooltip::Position::Right,
    )
    .gap(8)
    .into()
}

// =========================================================================
// T02 · 48px LEFT NAVIGATION RAIL (STRICT REACT `CodexDock.tsx` 6 + 2 SPEC)
// =========================================================================

pub fn view_dock<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);

    let nav_items: [(Option<ActiveDock>, DockIcon, &'static str); 7] = [
        (Some(ActiveDock::Home), DockIcon::Home, "首页 / 对话模式"),
        (None, DockIcon::Editor, "代码编辑器模式 (Ctrl+Shift+E)"),
        (Some(ActiveDock::Workbench), DockIcon::Workbench, "流程与蓝图工作台"),
        (Some(ActiveDock::Git), DockIcon::Git, "Git"),
        (Some(ActiveDock::Ssh), DockIcon::Ssh, "远程终端 (SSH)"),
        (Some(ActiveDock::Office), DockIcon::Office, "办公创作台"),
        (Some(ActiveDock::Plugins), DockIcon::Plugins, "插件工具与技能页面"),
    ];

    let mut top_group = column![]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill);

    for (tab_opt, icon, label) in nav_items {
        let active = match tab_opt {
            None => app.active_dock == ActiveDock::Home && app.editor_overview,
            Some(ActiveDock::Home) => app.active_dock == ActiveDock::Home && !app.editor_overview,
            Some(tab) => {
                app.active_dock == tab
                    || (tab == ActiveDock::Office && app.active_dock.is_office_family())
            }
        };
        let icon_color = if active { brand } else { ink3 };
        let bg = if active { p.brand_soft } else { Color::TRANSPARENT };
        let hover_bg = if active { p.brand_soft } else { p.bg_tint_solid };
        let msg = match tab_opt {
            None => Message::Editor(EditorMessage::EnterEditorMode),
            Some(ActiveDock::Home)
                if app.active_dock == ActiveDock::Home && !app.editor_overview =>
            {
                Message::StartNewChat
            }
            Some(ActiveDock::Office) => Message::SelectOfficeDockSmart,
            Some(tab) => Message::SelectDock(tab),
        };
        let tip: String = if tab_opt == Some(ActiveDock::Office) {
            if app.active_dock.is_office_studio_app() {
                "返回办公创作台（查看全部软件）".to_owned()
            } else if let Some((_dock, _slot, title, detail)) =
                app.running_office_apps().into_iter().next()
            {
                format!("回到 {title} · {detail}")
            } else {
                label.to_owned()
            }
        } else {
            label.to_owned()
        };
        let btn = button(
            container(dock_icon(icon, 24.0, icon_color))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::Fixed(36.0))
        .height(Length::Fixed(36.0))
        .padding(0)
        .style(flat_button(bg, hover_bg, ink1, leaf_stamp_radius()))
        .on_press(msg);

        top_group = top_group.push(paper_tooltip(btn, tip, p));
    }

    let dock_update_slot = crate::views::extra_views::view_dock_update_control(app, p);
    let settings_btn = paper_tooltip(
        button(
            container(dock_icon(DockIcon::Settings, 19.0, ink3))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .style(flat_button(
            Color::TRANSPARENT,
            p.bg_tint_solid,
            ink1,
            leaf_stamp_radius(),
        ))
        .on_press(Message::OpenModal(ModalKind::Settings)),
        "设置与首选项",
        p,
    );

    let theme_icon = if dark { DockIcon::Sun } else { DockIcon::Moon };
    let theme_tip = if dark { "切换为浅色" } else { "切换为深色" };
    let theme_btn = paper_tooltip(
        button(
            container(dock_icon(theme_icon, 19.0, ink3))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .style(flat_button(
            Color::TRANSPARENT,
            p.bg_tint_solid,
            ink1,
            leaf_stamp_radius(),
        ))
        .on_press(Message::ToggleTheme),
        theme_tip,
        p,
    );

    let pin_tip = if app.window_pinned {
        "取消窗口置顶（当前已置顶 · Ctrl+Alt+P）"
    } else {
        "置顶窗口（保持在最前 · Ctrl+Alt+P）"
    };
    let pin_btn = paper_tooltip(
        button(
            container(dock_icon(
                DockIcon::Pin,
                19.0,
                if app.window_pinned { brand } else { ink3 },
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .style(flat_button(
            if app.window_pinned {
                p.brand_soft
            } else {
                Color::TRANSPARENT
            },
            if app.window_pinned {
                p.brand_soft
            } else {
                p.bg_tint_solid
            },
            ink1,
            leaf_stamp_radius(),
        ))
        .on_press(Message::ToggleWindowPin),
        pin_tip,
        p,
    );

    let weather_btn = paper_tooltip(
        crate::views::weather::rail(app, p),
        "天气预报与背景 · 飘雪、细雨",
        p,
    );

    let mut bottom_group = column![]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill);
    if let Some((update_ctrl, update_tip)) = dock_update_slot {
        bottom_group = bottom_group.push(paper_tooltip(update_ctrl, update_tip, p));
    }
    bottom_group = bottom_group
        .push(pin_btn)
        .push(weather_btn)
        .push(settings_btn)
        .push(theme_btn);

    container(
        column![top_group, space::vertical(), bottom_group]
            .align_x(Alignment::Center)
            .height(Length::Fill),
    )
    .width(Length::Fixed(48.0))
    .height(Length::Fill)
    .padding(Padding {
        top: 12.0,
        right: 0.0,
        bottom: 16.0,
        left: 0.0,
    })
    .into()
}

// =========================================================================
// T03 · REACT-ALIGNED HOME SIDEBAR (`Sidebar.tsx`, ZERO NOTES/MEMORY LEFTOVERS)
// =========================================================================

pub fn view_sidebar<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let sidebar_layout_width = app.workspace_columns().left.max(crate::workspace_columns::MIN_SIDEBAR_WIDTH);
    let dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    // Collapsed slim sidebar strip (matches React `collapsedRoot`)
    if app.sidebar_collapsed {
        let expand_btn = paper_tooltip(
            button(
                container(ui_icon(UiIcon::SidebarToggle, 16.0, ink2))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .padding(0)
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_solid,
                ink1,
                leaf_stamp_radius(),
            ))
            .on_press(Message::ToggleSidebarCollapsed),
            "展开侧边栏",
            p,
        );
        return container(
            column![expand_btn]
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fixed(40.0))
        .height(Length::Fill)
        .padding(Padding {
            top: 10.0,
            right: 4.0,
            bottom: 12.0,
            left: 4.0,
        })
        .into();
    }

    // 1. Brand Header Row (48px height, aligned with main conversation header)
    let search_active = app.sidebar_search_open || !app.sidebar_search.trim().is_empty();
    let header_row = container(
        row![
            row![
                brand_mark(23.0, dark),
                cache.render_text(
                    "QuickAgent",
                    15.0,
                    20.0,
                    120.0,
                    p.ink_1,
                    CosmicWeight::SEMIBOLD,
                    false,
                ),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            space::horizontal(),
            button(
                container(ui_icon(
                    UiIcon::Search,
                    15.0,
                    if search_active { brand } else { ink3 },
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            )
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(28.0))
            .padding(0)
            .style(flat_button(
                if search_active {
                    p.brand_soft
                } else {
                    Color::TRANSPARENT
                },
                p.bg_tint_solid,
                ink1,
                8.0.into(),
            ))
            .on_press(Message::ToggleSidebarSearch),
            button(
                container(ui_icon(UiIcon::SidebarToggle, 15.0, ink3))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(28.0))
            .padding(0)
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_solid,
                ink1,
                8.0.into(),
            ))
            .on_press(Message::ToggleSidebarCollapsed),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(48.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 10]))
    .align_y(Alignment::Center);

    // 2. Action Stack: Primary New Session CTA + Code/Chat Segmented Mode Switch
    let new_label = if app.sidebar_mode == SidebarMode::Chat {
        "新聊天"
    } else {
        "新会话"
    };
    let cta_bg = if dark { brand } else { ink1 };
    let cta_fg = if dark { p.brand_ink } else { Color::WHITE };
    let cta_hover = if dark { brand_deep } else { brand };
    let new_chat_btn = button(
        container(
            row![
                ui_icon(UiIcon::Plus, 14.0, cta_fg),
                text(new_label)
                    .size(13.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(cta_fg),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 18])
    .style(flat_button(cta_bg, cta_hover, cta_fg, capsule_cut_radius()))
    .on_press(Message::StartNewChat);

    let mode_tab = |target: SidebarMode, icon: UiIcon, label: &'static str| {
        let active = app.sidebar_mode == target;
        let fg = if active { ink1 } else { ink3 };
        let bg = if active {
            p.bg_paper
        } else {
            Color::TRANSPARENT
        };
        let hover = if active {
            p.bg_paper
        } else {
            p.bg_tint_hover
        };
        button(
            container(
                row![
                    ui_icon(icon, 13.5, if active { brand } else { ink3 }),
                    text(label)
                        .size(12.5)
                        .font(if active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(fg),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 8])
        .style(flat_button(bg, hover, fg, 9.0.into()))
        .on_press(Message::SetSidebarMode(target))
    };

    let mode_switch = container(
        row![
            mode_tab(SidebarMode::Code, UiIcon::Code, "代码"),
            mode_tab(SidebarMode::Chat, UiIcon::Chat, "聊天"),
        ]
        .spacing(3)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(3)
    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into()));

    let mut top_stack = column![new_chat_btn, mode_switch]
        .spacing(9)
        .padding(Padding::from([2, 10]));

    // 3. Collapsible Search Box (only shown when toggled open)
    if app.sidebar_search_open {
        let mut srow = row![
            ui_icon(UiIcon::Search, 13.5, ink3),
            text_input("搜索标题和聊天内容…", &app.sidebar_search)
                .on_input(Message::SidebarSearchChanged)
                .size(12.5)
                .padding([5, 2])
                .style(borderless_input(p)),
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        if !app.sidebar_search.is_empty() {
            srow = srow.push(
                button(ui_icon(UiIcon::Close, 12.0, ink3))
                    .padding([2, 4])
                    .style(ghost_button(ink3, ink1))
                    .on_press(Message::SidebarSearchChanged(String::new())),
            );
        }

        top_stack = top_stack.push(
            container(srow)
                .width(Length::Fill)
                .padding(Padding::from([2, 10]))
                .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
        );
    }

    // 4. Section Header Row (`工作区` / `最近聊天` + Archive toggle + Add Project)
    let section_title = match (app.sidebar_mode, app.show_archived) {
        (SidebarMode::Code, false) => "工作区",
        (SidebarMode::Code, true) => "工作区 · 已归档",
        (SidebarMode::Chat, false) => "最近聊天",
        (SidebarMode::Chat, true) => "最近聊天 · 已归档",
    };

    let section_ink = rgba(p.ink_2);
    let mut section_actions = row![
        button(
            container(ui_icon(
                if app.show_archived {
                    UiIcon::Unarchive
                } else {
                    UiIcon::Archive
                },
                14.0,
                if app.show_archived { rgba(p.brand_deep) } else { section_ink },
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(24.0))
        .padding(0)
        .style(flat_button(
            if app.show_archived {
                p.brand_soft
            } else {
                Color::TRANSPARENT
            },
            p.bg_tint_solid,
            ink1,
            6.0.into(),
        ))
        .on_press(Message::ToggleArchivedSessions),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    if app.sidebar_mode == SidebarMode::Code {
        section_actions = section_actions.push(
            button(
                container(ui_icon(UiIcon::Plus, 14.0, section_ink))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_solid,
                ink1,
                6.0.into(),
            ))
            .on_press(Message::OpenModal(ModalKind::Workspace)),
        );
    }

    let section_header = container(
        row![
            text(section_title)
                .size(11.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(section_ink),
            space::horizontal(),
            section_actions,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 10.0,
        right: 10.0,
        bottom: 4.0,
        left: 12.0,
    });

    // 5. Filter tasks & render session rows
    let filtered = filter_and_sort_tasks(&app.tasks, &app.sidebar_search, app.show_archived);
    let q_lower = app.sidebar_search.trim().to_lowercase();
    // Deepened sidebar ink tokens so project/session titles, metadata and icons read crisply
    let sidebar_title_inactive: [u8; 4] = if app.tone.is_dark() {
        [0xD6, 0xE0, 0xDD, 0xFF]
    } else {
        [0x23, 0x2D, 0x2A, 0xFF]
    };
    let sidebar_meta_ink: [u8; 4] = if app.tone.is_dark() {
        [0x9A, 0xAA, 0xA5, 0xFF]
    } else {
        [0x4B, 0x57, 0x54, 0xFF]
    };
    let sidebar_icon_ink = rgba(sidebar_meta_ink);
    // Visual width units: ASCII=1, CJK=2 (~7.6px per unit at 13.0px Medium, accounting for wide UPPERCASE tokens)
    let title_max_units = ((sidebar_layout_width - 96.0) / 7.6).clamp(11.0, 48.0) as usize;
    let title_wrap_w = (sidebar_layout_width - 78.0).max(106.0);

    let render_session_row = |task: &crate::kernel::TaskItem, nested: bool, show_ws_tag: bool| -> Element<'a, Message> {
        let active = app.active_task_id.as_deref() == Some(task.task_id.as_str())
            && !app.hero_mode;
        let running = matches!(
            task.status.as_str(),
            "running" | "cancelling" | "queued" | "in_progress"
        );
        let raw_title = task
            .title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if task.prompt.trim().is_empty() {
                    "未命名会话"
                } else {
                    task.prompt.as_str()
                }
            });
        let stripped_title = crate::kernel::strip_studio_view_context(raw_title);
        let clean_title: String = stripped_title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title_short = truncate_display_width(&clean_title, title_max_units);

        let rel_time = compact_relative_time(task.updated_at.max(task.created_at));
        let model_tag = short_model_name(&task.model);
        let snippet = app.search_snippets.get(&task.task_id);
        let target_key = RowMenuTarget::Session(task.task_id.clone());
        let menu_open = app.open_row_menu.as_ref() == Some(&target_key);
        let row_hovered = app.hovered_sidebar_row.as_ref() == Some(&target_key);
        let show_dots = active || row_hovered || menu_open;

        let mut text_col = column![].spacing(2).width(Length::Fill);

        // Render ALL session titles via Mac 2x stem-darkened cache so inactive rows
        // never look wispy/thin next to the active row (Medium 500 vs Semibold 600).
        let title_color = if active || row_hovered {
            p.ink_1
        } else {
            sidebar_title_inactive
        };
        let title_weight = if active {
            CosmicWeight::SEMIBOLD
        } else {
            CosmicWeight::MEDIUM
        };
        text_col = text_col.push(cache.render_text(
            &title_short,
            13.0,
            18.0,
            title_wrap_w,
            title_color,
            title_weight,
            false,
        ));

        // Sub-line: status / relative time / short model
        let mut sub_row = row![].spacing(5).align_y(Alignment::Center);
        if task.awaiting_approval {
            sub_row = sub_row.push(
                container(
                    text("待确认")
                        .size(10.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(coral),
                )
                .padding([1, 6])
                .style(move |_| flat_surface(p.coral_soft, 999.0.into())),
            );
        } else if running {
            sub_row = sub_row
                .push(leaf_dot(5.5, status_color(&task.status, p)))
                .push(
                    text("进行中")
                        .size(10.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand),
                );
        } else if task.status == "interrupted" {
            let ochre = rgba(p.ochre);
            sub_row = sub_row.push(
                container(
                    text("已中断")
                        .size(10.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ochre),
                )
                .padding([1, 6])
                .style(move |_| flat_surface(p.ochre_soft, 999.0.into())),
            );
            if !rel_time.is_empty() {
                sub_row = sub_row.push(cache.render_text(
                    &rel_time,
                    10.5,
                    14.5,
                    title_wrap_w,
                    sidebar_meta_ink,
                    CosmicWeight::NORMAL,
                    false,
                ));
            }
        } else {
            let ws_tag = if show_ws_tag && !task.is_chat() {
                task.workspace
                    .as_deref()
                    .filter(|w| !w.trim().is_empty())
                    .map(workspace_basename)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let mut parts = Vec::new();
            if !ws_tag.is_empty() {
                parts.push(ws_tag);
            }
            if !rel_time.is_empty() {
                parts.push(rel_time);
            }
            if !model_tag.is_empty() && parts.len() < 2 {
                parts.push(model_tag.to_string());
            }
            let meta_line = parts.join(" · ");
            if !meta_line.is_empty() {
                sub_row = sub_row.push(cache.render_text(
                    &meta_line,
                    10.8,
                    14.5,
                    title_wrap_w,
                    sidebar_meta_ink,
                    CosmicWeight::NORMAL,
                    false,
                ));
            }
        }
        text_col = text_col.push(sub_row);

        if let Some(snip) = snippet {
            text_col = text_col.push(
                text(snip.clone())
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            );
        }

        let dot_color = if active {
            if task.status == "interrupted" {
                rgba(p.ochre)
            } else {
                rgba(p.brand_deep)
            }
        } else if running || task.status == "interrupted" {
            status_color(&task.status, p)
        } else {
            Color::TRANSPARENT
        };
        // Exact pixel alignment with project title:
        // Project header: outer(2) + fold_pad(4) + chevron(10) + gap(5) + folder(15) + fold_pad(4) + row_gap(2) + ws_pad(4) = 46px
        // Nested session: outer(2) + main_btn_left(0) + dot_gutter(44) = 46px (dot centered under folder icon at x=28.5px)
        let dot_widget = container(leaf_dot(if active { 7.0 } else { 5.0 }, dot_color))
            .width(Length::Fixed(7.0))
            .align_x(Alignment::Center);
        let leading_gutter = if nested {
            container(dot_widget)
                .width(Length::Fixed(44.0))
                .padding(Padding {
                    top: 5.5,
                    right: 0.0,
                    bottom: 0.0,
                    left: 23.0,
                })
        } else {
            container(dot_widget)
                .width(Length::Fixed(18.0))
                .padding(Padding {
                    top: 5.5,
                    right: 0.0,
                    bottom: 0.0,
                    left: 4.0,
                })
        };
        let main_btn = button(
            row![leading_gutter, text_col]
                .spacing(0)
                .align_y(Alignment::Start)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding(Padding {
            top: 6.0,
            right: 6.0,
            bottom: 6.0,
            left: 0.0,
        })
        .style(flat_button(
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            ink1,
            8.0.into(),
        ))
        .on_press(Message::SelectTask(task.task_id.clone()));

        let dots_slot: Element<'a, Message> = if show_dots {
            button(
                container(ui_icon(
                    UiIcon::MoreDots,
                    14.0,
                    if menu_open { ink1 } else { sidebar_icon_ink },
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            )
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(flat_button(
                if menu_open {
                    p.bg_tint_hover
                } else {
                    Color::TRANSPARENT
                },
                p.bg_tint_hover,
                ink1,
                6.0.into(),
            ))
            .on_press(Message::ToggleRowMenu(if menu_open {
                None
            } else {
                Some(target_key.clone())
            }))
            .into()
        } else {
            space().width(Length::Fixed(24.0)).into()
        };

        let pin_badge: Element<'a, Message> = if task.pinned {
            paper_tooltip(
                button(
                    container(ui_icon(UiIcon::Pin, 12.5, brand))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                )
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .padding(0)
                .style(flat_button(
                    Color::TRANSPARENT,
                    p.brand_soft,
                    brand,
                    6.0.into(),
                ))
                .on_press(Message::PinTask(task.task_id.clone(), false)),
                "取消置顶 (Alt+Shift+P)",
                p,
            )
        } else {
            space().width(Length::Fixed(0.0)).into()
        };

        let row_bg = if active {
            p.brand_soft
        } else if row_hovered {
            p.bg_tint_hover
        } else {
            Color::TRANSPARENT
        };
        let row_line = mouse_area(
            container(
                row![main_btn, pin_badge, dots_slot]
                    .spacing(2)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 4.0,
                bottom: 0.0,
                left: 2.0,
            })
            .style(move |_| flat_surface(row_bg, 10.0.into())),
        )
        .on_enter(Message::HoverSidebarRow(Some(target_key)))
        .on_exit(Message::HoverSidebarRow(None));

        let mut wrapper = column![row_line].spacing(3).width(Length::Fill);

        // Inline overflow action bar when `···` is opened (matches React `RowMenu`)
        if menu_open {
            let tid = task.task_id.clone();
            let menu_bar = container(
                row![
                    button(
                        text("重命名")
                            .size(11.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .padding([3, 7])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_hover,
                        ink1,
                        6.0.into(),
                    ))
                    .on_press(Message::OpenRenameDialog(
                        RenameTarget::Session(tid.clone()),
                        clean_title.clone(),
                    )),
                    paper_tooltip(
                        button(
                            row![
                                ui_icon(
                                    UiIcon::Pin,
                                    11.5,
                                    if task.pinned { brand } else { ink2 },
                                ),
                                text(if task.pinned { "取消置顶" } else { "置顶" })
                                    .size(11.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(if task.pinned { brand_deep } else { ink2 }),
                            ]
                            .spacing(3)
                            .align_y(Alignment::Center),
                        )
                        .padding([3, 7])
                        .style(flat_button(
                            if task.pinned {
                                p.brand_soft
                            } else {
                                Color::TRANSPARENT
                            },
                            p.bg_tint_hover,
                            ink1,
                            6.0.into(),
                        ))
                        .on_press(Message::PinTask(tid.clone(), !task.pinned)),
                        if task.pinned {
                            "取消置顶此会话 (Alt+Shift+P)"
                        } else {
                            "置顶此会话 (Alt+Shift+P)"
                        },
                        p,
                    ),
                    button(
                        text(if task.archived { "取消归档" } else { "归档" })
                            .size(11.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .padding([3, 7])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_hover,
                        ink1,
                        6.0.into(),
                    ))
                    .on_press(Message::ArchiveTask(tid.clone(), !task.archived)),
                    space::horizontal(),
                    button(
                        text("删除")
                            .size(11.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .padding([3, 7])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.coral_soft,
                        coral,
                        6.0.into(),
                    ))
                    .on_press(Message::RequestConfirm(ConfirmDialogState {
                        title: "删除会话".into(),
                        body: format!(
                            "删除「{title_short}」及其子任务的历史记录。此操作无法撤销。"
                        ),
                        confirm_label: "确认删除".into(),
                        action: ConfirmAction::DeleteSession(tid),
                    })),
                ]
                .spacing(2)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([4, 6])
            .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into()));
            wrapper = wrapper.push(menu_bar);
        }

        wrapper.into()
    };

    let mut list_col = column![]
        .spacing(6)
        .padding(Padding {
            top: 2.0,
            right: 8.0,
            bottom: 16.0,
            left: 8.0,
        })
        .width(Length::Fill);

    if app.tasks.is_empty()
        && app.projects.is_empty()
        && !matches!(app.boot_state, KernelBootState::Ready)
    {
        match &app.boot_state {
            KernelBootState::Failed(err) => {
                let err_preview: String = err.chars().take(160).collect();
                list_col = list_col.push(
                    container(
                        column![
                            row![
                                leaf_dot(7.0, rgba(p.coral)),
                                text("内核连接失败")
                                    .size(12.5)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink1),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                            text(err_preview)
                                .size(11.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                            button(
                                row![
                                    ui_icon(UiIcon::Rewind, 12.0, Color::WHITE),
                                    text("重试连接")
                                        .size(11.5)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(Color::WHITE),
                                ]
                                .spacing(5)
                                .align_y(Alignment::Center),
                            )
                            .padding([6, 12])
                            .style(flat_button(rgba(p.brand), rgba(p.brand_deep), Color::WHITE, 999.0.into()))
                            .on_press(Message::RetryConnectKernel),
                        ]
                        .spacing(8)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([12, 12])
                    .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                );
            }
            KernelBootState::Connecting | KernelBootState::LoadingSidebar => {
                let status_label = match app.boot_state {
                    KernelBootState::Connecting => "正在连接本地内核…",
                    _ => "正在同步会话列表…",
                };
                let mut skel = column![
                    text(status_label)
                        .size(11.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(8)
                .width(Length::Fill);
                for (title_pct, sub_pct) in [
                    (78u16, 44u16),
                    (64, 36),
                    (84, 50),
                    (58, 38),
                    (72, 42),
                ] {
                    let title_bar = row![
                        container(space::horizontal())
                            .width(Length::FillPortion(title_pct))
                            .height(Length::Fixed(10.0))
                            .style(move |_| flat_surface(p.bg_tint_solid, 5.0.into())),
                        space::horizontal().width(Length::FillPortion(100 - title_pct)),
                    ]
                    .width(Length::Fill);
                    let sub_bar = row![
                        container(space::horizontal())
                            .width(Length::FillPortion(sub_pct))
                            .height(Length::Fixed(7.0))
                            .style(move |_| flat_surface(p.bg_tint_hover, 4.0.into())),
                        space::horizontal().width(Length::FillPortion(100 - sub_pct)),
                    ]
                    .width(Length::Fill);
                    let row_card = container(column![title_bar, sub_bar].spacing(6))
                        .width(Length::Fill)
                        .padding([9, 10])
                        .style(move |_| flat_surface(p.bg_tint_panel, 9.0.into()));
                    skel = skel.push(row_card);
                }
                list_col = list_col.push(container(skel).padding([8, 4]).width(Length::Fill));
            }
            KernelBootState::Ready => {}
        }
    } else if app.sidebar_mode == SidebarMode::Code {
        let show_pinned_section = !app.show_archived && q_lower.is_empty();
        let pinned_code: Vec<&crate::kernel::TaskItem> = if show_pinned_section {
            filtered
                .iter()
                .filter(|t| !t.is_chat() && t.pinned)
                .collect()
        } else {
            Vec::new()
        };
        let remaining_for_projects: Vec<crate::kernel::TaskItem> = if pinned_code.is_empty() {
            filtered.clone()
        } else {
            filtered
                .iter()
                .filter(|t| t.is_chat() || !t.pinned)
                .cloned()
                .collect()
        };

        if !pinned_code.is_empty() {
            list_col = list_col.push(
                container(
                    row![
                        ui_icon(UiIcon::Pin, 11.5, brand),
                        text(format!("已置顶 ({})", pinned_code.len()))
                            .size(11.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding(Padding {
                    top: 2.0,
                    right: 4.0,
                    bottom: 2.0,
                    left: 6.0,
                }),
            );
            let mut pinned_col = column![].spacing(2).width(Length::Fill);
            for t in &pinned_code {
                pinned_col = pinned_col.push(render_session_row(t, false, true));
            }
            list_col = list_col.push(pinned_col);
        }

        let (groups, ungrouped) =
            group_projects(&app.projects, &remaining_for_projects, &app.active_workspace());
        let visible_groups: Vec<_> = groups
            .into_iter()
            .filter(|g| {
                q_lower.is_empty()
                    || !g.tasks.is_empty()
                    || g.title.to_lowercase().contains(&q_lower)
            })
            .collect();

        for group in &visible_groups {
            let collapsed = app.collapsed_projects.contains(&group.path) && q_lower.is_empty();
            let is_active_ws = app.selected_workspace.as_deref() == Some(group.path.as_str());
            let pkey = RowMenuTarget::Project(group.path.clone());
            let pmenu_open = app.open_row_menu.as_ref() == Some(&pkey);
            let phovered = app.hovered_sidebar_row.as_ref() == Some(&pkey);
            let show_pdots = phovered || pmenu_open;

            let fold_btn = button(
                row![
                    container(
                        text(if collapsed { "▸" } else { "▾" })
                            .size(10.5)
                            .color(sidebar_icon_ink),
                    )
                    .width(Length::Fixed(10.0))
                    .align_x(Alignment::Center),
                    ui_icon(
                        UiIcon::Folder,
                        15.0,
                        if is_active_ws {
                            rgba(p.brand_deep)
                        } else {
                            sidebar_icon_ink
                        },
                    ),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 4])
            .style(ghost_button(sidebar_icon_ink, ink1))
            .on_press(Message::ToggleProjectCollapsed(group.path.clone()));

            let group_max_units = ((sidebar_layout_width - 118.0) / 7.2).clamp(12.0, 44.0) as usize;
            let group_wrap_w = (sidebar_layout_width - 104.0).max(96.0);
            let group_title_short = truncate_display_width(&group.title, group_max_units);
            let select_ws_btn = button(
                row![
                    cache.render_text(
                        &group_title_short,
                        13.0,
                        18.0,
                        group_wrap_w,
                        if is_active_ws {
                            p.ink_1
                        } else {
                            sidebar_title_inactive
                        },
                        if is_active_ws {
                            CosmicWeight::SEMIBOLD
                        } else {
                            CosmicWeight::MEDIUM
                        },
                        false,
                    ),
                    space::horizontal(),
                    text(if group.tasks.is_empty() {
                        String::new()
                    } else {
                        group.tasks.len().to_string()
                    })
                    .size(11.0)
                    .color(sidebar_icon_ink),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([4, 4])
            .style(ghost_button(ink2, ink1))
            .on_press(Message::SelectWorkspace(Some(group.path.clone())));

            let pdots_slot: Element<'a, Message> = if show_pdots {
                button(
                    container(ui_icon(
                        UiIcon::MoreDots,
                        14.0,
                        if pmenu_open { ink1 } else { sidebar_icon_ink },
                    ))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .padding(0)
                .style(flat_button(
                    if pmenu_open {
                        p.bg_tint_hover
                    } else {
                        Color::TRANSPARENT
                    },
                    p.bg_tint_hover,
                    ink1,
                    6.0.into(),
                ))
                .on_press(Message::ToggleRowMenu(if pmenu_open {
                    None
                } else {
                    Some(pkey.clone())
                }))
                .into()
            } else {
                space().width(Length::Fixed(6.0)).into()
            };

            let mut proj_col = column![
                mouse_area(
                    container(
                        row![fold_btn, select_ws_btn, pdots_slot]
                            .spacing(2)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([2, 2])
                    .style(move |_| flat_surface(
                        if phovered {
                            p.bg_tint_hover
                        } else {
                            Color::TRANSPARENT
                        },
                        9.0.into(),
                    )),
                )
                .on_enter(Message::HoverSidebarRow(Some(pkey)))
                .on_exit(Message::HoverSidebarRow(None)),
            ]
            .spacing(3)
            .width(Length::Fill);

            if pmenu_open {
                let ppath = group.path.clone();
                let ptitle = group.title.clone();
                let reveal_label = if cfg!(target_os = "macos") {
                    "在访达中显示"
                } else if cfg!(windows) {
                    "在文件资源管理器中显示"
                } else {
                    "在文件管理器中打开"
                };
                proj_col = proj_col.push(
                    container(
                        column![
                            button(
                                row![
                                    ui_icon(UiIcon::Folder, 14.0, ink2),
                                    text(reveal_label).size(11.0)
                                        .shaping(text::Shaping::Advanced).color(ink2),
                                ].spacing(6).align_y(Alignment::Center)
                            )
                            .width(Length::Fill)
                            .padding([5, 8])
                            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 6.0.into()))
                            .on_press(Message::RevealProject(ppath.clone())),
                            row![
                            button(
                                text("重命名")
                                    .size(11.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            )
                            .padding([3, 8])
                            .style(flat_button(
                                Color::TRANSPARENT,
                                p.bg_tint_hover,
                                ink1,
                                6.0.into(),
                            ))
                            .on_press(Message::OpenRenameDialog(
                                RenameTarget::Project(ppath.clone()),
                                ptitle.clone(),
                            )),
                            space::horizontal(),
                            button(
                                text("移除项目")
                                    .size(11.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(coral),
                            )
                            .padding([3, 8])
                            .style(flat_button(
                                Color::TRANSPARENT,
                                p.coral_soft,
                                coral,
                                6.0.into(),
                            ))
                            .on_press(Message::RequestConfirm(ConfirmDialogState {
                                title: "移除项目".into(),
                                body: format!(
                                    "从项目列表移除「{ptitle}」？目录文件和已有会话会保留。"
                                ),
                                confirm_label: "移除".into(),
                                action: ConfirmAction::RemoveProject(ppath),
                            })),
                            ].spacing(4).align_y(Alignment::Center),
                        ].spacing(2),
                    )
                    .width(Length::Fill)
                    .padding([4, 8])
                    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
                );
            }

            if !collapsed {
                let mut sub = column![].spacing(2).width(Length::Fill);
                for t in &group.tasks {
                    sub = sub.push(render_session_row(t, true, false));
                }
                proj_col = proj_col.push(sub);
            }

            list_col = list_col.push(proj_col);
        }

        if !ungrouped.is_empty() {
            list_col = list_col.push(
                container(
                    text("未分组")
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(sidebar_icon_ink),
                )
                .padding(Padding {
                    top: 8.0,
                    right: 4.0,
                    bottom: 2.0,
                    left: 6.0,
                }),
            );
            for t in &ungrouped {
                list_col = list_col.push(render_session_row(t, false, false));
            }
        }

        if pinned_code.is_empty() && visible_groups.is_empty() && ungrouped.is_empty() {
            let empty_msg = if !q_lower.is_empty() {
                "没有匹配的会话"
            } else if app.show_archived {
                "暂无归档会话"
            } else {
                "添加项目，开始代码会话"
            };
            list_col = list_col.push(
                container(
                    text(empty_msg)
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([16, 8]),
            );
        }
    } else {
        // Chat sessions can have an internal assets directory; kind determines the list.
        let chats: Vec<_> = filtered
            .iter()
            .filter(|t| t.is_chat())
            .collect();
        if chats.is_empty() {
            let empty_msg = if !q_lower.is_empty() {
                "没有匹配的聊天"
            } else if app.show_archived {
                "暂无归档聊天"
            } else {
                "暂无聊天"
            };
            list_col = list_col.push(
                container(
                    text(empty_msg)
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([16, 8]),
            );
        } else {
            let show_pinned_section = !app.show_archived && q_lower.is_empty();
            let (pinned_chats, regular_chats): (Vec<_>, Vec<_>) = if show_pinned_section {
                chats.into_iter().partition(|t| t.pinned)
            } else {
                (Vec::new(), chats)
            };
            if !pinned_chats.is_empty() {
                list_col = list_col.push(
                    container(
                        row![
                            ui_icon(UiIcon::Pin, 11.5, brand),
                            text(format!("已置顶 ({})", pinned_chats.len()))
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding {
                        top: 2.0,
                        right: 4.0,
                        bottom: 2.0,
                        left: 6.0,
                    }),
                );
                for t in pinned_chats {
                    list_col = list_col.push(render_session_row(t, false, false));
                }
                if !regular_chats.is_empty() {
                    list_col = list_col.push(
                        container(
                            text("最近聊天")
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(sidebar_icon_ink),
                        )
                        .padding(Padding {
                            top: 8.0,
                            right: 4.0,
                            bottom: 2.0,
                            left: 6.0,
                        }),
                    );
                }
            }
            for t in regular_chats {
                list_col = list_col.push(render_session_row(t, false, false));
            }
        }
    }

    let mut sidebar_col = column![
        header_row,
        top_stack,
        section_header,
        paper_scroll(list_col, p).height(Length::Fill),
    ]
    .spacing(4)
    .height(Length::Fill);

    if let Some(mem_label) = app.memory_diag.compact_pill_label() {
        let alert = app.memory_diag.alert;
        let pill_dot = if alert { coral } else { rgba(p.brand_deep) };
        let pill_text_color = if alert { coral } else { sidebar_icon_ink };
        let mem_pill = button(
            row![
                leaf_dot(5.5, pill_dot),
                text(mem_label)
                    .size(10.5)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(pill_text_color),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([4, 9]))
        .style(flat_button(
            Color::TRANSPARENT,
            p.bg_tint_solid,
            ink2,
            999.0.into(),
        ))
        .on_press(Message::OpenMemoryDiagnostics);

        sidebar_col = sidebar_col.push(
            container(
                row![mem_pill, space::horizontal()]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            )
            .padding(Padding {
                top: 2.0,
                right: 10.0,
                bottom: 8.0,
                left: 10.0,
            }),
        );
    }

    container(sidebar_col)
        .width(Length::Fixed(sidebar_layout_width))
        .height(Length::Fill)
        .into()
}

/// Pure-Paper modal for inline renaming of sessions or projects from Sidebar `···` menu.
pub fn view_rename_overlay<'a>(app: &'a AppRuntime, p: Palette) -> Option<Element<'a, Message>> {
    let dlg = app.rename_dialog.as_ref()?;
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);

    let card = container(
        column![
            text(dlg.title.clone())
                .size(16.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text("输入新的显示名称")
                .size(12.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            container(
                text_input("新名称…", &dlg.draft)
                    .on_input(Message::RenameDraftChanged)
                    .on_submit(Message::SubmitRenameDialog)
                    .size(13.5)
                    .padding([8, 4])
                    .style(borderless_input(p)),
            )
            .padding([2, 10])
            .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
            row![
                space::horizontal(),
                button(
                    text("取消")
                        .size(12.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([7, 14])
                .style(flat_button(
                    p.bg_tint_solid,
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::CloseRenameDialog),
                button(
                    text("保存")
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(p.brand_ink),
                )
                .padding([7, 16])
                .style(flat_button(
                    brand,
                    rgba(p.brand_deep),
                    p.brand_ink,
                    leaf_dual_radius(),
                ))
                .on_press(Message::SubmitRenameDialog),
            ]
            .spacing(10),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(380.0))
    .padding(22)
    .style(move |_| flat_surface(p.bg_paper, 22.0.into()));

    Some(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(Color::from_rgba(0.0, 0.0, 0.0, 0.34), 0.0.into()))
            .into(),
    )
}

//! Right Tonal Inspector (`预览 | 变更` — exact React `CodexRightPanel.tsx`),
//! interactive `FlowView` canvas, and detachable `BlueprintObserver` drawer —
//! all in Pure Paper Flat style.

use crate::icons::{UiIcon, brand_mark, ui_icon};
use crate::kernel::{compact_relative_time, workspace_basename};
use crate::state::*;
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::{
    bold_font, semibold_font, ui_font,
};
use crate::widgets::leaf_dot;
use crate::workspace_columns::MIN_COMPANION_WIDTH;
use iced::widget::{
    button, column, container, row, space, text, text_input, tooltip,
};
use iced::{Alignment, Color, Element, Length, Padding};

// =========================================================================

/// Floating bottom-right emerald launcher button shown when `CodeChatDock` is collapsed
/// on Git / SSH / Office / Plugins pages (matches React `CodeChatDock.tsx:482`).
pub fn view_code_chat_launcher<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let brand = rgba(p.brand);
    let ink1 = rgba(p.ink_1);
    let hover = Color::from_rgb8(
        p.brand_deep[0],
        p.brand_deep[1],
        p.brand_deep[2],
    );
    let badge = match app.active_dock {
        ActiveDock::Database => Some("数据库"),
        ActiveDock::Word => Some("Word"),
        ActiveDock::Excel => Some("Excel"),
        ActiveDock::Pdf => Some("PDF"),
        ActiveDock::Ppt => Some("PPT"),
        ActiveDock::Markdown => Some("Markdown"),
        ActiveDock::Design => Some("绘图"),
        ActiveDock::Medical => Some("医学工作台"),
        ActiveDock::Nes => Some("红白机游戏机"),
        ActiveDock::Studio3D => Some("建模工厂"),
        ActiveDock::SoulsMod => Some("魂游 Mod 工坊"),
        _ => None,
    };
    let badge = badge.map(str::to_owned).or_else(|| app.active_studio_context().map(|ctx| ctx.badge));
    let tip_text = badge.map_or_else(|| "代码问答：问 AI 当前页面".into(), |badge| {
        format!("代码问答：问 AI（{badge}）")
    });

    let btn = tooltip(
        button(
            container(ui_icon(UiIcon::Chat, 19.0, p.brand_ink))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::Fixed(44.0))
        .height(Length::Fixed(44.0))
        .padding(0)
        .style(flat_button(brand, hover, p.brand_ink, leaf_stamp_radius()))
        .on_press(Message::OpenCodeChatDock),
        container(
            text(tip_text)
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        )
        .padding([6, 10])
        .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
        tooltip::Position::Left,
    )
    .gap(8);

    container(btn)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .padding(Padding {
            top: 0.0,
            right: 22.0,
            bottom: 22.0,
            left: 0.0,
        })
        .into()
}

/// Full-height collapsible, drag-resizable companion AI chat dock for non-chat workbenches
/// (matches React `CodeChatDock.tsx`: session switcher, Code/Chat mode toggle, live
/// `StudioViewContext` badge, jump to main chat, compact transcript & composer).
pub fn view_code_chat_dock<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ink4 = rgba(p.ink_4);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    let panel_w = app.workspace_columns().right.max(MIN_COMPANION_WIDTH);
    let content_w = (panel_w - 44.0).max(240.0);
    let mode = app.code_chat.mode.unwrap_or(SidebarMode::Code);
    let running = app.code_chat_is_running();
    let dock_task = app
        .code_chat
        .task_id
        .as_deref()
        .and_then(|tid| app.tasks.iter().find(|t| t.task_id == tid));
    let ws = app.composer_task(PermissionTarget::CodeChat).and_then(|task| task.workspace.clone())
        .unwrap_or_else(|| app.active_workspace());
    let ws_name = workspace_basename(&ws);

    // 1. 52px Header: [Session Switcher] [Logo] [代码问答 / AI 聊天]  ...  [主界面打开] [×]
    let mut header_row = row![
        button(
            container(ui_icon(
                UiIcon::SidebarToggle,
                14.5,
                if app.code_chat.sessions_open { brand_deep } else { ink2 },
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
            if app.code_chat.sessions_open {
                p.brand_soft
            } else {
                Color::TRANSPARENT
            },
            p.bg_tint_hover,
            ink1,
            8.0.into(),
        ))
        .on_press(Message::CodeChatToggleSessions),
        brand_mark(16.0, app.tone.is_dark()),
        text(if mode == SidebarMode::Chat {
            "AI 聊天"
        } else {
            "代码问答"
        })
        .size(13.5)
        .font(bold_font())
        .shaping(text::Shaping::Advanced)
        .color(ink1),
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(live_tid) = app.preferred_live_side_task_id()
        && app.code_chat.task_id.as_deref() != Some(live_tid.as_str())
    {
        header_row = header_row.push(
            button(
                text("● 跟随直播")
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(p.brand_ink),
            )
            .padding([4, 9])
            .style(flat_button(brand, brand_deep, p.brand_ink, 999.0.into()))
            .on_press(Message::CodeChatSelectTask(live_tid)),
        );
    }

    if let Some(tid) = app.code_chat.task_id.clone() {
        header_row = header_row.push(
            button(
                text("主界面打开 ↗")
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([4, 9])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                999.0.into(),
            ))
            .on_press(Message::CodeChatOpenInMain(tid)),
        );
    }

    header_row = header_row.push(
        button(
            container(ui_icon(UiIcon::Close, 14.0, ink2))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(26.0))
        .padding(0)
        .style(flat_button(
            Color::TRANSPARENT,
            p.bg_tint_hover,
            ink1,
            8.0.into(),
        ))
        .on_press(Message::ToggleCodeChatDock),
    );

    let header = container(header_row)
        .height(Length::Fixed(52.0))
        .width(Length::Fill)
        .padding(Padding::from([0, 14]))
        .align_y(Alignment::Center);

    // 2. Mode Switcher (`代码 | 聊天`) + Active Session / Repo Pill
    let mode_btn = |label: &'static str, target: SidebarMode| {
        let active = mode == target;
        button(
            text(label)
                .size(11.5)
                .font(if active { bold_font() } else { semibold_font() })
                .shaping(text::Shaping::Advanced)
                .color(if active { ink1 } else { ink3 }),
        )
        .padding([4, 10])
        .style(flat_button(
            if active { p.bg_paper } else { Color::TRANSPARENT },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::CodeChatSetMode(target))
    };

    let mode_switch = container(
        row![
            mode_btn("代码", SidebarMode::Code),
            mode_btn("聊天", SidebarMode::Chat),
        ]
        .spacing(2),
    )
    .padding(2)
    .style(move |_| flat_surface(p.bg_tint_hover, 999.0.into()));

    let has_usage_pill =
        app.code_chat.task_id.is_some() && app.code_chat.cached_context.is_some();
    let max_pill_chars = if has_usage_pill { 13 } else { 18 };
    let active_label: String = if let Some(t) = dock_task {
        let raw = t
            .title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(t.prompt.as_str());
        let stripped = crate::kernel::strip_studio_view_context(raw);
        let cleaned: String = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.chars().count() > max_pill_chars {
            format!(
                "{}…",
                cleaned.chars().take(max_pill_chars.saturating_sub(1)).collect::<String>()
            )
        } else if cleaned.is_empty() {
            "未命名会话".into()
        } else {
            cleaned
        }
    } else if mode == SidebarMode::Code {
        ws_name.clone()
    } else {
        "新聊天".into()
    };

    let session_pill = button(
        row![
            ui_icon(
                if mode == SidebarMode::Chat {
                    UiIcon::Chat
                } else {
                    UiIcon::Folder
                },
                12.5,
                brand_deep,
            ),
            text(active_label)
                .size(11.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            crate::icons::chevron_icon(app.code_chat.sessions_open, app.tone.is_dark()),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, 999.0.into()))
    .on_press(Message::CodeChatToggleSessions);

    let mut sub_row = row![mode_switch, session_pill, space::horizontal()]
        .spacing(6)
        .align_y(Alignment::Center);
    if app.code_chat.task_id.is_some()
        && let Some(ctx) = &app.code_chat.cached_context
    {
        sub_row = sub_row.push(crate::views::chat::view_context_usage_pill(
            ctx,
            p,
            app.tone.ring_track(),
            true,
        ));
    }
    let sub_bar = container(sub_row)
        .width(Length::Fill)
        .padding(Padding::from([0, 14]));

    // 3. Body: Either Inline Session Switcher Drawer OR Live Compact Transcript / Greeting
    let center_body: Element<'a, Message> = if app.code_chat.sessions_open {
        let q = app.code_chat.session_query.trim().to_lowercase();
        let current_slot = app.active_dock.office_slot_id();
        let scope = if app.code_chat.session_scope == CodeChatScope::CurrentApp
            && current_slot.is_none()
        {
            CodeChatScope::All
        } else {
            app.code_chat.session_scope
        };

        let scope_btn = |label: &'static str, target: CodeChatScope| {
            let active = scope == target;
            button(
                text(label)
                    .size(11.0)
                    .font(if active { bold_font() } else { semibold_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if active { brand_deep } else { ink3 }),
            )
            .padding([3, 9])
            .style(flat_button(
                if active { p.brand_soft } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                999.0.into(),
            ))
            .on_press(Message::CodeChatSessionScopeChanged(target))
        };

        let mut list = column![].spacing(4).width(Length::Fill);
        let mut filtered: Vec<&crate::kernel::TaskItem> = app
            .tasks
            .iter()
            .filter(|t| !t.archived)
            .filter(|t| match scope {
                CodeChatScope::All => true,
                CodeChatScope::CurrentApp => current_slot
                    .is_some_and(|slot| t.apps.iter().any(|s| s == slot)),
                CodeChatScope::Workspace => t.workspace.as_deref() == Some(ws.as_str()),
                CodeChatScope::Chat => t
                    .workspace
                    .as_deref()
                    .map(|w| w.trim().is_empty())
                    .unwrap_or(true),
            })
            .filter(|t| {
                if q.is_empty() {
                    return true;
                }
                t.title
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
                    || t.prompt.to_lowercase().contains(&q)
            })
            .collect();
        filtered.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.task_id.cmp(&b.task_id))
        });
        filtered.truncate(40);

        if filtered.is_empty() {
            list = list.push(
                container(
                    text("没有找到匹配的历史会话")
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([16, 8]),
            );
        } else {
            for t in filtered {
                let is_cur = app.code_chat.task_id.as_deref() == Some(t.task_id.as_str());
                let raw = t
                    .title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(t.prompt.as_str());
                let stripped = crate::kernel::strip_studio_view_context(raw);
                let clean: String = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
                let short: String = if clean.chars().count() > 26 {
                    format!("{}…", clean.chars().take(25).collect::<String>())
                } else if clean.is_empty() {
                    "未命名会话".into()
                } else {
                    clean
                };
                let rel = compact_relative_time(t.updated_at.max(t.created_at));
                let is_chat_item = t
                    .workspace
                    .as_deref()
                    .map(|w| w.trim().is_empty())
                    .unwrap_or(true);
                let ws_tag = if is_chat_item {
                    "聊天".to_string()
                } else {
                    t.workspace
                        .as_deref()
                        .map(workspace_basename)
                        .unwrap_or_else(|| "代码".into())
                };
                let mut item_row = row![
                        button(
                            column![
                                row![
                                    leaf_dot(5.5, if is_cur { brand } else { ink4 }),
                                    text(short)
                                        .size(12.0)
                                        .font(if is_cur { bold_font() } else { ui_font() })
                                        .shaping(text::Shaping::Advanced)
                                        .color(if is_cur { ink1 } else { ink2 }),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center),
                                text(format!("{rel} · {ws_tag}"))
                                    .size(10.5)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink4),
                            ]
                            .spacing(2),
                        )
                        .width(Length::Fill)
                        .padding([7, 10])
                        .style(flat_button(
                            if is_cur { p.brand_mist } else { p.bg_paper },
                            p.bg_tint_hover,
                            ink1,
                            10.0.into(),
                        ))
                        .on_press(Message::CodeChatSelectTask(t.task_id.clone())),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .width(Length::Fill);
                if let Some(slot) = current_slot {
                    let in_app = t.apps.iter().any(|s| s == slot);
                    item_row = item_row.push(
                        button(
                            container(ui_icon(
                                if in_app { UiIcon::Check } else { UiIcon::Plus },
                                12.5,
                                if in_app { brand_deep } else { ink4 },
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
                            if in_app { p.brand_soft } else { Color::TRANSPARENT },
                            p.bg_tint_hover,
                            ink1,
                            8.0.into(),
                        ))
                        .on_press(Message::ToggleTaskApp(
                            t.task_id.clone(),
                            slot.to_owned(),
                            !in_app,
                        )),
                    );
                }
                item_row = item_row.push(
                        button(
                            container(ui_icon(
                                UiIcon::Pin,
                                13.0,
                                if t.pinned { brand } else { ink4 },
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
                            if t.pinned { p.brand_soft } else { Color::TRANSPARENT },
                            p.bg_tint_hover,
                            ink1,
                            8.0.into(),
                        ))
                        .on_press(Message::PinTask(t.task_id.clone(), !t.pinned)),
                );
                list = list.push(item_row);
            }
        }

        container(
            column![
                row![
                    container(
                        text_input("搜索会话…", &app.code_chat.session_query)
                            .on_input(Message::CodeChatSessionQueryChanged)
                            .size(12.0)
                            .padding([6, 10])
                            .style(borderless_input(p)),
                    )
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                    button(
                        text("+ 新建")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    )
                    .padding([6, 10])
                    .style(flat_button(
                        p.brand_soft,
                        p.bg_tint_hover,
                        brand_deep,
                        10.0.into(),
                    ))
                    .on_press(Message::CodeChatNewSession),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                {
                    let mut scope_row = row![].spacing(4);
                    if current_slot.is_some() {
                        scope_row = scope_row.push(scope_btn("本软件", CodeChatScope::CurrentApp));
                    }
                    scope_row
                        .push(scope_btn("全部", CodeChatScope::All))
                        .push(scope_btn("当前项目", CodeChatScope::Workspace))
                        .push(scope_btn("聊天", CodeChatScope::Chat))
                },
                paper_scroll(list, p).height(Length::Fill).width(Length::Fill),
            ]
            .spacing(8)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([8, 14]))
        .into()
    } else if app.code_chat.blocks.is_empty() && !running
        && app.visible_pending(PermissionTarget::CodeChat).next().is_none()
    {
        let (title, desc) = if mode == SidebarMode::Chat {
            (
                "你好！我是 QuickAgent 助手",
                "当前为通用聊天模式，不绑定代码仓库。可以直接围绕左侧工作台（日报、文档、插件等）提问，或自由交流。",
            )
        } else {
            (
                "你好！我是 QuickAgent 代码助手",
                "我可以阅读并解释当前工作台与仓库代码，自动附带右侧上下文标签，回答开发、Git 差异与运维问题。",
            )
        };
        container(
            container(
                column![
                    brand_mark(26.0, app.tone.is_dark()),
                    text(title)
                        .size(14.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    text(desc)
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(8),
            )
            .width(Length::Fill)
            .padding(16)
            .style(move |_| flat_surface(p.bg_paper, 16.0.into())),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([12, 14]))
        .into()
    } else {
        crate::views::chat::view_chat_transcript(app, p, cache, PermissionTarget::CodeChat, content_w)
    };

    let context = app.active_studio_context().map(|ctx| {
        let label = format!("{} · {}", ctx.badge, ctx.detail);
        let max_units = ((panel_w - 90.0) / 6.4).max(20.0) as usize;
        let label = crate::views::ui::truncate_display_units(&label, max_units);
        let chip = crate::views::ui::view_studio_context_chip_label(label, p);
        let dismiss = button(
            container(ui_icon(UiIcon::Close, 11.5, brand_deep)).center(Length::Fill),
        )
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(ghost_button(brand_deep, ink1))
            .on_press(Message::CodeChatDismissContext(ctx.id));
        let dismiss = container(dismiss).id(iced::widget::Id::new("code-chat-dismiss-context"));
        row![container(chip).width(Length::Fill).clip(true), dismiss]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    });
    let footer = container(crate::views::chat::view_target_composer(
        app, p, "输入消息，@ 引用源码或 / 唤醒技能…", cache,
        PermissionTarget::CodeChat, content_w, context,
    ))
    .width(Length::Fill)
    .padding(Padding { top: 4.0, right: 14.0, bottom: 14.0, left: 14.0 });

    container(
        column![header, sub_bar, center_body, footer]
            .spacing(4)
            .height(Length::Fill),
    )
    .width(Length::Fixed(panel_w))
    .height(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_panel, 0.0.into()))
    .into()
}


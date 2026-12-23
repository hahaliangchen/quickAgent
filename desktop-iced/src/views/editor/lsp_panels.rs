//! Classic Cursor Editor Mode header, LSP Hover / Completion popups,
//! collapsible Bottom Problems & References panel, and side-by-side Split Editor pane.

use crate::icons::{UiIcon, material_file_icon, ui_icon};
use crate::kernel::workspace_basename;
use crate::state::*;
use crate::terminal_widget::{TerminalWidget, TerminalWidgetEvent};
use crate::theme::*;
use crate::views::{mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};
use qa_lsp::LspSeverity;

fn editor_chip<'a>(
    label: String,
    active: bool,
    accent: Color,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    button(
        text(label)
            .size(10.8)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { accent } else { ink2 }),
    )
    .padding([3, 8])
    .style(flat_button(
        if active { p.brand_soft } else { Color::TRANSPARENT },
        p.bg_tint_hover,
        rgba(p.ink_1),
        6.0.into(),
    ))
    .on_press(msg)
    .into()
}

/// Compact floating LSP Hover card above the editor canvas.
pub fn view_lsp_hover_card<'a>(app: &'a AppRuntime, p: Palette) -> Option<Element<'a, Message>> {
    let hover = app.editor.hover_card.as_ref()?;
    let (ink1, ink2, ink3, brand_deep) = (
        rgba(p.ink_1),
        rgba(p.ink_2),
        rgba(p.ink_3),
        rgba(p.brand_deep),
    );
    let preview: String = hover.contents.chars().take(720).collect();

    let card = container(
        column![
            row![
                leaf_dot(5.5, rgba(p.brand)),
                text(format!("LSP 类型与文档 · 第 {} 行", hover.line))
                    .size(10.8)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                space::horizontal(),
                editor_chip(
                    "跳转定义 (F12)".into(),
                    false,
                    brand_deep,
                    p,
                    Message::Editor(EditorMessage::LspGotoDefinition),
                ),
                editor_chip(
                    "查找引用".into(),
                    false,
                    brand_deep,
                    p,
                    Message::Editor(EditorMessage::LspFindReferences),
                ),
                button(ui_icon(UiIcon::Close, 11.5, ink3))
                    .padding(4)
                    .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
                    .on_press(Message::Editor(EditorMessage::DismissHover)),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
            paper_scroll(
                text(preview)
                    .size(11.5)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                p,
            )
            .height(Length::Shrink)
            .width(Length::Fill),
        ]
        .spacing(6),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .max_height(155.0)
    .style(move |_| {
        flat_surface(p.bg_paper, 10.0.into())
            .border(Border {
                color: rgba(p.ink_4).scale_alpha(0.24),
                width: 1.0,
                radius: 10.0.into(),
            })
            .shadow(Shadow {
                color: Color::BLACK.scale_alpha(0.08),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            })
    });
    Some(card.into())
}

/// Interactive LSP Completion list bar.
pub fn view_lsp_completion_card<'a>(
    app: &'a AppRuntime,
    p: Palette,
) -> Option<Element<'a, Message>> {
    if !app.editor.completion_open || app.editor.completions.is_empty() {
        return None;
    }
    let (ink1, ink3, brand_deep) = (rgba(p.ink_1), rgba(p.ink_3), rgba(p.brand_deep));
    let mut list = column![].spacing(2).width(Length::Fill);
    for (idx, item) in app.editor.completions.iter().take(12).enumerate() {
        let selected = idx == app.editor.completion_selected;
        let kind_badge = completion_kind_tag(item.kind);
        let mut r = row![
            container(
                text(kind_badge)
                    .size(9.5)
                    .font(mono_font())
                    .color(if selected { brand_deep } else { ink3 }),
            )
            .padding([1, 5])
            .style(move |_| flat_surface(p.bg_tint_solid, 4.0.into())),
            text(item.label.clone())
                .size(11.5)
                .font(if selected { semibold_font() } else { mono_font() })
                .wrapping(text::Wrapping::None)
                .color(if selected { brand_deep } else { ink1 }),
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        if let Some(detail) = &item.detail {
            let short: String = detail.chars().take(48).collect();
            r = r.push(space::horizontal()).push(
                text(short)
                    .size(10.0)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink3),
            );
        }
        list = list.push(
            button(r)
                .width(Length::Fill)
                .padding([4, 8])
                .style(flat_button(
                    if selected {
                        p.brand_soft
                    } else {
                        Color::TRANSPARENT
                    },
                    p.bg_tint_hover,
                    ink1,
                    6.0.into(),
                ))
                .on_press(Message::Editor(EditorMessage::LspApplyCompletion(Some(idx)))),
        );
    }

    let card = container(
        column![
            row![
                text(format!("LSP 补全建议（{}）", app.editor.completions.len()))
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
                space::horizontal(),
                text("点击或 Enter 上屏 · Esc 关闭")
                    .size(10.0)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                button(ui_icon(UiIcon::Close, 11.0, ink3))
                    .padding(3)
                    .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
                    .on_press(Message::Editor(EditorMessage::DismissCompletion)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            paper_scroll(list, p)
                .width(Length::Fill)
                .height(Length::Fixed(138.0)),
        ]
        .spacing(5),
    )
    .padding([7, 9])
    .width(Length::Fill)
    .style(move |_| {
        flat_surface(p.bg_paper, 10.0.into())
            .border(Border {
                color: rgba(p.ink_4).scale_alpha(0.24),
                width: 1.0,
                radius: 10.0.into(),
            })
            .shadow(Shadow {
                color: Color::BLACK.scale_alpha(0.08),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            })
    });
    Some(card.into())
}

fn completion_kind_tag(kind: Option<u32>) -> &'static str {
    match kind {
        Some(2 | 3) => "fn",
        Some(5 | 10) => "fld",
        Some(6) => "var",
        Some(7 | 22) => "typ",
        Some(8) => "trt",
        Some(9) => "mod",
        Some(13 | 20) => "enm",
        Some(14) => "kw",
        Some(15) => "snp",
        Some(21) => "cst",
        _ => "sym",
    }
}

/// Collapsible bottom drawer inside Editor Mode (`终端 Terminal` | `问题 Problems` | `输出 Output` | `引用 References`).
pub fn view_editor_bottom_panel<'a>(
    app: &'a AppRuntime,
    terminal: &'a qa_terminal::TerminalManager,
    p: Palette,
) -> Option<Element<'a, Message>> {
    if !app.editor.bottom_panel_open {
        return None;
    }
    let (ink1, ink2, ink3, brand_deep) = (
        rgba(p.ink_1),
        rgba(p.ink_2),
        rgba(p.ink_3),
        rgba(p.brand_deep),
    );
    let (err_count, warn_count) = app.editor.diagnostic_counts();
    let term_active = app.editor.bottom_tab == EditorBottomTab::Terminal;
    let probs_active = app.editor.bottom_tab == EditorBottomTab::Problems;
    let out_active = app.editor.bottom_tab == EditorBottomTab::Output;
    let refs_active = app.editor.bottom_tab == EditorBottomTab::References;
    let panel_h = if app.editor.bottom_panel_tall { 300.0 } else { 188.0 };

    let mut tab_bar = row![
        editor_chip(
            if app.editor.terminal_tabs.is_empty() {
                "终端".into()
            } else {
                format!("终端 ({})", app.editor.terminal_tabs.len())
            },
            term_active,
            brand_deep,
            p,
            Message::Editor(EditorMessage::ToggleBottomPanel(Some(
                EditorBottomTab::Terminal,
            ))),
        ),
        editor_chip(
            format!("问题 ({err_count}E/{warn_count}W)"),
            probs_active,
            if err_count > 0 { rgba(p.coral) } else { brand_deep },
            p,
            Message::Editor(EditorMessage::ToggleBottomPanel(Some(
                EditorBottomTab::Problems,
            ))),
        ),
        editor_chip(
            "输出".into(),
            out_active,
            brand_deep,
            p,
            Message::Editor(EditorMessage::ToggleBottomPanel(Some(
                EditorBottomTab::Output,
            ))),
        ),
        editor_chip(
            format!(
                "引用 ({}{})",
                app.editor.references.len(),
                if app.editor.references_symbol.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", app.editor.references_symbol)
                }
            ),
            refs_active,
            brand_deep,
            p,
            Message::Editor(EditorMessage::ToggleBottomPanel(Some(
                EditorBottomTab::References,
            ))),
        ),
        space::horizontal(),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    if term_active {
        for t in &app.editor.terminal_tabs {
            let is_cur = app.editor.active_terminal_id == Some(t.id);
            let tid = t.id;
            tab_bar = tab_bar.push(
                container(
                    row![
                        button(
                            text(format!(">_ {}", t.title))
                                .size(10.2)
                                .font(if is_cur { semibold_font() } else { mono_font() })
                                .wrapping(text::Wrapping::None)
                                .color(if is_cur { brand_deep } else { ink2 }),
                        )
                        .padding([2, 6])
                        .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 4.0.into()))
                        .on_press(Message::Editor(EditorMessage::TerminalSelect(tid))),
                        button(ui_icon(UiIcon::Close, 9.5, ink3))
                            .padding([2, 4])
                            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 4.0.into()))
                            .on_press(Message::Editor(EditorMessage::TerminalClose(tid))),
                    ]
                    .spacing(1)
                    .align_y(Alignment::Center),
                )
                .style(move |_| {
                    flat_surface(
                        if is_cur { p.brand_soft } else { p.bg_paper },
                        5.0.into(),
                    )
                }),
            );
        }
        tab_bar = tab_bar.push(
            button(
                text("+")
                    .size(12.0)
                    .font(semibold_font())
                    .color(brand_deep),
            )
            .padding([2, 7])
            .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::TerminalSpawn)),
        );
        if let Some(tid) = app.editor.active_terminal_id {
            tab_bar = tab_bar.push(editor_chip(
                "清屏".into(),
                false,
                ink2,
                p,
                Message::Editor(EditorMessage::TerminalClear(tid)),
            ));
        }
    }

    tab_bar = tab_bar
        .push(
            button(
                text(if app.editor.bottom_panel_tall { "▾" } else { "▴" })
                    .size(11.5)
                    .color(ink3),
            )
            .padding([3, 6])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::ToggleBottomPanelTall)),
        )
        .push(
            button(ui_icon(UiIcon::Close, 12.0, ink3))
                .padding(4)
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
                .on_press(Message::Editor(EditorMessage::ToggleBottomPanel(None))),
        );

    let panel_body: Element<'a, Message> = match app.editor.bottom_tab {
        EditorBottomTab::Terminal => {
            if let Some(tid) = app.editor.active_terminal_id
                && let Some(sess) = terminal.get(tid)
            {
                let term_el = TerminalWidget::new(
                    std::sync::Arc::clone(&sess.grid),
                    app.editor.terminal_focused,
                    app.tone.is_dark(),
                    move |ev| match ev {
                        TerminalWidgetEvent::Focus => Message::Editor(EditorMessage::TerminalFocus(true)),
                        TerminalWidgetEvent::Blur => Message::Editor(EditorMessage::TerminalFocus(false)),
                        TerminalWidgetEvent::Input(b) => Message::Editor(EditorMessage::TerminalInput(tid, b)),
                        TerminalWidgetEvent::Scroll(d) => Message::Editor(EditorMessage::TerminalScroll(tid, d)),
                        TerminalWidgetEvent::Resize { rows, cols } => {
                            Message::Editor(EditorMessage::TerminalResize(tid, rows, cols))
                        }
                    },
                )
                .into_element();
                container(term_el)
                    .width(Length::Fill)
                    .height(Length::Fixed(panel_h))
                    .clip(true)
                    .style(move |_| flat_surface(p.bg_paper, 7.0.into()))
                    .into()
            } else {
                container(
                    row![
                        text("点击 + 或按 Ctrl+` 启动本地工作区终端")
                            .size(11.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                        button(
                            text("＋ 新建终端")
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([4, 10])
                        .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 6.0.into()))
                        .on_press(Message::Editor(EditorMessage::TerminalSpawn)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fixed(panel_h))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .into()
            }
        }
        EditorBottomTab::Output => {
            let mut out_col = column![].spacing(2).width(Length::Fill);
            if app.editor.output_logs.is_empty() {
                out_col = out_col.push(
                    container(
                        text("暂无编辑器 / LSP / 终端输出日志")
                            .size(11.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([12, 8]),
                );
            } else {
                for line in &app.editor.output_logs {
                    out_col = out_col.push(
                        text(line.clone())
                            .size(11.0)
                            .font(mono_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    );
                }
            }
            paper_scroll(out_col, p)
                .width(Length::Fill)
                .height(Length::Fixed(panel_h))
                .into()
        }
        EditorBottomTab::Problems => {
            let mut rows = column![].spacing(3).width(Length::Fill);
            let mut all_diags: Vec<&qa_lsp::LspDiagnostic> = app
                .editor
                .diagnostics
                .values()
                .flat_map(|v| v.iter())
                .collect();
            all_diags.sort_by(|a, b| {
                a.severity
                    .cmp(&b.severity)
                    .then_with(|| a.path.cmp(&b.path))
                    .then_with(|| a.line.cmp(&b.line))
            });
            if all_diags.is_empty() {
                rows = rows.push(
                    container(
                        text("当前工作区暂无 LSP 诊断错误或警告")
                            .size(11.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([12, 8]),
                );
            } else {
                for diag in all_diags.into_iter().take(60) {
                    let dot_c = match diag.severity {
                        LspSeverity::Error => rgba(p.coral),
                        LspSeverity::Warning => rgba(p.ochre),
                        _ => rgba(p.brand),
                    };
                    let loc = format!("{}:{}", workspace_basename(&diag.path), diag.line);
                    let first_line = diag.message.lines().next().unwrap_or(&diag.message);
                    let short_msg: String = first_line.chars().take(120).collect();
                    let row_item = row![
                        button(
                            row![
                                leaf_dot(6.0, dot_c),
                                text(short_msg)
                                    .size(11.2)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink1)
                                    .width(Length::Fill),
                                text(loc)
                                    .size(10.5)
                                    .font(mono_font())
                                    .wrapping(text::Wrapping::None)
                                    .color(ink3),
                            ]
                            .spacing(7)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([4, 6])
                        .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 6.0.into()))
                        .on_press(Message::Editor(EditorMessage::JumpToLocation {
                            path: diag.path.clone(),
                            line: diag.line,
                        })),
                        button(
                            text("交给 AI 修")
                                .size(10.2)
                                .font(semibold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([3, 7])
                        .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 5.0.into()))
                        .on_press(Message::Editor(EditorMessage::AskAiFixDiagnostic(
                            diag.clone(),
                        ))),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Length::Fill);
                    rows = rows.push(row_item);
                }
            }
            paper_scroll(rows, p)
                .width(Length::Fill)
                .height(Length::Fixed(panel_h))
                .into()
        }
        EditorBottomTab::References => {
            let mut rows = column![].spacing(3).width(Length::Fill);
            if app.editor.references.is_empty() {
                rows = rows.push(
                    container(
                        text("将光标放在符号上按 Shift+F12 即可在此列出全部调用点")
                            .size(11.5)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([12, 8]),
                );
            } else {
                for loc in app.editor.references.iter().take(80) {
                    rows = rows.push(
                        button(
                            row![
                                material_file_icon(&loc.path, 13.5),
                                text(loc.path.clone())
                                    .size(11.2)
                                    .font(mono_font())
                                    .color(ink2),
                                space::horizontal(),
                                text(format!("L{}:{}", loc.line, loc.col + 1))
                                    .size(10.5)
                                    .font(mono_font())
                                    .color(brand_deep),
                            ]
                            .spacing(7)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([4, 8])
                        .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 6.0.into()))
                        .on_press(Message::Editor(EditorMessage::JumpToLocation {
                            path: loc.path.clone(),
                            line: loc.line,
                        })),
                    );
                }
            }
            paper_scroll(rows, p)
                .width(Length::Fill)
                .height(Length::Fixed(panel_h))
                .into()
        }
    };

    let drawer = container(column![tab_bar, panel_body].spacing(6))
        .padding(Padding {
            top: 8.0,
            right: 8.0,
            bottom: 4.0,
            left: 8.0,
        })
        .width(Length::Fill)
        .style(move |_| {
            flat_surface(p.bg_tint_solid, 10.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.18),
                width: 1.0,
                radius: 10.0.into(),
            })
        });
    Some(drawer.into())
}

/// Secondary side-by-side Split Editor pane (shown when `app.editor.split_open` is true).
pub fn view_split_secondary_pane<'a>(
    app: &'a AppRuntime,
    p: Palette,
    pane_width: f32,
) -> Option<Element<'a, Message>> {
    if !app.editor.split_open || app.open_preview_tabs.is_empty() {
        return None;
    }
    let idx = app
        .editor
        .split_tab_idx
        .unwrap_or(0)
        .min(app.open_preview_tabs.len().saturating_sub(1));
    let tab = app.open_preview_tabs.get(idx)?;
    let (ink1, ink2, ink3, brand_deep) = (
        rgba(p.ink_1),
        rgba(p.ink_2),
        rgba(p.ink_3),
        rgba(p.brand_deep),
    );

    let mut selector = row![].spacing(4).align_y(Alignment::Center);
    for (i, t) in app.open_preview_tabs.iter().enumerate() {
        let active = i == idx;
        let base = workspace_basename(&t.path);
        let short_name: String = if base.chars().count() > 16 {
            let mut s: String = base.chars().take(15).collect();
            s.push('…');
            s
        } else {
            base
        };
        selector = selector.push(
            button(
                row![
                    material_file_icon(&t.path, 12.5),
                    text(short_name)
                        .size(10.5)
                        .font(if active { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .color(if active { brand_deep } else { ink2 }),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 7])
            .style(flat_button(
                if active { p.brand_soft } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                6.0.into(),
            ))
            .on_press(Message::Editor(EditorMessage::SelectSplitTab(i))),
        );
    }

    let header = row![
        paper_scroll_x(selector.width(Length::Shrink), p).width(Length::Fill),
        button(ui_icon(UiIcon::Close, 11.5, ink3))
            .padding(4)
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::ToggleSplitView)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let body: Element<'a, Message> = if !tab.loading && !tab.is_image
        && (tab.error.is_some() || tab.doc.as_ref().is_none_or(|doc| doc.binary))
    {
        super::view_unavailable_preview(tab, p)
    } else if tab.is_image || tab.loading {
        container(
            text("分屏副栏仅支持代码/文本对照")
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else {
        let editable = tab
            .doc
            .as_ref()
            .is_some_and(|d| d.editable && !d.binary && !d.truncated);
        let _ = pane_width;
        super::view_code_editor_pane(tab, EditorPaneFocus::Secondary, app, p, editable)
    };

    Some(
        row![
            container(space())
                .width(Length::Fixed(1.0))
                .height(Length::Fill)
                .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.18), 0.0.into())),
            container(
                column![header, container(body).clip(true).width(Length::Fill).height(Length::Fill)]
                    .spacing(6)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 8.0,
            })
            .width(Length::Fill)
            .height(Length::Fill),
        ]
        .spacing(0)
        .width(Length::FillPortion(1))
        .height(Length::Fill)
        .into(),
    )
}

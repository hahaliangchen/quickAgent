//! Zed / VSCode-style editor chrome: Breadcrumbs, In-File Find & Replace (`Ctrl+F`/`Ctrl+H`),
//! Go to Line (`Ctrl+G`), Bottom Status Bar, and Quick Open File Finder Overlay (`Ctrl+P`).

use super::language_label;
use crate::icons::{UiIcon, material_file_icon, ui_icon};
use crate::state::{AppRuntime, EditorBottomTab, EditorMessage, Message, OpenPreviewTab};
use crate::theme::{Palette, borderless_input, flat_button, flat_surface, rgba};
use crate::views::{mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length};
use qa_lsp::{LspServerKind, LspServerStatus};

/// Shared by the inspector, the full editor and the secondary split pane.
pub fn view_unavailable_preview<'a>(tab: &'a OpenPreviewTab, p: Palette) -> Element<'a, Message> {
    let name = crate::kernel::workspace_basename(&tab.path);
    let hint = if tab.error.is_some() {
        "无法读取此文件".to_owned()
    } else if tab.is_image {
        "图片不存在或无法访问".to_owned()
    } else if let Some(doc) = &tab.doc {
        let size = crate::kernel::tool_format_core::format_bytes(doc.bytes as u64);
        format!("暂不支持预览此文件 · {size}")
    } else {
        "暂不支持预览此文件".to_owned()
    };
    let action = button(
        row![
            ui_icon(UiIcon::Folder, 14.0, p.brand_ink),
            text("在系统文件管理器中显示")
                .size(12.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(p.brand_ink),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 14])
    .style(flat_button(rgba(p.brand), rgba(p.brand_deep), p.brand_ink, 8.0.into()))
    .on_press(Message::Editor(EditorMessage::RevealInSystemExplorer(tab.path.clone())));

    let mut body = column![
        material_file_icon(&tab.path, 32.0),
        text(name)
            .size(13.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .wrapping(text::Wrapping::WordOrGlyph)
            .align_x(Alignment::Center)
            .color(rgba(p.ink_1)),
        text(hint).size(12.0).shaping(text::Shaping::Advanced).color(rgba(p.ink_3)),
        action,
    ]
    .spacing(10)
    .align_x(Alignment::Center);
    if let Some(err) = &tab.error {
        body = body.push(
            text(err.as_str()).size(11.0).shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::WordOrGlyph).color(rgba(p.ink_3)),
        );
    }
    container(body)
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

/// Clickable Zed/VSCode Breadcrumbs bar (`desktop-iced › src › views › inspector.rs`).
pub fn view_breadcrumbs<'a>(path: &'a str, p: Palette) -> Element<'a, Message> {
    let (ink1, ink2, ink3) = (rgba(p.ink_1), rgba(p.ink_2), rgba(p.ink_3));
    let segs: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    let mut crumbs = row![].spacing(2).align_y(Alignment::Center);
    let mut accum = String::new();
    for (i, seg) in segs.iter().enumerate() {
        if i > 0 {
            crumbs = crumbs.push(text("›").size(11.0).color(ink3));
        }
        if !accum.is_empty() {
            accum.push('/');
        }
        accum.push_str(seg);
        let is_last = i + 1 == segs.len();
        if is_last {
            crumbs = crumbs.push(
                row![
                    material_file_icon(path, 13.5),
                    text(*seg)
                        .size(11.0)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        } else {
            let dir_target = accum.clone();
            crumbs = crumbs.push(
                button(
                    text(*seg)
                        .size(11.0)
                        .font(ui_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([1, 4])
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 4.0.into()))
                .on_press(Message::Editor(EditorMessage::RevealPathInTree(dir_target))),
            );
        }
    }

    container(crumbs)
        .padding([3, 8])
        .width(Length::Fill)
        .clip(true)
        .style(move |_| {
            flat_surface(p.bg_tint_solid, 6.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.14),
                width: 1.0,
                radius: 6.0.into(),
            })
        })
        .into()
}

/// Compact in-file Find & Replace bar (`Ctrl+F` / `Ctrl+H`).
pub fn view_find_replace_bar<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let ed = &app.editor;
    let (ink1, ink2, ink3) = (rgba(p.ink_1), rgba(p.ink_2), rgba(p.ink_3));
    let (brand, brand_deep) = (rgba(p.brand), rgba(p.brand_deep));

    let counter = if let Some(err) = &ed.find_error {
        err.chars().take(18).collect()
    } else if ed.find_query.is_empty() {
        "输入查找".to_string()
    } else if ed.find_matches.is_empty() {
        "0 / 0".to_string()
    } else {
        format!("{} / {}", ed.find_current + 1, ed.find_matches.len())
    };

    let find_row = row![
        button(
            text(if ed.replace_open { "▾" } else { "▸" })
                .size(11.0)
                .color(ink3),
        )
        .padding([3, 5])
        .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
        .on_press(Message::Editor(EditorMessage::OpenFind {
            with_replace: !ed.replace_open,
        })),
        text_input("文件内查找…", &ed.find_query)
            .size(11.5)
            .padding([4, 7])
            .font(mono_font())
            .style(borderless_input(p))
            .on_input(|v| Message::Editor(EditorMessage::FindQueryChanged(v)))
            .on_submit(Message::Editor(EditorMessage::FindStep(1))),
        text(counter)
            .size(10.5)
            .font(mono_font())
            .color(if ed.find_matches.is_empty() && !ed.find_query.is_empty() {
                rgba(p.coral)
            } else {
                ink3
            })
            .wrapping(text::Wrapping::None),
        button(
            text("Aa")
                .size(10.5)
                .font(if ed.find_case_sensitive { semibold_font() } else { mono_font() })
                .color(if ed.find_case_sensitive { brand_deep } else { ink3 }),
        )
        .padding([3, 6])
        .style(flat_button(
            if ed.find_case_sensitive { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            5.0.into(),
        ))
        .on_press(Message::Editor(EditorMessage::ToggleFindCase)),
        button(
            text("Ab")
                .size(10.5)
                .font(if ed.find_whole_word { semibold_font() } else { mono_font() })
                .color(if ed.find_whole_word { brand_deep } else { ink3 }),
        )
        .padding([3, 6])
        .style(flat_button(
            if ed.find_whole_word { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            5.0.into(),
        ))
        .on_press(Message::Editor(EditorMessage::ToggleFindWholeWord)),
        button(
            text(".*")
                .size(10.5)
                .font(if ed.find_regex { semibold_font() } else { mono_font() })
                .color(if ed.find_regex { brand_deep } else { ink3 }),
        )
        .padding([3, 6])
        .style(flat_button(
            if ed.find_regex { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            5.0.into(),
        ))
        .on_press(Message::Editor(EditorMessage::ToggleFindRegex)),
        button(ui_icon(UiIcon::ArrowUp, 11.5, ink2))
            .padding([4, 6])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::FindStep(-1))),
        button(ui_icon(UiIcon::ArrowDown, 11.5, ink2))
            .padding([4, 6])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::FindStep(1))),
        button(ui_icon(UiIcon::Close, 11.5, ink3))
            .padding(4)
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::CloseFind)),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut stack = column![find_row].spacing(5).width(Length::Fill);
    if ed.replace_open {
        let replace_row = row![
            space().width(Length::Fixed(18.0)),
            text_input("替换为…", &ed.replace_query)
                .size(11.5)
                .padding([4, 7])
                .font(mono_font())
                .style(borderless_input(p))
                .on_input(|v| Message::Editor(EditorMessage::ReplaceQueryChanged(v)))
                .on_submit(Message::Editor(EditorMessage::ReplaceCurrent)),
            button(
                text("替换")
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([4, 8])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::ReplaceCurrent)),
            button(
                text("全部替换")
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(p.brand_ink),
            )
            .padding([4, 8])
            .style(flat_button(brand, brand_deep, p.brand_ink, 5.0.into()))
            .on_press(Message::Editor(EditorMessage::ReplaceAll)),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        stack = stack.push(replace_row);
    }

    container(stack)
        .padding([6, 8])
        .width(Length::Fill)
        .style(move |_| {
            flat_surface(p.bg_paper, 8.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.26),
                width: 1.0,
                radius: 8.0.into(),
            })
        })
        .into()
}

/// Compact Go-to-Line bar (`Ctrl+G`).
pub fn view_goto_line_bar<'a>(app: &'a AppRuntime, total_lines: usize, p: Palette) -> Element<'a, Message> {
    let (ink1, ink3, brand, brand_deep) =
        (rgba(p.ink_1), rgba(p.ink_3), rgba(p.brand), rgba(p.brand_deep));
    container(
        row![
            text(format!("跳转到行号 (1..{total_lines})"))
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text_input("输入行号后按 Enter…", &app.editor.goto_line_draft)
                .size(11.5)
                .padding([4, 8])
                .font(mono_font())
                .width(Length::Fixed(140.0))
                .style(borderless_input(p))
                .on_input(|v| Message::Editor(EditorMessage::GotoLineDraftChanged(v)))
                .on_submit(Message::Editor(EditorMessage::GotoLineConfirm)),
            button(
                text("跳转")
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(p.brand_ink),
            )
            .padding([4, 9])
            .style(flat_button(brand, brand_deep, p.brand_ink, 6.0.into()))
            .on_press(Message::Editor(EditorMessage::GotoLineConfirm)),
            space::horizontal(),
            button(ui_icon(UiIcon::Close, 11.5, ink3))
                .padding(4)
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
                .on_press(Message::Editor(EditorMessage::CloseGotoLine)),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([5, 8])
    .width(Length::Fill)
    .style(move |_| {
        flat_surface(p.bg_paper, 8.0.into()).border(Border {
            color: brand.scale_alpha(0.35),
            width: 1.0,
            radius: 8.0.into(),
        })
    })
    .into()
}

/// Non-blocking banner shown when a dirty tab was modified externally (e.g. by Agent or git).
pub fn view_disk_conflict_banner<'a>(tab: &'a OpenPreviewTab, p: Palette) -> Option<Element<'a, Message>> {
    tab.disk_conflict.as_ref()?;
    let (ink1, brand, brand_deep, ochre) = (
        rgba(p.ink_1),
        rgba(p.brand),
        rgba(p.brand_deep),
        rgba(p.ochre),
    );
    let id = tab.id.clone();
    Some(
        container(
            row![
                leaf_dot(6.0, ochre),
                text("磁盘文件已被外部或 Agent 更新，当前标签页存在未保存修改")
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                button(
                    text("采用磁盘版本")
                        .size(10.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(p.brand_ink),
                )
                .padding([3, 8])
                .style(flat_button(brand, brand_deep, p.brand_ink, 5.0.into()))
                .on_press(Message::Editor(EditorMessage::ReloadTabFromDisk(id.clone()))),
                button(
                    text("保留本地修改")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                )
                .padding([3, 8])
                .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, 5.0.into()))
                .on_press(Message::Editor(EditorMessage::DismissDiskConflict(id))),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding([5, 10])
        .width(Length::Fill)
        .style(move |_| {
            flat_surface(p.bg_tint_solid, 6.0.into()).border(Border {
                color: ochre.scale_alpha(0.45),
                width: 1.0,
                radius: 6.0.into(),
            })
        })
        .into(),
    )
}

/// Vanilla VS Code-style single-row bottom status bar:
/// Left: Git branch · Problems (⊗ E ⚠ W) · LSP status
/// Right: Ln/Col/Multi-cursor · Indent · UTF-8 · LF/CRLF · Language · Wrap · Command Palette
pub fn view_status_bar<'a>(
    app: &'a AppRuntime,
    tab: &'a OpenPreviewTab,
    p: Palette,
) -> Element<'a, Message> {
    let (ink1, ink2, ink3) = (rgba(p.ink_1), rgba(p.ink_2), rgba(p.ink_3));
    let (brand, brand_deep) = (rgba(p.brand), rgba(p.brand_deep));
    let pos = tab.code.cursor_pos();
    let cursor_count = tab.code.selections().len();
    let selected_chars = tab.code.selections().total_selected_chars(tab.code.buffer());
    let lang = language_label(&tab.path);
    let eol = tab.code.line_ending().label();
    let indent_label = tab.code.indent().label();

    let cursor_label = if cursor_count > 1 {
        format!("行 {}, 列 {} ({cursor_count} 光标)", pos.line + 1, pos.col + 1)
    } else if selected_chars > 0 {
        format!("行 {}, 列 {} (已选 {selected_chars})", pos.line + 1, pos.col + 1)
    } else {
        format!("行 {}, 列 {}", pos.line + 1, pos.col + 1)
    };

    let (err_count, warn_count) = app.editor.diagnostic_counts();
    let diag_color = if err_count > 0 {
        rgba(p.coral)
    } else if warn_count > 0 {
        rgba(p.ochre)
    } else {
        ink2
    };

    let active_kind = LspServerKind::from_path(&tab.path);
    let active_lsp_status = active_kind.and_then(|k| app.editor.lsp_status.get(&k));
    let (lsp_dot, lsp_label) = match active_lsp_status {
        Some(LspServerStatus::Ready(bin)) => (brand, bin.clone()),
        Some(LspServerStatus::Starting(bin)) => (rgba(p.ochre), format!("启动中 {bin}")),
        Some(LspServerStatus::Unavailable(bin)) => {
            let short = bin.split('（').next().unwrap_or(bin).trim();
            (ink3, format!("未装 {short}"))
        }
        Some(LspServerStatus::Error(_)) => (rgba(p.coral), "LSP 异常".into()),
        _ => match active_kind {
            Some(k) => (ink3, k.display_name().to_owned()),
            None => (ink3, String::new()),
        },
    };

    let pill = |label: String, active: bool, fg: Color, msg: Message| {
        button(
            text(label)
                .size(10.5)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { fg }),
        )
        .padding([2, 6])
        .style(flat_button(
            if active { p.brand_soft } else { Color::TRANSPARENT },
            p.bg_tint_hover,
            ink1,
            4.0.into(),
        ))
        .on_press(msg)
    };

    let mut left = row![].spacing(4).align_y(Alignment::Center);
    if let Some(branch) = app
        .editor
        .git_branch
        .as_deref()
        .or_else(|| app.git.snapshot.as_ref().map(|s| s.branch.as_str()))
        .filter(|b| !b.is_empty() && *b != "—")
    {
        left = left.push(
            button(
                text(format!("⎇ {branch}"))
                    .size(10.5)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink2),
            )
            .padding([2, 6])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 4.0.into()))
            .on_press(Message::SelectDock(crate::state::ActiveDock::Git)),
        );
    }
    left = left.push(pill(
        format!("⊗ {err_count} ⚠ {warn_count}"),
        app.editor.bottom_panel_open && app.editor.bottom_tab == EditorBottomTab::Problems,
        diag_color,
        Message::Editor(EditorMessage::ToggleBottomPanel(Some(EditorBottomTab::Problems))),
    ));
    left = left.push(pill(
        ">_ 终端".into(),
        app.editor.bottom_panel_open && app.editor.bottom_tab == EditorBottomTab::Terminal,
        ink2,
        Message::Editor(EditorMessage::ToggleBottomPanel(Some(EditorBottomTab::Terminal))),
    ));
    if !lsp_label.is_empty() {
        let lsp_error = matches!(active_lsp_status, Some(LspServerStatus::Error(_)));
        let lsp_unavailable = matches!(active_lsp_status, Some(LspServerStatus::Unavailable(_)));
        let lsp_msg = if lsp_error || lsp_unavailable {
            Message::Editor(EditorMessage::ToggleBottomPanel(Some(EditorBottomTab::Output)))
        } else {
            Message::Editor(EditorMessage::LspRestart)
        };
        left = left.push(
            button(
                row![
                    leaf_dot(5.0, lsp_dot),
                    text(lsp_label)
                        .size(10.2)
                        .font(mono_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(if lsp_error { rgba(p.coral) } else if lsp_unavailable { ink3 } else { ink2 }),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([2, 6])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 4.0.into()))
            .on_press(lsp_msg),
        );
    }

    let mut right = row![
        pill(
            cursor_label,
            cursor_count > 1,
            ink2,
            Message::Editor(EditorMessage::OpenGotoLine),
        ),
        pill(
            indent_label,
            false,
            ink2,
            Message::Editor(EditorMessage::CycleIndentSpec),
        ),
        text("UTF-8")
            .size(10.2)
            .font(mono_font())
            .color(ink3)
            .wrapping(text::Wrapping::None),
        pill(
            eol.to_owned(),
            false,
            ink2,
            Message::Editor(EditorMessage::ToggleLineEnding),
        ),
        text(lang)
            .size(10.5)
            .font(semibold_font())
            .color(ink2)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    if app.editor.auto_save {
        right = right.push(pill(
            "自动保存".into(),
            true,
            brand_deep,
            Message::Editor(EditorMessage::ToggleAutoSave),
        ));
    }
    right = right.push(pill(
        if app.editor.word_wrap { "折行".into() } else { "不折行".into() },
        app.editor.word_wrap,
        ink3,
        Message::Editor(EditorMessage::ToggleWordWrap),
    ));

    container(
        row![left, space::horizontal(), right]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([3, 6])
    .width(Length::Fill)
    .height(Length::Fixed(24.0))
    .align_y(Alignment::Center)
    .style(move |_| {
        flat_surface(p.bg_tint_solid, 6.0.into()).border(Border {
            color: rgba(p.ink_4).scale_alpha(0.14),
            width: 1.0,
            radius: 6.0.into(),
        })
    })
    .into()
}

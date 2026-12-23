//! Workspace files and the optional observer. Changes live inside individual file tabs.

use crate::icons::{UiIcon, material_file_icon, ui_icon};
use crate::kernel::{strip_verbatim_prefix, workspace_basename};
use crate::markdown_view::{MarkdownMedia, render_markdown};
use crate::state::*;
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::editor::view_unavailable_preview;
use crate::views::{
    bold_font, mono_font, semibold_font, ui_font,
};
use crate::widgets::leaf_dot;
use crate::workspace_columns::{MIN_CENTER_LAYOUT, MIN_INSPECTOR_WIDTH, MIN_SIDEBAR_WIDTH};
use iced::widget::{
    Id, button, column, container, image, mouse_area, row, space, svg, text,
};
use iced::{Alignment, Border, Color, ContentFit, Element, Length, Padding};

use super::observer::view_observer_body;

pub use crate::code_editor::LINE_HEIGHT as PREVIEW_CODE_LINE_HEIGHT;

pub fn preview_code_scroll_id() -> Id {
    Id::new("right_preview_code_scroll")
}

fn is_markdown_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".mdx")
}

fn truncate_tab_label(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        name.to_string()
    } else {
        let mut s: String = name.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

// =========================================================================
// T13 & T14 · REACT-ALIGNED `CodexRightPanel` (`预览 | 变更`) + `FilePreviewPane`
// =========================================================================

pub fn view_right_inspector<'a>(
    app: &'a AppRuntime,
    terminal: &'a qa_terminal::TerminalManager,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);

    let ws = app.active_session_workspace();
    let project_name = if ws.trim().is_empty() {
        "工作区".to_string()
    } else {
        workspace_basename(&ws)
    };

    let mut mode_row = row![].spacing(2);
    if app.observer_enabled_for_active() {
        mode_row = mode_row.push(inspector_command("文件", Message::SelectInspectorTab(InspectorTab::Preview), p));
        let obs_active = app.inspector_tab == InspectorTab::Observer;
        let has_sug = app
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
        let dot_c = if has_sug {
            rgba(p.ochre)
        } else {
            brand
        };
        mode_row = mode_row.push(
            button(
                row![
                    leaf_dot(5.5, dot_c),
                    text("观察者")
                        .size(11.5)
                        .font(if obs_active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if obs_active { ink1 } else { ink3 }),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 10])
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_hover,
                ink1,
                7.0.into(),
            ))
            .on_press(Message::SelectInspectorTab(InspectorTab::Observer)),
        );
    }

    let header = container(
        row![
            row![
                ui_icon(UiIcon::Folder, 14.5, ink2),
                text(project_name)
                    .size(12.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            ]
            .spacing(7)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            mode_row,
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
                7.0.into(),
            ))
            .on_press(Message::ToggleRightPanel),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(44.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 14]))
    .align_y(Alignment::Center);

    let effective_tab = if app.inspector_tab == InspectorTab::Observer
        && !app.observer_enabled_for_active()
    {
        InspectorTab::Preview
    } else {
        app.inspector_tab
    };

    let body: Element<'a, Message> = match effective_tab {
        InspectorTab::Observer => view_observer_body(app, p, cache),
        InspectorTab::Preview => view_preview(app, terminal, p, cache, app.workspace_columns().right.max(MIN_INSPECTOR_WIDTH)),
    };

    let body_wrap = container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, 12]);

    container(
        column![header, body_wrap]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill),
    )
        .width(Length::Fixed(app.workspace_columns().right.max(MIN_INSPECTOR_WIDTH)))
        .height(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
        .into()
}

fn view_preview<'a>(
    app: &'a AppRuntime,
    terminal: &'a qa_terminal::TerminalManager,
    p: Palette,
    cache: &MacTextCache,
    panel_width: f32,
) -> Element<'a, Message> {
    let (ink1, ink2, ink3) = (rgba(p.ink_1), rgba(p.ink_2), rgba(p.ink_3));
    let (brand, brand_deep) = (rgba(p.brand), rgba(p.brand_deep));
    let active_tab = app.active_preview_tab();
    let mut col = column![].spacing(8).width(Length::Fill).height(Length::Fill);

    // 1. VS Code-style single-row Tab Bar (preview italic, duplicate disambiguation,
    // middle-click close, right-click context menu, and compact right-end controls)
    if !app.open_preview_tabs.is_empty() {
        let mut base_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for t in &app.open_preview_tabs {
            *base_counts.entry(workspace_basename(&t.path)).or_insert(0) += 1;
        }
        let mut tabs_row = row![].spacing(2).align_y(Alignment::Center);
        for (idx, tab) in app.open_preview_tabs.iter().enumerate() {
            let is_active = idx == app.active_preview_idx;
            let base = workspace_basename(&tab.path);
            let dup = base_counts.get(&base).copied().unwrap_or(0) > 1;
            let label = truncate_tab_label(&base, 18);
            let tab_font = if tab.is_preview {
                iced::Font {
                    style: iced::font::Style::Italic,
                    ..if is_active { semibold_font() } else { ui_font() }
                }
            } else if is_active {
                semibold_font()
            } else {
                ui_font()
            };
            let mut pill_row = row![
                material_file_icon(&tab.path, 15.0),
                text(label)
                    .size(11.5)
                    .font(tab_font)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if is_active { ink1 } else { ink2 }),
            ]
            .spacing(5)
            .align_y(Alignment::Center);

            if dup && let Some((parent, _)) = tab.path.rsplit_once('/') {
                let short_parent = parent.rsplit('/').next().unwrap_or(parent);
                pill_row = pill_row.push(
                    text(short_parent)
                        .size(10.0)
                        .font(mono_font())
                        .wrapping(text::Wrapping::None)
                        .color(ink3),
                );
            }

            if tab.dirty {
                pill_row = pill_row.push(leaf_dot(5.5, rgba(p.ochre)));
            }

            let select_btn = button(pill_row)
                .padding([5, 7])
                .style(flat_button(
                    Color::TRANSPARENT,
                    Color::TRANSPARENT,
                    ink1,
                    6.0.into(),
                ))
                .on_press(Message::SelectPreviewTab(idx));

            let close_btn = button(
                container(ui_icon(UiIcon::Close, 10.5, ink3))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(18.0))
            .height(Length::Fixed(18.0))
            .padding(0)
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_hover,
                ink2,
                999.0.into(),
            ))
            .on_press(Message::ClosePreviewTab(idx));

            let tab_pill = mouse_area(
                container(
                    row![select_btn, close_btn]
                        .spacing(2)
                        .align_y(Alignment::Center),
                )
                .padding(Padding {
                    top: 1.0,
                    right: 5.0,
                    bottom: 1.0,
                    left: 2.0,
                })
                .style(move |_| {
                    let fill = if is_active { p.bg_tint_solid } else { Color::TRANSPARENT };
                    flat_surface(fill, 6.0.into()).border(Border {
                        color: if is_active {
                            rgba(p.brand).scale_alpha(0.35)
                        } else {
                            Color::TRANSPARENT
                        },
                        width: if is_active { 1.0 } else { 0.0 },
                        radius: 6.0.into(),
                    })
                }),
            )
            .on_middle_press(Message::ClosePreviewTab(idx))
            .on_right_press(Message::Editor(EditorMessage::OpenTabContextMenu(idx)))
            .on_double_click(Message::Editor(EditorMessage::PinTab(idx)));

            tabs_row = tabs_row.push(tab_pill);
        }

        let tabs_scroll = paper_scroll_x(
            tabs_row.padding(Padding {
                bottom: 2.0,
                ..Padding::ZERO
            }),
            p,
        )
        .width(Length::Fill);

        if app.editor_overview {
            let mut right_actions = row![].spacing(4).align_y(Alignment::Center);
            if let Some(tab) = active_tab
                && !tab.is_image
                && tab.doc.as_ref().is_some_and(|d| !d.binary)
            {
                if tab.dirty || tab.saving {
                    right_actions = right_actions.push(
                        button(
                            text(if tab.saving { "保存中…" } else { "保存" })
                                .size(10.5)
                                .font(bold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(p.brand_ink),
                        )
                        .padding([3, 9])
                        .style(flat_button(brand, brand_deep, p.brand_ink, 6.0.into()))
                        .on_press(Message::PreviewSaveActiveFile),
                    );
                }
                if is_markdown_path(&tab.path) {
                    right_actions = right_actions.push(
                        button(
                            text(if tab.markdown_source { "预览" } else { "源码" })
                                .size(10.5)
                                .font(semibold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        )
                        .padding([3, 7])
                        .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
                        .on_press(Message::TogglePreviewMarkdown),
                    );
                }
                right_actions = right_actions.push(
                    button(
                        text(if app.editor.split_open { "单栏" } else { "分屏" })
                            .size(10.5)
                            .font(if app.editor.split_open { semibold_font() } else { ui_font() })
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(if app.editor.split_open { brand_deep } else { ink2 }),
                    )
                    .padding([3, 7])
                    .style(flat_button(
                        if app.editor.split_open { p.brand_soft } else { Color::TRANSPARENT },
                        p.bg_tint_hover,
                        ink1,
                        5.0.into(),
                    ))
                    .on_press(Message::Editor(EditorMessage::ToggleSplitView)),
                );
            }
            right_actions = right_actions.push(
                button(
                    text("⌘")
                        .size(11.5)
                        .font(mono_font())
                        .color(ink2),
                )
                .padding([3, 7])
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
                .on_press(Message::Editor(EditorMessage::OpenCommandPalette)),
            );
            col = col.push(
                row![tabs_scroll, right_actions]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            );
        } else {
            col = col.push(tabs_scroll);
        }
    }

    let exploring = app.editor.right_show_explorer && !app.editor_overview;
    if !exploring && let Some(tab) = active_tab && let Some(diff) = tab.visible_diff() {
        return col
            .push(crate::views::editor::view_breadcrumbs(&tab.path, p))
            .push(super::file_diff::view_diff(diff, p))
            .into();
    }

    // In side-inspector mode, keep compact file toolbar; in full Editor Mode (Vanilla VS Code),
    // top chrome is strictly 2 layers (Tab Bar + Breadcrumbs) with zero redundant button rows!
    if !app.editor_overview {
    let mut toolbar = row![].spacing(5).align_y(Alignment::Center);
    if active_tab.is_some() {
        let tree_on = app.editor.right_show_explorer;
        toolbar = toolbar.push(
            button(
                row![
                    ui_icon(UiIcon::Folder, 12.0, if tree_on { brand_deep } else { ink2 }),
                    text("文件树")
                        .size(10.5)
                        .font(if tree_on { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(if tree_on { brand_deep } else { ink2 }),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 8])
            .style(flat_button(
                if tree_on { p.brand_soft } else { p.bg_paper },
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::Editor(EditorMessage::ToggleRightExplorer)),
        );
    }
    if let Some(tab) = active_tab
        && !app.editor.right_show_explorer
    {
        if tab.is_image {
            toolbar = toolbar.push(
                container(text(truncate_tab_label(&tab.path, 24)).size(11).font(mono_font())
                    .wrapping(text::Wrapping::None).color(ink2)).width(Length::Fill).clip(true),
            );
        } else {
            toolbar = toolbar.push(space::horizontal());
        }
        if let Some((start, end)) = tab.highlight_lines {
            let loc = if start == end {
                format!("L{start}")
            } else {
                format!("L{start}-{end}")
            };
            toolbar = toolbar.push(
                container(
                    text(loc)
                        .size(10.0)
                        .font(mono_font())
                        .wrapping(text::Wrapping::None)
                        .color(brand_deep),
                )
                .padding([2, 6])
                .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
            );
        }

        if !tab.is_image && tab.doc.as_ref().is_some_and(|d| !d.binary) {
            if is_markdown_path(&tab.path) {
                toolbar = toolbar.push(
                    button(
                        text(if tab.markdown_source {
                            "渲染"
                        } else {
                            "编辑源码"
                        })
                        .size(10.5)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    )
                    .padding([3, 8])
                    .style(flat_button(
                        p.bg_paper,
                        p.bg_tint_hover,
                        ink1,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::TogglePreviewMarkdown),
                );
            }

            toolbar = toolbar.push(
                button(
                    container(ui_icon(UiIcon::Search, 12.0, if app.editor.find_open { brand_deep } else { ink2 }))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                )
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .padding(0)
                .style(flat_button(
                    if app.editor.find_open { p.brand_soft } else { p.bg_paper },
                    p.bg_tint_hover,
                    ink1,
                    7.0.into(),
                ))
                .on_press(Message::Editor(EditorMessage::OpenFind { with_replace: false })),
            );

            if tab.dirty || tab.saving {
                toolbar = toolbar.push(
                    button(
                        text(if tab.saving { "保存中…" } else { "保存" })
                            .size(10.5)
                            .font(bold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(p.brand_ink),
                    )
                    .padding([3, 10])
                    .style(flat_button(
                        brand,
                        brand_deep,
                        p.brand_ink,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::PreviewSaveActiveFile),
                );
            }
        }

        if !tab.is_image {
            let tab_dl_source = crate::kernel::DownloadAssetSource::WorkspaceFile {
                workspace_root: app.active_session_workspace(),
                task_id: app.active_task_id.clone(),
                path: tab.path.clone(),
                suggested_name: Some(workspace_basename(&tab.path)),
            };
            toolbar = toolbar.push(
                button(
                    row![
                        ui_icon(UiIcon::Download, 11.5, brand_deep),
                        text("下载")
                            .size(10.5)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([3, 8])
                .style(flat_button(
                    Color::TRANSPARENT,
                    p.bg_tint_hover,
                    brand_deep,
                    capsule_cut_radius(),
                ))
                .on_press(Message::DownloadAsset(tab_dl_source)),
            );
        }

        toolbar = toolbar.push(
            button(
                container(ui_icon(UiIcon::Copy, 12.0, ink2))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(flat_button(
                p.bg_paper,
                p.bg_tint_hover,
                ink1,
                7.0.into(),
            ))
            .on_press(Message::CopyToClipboard(
                tab.path.clone(),
                "已复制文件路径".into(),
            )),
        );

        toolbar = toolbar.push(
            button(
                text("刷新")
                    .size(10.5)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([3, 8])
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::RefreshActivePreviewTab),
        );
    } else {
        toolbar = toolbar.push(
            text("工作区文件")
                .size(12.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        );
        toolbar = toolbar.push(space::horizontal());
    }
    if !app.editor_overview {
        toolbar = toolbar.push(
            button(
                text("编辑器模式")
                    .size(10.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([3, 9])
            .style(flat_button(
                Color::TRANSPARENT,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::ToggleEditorOverview),
        );
    }
    if panel_width < 425.0 && active_tab.is_some() {
        // Keep every command reachable even at the minimum inspector width.
        col = col.push(paper_scroll_x(toolbar.width(Length::Shrink), p).width(Length::Fill));
    } else {
        col = col.push(toolbar);
    }
    }

    if !exploring && let Some(tab) = active_tab.filter(|tab| !tab.is_image) {
        let mut path = row![container(crate::views::editor::view_breadcrumbs(&tab.path, p))
            .width(Length::Fill).clip(true)].spacing(4).align_y(Alignment::Center);
        if tab.diff.is_some() || tab.latest_change(&app.cached_changes).is_some() {
            path = path.push(inspector_command("显示更改", Message::ToggleEditorChanges, p));
        }
        col = col.push(path);
    }

    // Preview body
    if let Some(tab) = active_tab
        && !(app.editor.right_show_explorer && !app.editor_overview)
    {
        if tab.is_image {
            let img_stage: Element<'a, Message> = if let Some(img_path) = &tab.image_path {
                let lb_item = LightboxItem {
                    title: workspace_basename(&tab.path),
                    subtitle: tab.path.clone(),
                    path: img_path.clone(),
                    task_id: app.active_task_id.clone(),
                };
                let img_el: Element<'a, Message> = if tab.is_svg {
                    svg(svg::Handle::from_path(img_path))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(ContentFit::Contain)
                        .into()
                } else {
                    image(image::Handle::from_path(img_path))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(ContentFit::Contain)
                        .into()
                };
                let img_el = crate::views::ui::image_menu::local(img_el, &lb_item);
                let mut action_row = row![space::horizontal()]
                    .spacing(8)
                    .align_y(Alignment::Center);
                if tab.is_svg {
                    let design_path = strip_verbatim_prefix(&img_path.to_string_lossy())
                        .replace('\\', "/");
                    action_row = action_row.push(
                        button(
                            text("在绘图工作台打开")
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([5, 11])
                        .style(flat_button(
                            Color::TRANSPARENT,
                            p.bg_tint_hover,
                            brand_deep,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::Design(DesignMessage::Enter(Some(design_path)))),
                    );
                }
                action_row = action_row.push(
                    button(
                        text("在灯箱中放大")
                            .size(11.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    )
                    .padding([5, 12])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_hover,
                        brand_deep,
                        6.0.into(),
                    ))
                    .on_press(Message::OpenLightbox {
                        items: vec![lb_item],
                        index: 0,
                    }),
                );
                column![
                    img_el,
                    action_row,
                ]
                .spacing(6).padding(Padding { bottom: 10.0, ..Padding::ZERO })
                .height(Length::Fill)
                .into()
            } else {
                view_unavailable_preview(tab, p)
            };
            col = col.push(img_stage);
        } else if tab.loading {
            col = col.push(
                container(
                    text("正在读取文件…")
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .width(Length::Fill)
                .height(Length::FillPortion(7))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            );
        } else if tab.error.is_some() || tab.doc.as_ref().is_none_or(|doc| doc.binary) {
            col = col.push(view_unavailable_preview(tab, p));
        } else if let Some(doc) = &tab.doc {
            if is_markdown_path(&tab.path) && !tab.markdown_source {
                let md_el = render_markdown(
                    &tab.code.text(),
                    (panel_width - 40.0).max(180.0),
                    p,
                    cache,
                    MarkdownMedia { workspace: &app.active_session_workspace(), document: Some(&tab.path), visual_cache: None, task_id: None },
                    |code| Message::CopyToClipboard(code, "已复制代码".into()),
                    Message::OpenLink,
                );
                col = col.push(
                    container(paper_scroll(md_el, p).width(Length::Fill).height(Length::Fill))
                    .padding([4, 6])
                        .width(Length::Fill)
                        .height(Length::FillPortion(7)),
                );
        } else {
            let count = tab.code.line_count().max(1);
            let editable = doc.editable && !doc.binary && !doc.truncated;
            let code_widget = crate::views::editor::view_code_editor_pane(
                tab,
                EditorPaneFocus::Primary,
                app,
                p,
                editable,
            );

            let mut editor_pane = column![]
                .spacing(5)
                .width(Length::Fill)
                .height(Length::Fill);
            if let Some(conflict) = crate::views::editor::view_disk_conflict_banner(tab, p) {
                editor_pane = editor_pane.push(conflict);
            }
            if app.editor.find_open {
                editor_pane = editor_pane.push(crate::views::editor::view_find_replace_bar(app, p));
            }
            if app.editor.goto_line_open {
                editor_pane = editor_pane.push(crate::views::editor::view_goto_line_bar(app, count, p));
            }
            if let Some(hover) = crate::views::editor::view_lsp_hover_card(app, p) {
                editor_pane = editor_pane.push(hover);
            }
            if let Some(comp) = crate::views::editor::view_lsp_completion_card(app, p) {
                editor_pane = editor_pane.push(comp);
            }
            let main_code_stage: Element<'a, Message> = if app.editor_overview && app.editor.split_open {
                let half_w = (panel_width * 0.48).max(200.0);
                let mut split_row = row![
                    container(code_widget)
                        .clip(true)
                        .width(Length::FillPortion(1))
                        .height(Length::Fill),
                ]
                .spacing(8)
                .width(Length::Fill)
                .height(Length::Fill);
                if let Some(secondary) =
                    crate::views::editor::view_split_secondary_pane(app, p, half_w)
                {
                    split_row = split_row.push(secondary);
                }
                split_row.into()
            } else {
                container(code_widget)
                    .clip(true)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            };
            editor_pane = editor_pane.push(main_code_stage);
            if let Some(bottom) = crate::views::editor::view_editor_bottom_panel(app, terminal, p) {
                editor_pane = editor_pane.push(bottom);
            }
            editor_pane = editor_pane.push(crate::views::editor::view_status_bar(app, tab, p));
            col = col.push(editor_pane);
        }
        }
    } else if app.editor_overview {
        col = col.push(
            container(
                column![
                    ui_icon(UiIcon::Folder, 24.0, ink3),
                    text("从左侧文件树选择文件，或按 Ctrl+P 快速打开")
                        .size(12.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    row![
                        button(
                            text("快速打开文件 (Ctrl+P)")
                                .size(11.5)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(p.brand_ink),
                        )
                        .padding([6, 14])
                        .style(flat_button(brand, brand_deep, p.brand_ink, capsule_cut_radius()))
                        .on_press(Message::Editor(EditorMessage::OpenQuickOpen)),
                        inspector_command(
                            "全局搜索 (Ctrl+Shift+F)",
                            Message::Editor(EditorMessage::SetSidebarTab(EditorSidebarTab::Search)),
                            p,
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        );
    } else {
        col = col.push(crate::views::editor::view_explorer_panel(app, p, true));
    }
    col.into()
}

pub(super) fn inspector_command<'a>(label: &'static str, message: Message, p: Palette) -> Element<'a, Message> {
    button(text(label).size(11.0).shaping(text::Shaping::Advanced).color(rgba(p.ink_2)))
        .padding([4, 8]).style(flat_button(p.bg_paper, p.bg_tint_hover, rgba(p.ink_1), 6.0.into()))
        .on_press(message).into()
}

pub fn view_editor_overview<'a>(
    app: &'a AppRuntime,
    terminal: &'a qa_terminal::TerminalManager,
    p: Palette,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    let width = app.workspace_columns().center.max(MIN_CENTER_LAYOUT);
    let body = view_preview(app, terminal, p, cache, width);
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 8.0,
            right: 10.0,
            bottom: 8.0,
            left: 10.0,
        })
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
        .into()
}

pub fn view_editor_explorer(app: &AppRuntime, p: Palette) -> Element<'_, Message> {
    container(crate::views::editor::view_explorer_panel(app, p, true))
        .padding(Padding {
            top: 10.0,
            right: 8.0,
            bottom: 10.0,
            left: 10.0,
        })
        .width(Length::Fixed(app.workspace_columns().left.max(MIN_SIDEBAR_WIDTH)))
        .height(Length::Fill)
        .clip(true)
        .style(move |_| {
            flat_surface(p.bg_paper, 0.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.14),
                width: 0.0,
                radius: 0.0.into(),
            })
        })
        .into()
}

// =========================================================================
// G03 (T17) · SHARED COMPANION `CodeChatDock` (Git / SSH / Office / Plugins)

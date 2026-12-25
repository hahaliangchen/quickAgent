//! Single-row 44px serene warm-paper top header bar and clean File / Export popover overlays
//! aligned with QuickAgent's minimalist main-page aesthetic.

use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use qa_3d_core::Edit;

use super::edit;
use super::icons::{
    CORAL_ACCENT, ToolIcon, ceramic_icon_btn, primary_emerald_btn, raised_ceramic_surface,
    segment_btn, tool_svg,
};
use crate::icons::material_studio_icon;
use crate::office::studio_back_button;
use crate::state::{
    AppRuntime, Message, ProjectAction, Studio3DMessage, Studio3DTopMenu, Studio3DWorkspace,
};
use crate::theme::{Palette, flat_button, flat_surface, rgba};
use crate::views::{semibold_font, ui_font};

/// Clean single-row 44px Studio3D header:
/// Left: `< 创作台` + soft-ceramic `studio3d.png` badge + doc title & dirty dot + `文件 ▾`
/// Center: segmented workspace switcher (`建模 | 节点 | 动画`)
/// Right: undo / redo + panel toggles + single emerald CTA `导出 / 渲染 ▾`
pub(super) fn view_top_header<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    let doc_title = st
        .project
        .path
        .as_ref()
        .and_then(|path| path.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.chars().take(28).collect::<String>())
        .unwrap_or_else(|| st.scene.title.clone());

    let mut doc_row = row![
        material_studio_icon("studio3d", 20.0),
        text(doc_title)
            .size(12.6)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    if st.dirty() {
        doc_row = doc_row.push(
            container(space().width(Length::Fixed(6.5)).height(Length::Fixed(6.5)))
                .style(|_| flat_surface(CORAL_ACCENT, 4.0.into())),
        );
    }

    let file_open = st.open_menu == Some(Studio3DTopMenu::File);
    let file_btn = button(
        row![
            text("文件")
                .size(11.4)
                .font(if file_open { semibold_font() } else { ui_font() })
                .shaping(text::Shaping::Advanced)
                .color(if file_open { ink1 } else { ink2 }),
            tool_svg(ToolIcon::ChevronDown, 12.0, if file_open { ink1 } else { ink3 }),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([5, 9])
    .style(move |t, s| {
        let bg = if file_open { p.bg_paper } else { p.bg_tint_panel };
        let mut style = flat_button(bg, p.bg_tint_hover, ink1, 7.0.into())(t, s);
        if file_open {
            style.border = Border {
                color: rgba(p.ink_4).scale_alpha(0.32),
                width: 1.0,
                radius: 7.0.into(),
            };
        }
        style
    })
    .on_press(Message::Studio3D(Studio3DMessage::ToggleTopMenu(Some(
        Studio3DTopMenu::File,
    ))));

    let left_group = row![
        studio_back_button(p, Message::Studio3D(Studio3DMessage::BackToHub)),
        doc_row,
        file_btn,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    // Center workspace segmented switcher (`建模 | 节点 | 动画`)
    let workspace_tabs = container(
        row![
            segment_btn(
                "建模",
                st.workspace == Studio3DWorkspace::Modeling,
                p,
                Message::Studio3D(Studio3DMessage::SetWorkspace(Studio3DWorkspace::Modeling)),
            ),
            segment_btn(
                "节点",
                st.workspace == Studio3DWorkspace::Nodes,
                p,
                Message::Studio3D(Studio3DMessage::SetWorkspace(Studio3DWorkspace::Nodes)),
            ),
            segment_btn(
                "动画",
                st.workspace == Studio3DWorkspace::Animation,
                p,
                Message::Studio3D(Studio3DMessage::SetWorkspace(Studio3DWorkspace::Animation)),
            ),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding(3)
    .style(move |_| flat_surface(p.bg_tint_panel, 9.0.into()));

    // Right group: Undo / Redo + Panel toggles + Single Emerald CTA
    let export_label = if st.exporting_png || st.offline_rendering {
        "渲染中…"
    } else {
        "导出 / 渲染"
    };
    let right_group = row![
        ceramic_icon_btn(
            ToolIcon::Undo,
            "撤销 (Ctrl+Z)",
            false,
            false,
            28.0,
            p,
            edit(Edit::Undo {}),
        ),
        ceramic_icon_btn(
            ToolIcon::Redo,
            "重做 (Ctrl+Y)",
            false,
            false,
            28.0,
            p,
            edit(Edit::Redo {}),
        ),
        container(space().width(Length::Fixed(1.0)).height(Length::Fixed(16.0)))
            .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.32), 0.0.into())),
        ceramic_icon_btn(
            ToolIcon::PanelLeft,
            "显示/收起大纲与资产",
            st.show_outliner,
            false,
            28.0,
            p,
            Message::Studio3D(Studio3DMessage::ToggleOutliner),
        ),
        ceramic_icon_btn(
            ToolIcon::PanelRight,
            "显示/收起属性检查器",
            st.show_inspector,
            false,
            28.0,
            p,
            Message::Studio3D(Studio3DMessage::ToggleInspector),
        ),
        primary_emerald_btn(
            export_label,
            p,
            Message::Studio3D(Studio3DMessage::ToggleTopMenu(Some(
                Studio3DTopMenu::Export,
            ))),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    container(
        row![
            left_group,
            space::horizontal(),
            workspace_tabs,
            space::horizontal(),
            right_group,
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([7, 14])
    .width(Length::Fill)
    .style(move |_| {
        flat_surface(p.bg_paper, 0.0.into()).border(Border {
            color: rgba(p.ink_4).scale_alpha(0.18),
            width: 0.0,
            radius: 0.0.into(),
        })
    })
    .into()
}

fn menu_item<'a>(
    label: &'a str,
    badge: &'a str,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    button(
        row![
            text(label)
                .size(11.6)
                .font(if active { semibold_font() } else { ui_font() })
                .shaping(text::Shaping::Advanced)
                .color(if active { CORAL_ACCENT } else { ink1 }),
            space::horizontal(),
            text(badge)
                .size(10.2)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .style(flat_button(
        Color::TRANSPARENT,
        p.bg_tint_hover,
        ink1,
        7.0.into(),
    ))
    .on_press(msg)
    .into()
}

fn menu_divider<'a>(p: Palette) -> Element<'a, Message> {
    container(space().width(Length::Fill).height(Length::Fixed(1.0)))
        .padding([3, 4])
        .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.20), 0.0.into()))
        .into()
}

/// Popover menu overlay rendered above the workspace body when `st.open_menu` is `Some(_)`.
pub(super) fn view_top_menu_overlay<'a>(
    app: &'a AppRuntime,
    menu: Studio3DTopMenu,
    p: Palette,
) -> Element<'a, Message> {
    let st = &app.studio3d;
    let project_action = |action| Message::Studio3D(Studio3DMessage::Project(action));
    let dismiss = Message::Studio3D(Studio3DMessage::ToggleTopMenu(None));
    let ink3 = rgba(p.ink_3);

    let card: Element<'a, Message> = match menu {
        Studio3DTopMenu::File => {
            let mut items = column![
                menu_item("打开工程…", ".q3d", false, p, project_action(ProjectAction::Open)),
                menu_item(
                    if st.dirty() { "保存工程 *" } else { "保存工程" },
                    "Ctrl+S",
                    st.dirty(),
                    p,
                    project_action(ProjectAction::Save),
                ),
                menu_item("另存为…", ".q3d", false, p, project_action(ProjectAction::SaveAs)),
                menu_divider(p),
                text("  场景预设")
                    .size(10.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                menu_item(
                    "工位实验室",
                    if st.active_preset == "workstation" { "当前" } else { "" },
                    st.active_preset == "workstation",
                    p,
                    Message::Studio3D(Studio3DMessage::LoadPreset("workstation".into())),
                ),
                menu_item(
                    "默认立方体",
                    if st.active_preset == "default_cube" { "当前" } else { "" },
                    st.active_preset == "default_cube",
                    p,
                    Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())),
                ),
                menu_item(
                    "新建空白场景",
                    "清空",
                    false,
                    p,
                    edit(Edit::NewScene {
                        title: Some("空白 3D 场景".into()),
                    }),
                ),
                menu_divider(p),
                menu_item(
                    "导入外部模型…",
                    ".glb/.obj",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::ImportAssetPick),
                ),
            ]
            .spacing(2)
            .width(Length::Fixed(218.0));

            if !st.project.previous.is_empty() {
                items = items.push(menu_divider(p)).push(menu_item(
                    "恢复上次自动草稿",
                    "恢复",
                    true,
                    p,
                    project_action(ProjectAction::Recover),
                ));
            }
            container(items)
                .padding(6)
                .style(move |_| raised_ceramic_surface(p, 11.0))
                .into()
        }
        Studio3DTopMenu::Export => {
            let items = column![
                menu_item(
                    if st.exporting_png { "正在渲染 PNG…" } else { "导出高清 PNG" },
                    "所见即所得",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::ExportPng),
                ),
                menu_item(
                    if st.offline_rendering { "路径追踪中…" } else { "离线路径追踪渲染" },
                    "最高 4K / EXR",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::RenderOffline),
                ),
                menu_divider(p),
                menu_item(
                    "导出 GLB 模型",
                    ".glb",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::ExportGlb),
                ),
                menu_item(
                    "导出 OBJ / MTL",
                    ".obj",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::ExportObj),
                ),
                menu_divider(p),
                menu_item(
                    "保存视口快照",
                    "单视图",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::Capture {
                        multi: false,
                        selection_only: false,
                    }),
                ),
                menu_item(
                    "导出四视图快照",
                    "2×2",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::Capture {
                        multi: true,
                        selection_only: false,
                    }),
                ),
            ]
            .spacing(2)
            .width(Length::Fixed(232.0));
            container(items)
                .padding(6)
                .style(move |_| raised_ceramic_surface(p, 11.0))
                .into()
        }
    };

    // Transparent full-area click-away backdrop + positioned popover
    let backdrop = button(space().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(0)
        .style(|_, _| button::Style {
            background: None,
            ..Default::default()
        })
        .on_press(dismiss);

    let positioned = match menu {
        Studio3DTopMenu::File => container(card)
            .padding(Padding {
                top: 4.0,
                left: 196.0,
                right: 0.0,
                bottom: 0.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start),
        Studio3DTopMenu::Export => container(card)
            .padding(Padding {
                top: 4.0,
                left: 0.0,
                right: 14.0,
                bottom: 0.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start),
    };

    iced::widget::stack![backdrop, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

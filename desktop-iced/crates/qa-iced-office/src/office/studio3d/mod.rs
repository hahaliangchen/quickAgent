//! Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`) — QuickAgent warm-paper & soft-ceramic
//! 3D workstation with single-row header, floating viewport tool islands, soft-ceramic primitives,
//! visual local asset browser, interactive node graph editor, and multi-track animation timeline.

mod asset_browser;
mod chrome;
mod elements;
mod gizmo;
mod icons;
mod inspector;
mod navigation;
mod node_editor;
mod orientation_cube;
mod timeline;
mod viewport;

use iced::widget::{button, column, container, row, space, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Shadow, Vector};
use qa_3d_core::{Edit, Pivot, PrimitiveKind};

use icons::{
    CORAL_ACCENT, CeramicPrimitive, ToolIcon, ceramic_primitive_icon, paper_card, segment_btn,
    subtle_pill, tool_svg,
};
use crate::state::{AppRuntime, LeftSidebarTab, Message, Studio3DMessage};
use crate::theme::{Palette, flat_button, flat_surface, paper_scroll, rgba};
use crate::views::{semibold_font, ui_font};

fn edit(command: Edit) -> Message {
    Message::Studio3D(Studio3DMessage::Edit(command))
}

/// Calm ceramic pill shared across sub-panels (no bright mint-green flood).
pub(super) fn toolbar_pill<'a>(
    label: &'a str,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    subtle_pill(label, active, p, msg)
}

fn primitive_tile<'a>(
    icon: CeramicPrimitive,
    label: &'a str,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    button(
        column![
            ceramic_primitive_icon(icon, 32.0),
            text(label)
                .size(10.6)
                .font(ui_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        ]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([8, 4])
    .style(move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(iced::Background::Color(if hovered {
                p.bg_tint_hover
            } else {
                p.bg_paper
            })),
            text_color: ink1,
            border: Border {
                color: if hovered {
                    CORAL_ACCENT.scale_alpha(0.36)
                } else {
                    rgba(p.ink_4).scale_alpha(0.22)
                },
                width: 1.0,
                radius: 10.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.12, 0.10, 0.08, 0.05),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 4.0,
            },
            ..Default::default()
        }
    })
    .on_press(msg)
    .into()
}

fn view_outliner<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    // 2×3 Soft-Ceramic 3D Primitive Grid (path-traced porcelain PNGs)
    let create_grid = column![
        row![
            primitive_tile(
                CeramicPrimitive::Cube,
                "立方体",
                p,
                edit(Edit::Add { kind: PrimitiveKind::Cube, position: None }),
            ),
            primitive_tile(
                CeramicPrimitive::Sphere,
                "球体",
                p,
                edit(Edit::Add { kind: PrimitiveKind::Sphere, position: None }),
            ),
            primitive_tile(
                CeramicPrimitive::Cylinder,
                "圆柱",
                p,
                edit(Edit::Add { kind: PrimitiveKind::Cylinder, position: None }),
            ),
        ]
        .spacing(6)
        .width(Length::Fill),
        row![
            primitive_tile(
                CeramicPrimitive::Torus,
                "圆环",
                p,
                edit(Edit::Add { kind: PrimitiveKind::Torus, position: None }),
            ),
            primitive_tile(
                CeramicPrimitive::Plane,
                "平面",
                p,
                edit(Edit::Add { kind: PrimitiveKind::Plane, position: None }),
            ),
            primitive_tile(
                CeramicPrimitive::Curve,
                "曲线",
                p,
                edit(Edit::AddCurve { curve: Default::default() }),
            ),
        ]
        .spacing(6)
        .width(Length::Fill),
        row![
            subtle_pill(
                "+ 旋压器皿",
                false,
                p,
                edit(Edit::AddLathe {
                    profile: None,
                    segments: None,
                    position: None,
                }),
            ),
            subtle_pill(
                "+ 圆锥",
                false,
                p,
                edit(Edit::Add {
                    kind: PrimitiveKind::Cone,
                    position: None,
                }),
            ),
        ]
        .spacing(6)
        .width(Length::Fill),
    ]
    .spacing(6)
    .width(Length::Fill);

    // Clean hierarchical Scene Outliner tree
    let mut tree = column![].spacing(2).width(Length::Fill);
    let mut collapsed_depth = None;
    for branch in st.scene.tree_rows() {
        if collapsed_depth.is_some_and(|depth| branch.depth > depth) {
            continue;
        }
        let node = branch.node;
        let folded = branch.has_children && st.collapsed.contains(&node.id);
        collapsed_depth = folded.then_some(branch.depth);
        let inset = Length::Fixed(branch.depth.min(5) as f32 * 10.0);
        let toggle: Element<'a, Message> = if branch.has_children {
            button(text(if folded { "▸" } else { "▾" }).size(10.5).color(ink3))
                .padding([4, 3])
                .width(Length::Fixed(16.0))
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink2, 4.0.into()))
                .on_press(Message::Studio3D(Studio3DMessage::ToggleBranch(node.id)))
                .into()
        } else {
            space::horizontal().width(Length::Fixed(14.0)).into()
        };
        let selected = st.scene.is_selected(node.id);
        let row_bg = if selected { p.bg_tint_panel } else { Color::TRANSPARENT };
        let fg = if selected {
            ink1
        } else if branch.visible {
            ink2
        } else {
            ink3
        };
        let item = row![
            space::horizontal().width(inset),
            toggle,
            button(
                row![
                    text(if st.scene.selected_id == Some(node.id) {
                        "●"
                    } else if selected {
                        "◆"
                    } else if node.is_group {
                        "▢"
                    } else {
                        "◦"
                    })
                    .size(9.5)
                    .color(if selected { CORAL_ACCENT } else { ink3 }),
                    text(&node.name)
                        .size(11.3)
                        .font(if selected { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(fg),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 6])
            .style(flat_button(row_bg, p.bg_tint_hover, fg, 7.0.into()))
            .on_press(edit(if st.extend_selection {
                Edit::ToggleSelect { id: node.id }
            } else {
                Edit::Select { id: node.id }
            })),
            button(tool_svg(
                if node.visible { ToolIcon::Eye } else { ToolIcon::EyeOff },
                13.5,
                if node.visible { ink3 } else { rgba(p.ink_4) },
            ))
            .padding([4, 5])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink2, 5.0.into()))
            .on_press(edit(Edit::SetVisible {
                id: node.id,
                visible: !node.visible,
            })),
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        tree = tree.push(item);
    }

    let outliner_card = container(
        column![
            row![
                text(format!("场景层级 ({})", st.scene.nodes.len()))
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                text(format!("已选 {}", st.scene.selected_ids().count()))
                    .size(10.0)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .align_y(Alignment::Center),
            paper_scroll(tree, p)
                .width(Length::Fill)
                .height(Length::Fill),
            // Compact quiet hierarchy controls at bottom of tree
            container(space().width(Length::Fill).height(Length::Fixed(1.0)))
                .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.18), 0.0.into())),
            row![
                subtle_pill("全选", false, p, edit(Edit::SelectAll {})),
                subtle_pill("成组", false, p, edit(Edit::Group {})),
                subtle_pill("解组", false, p, edit(Edit::Ungroup {})),
                subtle_pill(
                    if st.scene.pivot == Pivot::Common { "公心" } else { "自心" },
                    st.scene.pivot == Pivot::Common,
                    p,
                    edit(Edit::SetPivot {
                        pivot: if st.scene.pivot == Pivot::Common {
                            Pivot::Individual
                        } else {
                            Pivot::Common
                        },
                    }),
                ),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        ]
        .spacing(7)
        .height(Length::Fill),
    )
    .padding(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| paper_card(p, 11.0));

    // Top full-width segmented switcher (`大纲 | 资产`)
    let tabs = container(
        row![
            container(segment_btn(
                "大纲",
                st.left_tab == LeftSidebarTab::Outliner,
                p,
                Message::Studio3D(Studio3DMessage::SetLeftTab(LeftSidebarTab::Outliner)),
            ))
            .width(Length::Fill)
            .align_x(Alignment::Center),
            container(segment_btn(
                "资产",
                st.left_tab == LeftSidebarTab::Assets,
                p,
                Message::Studio3D(Studio3DMessage::SetLeftTab(LeftSidebarTab::Assets)),
            ))
            .width(Length::Fill)
            .align_x(Alignment::Center),
        ]
        .spacing(2)
        .width(Length::Fill),
    )
    .padding(3)
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_panel, 9.0.into()));

    let panel_body: Element<'a, Message> = match st.left_tab {
        LeftSidebarTab::Outliner => column![create_grid, outliner_card]
            .spacing(8)
            .height(Length::Fill)
            .into(),
        LeftSidebarTab::Assets => asset_browser::view_asset_browser(app, p),
    };

    container(column![tabs, panel_body].spacing(8).height(Length::Fill))
        .width(Length::Fixed(228.0))
        .height(Length::Fill)
        .padding([8, 8])
        .style(move |_| flat_surface(p.bg_paper, 12.0.into()))
        .into()
}

pub fn view_studio3d<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let top_bar = chrome::view_top_header(app, p);

    // ── Center Stage: Dominant 3D Viewport + optional Node Editor + Collapsible Timeline ──
    let mut center_col = column![viewport::view_studio3d_viewport(app, p)]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill);
    if st.node_editor_open {
        center_col = center_col.push(node_editor::view_node_editor(app, p));
    }
    if st.timeline_expanded {
        center_col = center_col.push(timeline::view_timeline_bar(app, p));
    } else {
        center_col = center_col.push(timeline::view_timeline_strip(app, p));
    }

    let mut body_row = row![].spacing(8).width(Length::Fill).height(Length::Fill);
    if st.show_outliner {
        body_row = body_row.push(view_outliner(app, p));
    }
    body_row = body_row.push(center_col);
    if st.show_inspector {
        body_row = body_row.push(inspector::view_studio3d_inspector(app, p));
    }

    let mut workspace_col = column![];
    if let Some((fmt, warnings)) = &st.pending_export_bake {
        let fmt_label = match fmt {
            crate::state::ExportMeshFormat::Glb => "GLB",
            crate::state::ExportMeshFormat::Obj => "OBJ",
        };
        let detail = warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "包含程序化节点或共享实例".into());
        let bake_bar = container(
            row![
                text(format!(
                    "导出 {fmt_label} 需烘焙 {} 项程序化节点/共享实例（{detail}）",
                    warnings.len()
                ))
                .size(11.0)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(Color::from_rgb8(146, 64, 14)),
                space::horizontal(),
                subtle_pill(
                    "确认烘焙并导出",
                    true,
                    p,
                    Message::Studio3D(Studio3DMessage::ConfirmExportBake),
                ),
                subtle_pill(
                    "取消",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::CancelExportBake),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([6, 14])
        .width(Length::Fill)
        .style(|_| flat_surface(Color::from_rgba8(245, 158, 11, 0.14), 0.0.into()));
        workspace_col = workspace_col.push(bake_bar);
    }

    let body_base: Element<'a, Message> = workspace_col
        .push(
            container(body_row)
                .padding([6, 10])
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    let body_with_popovers: Element<'a, Message> = if let Some(menu) = st.open_menu {
        stack![body_base, chrome::view_top_menu_overlay(app, menu, p)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        body_base
    };

    container(
        column![
            top_bar,
            container(space().width(Length::Fill).height(Length::Fixed(1.0)))
                .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.18), 0.0.into())),
            body_with_popovers,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_panel, 0.0.into()))
    .into()
}

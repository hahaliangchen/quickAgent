//! Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`) — Blender-inspired viewport, Outliner,
//! primitive creator, PBR Material & Lighting Inspector, and `.glb` / `.obj` asset I/O.

mod inspector;
mod viewport;

use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};
use qa_3d_core::{PrimitiveKind, ShadingMode};

use super::studio_back_button;
use crate::icons::material_studio_icon;
use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, flat_button, flat_surface, paper_scroll, rgba};
use crate::views::{semibold_font, ui_font};

fn toolbar_pill<'a>(label: &'a str, active: bool, p: Palette, msg: Message) -> Element<'a, Message> {
    let bg = if active { p.brand_soft } else { p.bg_tint_panel };
    let hover = if active { p.brand_soft } else { p.bg_tint_hover };
    let fg = if active { rgba(p.brand_deep) } else { rgba(p.ink_1) };
    button(
        text(label)
            .size(11.2)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([5, 9])
    .style(flat_button(bg, hover, fg, 7.0.into()))
    .on_press(msg)
    .into()
}

fn view_outliner<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    // Quick Primitive Creator grid (Blender Shift+A)
    let add_row_1 = row![
        toolbar_pill("+ 立方体", false, p, Message::Studio3D(Studio3DMessage::AddPrimitive(PrimitiveKind::Cube))),
        toolbar_pill("+ 球体", false, p, Message::Studio3D(Studio3DMessage::AddPrimitive(PrimitiveKind::Sphere))),
        toolbar_pill("+ 圆柱", false, p, Message::Studio3D(Studio3DMessage::AddPrimitive(PrimitiveKind::Cylinder))),
    ]
    .spacing(5);
    let add_row_2 = row![
        toolbar_pill("+ 圆锥", false, p, Message::Studio3D(Studio3DMessage::AddPrimitive(PrimitiveKind::Cone))),
        toolbar_pill("+ 圆环", false, p, Message::Studio3D(Studio3DMessage::AddPrimitive(PrimitiveKind::Torus))),
        toolbar_pill("+ 平面", false, p, Message::Studio3D(Studio3DMessage::AddPrimitive(PrimitiveKind::Plane))),
    ]
    .spacing(5);

    let create_card = container(
        column![
            text("添加几何体 · Add Mesh")
                .size(11.2)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            add_row_1,
            add_row_2,
        ]
        .spacing(6),
    )
    .padding(9)
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    // Scene Outliner tree
    let mut tree = column![].spacing(3).width(Length::Fill);
    for node in &st.scene.nodes {
        let selected = st.scene.selected_id == Some(node.id);
        let row_bg = if selected { p.brand_soft } else { Color::TRANSPARENT };
        let row_hover = if selected { p.brand_soft } else { p.bg_tint_hover };
        let fg = if selected {
            rgba(p.brand_deep)
        } else if node.visible {
            ink1
        } else {
            ink3
        };
        let eye_label = if node.visible { "显" } else { "隐" };
        let item = row![
            button(
                row![
                    text(if selected { "● " } else { "◦ " })
                        .size(10.0)
                        .color(if selected { rgba(p.brand_deep) } else { ink3 }),
                    text(&node.name)
                        .size(11.2)
                        .font(if selected { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(fg),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 7])
            .style(flat_button(row_bg, row_hover, fg, 6.0.into()))
            .on_press(Message::Studio3D(Studio3DMessage::SelectNode(Some(node.id)))),
            button(
                text(eye_label)
                    .size(10.0)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(if node.visible { ink2 } else { ink3 }),
            )
            .padding([4, 6])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink2, 5.0.into()))
            .on_press(Message::Studio3D(Studio3DMessage::ToggleNodeVisible(node.id))),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        tree = tree.push(item);
    }

    let outliner_card = container(
        column![
            row![
                text(format!("场景大纲 ({})", st.scene.nodes.len()))
                    .size(11.2)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                text("点选编辑")
                    .size(10.2)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .align_y(Alignment::Center),
            paper_scroll(tree, p)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(6)
        .height(Length::Fill),
    )
    .padding(9)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    container(column![create_card, outliner_card].spacing(8).height(Length::Fill))
        .width(Length::Fixed(236.0))
        .height(Length::Fill)
        .padding([8, 8])
        .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()))
        .into()
}

pub fn view_studio3d<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let shading = st.scene.shading;

    // ── Top 48px Studio Toolbar ───────────────────────────────────────────────
    let top_bar = container(
        row![
            studio_back_button(p, Message::Studio3D(Studio3DMessage::BackToHub)),
            material_studio_icon("studio3d", 20.0),
            text("建模工厂")
                .size(13.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(rgba(p.ink_1)),
            // Scene Presets
            toolbar_pill(
                "工位实验室",
                st.active_preset == "workstation",
                p,
                Message::Studio3D(Studio3DMessage::LoadPreset("workstation".into())),
            ),
            toolbar_pill(
                "默认立方体",
                st.active_preset == "default_cube",
                p,
                Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())),
            ),
            // Shading Modes
            toolbar_pill("线框", shading == ShadingMode::Wireframe, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Wireframe))),
            toolbar_pill("白模", shading == ShadingMode::Clay, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Clay))),
            toolbar_pill("材质", shading == ShadingMode::Material, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Material))),
            toolbar_pill("写实光影", shading == ShadingMode::Rendered, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Rendered))),
            // Camera & Overlays
            toolbar_pill("重置视角", false, p, Message::Studio3D(Studio3DMessage::CameraPreset("hero".into()))),
            toolbar_pill("顶视", false, p, Message::Studio3D(Studio3DMessage::CameraPreset("top".into()))),
            toolbar_pill(
                if st.scene.camera.orthographic { "正交" } else { "透视" },
                st.scene.camera.orthographic,
                p,
                Message::Studio3D(Studio3DMessage::ToggleProjection),
            ),
            toolbar_pill("网格", st.scene.show_grid, p, Message::Studio3D(Studio3DMessage::ToggleGrid)),
            toolbar_pill("坐标轴", st.scene.show_gizmo, p, Message::Studio3D(Studio3DMessage::ToggleGizmo)),
            space::horizontal(),
            // History & Asset I/O
            toolbar_pill("撤销", !st.undo_stack.is_empty(), p, Message::Studio3D(Studio3DMessage::Undo)),
            toolbar_pill("重做", !st.redo_stack.is_empty(), p, Message::Studio3D(Studio3DMessage::Redo)),
            toolbar_pill("导入 .glb/.obj", false, p, Message::Studio3D(Studio3DMessage::ImportAssetPick)),
            toolbar_pill("导出 GLB", false, p, Message::Studio3D(Studio3DMessage::ExportGlb)),
            toolbar_pill(
                if st.exporting_png { "渲染中…" } else { "导出 PNG" },
                true, p, Message::Studio3D(Studio3DMessage::ExportPng),
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // ── 3-Column Studio Body: Outliner | WGPU Viewport | Inspector ────────────
    let mut body_row = row![].spacing(8).width(Length::Fill).height(Length::Fill);
    if st.show_outliner {
        body_row = body_row.push(view_outliner(app, p));
    }
    body_row = body_row.push(viewport::view_studio3d_viewport(app, p));
    if st.show_inspector {
        body_row = body_row.push(inspector::view_studio3d_inspector(app, p));
    }

    column![
        top_bar,
        container(body_row)
            .padding(8)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

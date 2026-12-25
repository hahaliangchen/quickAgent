//! P1-1 & P1-4 Inspector card: Real 3D Surface Texture Brush Controls,
//! Procedural Material/Geometry Nodes Entry, Asset Instance status, and Export Bake Warning.

use super::{
    Message, Palette, Studio3DMessage, Studio3DState, edit, flat_surface, mini_btn, mono_font,
    rgba, section_title, ui_font,
};
use crate::state::{NodeEditorTab, ViewportTool};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length};
use qa_3d_core::{Edit, SceneNode};

pub(super) fn card<'a>(
    st: &'a Studio3DState,
    node: &'a SceneNode,
    p: Palette,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let act = |m| Message::Studio3D(m);

    let mg_label = node
        .material_graph
        .as_deref()
        .map(|g| format!("材质节点：{g}"))
        .unwrap_or_else(|| "材质节点：未绑定".into());
    let gg_label = node
        .geometry_graph
        .as_deref()
        .map(|g| format!("几何节点：{g}"))
        .unwrap_or_else(|| "几何节点：未绑定".into());
    let asset_label = match node.asset_source.as_ref() {
        Some(link) if link.shared => format!("资产实例：{}（共享）", link.asset_id),
        Some(link) => format!("资产副本：{}（独立）", link.asset_id),
        None => "资产来源：场景内建".into(),
    };

    // 3D Surface Texture Brush swatches
    let brush_swatches: &[[f32; 4]] = &[
        [0.90, 0.24, 0.14, 1.0],
        [0.95, 0.72, 0.16, 1.0],
        [0.18, 0.62, 0.36, 1.0],
        [0.16, 0.44, 0.82, 1.0],
        [0.62, 0.26, 0.76, 1.0],
        [0.95, 0.94, 0.91, 1.0],
        [0.15, 0.17, 0.20, 1.0],
        [0.76, 0.56, 0.36, 1.0],
    ];
    let mut swatches = row![].spacing(5).align_y(Alignment::Center);
    for &c in brush_swatches {
        let col = Color::from_rgb(c[0], c[1], c[2]);
        let selected = (st.paint_color[0] - c[0]).abs() < 0.02
            && (st.paint_color[1] - c[1]).abs() < 0.02
            && (st.paint_color[2] - c[2]).abs() < 0.02;
        swatches = swatches.push(
            button(space().width(Length::Fixed(18.0)).height(Length::Fixed(18.0)))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(col.into()),
                    border: Border {
                        color: if selected {
                            Color::from_rgb8(15, 23, 42)
                        } else {
                            Color::from_rgba(0.0, 0.0, 0.0, 0.18)
                        },
                        width: if selected { 2.0 } else { 1.0 },
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                })
                .on_press(act(Studio3DMessage::SetPaintColor(c))),
        );
    }

    let paint_active = st.tool == ViewportTool::TexturePaint;

    let mut body = column![
        section_title("3D 表面纹理画笔 · 自由绘制", p),
        row![
            mini_btn(
                if paint_active { "退出 3D 画笔" } else { "启用 3D 表面画笔" },
                paint_active,
                p,
                act(Studio3DMessage::SetTool(if paint_active {
                    ViewportTool::Orbit
                } else {
                    ViewportTool::TexturePaint
                })),
            ),
        ]
        .spacing(4),
        swatches,
        row![
            text(format!("笔刷半径 {:.3}", st.paint_radius))
                .size(10.3)
                .font(mono_font())
                .color(ink2),
            space::horizontal(),
            mini_btn(
                "−",
                false,
                p,
                act(Studio3DMessage::SetPaintRadius((st.paint_radius - 0.015).clamp(0.01, 0.35))),
            ),
            mini_btn(
                "+",
                false,
                p,
                act(Studio3DMessage::SetPaintRadius((st.paint_radius + 0.015).clamp(0.01, 0.35))),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        row![
            text(format!("笔刷强度 {:.0}%", st.paint_strength * 100.0))
                .size(10.3)
                .font(mono_font())
                .color(ink2),
            space::horizontal(),
            mini_btn(
                "−",
                false,
                p,
                act(Studio3DMessage::SetPaintStrength((st.paint_strength - 0.15).clamp(0.1, 1.0))),
            ),
            mini_btn(
                "+",
                false,
                p,
                act(Studio3DMessage::SetPaintStrength((st.paint_strength + 0.15).clamp(0.1, 1.0))),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        section_title("节点图 / 资产来源", p),
        text(mg_label).size(10.3).font(mono_font()).color(ink2),
        text(gg_label).size(10.3).font(mono_font()).color(ink2),
        text(asset_label)
            .size(10.3)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        row![
            mini_btn(
                "编辑材质节点",
                st.node_editor_open && st.node_editor_tab == NodeEditorTab::Material,
                p,
                act(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Material)),
            ),
            mini_btn(
                "编辑几何节点",
                st.node_editor_open && st.node_editor_tab == NodeEditorTab::Geometry,
                p,
                act(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Geometry)),
            ),
        ]
        .spacing(4),
    ]
    .spacing(5);

    if node.material_graph.is_some() || node.geometry_graph.is_some() {
        let mut detach = row![].spacing(4);
        if node.material_graph.is_some() {
            detach = detach.push(mini_btn(
                "解绑材质节点",
                false,
                p,
                edit(Edit::DetachMaterialGraph {}),
            ));
        }
        if node.geometry_graph.is_some() {
            detach = detach.push(mini_btn(
                "转为独立几何",
                false,
                p,
                edit(Edit::DetachGeometryGraph {}),
            ));
        }
        body = body.push(detach);
    }

    let warnings = st.scene.export_node_warnings();
    if !warnings.is_empty() {
        body = body.push(
            text(format!(
                "提示：{} 项程序化节点/共享实例导出 GLB/OBJ 将请求确认烘焙",
                warnings.len()
            ))
            .size(10.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(Color::from_rgb8(180, 108, 12)),
        );
    }

    container(body)
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
        .into()
}

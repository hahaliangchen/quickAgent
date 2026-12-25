//! Batch 5.2 Inspector card: Procedural Material/Geometry Nodes, Texture Painting,
//! Asset Library Instance link status, and Unsupported-Export Bake Warning.

use super::{
    Message, Palette, Studio3DState, edit, flat_surface, mini_btn, mono_font, rgba, section_title,
    ui_font,
};
use iced::widget::{column, container, row, text};
use iced::{Color, Element, Length};
use qa_3d_core::{Edit, MaterialGraph, MaterialNode, MaterialNodeKind, SceneNode};

pub(super) fn card<'a>(
    st: &'a Studio3DState,
    node: &'a SceneNode,
    p: Palette,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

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

    let sample_noise = MaterialGraph {
        nodes: vec![
            MaterialNode {
                id: 1,
                kind: MaterialNodeKind::Noise {
                    scale: 6.0,
                    detail: 4,
                    color_a: [0.22, 0.34, 0.48],
                    color_b: [0.84, 0.72, 0.56],
                },
            },
            MaterialNode {
                id: 2,
                kind: MaterialNodeKind::BsdfOutput {
                    base_color_node: Some(1),
                    base_color: [0.76, 0.78, 0.80],
                    metallic: 0.05,
                    roughness: 0.42,
                    transmission: 0.0,
                    ior: 1.5,
                    sheen: 0.15,
                },
            },
        ],
    };

    let mut body = column![
        section_title("节点图 / 纹理绘制 / 资产", p),
        text(mg_label).size(10.3).font(mono_font()).color(ink2),
        text(gg_label).size(10.3).font(mono_font()).color(ink2),
        text(asset_label)
            .size(10.3)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        row![
            mini_btn(
                "噪声材质节点",
                node.material_graph.is_some(),
                p,
                edit(Edit::SetMaterialGraph {
                    name: "procedural_noise".into(),
                    graph: sample_noise,
                    resolution: Some(128),
                }),
            ),
            mini_btn(
                "绘笔点绘",
                false,
                p,
                edit(Edit::PaintTexture {
                    uv: [0.5, 0.5],
                    radius: 0.12,
                    color: [0.92, 0.32, 0.14, 1.0],
                    strength: 0.85,
                    resolution: Some(256),
                }),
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
                "提示：{} 项程序化节点/共享实例导出 GLB/OBJ 需确认烘焙",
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

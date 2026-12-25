//! Live mesh topology diagnostics and previewable, undoable local repair controls.

use super::{
    Message, Palette, Studio3DMessage, Studio3DState, edit, flat_surface, mini_btn, mono_font,
    rgba, section_title, ui_font,
};
use iced::widget::{column, container, row, text};
use iced::{Color, Element, Length};
use qa_3d_core::{Edit, RepairOp, SceneNode, diagnose_node};

pub(super) fn card<'a>(
    st: &'a Studio3DState,
    node: &'a SceneNode,
    p: Palette,
) -> Element<'a, Message> {
    let diag = match diagnose_node(node) {
        Ok(d) => d,
        Err(err) => {
            return container(
                column![
                    section_title("拓扑诊断与局部修复", p),
                    text(format!("无法诊断：{err:#}"))
                        .size(10.5)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(Color::from_rgb8(200, 53, 52)),
                ]
                .spacing(6),
            )
            .padding(10)
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
            .into();
        }
    };
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ok_col = Color::from_rgb8(26, 144, 75);
    let warn_col = Color::from_rgb8(204, 118, 22);
    let err_col = Color::from_rgb8(200, 53, 52);

    let healthy = diag.issues.is_empty();
    let status_text = if healthy {
        "水密流形 · 拓扑健康".to_owned()
    } else if diag.non_manifold_edges > 0 || diag.inverted_winding {
        "存在严重拓扑问题 · 建议修复".to_owned()
    } else {
        "存在可局部修复项".to_owned()
    };
    let status_color = if healthy {
        ok_col
    } else if diag.non_manifold_edges > 0 || diag.inverted_winding {
        err_col
    } else {
        warn_col
    };

    let mut body = column![
        section_title("拓扑诊断与局部修复", p),
        text(status_text)
            .size(10.8)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(status_color),
        text(format!(
            "开放边 {} · 非流形 {} · 退化 {} · 非平面 {}",
            diag.open_edges, diag.non_manifold_edges, diag.degenerate_triangles, diag.non_planar_faces
        ))
        .size(10.2)
        .font(mono_font())
        .color(ink2),
        text(format!(
            "UV接缝 {} · 折痕 {} · 法线{}",
            diag.uv_seams,
            diag.sharp_edges,
            if diag.inverted_winding {
                "反向"
            } else {
                "外向"
            }
        ))
        .size(10.2)
        .font(mono_font())
        .color(ink3),
    ]
    .spacing(6);

    for issue in diag.issues.iter().take(3) {
        body = body.push(
            text(format!("• {issue}"))
                .size(10.2)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(warn_col),
        );
    }

    if let Some((pid, preview)) = &st.repair_preview
        && *pid == node.id
    {
        body = body.push(
            text(format!("预览 ({})：{}", preview.op, preview.summary))
                .size(10.4)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(rgba(p.brand_deep)),
        );
    }

    let preview_row = row![
        mini_btn(
            "预览修复",
            st.repair_preview
                .as_ref()
                .is_some_and(|(id, _)| *id == node.id),
            p,
            Message::Studio3D(Studio3DMessage::PreviewRepair(RepairOp::AutoSafe {})),
        ),
        mini_btn(
            "自动修复",
            false,
            p,
            edit(Edit::RepairMesh {
                repair: RepairOp::AutoSafe {},
            }),
        ),
    ]
    .spacing(5);

    let local_row = row![
        mini_btn(
            "整平",
            false,
            p,
            edit(Edit::RepairMesh {
                repair: RepairOp::FlattenNonPlanar {},
            }),
        ),
        mini_btn(
            "封孔",
            false,
            p,
            edit(Edit::RepairMesh {
                repair: RepairOp::FillBoundaryHoles {},
            }),
        ),
        mini_btn(
            "法线",
            false,
            p,
            edit(Edit::RepairMesh {
                repair: RepairOp::RecalculateNormals {},
            }),
        ),
        mini_btn(
            "焊点",
            false,
            p,
            edit(Edit::RepairMesh {
                repair: RepairOp::MergeByDistance { threshold: 1e-4 },
            }),
        ),
    ]
    .spacing(4);

    container(body.push(preview_row).push(local_row))
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
        .into()
}

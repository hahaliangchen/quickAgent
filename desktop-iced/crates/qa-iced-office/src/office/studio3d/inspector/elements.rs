use super::{
    Message, Palette, Studio3DMessage, Studio3DState, edit, mini_btn, rgba, section_title, ui_font,
};
use iced::widget::{column, row, text, text_input};
use iced::{Alignment, Element, Length};
use qa_3d_core::{Axis, Edit, Element as Mode};

pub(super) fn card<'a>(st: &'a Studio3DState, p: Palette) -> Element<'a, Message> {
    let selection = st.scene.mesh_edit.as_ref();
    let mode = selection.map(|m| m.mode);
    let tab = |label, m| mini_btn(label, mode == m, p, edit(Edit::MeshMode { mode: m }));
    let mut body = column![
        row![
            tab("物体", None),
            tab("顶点", Some(Mode::Vertex)),
            tab("边", Some(Mode::Edge)),
            tab("面", Some(Mode::Face))
        ]
        .spacing(5)
    ]
    .spacing(7);
    let Some(m) = selection else {
        return body.into();
    };
    let hint = |s: String| {
        text(s)
            .font(ui_font())
            .size(11)
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_2))
    };
    let t = &m.topology;
    let btn = |label, cmd| mini_btn(label, false, p, edit(cmd));
    let count = t.count(m.mode);
    body = body
        .push(section_title("网格编辑 · 基础网格", p))
        .push(hint(format!(
            "{} 点  /  {} 边  /  {} {}",
            t.positions.len(),
            t.edges.len(),
            t.count(Mode::Face),
            if t.polygonal() {
                "多边形"
            } else {
                "三角面"
            }
        )))
        .push(hint(format!("已选元素 {} / {}", m.ids.len(), count)));
    if let Some(notice) = m.notice.as_deref() {
        body = body.push(
            text(notice)
                .font(ui_font())
                .size(10.6)
                .shaping(text::Shaping::Advanced)
                .color(iced::Color::from_rgb8(204, 118, 22)),
        );
    }
    body = body
        .push(
            row![
                btn(
                    "选全部元素",
                    Edit::SelectElements {
                        ids: (0..count).collect(),
                        extend: false
                    }
                ),
                btn(
                    "清空元素",
                    Edit::SelectElements {
                        ids: vec![],
                        extend: false
                    }
                ),
                tab("退出编辑", None)
            ]
            .spacing(4),
        );
    if !m.ids.is_empty() {
        let mut list = m
            .ids
            .iter()
            .take(6)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        if m.ids.len() > 6 {
            list.push_str(" …");
        }
        body = body.push(hint(format!("ID  {list}")));
    }
    match m.mode {
        Mode::Edge if t.polygonal() => {
            body = body
                .push(
                    row![
                        btn("选四边形带", Edit::SelectStrip {}),
                        btn("标折痕", Edit::SetCrease { enabled: true }),
                        btn("清折痕", Edit::SetCrease { enabled: false })
                    ]
                    .spacing(4),
                )
                .push(
                    row![
                        hint("环切 %".into()),
                        text_input("50", &st.cut_percent)
                            .size(12)
                            .padding(5)
                            .width(Length::Fill)
                            .on_input(|s| Message::Studio3D(Studio3DMessage::CutPercent(s)))
                    ]
                    .spacing(6),
                );
            if let Ok(v) = st.cut_percent.trim().parse::<f32>()
                && (0.1..=99.9).contains(&v)
            {
                body = body.push(btn(
                    "四边形环切",
                    Edit::LoopCut {
                        axis: None,
                        ratio: Some(v / 100.),
                    },
                ));
            }
            body = body
                .push(btn(
                    "选边倒角",
                    Edit::BevelEdges {
                        width: 0.003,
                        segments: 3,
                        profile: 0.5,
                        clamp: true,
                    },
                ))
                .push(hint("替换首个边倒角；宽度与分段可在栈内调整。".into()));
        }
        Mode::Face if t.polygonal() => {
            body = body.push(hint("单选一个多边形面可直接挤出。".into()))
        }
        Mode::Vertex if t.polygonal() => {}
        Mode::Face => {
            body = body.push(
                row![
                    btn("扩选共面区域", Edit::ExpandElements { axis: None }),
                    btn("删除选中面", Edit::DeleteFaces {})
                ]
                .spacing(6),
            )
        }
        Mode::Edge => {
            body = body.push(hint("选一条边，按局部截面选环".into())).push(
                row![
                    btn(
                        "X 环",
                        Edit::ExpandElements {
                            axis: Some(Axis::X)
                        }
                    ),
                    btn(
                        "Y 环",
                        Edit::ExpandElements {
                            axis: Some(Axis::Y)
                        }
                    ),
                    btn(
                        "Z 环",
                        Edit::ExpandElements {
                            axis: Some(Axis::Z)
                        }
                    )
                ]
                .spacing(6),
            );
            body = body.push(
                row![
                    btn("边细分", Edit::SubdivideEdges {}),
                    btn("补面", Edit::FillHole {})
                ]
                .spacing(6),
            );
            body = body.push(hint("补面选一条孔边；环切选一条跨截面的边。".into()));
            body = body.push(
                row![
                    hint("环切位置 (%)".into()),
                    text_input("50", &st.cut_percent)
                        .size(12)
                        .padding(5)
                        .width(Length::Fill)
                        .on_input(|s| Message::Studio3D(Studio3DMessage::CutPercent(s)))
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
            if let Ok(value) = st.cut_percent.trim().parse::<f32>()
                && (0.1..=99.9).contains(&value)
            {
                let cut = |label, axis| {
                    btn(
                        label,
                        Edit::LoopCut {
                            axis,
                            ratio: Some(value / 100.),
                        },
                    )
                };
                body = body.push(
                    row![
                        cut("自动环切", None),
                        cut("X 切", Some(Axis::X)),
                        cut("Y 切", Some(Axis::Y)),
                        cut("Z 切", Some(Axis::Z))
                    ]
                    .spacing(4)
                    .wrap(),
                );
            } else {
                body = body.push(hint("请输入 0.1 到 99.9 之间的百分比".into()));
            }
        }
        Mode::Vertex => {
            body = body
                .push(btn("合并到中心", Edit::MergeVertices {}))
                .push(hint("选中至少两个相连顶点，合并到平均位置。".into()));
        }
    }
    body = body.push(
        row![
            hint("步长 (m)".into()),
            text_input("0.05", &st.mesh_step)
                .size(12)
                .padding(5)
                .width(Length::Fill)
                .on_input(|s| Message::Studio3D(Studio3DMessage::MeshStep(s)))
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    if let Ok(step) = st.mesh_step.trim().parse::<f32>()
        && (0.000001..=10000.).contains(&step)
    {
        let mov = |label, axis: Axis, d| {
            btn(
                label,
                Edit::MoveElements {
                    delta: axis.vector(d * step),
                },
            )
        };
        for (axis, minus, plus) in [
            (Axis::X, "−X", "+X"),
            (Axis::Y, "−Y", "+Y"),
            (Axis::Z, "−Z", "+Z"),
        ] {
            body = body.push(row![mov(minus, axis, -1.), mov(plus, axis, 1.)].spacing(6));
        }
        if m.mode == Mode::Face {
            let mut buttons = row![].spacing(5);
            if !t.polygonal() {
                buttons = buttons.push(btn("面内插", Edit::InsetFaces { distance: step }));
            }
            body = body.push(
                buttons
                    .push(btn("正向挤出", Edit::ExtrudeFaces { distance: step }))
                    .push(btn("反向挤出", Edit::ExtrudeFaces { distance: -step })),
            );
        }
    } else {
        body = body.push(hint("请输入有效的正步长".into()));
    }
    body = body.push(
        row![
            btn("缩小 5%", Edit::ScaleElements { factor: 0.95 }),
            btn("放大 5%", Edit::ScaleElements { factor: 1.05 })
        ]
        .spacing(6),
    );
    if let Some(error) = &st.error {
        body = body.push(
            text(error)
                .size(11)
                .font(ui_font())
                .color(iced::Color::from_rgb8(196, 55, 47)),
        );
    }
    if let Some(node) = st.scene.selected_node()
        && node
            .modifiers
            .iter()
            .any(|i| i.enabled && matches!(i.modifier, qa_3d_core::Modifier::Bevel { .. }))
    {
        body = body.push(hint(
            "倒角仅支持长方体。更改网格结构前，请退出编辑并停用倒角。".into(),
        ));
    }
    body.push(hint(
        "点、边与框选可穿透。拖动轴预览线框，松开提交；内插和挤出使用局部步长。".into(),
    ))
    .into()
}

//! Readouts and placement buttons use the same world-space operations as studio3d.edit.
use super::{edit, mini_btn, section_title};
use crate::state::{Message, Studio3DMessage, Studio3DState};
use crate::theme::{Palette, flat_surface, rgba};
use crate::views::{mono_font, ui_font};
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};
use qa_3d_core::{Anchor, Axis, Edit, Relation, SnapTarget};

pub(super) fn card(st: &Studio3DState, p: Palette) -> Element<'_, Message> {
    let ink = rgba(p.ink_2);
    let active = st.scene.snap_step;
    let target_mode = st.scene.snap_target;
    let mut card = column![section_title("尺寸与吸附 · 世界坐标 (m)", p)].spacing(6);
    if let Ok(m) = st.scene.measure(None) {
        let [x, y, z] = m.size.to_array();
        card = card.push(
            text(format!("X {x:.3}   Y {y:.3}   Z {z:.3}"))
                .font(mono_font())
                .size(10.5)
                .color(ink),
        );
        if let Some(pair) = m.pair {
            let (rel_text, rel_color) = match pair.relation {
                Relation::Separated => ("几何分离", Color::from_rgb8(26, 138, 72)),
                Relation::AabbOverlapOnly => ("仅包围盒重叠 · 表面未接触", Color::from_rgb8(37, 99, 235)),
                Relation::Touching => ("表面贴合", Color::from_rgb8(180, 110, 20)),
                Relation::Intersecting => ("发生穿插！", Color::from_rgb8(198, 45, 45)),
            };
            card = card
                .push(
                    text(format!(
                        "中心距 {:.3} · 包围盒净距 {:.3}",
                        pair.center_distance, pair.box_clearance
                    ))
                    .size(10.5)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink),
                )
                .push(
                    text(format!(
                        "真实表面距 {:.4} m · {rel_text}",
                        pair.surface_distance
                    ))
                    .size(10.5)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(rel_color),
                );
        }
        if m.ids.len() > 1 {
            if let Some(ref_id) = st.scene.transform_target().map(|n| n.id) {
                let snap_to = |label, mode| {
                    mini_btn(
                        label,
                        false,
                        p,
                        edit(Edit::SnapTo {
                            target_id: ref_id,
                            mode,
                            align_normal: false,
                        }),
                    )
                };
                card = card
                    .push(section_title("吸附到最后选中的物体", p))
                    .push(
                        row![
                            snap_to("贴合顶点", SnapTarget::Vertex),
                            snap_to("贴合边", SnapTarget::Edge),
                            snap_to("贴合面", SnapTarget::Face),
                        ]
                        .spacing(4),
                    );
            }
            card = card.push(section_title("对齐到最后选中的物体", p));
            for axis in Axis::ALL {
                let align =
                    |label, anchor| mini_btn(label, false, p, edit(Edit::Align { axis, anchor }));
                card = card.push(
                    row![
                        text(format!("{axis:?}"))
                            .font(mono_font())
                            .size(11)
                            .color(ink),
                        space::horizontal(),
                        align("最小端", Anchor::Min),
                        align("中心", Anchor::Center),
                        align("最大端", Anchor::Max)
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                );
            }
        }
    }
    let set = |label, step| mini_btn(label, active == step, p, edit(Edit::SetSnap { step }));
    let set_target = |t: SnapTarget| {
        mini_btn(
            t.label(),
            target_mode == t,
            p,
            edit(Edit::SetSnapTarget { target: t }),
        )
    };
    let step = if active > 0. { active } else { 0.1 };
    card = card
        .push(
            text("吸附目标 · 拖动与相对位移")
                .size(10.5)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink),
        )
        .push(
            row![
                set_target(SnapTarget::Grid),
                set_target(SnapTarget::Vertex),
                set_target(SnapTarget::Edge),
                set_target(SnapTarget::Face),
            ]
            .spacing(4),
        )
        .push(
            row![
                set("关", 0.),
                set("1 cm", 0.01),
                set("5 cm", 0.05),
                set("10 cm", 0.1)
            ]
            .spacing(4),
        )
        .push(
            row![
                mini_btn("贴地", false, p, edit(Edit::Ground {})),
                mini_btn(
                    "吸附原点",
                    false,
                    p,
                    edit(Edit::SnapGrid { step, axis: None })
                ),
                text(format!("{:.1} cm", step * 100.))
                    .size(10)
                    .font(mono_font())
                    .color(ink)
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .push(
            row![
                mini_btn(
                    "选中快照",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::Capture {
                        multi: false,
                        selection_only: true
                    })
                ),
                mini_btn(
                    "选中四视图",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::Capture {
                        multi: true,
                        selection_only: true
                    })
                )
            ]
            .spacing(5),
        );
    container(card)
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
        .into()
}

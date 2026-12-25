//! Active-object stack. The UI only constructs shared Edit operations.
use super::{
    Axis, Edit, Message, Palette, Studio3DMessage, Studio3DState, edit, flat_surface, mini_btn,
    mono_font, rgba, section_title, ui_font,
};
use Modifier::*;
use iced::widget::{column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};
use qa_3d_core::{Modifier, SceneNode};

fn param<'a>(
    st: &Studio3DState,
    p: Palette,
    index: usize,
    label: &'static str,
    value: f32,
    step: f32,
    make: impl Fn(f32) -> Modifier,
) -> Element<'a, Message> {
    field(st, p, index, label, value, step, |v| Edit::UpdateModifier {
        index,
        modifier: make(v),
    })
}
pub(super) fn field<'a>(
    st: &Studio3DState,
    p: Palette,
    index: usize,
    label: &'static str,
    value: f32,
    step: f32,
    make: impl Fn(f32) -> Edit,
) -> Element<'a, Message> {
    let update = |v| edit(make(v));
    let draft = st
        .modifier_input
        .as_ref()
        .filter(|(i, key, _)| *i == index && *key == label);
    let value_str = draft
        .map(|(_, _, s)| s.clone())
        .unwrap_or_else(|| value.to_string());
    let submit = match value_str.trim().parse::<f32>() {
        Ok(v) if v.is_finite() && (step != 1. || (v.fract() == 0. && v >= 0.)) => update(v),
        _ => Message::Studio3D(Studio3DMessage::InvalidModifierInput),
    };
    let field = text_input("数值", &value_str)
        .font(mono_font())
        .size(11)
        .padding([4, 5])
        .width(Length::Fill)
        .on_input(move |s| {
            Message::Studio3D(Studio3DMessage::ModifierInput(Some((index, label, s))))
        })
        .on_submit(submit.clone());
    let mut line = row![
        text(label)
            .size(10.5)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_2))
            .width(Length::Fixed(70.)),
        field
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if draft.is_some() {
        line = line.push(mini_btn("确定", true, p, submit)).push(mini_btn(
            "取消",
            false,
            p,
            Message::Studio3D(Studio3DMessage::ModifierInput(None)),
        ));
    } else {
        line = line
            .push(mini_btn("−", false, p, update(value - step)))
            .push(mini_btn("+", false, p, update(value + step)));
    }
    line.into()
}

fn axes<'a>(
    axis: Axis,
    index: usize,
    p: Palette,
    make: impl Fn(Axis) -> Modifier,
) -> Element<'a, Message> {
    let mut line = row![
        text("局部轴")
            .size(10.5)
            .font(ui_font())
            .color(rgba(p.ink_2))
            .shaping(text::Shaping::Advanced)
            .width(Length::Fixed(70.))
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    for (a, label) in [(Axis::X, "X"), (Axis::Y, "Y"), (Axis::Z, "Z")] {
        line = line.push(mini_btn(
            label,
            axis == a,
            p,
            edit(Edit::UpdateModifier {
                index,
                modifier: make(a),
            }),
        ));
    }
    line.into()
}

pub(super) fn card<'a>(st: &Studio3DState, node: &SceneNode, p: Palette) -> Element<'a, Message> {
    let add = |modifier: Modifier| {
        mini_btn(
            modifier.label(),
            false,
            p,
            edit(Edit::AddModifier { modifier }),
        )
    };
    let hint = |s: String| {
        text(s)
            .font(ui_font())
            .size(10.5)
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_2))
    };
    let size = node.mesh.aabb.max - node.mesh.aabb.min;
    let gap = (size.x * 1.1).max(0.01);
    let mut body = column![
        section_title("修改器 · 当前物体", p),
        hint(format!(
            "基础 {} 面  →  结果 {} 面",
            node.base_mesh().triangle_count(),
            node.mesh.triangle_count()
        )),
        row![
            add(Bevel {
                width: (size.min_element() * 0.1).clamp(0.00001, 0.003),
                segments: 4
            }),
            add(WeightedNormal { weight: 50. }),
            add(Subdivision { levels: 1 })
        ]
        .spacing(5),
        row![
            add(CatmullClark {
                levels: 1,
                render_levels: None,
                simple: false
            }),
            add(EdgeBevel {
                width: 0.003,
                segments: 3,
                profile: 0.5,
                clamp: true,
                angle: Some(30.)
            })
        ]
        .spacing(5),
        row![
            add(Solidify { thickness: 0.01 }),
            add(Mirror {
                axis: Axis::X,
                offset: node.mesh.aabb.max.x + gap * 0.05
            }),
            add(Array {
                axis: Axis::X,
                count: 3,
                offset: gap
            }),
            add(RadialArray {
                axis: Axis::Y,
                count: 5,
                radius: 0.25,
                angle_deg: 360.0
            })
        ]
        .spacing(5),
        row![
            add(Bend {
                axis: Axis::Y,
                angle_deg: 25.0
            }),
            add(Taper {
                axis: Axis::Y,
                factor: 0.7
            })
        ]
        .spacing(5)
    ]
    .spacing(6);
    for (index, item) in node.modifiers.iter().enumerate() {
        let modifier = item.modifier;
        let mut header = row![
            section_title(modifier.label(), p),
            space::horizontal(),
            mini_btn(
                if item.enabled { "停用" } else { "启用" },
                !item.enabled,
                p,
                edit(Edit::SetModifierEnabled {
                    index,
                    enabled: !item.enabled
                })
            )
        ]
        .spacing(3)
        .align_y(Alignment::Center);
        if index > 0 {
            header = header.push(mini_btn(
                "↑",
                false,
                p,
                edit(Edit::MoveModifier {
                    index,
                    to_index: index - 1,
                }),
            ));
        }
        if index + 1 < node.modifiers.len() {
            header = header.push(mini_btn(
                "↓",
                false,
                p,
                edit(Edit::MoveModifier {
                    index,
                    to_index: index + 1,
                }),
            ));
        }
        header = header.push(mini_btn(
            "移除",
            false,
            p,
            edit(Edit::RemoveModifier { index }),
        ));
        let mut controls = column![header].spacing(4);
        controls = match modifier {
            CatmullClark {
                levels,
                render_levels,
                simple,
            } => controls
                .push(param(
                    st,
                    p,
                    index,
                    "视口级别",
                    levels as f32,
                    1.,
                    |v| CatmullClark {
                        levels: v as u32,
                        render_levels,
                        simple,
                    },
                ))
                .push(param(
                    st,
                    p,
                    index,
                    "出图级别",
                    render_levels.unwrap_or(levels) as f32,
                    1.,
                    |v| CatmullClark {
                        levels,
                        render_levels: Some(v as u32),
                        simple,
                    },
                ))
                .push(mini_btn(
                    if simple { "仅切分" } else { "平滑曲面" },
                    true,
                    p,
                    edit(Edit::UpdateModifier {
                        index,
                        modifier: CatmullClark {
                            levels,
                            render_levels,
                            simple: !simple,
                        },
                    }),
                )),
            EdgeBevel {
                width,
                segments,
                profile,
                clamp,
                angle,
            } => {
                let mut controls = controls
                    .push(param(
                        st,
                        p,
                        index,
                        "宽度 (mm)",
                        width * 1000.,
                        0.5,
                        |v| EdgeBevel {
                            width: v / 1000.,
                            segments,
                            profile,
                            clamp,
                            angle,
                        },
                    ))
                    .push(param(st, p, index, "分段", segments as f32, 1., |v| {
                        EdgeBevel {
                            width,
                            segments: v as u32,
                            profile,
                            clamp,
                            angle,
                        }
                    }))
                    .push(param(st, p, index, "轮廓", profile, 0.05, |v| {
                        EdgeBevel {
                            width,
                            segments,
                            profile: v,
                            clamp,
                            angle,
                        }
                    }));
                if let Some(a) = angle {
                    controls = controls.push(param(st, p, index, "锐角阈值 °", a, 5., |v| {
                        EdgeBevel {
                            width,
                            segments,
                            profile,
                            clamp,
                            angle: Some(v),
                        }
                    }));
                }
                controls.push(mini_btn(
                    "限制重叠",
                    clamp,
                    p,
                    edit(Edit::UpdateModifier {
                        index,
                        modifier: EdgeBevel {
                            width,
                            segments,
                            profile,
                            clamp: !clamp,
                            angle,
                        },
                    }),
                ))
            }
            Bevel { width, segments } => controls
                .push(param(
                    st,
                    p,
                    index,
                    "宽度 (mm)",
                    width * 1000.,
                    0.5,
                    |v| Bevel {
                        width: v / 1000.,
                        segments,
                    },
                ))
                .push(param(st, p, index, "分段", segments as f32, 1., |v| {
                    Bevel {
                        width,
                        segments: v as u32,
                    }
                })),
            WeightedNormal { weight } => {
                controls.push(param(st, p, index, "权重 (%)", weight, 5., |weight| {
                    WeightedNormal { weight }
                }))
            }
            Subdivision { levels } => {
                controls.push(param(st, p, index, "Loop 级别", levels as f32, 1., |v| {
                    Subdivision { levels: v as u32 }
                }))
            }
            Solidify { thickness } => controls.push(param(
                st,
                p,
                index,
                "厚度 (mm)",
                thickness * 1000.,
                0.5,
                |v| Solidify {
                    thickness: v / 1000.,
                },
            )),
            Mirror { axis, offset } => controls
                .push(axes(axis, index, p, |axis| Mirror { axis, offset }))
                .push(param(st, p, index, "平面 (m)", offset, 0.05, |offset| {
                    Mirror { axis, offset }
                })),
            Array {
                axis,
                offset,
                count,
            } => controls
                .push(axes(axis, index, p, |axis| Array {
                    axis,
                    offset,
                    count,
                }))
                .push(param(st, p, index, "数量", count as f32, 1., |v| Array {
                    axis,
                    offset,
                    count: v as u32,
                }))
                .push(param(st, p, index, "步距 (m)", offset, 0.05, |offset| {
                    Array {
                        axis,
                        offset,
                        count,
                    }
                })),
            RadialArray {
                axis,
                count,
                radius,
                angle_deg,
            } => controls
                .push(axes(axis, index, p, |axis| RadialArray {
                    axis,
                    count,
                    radius,
                    angle_deg,
                }))
                .push(param(st, p, index, "数量", count as f32, 1., |v| RadialArray {
                    axis,
                    count: v as u32,
                    radius,
                    angle_deg,
                }))
                .push(param(st, p, index, "半径 (m)", radius, 0.02, |radius| RadialArray {
                    axis,
                    count,
                    radius,
                    angle_deg,
                }))
                .push(param(st, p, index, "总角 (°)", angle_deg, 15., |angle_deg| RadialArray {
                    axis,
                    count,
                    radius,
                    angle_deg,
                })),
            Bend { axis, angle_deg } => controls
                .push(axes(axis, index, p, |axis| Bend { axis, angle_deg }))
                .push(param(st, p, index, "弯曲角 (°)", angle_deg, 10., |angle_deg| Bend {
                    axis,
                    angle_deg,
                })),
            Taper { axis, factor } => controls
                .push(axes(axis, index, p, |axis| Taper { axis, factor }))
                .push(param(st, p, index, "锥化比", factor, 0.1, |factor| Taper {
                    axis,
                    factor,
                })),
        };
        body = body.push(
            container(controls)
                .width(Length::Fill)
                .padding(6)
                .style(move |_| flat_surface(p.bg_tint_panel, 6.0.into())),
        );
    }
    if !node.modifiers.is_empty() {
        body = body.push(
            row![
                mini_btn("应用整个栈", false, p, edit(Edit::ApplyModifiers {})),
                hint("转为网格 · 可撤销".into())
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }
    container(body)
        .width(Length::Fill)
        .padding(9)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
        .into()
}

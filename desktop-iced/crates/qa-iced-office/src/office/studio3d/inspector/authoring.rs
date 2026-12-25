use super::modifiers::field;
use super::{Message, Palette, Studio3DMessage, Studio3DState, edit, mini_btn, section_title};
use iced::{
    Element,
    widget::{column, row},
};
use qa_3d_core::{
    Edit, ParametricPrimitive, SceneNode,
    boolean::BooleanOp,
    curve::{Curve, HandleMode, Profile},
};

pub(super) fn card<'a>(st: &Studio3DState, n: &SceneNode, p: Palette) -> Element<'a, Message> {
    let mut body = column![].spacing(5);
    let button = |name, cmd| mini_btn(name, false, p, edit(cmd));
    if let Some(c) = &n.model.curve {
        body = body.push(path(st, c, p));
    }
    if let Some(prim) = &n.model.primitive {
        body = body.push(primitive_params(st, prim, p));
    }
    if st.scene.secondary_ids.is_empty() {
        if let Some(cage) = &n.model.cage {
            body = body.push(section_title(
                &format!("原生拓扑 · {} 多边形", cage.faces.len()),
                p,
            ));
        }
        let mut line = row![].spacing(5);
        if n.model.cage.is_none() {
            line = line.push(button("转多边形", Edit::Polygonize {}));
        }
        if n.needs_v3() {
            line = line.push(button("烘焙为三角网格", Edit::BakeGeometry {}));
        }
        body = body.push(line);
    }
    let other = if st.scene.secondary_ids.len() == 1 {
        st.scene.secondary_ids.first().copied()
    } else {
        n.model.boolean.map(|b| b.operand)
    };
    if let Some(operand) = other
        && let Some(tool) = st
            .scene
            .nodes
            .iter()
            .find(|v| v.id == operand && !v.is_group)
    {
        let op = |label, operation| {
            mini_btn(
                label,
                n.model
                    .boolean
                    .is_some_and(|b| b.operand == operand && b.operation == operation),
                p,
                edit(Edit::SetBoolean { operand, operation }),
            )
        };
        let label = format!("布尔 · 主体 #{} 与工具 #{}", n.id, operand);
        body = body
            .push(section_title(&label, p))
            .push(
                row![
                    op("差集", BooleanOp::Difference),
                    op("并集", BooleanOp::Union),
                    op("交集", BooleanOp::Intersection)
                ]
                .spacing(6),
            )
            .push(button(
                if tool.visible {
                    "隐藏工具体"
                } else {
                    "显示工具体"
                },
                Edit::SetVisible {
                    id: operand,
                    visible: !tool.visible,
                },
            ));
    }
    if n.model.boolean.is_some() {
        body = body.push(button("解除布尔", Edit::ClearBoolean {}));
    }
    body.into()
}
fn primitive_params<'a>(
    st: &Studio3DState,
    prim: &ParametricPrimitive,
    p: Palette,
) -> Element<'a, Message> {
    let mut body = column![section_title("参数化几何体 · 尺寸与分段", p)].spacing(5);
    let param = |label: &'static str, v: f32, step: f32, f: fn(&mut ParametricPrimitive, f32)| {
        field(st, p, 2000, label, v, step, move |val| {
            let mut next = prim.clone();
            f(&mut next, val);
            Edit::UpdatePrimitive { primitive: next }
        })
    };
    match prim {
        ParametricPrimitive::Box { width, height, depth } => {
            let (width, height, depth) = (*width, *height, *depth);
            body = body
                .push(param("宽 X (m)", width, 0.02, |pr, v| {
                    if let ParametricPrimitive::Box { width, .. } = pr { *width = v; }
                }))
                .push(param("高 Y (m)", height, 0.02, |pr, v| {
                    if let ParametricPrimitive::Box { height, .. } = pr { *height = v; }
                }))
                .push(param("深 Z (m)", depth, 0.02, |pr, v| {
                    if let ParametricPrimitive::Box { depth, .. } = pr { *depth = v; }
                }));
        }
        ParametricPrimitive::Cylinder { radius_top, radius_bottom, height, segments } => {
            let (radius_top, radius_bottom, height, segments) = (*radius_top, *radius_bottom, *height, *segments);
            body = body
                .push(param("顶半径 m", radius_top, 0.01, |pr, v| {
                    if let ParametricPrimitive::Cylinder { radius_top, .. } = pr { *radius_top = v; }
                }))
                .push(param("底半径 m", radius_bottom, 0.01, |pr, v| {
                    if let ParametricPrimitive::Cylinder { radius_bottom, .. } = pr { *radius_bottom = v; }
                }))
                .push(param("高度 (m)", height, 0.02, |pr, v| {
                    if let ParametricPrimitive::Cylinder { height, .. } = pr { *height = v; }
                }))
                .push(param("分段", segments as f32, 1., |pr, v| {
                    if let ParametricPrimitive::Cylinder { segments, .. } = pr { *segments = v as u32; }
                }));
        }
        ParametricPrimitive::Sphere { radius, segments, rings } => {
            let (radius, segments, rings) = (*radius, *segments, *rings);
            body = body
                .push(param("半径 (m)", radius, 0.02, |pr, v| {
                    if let ParametricPrimitive::Sphere { radius, .. } = pr { *radius = v; }
                }))
                .push(param("经度段", segments as f32, 1., |pr, v| {
                    if let ParametricPrimitive::Sphere { segments, .. } = pr { *segments = v as u32; }
                }))
                .push(param("纬度环", rings as f32, 1., |pr, v| {
                    if let ParametricPrimitive::Sphere { rings, .. } = pr { *rings = v as u32; }
                }));
        }
        ParametricPrimitive::Cone { radius, height, segments } => {
            let (radius, height, segments) = (*radius, *height, *segments);
            body = body
                .push(param("底半径 m", radius, 0.02, |pr, v| {
                    if let ParametricPrimitive::Cone { radius, .. } = pr { *radius = v; }
                }))
                .push(param("高度 (m)", height, 0.02, |pr, v| {
                    if let ParametricPrimitive::Cone { height, .. } = pr { *height = v; }
                }))
                .push(param("分段", segments as f32, 1., |pr, v| {
                    if let ParametricPrimitive::Cone { segments, .. } = pr { *segments = v as u32; }
                }));
        }
        ParametricPrimitive::Torus { major_radius, minor_radius, major_segments, minor_segments } => {
            let (major_radius, minor_radius, major_segments, minor_segments) = (*major_radius, *minor_radius, *major_segments, *minor_segments);
            body = body
                .push(param("主半径 m", major_radius, 0.01, |pr, v| {
                    if let ParametricPrimitive::Torus { major_radius, .. } = pr { *major_radius = v; }
                }))
                .push(param("管半径 m", minor_radius, 0.005, |pr, v| {
                    if let ParametricPrimitive::Torus { minor_radius, .. } = pr { *minor_radius = v; }
                }))
                .push(param("主分段", major_segments as f32, 1., |pr, v| {
                    if let ParametricPrimitive::Torus { major_segments, .. } = pr { *major_segments = v as u32; }
                }))
                .push(param("管分段", minor_segments as f32, 1., |pr, v| {
                    if let ParametricPrimitive::Torus { minor_segments, .. } = pr { *minor_segments = v as u32; }
                }));
        }
        ParametricPrimitive::Plane { width, depth, uv_repeat } => {
            let (width, depth, uv_repeat) = (*width, *depth, *uv_repeat);
            body = body
                .push(param("宽 X (m)", width, 0.1, |pr, v| {
                    if let ParametricPrimitive::Plane { width, .. } = pr { *width = v; }
                }))
                .push(param("深 Z (m)", depth, 0.1, |pr, v| {
                    if let ParametricPrimitive::Plane { depth, .. } = pr { *depth = v; }
                }))
                .push(param("UV 重复", uv_repeat, 0.5, |pr, v| {
                    if let ParametricPrimitive::Plane { uv_repeat, .. } = pr { *uv_repeat = v; }
                }));
        }
        ParametricPrimitive::Lathe { profile, segments } => {
            let segments = *segments;
            body = body
                .push(section_title(&format!("旋压轮廓 · {} 点", profile.len()), p))
                .push(param("圆周分段", segments as f32, 4., |pr, v| {
                    if let ParametricPrimitive::Lathe { segments, .. } = pr {
                        *segments = (v.round() as u32).clamp(6, 128);
                    }
                }));
        }
    }
    body.into()
}

fn path<'a>(st: &Studio3DState, c: &Curve, p: Palette) -> Element<'a, Message> {
    let i = st.curve_point.min(c.points.len() - 1);
    let update = |curve| edit(Edit::UpdateCurve { curve });
    let param = |label, v, step, f: fn(&mut Curve, f32)| {
        field(st, p, 1000 + i, label, v, step, |v| {
            let mut next = c.clone();
            f(&mut next, v);
            Edit::UpdateCurve { curve: next }
        })
    };
    let shape = |label, profile| {
        mini_btn(
            label,
            std::mem::discriminant(&c.profile) == std::mem::discriminant(&profile),
            p,
            update(Curve {
                profile,
                ..c.clone()
            }),
        )
    };
    let mut body = column![
        section_title("贝塞尔路径 · 放样", p),
        row![
            shape("圆形", Profile::Circle),
            shape("矩形", Profile::Rectangle { aspect: 0.6 }),
            shape(
                "自定截面",
                Profile::Custom {
                    points: vec![[-1., -1.], [1., -1.], [0., 1.]]
                }
            )
        ]
        .spacing(5),
        row![
            mini_btn(
                "闭环",
                c.closed,
                p,
                update(Curve {
                    closed: !c.closed,
                    ..c.clone()
                })
            ),
            mini_btn(
                "端盖",
                c.caps,
                p,
                update(Curve {
                    caps: !c.caps,
                    ..c.clone()
                })
            )
        ]
        .spacing(5),
        param("半径 mm", c.radius * 1000., 1., |c, v| c.radius =
            v / 1000.),
        param("壁厚 mm", c.wall * 1000., 0.5, |c, v| c.wall = v / 1000.),
        param("容差 mm", c.tolerance * 1000., 0.5, |c, v| c.tolerance =
            v / 1000.),
    ]
    .spacing(5);
    match &c.profile {
        Profile::Circle => {
            body = body.push(param("圆周分段", c.sides as f32, 1., |c, v| {
                c.sides = v as u32
            }))
        }
        Profile::Rectangle { aspect } => {
            body = body.push(param("高宽比", *aspect, 0.1, |c, v| {
                c.profile = Profile::Rectangle { aspect: v }
            }))
        }
        Profile::Custom { points } => {
            let j = st.profile_point.min(points.len() - 1);
            let set = |idx| Message::Studio3D(Studio3DMessage::ProfilePoint(idx));
            let mut extra = points.clone();
            let a = points[j];
            let b = points[(j + 1) % points.len()];
            extra.insert(
                j + 1,
                [
                    (a[0] + b[0]) * 0.5 + (b[1] - a[1]) * 0.1,
                    (a[1] + b[1]) * 0.5 - (b[0] - a[0]) * 0.1,
                ],
            );
            let mut less = points.clone();
            less.remove(j);
            body = body
                .push(section_title(
                    &format!("截面点 {}/{} · 半径倍数", j + 1, points.len()),
                    p,
                ))
                .push(
                    row![
                        mini_btn("上点", false, p, set(j.saturating_sub(1))),
                        mini_btn("下点", false, p, set((j + 1) % points.len())),
                        mini_btn(
                            "加点",
                            false,
                            p,
                            update(Curve {
                                profile: Profile::Custom { points: extra },
                                ..c.clone()
                            })
                        ),
                        mini_btn(
                            "删点",
                            false,
                            p,
                            update(Curve {
                                profile: Profile::Custom { points: less },
                                ..c.clone()
                            })
                        )
                    ]
                    .spacing(4),
                );
            for (d, label) in ["截面 X", "截面 Y"].into_iter().enumerate() {
                body = body.push(field(st, p, 3000 + j, label, a[d], 0.1, |v| {
                    let mut next = points.clone();
                    next[j][d] = v;
                    Edit::UpdateCurve {
                        curve: Curve {
                            profile: Profile::Custom { points: next },
                            ..c.clone()
                        },
                    }
                }));
            }
        }
    }
    let pt = &c.points[i];
    let point = |k| Message::Studio3D(Studio3DMessage::CurvePoint(k));
    let mut extra = c.clone();
    let mut new = pt.clone();
    new.mode = HandleMode::Auto;
    let next = &c.points[(i + 1) % c.points.len()];
    for d in 0..3 {
        new.position[d] = if i + 1 < c.points.len() || c.closed {
            (pt.position[d] + next.position[d]) * 0.5
        } else {
            2. * pt.position[d] - c.points[i - 1].position[d]
        };
    }
    extra.points.insert(i + 1, new);
    let mut fewer = c.clone();
    fewer.points.remove(i);
    let mode = |name, mode| {
        let mut next = c.clone();
        next.points[i].mode = mode;
        mini_btn(name, mode == pt.mode, p, update(next))
    };
    body = body
        .push(section_title(
            &format!("控制点 {}/{} · 局部坐标 (m)", i + 1, c.points.len()),
            p,
        ))
        .push(
            row![
                mini_btn("上一点", false, p, point(i.saturating_sub(1))),
                mini_btn("下一点", false, p, point((i + 1) % c.points.len())),
                mini_btn("插入", false, p, update(extra)),
                mini_btn("移除点", false, p, update(fewer))
            ]
            .spacing(4),
        )
        .push(
            row![
                mode("自动", HandleMode::Auto),
                mode("对齐", HandleMode::Aligned),
                mode("自由", HandleMode::Free)
            ]
            .spacing(4),
        );
    for (k, (label, v)) in [
        "点 X",
        "点 Y",
        "点 Z",
        "半径倍率",
        "扭转 °",
        "左柄 X",
        "左柄 Y",
        "左柄 Z",
        "右柄 X",
        "右柄 Y",
        "右柄 Z",
    ]
    .into_iter()
    .zip(
        pt.position
            .into_iter()
            .chain([pt.scale, pt.tilt])
            .chain(pt.left)
            .chain(pt.right),
    )
    .enumerate()
    {
        if k >= 5 && pt.mode == HandleMode::Auto {
            break;
        }
        body = body.push(field(
            st,
            p,
            1000 + i,
            label,
            v,
            if k == 4 { 5. } else { 0.05 },
            |v| {
                let mut next = c.clone();
                let knot = &mut next.points[i];
                match k {
                    0..=2 => {
                        let d = v - knot.position[k];
                        knot.left[k] += d;
                        knot.right[k] += d;
                        knot.position[k] = v;
                    }
                    3 => knot.scale = v,
                    4 => knot.tilt = v,
                    5..=7 => knot.left[k - 5] = v,
                    _ => knot.right[k - 8] = v,
                }
                Edit::UpdateCurve { curve: next }
            },
        ));
    }
    body.into()
}

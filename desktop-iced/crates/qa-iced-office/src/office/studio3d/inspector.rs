//! Right Inspector panel for 3D Studio — 4 focused warm-paper ceramic tabs:
//! 变换 (Transform / Spatial / Mesh Edit), 材质 (PBR / UV Surface / 3D Brush & Nodes),
//! 修改器 (Modifier Stack / Diagnostics), 灯光 (Camera / Daylight / HDRI & Rect Light).

use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Shadow, Vector};
use qa_3d_core::{Axis, Channel, Edit, ProceduralTex};

mod authoring;
mod diagnostics;
mod elements;
mod modifiers;
mod nodes;
mod photography;
mod spatial;

use super::edit;
use super::icons::{CORAL_ACCENT, ToolIcon, paper_card, subtle_pill, tool_svg};
use crate::state::{AppRuntime, Message, Studio3DInspectorTab, Studio3DMessage, Studio3DState};
use crate::theme::{Palette, flat_surface, paper_scroll, rgba};
use crate::views::{mono_font, semibold_font, ui_font};

fn section_title<'a>(label: &str, p: Palette) -> Element<'a, Message> {
    text(label.to_owned())
        .size(11.3)
        .font(semibold_font())
        .shaping(text::Shaping::Advanced)
        .color(rgba(p.ink_1))
        .into()
}

fn mini_btn<'a>(label: &'a str, active: bool, p: Palette, msg: Message) -> Element<'a, Message> {
    subtle_pill(label, active, p, msg)
}

fn axis_row<'a>(
    st: &'a Studio3DState,
    channel: Channel,
    axis: Axis,
    value: f32,
    p: Palette,
) -> Element<'a, Message> {
    let color = match axis {
        Axis::X => Color::from_rgb8(216, 74, 68),
        Axis::Y => Color::from_rgb8(26, 148, 88),
        Axis::Z => Color::from_rgb8(52, 120, 214),
    };
    let step = |d: f32| {
        edit(match channel {
            Channel::Position => Edit::Translate {
                delta: axis.vector(d * 0.05),
            },
            Channel::Rotation => Edit::Rotate {
                degrees: axis.vector(d * 15.0),
            },
            Channel::Scale => Edit::ScaleAxis {
                axis,
                factor: 1.0 + d * 0.1,
            },
        })
    };
    let draft = st
        .numeric
        .as_ref()
        .filter(|(c, a, _)| (*c, *a) == (channel, axis));
    let value = draft
        .map(|(_, _, text)| text.clone())
        .unwrap_or_else(|| format!("{value:.2}"));
    let submit = Message::Studio3D(Studio3DMessage::NumberSubmit(channel, axis));
    let field = text_input("数值", &value)
        .on_input(move |v| Message::Studio3D(Studio3DMessage::NumberChanged(channel, axis, v)))
        .on_submit(submit.clone())
        .size(11.0)
        .font(mono_font())
        .padding([4, 7])
        .width(Length::Fill);

    let mut controls = row![
        container(
            text(format!("{axis:?}"))
                .size(10.8)
                .font(semibold_font())
                .color(color),
        )
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(20.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(color.scale_alpha(0.11), 5.0.into())),
        field,
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    if draft.is_some() {
        controls = controls.push(mini_btn("应用", true, p, submit));
    } else {
        controls = controls
            .push(mini_btn("−", false, p, step(-1.0)))
            .push(mini_btn("+", false, p, step(1.0)));
    }
    controls.into()
}

fn light_step<'a>(
    label: &str,
    value: f32,
    p: Palette,
    change: impl Fn(f32) -> Studio3DMessage,
) -> Element<'a, Message> {
    row![
        text(format!("{label}  {value:.2}"))
            .size(11.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_2)),
        space::horizontal(),
        mini_btn("−", false, p, Message::Studio3D(change(-1.0))),
        mini_btn("+", false, p, Message::Studio3D(change(1.0))),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn inspector_tab_btn<'a>(
    icon: ToolIcon,
    label: &'a str,
    active: bool,
    p: Palette,
    tab: Studio3DInspectorTab,
) -> Element<'a, Message> {
    let fg = if active { rgba(p.ink_1) } else { rgba(p.ink_3) };
    let icon_col = if active { CORAL_ACCENT } else { rgba(p.ink_3) };
    button(
        column![
            tool_svg(icon, 15.0, icon_col),
            text(label)
                .size(10.0)
                .font(if active { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(fg),
        ]
        .spacing(2)
        .align_x(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([5, 4])
    .style(move |_, status| {
        if active {
            button::Style {
                background: Some(iced::Background::Color(p.bg_paper)),
                text_color: fg,
                border: Border {
                    color: rgba(p.ink_4).scale_alpha(0.28),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.10, 0.08, 0.06, 0.07),
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 4.0,
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => p.bg_tint_hover,
                _ => Color::TRANSPARENT,
            };
            button::Style {
                background: Some(iced::Background::Color(bg)),
                text_color: fg,
                border: Border {
                    radius: 8.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }
    })
    .on_press(Message::Studio3D(Studio3DMessage::SetInspectorTab(tab)))
    .into()
}

pub fn view_studio3d_inspector<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let tab = st.inspector_tab;

    // 4-tab segmented inspector bar (`变换 | 材质 | 修改器 | 灯光`)
    let tab_bar = container(
        row![
            inspector_tab_btn(
                ToolIcon::TabTransform,
                "变换",
                tab == Studio3DInspectorTab::Transform,
                p,
                Studio3DInspectorTab::Transform,
            ),
            inspector_tab_btn(
                ToolIcon::TabMaterial,
                "材质",
                tab == Studio3DInspectorTab::Material,
                p,
                Studio3DInspectorTab::Material,
            ),
            inspector_tab_btn(
                ToolIcon::TabModifiers,
                "修改器",
                tab == Studio3DInspectorTab::Modifiers,
                p,
                Studio3DInspectorTab::Modifiers,
            ),
            inspector_tab_btn(
                ToolIcon::TabLighting,
                "灯光",
                tab == Studio3DInspectorTab::Lighting,
                p,
                Studio3DInspectorTab::Lighting,
            ),
        ]
        .spacing(2)
        .width(Length::Fill),
    )
    .padding(3)
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()));

    let mut body = column![].spacing(9).width(Length::Fill);

    match tab {
        Studio3DInspectorTab::Transform => {
            if let Some(node) = st.scene.selected_node() {
                let target = st.scene.transform_target().unwrap_or(node);
                let transform = st.preview.get(&target.id).unwrap_or(&target.transform);
                let selected_count = st.scene.selected_ids().count();

                let header = column![
                    text(if selected_count > 1 {
                        format!("已选 {selected_count} 个 · {}", node.name)
                    } else {
                        node.name.clone()
                    })
                    .size(12.6)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                    text(if node.is_group {
                        format!(
                            "组合 · {} 个子项",
                            st.scene.selected_subtrees().len().saturating_sub(1)
                        )
                    } else if target.id != node.id {
                        format!("变换跟随父级 · {}", target.name)
                    } else {
                        format!(
                            "{} · {} 顶点 / {} 面",
                            node.group,
                            node.mesh.vertices.len(),
                            node.mesh.triangle_count()
                        )
                    })
                    .size(10.2)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                ]
                .spacing(2);

                let name = st.rename_draft.as_deref().unwrap_or(&node.name);
                let rename = edit(Edit::Rename {
                    name: name.to_owned(),
                });
                let name_row = row![
                    text_input("对象名称", name)
                        .size(11.0)
                        .font(ui_font())
                        .padding([5, 7])
                        .on_input(|v| Message::Studio3D(Studio3DMessage::RenameDraft(v)))
                        .on_submit(rename.clone())
                        .width(Length::Fill),
                    mini_btn("重命名", st.rename_draft.is_some(), p, rename),
                ]
                .spacing(5)
                .align_y(Alignment::Center);

                let ops = row![
                    mini_btn("复制", false, p, edit(Edit::Duplicate {})),
                    mini_btn("重置变换", false, p, edit(Edit::ResetTransform {})),
                    mini_btn("删除", false, p, edit(Edit::Delete {})),
                ]
                .spacing(5);

                body = body.push(header);
                if !node.is_group {
                    if selected_count == 1 && node.model.curve.is_none() {
                        body = body.push(elements::card(st, p));
                    }
                    if st.scene.mesh_edit.is_none() {
                        body = body.push(authoring::card(st, node, p));
                    }
                }
                if st.scene.mesh_edit.is_none() {
                    let mut fields = column![section_title("变换", p)].spacing(5);
                    for (channel, label) in [
                        (Channel::Position, "位置 (m)"),
                        (Channel::Rotation, "旋转 (°)"),
                        (Channel::Scale, "缩放 (×)"),
                    ] {
                        fields = fields.push(
                            text(label)
                                .size(10.2)
                                .font(ui_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        );
                        let values = channel.values(transform);
                        for axis in Axis::ALL {
                            fields = fields.push(axis_row(st, channel, axis, values[axis as usize], p));
                        }
                    }
                    let transform_card = container(fields.push(
                        row![
                            text("等比缩放").size(10.6).font(ui_font()).color(ink2),
                            space::horizontal(),
                            mini_btn("0.9×", false, p, edit(Edit::Scale { factor: 0.9 })),
                            mini_btn("1.1×", false, p, edit(Edit::Scale { factor: 1.1 })),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    ))
                    .padding(10)
                    .width(Length::Fill)
                    .style(move |_| paper_card(p, 11.0));

                    body = body
                        .push(name_row)
                        .push(ops)
                        .push(transform_card)
                        .push(spatial::card(st, p));
                }
            } else {
                body = body.push(empty_selection_card(p));
            }
        }
        Studio3DInspectorTab::Material => {
            if let Some(node) = st.scene.selected_node() {
                let swatches: &[[f32; 4]] = &[
                    [0.76, 0.58, 0.38, 1.0],
                    [0.88, 0.28, 0.08, 1.0],
                    [0.20, 0.32, 0.44, 1.0],
                    [0.28, 0.52, 0.19, 1.0],
                    [0.73, 0.40, 0.24, 1.0],
                    [0.92, 0.92, 0.91, 1.0],
                    [0.14, 0.17, 0.21, 1.0],
                    [0.82, 0.85, 0.88, 1.0],
                ];
                let mut swatch_row = row![].spacing(6).align_y(Alignment::Center);
                for &c in swatches {
                    let col = Color::from_rgb(c[0], c[1], c[2]);
                    swatch_row = swatch_row.push(
                        button(space().width(Length::Fixed(18.0)).height(Length::Fixed(18.0)))
                            .padding(0)
                            .style(move |_, _| button::Style {
                                background: Some(col.into()),
                                border: Border {
                                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.16),
                                    width: 1.0,
                                    radius: 6.0.into(),
                                },
                                ..Default::default()
                            })
                            .on_press(edit(Edit::SetColor { rgba: c })),
                    );
                }

                let met = node.material.metallic;
                let rough = node.material.roughness;
                let cur_tex = node.material.tex;
                let tex_row_1 = row![
                    mini_btn("纯色", cur_tex == ProceduralTex::None, p, edit(Edit::SetTexture { texture: ProceduralTex::None })),
                    mini_btn("原木", cur_tex == ProceduralTex::WoodOak, p, edit(Edit::SetTexture { texture: ProceduralTex::WoodOak })),
                    mini_btn("地毯", cur_tex == ProceduralTex::OfficeCarpet, p, edit(Edit::SetTexture { texture: ProceduralTex::OfficeCarpet })),
                    mini_btn("红陶", cur_tex == ProceduralTex::Terracotta, p, edit(Edit::SetTexture { texture: ProceduralTex::Terracotta })),
                ]
                .spacing(4);
                let tex_row_2 = row![
                    mini_btn("叶脉", cur_tex == ProceduralTex::LeafVein, p, edit(Edit::SetTexture { texture: ProceduralTex::LeafVein })),
                    mini_btn("金属", cur_tex == ProceduralTex::BrushedMetal, p, edit(Edit::SetTexture { texture: ProceduralTex::BrushedMetal })),
                    mini_btn("网布", cur_tex == ProceduralTex::MeshFabric, p, edit(Edit::SetTexture { texture: ProceduralTex::MeshFabric })),
                    mini_btn("棋盘", cur_tex == ProceduralTex::Checkerboard, p, edit(Edit::SetTexture { texture: ProceduralTex::Checkerboard })),
                ]
                .spacing(4);
                let tex_row_3 = row![
                    mini_btn("微水泥", cur_tex == ProceduralTex::Plaster, p, edit(Edit::SetTexture { texture: ProceduralTex::Plaster })),
                    mini_btn("大理石", cur_tex == ProceduralTex::Marble, p, edit(Edit::SetTexture { texture: ProceduralTex::Marble })),
                    mini_btn("荔枝皮", cur_tex == ProceduralTex::Leather, p, edit(Edit::SetTexture { texture: ProceduralTex::Leather })),
                    mini_btn("细亚麻", cur_tex == ProceduralTex::LinenWeave, p, edit(Edit::SetTexture { texture: ProceduralTex::LinenWeave })),
                ]
                .spacing(4);

                let em = node.material.emissive;
                let em_peak = em[0].max(em[1]).max(em[2]);
                let base_tint = [
                    node.material.base_color[0].max(0.25),
                    node.material.base_color[1].max(0.25),
                    node.material.base_color[2].max(0.25),
                ];
                let make_emissive = |level: f32| {
                    let s = level.clamp(0.0, 20.0);
                    Edit::UpdateMaterial {
                        uv_scale: None,
                        uv_offset: None,
                        uv_rotation_deg: None,
                        transmission: None,
                        ior: None,
                        anisotropy: None,
                        anisotropy_rotation_deg: None,
                        sheen: None,
                        sheen_tint: None,
                        emissive: Some([base_tint[0] * s, base_tint[1] * s, base_tint[2] * s]),
                    }
                };

                let mat_card = container(
                    column![
                        section_title(
                            if node.is_group {
                                "整组 PBR 材质"
                            } else {
                                "PBR 材质 · Principled"
                            },
                            p,
                        ),
                        swatch_row,
                        row![
                            text(format!("金属度 {met:.2}")).size(10.8).font(mono_font()).color(ink2),
                            space::horizontal(),
                            mini_btn("−", false, p, edit(Edit::SetMetallic { value: (met - 0.15).clamp(0.0, 1.0) })),
                            mini_btn("+", false, p, edit(Edit::SetMetallic { value: (met + 0.15).clamp(0.0, 1.0) })),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        row![
                            text(format!("粗糙度 {rough:.2}")).size(10.8).font(mono_font()).color(ink2),
                            space::horizontal(),
                            mini_btn("−", false, p, edit(Edit::SetRoughness { value: (rough - 0.10).clamp(0.06, 1.0) })),
                            mini_btn("+", false, p, edit(Edit::SetRoughness { value: (rough + 0.10).clamp(0.06, 1.0) })),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        row![
                            text(format!("自发光 {em_peak:.1}")).size(10.8).font(mono_font()).color(ink2),
                            space::horizontal(),
                            mini_btn("关", em_peak <= 0.01, p, edit(make_emissive(0.0))),
                            mini_btn("−", false, p, edit(make_emissive((em_peak - 0.8).max(0.0)))),
                            mini_btn("+", false, p, edit(make_emissive((em_peak + 0.8).min(20.0)))),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                        row![
                            mini_btn(
                                if node.material.base_color_tex.is_some() {
                                    "更换图片贴图…"
                                } else {
                                    "载入图片贴图…"
                                },
                                node.material.base_color_tex.is_some(),
                                p,
                                Message::Studio3D(Studio3DMessage::PickImageTexture),
                            ),
                            mini_btn(
                                "清除贴图",
                                false,
                                p,
                                edit(Edit::ClearImageTexture {}),
                            ),
                            mini_btn(
                                if node.cast_shadow { "投影:开" } else { "投影:关" },
                                node.cast_shadow,
                                p,
                                edit(Edit::SetCastShadow {
                                    enabled: !node.cast_shadow,
                                }),
                            ),
                        ]
                        .spacing(4),
                        text("程序纹理").size(10.2).font(ui_font()).shaping(text::Shaping::Advanced).color(ink3),
                        tex_row_1,
                        tex_row_2,
                        tex_row_3,
                    ]
                    .spacing(7),
                )
                .padding(10)
                .width(Length::Fill)
                .style(move |_| paper_card(p, 11.0));

                body = body.push(mat_card);
                if !node.is_group {
                    body = body
                        .push(nodes::card(st, node, p))
                        .push(photography::surface_card(st, node, p));
                }
            } else {
                body = body.push(empty_selection_card(p));
            }
        }
        Studio3DInspectorTab::Modifiers => {
            if let Some(node) = st.scene.selected_node() {
                if !node.is_group {
                    body = body
                        .push(modifiers::card(st, node, p))
                        .push(diagnostics::card(st, node, p));
                } else {
                    body = body.push(
                        container(
                            text("组合容器本身不挂接修改器，请点选组内具体网格对象。")
                                .size(11.0)
                                .font(ui_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        )
                        .padding(10)
                        .width(Length::Fill)
                        .style(move |_| paper_card(p, 11.0)),
                    );
                }
            } else {
                body = body.push(empty_selection_card(p));
            }
        }
        Studio3DInspectorTab::Lighting => {
            let sun_int = st.scene.lights.first().map(|l| l.intensity).unwrap_or(2.0);
            let amb_int = st.scene.ambient_intensity;
            let light_card = container(
                column![
                    section_title("日光与天空 · 软阴影", p),
                    row![
                        text(format!("主日光 {sun_int:.2}")).size(10.8).font(mono_font()).color(ink2),
                        space::horizontal(),
                        mini_btn("−", false, p, edit(Edit::SetSunIntensity { value: (sun_int - 0.3).clamp(0.0, 5.0) })),
                        mini_btn("+", false, p, edit(Edit::SetSunIntensity { value: (sun_int + 0.3).clamp(0.0, 5.0) })),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    row![
                        text("日光方位").size(10.8).font(ui_font()).shaping(text::Shaping::Advanced).color(ink2),
                        space::horizontal(),
                        mini_btn("−20°", false, p, edit(Edit::RotateSun { value: -20.0 })),
                        mini_btn("+20°", false, p, edit(Edit::RotateSun { value: 20.0 })),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    row![
                        text(format!("日光柔度 {:.2}°", st.scene.sun_diameter_deg))
                            .size(10.8)
                            .font(ui_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                        space::horizontal(),
                        mini_btn("−", false, p, edit(Edit::SetSunDiameter { value: st.scene.sun_diameter_deg - 0.5 })),
                        mini_btn("+", false, p, edit(Edit::SetSunDiameter { value: st.scene.sun_diameter_deg + 0.5 })),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    row![
                        text(format!("天光环境 {amb_int:.2}")).size(10.8).font(mono_font()).color(ink2),
                        space::horizontal(),
                        mini_btn("−", false, p, edit(Edit::SetAmbientIntensity { value: (amb_int - 0.08).clamp(0.0, 1.5) })),
                        mini_btn("+", false, p, edit(Edit::SetAmbientIntensity { value: (amb_int + 0.08).clamp(0.0, 1.5) })),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                ]
                .spacing(7),
            )
            .padding(10)
            .width(Length::Fill)
            .style(move |_| paper_card(p, 11.0));

            let scene = &st.scene;
            let action = |msg| Message::Studio3D(msg);
            let mut env_col = column![
                section_title("环境贴图与柔光箱", p),
                row![
                    mini_btn("载入 HDR / EXR", scene.environment.is_some(), p, action(Studio3DMessage::PickEnvironment)),
                    mini_btn("恢复默认", false, p, action(Studio3DMessage::ClearEnvironment)),
                ]
                .spacing(6),
            ]
            .spacing(7);
            if let Some(env) = &scene.environment {
                env_col = env_col
                    .push(text(env.name.clone()).font(ui_font()).size(11.0).color(ink2))
                    .push(light_step("旋转 °", scene.environment_yaw, p, |d| {
                        Studio3DMessage::Edit(Edit::RotateEnvironment { value: 15.0 * d })
                    }));
            }
            env_col = env_col
                .push(light_step("屏幕反弹光", scene.bounce_strength, p, |d| {
                    Studio3DMessage::Edit(Edit::SetBounce {
                        value: scene.bounce_strength + d * 0.2,
                    })
                }))
                .push(light_step("屏幕反射", scene.reflection_strength, p, |d| {
                    Studio3DMessage::Edit(Edit::SetReflection {
                        value: scene.reflection_strength + d * 0.2,
                    })
                }))
                .push(mini_btn(
                    if scene.rect_light.is_some() {
                        "关闭矩形柔光箱"
                    } else {
                        "启用矩形柔光箱"
                    },
                    scene.rect_light.is_some(),
                    p,
                    edit(if scene.rect_light.is_some() {
                        Edit::RemoveRectLight {}
                    } else {
                        Edit::SetRectLight {
                            light: Default::default(),
                        }
                    }),
                ));
            if let Some(rect) = scene.rect_light {
                let set = |light| Studio3DMessage::Edit(Edit::SetRectLight { light });
                env_col = env_col.push(light_step("光源亮度", rect.radiance, p, |d| {
                    let mut l = rect;
                    l.radiance = (l.radiance + d * 0.5).clamp(0.0, 50.0);
                    set(l)
                }));
                let mut toggle = rect;
                toggle.shadows = !rect.shadows;
                env_col = env_col.push(mini_btn(
                    if rect.shadows { "柔光投影：开" } else { "柔光投影：关" },
                    rect.shadows,
                    p,
                    action(set(toggle)),
                ));
            }
            let mut local_lights = column![
                row![
                    section_title("场景光源 (最多 8 盏)", p),
                    space::horizontal(),
                    mini_btn(
                        "+ 暖点光",
                        false,
                        p,
                        edit(Edit::AddLight {
                            light: qa_3d_core::Light3D {
                                name: format!("室内暖光 #{}", scene.lights.len() + 1),
                                kind: qa_3d_core::LightKind::Point,
                                position_or_dir: [0.0, 1.5, -0.35],
                                color: [1.0, 0.86, 0.68],
                                intensity: 2.0,
                                cast_shadows: false,
                            },
                        }),
                    ),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(5);
            for (li, l) in scene.lights.iter().enumerate() {
                let mut dec = l.clone();
                dec.intensity = (dec.intensity - 0.4).clamp(0.0, 50.0);
                let mut inc = l.clone();
                inc.intensity = (inc.intensity + 0.4).clamp(0.0, 50.0);
                let mut lrow = row![
                    text(format!("{} {:.1}", l.name, l.intensity))
                        .size(10.2)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    space::horizontal(),
                    mini_btn("−", false, p, edit(Edit::UpdateLight { index: li, light: dec })),
                    mini_btn("+", false, p, edit(Edit::UpdateLight { index: li, light: inc })),
                ]
                .spacing(3)
                .align_y(Alignment::Center);
                if scene.lights.len() > 1 && li > 0 {
                    lrow = lrow.push(mini_btn("×", false, p, edit(Edit::RemoveLight { index: li })));
                }
                local_lights = local_lights.push(lrow);
            }
            body = body
                .push(photography::camera_export_card(st, p))
                .push(light_card)
                .push(
                    container(local_lights)
                        .padding(10)
                        .width(Length::Fill)
                        .style(move |_| paper_card(p, 11.0)),
                )
                .push(
                    container(env_col)
                        .padding(10)
                        .width(Length::Fill)
                        .style(move |_| paper_card(p, 11.0)),
                );
        }
    }

    let mut panel = column![
        tab_bar,
        paper_scroll(body, p)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .spacing(8)
    .height(Length::Fill);

    // Non-shifting status banner docked cleanly at the bottom of the inspector
    if let Some(ref err) = st.error {
        panel = panel.push(
            container(
                text(err)
                    .size(10.4)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(185, 28, 28)),
            )
            .padding([6, 9])
            .width(Length::Fill)
            .style(|_| flat_surface(Color::from_rgba8(239, 68, 68, 0.11), 8.0.into())),
        );
    } else if let Some(ref msg) = st.notice {
        panel = panel.push(
            container(
                text(msg)
                    .size(10.4)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([6, 9])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_panel, 8.0.into())),
        );
    }

    container(panel)
        .width(Length::Fixed(266.0))
        .height(Length::Fill)
        .padding([8, 8])
        .style(move |_| flat_surface(p.bg_paper, 12.0.into()))
        .into()
}

fn empty_selection_card<'a>(p: Palette) -> Element<'a, Message> {
    container(
        column![
            section_title("未选中物体", p),
            text("在视口中点选 3D 模型，或在左侧大纲树中选择物体，即可编辑变换、材质、画笔与修改器。")
                .size(11.0)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(rgba(p.ink_2)),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .style(move |_| paper_card(p, 11.0))
    .into()
}

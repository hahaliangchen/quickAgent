//! Right Inspector panel for 3D Studio: Transform (Position/Rotation/Scale), PBR Material
//! (albedo swatches, metallic, roughness, procedural shader texture), and Key Daylight controls.

use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length};
use qa_3d_core::ProceduralTex;

use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, flat_button, flat_surface, paper_scroll, rgba};
use crate::views::{mono_font, semibold_font, ui_font};

fn section_title<'a>(label: &'a str, p: Palette) -> Element<'a, Message> {
    text(label)
        .size(11.5)
        .font(semibold_font())
        .shaping(text::Shaping::Advanced)
        .color(rgba(p.ink_1))
        .into()
}

fn mini_btn<'a>(label: &'a str, active: bool, p: Palette, msg: Message) -> Element<'a, Message> {
    let bg = if active { p.brand_soft } else { p.bg_tint_panel };
    let hover = if active { p.brand_soft } else { p.bg_tint_hover };
    let fg = if active { rgba(p.brand_deep) } else { rgba(p.ink_1) };
    button(
        text(label)
            .size(10.8)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([4, 7])
    .style(flat_button(bg, hover, fg, 6.0.into()))
    .on_press(msg)
    .into()
}

fn axis_row<'a>(
    axis_label: &'a str,
    axis_color: Color,
    value: f32,
    suffix: &'a str,
    dec_msg: Message,
    inc_msg: Message,
    p: Palette,
) -> Element<'a, Message> {
    row![
        container(
            text(axis_label)
                .size(10.5)
                .font(semibold_font())
                .color(Color::WHITE)
        )
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(axis_color, 4.0.into())),
        text(format!("{value:.2}{suffix}"))
            .size(11.0)
            .font(mono_font())
            .color(rgba(p.ink_1)),
        space::horizontal(),
        mini_btn("−", false, p, dec_msg),
        mini_btn("+", false, p, inc_msg),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn light_step<'a>(
    label: &str, value: f32, p: Palette, change: impl Fn(f32) -> Studio3DMessage,
) -> Element<'a, Message> {
    row![
        text(format!("{label}  {value:.2}")).size(11).font(ui_font())
            .shaping(text::Shaping::Advanced).color(rgba(p.ink_2)),
        space::horizontal(),
        mini_btn("−", false, p, Message::Studio3D(change(-1.0))),
        mini_btn("+", false, p, Message::Studio3D(change(1.0))),
    ].spacing(6).align_y(Alignment::Center).into()
}

pub fn view_studio3d_inspector<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    let mut body = column![].spacing(10).width(Length::Fill);

    // ── Selected Object Transform & Material ──────────────────────────────────
    if let Some(node) = st.scene.selected_node() {
        let pos = node.transform.position;
        let rot = node.transform.rotation_deg;
        let scl = node.transform.scale;

        let header = row![
            column![
                text(&node.name)
                    .size(12.8)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(rgba(p.ink_1)),
                text(format!(
                    "{} · {} 顶点 / {} 面",
                    node.group,
                    node.mesh.vertices.len(),
                    node.mesh.triangle_count()
                ))
                .size(10.5)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            ]
            .spacing(2),
            space::horizontal(),
        ]
        .align_y(Alignment::Center);

        let ops = row![
            mini_btn("复制", false, p, Message::Studio3D(Studio3DMessage::DuplicateSelected)),
            mini_btn("重置变换", false, p, Message::Studio3D(Studio3DMessage::ResetTransform)),
            mini_btn("删除", false, p, Message::Studio3D(Studio3DMessage::DeleteSelected)),
        ]
        .spacing(6);

        let transform_card = container(
            column![
                section_title("变换 · Transform", p),
                text("位置 (m)").size(10.2).font(ui_font()).shaping(text::Shaping::Advanced).color(ink3),
                axis_row(
                    "X",
                    Color::from_rgb8(220, 68, 68),
                    pos[0],
                    "",
                    Message::Studio3D(Studio3DMessage::NudgePos { axis: 0, delta: -0.05 }),
                    Message::Studio3D(Studio3DMessage::NudgePos { axis: 0, delta: 0.05 }),
                    p,
                ),
                axis_row(
                    "Y",
                    Color::from_rgb8(42, 168, 84),
                    pos[1],
                    "",
                    Message::Studio3D(Studio3DMessage::NudgePos { axis: 1, delta: -0.05 }),
                    Message::Studio3D(Studio3DMessage::NudgePos { axis: 1, delta: 0.05 }),
                    p,
                ),
                axis_row(
                    "Z",
                    Color::from_rgb8(54, 126, 232),
                    pos[2],
                    "",
                    Message::Studio3D(Studio3DMessage::NudgePos { axis: 2, delta: -0.05 }),
                    Message::Studio3D(Studio3DMessage::NudgePos { axis: 2, delta: 0.05 }),
                    p,
                ),
                text("旋转 (°)").size(10.2).font(ui_font()).shaping(text::Shaping::Advanced).color(ink3),
                axis_row(
                    "Y",
                    Color::from_rgb8(42, 168, 84),
                    rot[1],
                    "°",
                    Message::Studio3D(Studio3DMessage::NudgeRot { axis: 1, delta: -15.0 }),
                    Message::Studio3D(Studio3DMessage::NudgeRot { axis: 1, delta: 15.0 }),
                    p,
                ),
                row![
                    text(format!("缩放 {:.2}×", (scl[0] + scl[1] + scl[2]) / 3.0))
                        .size(10.8)
                        .font(mono_font())
                        .color(ink2),
                    space::horizontal(),
                    mini_btn("0.9×", false, p, Message::Studio3D(Studio3DMessage::ScaleUniform(0.9))),
                    mini_btn("1.1×", false, p, Message::Studio3D(Studio3DMessage::ScaleUniform(1.1))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(6),
        )
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

        // PBR Material controls
        let swatches: &[[f32; 4]] = &[
            [0.76, 0.58, 0.38, 1.0], // Oak
            [0.88, 0.28, 0.08, 1.0], // Lamp Orange
            [0.20, 0.32, 0.44, 1.0], // Slate Blue
            [0.28, 0.52, 0.19, 1.0], // Botanical Green
            [0.73, 0.40, 0.24, 1.0], // Terracotta
            [0.92, 0.92, 0.91, 1.0], // Ceramic White
            [0.14, 0.17, 0.21, 1.0], // Charcoal
            [0.82, 0.85, 0.88, 1.0], // Brushed Chrome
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
                            color: Color::from_rgba(0.0, 0.0, 0.0, 0.18),
                            width: 1.0,
                            radius: 5.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(Message::Studio3D(Studio3DMessage::SetMaterialColor(c))),
            );
        }

        let met = node.material.metallic;
        let rough = node.material.roughness;
        let cur_tex = node.material.tex;

        let tex_row_1 = row![
            mini_btn("纯色", cur_tex == ProceduralTex::None, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::None))),
            mini_btn("原木", cur_tex == ProceduralTex::WoodOak, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::WoodOak))),
            mini_btn("地毯", cur_tex == ProceduralTex::OfficeCarpet, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::OfficeCarpet))),
            mini_btn("红陶", cur_tex == ProceduralTex::Terracotta, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::Terracotta))),
        ]
        .spacing(5);
        let tex_row_2 = row![
            mini_btn("叶脉", cur_tex == ProceduralTex::LeafVein, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::LeafVein))),
            mini_btn("拉丝金属", cur_tex == ProceduralTex::BrushedMetal, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::BrushedMetal))),
            mini_btn("网布", cur_tex == ProceduralTex::MeshFabric, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::MeshFabric))),
            mini_btn("棋盘", cur_tex == ProceduralTex::Checkerboard, p, Message::Studio3D(Studio3DMessage::SetMaterialTex(ProceduralTex::Checkerboard))),
        ]
        .spacing(5);

        let mat_card = container(
            column![
                section_title("PBR 材质 · Principled", p),
                swatch_row,
                row![
                    text(format!("金属度 {:.2}", met)).size(10.8).font(mono_font()).color(ink2),
                    space::horizontal(),
                    mini_btn("−", false, p, Message::Studio3D(Studio3DMessage::SetMaterialMetallic((met - 0.15).clamp(0.0, 1.0)))),
                    mini_btn("+", false, p, Message::Studio3D(Studio3DMessage::SetMaterialMetallic((met + 0.15).clamp(0.0, 1.0)))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    text(format!("粗糙度 {:.2}", rough)).size(10.8).font(mono_font()).color(ink2),
                    space::horizontal(),
                    mini_btn("−", false, p, Message::Studio3D(Studio3DMessage::SetMaterialRoughness((rough - 0.10).clamp(0.06, 1.0)))),
                    mini_btn("+", false, p, Message::Studio3D(Studio3DMessage::SetMaterialRoughness((rough + 0.10).clamp(0.06, 1.0)))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                text("程序纹理").size(10.2).font(ui_font()).shaping(text::Shaping::Advanced).color(ink3),
                tex_row_1,
                tex_row_2,
            ]
            .spacing(7),
        )
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

        body = body.push(header).push(ops).push(transform_card).push(mat_card);
    } else {
        body = body.push(
            container(
                column![
                    section_title("未选中物体", p),
                    text("在视口中左键点击任意 3D 模型，或在左侧大纲树中点选物体，即可实时编辑位置、旋转、缩放与 PBR 材质。")
                        .size(11.0)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                ]
                .spacing(6),
            )
            .padding(10)
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
        );
    }

    // ── Scene Lighting & Environment ──────────────────────────────────────────
    let sun_int = st.scene.lights.first().map(|l| l.intensity).unwrap_or(2.0);
    let amb_int = st.scene.ambient_intensity;
    let light_card = container(
        column![
            section_title("光照与环境 · 软阴影", p),
            row![
                text(format!("主日光 {:.2}", sun_int)).size(10.8).font(mono_font()).color(ink2),
                space::horizontal(),
                mini_btn("−", false, p, Message::Studio3D(Studio3DMessage::SetSunIntensity((sun_int - 0.3).clamp(0.0, 5.0)))),
                mini_btn("+", false, p, Message::Studio3D(Studio3DMessage::SetSunIntensity((sun_int + 0.3).clamp(0.0, 5.0)))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text("日光方位").size(10.8).font(ui_font()).shaping(text::Shaping::Advanced).color(ink2),
                space::horizontal(),
                mini_btn("逆时针 20°", false, p, Message::Studio3D(Studio3DMessage::RotateSun(-20.0))),
                mini_btn("顺时针 20°", false, p, Message::Studio3D(Studio3DMessage::RotateSun(20.0))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(format!("日光柔度 {:.2}°", st.scene.sun_diameter_deg))
                    .size(10.8).font(ui_font()).shaping(text::Shaping::Advanced).color(ink2),
                space::horizontal(),
                mini_btn("−", false, p, Message::Studio3D(Studio3DMessage::SetSunDiameter(st.scene.sun_diameter_deg - 0.5))),
                mini_btn("+", false, p, Message::Studio3D(Studio3DMessage::SetSunDiameter(st.scene.sun_diameter_deg + 0.5))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(format!("天光环境 {:.2}", amb_int)).size(10.8).font(mono_font()).color(ink2),
                space::horizontal(),
                mini_btn("−", false, p, Message::Studio3D(Studio3DMessage::SetAmbientIntensity((amb_int - 0.08).clamp(0.0, 1.5)))),
                mini_btn("+", false, p, Message::Studio3D(Studio3DMessage::SetAmbientIntensity((amb_int + 0.08).clamp(0.0, 1.5)))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(7),
    )
    .padding(10)
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    body = body.push(light_card);
    let scene = &st.scene;
    let action = |msg| Message::Studio3D(msg);
    let mut lighting = column![
        section_title("环境贴图与间接光", p),
        row![
            mini_btn("载入 HDR / EXR", scene.environment.is_some(), p, action(Studio3DMessage::PickEnvironment)),
            mini_btn("恢复默认", false, p, action(Studio3DMessage::ClearEnvironment)),
        ].spacing(6),
    ].spacing(7);
    if let Some(env) = &scene.environment {
        lighting = lighting.push(text(env.name.clone()).font(ui_font()).size(11).color(ink2))
            .push(light_step("旋转 °", scene.environment_yaw, p, |d| Studio3DMessage::RotateEnvironment(15.0*d)));
    }
    lighting = lighting.push(light_step("屏幕反弹光", scene.bounce_strength, p,
        |d| Studio3DMessage::SetBounce(scene.bounce_strength + d*0.2)))
        .push(light_step("屏幕反射", scene.reflection_strength, p,
            |d| Studio3DMessage::SetReflection(scene.reflection_strength + d*0.2)))
        .push(section_title("矩形柔光箱", p))
        .push(mini_btn(if scene.rect_light.is_some() { "关闭柔光箱" } else { "启用柔光箱" },
            scene.rect_light.is_some(), p,
            action(Studio3DMessage::SetRectLight(if scene.rect_light.is_some() { None } else { Some(Default::default()) }))));
    if let Some(rect) = scene.rect_light {
        let set = |l| Studio3DMessage::SetRectLight(Some(l));
        lighting = lighting.push(light_step("光源亮度", rect.radiance, p, |d| {
            let mut l = rect;
            l.radiance = (l.radiance + d*0.5).clamp(0.0, 50.0);
            set(l)
        }));
        for (i,label) in ["宽度 m", "高度 m"].into_iter().enumerate() {
            lighting = lighting.push(light_step(label, rect.size[i], p, |d| {
                let mut l = rect;
                l.size[i] = (l.size[i] + d*0.1).clamp(0.05, 10.0);
                set(l)
            }));
        }
        for (i,label) in ["位置 X", "位置 Y", "位置 Z", "朝向点 X", "朝向点 Y", "朝向点 Z"].into_iter().enumerate() {
            let coord = if i < 3 { rect.position[i] } else { rect.target[i-3] };
            lighting = lighting.push(light_step(label, coord, p, |d| {
                let mut l = rect;
                if i < 3 { l.position[i] += d*0.2; } else { l.target[i-3] += d*0.2; }
                set(l)
            }));
        }
        let mut toggle = rect;
        toggle.shadows = !rect.shadows;
        lighting = lighting.push(mini_btn(if rect.shadows { "投影：开" } else { "投影：关" },
            rect.shadows, p, action(set(toggle))));
    }
    body = body.push(container(lighting).padding(10).width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into())));

    if let Some(ref msg) = st.notice {
        body = body.push(
            container(
                text(msg)
                    .size(10.8)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(rgba(p.brand_deep)),
            )
            .padding([6, 9])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.brand_soft, 8.0.into())),
        );
    }
    if let Some(ref err) = st.error {
        body = body.push(
            container(
                text(err)
                    .size(10.8)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(185, 28, 28)),
            )
            .padding([6, 9])
            .width(Length::Fill)
            .style(|_| flat_surface(Color::from_rgba8(239, 68, 68, 0.12), 8.0.into())),
        );
    }

    container(
        paper_scroll(body, p)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fixed(272.0))
    .height(Length::Fill)
    .padding([8, 10])
    .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()))
    .into()
}

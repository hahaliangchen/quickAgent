//! Interactive radiological viewport widget (dark DICOM stage, 4-corner HUD, wheel slice scroll / 3D orbit drag, click probe/measure).

use crate::state::{AppRuntime, MedicalMessage, MedicalToolMode, Message};
use crate::theme::{Palette, flat_button, flat_surface};
use crate::views::{bold_font, mono_font, semibold_font};
use iced::mouse;
use iced::widget::canvas::{self, Action, Canvas, Event, Frame, Geometry};
use iced::widget::{button, column, container, image, row, space, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Point, Rectangle, Renderer, Theme};
use qa_iced_kernel::MedicalViewportState;
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragKind {
    Orbit3d,
    WindowLevel,
    Pan,
    Freehand { closed: bool },
}

#[derive(Default)]
struct PointerState {
    drag_kind: Option<DragKind>,
    drag_start: Option<Point>,
    freehand_pts: Vec<Point>,
}

struct ViewportPointerLayer {
    viewport_index: usize,
    active_tool: MedicalToolMode,
    markup_color: Color,
    is_3d: bool,
    is_active: bool,
}

fn parse_markup_hex(hex: &str) -> Color {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        )
    {
        return Color::from_rgb8(r, g, b);
    }
    Color::from_rgb8(244, 63, 94)
}

impl canvas::Program<Message> for ViewportPointerLayer {
    type State = PointerState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let pos = cursor.position_in(bounds)?;
                state.drag_kind = Some(if self.is_3d {
                    DragKind::Pan
                } else {
                    DragKind::WindowLevel
                });
                state.drag_start = Some(pos);
                if !self.is_active {
                    Some(
                        Action::publish(Message::Medical(MedicalMessage::SelectViewport(
                            self.viewport_index,
                        )))
                        .and_capture(),
                    )
                } else {
                    Some(Action::capture())
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)) => {
                let pos = cursor.position_in(bounds)?;
                state.drag_kind = Some(DragKind::Pan);
                state.drag_start = Some(pos);
                if !self.is_active {
                    Some(
                        Action::publish(Message::Medical(MedicalMessage::SelectViewport(
                            self.viewport_index,
                        )))
                        .and_capture(),
                    )
                } else {
                    Some(Action::capture())
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                if self.is_3d {
                    state.drag_kind = Some(DragKind::Orbit3d);
                    state.drag_start = Some(pos);
                    if !self.is_active {
                        return Some(
                            Action::publish(Message::Medical(MedicalMessage::SelectViewport(
                                self.viewport_index,
                            )))
                            .and_capture(),
                        );
                    }
                    return Some(Action::capture());
                }
                if self.active_tool == MedicalToolMode::WindowLevel {
                    state.drag_kind = Some(DragKind::WindowLevel);
                    state.drag_start = Some(pos);
                    if !self.is_active {
                        return Some(
                            Action::publish(Message::Medical(MedicalMessage::SelectViewport(
                                self.viewport_index,
                            )))
                            .and_capture(),
                        );
                    }
                    return Some(Action::capture());
                }
                if matches!(
                    self.active_tool,
                    MedicalToolMode::Freehand | MedicalToolMode::FreehandCircle
                ) {
                    let closed = self.active_tool == MedicalToolMode::FreehandCircle;
                    state.drag_kind = Some(DragKind::Freehand { closed });
                    state.drag_start = Some(pos);
                    state.freehand_pts.clear();
                    state.freehand_pts.push(pos);
                    return Some(Action::request_redraw().and_capture());
                }
                let side = bounds.width.min(bounds.height).max(1.0);
                let ox = (bounds.width - side) * 0.5;
                let oy = (bounds.height - side) * 0.5;
                let nx = ((pos.x - ox) / side).clamp(0.0, 1.0) as f64;
                let ny = ((pos.y - oy) / side).clamp(0.0, 1.0) as f64;
                Some(Action::publish(Message::Medical(
                    MedicalMessage::ViewportClick {
                        viewport: self.viewport_index,
                        norm_x: nx,
                        norm_y: ny,
                    },
                )))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.drag_kind.is_none() {
                    return None;
                }
                // Track cursor smoothly even when dragging outside viewport bounds horizontally/vertically
                let pos = cursor.position_over(bounds).or_else(|| {
                    cursor
                        .position()
                        .map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                })?;
                match state.drag_kind {
                    Some(DragKind::Freehand { .. }) => {
                        let far_enough = state
                            .freehand_pts
                            .last()
                            .is_none_or(|p| (p.x - pos.x).hypot(p.y - pos.y) >= 3.0);
                        if far_enough {
                            state.freehand_pts.push(pos);
                        }
                        Some(Action::request_redraw().and_capture())
                    }
                    Some(kind @ (DragKind::Orbit3d | DragKind::WindowLevel | DragKind::Pan)) => {
                        let start = state.drag_start.unwrap_or(pos);
                        let dx = (pos.x - start.x) as f64;
                        let dy = (pos.y - start.y) as f64;
                        if dx.abs() < 0.75 && dy.abs() < 0.75 {
                            return None;
                        }
                        state.drag_start = Some(pos);
                        match kind {
                            // Dragging mouse right (dx > 0) orbits camera left (-yaw) so the front
                            // of the 3D anatomy turns naturally to the right under the cursor.
                            DragKind::Orbit3d => Some(
                                Action::publish(Message::Medical(MedicalMessage::ViewportOrbit3d {
                                    viewport: self.viewport_index,
                                    delta_yaw: -dx * 0.65,
                                    delta_pitch: dy * 0.45,
                                }))
                                .and_capture(),
                            ),
                            DragKind::WindowLevel => Some(
                                Action::publish(Message::Medical(
                                    MedicalMessage::ViewportDragWindow {
                                        viewport: self.viewport_index,
                                        delta_width: dx * 3.5,
                                        delta_center: dy * 2.2,
                                    },
                                ))
                                .and_capture(),
                            ),
                            DragKind::Pan => {
                                let side = bounds.width.min(bounds.height).max(1.0) as f64;
                                Some(
                                    Action::publish(Message::Medical(
                                        MedicalMessage::ViewportDragPan {
                                            viewport: self.viewport_index,
                                            delta_pan_x: dx / side,
                                            delta_pan_y: dy / side,
                                        },
                                    ))
                                    .and_capture(),
                                )
                            }
                            DragKind::Freehand { .. } => None,
                        }
                    }
                    None => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) => {
                let kind = state.drag_kind.take();
                let _ = state.drag_start.take();
                if let Some(DragKind::Freehand { closed }) = kind {
                    let raw = std::mem::take(&mut state.freehand_pts);
                    let side = bounds.width.min(bounds.height).max(1.0);
                    let ox = (bounds.width - side) * 0.5;
                    let oy = (bounds.height - side) * 0.5;
                    let norm_pts: Vec<[f64; 2]> = raw
                        .into_iter()
                        .map(|pt| {
                            [
                                ((pt.x - ox) / side).clamp(0.0, 1.0) as f64,
                                ((pt.y - oy) / side).clamp(0.0, 1.0) as f64,
                            ]
                        })
                        .collect();
                    let min_pts = if closed { 3 } else { 2 };
                    if norm_pts.len() >= min_pts {
                        return Some(Action::publish(Message::Medical(
                            MedicalMessage::ViewportCommitFreehand {
                                viewport: self.viewport_index,
                                points: norm_pts,
                                closed,
                            },
                        )));
                    }
                    return Some(Action::request_redraw());
                }
                if matches!(
                    kind,
                    Some(DragKind::Orbit3d | DragKind::WindowLevel | DragKind::Pan)
                ) {
                    return Some(
                        Action::publish(Message::Medical(MedicalMessage::InteractiveDragEnded(
                            self.viewport_index,
                        )))
                        .and_capture(),
                    );
                }
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let _pos = cursor.position_in(bounds)?;
                let step = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => {
                        if *y > 0.0 {
                            -1
                        } else if *y < 0.0 {
                            1
                        } else {
                            0
                        }
                    }
                    mouse::ScrollDelta::Pixels { y, .. } => {
                        if *y > 4.0 {
                            -1
                        } else if *y < -4.0 {
                            1
                        } else {
                            0
                        }
                    }
                };
                if step == 0 {
                    return None;
                }
                if self.is_3d {
                    let factor = if step < 0 { 1.12 } else { 0.89 };
                    return Some(Action::publish(Message::Medical(
                        MedicalMessage::TransformAction(json!({
                            "viewport": self.viewport_index,
                            "zoom_factor": factor
                        })),
                    )));
                }
                Some(Action::publish(Message::Medical(
                    MedicalMessage::StepSlice {
                        viewport: self.viewport_index,
                        delta: step,
                    },
                )))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());
        if state.freehand_pts.len() >= 2 {
            let closed = matches!(state.drag_kind, Some(DragKind::Freehand { closed: true }));
            let path = canvas::Path::new(|b| {
                b.move_to(state.freehand_pts[0]);
                for pt in &state.freehand_pts[1..] {
                    b.line_to(*pt);
                }
                if closed {
                    b.close();
                }
            });
            frame.stroke(
                &path,
                canvas::Stroke {
                    style: canvas::Style::Solid(self.markup_color),
                    width: 2.6,
                    line_cap: canvas::LineCap::Round,
                    line_join: canvas::LineJoin::Round,
                    ..Default::default()
                },
            );
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            if self.is_3d {
                if state.drag_start.is_some() {
                    mouse::Interaction::Grabbing
                } else {
                    mouse::Interaction::Grab
                }
            } else {
                match self.active_tool {
                    MedicalToolMode::WindowLevel => mouse::Interaction::Grab,
                    _ => mouse::Interaction::Crosshair,
                }
            }
        } else {
            mouse::Interaction::default()
        }
    }
}

pub fn view_viewport_cell<'a>(
    app: &'a AppRuntime,
    vp: &'a MedicalViewportState,
    is_active: bool,
    p: Palette,
) -> Element<'a, Message> {
    let idx = vp.index;
    let st = &app.medical_studio;
    let is_3d = vp.view_mode == "volume3d";
    let accent = if is_3d {
        Color::from_rgb8(56, 189, 248)
    } else {
        Color::from_rgb8(16, 185, 129)
    };
    let border_color = if is_active {
        accent
    } else {
        Color::from_rgba8(148, 163, 184, 0.22)
    };
    let bg_black = Color::from_rgb8(6, 9, 13);

    let img_layer: Element<'a, Message> =
        if let Some(handle) = st.viewport_images.get(idx).and_then(|h| h.as_ref()) {
            container(
                image(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(iced::ContentFit::Contain)
                    .filter_method(image::FilterMethod::Linear),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
        } else if vp.series_id.is_some() {
            container(
                text(if is_3d {
                    "正在并行光线投射渲染 3D 容积…"
                } else {
                    "正在渲染 16-bit 医学影像…"
                })
                .size(12.0)
                .shaping(text::Shaping::Advanced)
                .color(Color::from_rgb8(148, 163, 184)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
        } else {
            container(
                text(format!("视口 VP{} · 点击左侧序列载入", idx + 1))
                    .size(12.0)
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(100, 116, 139)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
        };

    let pointer_layer: Element<'a, Message> = Canvas::new(ViewportPointerLayer {
        viewport_index: idx,
        active_tool: st.active_tool,
        markup_color: parse_markup_hex(&st.markup_color),
        is_3d,
        is_active,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    let hud_layer: Element<'a, Message> = if vp.show_overlay && vp.series_id.is_some() {
        let hud_green = Color::from_rgb8(167, 243, 208);
        let hud_cyan = Color::from_rgb8(125, 211, 252);
        let hud_amber = Color::from_rgb8(253, 224, 71);
        let hud_muted = Color::from_rgb8(148, 163, 184);
        let hud_white = Color::from_rgb8(241, 245, 249);

        let top_left = column![
            text(format!(
                "VP{} · {} · {} {}",
                idx + 1,
                view_mode_cn(&vp.view_mode),
                vp.modality,
                vp.patient_display
            ))
            .size(11.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(if is_3d { hud_cyan } else { hud_green }),
            text(vp.series_description.clone())
                .size(10.2)
                .shaping(text::Shaping::Advanced)
                .color(hud_muted),
        ]
        .spacing(2);

        let top_right = if is_3d {
            column![
                text(format!("3D · {}", vr_preset_cn(&vp.vr_preset)))
                    .size(11.2)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(hud_cyan),
                text(format!(
                    "Yaw {:.0}°  Pitch {:.0}°{}",
                    vp.vr_yaw_deg,
                    vp.vr_pitch_deg,
                    if vp.vr_clip > 0.01 {
                        format!(" · Clip {:.0}%", vp.vr_clip * 100.0)
                    } else {
                        String::new()
                    }
                ))
                .size(10.0)
                .font(mono_font())
                .color(hud_muted),
            ]
            .spacing(2)
            .align_x(Alignment::End)
        } else {
            let slab_tag = if vp.slab_mode != "off" {
                format!(
                    "{} {:.0}mm · ",
                    slab_mode_cn(&vp.slab_mode),
                    vp.slab_thickness_mm
                )
            } else {
                String::new()
            };
            column![
                text(format!(
                    "{}S {}/{}",
                    slab_tag,
                    vp.slice_index + 1,
                    vp.slice_count.max(1)
                ))
                .size(11.2)
                .font(mono_font())
                .color(hud_white),
                text(if vp.view_mode == "axial" {
                    vp.current_slice_z_mm
                        .map(|z| format!("Z {z:.1} mm"))
                        .unwrap_or_else(|| format!("{}×{}", vp.cols, vp.rows))
                } else {
                    format!("MPR · {:.2} mm", vp.pixel_spacing[0])
                })
                .size(10.0)
                .font(mono_font())
                .color(hud_muted),
            ]
            .spacing(2)
            .align_x(Alignment::End)
        };

        let bot_left = if is_3d {
            column![
                text("左键拖拽旋转 3D · 右键平移 · 滚轮缩放")
                    .size(10.2)
                    .shaping(text::Shaping::Advanced)
                    .color(hud_amber),
                text(format!("缩放:{:.0}%", vp.zoom * 100.0))
                    .size(10.0)
                    .font(mono_font())
                    .color(hud_muted),
            ]
            .spacing(2)
        } else {
            column![
                text(format!(
                    "W:{:.0}  L:{:.0}  [{}]",
                    vp.window_width,
                    vp.window_center,
                    preset_cn(&vp.window_preset)
                ))
                .size(10.5)
                .font(mono_font())
                .color(hud_amber),
                text(format!(
                    "LUT:{}  缩放:{:.0}%{}",
                    lut_cn(&vp.lut),
                    vp.zoom * 100.0,
                    if vp.invert { " · 反色" } else { "" }
                ))
                .size(10.0)
                .shaping(text::Shaping::Advanced)
                .color(hud_muted),
            ]
            .spacing(2)
        };

        let bot_right = column![
            text(format!(
                "{:.2}×{:.2} mm/px",
                vp.pixel_spacing[1], vp.pixel_spacing[0]
            ))
            .size(10.0)
            .font(mono_font())
            .color(hud_muted),
            text(if vp.study_date.is_empty() {
                String::new()
            } else {
                vp.study_date.clone()
            })
            .size(10.0)
            .font(mono_font())
            .color(hud_muted),
        ]
        .spacing(2)
        .align_x(Alignment::End);

        container(
            column![
                row![top_left, space::horizontal(), top_right]
                    .width(Length::Fill)
                    .align_y(Alignment::Start),
                space::vertical(),
                row![bot_left, space::horizontal(), bot_right]
                    .width(Length::Fill)
                    .align_y(Alignment::End),
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(Padding::from([8, 10]))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        space().into()
    };

    let stage = stack![img_layer, hud_layer, pointer_layer]
        .width(Length::Fill)
        .height(Length::Fill);

    let nav_bg = Color::from_rgb8(13, 18, 26);
    let nav_fg = Color::from_rgb8(203, 213, 225);
    let nav_hover = Color::from_rgb8(30, 41, 59);

    let nav_btn = |lbl: &'static str, msg: Message| {
        button(
            text(lbl)
                .size(10.5)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(nav_fg),
        )
        .padding([2, 6])
        .style(flat_button(Color::TRANSPARENT, nav_hover, nav_fg, 5.0.into()))
        .on_press(msg)
    };

    let middle_controls: Element<'a, Message> = if is_3d {
        row![
            nav_btn(
                "◀ 左转",
                Message::Medical(MedicalMessage::Set3dAction(
                    json!({"viewport": idx, "delta_yaw": -25.0})
                ))
            ),
            nav_btn(
                "右转 ▶",
                Message::Medical(MedicalMessage::Set3dAction(
                    json!({"viewport": idx, "delta_yaw": 25.0})
                ))
            ),
            nav_btn(
                "▲ 仰",
                Message::Medical(MedicalMessage::Set3dAction(
                    json!({"viewport": idx, "delta_pitch": 15.0})
                ))
            ),
            nav_btn(
                "▼ 俯",
                Message::Medical(MedicalMessage::Set3dAction(
                    json!({"viewport": idx, "delta_pitch": -15.0})
                ))
            ),
            nav_btn(
                "裁剪+",
                Message::Medical(MedicalMessage::Set3dAction(
                    json!({"viewport": idx, "delta_clip": 0.12})
                ))
            ),
            nav_btn(
                "重置",
                Message::Medical(MedicalMessage::Set3dAction(
                    json!({"viewport": idx, "reset": true})
                ))
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else {
        let pending_hint = if st.pending_viewport == Some(idx) && !st.pending_points.is_empty() {
            format!(
                " · 选点 {}/{}",
                st.pending_points.len(),
                st.active_tool.required_points()
            )
        } else {
            String::new()
        };
        row![
            nav_btn(
                "◀ 上一层",
                Message::Medical(MedicalMessage::StepSlice {
                    viewport: idx,
                    delta: -1
                })
            ),
            text(format!(
                "{} / {}{}",
                if vp.slice_count > 0 {
                    vp.slice_index + 1
                } else {
                    0
                },
                vp.slice_count,
                pending_hint
            ))
            .size(11.0)
            .font(mono_font())
            .color(nav_fg),
            nav_btn(
                "下一层 ▶",
                Message::Medical(MedicalMessage::StepSlice {
                    viewport: idx,
                    delta: 1
                })
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    };

    let footer = container(
        row![
            button(
                text(format!("VP{}", idx + 1))
                    .size(10.5)
                    .font(semibold_font())
                    .color(if is_active { accent } else { nav_fg }),
            )
            .padding([2, 6])
            .style(flat_button(
                if is_active {
                    Color::from_rgba8(16, 185, 129, 0.16)
                } else {
                    Color::TRANSPARENT
                },
                nav_hover,
                nav_fg,
                5.0.into()
            ))
            .on_press(Message::Medical(MedicalMessage::SelectViewport(idx))),
            space::horizontal(),
            middle_controls,
            space::horizontal(),
            text(if is_active { "活动" } else { "" })
                .size(10.0)
                .shaping(text::Shaping::Advanced)
                .color(accent),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([4, 8]))
    .width(Length::Fill)
    .style(move |_| flat_surface(nav_bg, 0.0.into()));

    let _ = p;
    container(
        column![stage, footer]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(bg_black.into()),
        border: Border {
            color: border_color,
            width: if is_active { 1.6 } else { 1.0 },
            radius: 8.0.into(),
        },
        ..Default::default()
    })
    .into()
}

pub fn view_mode_cn(id: &str) -> &'static str {
    match id {
        "coronal" => "冠位 Coronal",
        "sagittal" => "矢位 Sagittal",
        "volume3d" => "3D 容积",
        _ => "轴位 Axial",
    }
}

pub fn slab_mode_cn(id: &str) -> &'static str {
    match id {
        "mip" => "MIP",
        "min_ip" | "minip" => "MinIP",
        "average" => "AVG",
        _ => "薄层",
    }
}

pub fn vr_preset_cn(id: &str) -> &'static str {
    match id {
        "thorax" => "胸肺透视",
        "vessels" => "血管 CTA",
        "airways" => "气道气管树",
        "soft_tissue" => "软组织",
        "skin" => "体表皮肤",
        _ => "骨骼 3D",
    }
}

pub fn preset_cn(id: &str) -> &'static str {
    match id {
        "lung" => "肺窗",
        "mediastinum" => "纵隔窗",
        "bone" => "骨窗",
        "brain" => "脑窗",
        "abdomen" => "腹窗",
        "soft_tissue" => "软组织",
        "vessel" => "血管",
        "auto" => "自动",
        "custom" => "自定义",
        _ => "默认",
    }
}

pub fn lut_cn(id: &str) -> &'static str {
    match id {
        "hot_iron" => "热铁",
        "pet" => "PET",
        "rainbow" => "彩虹",
        "cool_blue" => "冷蓝",
        "bone_warm" => "暖骨",
        _ => "灰度",
    }
}

//! P1-2: Professional Interactive Animation Timeline Dock with 24fps Playback,
//! Draggable Playhead Scrubber, Multi-Track Keyframe Diamonds (Object / Camera / Lighting),
//! Interpolation Curve Selection, and Rigid-Body Preview/Reset.

use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{canvas as canvas_widget, column, container, row, space, text};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use qa_3d_core::{Edit, Interpolation};

use super::{edit, toolbar_pill};
use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, flat_surface, rgba};
use crate::views::{mono_font, semibold_font, ui_font};

struct TimelineScrubber {
    frame_start: u32,
    frame_end: u32,
    current_frame: u32,
    node_frames: Vec<u32>,
    camera_frames: Vec<u32>,
    lighting_frames: Vec<u32>,
    bg: Color,
    ink2: Color,
    accent: Color,
}

impl TimelineScrubber {
    const LABEL_W: f32 = 44.0;
    const PAD_R: f32 = 12.0;

    fn frame_to_x(&self, frame: u32, width: f32) -> f32 {
        let track_w = (width - Self::LABEL_W - Self::PAD_R).max(1.0);
        let span = self.frame_end.saturating_sub(self.frame_start).max(1) as f32;
        let t = (frame.saturating_sub(self.frame_start) as f32 / span).clamp(0.0, 1.0);
        Self::LABEL_W + t * track_w
    }

    fn x_to_frame(&self, local_x: f32, width: f32) -> u32 {
        let track_w = (width - Self::LABEL_W - Self::PAD_R).max(1.0);
        let t = ((local_x - Self::LABEL_W) / track_w).clamp(0.0, 1.0);
        let span = self.frame_end.saturating_sub(self.frame_start) as f32;
        (self.frame_start + (t * span).round() as u32).clamp(self.frame_start, self.frame_end)
    }
}

impl canvas::Program<Message> for TimelineScrubber {
    type State = bool; // dragging playhead

    fn update(
        &self,
        dragging: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                *dragging = true;
                let frame = self.x_to_frame(pos.x, bounds.width);
                Some(Action::publish(Message::Studio3D(Studio3DMessage::ScrubFrame(frame))).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if *dragging => {
                let local_x = position.x - bounds.x;
                let frame = self.x_to_frame(local_x, bounds.width);
                if frame != self.current_frame {
                    Some(Action::publish(Message::Studio3D(Studio3DMessage::ScrubFrame(frame))).and_capture())
                } else {
                    Some(Action::capture())
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(iced::window::Event::Unfocused)
                if *dragging =>
            {
                *dragging = false;
                Some(Action::capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;

        // Track background
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.bg);

        // Ruler bar (top 16px)
        let ruler_h = 16.0;
        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(w, ruler_h),
            Color::from_rgba(0.0, 0.0, 0.0, 0.04),
        );

        let span = self.frame_end.saturating_sub(self.frame_start).max(1);
        let step = if span <= 60 { 5 } else if span <= 150 { 10 } else { 20 };
        let mut f = self.frame_start;
        while f <= self.frame_end {
            let x = self.frame_to_x(f, w);
            frame.stroke(
                &Path::line(Point::new(x, ruler_h - 5.0), Point::new(x, h)),
                Stroke::default()
                    .with_width(1.0)
                    .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.06)),
            );
            frame.fill_text(Text {
                content: format!("{f}"),
                position: Point::new(x + 2.0, 2.0),
                color: self.ink2,
                size: 9.5.into(),
                ..Text::default()
            });
            if f == self.frame_start && f % step != 0 {
                f = ((f / step) + 1) * step;
            } else {
                f += step;
            }
        }

        // 3 Track rows: Object (amber), Camera (blue), Lighting (emerald)
        let tracks: [(&str, &[u32], Color); 3] = [
            ("物体", &self.node_frames, Color::from_rgb8(217, 119, 6)),
            ("相机", &self.camera_frames, Color::from_rgb8(37, 99, 235)),
            ("灯光", &self.lighting_frames, Color::from_rgb8(16, 155, 98)),
        ];
        let row_h = ((h - ruler_h) / 3.0).max(12.0);
        for (idx, (label, keys, col)) in tracks.iter().enumerate() {
            let y_top = ruler_h + idx as f32 * row_h;
            let y_mid = y_top + row_h * 0.5;
            if idx % 2 == 1 {
                frame.fill_rectangle(
                    Point::new(0.0, y_top),
                    Size::new(w, row_h),
                    Color::from_rgba(0.0, 0.0, 0.0, 0.025),
                );
            }
            frame.fill_text(Text {
                content: (*label).to_owned(),
                position: Point::new(6.0, y_top + 2.0),
                color: *col,
                size: 10.0.into(),
                ..Text::default()
            });
            // Draw range bar connecting first & last keyframe
            if keys.len() >= 2 {
                let x0 = self.frame_to_x(*keys.first().unwrap(), w);
                let x1 = self.frame_to_x(*keys.last().unwrap(), w);
                frame.fill_rectangle(
                    Point::new(x0, y_mid - 1.5),
                    Size::new((x1 - x0).max(1.0), 3.0),
                    Color { a: 0.25, ..*col },
                );
            }
            // Draw diamond markers for every keyframe
            for &kf in *keys {
                let x = self.frame_to_x(kf, w);
                let r = 4.2;
                let diamond = Path::new(|b| {
                    b.move_to(Point::new(x, y_mid - r));
                    b.line_to(Point::new(x + r, y_mid));
                    b.line_to(Point::new(x, y_mid + r));
                    b.line_to(Point::new(x - r, y_mid));
                    b.close();
                });
                let fill = if kf == self.current_frame {
                    Color::from_rgb8(239, 68, 68)
                } else {
                    *col
                };
                frame.fill(&diamond, fill);
            }
        }

        // Playhead vertical cursor + top handle triangle
        let px = self.frame_to_x(self.current_frame, w);
        frame.stroke(
            &Path::line(Point::new(px, 0.0), Point::new(px, h)),
            Stroke::default().with_width(2.0).with_color(self.accent),
        );
        let head = Path::new(|b| {
            b.move_to(Point::new(px - 5.5, 0.0));
            b.line_to(Point::new(px + 5.5, 0.0));
            b.line_to(Point::new(px, 8.5));
            b.close();
        });
        frame.fill(&head, self.accent);

        vec![frame.into_geometry()]
    }
}

pub(super) fn view_timeline_bar<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let tl = &st.scene.timeline;
    let cur = tl.current_frame;
    let start = tl.frame_start;
    let end = tl.frame_end;
    let prev = cur.saturating_sub(1).max(start);
    let next = (cur + 1).min(end);
    let key_count: usize = tl.node_tracks.values().map(Vec::len).sum::<usize>()
        + tl.camera_track.len()
        + tl.lighting_track.len();
    let phys_active = st.physics_preview.is_some();
    let interp = st.timeline_interp;

    let mut node_frames: Vec<u32> = tl
        .node_tracks
        .values()
        .flat_map(|v| v.iter().map(|k| k.frame))
        .collect();
    node_frames.sort_unstable();
    node_frames.dedup();
    let camera_frames: Vec<u32> = tl.camera_track.iter().map(|k| k.frame).collect();
    let lighting_frames: Vec<u32> = tl.lighting_track.iter().map(|k| k.frame).collect();

    let transport = row![
        text("时间轴")
            .size(11.2)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_1)),
        toolbar_pill(
            if st.timeline_playing { "⏸ 暂停" } else { "▶ 播放" },
            st.timeline_playing,
            p,
            Message::Studio3D(Studio3DMessage::ToggleTimelinePlay),
        ),
        toolbar_pill("⏮", cur == start, p, Message::Studio3D(Studio3DMessage::ScrubFrame(start))),
        toolbar_pill("◀", false, p, Message::Studio3D(Studio3DMessage::ScrubFrame(prev))),
        toolbar_pill("▶", false, p, Message::Studio3D(Studio3DMessage::ScrubFrame(next))),
        toolbar_pill("⏭", cur == end, p, Message::Studio3D(Studio3DMessage::ScrubFrame(end))),
        text(format!("帧 {cur}/{end} · {}fps · {key_count} 关键帧", tl.fps))
            .size(10.6)
            .font(mono_font())
            .color(rgba(p.ink_2)),
        toolbar_pill(
            "线性",
            interp == Interpolation::Linear,
            p,
            Message::Studio3D(Studio3DMessage::SetTimelineInterp(Interpolation::Linear)),
        ),
        toolbar_pill(
            "缓入缓出",
            interp == Interpolation::EaseInOut,
            p,
            Message::Studio3D(Studio3DMessage::SetTimelineInterp(Interpolation::EaseInOut)),
        ),
        toolbar_pill(
            "阶跃",
            interp == Interpolation::Step,
            p,
            Message::Studio3D(Studio3DMessage::SetTimelineInterp(Interpolation::Step)),
        ),
        toolbar_pill(
            "+ 物体帧",
            false,
            p,
            edit(Edit::SetKeyframe {
                frame: cur,
                interpolation: Some(interp),
                target: "node".into(),
                transform: None,
                camera: None,
                lighting: None,
            }),
        ),
        toolbar_pill(
            "+ 相机帧",
            false,
            p,
            edit(Edit::SetKeyframe {
                frame: cur,
                interpolation: Some(interp),
                target: "camera".into(),
                transform: None,
                camera: None,
                lighting: None,
            }),
        ),
        toolbar_pill(
            "+ 灯光帧",
            false,
            p,
            edit(Edit::SetKeyframe {
                frame: cur,
                interpolation: Some(interp),
                target: "lighting".into(),
                transform: None,
                camera: None,
                lighting: None,
            }),
        ),
        toolbar_pill(
            "删帧",
            false,
            p,
            Message::Studio3D(Studio3DMessage::DeleteKeyframeAtCurrent("all".into())),
        ),
        space::horizontal(),
        toolbar_pill(
            if phys_active { "物理预览中" } else { "刚体预览" },
            phys_active,
            p,
            Message::Studio3D(Studio3DMessage::SimulatePhysicsPreview(cur.max(24))),
        ),
        toolbar_pill(
            "刚体复位",
            false,
            p,
            Message::Studio3D(Studio3DMessage::ResetPhysicsPreview),
        ),
        text(if phys_active { "预览不改原姿" } else { "拖动轨道可实时预览" })
            .size(10.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_3)),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let scrubber = canvas_widget(TimelineScrubber {
        frame_start: start,
        frame_end: end,
        current_frame: cur,
        node_frames,
        camera_frames,
        lighting_frames,
        bg: p.bg_tint_panel,
        ink2: rgba(p.ink_3),
        accent: Color::from_rgb8(220, 38, 38),
    })
    .width(Length::Fill)
    .height(Length::Fixed(62.0));

    container(column![transport, scrubber].spacing(5).width(Length::Fill))
        .padding([6, 12])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
        .into()
}

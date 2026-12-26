//! P1-2: Professional Interactive Animation Timeline Dock with 24fps Playback,
//! Draggable Playhead Scrubber, Multi-Track Keyframe Diamonds (Object / Camera / Lighting),
//! Interpolation Curve Selection, and Rigid-Body Preview/Reset.

use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{canvas as canvas_widget, column, container, row, space, text};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use qa_3d_core::Interpolation;

use super::icons::{CORAL_ACCENT, ToolIcon, ceramic_icon_btn, paper_card, subtle_pill};
use super::toolbar_pill;
use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, rgba};
use crate::views::mono_font;

struct TimelineScrubber {
    frame_start: u32,
    frame_end: u32,
    current_frame: u32,
    /// Keyframes belonging strictly to the currently selected object (editable / draggable).
    selected_node_frames: Vec<u32>,
    /// Deduplicated summary keyframes across all objects (read-only overview; NEVER draggable).
    summary_node_frames: Vec<u32>,
    camera_frames: Vec<u32>,
    lighting_frames: Vec<u32>,
    active_track: String,
    bg: Color,
    ink2: Color,
    accent: Color,
}

impl TimelineScrubber {
    const LABEL_W: f32 = 44.0;
    const PAD_R: f32 = 12.0;
    const RULER_H: f32 = 16.0;
    const ROW_COUNT: f32 = 4.0;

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

    fn row_at(&self, pos: Point, bounds: Rectangle) -> Option<usize> {
        if bounds.height <= 34.0 || pos.y < Self::RULER_H {
            return None;
        }
        let row_h = ((bounds.height - Self::RULER_H) / Self::ROW_COUNT).max(12.0);
        let row = ((pos.y - Self::RULER_H) / row_h).floor() as usize;
        (row < 4).then_some(row)
    }

    fn editable_track_for_row(row: usize) -> Option<&'static str> {
        match row {
            0 => Some("node"),
            // Row 1 is the read-only all-objects summary track; never editable/draggable.
            2 => Some("camera"),
            3 => Some("lighting"),
            _ => None,
        }
    }

    fn track_keys(&self, track: &str) -> &[u32] {
        match track {
            "node" => &self.selected_node_frames,
            "camera" => &self.camera_frames,
            "lighting" => &self.lighting_frames,
            _ => &[],
        }
    }

    fn hit_keyframe(&self, pos: Point, bounds: Rectangle) -> Option<(&'static str, u32)> {
        if bounds.height <= 34.0 || pos.y < Self::RULER_H || pos.x < Self::LABEL_W - 6.0 {
            return None;
        }
        let row = self.row_at(pos, bounds)?;
        let track = Self::editable_track_for_row(row)?;
        let keys = self.track_keys(track);
        let mut best: Option<(f32, u32)> = None;
        for &kf in keys {
            let kx = self.frame_to_x(kf, bounds.width);
            let dist = (pos.x - kx).abs();
            if dist <= 8.0 && best.is_none_or(|(bd, _)| dist < bd) {
                best = Some((dist, kf));
            }
        }
        best.map(|(_, kf)| (track, kf))
    }
}

#[derive(Debug, Clone, Copy)]
struct DraggedKeyframe {
    track: &'static str,
    origin_frame: u32,
    target_frame: u32,
}

#[derive(Default)]
struct TimelineDragState {
    dragging_playhead: bool,
    dragging_key: Option<DraggedKeyframe>,
}

impl canvas::Program<Message> for TimelineScrubber {
    type State = TimelineDragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                if let Some((track, origin_frame)) = self.hit_keyframe(pos, bounds) {
                    state.dragging_key = Some(DraggedKeyframe {
                        track,
                        origin_frame,
                        target_frame: origin_frame,
                    });
                    state.dragging_playhead = false;
                    return Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::ScrubFrame(origin_frame)))
                            .and_capture(),
                    );
                }
                // Clicking an editable track label switches active target track for scoped keyframe deletion.
                if pos.x < Self::LABEL_W
                    && let Some(row) = self.row_at(pos, bounds)
                    && let Some(track) = Self::editable_track_for_row(row)
                {
                    state.dragging_playhead = false;
                    state.dragging_key = None;
                    return Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::SetTimelineActiveTrack(
                            track.into(),
                        )))
                        .and_capture(),
                    );
                }
                state.dragging_playhead = true;
                state.dragging_key = None;
                let frame = self.x_to_frame(pos.x, bounds.width);
                Some(Action::publish(Message::Studio3D(Studio3DMessage::ScrubFrame(frame))).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let local_x = position.x - bounds.x;
                if let Some(dk) = state.dragging_key.as_mut() {
                    let frame = self.x_to_frame(local_x, bounds.width);
                    dk.target_frame = frame;
                    return Some(Action::request_redraw().and_capture());
                }
                if state.dragging_playhead {
                    let frame = self.x_to_frame(local_x, bounds.width);
                    if frame != self.current_frame {
                        return Some(
                            Action::publish(Message::Studio3D(Studio3DMessage::ScrubFrame(frame)))
                                .and_capture(),
                        );
                    }
                    return Some(Action::capture());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(dk) = state.dragging_key.take() {
                    if dk.target_frame != dk.origin_frame {
                        return Some(
                            Action::publish(Message::Studio3D(Studio3DMessage::MoveKeyframe {
                                target: dk.track.into(),
                                from_frame: dk.origin_frame,
                                to_frame: dk.target_frame,
                            }))
                            .and_capture(),
                        );
                    }
                    return Some(Action::request_redraw().and_capture());
                }
                if state.dragging_playhead {
                    state.dragging_playhead = false;
                    return Some(Action::capture());
                }
                None
            }
            Event::Window(iced::window::Event::Unfocused)
                if state.dragging_playhead || state.dragging_key.is_some() =>
            {
                state.dragging_playhead = false;
                state.dragging_key = None;
                Some(Action::request_redraw())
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
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;

        // Compact single-rail mode for the collapsed 34px timeline strip
        if h <= 34.0 {
            let y_mid = h * 0.5;
            let x0 = self.frame_to_x(self.frame_start, w);
            let x1 = self.frame_to_x(self.frame_end, w);
            frame.fill_rectangle(
                Point::new(x0, y_mid - 1.0),
                Size::new((x1 - x0).max(1.0), 2.0),
                self.ink2.scale_alpha(0.32),
            );
            let tracks: [(&[u32], Color); 3] = [
                (&self.summary_node_frames, CORAL_ACCENT),
                (&self.camera_frames, Color::from_rgb8(58, 143, 166)),
                (&self.lighting_frames, Color::from_rgb8(18, 151, 111)),
            ];
            for (keys, col) in tracks {
                for &kf in keys {
                    let x = self.frame_to_x(kf, w);
                    let r = 4.0;
                    let diamond = Path::new(|b| {
                        b.move_to(Point::new(x, y_mid - r));
                        b.line_to(Point::new(x + r, y_mid));
                        b.line_to(Point::new(x, y_mid + r));
                        b.line_to(Point::new(x - r, y_mid));
                        b.close();
                    });
                    frame.fill(&diamond, col);
                }
            }
            let px = self.frame_to_x(self.current_frame, w);
            frame.stroke(
                &Path::line(Point::new(px, 3.0), Point::new(px, h - 3.0)),
                Stroke::default().with_width(1.8).with_color(self.accent),
            );
            let head = Path::new(|b| {
                b.move_to(Point::new(px - 4.0, 2.0));
                b.line_to(Point::new(px + 4.0, 2.0));
                b.line_to(Point::new(px, 7.0));
                b.close();
            });
            frame.fill(&head, self.accent);
            return vec![frame.into_geometry()];
        }

        // Track background
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.bg);

        // Ruler bar (top 16px)
        let ruler_h = Self::RULER_H;
        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(w, ruler_h),
            self.ink2.scale_alpha(0.08),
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
                    .with_color(self.ink2.scale_alpha(0.14)),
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

        // 4 Track rows: Selected Object (amber), All-Objects Summary (read-only muted), Camera (blue), Lighting (emerald)
        let tracks: [(&str, Option<&str>, &[u32], Color, bool); 4] = [
            ("选中", Some("node"), &self.selected_node_frames, Color::from_rgb8(217, 119, 6), false),
            ("汇总", None, &self.summary_node_frames, Color::from_rgb8(148, 128, 108), true),
            ("相机", Some("camera"), &self.camera_frames, Color::from_rgb8(37, 99, 235), false),
            ("灯光", Some("lighting"), &self.lighting_frames, Color::from_rgb8(16, 155, 98), false),
        ];
        let row_h = ((h - ruler_h) / Self::ROW_COUNT).max(12.0);
        for (idx, (label, track_key, keys, col, read_only)) in tracks.iter().enumerate() {
            let y_top = ruler_h + idx as f32 * row_h;
            let y_mid = y_top + row_h * 0.5;
            let is_active = track_key.is_some_and(|k| k == self.active_track);
            if is_active {
                frame.fill_rectangle(
                    Point::new(0.0, y_top),
                    Size::new(w, row_h),
                    Color { a: 0.08, ..*col },
                );
            } else if idx % 2 == 1 {
                frame.fill_rectangle(
                    Point::new(0.0, y_top),
                    Size::new(w, row_h),
                    self.ink2.scale_alpha(0.05),
                );
            }
            frame.fill_text(Text {
                content: if is_active { format!("•{label}") } else { (*label).to_owned() },
                position: Point::new(4.0, y_top + 1.5),
                color: *col,
                size: 9.6.into(),
                ..Text::default()
            });
            // Draw range bar connecting first & last keyframe
            if keys.len() >= 2 {
                let x0 = self.frame_to_x(*keys.first().unwrap(), w);
                let x1 = self.frame_to_x(*keys.last().unwrap(), w);
                frame.fill_rectangle(
                    Point::new(x0, y_mid - 1.5),
                    Size::new((x1 - x0).max(1.0), 3.0),
                    Color { a: if *read_only { 0.16 } else { 0.25 }, ..*col },
                );
            }
            // Draw diamond markers for every keyframe (summary row uses hollow stroke markers)
            for &kf in *keys {
                let x = self.frame_to_x(kf, w);
                let r = if *read_only { 3.4 } else { 4.2 };
                let diamond = Path::new(|b| {
                    b.move_to(Point::new(x, y_mid - r));
                    b.line_to(Point::new(x + r, y_mid));
                    b.line_to(Point::new(x, y_mid + r));
                    b.line_to(Point::new(x - r, y_mid));
                    b.close();
                });
                if *read_only {
                    frame.stroke(
                        &diamond,
                        Stroke::default().with_width(1.3).with_color(*col),
                    );
                } else {
                    let fill = if kf == self.current_frame {
                        Color::from_rgb8(239, 68, 68)
                    } else {
                        *col
                    };
                    frame.fill(&diamond, fill);
                }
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

        // Highlight ghost diamond when dragging a keyframe directly on its track (warn on conflict)
        if let Some(dk) = state.dragging_key {
            let row = match dk.track {
                "node" => 0usize,
                "camera" => 2,
                _ => 3,
            };
            let conflict = dk.target_frame != dk.origin_frame
                && self.track_keys(dk.track).contains(&dk.target_frame);
            let ghost_col = if conflict {
                Color::from_rgb8(220, 38, 38)
            } else {
                Color::from_rgb8(234, 88, 12)
            };
            let y_mid = ruler_h + row as f32 * row_h + row_h * 0.5;
            let gx = self.frame_to_x(dk.target_frame, w);
            let r = 5.5;
            let ghost = Path::new(|b| {
                b.move_to(Point::new(gx, y_mid - r));
                b.line_to(Point::new(gx + r, y_mid));
                b.line_to(Point::new(gx, y_mid + r));
                b.line_to(Point::new(gx - r, y_mid));
                b.close();
            });
            frame.fill(&ghost, ghost_col);
            frame.fill_text(Text {
                content: if conflict {
                    format!("⚠冲突({})", dk.target_frame)
                } else {
                    format!("→{}", dk.target_frame)
                },
                position: Point::new(gx + 7.0, y_mid - 6.0),
                color: ghost_col,
                size: 9.8.into(),
                ..Text::default()
            });
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.dragging_key.is_some() || state.dragging_playhead {
            return mouse::Interaction::Grabbing;
        }
        if let Some(pos) = cursor.position_in(bounds)
            && self.hit_keyframe(pos, bounds).is_some()
        {
            return mouse::Interaction::Grab;
        }
        mouse::Interaction::default()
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

    let selected_node_frames: Vec<u32> = st
        .scene
        .selected_id
        .and_then(|id| tl.node_tracks.get(&id))
        .map(|v| v.iter().map(|k| k.frame).collect())
        .unwrap_or_default();
    let mut summary_node_frames: Vec<u32> = tl
        .node_tracks
        .values()
        .flat_map(|v| v.iter().map(|k| k.frame))
        .collect();
    summary_node_frames.sort_unstable();
    summary_node_frames.dedup();
    let camera_frames: Vec<u32> = tl.camera_track.iter().map(|k| k.frame).collect();
    let lighting_frames: Vec<u32> = tl.lighting_track.iter().map(|k| k.frame).collect();
    let active_track = st.timeline_active_track.as_str();
    let del_label = match active_track {
        "camera" => "删相机帧",
        "lighting" => "删灯光帧",
        _ => "删物体帧",
    };

    let transport = row![
        toolbar_pill(
            if st.timeline_playing { "⏸" } else { "▶" },
            st.timeline_playing,
            p,
            Message::Studio3D(Studio3DMessage::ToggleTimelinePlay),
        ),
        toolbar_pill("⏮", cur == start, p, Message::Studio3D(Studio3DMessage::ScrubFrame(start))),
        toolbar_pill("◀", false, p, Message::Studio3D(Studio3DMessage::ScrubFrame(prev))),
        toolbar_pill("▶", false, p, Message::Studio3D(Studio3DMessage::ScrubFrame(next))),
        toolbar_pill("⏭", cur == end, p, Message::Studio3D(Studio3DMessage::ScrubFrame(end))),
        text(format!("{cur}/{end} · {key_count}帧"))
            .size(10.4)
            .font(mono_font())
            .color(rgba(p.ink_2)),
        toolbar_pill(
            "线性",
            interp == Interpolation::Linear,
            p,
            Message::Studio3D(Studio3DMessage::SetTimelineInterp(Interpolation::Linear)),
        ),
        toolbar_pill(
            "缓动",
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
            "+物体",
            active_track == "node",
            p,
            Message::Studio3D(Studio3DMessage::InsertKeyframeAtCurrent("node".into())),
        ),
        toolbar_pill(
            "+相机",
            active_track == "camera",
            p,
            Message::Studio3D(Studio3DMessage::InsertKeyframeAtCurrent("camera".into())),
        ),
        toolbar_pill(
            "+灯光",
            active_track == "lighting",
            p,
            Message::Studio3D(Studio3DMessage::InsertKeyframeAtCurrent("lighting".into())),
        ),
        toolbar_pill(
            del_label,
            false,
            p,
            Message::Studio3D(Studio3DMessage::DeleteKeyframeAtCurrent(
                st.timeline_active_track.clone(),
            )),
        ),
        space::horizontal(),
        toolbar_pill(
            if phys_active { "物理中" } else { "刚体" },
            phys_active,
            p,
            Message::Studio3D(Studio3DMessage::SimulatePhysicsPreview(cur)),
        ),
        toolbar_pill(
            "复位",
            false,
            p,
            Message::Studio3D(Studio3DMessage::ResetPhysicsPreview),
        ),
        subtle_pill(
            "收起 ▾",
            false,
            p,
            Message::Studio3D(Studio3DMessage::ToggleTimelineExpanded),
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let scrubber = canvas_widget(TimelineScrubber {
        frame_start: start,
        frame_end: end,
        current_frame: cur,
        selected_node_frames,
        summary_node_frames,
        camera_frames,
        lighting_frames,
        active_track: st.timeline_active_track.clone(),
        bg: p.bg_tint_panel,
        ink2: rgba(p.ink_3),
        accent: CORAL_ACCENT,
    })
    .width(Length::Fill)
    .height(Length::Fixed(78.0));

    container(column![transport, scrubber].spacing(5).width(Length::Fill))
        .padding([7, 12])
        .width(Length::Fill)
        .style(move |_| paper_card(p, 11.0))
        .into()
}

/// Ultra-slim 34px collapsed ceramic timeline strip shown in Modeling mode so the 3D stage breathes.
pub(super) fn view_timeline_strip<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let tl = &st.scene.timeline;
    let cur = tl.current_frame;
    let start = tl.frame_start;
    let end = tl.frame_end;

    let mut summary_node_frames: Vec<u32> = tl
        .node_tracks
        .values()
        .flat_map(|v| v.iter().map(|k| k.frame))
        .collect();
    summary_node_frames.sort_unstable();
    summary_node_frames.dedup();
    let camera_frames: Vec<u32> = tl.camera_track.iter().map(|k| k.frame).collect();
    let lighting_frames: Vec<u32> = tl.lighting_track.iter().map(|k| k.frame).collect();

    let mini_scrubber = canvas_widget(TimelineScrubber {
        frame_start: start,
        frame_end: end,
        current_frame: cur,
        selected_node_frames: Vec::new(),
        summary_node_frames,
        camera_frames,
        lighting_frames,
        active_track: st.timeline_active_track.clone(),
        bg: Color::TRANSPARENT,
        ink2: rgba(p.ink_3),
        accent: CORAL_ACCENT,
    })
    .width(Length::Fill)
    .height(Length::Fixed(24.0));

    container(
        row![
            ceramic_icon_btn(
                if st.timeline_playing {
                    ToolIcon::Pause
                } else {
                    ToolIcon::Play
                },
                if st.timeline_playing { "暂停" } else { "播放时间轴" },
                st.timeline_playing,
                true,
                26.0,
                p,
                Message::Studio3D(Studio3DMessage::ToggleTimelinePlay),
            ),
            text(format!("帧 {cur} / {end} · {}fps", tl.fps))
                .size(10.8)
                .font(mono_font())
                .color(rgba(p.ink_2)),
            mini_scrubber,
            subtle_pill(
                "展开时间轴 ▴",
                false,
                p,
                Message::Studio3D(Studio3DMessage::ToggleTimelineExpanded),
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([4, 10])
    .width(Length::Fill)
    .style(move |_| paper_card(p, 10.0))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use canvas::Program;

    #[test]
    fn dragging_keyframe_diamond_publishes_move_keyframe_and_summary_track_is_read_only() {
        let scrubber = TimelineScrubber {
            frame_start: 1,
            frame_end: 100,
            current_frame: 1,
            selected_node_frames: vec![20],
            summary_node_frames: vec![20, 40],
            camera_frames: vec![],
            lighting_frames: vec![],
            active_track: "node".into(),
            bg: Color::WHITE,
            ink2: Color::BLACK,
            accent: Color::BLACK,
        };
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(600.0, 78.0));
        let row_h = (bounds.height - TimelineScrubber::RULER_H) / TimelineScrubber::ROW_COUNT;
        let mut state = TimelineDragState::default();
        let x20 = scrubber.frame_to_x(20, bounds.width);
        let x40 = scrubber.frame_to_x(40, bounds.width);
        let x60 = scrubber.frame_to_x(60, bounds.width);
        let y_selected = TimelineScrubber::RULER_H + row_h * 0.5;
        let y_summary = TimelineScrubber::RULER_H + row_h * 1.5;

        // 1. Clicking/dragging on summary track (row 1) MUST NOT start keyframe drag
        let _ = scrubber.update(
            &mut state,
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            bounds,
            mouse::Cursor::Available(Point::new(x40, y_summary)),
        );
        assert!(state.dragging_key.is_none(), "summary track must remain read-only");
        let _ = scrubber.update(
            &mut state,
            &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            bounds,
            mouse::Cursor::Available(Point::new(x40, y_summary)),
        );

        // 2. Dragging on selected object track (row 0) publishes MoveKeyframe("node")
        let _ = scrubber.update(
            &mut state,
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            bounds,
            mouse::Cursor::Available(Point::new(x20, y_selected)),
        );
        assert!(state.dragging_key.is_some());
        let _ = scrubber.update(
            &mut state,
            &Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(x60, y_selected),
            }),
            bounds,
            mouse::Cursor::Available(Point::new(x60, y_selected)),
        );
        let rel = scrubber
            .update(
                &mut state,
                &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                bounds,
                mouse::Cursor::Available(Point::new(x60, y_selected)),
            )
            .expect("releasing dragged keyframe must publish MoveKeyframe");
        assert!(matches!(
            rel.into_inner().0,
            Some(Message::Studio3D(Studio3DMessage::MoveKeyframe {
                target,
                from_frame: 20,
                to_frame: 60,
            })) if target == "node"
        ));
    }
}

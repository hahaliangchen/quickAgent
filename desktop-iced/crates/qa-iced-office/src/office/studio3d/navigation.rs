//! One input layer for the native shader and the letterboxed software preview.
use super::gizmo::{Gizmo, Handle};
use super::orientation_cube::OrientationCube;
use crate::state::{Message, Studio3DMessage as Msg, ViewportTool};
use iced::widget::canvas::{self, Action};
use iced::{Event, Point, Rectangle, Renderer, Theme, keyboard, mouse};
use qa_3d_core::{Edit, StandardView};

#[derive(Default)]
pub(super) struct Navigation {
    pub cage: Option<super::elements::Cage>,
    pub gizmo: Option<Gizmo>,
    pub orientation: OrientationCube,
    pub revision: u64,
    pub extend: bool,
    pub tool: ViewportTool,
    pub software: bool,
    pub viewport_aspect: f32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Drag {
    button: mouse::Button,
    tool: ViewportTool,
    start: Point,
    last: Point,
    moved: bool,
    handle: Option<Handle>,
    revision: u64,
    extend: bool,
}

impl Navigation {
    fn target_command(&self, cmd: Edit) -> Edit {
        match cmd {
            Edit::Translate { delta } if self.cage.is_some() => Edit::MoveElements { delta },
            _ => cmd,
        }
    }
    fn image_bounds(&self, bounds: Rectangle) -> Rectangle {
        if !self.software {
            return bounds;
        }
        // Match ContentFit::Contain on the 960x540 offscreen image.
        let width = bounds.width.min(bounds.height * 16.0 / 9.0);
        let height = width * 9.0 / 16.0;
        Rectangle {
            x: bounds.x + (bounds.width - width) * 0.5,
            y: bounds.y + (bounds.height - height) * 0.5,
            width,
            height,
        }
    }
}

fn publish(msg: Msg) -> Option<Action<Message>> {
    Some(Action::publish(Message::Studio3D(msg)).and_capture())
}

impl canvas::Program<Message> for Navigation {
    type State = Option<Drag>;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let image = self.image_bounds(bounds);
        let height = image.height.max(1.0);
        let width = image.width.max(1.0);
        let aspect = width / height;
        if matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) && (aspect - self.viewport_aspect).abs() > 0.0001
        {
            return Some(Action::publish(Message::Studio3D(Msg::ViewportAspect(
                aspect,
            ))));
        }
        let zoom = |lines, anchor: Point| Msg::ZoomAt {
            lines,
            norm_x: (anchor.x - image.x) / width,
            norm_y: (anchor.y - image.y) / height,
            aspect,
        };
        match event {
            Event::Window(iced::window::Event::Unfocused)
            | Event::Mouse(mouse::Event::CursorLeft) => {
                let drag = state.take();
                if let Some(drag) = drag {
                    if drag.tool == ViewportTool::TexturePaint {
                        return publish(Msg::EndPaintStroke);
                    }
                    if drag.handle.is_some() {
                        return publish(Msg::FinishDrag(drag.revision, None));
                    }
                    return Some(Action::request_redraw());
                }
                if self.extend {
                    return publish(Msg::ExtendSelection(false));
                }
                None
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(mods)) => {
                let extend = mods.shift() || mods.command();
                if self.extend != extend {
                    return Some(Action::publish(Message::Studio3D(Msg::ExtendSelection(
                        extend,
                    ))));
                }
                None
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                if let Some(drag) = state.take() {
                    if drag.tool == ViewportTool::TexturePaint {
                        return publish(Msg::EndPaintStroke);
                    }
                    return publish(Msg::FinishDrag(drag.revision, None));
                }
                None
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if state.is_none()
                    && cursor.is_over(image)
                    && modifiers.is_empty() =>
            {
                match key.as_ref() {
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                        publish(Msg::FlyCamera { forward: 1.0, right: 0.0, up: 0.0 })
                    }
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("s") => {
                        publish(Msg::FlyCamera { forward: -1.0, right: 0.0, up: 0.0 })
                    }
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("a") => {
                        publish(Msg::FlyCamera { forward: 0.0, right: -1.0, up: 0.0 })
                    }
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("d") => {
                        publish(Msg::FlyCamera { forward: 0.0, right: 1.0, up: 0.0 })
                    }
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("q") => {
                        publish(Msg::FlyCamera { forward: 0.0, right: 0.0, up: -1.0 })
                    }
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("e") => {
                        publish(Msg::FlyCamera { forward: 0.0, right: 0.0, up: 1.0 })
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowUp) => {
                        publish(Msg::FlyCamera { forward: 0.0, right: 0.0, up: 1.0 })
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowDown) => {
                        publish(Msg::FlyCamera { forward: 0.0, right: 0.0, up: -1.0 })
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowLeft) => {
                        publish(Msg::FlyCamera { forward: 0.0, right: -1.0, up: 0.0 })
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowRight) => {
                        publish(Msg::FlyCamera { forward: 0.0, right: 1.0, up: 0.0 })
                    }
                    keyboard::Key::Character(c) if c.eq_ignore_ascii_case("f") => {
                        publish(Msg::FocusSelected(aspect))
                    }
                    keyboard::Key::Character(c) if c == "1" => publish(Msg::Edit(Edit::SetView {
                        view: StandardView::Front,
                        orthographic: Some(true),
                    })),
                    keyboard::Key::Character(c) if c == "3" => publish(Msg::Edit(Edit::SetView {
                        view: StandardView::Right,
                        orthographic: Some(true),
                    })),
                    keyboard::Key::Character(c) if c == "7" => publish(Msg::Edit(Edit::SetView {
                        view: StandardView::Top,
                        orthographic: Some(true),
                    })),
                    keyboard::Key::Character(c) if c == "5" => publish(Msg::ToggleProjection),
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let start = cursor.position_over(image)?;
                if *button == mouse::Button::Left
                    && state.is_none()
                    && let Some(view) = self.orientation.hit(image, start)
                {
                    return publish(Msg::Edit(Edit::SetView {
                        view,
                        orthographic: Some(true),
                    }));
                }
                let tool = match button {
                    mouse::Button::Left if self.extend && self.tool == ViewportTool::Orbit => {
                        ViewportTool::Pan
                    }
                    mouse::Button::Left => self.tool,
                    mouse::Button::Right | mouse::Button::Middle => ViewportTool::Pan,
                    _ => return None,
                };
                // Both the press and every motion use WINDOW coordinates, even outside
                // the image. Only picking and zoom anchors need image-local positions.
                if state.is_none() {
                    if *button == mouse::Button::Left && tool == ViewportTool::TexturePaint {
                        let norm_x = ((start.x - image.x) / width).clamp(0.0, 1.0);
                        let norm_y = ((start.y - image.y) / height).clamp(0.0, 1.0);
                        *state = Some(Drag {
                            button: *button,
                            tool,
                            start,
                            last: start,
                            moved: true,
                            handle: None,
                            revision: self.revision,
                            extend: false,
                        });
                        return publish(Msg::PaintSurfaceAt {
                            norm_x,
                            norm_y,
                            aspect,
                            begin_stroke: true,
                        });
                    }
                    let handle = if *button == mouse::Button::Left
                        && tool != ViewportTool::BoxSelect
                        && tool != ViewportTool::TexturePaint
                        && tool != ViewportTool::Pan
                        && !self.extend
                    {
                        self.gizmo.and_then(|g| g.hit(image, start))
                    } else {
                        None
                    };
                    *state = Some(Drag {
                        button: *button,
                        tool,
                        start,
                        last: start,
                        moved: false,
                        handle,
                        revision: self.revision,
                        extend: self.extend,
                    });
                }
                Some(Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let Some(drag) = state.as_mut() else {
                    if self.gizmo.is_some()
                        || self.tool == ViewportTool::TexturePaint
                        || OrientationCube::contains_region(image, *position)
                    {
                        return Some(Action::request_redraw());
                    }
                    return None;
                };
                if drag.tool == ViewportTool::TexturePaint {
                    if position.distance(drag.last) >= 3.0 {
                        drag.last = *position;
                        let norm_x = ((position.x - image.x) / width).clamp(0.0, 1.0);
                        let norm_y = ((position.y - image.y) / height).clamp(0.0, 1.0);
                        return publish(Msg::PaintSurfaceAt {
                            norm_x,
                            norm_y,
                            aspect,
                            begin_stroke: false,
                        });
                    }
                    return Some(Action::request_redraw().and_capture());
                }
                if drag.revision != self.revision {
                    *state = None;
                    return Some(Action::request_redraw());
                }
                if !drag.moved && position.distance(drag.start) <= 4.0 {
                    return Some(Action::capture());
                }
                drag.moved = true;
                let dx = position.x - drag.last.x;
                let dy = position.y - drag.last.y;
                drag.last = *position;
                if let Some(handle) = drag.handle {
                    return handle.command(drag.start, *position).map_or_else(
                        || Some(Action::capture()),
                        |cmd| publish(Msg::PreviewDrag(drag.revision, self.target_command(cmd))),
                    );
                }
                match drag.tool {
                    ViewportTool::BoxSelect => Some(Action::request_redraw().and_capture()),
                    ViewportTool::TexturePaint => Some(Action::request_redraw().and_capture()),
                    ViewportTool::Orbit => publish(Msg::OrbitDelta { dx, dy }),
                    ViewportTool::Pan => publish(Msg::PanDelta { dx, dy, height }),
                    ViewportTool::Zoom => publish(zoom(-dy / 32.0, drag.start)),
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                let drag = state.as_ref()?;
                if *button != drag.button {
                    return None;
                }
                let drag = state.take()?;
                if drag.tool == ViewportTool::TexturePaint {
                    return publish(Msg::EndPaintStroke);
                }
                if drag.revision != self.revision {
                    return Some(Action::capture());
                }
                if let Some(handle) = drag.handle {
                    let end = cursor.position().unwrap_or(drag.last);
                    let command = if drag.moved && end.distance(drag.start) > 0.5 {
                        handle
                            .command(drag.start, end)
                            .map(|cmd| self.target_command(cmd))
                    } else {
                        None
                    };
                    return publish(Msg::FinishDrag(drag.revision, command));
                }
                if drag.tool == ViewportTool::BoxSelect && drag.moved {
                    if let Some(cage) = &self.cage {
                        return publish(Msg::Edit(cage.marquee(
                            image,
                            drag.start,
                            drag.last,
                            drag.extend,
                        )));
                    }
                    let normalize = |p: Point| {
                        [
                            ((p.x - image.x) / width).clamp(0., 1.),
                            ((p.y - image.y) / height).clamp(0., 1.),
                        ]
                    };
                    return publish(Msg::Edit(Edit::SelectBox {
                        from: normalize(drag.start),
                        to: normalize(drag.last),
                        aspect,
                        extend: drag.extend,
                    }));
                }
                let click = *button == mouse::Button::Left && !drag.moved;
                if click && let Some(pos) = cursor.position_in(image) {
                    if let Some(cage) = &self.cage {
                        let point = Point::new(pos.x + image.x, pos.y + image.y);
                        return publish(Msg::Edit(cage.pick(image, point, drag.extend)));
                    }
                    return publish(Msg::PickAt {
                        norm_x: pos.x / width,
                        norm_y: pos.y / height,
                        aspect,
                    });
                }
                Some(Action::capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                if state.is_some() {
                    return Some(Action::capture());
                }
                let anchor = cursor.position_over(image)?;
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 32.0,
                };
                if lines.abs() > 0.001 {
                    publish(zoom(lines, anchor))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let image = self.image_bounds(bounds);
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let offset = iced::Vector::new(bounds.x, bounds.y);
        frame.translate(-offset);
        if let Some(cage) = &self.cage {
            cage.draw(&mut frame, image);
        }
        if let Some(gizmo) = self.gizmo {
            let active = state
                .and_then(|d| d.handle)
                .or_else(|| gizmo.hit(image, cursor.position_over(image)?));
            gizmo.draw(&mut frame, image, active.map(|h| h.axis));
        }
        if let Some(d) = state.filter(|d| d.tool == ViewportTool::BoxSelect && d.moved) {
            let p = Point::new(
                d.last.x.clamp(image.x, image.x + image.width),
                d.last.y.clamp(image.y, image.y + image.height),
            );
            let start = Point::new(d.start.x.min(p.x), d.start.y.min(p.y));
            let size = iced::Size::new((d.start.x - p.x).abs(), (d.start.y - p.y).abs());
            frame.fill_rectangle(start, size, iced::Color::from_rgba8(56, 145, 255, 0.16));
            frame.stroke(
                &canvas::Path::rectangle(start, size),
                canvas::Stroke::default()
                    .with_color(iced::Color::from_rgb8(55, 145, 255))
                    .with_width(1.5),
            );
        }
        let hovered_cube = cursor
            .position_over(image)
            .and_then(|pt| self.orientation.hit(image, pt));
        self.orientation.draw(&mut frame, image, hovered_cube);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let image = self.image_bounds(bounds);
        if state.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor
            .position_over(image)
            .and_then(|pt| self.orientation.hit(image, pt))
            .is_some()
        {
            mouse::Interaction::Pointer
        } else if self.tool == ViewportTool::BoxSelect && cursor.is_over(image)
        {
            mouse::Interaction::Crosshair
        } else if cursor.is_over(image) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canvas::Program;
    use iced::mouse::{Button, Event as Mouse};

    #[test]
    fn axis_drag_previews_then_commits_once_and_cancel_discards_it() {
        let camera = qa_3d_core::Camera3D {
            target: [0.; 3],
            yaw_deg: 0.,
            pitch_deg: 0.,
            ..Default::default()
        };
        let gizmo = Gizmo {
            camera,
            transform: Default::default(),
            channel: qa_3d_core::Channel::Position,
        };
        let nav = Navigation {
            gizmo: Some(gizmo),
            revision: 7,
            ..Default::default()
        };
        let mut state = None;
        let p = Point::new(720., 390.);
        let position = Point::new(754., 390.);
        for cancel in [false, true] {
            send(&nav, &mut state, Mouse::ButtonPressed(Button::Left), p);
            let preview = send(&nav, &mut state, Mouse::CursorMoved { position }, position);
            assert!(
                matches!(preview, Some(Msg::PreviewDrag(7, Edit::Translate { delta:[x,0.,0.] })) if x>0.)
            );
            let event = if cancel {
                Mouse::CursorLeft
            } else {
                Mouse::ButtonReleased(Button::Left)
            };
            let finish = send(&nav, &mut state, event, position);
            assert!(matches!(finish, Some(Msg::FinishDrag(7, value)) if value.is_none()==cancel));
            assert!(state.is_none());
        }
    }

    #[test]
    fn box_drag_is_relative_to_letterboxed_image_and_does_not_orbit() {
        let nav = Navigation {
            tool: ViewportTool::BoxSelect,
            software: true,
            extend: true,
            ..Default::default()
        };
        let mut state = None;
        let p = Point::new(660., 390.);
        let position = Point::new(1100., 650.);
        send(&nav, &mut state, Mouse::ButtonPressed(Button::Left), p);
        assert!(send(&nav, &mut state, Mouse::CursorMoved { position }, position).is_none());
        let finish = send(
            &nav,
            &mut state,
            Mouse::ButtonReleased(Button::Left),
            position,
        );
        assert!(matches!(
            finish,
            Some(Msg::Edit(Edit::SelectBox {
                from: [0.5, 0.5],
                to: [1., 1.],
                extend: true,
                ..
            }))
        ));
    }

    fn send(nav: &Navigation, state: &mut Option<Drag>, event: Mouse, p: Point) -> Option<Msg> {
        let bounds = Rectangle::new(Point::new(260.0, 90.0), iced::Size::new(800.0, 600.0));
        let result = nav.update(
            state,
            &Event::Mouse(event),
            bounds,
            mouse::Cursor::Available(p),
        )?;
        match result.into_inner().0 {
            Some(Message::Studio3D(msg)) => Some(msg),
            _ => None,
        }
    }

    #[test]
    fn orbit_never_includes_window_offset_or_jumps_crossing_edges() {
        let nav = Navigation {
            tool: ViewportTool::Orbit,
            software: false,
            ..Default::default()
        };
        let mut state = None;
        let p = Point::new(270.0, 124.0);
        send(&nav, &mut state, Mouse::ButtonPressed(Button::Left), p);
        for (x, dx) in [(264.0, -6.0), (258.0, -6.0), (263.0, 5.0)] {
            let position = Point::new(x, p.y);
            let msg = send(&nav, &mut state, Mouse::CursorMoved { position }, position);
            assert!(matches!(msg, Some(Msg::OrbitDelta { dx: d, dy: 0.0 }) if d == dx));
        }
        assert!(send(&nav, &mut state, Mouse::ButtonReleased(Button::Left), p).is_none());
        assert!(state.is_none());
    }

    #[test]
    fn click_slop_does_not_rotate_and_pick_uses_image_coordinates() {
        let nav = Navigation {
            tool: ViewportTool::Orbit,
            software: true,
            ..Default::default()
        };
        let mut state = None;
        let p = Point::new(660.0, 390.0);
        send(&nav, &mut state, Mouse::ButtonPressed(Button::Left), p);
        let position = Point::new(661.0, 388.0);
        assert!(send(&nav, &mut state, Mouse::CursorMoved { position }, position).is_none());
        let msg = send(&nav, &mut state, Mouse::ButtonReleased(Button::Left), p);
        assert!(matches!(
            msg,
            Some(Msg::PickAt {
                norm_x: 0.5,
                norm_y: 0.5,
                ..
            })
        ));
        send(
            &nav,
            &mut state,
            Mouse::ButtonPressed(Button::Left),
            Point::new(660.0, 110.0),
        );
        assert!(state.is_none());
    }

    #[test]
    fn pan_shortcuts_and_tool_share_deltas_and_cancel_on_leave() {
        for button in [Button::Left, Button::Right, Button::Middle] {
            let tool = if button == Button::Left {
                ViewportTool::Pan
            } else {
                ViewportTool::Orbit
            };
            let nav = Navigation {
                tool,
                software: false,
                ..Default::default()
            };
            let mut state = None;
            let p = Point::new(500.0, 320.0);
            send(&nav, &mut state, Mouse::ButtonPressed(button), p);
            let position = Point::new(507.0, 317.0);
            let msg = send(&nav, &mut state, Mouse::CursorMoved { position }, position);
            assert!(matches!(
                msg,
                Some(Msg::PanDelta {
                    dx: 7.0,
                    dy: -3.0,
                    height: 600.0
                })
            ));
            send(&nav, &mut state, Mouse::CursorLeft, p);
            assert!(state.is_none());
        }
    }

    #[test]
    fn texture_paint_ends_stroke_on_cursor_left_unfocused_and_escape() {
        let nav = Navigation {
            tool: ViewportTool::TexturePaint,
            software: false,
            ..Default::default()
        };
        let bounds = Rectangle::new(Point::new(260.0, 90.0), iced::Size::new(800.0, 600.0));
        let p = Point::new(500.0, 320.0);
        for cancel_event in [
            Event::Mouse(Mouse::CursorLeft),
            Event::Window(iced::window::Event::Unfocused),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::empty(),
                text: None,
                repeat: false,
            }),
        ] {
            let mut state = None;
            let start = send(&nav, &mut state, Mouse::ButtonPressed(Button::Left), p);
            assert!(matches!(start, Some(Msg::PaintSurfaceAt { begin_stroke: true, .. })));
            let action = nav
                .update(&mut state, &cancel_event, bounds, mouse::Cursor::Available(p))
                .expect("cancel event must emit EndPaintStroke");
            assert!(matches!(
                action.into_inner().0,
                Some(Message::Studio3D(Msg::EndPaintStroke))
            ));
            assert!(state.is_none());
        }
    }
}

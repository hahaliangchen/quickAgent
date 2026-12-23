//! Native WGPU 3D Viewport (`iced::widget::shader::Program`) + automatic software/headless
//! offscreen fallback (`image::Handle`).

use iced::wgpu;
use iced::widget::shader::{self, Action, Pipeline, Primitive, Viewport};
use iced::widget::{container, image, stack, text};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, mouse};
use qa_3d_core::Scene3D;
use qa_3d_renderer::{PREVIEW_SAMPLES, Studio3DPipeline};
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};
use std::time::{Duration, Instant};

use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, flat_surface, rgba};
use crate::views::ui_font;

pub struct Studio3DGpuPipeline(Studio3DPipeline);

impl Pipeline for Studio3DGpuPipeline {
    fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self(Studio3DPipeline::new(device, format))
    }
}

#[derive(Debug)]
pub struct Studio3DPrimitive {
    scene: Scene3D,
    signature: u64,
    content_key: u64,
    refine: bool,
    progress: Arc<AtomicU32>,
}

impl Primitive for Studio3DPrimitive {
    type Pipeline = Studio3DGpuPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let scale = viewport.scale_factor();
        let vp_w = (bounds.width * scale).round().max(1.0) as u32;
        let vp_h = (bounds.height * scale).round().max(1.0) as u32;
        let aspect = (bounds.width / bounds.height.max(1.0)).max(0.1);
        let count = if self.refine {
            pipeline.0.prepare_progressive(
                device, queue, &self.scene, (vp_w, vp_h), aspect, self.signature,
            )
        } else {
            pipeline.0.prepare_interactive(device, queue, &self.scene, (vp_w, vp_h), aspect, self.content_key);
            0
        };
        self.progress.store(count, Ordering::Relaxed);
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        pipeline.0.render(
            encoder,
            target,
            clip_bounds.x,
            clip_bounds.y,
            clip_bounds.width,
            clip_bounds.height,
        );
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum DragKind {
    #[default]
    None,
    Orbit,
    Pan,
}

#[derive(Debug, Default)]
pub struct ViewportInteractionState {
    drag: DragKind,
    press_pos: Point,
    last_pos: Point,
    moved: bool,
    idle: Option<((u64, u32, u32), Instant)>,
    refine: bool,
    progress: Arc<AtomicU32>,
}

pub struct Studio3DViewportProgram {
    scene: Scene3D,
    signature: u64,
    content_key: u64,
}

impl shader::Program<Message> for Studio3DViewportProgram {
    type State = ViewportInteractionState;
    type Primitive = Studio3DPrimitive;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            if self.scene.shading != qa_3d_core::ShadingMode::Rendered {
                state.idle = None;
                state.refine = false;
                return None;
            }
            let key = (self.signature, bounds.width.to_bits(), bounds.height.to_bits());
            let deadline = match state.idle {
                Some((last, deadline)) if last == key => deadline,
                _ => {
                    let deadline = *now + Duration::from_millis(200);
                    state.idle = Some((key, deadline));
                    state.progress = Arc::default();
                    deadline
                }
            };
            state.refine = *now >= deadline;
            // A fully clipped shader may receive redraw events without a GPU prepare.
            // Stop self-waking if the renderer never consumes our requests.
            if state.refine && now.saturating_duration_since(deadline) > Duration::from_secs(5)
                && state.progress.load(Ordering::Relaxed) == 0
            {
                return None;
            }
            if !state.refine {
                return Some(Action::request_redraw_at(deadline));
            }
            // The GPU primitive reports actual prepared samples, not UI event counts.
            return (state.progress.load(Ordering::Relaxed) < PREVIEW_SAMPLES)
                .then(Action::request_redraw);
        }
        let Event::Mouse(me) = event else {
            return None;
        };
        match me {
            mouse::Event::ButtonPressed(btn) => {
                let pos = cursor.position_in(bounds)?;
                state.press_pos = pos;
                state.last_pos = pos;
                state.moved = false;
                state.drag = match btn {
                    mouse::Button::Left => DragKind::Orbit,
                    mouse::Button::Right | mouse::Button::Middle => DragKind::Pan,
                    _ => DragKind::None,
                };
                if state.drag != DragKind::None {
                    return Some(Action::capture());
                }
                None
            }
            mouse::Event::CursorMoved { .. } => {
                if state.drag == DragKind::None {
                    return None;
                }
                let pos = cursor.position_over(bounds).or_else(|| {
                    cursor.position().map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                })?;
                let dx = pos.x - state.last_pos.x;
                let dy = pos.y - state.last_pos.y;
                state.last_pos = pos;
                if (pos.x - state.press_pos.x).hypot(pos.y - state.press_pos.y) > 4.0 {
                    state.moved = true;
                }
                let msg = match state.drag {
                    DragKind::Orbit => Message::Studio3D(Studio3DMessage::OrbitDelta { dx, dy }),
                    DragKind::Pan => Message::Studio3D(Studio3DMessage::PanDelta { dx, dy }),
                    DragKind::None => return None,
                };
                Some(Action::publish(msg).and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let was_orbit = state.drag == DragKind::Orbit;
                let was_click = was_orbit && !state.moved;
                state.drag = DragKind::None;
                if was_click && let Some(pos) = cursor.position_in(bounds) {
                    let norm_x = (pos.x / bounds.width.max(1.0)).clamp(0.0, 1.0);
                    let norm_y = (pos.y / bounds.height.max(1.0)).clamp(0.0, 1.0);
                    let aspect = (bounds.width / bounds.height.max(1.0)).max(0.1);
                    return Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::PickAt {
                            norm_x,
                            norm_y,
                            aspect,
                        }))
                        .and_capture(),
                    );
                }
                None
            }
            mouse::Event::ButtonReleased(mouse::Button::Right | mouse::Button::Middle) => {
                if state.drag == DragKind::Pan {
                    state.drag = DragKind::None;
                    return Some(Action::capture());
                }
                None
            }
            mouse::Event::WheelScrolled { delta } => {
                if cursor.position_in(bounds).is_none() {
                    return None;
                }
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 32.0,
                };
                if lines.abs() > 0.001 {
                    return Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::ZoomDelta(lines)))
                            .and_capture(),
                    );
                }
                None
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        Studio3DPrimitive {
            scene: self.scene.clone(),
            signature: self.signature,
            content_key: self.content_key,
            refine: state.refine && state.idle.is_some_and(|(key, _)| key.0 == self.signature),
            progress: Arc::clone(&state.progress),
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        match state.drag {
            DragKind::Orbit | DragKind::Pan => mouse::Interaction::Grabbing,
            DragKind::None if cursor.is_over(bounds) => mouse::Interaction::Grab,
            DragKind::None => mouse::Interaction::default(),
        }
    }
}

pub fn view_studio3d_viewport<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let (vis_count, verts, tris) = st.scene.total_stats();
    let mode_label = st.scene.shading.label();
    let proj_label = if st.scene.camera.orthographic { "正交" } else { "透视" };
    let backend_label = if app.graphics.software() {
        "WGPU 1.5×SSAA + 4×MSAA 离屏 PBR"
    } else if st.scene.shading == qa_3d_core::ShadingMode::Rendered {
        "WGPU · 静止后 16 次采样"
    } else {
        "WGPU · 4×MSAA + FXAA"
    };

    let main_view: Element<'a, Message> = if app.graphics.software() {
        if let Some(ref handle) = st.offscreen_frame {
            container(
                image(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(iced::ContentFit::Contain)
                    .filter_method(image::FilterMethod::Linear),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true)
            .style(move |_| flat_surface(Color::from_rgb8(24, 28, 34), 10.0.into()))
            .into()
        } else {
            container(
                text("正在初始化 WGPU 离屏 PBR 渲染器…")
                    .size(13.0)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(rgba(p.ink_2)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()))
            .into()
        }
    } else {
        iced::widget::shader(Studio3DViewportProgram {
            scene: st.scene.clone(),
            signature: st.visual_signature(),
            content_key: st.content_signature(),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    // Subtle floating HUD pill in top-left & bottom-left of viewport
    let top_hud = container(
        text(format!(
            "{} · {} · {} · {} 对象 / {} 面",
            st.scene.title, mode_label, proj_label, vis_count, tris
        ))
        .size(11.0)
        .font(ui_font())
        .shaping(text::Shaping::Advanced)
        .color(Color::from_rgba(1.0, 1.0, 1.0, 0.94)),
    )
    .padding([5, 10])
    .style(|_| flat_surface(Color::from_rgba8(15, 23, 42, 0.72), 8.0.into()));

    let bottom_hud = container(
        text(format!(
            "左键拖旋转 · 左键点选物体 · 右键/中键平移 · 滚轮缩放 · {} · {} 顶点",
            backend_label, verts
        ))
        .size(10.5)
        .font(ui_font())
        .shaping(text::Shaping::Advanced)
        .color(Color::from_rgba(1.0, 1.0, 1.0, 0.88)),
    )
    .padding([4, 10])
    .style(|_| flat_surface(Color::from_rgba8(15, 23, 42, 0.64), 8.0.into()));

    let hud_overlay = container(
        iced::widget::column![
            top_hud,
            iced::widget::space::vertical(),
            bottom_hud,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill);

    container(stack![main_view, hud_overlay])
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| flat_surface(Color::from_rgb8(20, 24, 30), 10.0.into()))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::shader::Program;

    #[test]
    fn idle_preview_waits_stops_and_restarts_on_edit_or_resize() {
        let mut program = Studio3DViewportProgram {
            scene: qa_3d_core::workstation_lab_scene(),
            signature: 1,
            content_key: 1,
        };
        let mut state = ViewportInteractionState::default();
        let start = Instant::now();
        let tick = |program: &Studio3DViewportProgram, state: &mut ViewportInteractionState, ms, w| {
            let at = start + Duration::from_millis(ms);
            let event = Event::Window(iced::window::Event::RedrawRequested(at));
            let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(w, 360.0));
            program.update(state, &event, bounds, mouse::Cursor::Unavailable).is_some()
        };
        assert!(tick(&program, &mut state, 0, 640.0));
        assert!(tick(&program, &mut state, 199, 640.0));
        assert!(!state.refine);
        assert!(tick(&program, &mut state, 200, 640.0));
        assert!(state.refine);
        state.progress.store(PREVIEW_SAMPLES, Ordering::Relaxed);
        assert!(!tick(&program, &mut state, 500, 640.0));
        program.signature += 1;
        assert!(tick(&program, &mut state, 510, 640.0));
        assert!(!state.refine);
        assert!(tick(&program, &mut state, 730, 640.0));
        assert!(tick(&program, &mut state, 750, 720.0));
        assert!(!state.refine);
        program.scene.shading = qa_3d_core::ShadingMode::Clay;
        assert!(!tick(&program, &mut state, 990, 720.0));
    }
}

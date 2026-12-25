//! Native WGPU 3D Viewport (`iced::widget::shader::Program`) + automatic software/headless
//! offscreen fallback (`image::Handle`).

use iced::wgpu;
use iced::widget::shader::{self, Action, Pipeline, Primitive, Viewport};
use iced::widget::{canvas, column, container, image, row, stack, text};
use iced::{Alignment, Color, Element, Event, Length, Rectangle, mouse};
use qa_3d_core::{Channel, Scene3D};
use qa_3d_renderer::{PREVIEW_SAMPLES, Studio3DPipeline};
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};
use std::time::{Duration, Instant};

use crate::state::{AppRuntime, Message, PreviewQuality, Studio3DMessage, ViewportTool};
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
    samples: u32,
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
            pipeline.0.prepare_preview(
                device, queue, &self.scene, (vp_w, vp_h), aspect, self.signature, self.samples,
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

#[derive(Debug, Default)]
pub struct ViewportInteractionState {
    idle: Option<((u64, u32, u32), Instant)>,
    refine: bool,
    progress: Arc<AtomicU32>,
}

pub struct Studio3DViewportProgram {
    scene: Scene3D,
    signature: u64,
    content_key: u64,
    samples: u32,
}

impl shader::Program<Message> for Studio3DViewportProgram {
    type State = ViewportInteractionState;
    type Primitive = Studio3DPrimitive;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            if self.samples == 0 || self.scene.shading != qa_3d_core::ShadingMode::Rendered {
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
            return (state.progress.load(Ordering::Relaxed) < self.samples)
                .then(Action::request_redraw);
        }
        None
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
            samples: self.samples,
            refine: state.refine && state.idle.is_some_and(|(key, _)| key.0 == self.signature),
            progress: Arc::clone(&state.progress),
        }
    }
}

pub fn view_studio3d_viewport<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let (vis_count, verts, tris) = st.scene.total_stats();
    let mode_label = st.scene.shading.label();
    let proj_label = if st.scene.camera.orthographic { "正交" } else { "透视" };
    let software = app.graphics.software();
    let (quality, samples, next) = match st.preview_quality {
        PreviewQuality::Performance => ("画质：性能", 0, PreviewQuality::Balanced),
        PreviewQuality::Balanced => ("画质：均衡", 4, PreviewQuality::High),
        PreviewQuality::High => ("画质：高清", PREVIEW_SAMPLES, PreviewQuality::Ultra),
        PreviewQuality::Ultra => ("画质：极致", qa_3d_renderer::EXPORT_SAMPLES, PreviewQuality::Performance),
    };
    let rendered = st.scene.shading == qa_3d_core::ShadingMode::Rendered;
    let backend_label = if software {
        "离屏 1.5×SSAA + 4×MSAA".to_owned()
    } else if rendered && samples > 0 {
        format!("静止后 {samples} 次采样")
    } else {
        "4×MSAA + FXAA".to_owned()
    };
    let tool = |label, mode| {
        super::toolbar_pill(label, st.tool == mode, p, Message::Studio3D(Studio3DMessage::SetTool(mode)))
    };
    let mut tools = row![
        tool("旋转", ViewportTool::Orbit),
        tool("平移", ViewportTool::Pan),
        tool("缩放", ViewportTool::Zoom),
        tool("框选", ViewportTool::BoxSelect),
        tool("3D 画笔", ViewportTool::TexturePaint),
    ];
    if st.scene.mesh_edit.is_none(){
        for (label,channel) in [("移动物体",Channel::Position),("旋转物体",Channel::Rotation),("缩放物体",Channel::Scale)]{
            tools=tools.push(super::toolbar_pill(label,st.scene.show_gizmo && st.gizmo==channel,p,
                Message::Studio3D(Studio3DMessage::SetGizmo(channel))));
        }
    }else{
        tools=tools.push(super::toolbar_pill("返回物体模式",true,p,super::edit(qa_3d_core::Edit::MeshMode{mode:None})));
    }
    tools=tools.push(super::toolbar_pill("初始视角", false, p, Message::Studio3D(Studio3DMessage::InitialView)));
    tools=tools.push(super::toolbar_pill("节点编辑器", st.node_editor_open, p, Message::Studio3D(Studio3DMessage::ToggleNodeEditor)));
    if !software && rendered {
        tools = tools.push(super::toolbar_pill(quality, false, p,
            Message::Studio3D(Studio3DMessage::SetPreviewQuality(next))));
    }
    if st.geometry_pending {
        tools=tools.push(super::toolbar_pill("取消几何更新",true,p,Message::Studio3D(Studio3DMessage::CancelGeometry)));
    }
    let tool_label = if st.scene.mesh_edit.is_some() { "基础网格 · 点选元素 / 拖轴移动" } else { match st.tool {
        ViewportTool::BoxSelect => "拖框选中心点",
        ViewportTool::TexturePaint => "3D 表面画笔 · 左键按下并拖动直接在模型表面手绘纹理",
        ViewportTool::Orbit => "空白处拖动旋转",
        ViewportTool::Pan => "左拖平移",
        ViewportTool::Zoom => "左键上下拖动缩放",
    }};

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
            scene: st.viewport_scene(),
            signature: st.visual_signature() ^ u64::from(samples),
            samples,
            content_key: st.content_signature(),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    // Subtle floating HUD pill in top-left & bottom-left of viewport
    let scene_label = st
        .project
        .path
        .as_ref()
        .and_then(|path| path.file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&st.scene.title);
    let top_hud = container(
        text(format!(
            "{} · {} · {} · {} 对象 / {} 面",
            scene_label, mode_label, proj_label, vis_count, tris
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
            "{tool_label} · Shift 多选 · 右键平移 · F 聚焦 · Esc 取消 · {backend_label} · {verts} 顶点"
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

    let gizmo = st.scene.transform_target().filter(|node| {
        st.scene.show_gizmo
            && st.tool != ViewportTool::BoxSelect
            && st.tool != ViewportTool::TexturePaint
            && st.scene.tree_rows().iter().any(|r| r.node.id == node.id && r.visible)
    }).map(|node| {
        let mut transform = st.preview.get(&node.id).copied().unwrap_or(node.transform);
        if let Some(mut center) = st.scene.common_center() {
            // During rotation/scale the active mesh can orbit the pivot. Do not chase it.
            if st.gizmo == qa_3d_core::Channel::Position {
                for (i, value) in center.iter_mut().enumerate() {
                    *value += transform.position[i] - node.transform.position[i];
                }
            }
            transform.position = center;
        }
        super::gizmo::Gizmo { camera: st.scene.camera, transform, channel: st.gizmo }
    });
    let cage=st.scene.mesh_edit.as_ref().and_then(|mesh| {
        let node=st.scene.selected_node()?;
        Some(super::elements::Cage{mesh:mesh.clone(),camera:st.scene.camera,model:node.transform,drag:st.mesh_drag})
    });
    let gizmo = if let Some(c)=&cage {
        c.mesh.world_center(c.model).filter(|_|st.tool!=ViewportTool::BoxSelect).map(|position|super::gizmo::Gizmo{
            camera:st.scene.camera,transform:qa_3d_core::Transform3D{position,..Default::default()},channel:Channel::Position
        })
    }else{gizmo};
    let input = canvas(super::navigation::Navigation {
        cage,
        viewport_aspect: st.viewport_aspect,
        tool: st.tool,
        software,
        gizmo,
        orientation: super::orientation_cube::OrientationCube::new(st.scene.camera),
        revision: st.edit_revision,
        extend: st.extend_selection,
    })
        .width(Length::Fill)
        .height(Length::Fill);
    let viewport = container(stack![main_view, input, hud_overlay])
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| flat_surface(Color::from_rgb8(20, 24, 30), 10.0.into()));
    column![tools.spacing(5).width(Length::Fill).wrap(), viewport]
        .spacing(6)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::shader::Program;
    use iced::Point;

    #[test]
    fn idle_preview_waits_stops_and_restarts_on_edit_or_resize() {
        let mut program = Studio3DViewportProgram {
            scene: qa_3d_core::workstation_lab_scene(),
            signature: 1,
            content_key: 1,
            samples: PREVIEW_SAMPLES,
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

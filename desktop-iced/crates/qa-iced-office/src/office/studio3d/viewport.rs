//! Native WGPU 3D Viewport (`iced::widget::shader::Program`) + automatic software/headless
//! offscreen fallback (`image::Handle`).

use iced::wgpu;
use iced::widget::shader::{self, Action, Pipeline, Primitive, Viewport};
use iced::widget::{canvas, column, container, image, row, space, stack, text};
use iced::{Alignment, Border, Element, Event, Length, Rectangle, mouse};
use qa_3d_core::{Camera3D, Channel, FrameEval, Scene3D, ShadingMode};
use qa_3d_renderer::{FrameRenderOverrides, PREVIEW_SAMPLES, Studio3DPipeline};
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};
use std::time::{Duration, Instant};

use super::icons::{
    ToolIcon, ceramic_icon_btn, floating_island_surface, segment_btn, subtle_pill,
};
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
    scene: Arc<Scene3D>,
    pose: Option<Arc<FrameEval>>,
    camera: Camera3D,
    texture_key: u64,
    playing: bool,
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
        let overrides = FrameRenderOverrides {
            pose: self.pose.as_deref(),
            camera: Some(&self.camera),
            texture_key: Some(self.texture_key),
            playing: self.playing,
        };
        let count = if self.refine && !self.playing {
            pipeline.0.prepare_preview_posed(
                device, queue, &self.scene, (vp_w, vp_h), aspect, self.signature, self.samples, overrides,
            )
        } else {
            pipeline.0.prepare_interactive_posed(
                device, queue, &self.scene, (vp_w, vp_h), aspect, self.content_key, overrides,
            );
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
    scene: Arc<Scene3D>,
    pose: Option<Arc<FrameEval>>,
    camera: Camera3D,
    texture_key: u64,
    playing: bool,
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
            if self.playing || self.samples == 0 || self.scene.shading != qa_3d_core::ShadingMode::Rendered {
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
            scene: Arc::clone(&self.scene),
            pose: self.pose.as_ref().map(Arc::clone),
            camera: self.camera,
            texture_key: self.texture_key,
            playing: self.playing,
            signature: self.signature,
            content_key: self.content_key,
            samples: self.samples,
            refine: !self.playing && state.refine && state.idle.is_some_and(|(key, _)| key.0 == self.signature),
            progress: Arc::clone(&state.progress),
        }
    }
}

pub fn view_studio3d_viewport<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let (vis_count, _verts, tris) = st.scene.total_stats();
    let shading = st.scene.shading;
    let software = app.graphics.software();
    let (quality, samples, next) = match st.preview_quality {
        PreviewQuality::Performance => ("性能", 0, PreviewQuality::Balanced),
        PreviewQuality::Balanced => ("均衡", 4, PreviewQuality::High),
        PreviewQuality::High => ("高清", PREVIEW_SAMPLES, PreviewQuality::Ultra),
        PreviewQuality::Ultra => ("极致", qa_3d_renderer::EXPORT_SAMPLES, PreviewQuality::Performance),
    };
    let rendered = shading == ShadingMode::Rendered;
    let tool_label = if st.scene.mesh_edit.is_some() {
        "网格编辑 · 点选元素 / 拖轴 · 右/中键或Shift拖平移"
    } else {
        match st.tool {
            ViewportTool::BoxSelect => "框选 · 拖动框选物体 · 右/中键平移",
            ViewportTool::TexturePaint => "3D 画笔 · 模型表面涂绘 · 右/中键平移",
            ViewportTool::Orbit => "左键旋转 · 右/中键或Shift拖平移 · 滚轮缩放 · WASD移动",
            ViewportTool::Pan => "平移视角 · 左键拖动平移 · WASD/QE移动",
            ViewportTool::Zoom => "缩放 · 上下拖动缩放 · 右/中键平移",
        }
    };

    let main_view: Element<'a, Message> = if software {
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
            .style(move |_| flat_surface(p.bg_tint_panel, 12.0.into()))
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
            .style(move |_| flat_surface(p.bg_tint_panel, 12.0.into()))
            .into()
        }
    } else {
        let (scene, pose, camera, texture_key) = st.viewport_render_bundle();
        iced::widget::shader(Studio3DViewportProgram {
            scene,
            pose,
            camera,
            texture_key,
            playing: st.timeline_playing,
            signature: st.visual_signature() ^ u64::from(samples),
            samples,
            content_key: st.content_signature(),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    // ── Floating Frosted-Ceramic HUD Overlays ─────────────────────────────────
    // 1. Top-left calm status micro-pill (retains "对象 /" for layout/test anchoring)
    let top_left_hud = container(
        text(format!("{vis_count} 对象 / {tris} 面"))
            .size(10.6)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_2)),
    )
    .padding([5, 10])
    .style(move |_| floating_island_surface(p, 9.0));

    // 2. Top-right frosted-ceramic shading switcher + display icon island
    let shading_group = container(
        row![
            segment_btn(
                "线框",
                shading == ShadingMode::Wireframe,
                p,
                Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Wireframe)),
            ),
            segment_btn(
                "白模",
                shading == ShadingMode::Clay,
                p,
                Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Clay)),
            ),
            segment_btn(
                "材质",
                shading == ShadingMode::Material,
                p,
                Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Material)),
            ),
            segment_btn(
                "写实",
                shading == ShadingMode::Rendered,
                p,
                Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Rendered)),
            ),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding(3)
    .style(move |_| floating_island_surface(p, 10.0));

    let mut display_icons = row![
        ceramic_icon_btn(
            ToolIcon::Grid,
            "显示/隐藏参考网格",
            st.scene.show_grid,
            false,
            26.0,
            p,
            Message::Studio3D(Studio3DMessage::ToggleGrid),
        ),
        ceramic_icon_btn(
            ToolIcon::Axis,
            "显示/隐藏操作坐标轴",
            st.scene.show_gizmo,
            false,
            26.0,
            p,
            Message::Studio3D(Studio3DMessage::ToggleGizmo),
        ),
        ceramic_icon_btn(
            ToolIcon::Projection,
            if st.scene.camera.orthographic {
                "切换为透视投影 (5)"
            } else {
                "切换为正交投影 (5)"
            },
            st.scene.camera.orthographic,
            false,
            26.0,
            p,
            Message::Studio3D(Studio3DMessage::ToggleProjection),
        ),
        ceramic_icon_btn(
            ToolIcon::QuadView,
            "导出四视图快照",
            false,
            false,
            26.0,
            p,
            Message::Studio3D(Studio3DMessage::Capture {
                multi: true,
                selection_only: false,
            }),
        ),
        ceramic_icon_btn(
            ToolIcon::ResetView,
            "回到初始视角",
            false,
            false,
            26.0,
            p,
            Message::Studio3D(Studio3DMessage::InitialView),
        ),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    if !software && rendered {
        display_icons = display_icons.push(subtle_pill(
            quality,
            false,
            p,
            Message::Studio3D(Studio3DMessage::SetPreviewQuality(next)),
        ));
    }

    let display_group = container(display_icons)
        .padding(3)
        .style(move |_| floating_island_surface(p, 10.0));

    let top_row = row![
        top_left_hud,
        space::horizontal(),
        shading_group,
        display_group,
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // 3. Left-center floating vertical frosted-ceramic tool island
    let orbit_active = st.tool == ViewportTool::Orbit;
    let pan_active = st.tool == ViewportTool::Pan;
    let move_active = st.scene.show_gizmo
        && st.gizmo == Channel::Position
        && st.scene.mesh_edit.is_none()
        && !matches!(st.tool, ViewportTool::BoxSelect | ViewportTool::TexturePaint | ViewportTool::Pan);
    let rot_active = st.scene.show_gizmo
        && st.gizmo == Channel::Rotation
        && st.scene.mesh_edit.is_none()
        && !matches!(st.tool, ViewportTool::BoxSelect | ViewportTool::TexturePaint | ViewportTool::Pan);
    let scale_active = st.scene.show_gizmo
        && st.gizmo == Channel::Scale
        && st.scene.mesh_edit.is_none()
        && !matches!(st.tool, ViewportTool::BoxSelect | ViewportTool::TexturePaint | ViewportTool::Pan);

    let mut tool_col = column![
        ceramic_icon_btn(
            ToolIcon::Orbit,
            "旋转视角 (左键空白拖动)",
            orbit_active,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetTool(ViewportTool::Orbit)),
        ),
        ceramic_icon_btn(
            ToolIcon::Pan,
            "平移视角 (左键拖动 · 也可随时右/中键或 Shift+拖动)",
            pan_active,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetTool(ViewportTool::Pan)),
        ),
        ceramic_icon_btn(
            ToolIcon::BoxSelect,
            "框选工具",
            st.tool == ViewportTool::BoxSelect,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetTool(ViewportTool::BoxSelect)),
        ),
        container(space().width(Length::Fixed(18.0)).height(Length::Fixed(1.0)))
            .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.25), 0.0.into())),
        ceramic_icon_btn(
            ToolIcon::Move,
            "移动物体",
            move_active,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetGizmo(Channel::Position)),
        ),
        ceramic_icon_btn(
            ToolIcon::Rotate,
            "旋转物体",
            rot_active,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetGizmo(Channel::Rotation)),
        ),
        ceramic_icon_btn(
            ToolIcon::Scale,
            "缩放物体",
            scale_active,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetGizmo(Channel::Scale)),
        ),
        container(space().width(Length::Fixed(18.0)).height(Length::Fixed(1.0)))
            .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.25), 0.0.into())),
        ceramic_icon_btn(
            ToolIcon::Brush,
            "3D 表面画笔",
            st.tool == ViewportTool::TexturePaint,
            true,
            32.0,
            p,
            Message::Studio3D(Studio3DMessage::SetTool(ViewportTool::TexturePaint)),
        ),
    ]
    .spacing(3)
    .align_x(Alignment::Center);

    if st.scene.mesh_edit.is_some() {
        tool_col = tool_col.push(subtle_pill(
            "物体",
            true,
            p,
            super::edit(qa_3d_core::Edit::MeshMode { mode: None }),
        ));
    }
    if st.geometry_pending {
        tool_col = tool_col.push(subtle_pill(
            "取消",
            true,
            p,
            Message::Studio3D(Studio3DMessage::CancelGeometry),
        ));
    }

    let tool_island = container(tool_col)
        .padding(4)
        .style(move |_| floating_island_surface(p, 12.0));

    // 4. Bottom-left calm micro-hint (retains "Esc 取消" for layout/test anchoring)
    let bottom_hud = container(
        text(format!("{tool_label} · F 聚焦 · Esc 取消"))
            .size(10.2)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_2)),
    )
    .padding([4, 10])
    .style(move |_| floating_island_surface(p, 8.0));

    let hud_overlay = container(
        column![
            top_row,
            space::vertical(),
            row![tool_island, space::horizontal()].align_y(Alignment::Center),
            space::vertical(),
            row![bottom_hud, space::horizontal()].align_y(Alignment::Center),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill);

    let (eval_camera, eval_poses) = st.evaluated_interactive_pose();
    let gizmo = st.scene.transform_target().filter(|node| {
        st.scene.show_gizmo
            && st.tool != ViewportTool::BoxSelect
            && st.tool != ViewportTool::TexturePaint
            && st.scene.tree_rows().iter().any(|r| r.node.id == node.id && r.visible)
    }).map(|node| {
        let base_transform = eval_poses.get(&node.id).copied().unwrap_or(node.transform);
        let mut transform = st.preview.get(&node.id).copied().unwrap_or(base_transform);
        if let Some(mut center) = st.evaluated_common_center(&eval_poses) {
            if st.gizmo == qa_3d_core::Channel::Position {
                for (i, value) in center.iter_mut().enumerate() {
                    *value += transform.position[i] - base_transform.position[i];
                }
            }
            transform.position = center;
        }
        super::gizmo::Gizmo { camera: eval_camera, transform, channel: st.gizmo }
    });
    let cage = st.scene.mesh_edit.as_ref().and_then(|mesh| {
        let node = st.scene.selected_node()?;
        let model = eval_poses.get(&node.id).copied().unwrap_or(node.transform);
        Some(super::elements::Cage {
            mesh: mesh.clone(),
            camera: eval_camera,
            model,
            drag: st.mesh_drag,
        })
    });
    let gizmo = if let Some(c) = &cage {
        c.mesh
            .world_center(c.model)
            .filter(|_| st.tool != ViewportTool::BoxSelect)
            .map(|position| super::gizmo::Gizmo {
                camera: eval_camera,
                transform: qa_3d_core::Transform3D {
                    position,
                    ..Default::default()
                },
                channel: Channel::Position,
            })
    } else {
        gizmo
    };
    let input = canvas(super::navigation::Navigation {
        cage,
        viewport_aspect: st.viewport_aspect,
        tool: st.tool,
        software,
        gizmo,
        orientation: super::orientation_cube::OrientationCube::new(eval_camera),
        revision: st.edit_revision,
        extend: st.extend_selection,
    })
    .width(Length::Fill)
    .height(Length::Fill);

    container(stack![main_view, input, hud_overlay])
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| {
            flat_surface(p.bg_tint_panel, 12.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.18),
                width: 1.0,
                radius: 12.0.into(),
            })
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::shader::Program;
    use iced::Point;

    #[test]
    fn idle_preview_waits_stops_and_restarts_on_edit_or_resize() {
        let scene = qa_3d_core::workstation_lab_scene();
        let camera = scene.camera;
        let mut program = Studio3DViewportProgram {
            scene: Arc::new(scene),
            pose: None,
            camera,
            texture_key: 0,
            playing: false,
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
        Arc::make_mut(&mut program.scene).shading = qa_3d_core::ShadingMode::Clay;
        assert!(!tick(&program, &mut state, 990, 720.0));
    }
}

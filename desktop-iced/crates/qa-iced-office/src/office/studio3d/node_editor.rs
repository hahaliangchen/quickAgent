//! P1-4: Interactive Visual Node Graph Editor (Material & Geometry Nodes)
//! Draggable node cards + Bézier wire connections on Canvas + live wiring & parameter editor.

use std::collections::BTreeMap;

use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{canvas as canvas_widget, column, container, row, space, text};
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use qa_3d_core::{GeometryGraph, GeometryNodeKind, MaterialGraph, MaterialNodeKind};

use super::toolbar_pill;
use crate::state::{AppRuntime, Message, NodeEditorTab, Studio3DMessage};
use crate::theme::{Palette, flat_surface, paper_scroll, rgba};
use crate::views::{mono_font, semibold_font, ui_font};

#[derive(Clone)]
struct VisualNode {
    id: u32,
    title: String,
    subtitle: String,
    accent: Color,
    pos: Point,
    inputs: Vec<u32>,
    is_output: bool,
}

struct NodeGraphCanvas {
    nodes: Vec<VisualNode>,
    selected_id: Option<u32>,
    bg: Color,
    card_bg: Color,
    ink1: Color,
    ink2: Color,
}

impl NodeGraphCanvas {
    const NODE_W: f32 = 132.0;
    const NODE_H: f32 = 54.0;

    fn hit_node(&self, pos: Point) -> Option<u32> {
        for n in self.nodes.iter().rev() {
            let r = Rectangle::new(n.pos, Size::new(Self::NODE_W, Self::NODE_H));
            if r.contains(pos) {
                return Some(n.id);
            }
        }
        None
    }
}

#[derive(Default)]
struct DragNodeState {
    dragging: Option<(u32, Point)>, // (node_id, offset from node top-left)
}

impl canvas::Program<Message> for NodeGraphCanvas {
    type State = DragNodeState;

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
                if let Some(nid) = self.hit_node(pos) {
                    let node_pos = self.nodes.iter().find(|n| n.id == nid)?.pos;
                    state.dragging = Some((nid, Point::new(pos.x - node_pos.x, pos.y - node_pos.y)));
                    return Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::SelectGraphNode(Some(nid))))
                            .and_capture(),
                    );
                }
                Some(Action::publish(Message::Studio3D(Studio3DMessage::SelectGraphNode(None))).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let (nid, off) = state.dragging?;
                let local_x = (position.x - bounds.x - off.x).clamp(8.0, (bounds.width - Self::NODE_W - 8.0).max(8.0));
                let local_y = (position.y - bounds.y - off.y).clamp(8.0, (bounds.height - Self::NODE_H - 8.0).max(8.0));
                Some(
                    Action::publish(Message::Studio3D(Studio3DMessage::MoveGraphNode(
                        nid,
                        [local_x, local_y],
                    )))
                    .and_capture(),
                )
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(iced::window::Event::Unfocused)
                if state.dragging.is_some() =>
            {
                state.dragging = None;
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
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.bg);

        // Subtle dot/grid background
        let grid = 24.0;
        let mut gx = grid;
        while gx < bounds.width {
            frame.stroke(
                &Path::line(Point::new(gx, 0.0), Point::new(gx, bounds.height)),
                Stroke::default()
                    .with_width(1.0)
                    .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.035)),
            );
            gx += grid;
        }
        let mut gy = grid;
        while gy < bounds.height {
            frame.stroke(
                &Path::line(Point::new(0.0, gy), Point::new(bounds.width, gy)),
                Stroke::default()
                    .with_width(1.0)
                    .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.035)),
            );
            gy += grid;
        }

        let pos_map: BTreeMap<u32, Point> = self.nodes.iter().map(|n| (n.id, n.pos)).collect();

        // Draw cubic Bézier wires from upstream output socket -> downstream input socket
        for n in &self.nodes {
            for (slot_i, &src_id) in n.inputs.iter().enumerate() {
                let Some(&sp) = pos_map.get(&src_id) else {
                    continue;
                };
                let p0 = Point::new(sp.x + Self::NODE_W, sp.y + 30.0);
                let p1 = Point::new(n.pos.x, n.pos.y + 24.0 + slot_i as f32 * 12.0);
                let dx = ((p1.x - p0.x).abs() * 0.45).max(32.0);
                let wire = Path::new(|b| {
                    b.move_to(p0);
                    b.bezier_curve_to(
                        Point::new(p0.x + dx, p0.y),
                        Point::new(p1.x - dx, p1.y),
                        p1,
                    );
                });
                let highlighted = self.selected_id == Some(n.id) || self.selected_id == Some(src_id);
                frame.stroke(
                    &wire,
                    Stroke::default()
                        .with_width(if highlighted { 2.4 } else { 1.7 })
                        .with_color(if highlighted {
                            Color::from_rgb8(234, 88, 12)
                        } else {
                            Color::from_rgba(0.35, 0.45, 0.62, 0.85)
                        }),
                );
            }
        }

        // Draw node cards
        for n in &self.nodes {
            let sel = self.selected_id == Some(n.id);
            let rect = Path::rounded_rectangle(n.pos, Size::new(Self::NODE_W, Self::NODE_H), 7.0.into());
            frame.fill(&rect, self.card_bg);
            frame.stroke(
                &rect,
                Stroke::default()
                    .with_width(if sel { 2.2 } else { 1.0 })
                    .with_color(if sel {
                        Color::from_rgb8(234, 88, 12)
                    } else {
                        Color::from_rgba(0.0, 0.0, 0.0, 0.16)
                    }),
            );
            // Colored header bar
            let hdr = Path::rounded_rectangle(n.pos, Size::new(Self::NODE_W, 19.0), 7.0.into());
            frame.fill(&hdr, n.accent);
            frame.fill_text(Text {
                content: format!("#{} {}", n.id, n.title),
                position: Point::new(n.pos.x + 8.0, n.pos.y + 3.0),
                color: Color::WHITE,
                size: 10.4.into(),
                ..Text::default()
            });
            frame.fill_text(Text {
                content: n.subtitle.clone(),
                position: Point::new(n.pos.x + 8.0, n.pos.y + 26.0),
                color: self.ink2,
                size: 9.8.into(),
                ..Text::default()
            });
            // Input socket dots (left edge)
            for (slot_i, _) in n.inputs.iter().enumerate() {
                let c = Point::new(n.pos.x, n.pos.y + 24.0 + slot_i as f32 * 12.0);
                frame.fill(&Path::circle(c, 4.0), Color::from_rgb8(59, 130, 246));
            }
            // Output socket dot (right edge)
            if !n.is_output {
                let c = Point::new(n.pos.x + Self::NODE_W, n.pos.y + 30.0);
                frame.fill(&Path::circle(c, 4.0), Color::from_rgb8(16, 185, 129));
            }
        }

        vec![frame.into_geometry()]
    }
}

fn layout_default(idx: usize, is_output: bool, has_inputs: bool) -> Point {
    let col = if is_output {
        2
    } else if has_inputs {
        1
    } else {
        0
    };
    let row = idx % 3;
    let x = match col {
        0 => 20.0,
        1 => 188.0,
        _ => 360.0,
    };
    let y = if is_output {
        66.0
    } else {
        16.0 + row as f32 * 64.0
    };
    Point::new(x, y)
}

fn material_visuals(
    graph: &MaterialGraph,
    saved_pos: &BTreeMap<u32, [f32; 2]>,
) -> Vec<VisualNode> {
    let mut col_rows = [0usize; 3];
    graph
        .nodes
        .iter()
        .map(|n| {
            let (title, subtitle, accent, inputs, is_output) = match &n.kind {
                MaterialNodeKind::ColorConstant { color } => (
                    "纯色",
                    format!("RGB {:.2},{:.2},{:.2}", color[0], color[1], color[2]),
                    Color::from_rgb8(180, 83, 9),
                    vec![],
                    false,
                ),
                MaterialNodeKind::ScalarConstant { value } => (
                    "标量",
                    format!("值 {:.2}", value),
                    Color::from_rgb8(100, 116, 139),
                    vec![],
                    false,
                ),
                MaterialNodeKind::Checker { scale, .. } => (
                    "棋盘格",
                    format!("缩放 {:.1}", scale),
                    Color::from_rgb8(37, 99, 235),
                    vec![],
                    false,
                ),
                MaterialNodeKind::Noise { scale, detail, .. } => (
                    "噪声纹理",
                    format!("缩放 {:.1} · {}层", scale, detail),
                    Color::from_rgb8(124, 58, 237),
                    vec![],
                    false,
                ),
                MaterialNodeKind::ColorRamp { input, stops } => (
                    "色带映射",
                    format!("{} 色标", stops.len()),
                    Color::from_rgb8(219, 39, 119),
                    vec![*input],
                    false,
                ),
                MaterialNodeKind::MixColor { factor, a, b, .. } => (
                    "颜色混合",
                    format!("系数 {:.2} ({a}+{b})", factor),
                    Color::from_rgb8(14, 116, 144),
                    vec![*a, *b],
                    false,
                ),
                MaterialNodeKind::BsdfOutput {
                    base_color_node,
                    metallic,
                    roughness,
                    ..
                } => (
                    "BSDF 输出",
                    format!("金属 {:.2} · 粗糙 {:.2}", metallic, roughness),
                    Color::from_rgb8(5, 150, 105),
                    base_color_node.into_iter().copied().collect(),
                    true,
                ),
            };
            let col = if is_output { 2 } else if !inputs.is_empty() { 1 } else { 0 };
            let r = col_rows[col];
            col_rows[col] += 1;
            let pos = saved_pos
                .get(&n.id)
                .map(|p| Point::new(p[0], p[1]))
                .unwrap_or_else(|| layout_default(r, is_output, !inputs.is_empty()));
            VisualNode {
                id: n.id,
                title: title.into(),
                subtitle,
                accent,
                pos,
                inputs,
                is_output,
            }
        })
        .collect()
}

fn geometry_visuals(
    graph: &GeometryGraph,
    saved_pos: &BTreeMap<u32, [f32; 2]>,
) -> Vec<VisualNode> {
    let mut col_rows = [0usize; 3];
    graph
        .nodes
        .iter()
        .map(|n| {
            let (title, subtitle, accent, inputs, is_output) = match &n.kind {
                GeometryNodeKind::Primitive { .. } => (
                    "基元几何",
                    "参数化源网格".into(),
                    Color::from_rgb8(37, 99, 235),
                    vec![],
                    false,
                ),
                GeometryNodeKind::Transform { input, position, .. } => (
                    "几何变换",
                    format!("移 {:.2},{:.2},{:.2}", position[0], position[1], position[2]),
                    Color::from_rgb8(14, 116, 144),
                    vec![*input],
                    false,
                ),
                GeometryNodeKind::Array { input, count, offset, .. } => (
                    "线性阵列",
                    format!("×{count} · 距 {offset:.2}m"),
                    Color::from_rgb8(124, 58, 237),
                    vec![*input],
                    false,
                ),
                GeometryNodeKind::RadialArray { input, count, radius, .. } => (
                    "圆周阵列",
                    format!("×{count} · 半径 {radius:.2}m"),
                    Color::from_rgb8(217, 119, 6),
                    vec![*input],
                    false,
                ),
                GeometryNodeKind::Subdivide { input, levels } => (
                    "曲面细分",
                    format!("级别 {levels}"),
                    Color::from_rgb8(219, 39, 119),
                    vec![*input],
                    false,
                ),
                GeometryNodeKind::Merge { inputs } => (
                    "合并几何",
                    format!("{} 路合并", inputs.len()),
                    Color::from_rgb8(79, 70, 229),
                    inputs.clone(),
                    false,
                ),
                GeometryNodeKind::GroupOutput { input } => (
                    "几何输出",
                    format!("来自 #{input}"),
                    Color::from_rgb8(5, 150, 105),
                    vec![*input],
                    true,
                ),
            };
            let col = if is_output { 2 } else if !inputs.is_empty() { 1 } else { 0 };
            let r = col_rows[col];
            col_rows[col] += 1;
            let pos = saved_pos
                .get(&n.id)
                .map(|p| Point::new(p[0], p[1]))
                .unwrap_or_else(|| layout_default(r, is_output, !inputs.is_empty()));
            VisualNode {
                id: n.id,
                title: title.into(),
                subtitle,
                accent,
                pos,
                inputs,
                is_output,
            }
        })
        .collect()
}

pub(super) fn view_node_editor<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let tab = st.node_editor_tab;
    let act = |m| Message::Studio3D(m);
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    let active_node = st.scene.selected_node();
    let mat_graph = active_node
        .and_then(|n| n.material_graph.as_deref())
        .and_then(|name| st.scene.material_graphs.get(name));
    let geo_graph = active_node
        .and_then(|n| n.geometry_graph.as_deref())
        .and_then(|name| st.scene.geometry_graphs.get(name));

    let header = row![
        text("交互式节点编辑器")
            .size(11.4)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        toolbar_pill(
            "材质节点",
            tab == NodeEditorTab::Material,
            p,
            act(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Material)),
        ),
        toolbar_pill(
            "几何节点",
            tab == NodeEditorTab::Geometry,
            p,
            act(Studio3DMessage::SetNodeEditorTab(NodeEditorTab::Geometry)),
        ),
        if tab == NodeEditorTab::Material {
            row![
                toolbar_pill("+ 噪声", false, p, act(Studio3DMessage::AddGraphNode("noise".into()))),
                toolbar_pill("+ 棋盘", false, p, act(Studio3DMessage::AddGraphNode("checker".into()))),
                toolbar_pill("+ 混合", false, p, act(Studio3DMessage::AddGraphNode("mix".into()))),
            ]
            .spacing(4)
        } else {
            row![
                toolbar_pill("+ 阵列", false, p, act(Studio3DMessage::AddGraphNode("array".into()))),
                toolbar_pill("+ 圆周阵列", false, p, act(Studio3DMessage::AddGraphNode("radial".into()))),
                toolbar_pill("+ 细分", false, p, act(Studio3DMessage::AddGraphNode("subdivide".into()))),
            ]
            .spacing(4)
        },
        space::horizontal(),
        text("拖动节点排布 · 选中节点调参或切换连线")
            .size(10.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        toolbar_pill("关闭", false, p, act(Studio3DMessage::ToggleNodeEditor)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let visuals = match tab {
        NodeEditorTab::Material => mat_graph
            .map(|g| material_visuals(g, &st.node_editor_positions))
            .unwrap_or_default(),
        NodeEditorTab::Geometry => geo_graph
            .map(|g| geometry_visuals(g, &st.node_editor_positions))
            .unwrap_or_default(),
    };

    let canvas_area: Element<'a, Message> = if visuals.is_empty() {
        container(
            text(if active_node.is_none() {
                "请先选中一个网格对象，再点击上方「+ 噪声 / + 棋盘 / + 阵列」创建节点图。"
            } else {
                "当前物体尚未绑定该类节点图。点击上方「+ 噪声 / + 棋盘 / + 阵列 / + 圆周阵列」即可立即生成可连线节点图。"
            })
            .size(11.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink2),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(p.bg_tint_panel, 8.0.into()))
        .into()
    } else {
        container(
            canvas_widget(NodeGraphCanvas {
                nodes: visuals.clone(),
                selected_id: st.node_editor_selected_id,
                bg: p.bg_tint_panel,
                card_bg: p.bg_paper,
                ink1,
                ink2,
            })
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| flat_surface(p.bg_tint_panel, 8.0.into()))
        .into()
    };

    // Right live parameter & wiring panel for the selected node
    let mut param_col = column![].spacing(6).width(Length::Fill);
    let sel_id = st
        .node_editor_selected_id
        .or_else(|| visuals.last().map(|n| n.id));
    let param_step = |label: String, nid: u32, key: &'static str, d: f32| {
        row![
            text(label).size(10.3).font(mono_font()).color(ink2),
            space::horizontal(),
            toolbar_pill("−", false, p, act(Studio3DMessage::AdjustGraphParam { node_id: nid, param: key.into(), delta: -d })),
            toolbar_pill("+", false, p, act(Studio3DMessage::AdjustGraphParam { node_id: nid, param: key.into(), delta: d })),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    };

    if let Some(nid) = sel_id {
        match tab {
            NodeEditorTab::Material => {
                if let Some(g) = mat_graph
                    && let Some(node) = g.nodes.iter().find(|n| n.id == nid)
                {
                    let upstream: Vec<u32> = g
                        .nodes
                        .iter()
                        .filter(|x| x.id != nid && !matches!(x.kind, MaterialNodeKind::BsdfOutput { .. }))
                        .map(|x| x.id)
                        .collect();
                    param_col = param_col.push(
                        text(format!("节点 #{nid} 参数与连线"))
                            .size(10.8)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    );
                    match &node.kind {
                        MaterialNodeKind::Checker { scale, .. } => {
                            param_col = param_col.push(param_step(format!("缩放 {scale:.1}"), nid, "scale", 2.0));
                        }
                        MaterialNodeKind::Noise { scale, detail, .. } => {
                            param_col = param_col
                                .push(param_step(format!("缩放 {scale:.1}"), nid, "scale", 2.0))
                                .push(param_step(format!("层数 {detail}"), nid, "detail", 1.0));
                        }
                        MaterialNodeKind::MixColor { factor, a, b, .. } => {
                            param_col = param_col
                                .push(param_step(format!("混合系数 {factor:.2}"), nid, "factor", 0.1))
                                .push(text(format!("输入 A: #{a}  输入 B: #{b}")).size(10.0).font(mono_font()).color(ink3));
                            if let Some(&next_a) = upstream.iter().find(|&&u| u != *a) {
                                param_col = param_col.push(toolbar_pill(
                                    "切换输入 A 连线",
                                    false,
                                    p,
                                    act(Studio3DMessage::WireGraphNode { target_id: nid, slot: "a".into(), source_id: Some(next_a) }),
                                ));
                            }
                        }
                        MaterialNodeKind::BsdfOutput { base_color_node, metallic, roughness, transmission, .. } => {
                            param_col = param_col
                                .push(param_step(format!("金属度 {metallic:.2}"), nid, "metallic", 0.1))
                                .push(param_step(format!("粗糙度 {roughness:.2}"), nid, "roughness", 0.1))
                                .push(param_step(format!("透射度 {transmission:.2}"), nid, "transmission", 0.15));
                            let mut wire_row = row![].spacing(4);
                            for &u in upstream.iter().take(4) {
                                wire_row = wire_row.push(toolbar_pill(
                                    if *base_color_node == Some(u) { "●已连" } else { "连入" },
                                    *base_color_node == Some(u),
                                    p,
                                    act(Studio3DMessage::WireGraphNode {
                                        target_id: nid,
                                        slot: "base_color".into(),
                                        source_id: Some(u),
                                    }),
                                ));
                            }
                            if !upstream.is_empty() {
                                param_col = param_col
                                    .push(text(format!("底色输入源：{:?}", base_color_node)).size(10.0).font(mono_font()).color(ink3))
                                    .push(wire_row);
                            }
                        }
                        _ => {}
                    }
                    if !matches!(node.kind, MaterialNodeKind::BsdfOutput { .. }) {
                        param_col = param_col.push(toolbar_pill(
                            "删除此节点",
                            false,
                            p,
                            act(Studio3DMessage::RemoveGraphNode(nid)),
                        ));
                    }
                }
            }
            NodeEditorTab::Geometry => {
                if let Some(g) = geo_graph
                    && let Some(node) = g.nodes.iter().find(|n| n.id == nid)
                {
                    let upstream: Vec<u32> = g
                        .nodes
                        .iter()
                        .filter(|x| x.id != nid && !matches!(x.kind, GeometryNodeKind::GroupOutput { .. }))
                        .map(|x| x.id)
                        .collect();
                    param_col = param_col.push(
                        text(format!("几何节点 #{nid} 参数"))
                            .size(10.8)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    );
                    match &node.kind {
                        GeometryNodeKind::Array { count, offset, .. } => {
                            param_col = param_col
                                .push(param_step(format!("数量 {count}"), nid, "count", 1.0))
                                .push(param_step(format!("间距 {offset:.2}m"), nid, "offset", 0.1));
                        }
                        GeometryNodeKind::RadialArray { count, radius, .. } => {
                            param_col = param_col
                                .push(param_step(format!("数量 {count}"), nid, "count", 1.0))
                                .push(param_step(format!("半径 {radius:.2}m"), nid, "radius", 0.05));
                        }
                        GeometryNodeKind::Subdivide { levels, .. } => {
                            param_col = param_col.push(param_step(format!("细分级 {levels}"), nid, "levels", 1.0));
                        }
                        GeometryNodeKind::GroupOutput { input } => {
                            param_col = param_col.push(
                                text(format!("输出源节点：#{input}"))
                                    .size(10.0)
                                    .font(mono_font())
                                    .color(ink3),
                            );
                            if let Some(&alt) = upstream.iter().find(|&&u| u != *input) {
                                param_col = param_col.push(toolbar_pill(
                                    "切换输出连线",
                                    false,
                                    p,
                                    act(Studio3DMessage::WireGraphNode {
                                        target_id: nid,
                                        slot: "input".into(),
                                        source_id: Some(alt),
                                    }),
                                ));
                            }
                        }
                        _ => {}
                    }
                    if !matches!(node.kind, GeometryNodeKind::GroupOutput { .. } | GeometryNodeKind::Primitive { .. }) {
                        param_col = param_col.push(toolbar_pill(
                            "删除此节点",
                            false,
                            p,
                            act(Studio3DMessage::RemoveGraphNode(nid)),
                        ));
                    }
                }
            }
        }
    }

    let param_box = container(paper_scroll(param_col, p).width(Length::Fill).height(Length::Fill))
        .width(Length::Fixed(248.0))
        .height(Length::Fill)
        .padding(8)
        .style(move |_| flat_surface(p.bg_tint_panel, 8.0.into()));

    container(
        column![
            header,
            row![canvas_area, param_box].spacing(8).height(Length::Fill),
        ]
        .spacing(6)
        .height(Length::Fill),
    )
    .padding(8)
    .width(Length::Fill)
    .height(Length::Fixed(226.0))
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
    .into()
}

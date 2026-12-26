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
    /// Named input slots (`slot_name`, `connected_source_id`), rendered on the left edge so users
    /// can drag a Bézier wire from any output socket directly onto any input socket.
    input_slots: Vec<(&'static str, Option<u32>)>,
    is_output: bool,
}

struct NodeGraphCanvas {
    nodes: Vec<VisualNode>,
    selected_id: Option<u32>,
    pan: [f32; 2],
    zoom: f32,
    bg: Color,
    card_bg: Color,
    ink1: Color,
    ink2: Color,
}

impl NodeGraphCanvas {
    const NODE_W: f32 = 136.0;
    const NODE_H: f32 = 56.0;

    fn world_to_screen(&self, p: Point) -> Point {
        Point::new(p.x * self.zoom + self.pan[0], p.y * self.zoom + self.pan[1])
    }

    fn screen_to_world(&self, p: Point) -> Point {
        let z = self.zoom.max(0.25);
        Point::new((p.x - self.pan[0]) / z, (p.y - self.pan[1]) / z)
    }

    fn output_socket_screen(&self, n: &VisualNode) -> Point {
        self.world_to_screen(Point::new(n.pos.x + Self::NODE_W, n.pos.y + 32.0))
    }

    fn input_socket_screen(&self, n: &VisualNode, slot_i: usize) -> Point {
        self.world_to_screen(Point::new(n.pos.x, n.pos.y + 26.0 + slot_i as f32 * 14.0))
    }

    fn hit_output_socket(&self, screen_pos: Point) -> Option<u32> {
        for n in self.nodes.iter().rev() {
            if n.is_output {
                continue;
            }
            if self.output_socket_screen(n).distance(screen_pos) <= 11.0 {
                return Some(n.id);
            }
        }
        None
    }

    fn hit_input_socket(
        &self,
        screen_pos: Point,
        exclude_id: u32,
    ) -> Option<(u32, &'static str, Point)> {
        let hit_radius = 14.0;
        let mut best: Option<(f32, u32, &'static str, Point)> = None;
        for n in self.nodes.iter().rev() {
            if n.id == exclude_id {
                continue;
            }
            for (slot_i, &(slot_name, _)) in n.input_slots.iter().enumerate() {
                let pt = self.input_socket_screen(n, slot_i);
                let distance = pt.distance(screen_pos);
                if distance <= hit_radius
                    && best.as_ref().is_none_or(|(best_distance, ..)| distance < *best_distance)
                {
                    best = Some((distance, n.id, slot_name, pt));
                }
            }
        }
        best.map(|(_, node_id, slot_name, point)| (node_id, slot_name, point))
    }

    fn hit_node(&self, screen_pos: Point) -> Option<u32> {
        let w = self.screen_to_world(screen_pos);
        for n in self.nodes.iter().rev() {
            let r = Rectangle::new(n.pos, Size::new(Self::NODE_W, Self::NODE_H));
            if r.contains(w) {
                return Some(n.id);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy)]
enum CanvasDrag {
    MoveNode { id: u32, world_offset: Point },
    Wire { source_id: u32, cursor: Point },
    Pan { last: Point },
}

#[derive(Default)]
struct DragNodeState {
    drag: Option<CanvasDrag>,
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
                // 1. Output socket hit -> start interactive Bézier wire drag
                if let Some(src_id) = self.hit_output_socket(pos) {
                    state.drag = Some(CanvasDrag::Wire {
                        source_id: src_id,
                        cursor: pos,
                    });
                    return Some(Action::request_redraw().and_capture());
                }
                // 2. Node card hit -> select and start moving node
                if let Some(nid) = self.hit_node(pos) {
                    let node_pos = self.nodes.iter().find(|n| n.id == nid)?.pos;
                    let w = self.screen_to_world(pos);
                    state.drag = Some(CanvasDrag::MoveNode {
                        id: nid,
                        world_offset: Point::new(w.x - node_pos.x, w.y - node_pos.y),
                    });
                    return Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::SelectGraphNode(Some(nid))))
                            .and_capture(),
                    );
                }
                // 3. Empty canvas hit -> start panning canvas & clear selection
                state.drag = Some(CanvasDrag::Pan { last: pos });
                Some(
                    Action::publish(Message::Studio3D(Studio3DMessage::SelectGraphNode(None)))
                        .and_capture(),
                )
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let local = Point::new(position.x - bounds.x, position.y - bounds.y);
                match state.drag? {
                    CanvasDrag::MoveNode { id, world_offset } => {
                        let w = self.screen_to_world(local);
                        let wx = (w.x - world_offset.x).clamp(-600.0, 1400.0);
                        let wy = (w.y - world_offset.y).clamp(-400.0, 900.0);
                        Some(
                            Action::publish(Message::Studio3D(Studio3DMessage::MoveGraphNode(
                                id,
                                [wx, wy],
                            )))
                            .and_capture(),
                        )
                    }
                    CanvasDrag::Wire { source_id, .. } => {
                        state.drag = Some(CanvasDrag::Wire {
                            source_id,
                            cursor: local,
                        });
                        Some(Action::request_redraw().and_capture())
                    }
                    CanvasDrag::Pan { last } => {
                        let dx = local.x - last.x;
                        let dy = local.y - last.y;
                        state.drag = Some(CanvasDrag::Pan { last: local });
                        Some(
                            Action::publish(Message::Studio3D(Studio3DMessage::PanNodeEditor([
                                dx, dy,
                            ])))
                            .and_capture(),
                        )
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let drag = state.drag.take()?;
                if let CanvasDrag::Wire { source_id, cursor: last_pos } = drag {
                    let drop_pos = cursor.position_in(bounds).unwrap_or(last_pos);
                    if let Some((target_id, slot, _)) = self.hit_input_socket(drop_pos, source_id) {
                        return Some(
                            Action::publish(Message::Studio3D(Studio3DMessage::WireGraphNode {
                                target_id,
                                slot: slot.into(),
                                source_id: Some(source_id),
                            }))
                            .and_capture(),
                        );
                    }
                    return Some(Action::request_redraw().and_capture());
                }
                Some(Action::capture())
            }
            Event::Window(iced::window::Event::Unfocused)
            | Event::Mouse(mouse::Event::CursorLeft)
                if state.drag.is_some() =>
            {
                state.drag = None;
                Some(Action::request_redraw())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 32.0,
                };
                if lines.abs() > 0.001 {
                    Some(
                        Action::publish(Message::Studio3D(Studio3DMessage::ZoomNodeEditor(lines)))
                            .and_capture(),
                    )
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
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.bg);

        // Grid background scaled with zoom & pan
        let grid = (24.0 * self.zoom).clamp(12.0, 56.0);
        let ox = self.pan[0].rem_euclid(grid);
        let oy = self.pan[1].rem_euclid(grid);
        let grid_col = self.ink2.scale_alpha(0.10);
        let mut gx = ox;
        while gx < bounds.width {
            frame.stroke(
                &Path::line(Point::new(gx, 0.0), Point::new(gx, bounds.height)),
                Stroke::default().with_width(1.0).with_color(grid_col),
            );
            gx += grid;
        }
        let mut gy = oy;
        while gy < bounds.height {
            frame.stroke(
                &Path::line(Point::new(0.0, gy), Point::new(bounds.width, gy)),
                Stroke::default().with_width(1.0).with_color(grid_col),
            );
            gy += grid;
        }

        let node_map: BTreeMap<u32, &VisualNode> = self.nodes.iter().map(|n| (n.id, n)).collect();

        // Draw cubic Bézier wires from upstream output socket -> downstream input socket
        for n in &self.nodes {
            for (slot_i, &(_, maybe_src)) in n.input_slots.iter().enumerate() {
                let Some(src_id) = maybe_src else {
                    continue;
                };
                let Some(&src_node) = node_map.get(&src_id) else {
                    continue;
                };
                let p0 = self.output_socket_screen(src_node);
                let p1 = self.input_socket_screen(n, slot_i);
                let dx = ((p1.x - p0.x).abs() * 0.45).max(28.0 * self.zoom);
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

        let hovered_target = match state.drag {
            Some(CanvasDrag::Wire { source_id, cursor }) => {
                self.hit_input_socket(cursor, source_id)
            }
            _ => None,
        };

        // Draw node cards
        let nw = Self::NODE_W * self.zoom;
        let nh = Self::NODE_H * self.zoom;
        for n in &self.nodes {
            let sel = self.selected_id == Some(n.id);
            let sp = self.world_to_screen(n.pos);
            let rect = Path::rounded_rectangle(sp, Size::new(nw, nh), (7.0 * self.zoom).into());
            frame.fill(&rect, self.card_bg);
            frame.stroke(
                &rect,
                Stroke::default()
                    .with_width(if sel { 2.2 } else { 1.0 })
                    .with_color(if sel {
                        Color::from_rgb8(234, 88, 12)
                    } else {
                        self.ink2.scale_alpha(0.32)
                    }),
            );
            // Colored header bar
            let hdr = Path::rounded_rectangle(
                sp,
                Size::new(nw, 19.0 * self.zoom),
                (7.0 * self.zoom).into(),
            );
            frame.fill(&hdr, n.accent);
            frame.fill_text(Text {
                content: format!("#{} {}", n.id, n.title),
                position: Point::new(sp.x + 8.0 * self.zoom, sp.y + 3.0 * self.zoom),
                color: Color::WHITE,
                size: (10.2 * self.zoom).clamp(7.5, 16.0).into(),
                ..Text::default()
            });
            frame.fill_text(Text {
                content: n.subtitle.clone(),
                position: Point::new(sp.x + 8.0 * self.zoom, sp.y + 27.0 * self.zoom),
                color: self.ink2,
                size: (9.6 * self.zoom).clamp(7.0, 15.0).into(),
                ..Text::default()
            });
            // Input socket dots (left edge)
            for (slot_i, &(slot_name, _)) in n.input_slots.iter().enumerate() {
                let c = self.input_socket_screen(n, slot_i);
                let is_snap = hovered_target
                    .is_some_and(|(tid, sname, _)| tid == n.id && sname == slot_name);
                let r = if is_snap { 6.0 } else { 4.2 * self.zoom.clamp(0.75, 1.3) };
                frame.fill(
                    &Path::circle(c, r),
                    if is_snap {
                        Color::from_rgb8(234, 88, 12)
                    } else {
                        Color::from_rgb8(59, 130, 246)
                    },
                );
            }
            // Output socket dot (right edge)
            if !n.is_output {
                let c = self.output_socket_screen(n);
                let r = 4.5 * self.zoom.clamp(0.75, 1.3);
                frame.fill(&Path::circle(c, r), Color::from_rgb8(16, 185, 129));
            }
        }

        // Draw live interactive Bézier preview wire when dragging from an output socket
        if let Some(CanvasDrag::Wire { source_id, cursor }) = state.drag
            && let Some(&src_node) = node_map.get(&source_id)
        {
            let p0 = self.output_socket_screen(src_node);
            let p1 = hovered_target.map(|(_, _, pt)| pt).unwrap_or(cursor);
            let dx = ((p1.x - p0.x).abs() * 0.45).max(32.0);
            let preview = Path::new(|b| {
                b.move_to(p0);
                b.bezier_curve_to(
                    Point::new(p0.x + dx, p0.y),
                    Point::new(p1.x - dx, p1.y),
                    p1,
                );
            });
            frame.stroke(
                &preview,
                Stroke::default()
                    .with_width(2.6)
                    .with_color(Color::from_rgb8(234, 88, 12)),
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
        if state.drag.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if let Some(pos) = cursor.position_in(bounds) {
            if self.hit_output_socket(pos).is_some() {
                return mouse::Interaction::Crosshair;
            }
            if self.hit_node(pos).is_some() {
                return mouse::Interaction::Grab;
            }
        }
        mouse::Interaction::default()
    }
}

const NODE_COL_GAP: f32 = 186.0;
const NODE_ROW_GAP: f32 = 86.0;
const NODE_MARGIN_X: f32 = 24.0;
const NODE_MARGIN_Y: f32 = 20.0;

#[derive(Clone)]
struct LayoutSpec {
    id: u32,
    inputs: Vec<u32>,
    is_output: bool,
}

/// Deterministic, cycle-safe topological layered auto-layout for node graphs:
/// - Longest-path depth assigns each node's X column (`src.x < dst.x` on all DAG edges)
/// - Output nodes sit cleanly in the rightmost column
/// - Barycenter ordering minimizes wire crossings inside each layer
/// - Zero overlapping cards even for large multi-layer graphs
fn compute_topological_layout(specs: &[LayoutSpec]) -> BTreeMap<u32, [f32; 2]> {
    let mut positions = BTreeMap::new();
    if specs.is_empty() {
        return positions;
    }
    let ids: std::collections::HashSet<u32> = specs.iter().map(|s| s.id).collect();
    let incoming: BTreeMap<u32, Vec<u32>> = specs
        .iter()
        .map(|s| {
            let valid: Vec<u32> = s
                .inputs
                .iter()
                .copied()
                .filter(|&u| u != s.id && ids.contains(&u))
                .collect();
            (s.id, valid)
        })
        .collect();
    let is_out: BTreeMap<u32, bool> = specs.iter().map(|s| (s.id, s.is_output)).collect();

    // Memoized longest-path depth with cycle guard.
    fn depth_of(
        id: u32,
        incoming: &BTreeMap<u32, Vec<u32>>,
        memo: &mut BTreeMap<u32, usize>,
        visiting: &mut std::collections::HashSet<u32>,
    ) -> usize {
        if let Some(&d) = memo.get(&id) {
            return d;
        }
        if !visiting.insert(id) {
            return 0; // break cycle safely
        }
        let mut d = 0usize;
        if let Some(ins) = incoming.get(&id) {
            for &src in ins {
                d = d.max(depth_of(src, incoming, memo, visiting) + 1);
            }
        }
        visiting.remove(&id);
        memo.insert(id, d);
        d
    }

    let mut memo = BTreeMap::new();
    let mut visiting = std::collections::HashSet::new();
    let mut sorted_ids: Vec<u32> = specs.iter().map(|s| s.id).collect();
    sorted_ids.sort_unstable();
    let mut max_non_out = 0usize;
    for &id in &sorted_ids {
        let d = depth_of(id, &incoming, &mut memo, &mut visiting);
        if !is_out.get(&id).copied().unwrap_or(false) {
            max_non_out = max_non_out.max(d);
        }
    }
    let has_non_out = sorted_ids.iter().any(|id| !is_out.get(id).copied().unwrap_or(false));
    let out_col = if has_non_out { max_non_out + 1 } else { 0 };
    let mut layers: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for &id in &sorted_ids {
        let col = if is_out.get(&id).copied().unwrap_or(false) {
            out_col.max(*memo.get(&id).unwrap_or(&0))
        } else {
            *memo.get(&id).unwrap_or(&0)
        };
        layers.entry(col).or_default().push(id);
    }

    // Order each layer by upstream barycenter to reduce wire crossings.
    let mut row_index: BTreeMap<u32, f32> = BTreeMap::new();
    let max_rows = layers.values().map(|v| v.len()).max().unwrap_or(1);
    let total_h = (max_rows as f32 - 1.0) * NODE_ROW_GAP;
    let mut col_keys: Vec<usize> = layers.keys().copied().collect();
    col_keys.sort_unstable();
    for (visual_col, col_k) in col_keys.into_iter().enumerate() {
        let list = layers.get_mut(&col_k).unwrap();
        if visual_col > 0 {
            list.sort_by(|a, b| {
                let bary = |nid: u32| -> f32 {
                    let mut sum = 0.0f32;
                    let mut cnt = 0usize;
                    if let Some(ins) = incoming.get(&nid) {
                        for &u in ins {
                            if let Some(&r) = row_index.get(&u) {
                                sum += r;
                                cnt += 1;
                            }
                        }
                    }
                    if cnt > 0 { sum / cnt as f32 } else { nid as f32 }
                };
                bary(*a)
                    .partial_cmp(&bary(*b))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cmp(b))
            });
        }
        let col_h = (list.len() as f32 - 1.0) * NODE_ROW_GAP;
        let y0 = NODE_MARGIN_Y + (total_h - col_h) * 0.5;
        let x = NODE_MARGIN_X + visual_col as f32 * NODE_COL_GAP;
        for (ri, &id) in list.iter().enumerate() {
            row_index.insert(id, ri as f32);
            positions.insert(id, [x, y0 + ri as f32 * NODE_ROW_GAP]);
        }
    }
    positions
}

fn material_visuals(
    graph: &MaterialGraph,
    saved_pos: &BTreeMap<u32, [f32; 2]>,
) -> Vec<VisualNode> {
    let mut raw: Vec<(u32, String, String, Color, Vec<(&'static str, Option<u32>)>, bool)> =
        Vec::with_capacity(graph.nodes.len());
    let mut specs = Vec::with_capacity(graph.nodes.len());
    for n in &graph.nodes {
        let (title, subtitle, accent, input_slots, is_output) = match &n.kind {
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
                vec![("input", Some(*input))],
                false,
            ),
            MaterialNodeKind::MixColor { factor, a, b, .. } => (
                "颜色混合",
                format!("系数 {:.2} ({a}+{b})", factor),
                Color::from_rgb8(14, 116, 144),
                vec![("a", Some(*a)), ("b", Some(*b))],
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
                vec![("base_color", *base_color_node)],
                true,
            ),
        };
        let inputs = input_slots.iter().filter_map(|(_, s)| *s).collect();
        specs.push(LayoutSpec {
            id: n.id,
            inputs,
            is_output,
        });
        raw.push((n.id, title.into(), subtitle, accent, input_slots, is_output));
    }
    let auto_pos = compute_topological_layout(&specs);
    raw.into_iter()
        .map(|(id, title, subtitle, accent, input_slots, is_output)| {
            let p = saved_pos
                .get(&id)
                .or_else(|| auto_pos.get(&id))
                .copied()
                .unwrap_or([NODE_MARGIN_X, NODE_MARGIN_Y]);
            VisualNode {
                id,
                title,
                subtitle,
                accent,
                pos: Point::new(p[0], p[1]),
                input_slots,
                is_output,
            }
        })
        .collect()
}

fn geometry_visuals(
    graph: &GeometryGraph,
    saved_pos: &BTreeMap<u32, [f32; 2]>,
) -> Vec<VisualNode> {
    let mut raw: Vec<(u32, String, String, Color, Vec<(&'static str, Option<u32>)>, bool)> =
        Vec::with_capacity(graph.nodes.len());
    let mut specs = Vec::with_capacity(graph.nodes.len());
    for n in &graph.nodes {
        let (title, subtitle, accent, input_slots, is_output) = match &n.kind {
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
                vec![("input", Some(*input))],
                false,
            ),
            GeometryNodeKind::Array { input, count, offset, .. } => (
                "线性阵列",
                format!("×{count} · 距 {offset:.2}m"),
                Color::from_rgb8(124, 58, 237),
                vec![("input", Some(*input))],
                false,
            ),
            GeometryNodeKind::RadialArray { input, count, radius, .. } => (
                "圆周阵列",
                format!("×{count} · 半径 {radius:.2}m"),
                Color::from_rgb8(217, 119, 6),
                vec![("input", Some(*input))],
                false,
            ),
            GeometryNodeKind::Subdivide { input, levels } => (
                "曲面细分",
                format!("级别 {levels}"),
                Color::from_rgb8(219, 39, 119),
                vec![("input", Some(*input))],
                false,
            ),
            GeometryNodeKind::Merge { inputs } => (
                "合并几何",
                format!("{} 路合并", inputs.len()),
                Color::from_rgb8(79, 70, 229),
                inputs.iter().map(|&id| ("input", Some(id))).collect(),
                false,
            ),
            GeometryNodeKind::GroupOutput { input } => (
                "几何输出",
                format!("来自 #{input}"),
                Color::from_rgb8(5, 150, 105),
                vec![("input", Some(*input))],
                true,
            ),
        };
        let inputs = input_slots.iter().filter_map(|(_, s)| *s).collect();
        specs.push(LayoutSpec {
            id: n.id,
            inputs,
            is_output,
        });
        raw.push((n.id, title.into(), subtitle, accent, input_slots, is_output));
    }
    let auto_pos = compute_topological_layout(&specs);
    raw.into_iter()
        .map(|(id, title, subtitle, accent, input_slots, is_output)| {
            let p = saved_pos
                .get(&id)
                .or_else(|| auto_pos.get(&id))
                .copied()
                .unwrap_or([NODE_MARGIN_X, NODE_MARGIN_Y]);
            VisualNode {
                id,
                title,
                subtitle,
                accent,
                pos: Point::new(p[0], p[1]),
                input_slots,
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
        text("拖绿点至蓝点连线 · 拖背景平移 · 滚轮缩放")
            .size(10.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        toolbar_pill("自动布局", false, p, act(Studio3DMessage::ResetNodeEditorView)),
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
                pan: st.node_editor_pan,
                zoom: st.node_editor_zoom,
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

#[cfg(test)]
mod tests {
    use super::*;
    use canvas::Program;

    #[test]
    fn hit_input_socket_prefers_nearest_slot_at_any_zoom() {
        let mut canvas = NodeGraphCanvas {
            nodes: vec![VisualNode {
                id: 4,
                title: "颜色混合".into(),
                subtitle: "".into(),
                accent: Color::BLACK,
                pos: Point::new(240.0, 20.0),
                input_slots: vec![("a", Some(2)), ("b", Some(3))],
                is_output: false,
            }],
            selected_id: None,
            pan: [0.0, 0.0],
            zoom: 1.0,
            bg: Color::WHITE,
            card_bg: Color::WHITE,
            ink1: Color::BLACK,
            ink2: Color::BLACK,
        };
        for zoom in [1.0, 0.88, 0.55] {
            canvas.zoom = zoom;
            let b = canvas.input_socket_screen(&canvas.nodes[0], 1);
            let hit = canvas.hit_input_socket(b, 2).expect("B socket should be hit");
            assert_eq!(hit.0, 4);
            assert_eq!(hit.1, "b");
        }
    }

    #[test]
    fn dragging_output_socket_to_input_socket_publishes_wire_message() {
        let canvas = NodeGraphCanvas {
            nodes: vec![
                VisualNode {
                    id: 2,
                    title: "噪声纹理".into(),
                    subtitle: "".into(),
                    accent: Color::BLACK,
                    pos: Point::new(20.0, 20.0),
                    input_slots: vec![],
                    is_output: false,
                },
                VisualNode {
                    id: 1,
                    title: "BSDF 输出".into(),
                    subtitle: "".into(),
                    accent: Color::BLACK,
                    pos: Point::new(240.0, 20.0),
                    input_slots: vec![("base_color", None)],
                    is_output: true,
                },
            ],
            selected_id: None,
            pan: [0.0, 0.0],
            zoom: 1.0,
            bg: Color::WHITE,
            card_bg: Color::WHITE,
            ink1: Color::BLACK,
            ink2: Color::BLACK,
        };
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(500.0, 200.0));
        let mut state = DragNodeState::default();
        let out_pt = canvas.output_socket_screen(&canvas.nodes[0]);
        let in_pt = canvas.input_socket_screen(&canvas.nodes[1], 0);

        let _ = canvas.update(
            &mut state,
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            bounds,
            mouse::Cursor::Available(out_pt),
        );
        assert!(matches!(state.drag, Some(CanvasDrag::Wire { source_id: 2, .. })));
        let _ = canvas.update(
            &mut state,
            &Event::Mouse(mouse::Event::CursorMoved { position: in_pt }),
            bounds,
            mouse::Cursor::Available(in_pt),
        );
        let rel = canvas
            .update(
                &mut state,
                &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                bounds,
                mouse::Cursor::Available(in_pt),
            )
            .expect("dropping wire on input socket must publish WireGraphNode");
        assert!(matches!(
            rel.into_inner().0,
            Some(Message::Studio3D(Studio3DMessage::WireGraphNode {
                target_id: 1,
                slot,
                source_id: Some(2),
            })) if slot == "base_color"
        ));
    }

    #[test]
    fn topological_layout_separates_multi_layer_dag_without_overlap() {
        // 8-node DAG across 4 layers with 4 sources in layer 0 (old `idx % 3` would overlap!).
        let specs = vec![
            LayoutSpec { id: 1, inputs: vec![], is_output: false },
            LayoutSpec { id: 2, inputs: vec![], is_output: false },
            LayoutSpec { id: 3, inputs: vec![], is_output: false },
            LayoutSpec { id: 4, inputs: vec![], is_output: false },
            LayoutSpec { id: 5, inputs: vec![1, 2], is_output: false },
            LayoutSpec { id: 6, inputs: vec![3, 4], is_output: false },
            LayoutSpec { id: 7, inputs: vec![5, 6], is_output: false },
            LayoutSpec { id: 8, inputs: vec![7], is_output: true },
        ];
        let pos = compute_topological_layout(&specs);
        assert_eq!(pos.len(), 8);
        // Every directed edge flows strictly left-to-right.
        for s in &specs {
            let dp = pos[&s.id];
            for &src in &s.inputs {
                let sp = pos[&src];
                assert!(
                    sp[0] < dp[0],
                    "edge {src} -> {} must flow left-to-right ({} < {})",
                    s.id, sp[0], dp[0]
                );
            }
        }
        // Output node sits strictly rightmost.
        let out_x = pos[&8][0];
        for id in 1..=7 {
            assert!(pos[&id][0] < out_x, "output node #8 must be rightmost");
        }
        // Zero card overlap (card footprint 140×54 inside 186×86 grid spacing).
        let ids: Vec<u32> = specs.iter().map(|s| s.id).collect();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                let a = pos[&ids[i]];
                let b = pos[&ids[j]];
                let sep_x = (a[0] - b[0]).abs() >= NodeGraphCanvas::NODE_W;
                let sep_y = (a[1] - b[1]).abs() >= NodeGraphCanvas::NODE_H;
                assert!(
                    sep_x || sep_y,
                    "nodes #{} and #{} overlap: {:?} vs {:?}",
                    ids[i], ids[j], a, b
                );
            }
        }
        // Determinism check.
        assert_eq!(pos, compute_topological_layout(&specs));
    }

    #[test]
    fn topological_layout_handles_cycles_safely() {
        let specs = vec![
            LayoutSpec { id: 1, inputs: vec![2], is_output: false },
            LayoutSpec { id: 2, inputs: vec![1], is_output: false },
            LayoutSpec { id: 3, inputs: vec![2], is_output: true },
        ];
        let pos = compute_topological_layout(&specs);
        assert_eq!(pos.len(), 3);
        assert!(pos[&3][0] >= pos[&1][0] && pos[&3][0] >= pos[&2][0]);
    }
}

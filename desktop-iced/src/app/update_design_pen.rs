//! Photoshop-grade Pen tool handlers for Design Studio:
//! - Three drawing modes: Shape (`形状`), Path (`路径`), Pixels (`像素`)
//! - Working path (`work_path`) without polluting the layer stack
//! - `Ctrl/Cmd + Enter`: exact mathematical cubic Bézier -> anti-aliased `SelectionMask`
//! - `Ctrl/Cmd + J`: Photoshop cutout (`SelectionCopyToNewLayer`)
//! - Live `Ctrl/Cmd + Drag` & `Alt/Option + Drag` anchor/handle micro-editing on drafts & work paths
//! - Stroke Path / Fill Path / Work Path -> Vector Shape conversion.

use crate::QuickAgentApp;
use crate::state::{BezierHandleKind, DesignTool, Message, PenMode};
use iced::Task;
use rust_design::{
    BezierPoint, DesignNode, NodeKind, Paint, SelectionMask, StrokeStyle, render_document_pixmap,
};

impl QuickAgentApp {
    pub(super) fn design_pen_add_point(
        &mut self,
        anchor: [f32; 2],
        handle_in: Option<[f32; 2]>,
        handle_out: Option<[f32; 2]>,
    ) -> Task<Message> {
        self.state.design_studio.push_pen_undo();
        let resolved_in = handle_in.or_else(|| {
            handle_out.map(|ho| [2.0 * anchor[0] - ho[0], 2.0 * anchor[1] - ho[1]])
        });
        self.state.design_studio.pen_draft.push(BezierPoint {
            anchor,
            handle_in: resolved_in,
            handle_out,
        });
        self.state.design_studio.canvas_revision =
            self.state.design_studio.canvas_revision.wrapping_add(1);
        Task::none()
    }

    pub(super) fn design_pen_finish(&mut self, closed: bool) -> Task<Message> {
        if self.state.design_studio.tool == DesignTool::Crop
            && self.state.design_studio.crop_rect_draft.is_some()
        {
            return self.design_apply_crop_draft();
        }
        if self.state.design_studio.pen_draft.len() < 2 {
            self.state.design_studio.pen_draft.clear();
            return Task::none();
        }
        match self.state.design_studio.pen_mode {
            PenMode::Shape => {
                let points = std::mem::take(&mut self.state.design_studio.pen_draft);
                self.state.design_studio.clear_pen_history();
                self.commit_bezier_as_shape_layer(points, closed);
            }
            PenMode::Path => {
                self.state.design_studio.push_pen_undo();
                let points = std::mem::take(&mut self.state.design_studio.pen_draft);
                self.state.design_studio.work_path = Some((points, closed));
                self.state.design_studio.canvas_revision =
                    self.state.design_studio.canvas_revision.wrapping_add(1);
                self.state.design_studio.notice = Some(
                    "已创建工作路径 · Ctrl/Cmd+Z 可逐步撤销，Delete/Backspace 删除路径，Ctrl/Cmd+Enter 转选区"
                        .into(),
                );
            }
            PenMode::Pixels => {
                let points = std::mem::take(&mut self.state.design_studio.pen_draft);
                self.state.design_studio.clear_pen_history();
                self.rasterize_bezier_pixels(&points, closed);
            }
        }
        Task::none()
    }

    pub(super) fn design_pen_cancel(&mut self) -> Task<Message> {
        if !self.state.design_studio.pen_draft.is_empty() {
            self.state.design_studio.push_pen_undo();
            self.state.design_studio.pen_draft.clear();
            self.state.design_studio.canvas_revision =
                self.state.design_studio.canvas_revision.wrapping_add(1);
            self.state.design_studio.notice = Some("已取消正在绘制的钢笔路径（可 Ctrl/Cmd+Z 恢复）".into());
        }
        Task::none()
    }

    pub(super) fn design_pen_update_draft_point(
        &mut self,
        is_work_path: bool,
        index: usize,
        handle: BezierHandleKind,
        pos: [f32; 2],
        break_tangent: bool,
        commit_undo: bool,
    ) -> Task<Message> {
        if commit_undo {
            self.state.design_studio.push_pen_undo();
        }
        let target: Option<&mut Vec<BezierPoint>> = if is_work_path {
            self.state
                .design_studio
                .work_path
                .as_mut()
                .map(|(pts, _)| pts)
        } else {
            Some(&mut self.state.design_studio.pen_draft)
        };
        if let Some(pts) = target
            && let Some(pt) = pts.get_mut(index)
        {
            match handle {
                BezierHandleKind::Anchor => {
                    if break_tangent {
                        // Alt/Option + drag anchor = Convert Anchor Point: pull fresh symmetric handles
                        let opp = [2.0 * pt.anchor[0] - pos[0], 2.0 * pt.anchor[1] - pos[1]];
                        pt.handle_out = Some(pos);
                        pt.handle_in = Some(opp);
                    } else {
                        // Ctrl/Cmd + drag anchor = Direct Select move anchor + shift handles rigidly
                        let dx = pos[0] - pt.anchor[0];
                        let dy = pos[1] - pt.anchor[1];
                        pt.anchor = pos;
                        if let Some(hi) = pt.handle_in.as_mut() {
                            hi[0] += dx;
                            hi[1] += dy;
                        }
                        if let Some(ho) = pt.handle_out.as_mut() {
                            ho[0] += dx;
                            ho[1] += dy;
                        }
                    }
                }
                BezierHandleKind::In => {
                    pt.handle_in = Some(pos);
                    if !break_tangent {
                        pt.handle_out = Some([
                            2.0 * pt.anchor[0] - pos[0],
                            2.0 * pt.anchor[1] - pos[1],
                        ]);
                    }
                }
                BezierHandleKind::Out => {
                    pt.handle_out = Some(pos);
                    if !break_tangent {
                        pt.handle_in = Some([
                            2.0 * pt.anchor[0] - pos[0],
                            2.0 * pt.anchor[1] - pos[1],
                        ]);
                    }
                }
            }
            self.state.design_studio.canvas_revision =
                self.state.design_studio.canvas_revision.wrapping_add(1);
        }
        Task::none()
    }

    /// `Ctrl/Cmd + Enter`: Convert active pen draft, working path, or selected vector Path layer
    /// into an exact anti-aliased `SelectionMask` for precision cutouts or localized adjustments.
    pub(super) fn design_pen_path_to_selection(&mut self) -> Task<Message> {
        let source: Option<(Vec<BezierPoint>, bool)> = if self.state.design_studio.pen_draft.len() >= 2 {
            let pts = std::mem::take(&mut self.state.design_studio.pen_draft);
            self.state.design_studio.work_path = Some((pts.clone(), true));
            Some((pts, true))
        } else if let Some((pts, closed)) = self.state.design_studio.work_path.clone()
            && pts.len() >= 2
        {
            Some((pts, closed))
        } else if let Some(sel) = self.state.design_studio.selected_node()
            && let NodeKind::Path { points, closed, .. } = &sel.kind
            && points.len() >= 2
        {
            Some((points.clone(), *closed))
        } else {
            None
        };

        let Some((pts, _closed)) = source else {
            self.state.design_studio.notice =
                Some("请先用钢笔绘制至少 2 个锚点，或选中一条矢量路径再按 Ctrl/Cmd+Enter".into());
            return Task::none();
        };

        let w = self.state.design_studio.doc.artboard.width.max(1.0).round() as u32;
        let h = self.state.design_studio.doc.artboard.height.max(1.0).round() as u32;
        let sel = SelectionMask::from_bezier_path(w, h, &pts, true);
        let count = sel.selected_pixel_count();
        if count == 0 {
            self.state.design_studio.notice = Some("当前路径围合面积为空，无法生成选区".into());
            return Task::none();
        }
        self.state.design_studio.active_selection = Some(sel);
        self.state.design_studio.rebuild_selection_overlay();
        self.state.design_studio.canvas_revision =
            self.state.design_studio.canvas_revision.wrapping_add(1);
        self.state.design_studio.notice = Some(format!(
            "已将钢笔路径转为精准选区（{count} px）· 按 Ctrl/Cmd+J 抠出到新图层，或转为蒙版/填充"
        ));
        Task::none()
    }

    /// `Ctrl/Cmd + J`: Classic Photoshop cutout — copies pixels inside `active_selection` into a
    /// brand-new transparent `NodeKind::Raster` layer (falls back to duplicating selected layer when
    /// no selection is active).
    pub(super) fn design_selection_copy_to_new_layer(&mut self) -> Task<Message> {
        let Some(sel) = self.state.design_studio.active_selection.clone() else {
            // Standard Photoshop Ctrl+J fallback when no selection: duplicate selected layer
            return self.update_design(crate::state::DesignMessage::DuplicateSelected);
        };
        if sel.is_empty() {
            return self.update_design(crate::state::DesignMessage::DuplicateSelected);
        }

        // Source pixels: if selected layer is Raster, render just that layer; otherwise composite the full document
        let src_doc = if let Some(node) = self.state.design_studio.selected_node()
            && matches!(node.kind, NodeKind::Raster { .. })
        {
            let mut single = self.state.design_studio.doc.clone();
            single.artboard.background = rust_design::Rgba8::TRANSPARENT;
            single.layers = vec![node.clone()];
            single
        } else {
            self.state.design_studio.doc.clone()
        };

        let Ok(pixmap) = render_document_pixmap(&src_doc, 1.0) else {
            self.state.design_studio.error = Some("无法采样当前画布像素以执行选区抠图".into());
            return Task::none();
        };

        let cutout_bitmap = sel.extract_from_pixmap(&pixmap);
        self.state.design_studio.push_undo();
        let n = self.state.design_studio.doc.layers.len() + 1;
        let node = DesignNode::new(
            format!("选区抠图 {n}"),
            NodeKind::Raster {
                bitmap: cutout_bitmap,
            },
        );
        let id = node.id.clone();
        self.state.design_studio.doc.layers.push(node);
        self.state.design_studio.set_single_selection(Some(id.clone()));
        self.state.design_studio.active_selection = None;
        self.state.design_studio.active_selection_overlay = None;
        self.state.design_studio.dirty = true;
        self.state.design_studio.rebuild_single_raster_texture(&id);
        self.state.design_studio.mark_changed(false);
        self.state.design_studio.notice = Some("已按精准选区抠出内容到新图层".into());
        Task::none()
    }

    pub(super) fn design_pen_fill_work_path(&mut self) -> Task<Message> {
        let Some((pts, _)) = self.state.design_studio.work_path.clone() else {
            return Task::none();
        };
        if pts.len() < 2 {
            return Task::none();
        }
        self.rasterize_bezier_pixels(&pts, true);
        Task::none()
    }

    pub(super) fn design_pen_stroke_work_path(&mut self) -> Task<Message> {
        let Some((pts, closed)) = self.state.design_studio.work_path.clone() else {
            return Task::none();
        };
        if pts.len() < 2 {
            return Task::none();
        }
        let sampled = sample_bezier_polyline(&pts, closed, 24);
        if sampled.len() >= 2 {
            return self.handle_commit_raster_stroke_poster(sampled, false);
        }
        Task::none()
    }

    pub(super) fn design_pen_work_path_to_shape(&mut self) -> Task<Message> {
        let Some((pts, closed)) = self.state.design_studio.work_path.take() else {
            return Task::none();
        };
        if pts.len() >= 2 {
            self.commit_bezier_as_shape_layer(pts, closed);
            self.state.design_studio.notice = Some("已将工作路径转为可编辑矢量形状图层".into());
        }
        Task::none()
    }

    pub(super) fn design_clear_work_path(&mut self) -> Task<Message> {
        if self.state.design_studio.work_path.is_some() {
            self.state.design_studio.push_pen_undo();
            self.state.design_studio.work_path = None;
            self.state.design_studio.canvas_revision =
                self.state.design_studio.canvas_revision.wrapping_add(1);
            self.state.design_studio.notice = Some("已删除当前工作路径（可 Ctrl/Cmd+Z 撤销）".into());
        }
        Task::none()
    }

    /// Context-aware `Ctrl/Cmd+Z` (and `Ctrl+Alt+Z` / `Cmd+Option+Z`):
    /// Undoes the last pen anchor/handle/path edit step-by-step when editing a pen path,
    /// without deleting the entire path; falls back to document-level undo when pen history is empty.
    pub(super) fn design_undo_smart(&mut self) -> Task<Message> {
        self.state.design_studio.reveal_anim = None;
        let prefer_pen = !self.state.design_studio.pen_undo_stack.is_empty()
            && (matches!(
                self.state.design_studio.tool,
                DesignTool::Pen | DesignTool::DirectSelect
            ) || !self.state.design_studio.pen_draft.is_empty()
                || self.state.design_studio.work_path.is_some());
        if prefer_pen && self.state.design_studio.undo_pen() {
            let pts_left = self.state.design_studio.pen_draft.len();
            self.state.design_studio.notice = Some(if pts_left > 0 {
                format!("已撤销钢笔路径一步（当前 {pts_left} 个锚点）")
            } else if self.state.design_studio.work_path.is_some() {
                "已撤销工作路径的上一步编辑".into()
            } else {
                "已撤销钢笔路径一步".into()
            });
            return Task::none();
        }
        self.state.design_studio.undo();
        Task::none()
    }

    /// Context-aware `Ctrl/Cmd+Shift+Z` / `Ctrl+Y`: redoes pen path step first if applicable.
    pub(super) fn design_redo_smart(&mut self) -> Task<Message> {
        self.state.design_studio.reveal_anim = None;
        let prefer_pen = !self.state.design_studio.pen_redo_stack.is_empty()
            && (matches!(
                self.state.design_studio.tool,
                DesignTool::Pen | DesignTool::DirectSelect
            ) || !self.state.design_studio.pen_draft.is_empty()
                || self.state.design_studio.work_path.is_some());
        if prefer_pen && self.state.design_studio.redo_pen() {
            self.state.design_studio.notice = Some("已重做钢笔路径一步".into());
            return Task::none();
        }
        self.state.design_studio.redo();
        Task::none()
    }

    /// Context-aware `Delete` / `Backspace`:
    /// - Pen tool (or DirectSelect without a layer-level selected anchor) with active work path -> deletes work path.
    /// - Pen tool with active draft -> clears draft path (Esc also cancels draft).
    /// - DirectSelect with selected anchor on a Path layer -> deletes that single anchor.
    /// - Otherwise -> deletes selected layer(s).
    pub(super) fn design_delete_smart(&mut self) -> Task<Message> {
        let tool = self.state.design_studio.tool;
        if tool == DesignTool::DirectSelect
            && let Some((id, idx)) = self.state.design_studio.selected_anchor.clone()
        {
            let can_del_anchor = self
                .state
                .design_studio
                .doc
                .find_node(&id)
                .is_some_and(|n| {
                    !n.locked
                        && matches!(&n.kind, NodeKind::Path { points, .. } if points.len() > 2 && idx < points.len())
                });
            if can_del_anchor {
                return self.design_delete_bezier_point(id, idx);
            }
        }
        if matches!(tool, DesignTool::Pen | DesignTool::DirectSelect) {
            if self.state.design_studio.work_path.is_some() {
                return self.design_clear_work_path();
            }
            if !self.state.design_studio.pen_draft.is_empty() {
                return self.design_pen_cancel();
            }
        }
        self.design_delete_selected_multi()
    }

    fn commit_bezier_as_shape_layer(&mut self, points: Vec<BezierPoint>, closed: bool) {
        self.state.design_studio.push_undo();
        let n = self.state.design_studio.doc.layers.len() + 1;
        let fill = if closed {
            Paint::solid(self.state.design_studio.active_fill)
        } else {
            Paint::None
        };
        let node = DesignNode::new(
            format!("钢笔形状 {n}"),
            NodeKind::Path {
                points,
                closed,
                fill,
                stroke: Some(StrokeStyle::new(
                    if closed {
                        self.state.design_studio.active_stroke
                    } else {
                        self.state.design_studio.active_fill
                    },
                    self.state.design_studio.active_stroke_width.max(2.0),
                )),
            },
        );
        let id = node.id.clone();
        self.state.design_studio.doc.layers.push(node);
        self.state.design_studio.set_single_selection(Some(id));
        self.state.design_studio.mark_changed(false);
    }

    fn rasterize_bezier_pixels(&mut self, points: &[BezierPoint], closed: bool) {
        if !closed {
            let sampled = sample_bezier_polyline(points, false, 24);
            if sampled.len() >= 2 {
                let _ = self.handle_commit_raster_stroke_poster(sampled, false);
                self.state.design_studio.notice = Some("已将开放钢笔路径像素描边到当前位图图层".into());
            }
            return;
        }
        let w = self.state.design_studio.doc.artboard.width.max(1.0).round() as u32;
        let h = self.state.design_studio.doc.artboard.height.max(1.0).round() as u32;
        let mask = SelectionMask::from_bezier_path(w, h, points, true);
        if mask.is_empty() {
            return;
        }
        self.state.design_studio.push_undo();
        let layer_id = self.state.design_studio.ensure_active_raster_layer();
        let color = self.state.design_studio.active_fill;
        if let Some(node) = self.state.design_studio.doc.find_node_mut(&layer_id)
            && let NodeKind::Raster { bitmap } = &mut node.kind
        {
            mask.fill_on_bitmap(bitmap, color, 1.0);
        }
        self.state.design_studio.dirty = true;
        self.state.design_studio.rebuild_single_raster_texture(&layer_id);
        self.state.design_studio.mark_changed(false);
        self.state.design_studio.notice = Some("已将钢笔路径栅格化填充至当前位图图层".into());
    }
}

pub(crate) fn sample_bezier_polyline(
    points: &[BezierPoint],
    closed: bool,
    steps_per_curve: usize,
) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return points.iter().map(|p| p.anchor).collect();
    }
    let mut out = vec![points[0].anchor];
    let seg_count = if closed { points.len() } else { points.len() - 1 };
    let n = steps_per_curve.max(4);
    for i in 0..seg_count {
        let p0 = &points[i];
        let p1 = &points[(i + 1) % points.len()];
        if p0.handle_out.is_none() && p1.handle_in.is_none() {
            out.push(p1.anchor);
            continue;
        }
        let a = p0.anchor;
        let c1 = p0.handle_out.unwrap_or(a);
        let b = p1.anchor;
        let c2 = p1.handle_in.unwrap_or(b);
        for s in 1..=n {
            let t = s as f32 / n as f32;
            let u = 1.0 - t;
            let x = u * u * u * a[0]
                + 3.0 * u * u * t * c1[0]
                + 3.0 * u * t * t * c2[0]
                + t * t * t * b[0];
            let y = u * u * u * a[1]
                + 3.0 * u * u * t * c1[1]
                + 3.0 * u * t * t * c2[1]
                + t * t * t * b[1];
            out.push([x, y]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_design::Rgba8;

    #[test]
    fn bezier_path_selection_and_cutout_pipeline() {
        let pts = vec![
            BezierPoint {
                anchor: [20.0, 20.0],
                handle_in: None,
                handle_out: Some([50.0, 10.0]),
            },
            BezierPoint {
                anchor: [80.0, 20.0],
                handle_in: Some([60.0, 10.0]),
                handle_out: None,
            },
            BezierPoint::corner(80.0, 80.0),
            BezierPoint::corner(20.0, 80.0),
        ];
        let sel = SelectionMask::from_bezier_path(120, 120, &pts, true);
        let count = sel.selected_pixel_count();
        assert!(count > 3000 && count < 4500, "unexpected bezier mask pixel count: {count}");

        // Fill a solid red canvas and verify anti-aliased cutout extraction
        let mut src_doc =
            rust_design::DesignDocument::from_template(rust_design::DesignTemplate::BlankSvg512);
        src_doc.artboard.width = 120.0;
        src_doc.artboard.height = 120.0;
        src_doc.artboard.background = Rgba8::rgb(220, 40, 40);
        src_doc.layers.clear();
        let pix = render_document_pixmap(&src_doc, 1.0).expect("render pixmap");
        let extracted = sel.extract_from_pixmap(&pix);
        // Center pixel (50, 50) must be opaque; exterior pixel (5, 5) must be transparent
        assert_eq!(extracted.alpha_at(50.0, 50.0), 255);
        assert_eq!(extracted.alpha_at(5.0, 5.0), 0);
    }

    #[test]
    fn sample_bezier_polyline_densifies_curves_and_keeps_lines_compact() {
        let line = vec![BezierPoint::corner(0.0, 0.0), BezierPoint::corner(100.0, 0.0)];
        assert_eq!(sample_bezier_polyline(&line, false, 16).len(), 2);

        let curve = vec![
            BezierPoint {
                anchor: [0.0, 0.0],
                handle_in: None,
                handle_out: Some([30.0, 50.0]),
            },
            BezierPoint {
                anchor: [100.0, 0.0],
                handle_in: Some([70.0, 50.0]),
                handle_out: None,
            },
        ];
        let sampled = sample_bezier_polyline(&curve, false, 16);
        assert_eq!(sampled.len(), 17);
        assert!(sampled[8][1] > 20.0, "curve midpoint should arc upward");
    }

    #[test]
    fn pen_undo_redo_steps_granularity_and_delete_esc_semantics() {
        let mut app = crate::QuickAgentApp::boot_headless(iced::Size::new(1240.0, 760.0), 1.0);
        app.state.design_studio.tool = DesignTool::Pen;
        app.state.design_studio.pen_mode = PenMode::Path;

        // 1. Add 3 anchors -> Ctrl+Z removes only the 3rd anchor, NOT the whole path!
        let _ = app.design_pen_add_point([10.0, 10.0], None, None);
        let _ = app.design_pen_add_point([60.0, 10.0], None, Some([80.0, 20.0]));
        let _ = app.design_pen_add_point([60.0, 60.0], None, None);
        assert_eq!(app.state.design_studio.pen_draft.len(), 3);

        let _ = app.design_undo_smart();
        assert_eq!(app.state.design_studio.pen_draft.len(), 2, "Ctrl+Z must undo only the last anchor");
        let _ = app.design_redo_smart();
        assert_eq!(app.state.design_studio.pen_draft.len(), 3, "Ctrl+Shift+Z must redo the anchor");

        // 2. Drag handle with 1st frame commit_undo=true + 2nd frame commit_undo=false -> Ctrl+Z reverts the whole handle drag in 1 step
        let orig_ho = app.state.design_studio.pen_draft[1].handle_out;
        let _ = app.design_pen_update_draft_point(false, 1, BezierHandleKind::Out, [95.0, 35.0], false, true);
        let _ = app.design_pen_update_draft_point(false, 1, BezierHandleKind::Out, [110.0, 45.0], false, false);
        assert_eq!(app.state.design_studio.pen_draft[1].handle_out, Some([110.0, 45.0]));
        let _ = app.design_undo_smart();
        assert_eq!(app.state.design_studio.pen_draft[1].handle_out, orig_ho, "Ctrl+Z must undo handle adjustment without deleting path");

        // 3. Finish working path, then DirectSelect moves an anchor -> Ctrl+Z undoes only the anchor edit (keeps finished path!)
        let _ = app.design_pen_finish(true);
        assert!(app.state.design_studio.work_path.is_some());
        app.state.design_studio.tool = DesignTool::DirectSelect;
        let orig_anchor = app.state.design_studio.work_path.as_ref().unwrap().0[0].anchor;
        let _ = app.design_pen_update_draft_point(true, 0, BezierHandleKind::Anchor, [25.0, 30.0], false, true);
        assert_eq!(app.state.design_studio.work_path.as_ref().unwrap().0[0].anchor, [25.0, 30.0]);
        let _ = app.design_undo_smart();
        assert!(app.state.design_studio.work_path.is_some(), "Ctrl+Z on finished path must not delete whole path");
        assert_eq!(app.state.design_studio.work_path.as_ref().unwrap().0[0].anchor, orig_anchor);

        // 4. Delete/Backspace deletes the working path (and Ctrl+Z can still recover it)
        let _ = app.design_delete_smart();
        assert!(app.state.design_studio.work_path.is_none(), "Delete/Backspace must remove active work path");
        let _ = app.design_undo_smart();
        assert!(app.state.design_studio.work_path.is_some(), "Ctrl+Z can recover accidentally deleted work path");
    }
}

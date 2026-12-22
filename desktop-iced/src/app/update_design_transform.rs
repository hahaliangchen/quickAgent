//! Modular multi-selection, group scaling, layer cropping, clipping mask, flip,
//! distribution, clipboard, and Z-order handlers for Design Studio.

use crate::QuickAgentApp;
use crate::state::{DesignAlign, DesignTool, Message};
use iced::Task;
use rust_design::DesignNode;

impl QuickAgentApp {
    pub(super) fn design_toggle_select(&mut self, id: String) -> Task<Message> {
        self.state.design_studio.toggle_selection(id);
        Task::none()
    }

    pub(super) fn design_set_multi_selection(&mut self, ids: Vec<String>) -> Task<Message> {
        self.state.design_studio.set_multi_selection(ids);
        Task::none()
    }

    pub(super) fn design_select_all(&mut self) -> Task<Message> {
        let ids: Vec<String> = self
            .state
            .design_studio
            .doc
            .layers
            .iter()
            .filter(|n| n.visible && !n.locked)
            .map(|n| n.id.clone())
            .collect();
        let count = ids.len();
        self.state.design_studio.set_multi_selection(ids);
        if count > 0 {
            self.state.design_studio.notice = Some(format!("已全选 {count} 个图层"));
        }
        Task::none()
    }

    pub(super) fn design_move_selected(
        &mut self,
        dx: f32,
        dy: f32,
        commit_undo: bool,
    ) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.is_empty() {
            return Task::none();
        }
        if commit_undo {
            self.state.design_studio.push_undo();
        }
        for id in &ids {
            if let Some(node) = self.state.design_studio.doc.find_node_mut(id)
                && !node.locked
            {
                let shift_cached = node.is_raster() || node.is_image();
                node.translate(dx, dy);
                if shift_cached
                    && let Some(tex) = self.state.design_studio.raster_textures.get_mut(id)
                {
                    tex.x += dx;
                    tex.y += dy;
                }
            }
        }
        self.state.design_studio.mark_changed(false);
        Task::none()
    }

    pub(super) fn design_alt_clone_and_move(&mut self, dx: f32, dy: f32) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.is_empty() {
            return Task::none();
        }
        let clones: Vec<DesignNode> = self
            .state
            .design_studio
            .doc
            .layers
            .iter()
            .filter(|n| ids.contains(&n.id) && !n.locked)
            .cloned()
            .collect();
        if clones.is_empty() {
            return Task::none();
        }
        self.state.design_studio.push_undo();
        let mut new_ids = Vec::with_capacity(clones.len());
        let mut needs_raster = false;
        for mut c in clones {
            c.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
            c.name = format!("{} 副本", c.name);
            c.translate(dx, dy);
            if c.is_raster() || c.is_image() {
                needs_raster = true;
            }
            new_ids.push(c.id.clone());
            self.state.design_studio.doc.layers.push(c);
        }
        self.state.design_studio.set_multi_selection(new_ids);
        self.state.design_studio.mark_changed(needs_raster);
        Task::none()
    }

    pub(super) fn design_resize_selected_group(
        &mut self,
        orig_union: [f32; 4],
        new_union: [f32; 4],
        snapshots: Vec<(String, [f32; 4])>,
        commit_undo: bool,
    ) -> Task<Message> {
        if snapshots.is_empty() {
            return Task::none();
        }
        if commit_undo {
            self.state.design_studio.push_undo();
        }
        self.state
            .design_studio
            .doc
            .scale_group_from_snapshot(orig_union, new_union, &snapshots);
        self.state.design_studio.mark_changed(false);
        Task::none()
    }

    pub(super) fn design_copy_selected(&mut self) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        let copied: Vec<DesignNode> = self
            .state
            .design_studio
            .doc
            .layers
            .iter()
            .filter(|n| ids.contains(&n.id))
            .cloned()
            .collect();
        let count = copied.len();
        if count > 0 {
            self.state.design_studio.clipboard = copied;
            self.state.design_studio.notice = Some(format!("已复制 {count} 个图层（Ctrl+V 粘贴）"));
        }
        Task::none()
    }

    pub(super) fn design_paste_clipboard(&mut self) -> Task<Message> {
        if self.state.design_studio.clipboard.is_empty() {
            return Task::none();
        }
        self.state.design_studio.push_undo();
        let items = self.state.design_studio.clipboard.clone();
        let mut new_ids = Vec::with_capacity(items.len());
        let mut needs_raster = false;
        for mut item in items {
            item.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
            item.name = format!("{} 副本", item.name);
            item.translate(20.0, 20.0);
            if item.is_raster() || item.is_image() {
                needs_raster = true;
            }
            new_ids.push(item.id.clone());
            self.state.design_studio.doc.layers.push(item);
        }
        let count = new_ids.len();
        self.state.design_studio.set_multi_selection(new_ids);
        self.state.design_studio.mark_changed(needs_raster);
        self.state.design_studio.notice = Some(format!("已粘贴 {count} 个图层"));
        Task::none()
    }

    pub(super) fn design_duplicate_selected_multi(&mut self) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.is_empty() {
            return Task::none();
        }
        let clones: Vec<DesignNode> = self
            .state
            .design_studio
            .doc
            .layers
            .iter()
            .filter(|n| ids.contains(&n.id))
            .cloned()
            .collect();
        self.state.design_studio.push_undo();
        let mut new_ids = Vec::with_capacity(clones.len());
        let mut needs_raster = false;
        for mut c in clones {
            c.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
            c.name = format!("{} 副本", c.name);
            c.translate(18.0, 18.0);
            if c.is_raster() || c.is_image() {
                needs_raster = true;
            }
            new_ids.push(c.id.clone());
            self.state.design_studio.doc.layers.push(c);
        }
        self.state.design_studio.set_multi_selection(new_ids);
        self.state.design_studio.mark_changed(needs_raster);
        Task::none()
    }

    pub(super) fn design_delete_selected_multi(&mut self) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.is_empty() {
            return Task::none();
        }
        self.state.design_studio.push_undo();
        self.state
            .design_studio
            .doc
            .layers
            .retain(|n| !ids.contains(&n.id));
        self.state.design_studio.selected_ids.clear();
        self.state.design_studio.selected_id = None;
        self.state.design_studio.ensure_valid_selection();
        self.state.design_studio.mark_changed(true);
        Task::none()
    }

    pub(super) fn design_reorder_selected(&mut self, mode: &str) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.is_empty() {
            return Task::none();
        }
        let layers = &mut self.state.design_studio.doc.layers;
        let len = layers.len();
        if len <= 1 {
            return Task::none();
        }
        self.state.design_studio.push_undo();
        let layers = &mut self.state.design_studio.doc.layers;
        match mode {
            "front" => {
                let mut kept = Vec::with_capacity(len);
                let mut moved = Vec::new();
                for n in layers.drain(..) {
                    if ids.contains(&n.id) {
                        moved.push(n);
                    } else {
                        kept.push(n);
                    }
                }
                kept.extend(moved);
                *layers = kept;
            }
            "back" => {
                let mut kept = Vec::with_capacity(len);
                let mut moved = Vec::new();
                for n in layers.drain(..) {
                    if ids.contains(&n.id) {
                        moved.push(n);
                    } else {
                        kept.push(n);
                    }
                }
                moved.extend(kept);
                *layers = moved;
            }
            "forward" => {
                for i in (0..len.saturating_sub(1)).rev() {
                    if ids.contains(&layers[i].id) && !ids.contains(&layers[i + 1].id) {
                        layers.swap(i, i + 1);
                    }
                }
            }
            "backward" => {
                for i in 1..len {
                    if ids.contains(&layers[i].id) && !ids.contains(&layers[i - 1].id) {
                        layers.swap(i, i - 1);
                    }
                }
            }
            _ => {}
        }
        self.state.design_studio.mark_changed(false);
        Task::none()
    }

    pub(super) fn design_align_selected_multi(&mut self, align: DesignAlign) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.len() <= 1 {
            self.state.design_studio.align_selected_to_artboard(align);
            return Task::none();
        }
        let Some([ux, uy, uw, uh]) = self.state.design_studio.doc.union_bounds(&ids) else {
            return Task::none();
        };
        self.state.design_studio.push_undo();
        for id in &ids {
            if let Some(node) = self.state.design_studio.doc.find_node_mut(id)
                && !node.locked
            {
                let [x, y, w, h] = node.bounds();
                let (dx, dy) = match align {
                    DesignAlign::Left => (ux - x, 0.0),
                    DesignAlign::CenterH => (ux + (uw - w) * 0.5 - x, 0.0),
                    DesignAlign::Right => (ux + uw - w - x, 0.0),
                    DesignAlign::Top => (0.0, uy - y),
                    DesignAlign::CenterV => (0.0, uy + (uh - h) * 0.5 - y),
                    DesignAlign::Bottom => (0.0, uy + uh - h - y),
                };
                node.translate(dx, dy);
            }
        }
        self.state.design_studio.mark_changed(false);
        Task::none()
    }

    pub(super) fn design_flip_selected(&mut self, horizontal: bool) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        let Some([ux, uy, uw, uh]) = self.state.design_studio.doc.union_bounds(&ids) else {
            return Task::none();
        };
        let pivot_x = ux + uw * 0.5;
        let pivot_y = uy + uh * 0.5;
        self.state.design_studio.push_undo();
        let mut rebuild_raster = false;
        for id in &ids {
            if let Some(node) = self.state.design_studio.doc.find_node_mut(id)
                && !node.locked
            {
                if node.is_image() || node.is_raster() {
                    rebuild_raster = true;
                }
                if horizontal {
                    node.flip_horizontal(pivot_x);
                } else {
                    node.flip_vertical(pivot_y);
                }
            }
        }
        self.state.design_studio.mark_changed(rebuild_raster);
        self.state.design_studio.notice = Some(if horizontal {
            "已水平镜像翻转选中图层".to_owned()
        } else {
            "已垂直镜像翻转选中图层".to_owned()
        });
        Task::none()
    }

    pub(super) fn design_distribute_selected(&mut self, horizontal: bool) -> Task<Message> {
        let ids = self.state.design_studio.effective_selected_ids();
        if ids.len() < 3 {
            self.state.design_studio.notice =
                Some("请先多选至少 3 个图层再进行等距分布（Shift+点击或画布框选）".to_owned());
            return Task::none();
        }
        self.state.design_studio.push_undo();
        self.state
            .design_studio
            .doc
            .distribute_layers(&ids, horizontal);
        self.state.design_studio.mark_changed(false);
        self.state.design_studio.notice = Some(if horizontal {
            "已将选中图层水平等距分布".to_owned()
        } else {
            "已将选中图层垂直等距分布".to_owned()
        });
        Task::none()
    }

    pub(super) fn design_toggle_clipping_mask(&mut self, id: String) -> Task<Message> {
        let Some(pos) = self
            .state
            .design_studio
            .doc
            .layers
            .iter()
            .position(|n| n.id == id)
        else {
            return Task::none();
        };
        if pos == 0 {
            self.state.design_studio.notice =
                Some("最底层无法建立剪切蒙版，请将此图层移到某个形状图层上方".to_owned());
            return Task::none();
        }
        self.state.design_studio.push_undo();
        let next = !self.state.design_studio.doc.layers[pos].clip_to_below;
        self.state.design_studio.doc.layers[pos].clip_to_below = next;
        self.state.design_studio.mark_changed(false);
        self.state.design_studio.notice = Some(if next {
            "已创建剪切蒙版：当前图层已按下方基底图层形状裁剪".to_owned()
        } else {
            "已释放剪切蒙版".to_owned()
        });
        Task::none()
    }

    pub(super) fn design_start_layer_crop(&mut self) -> Task<Message> {
        let init_rect = self
            .state
            .design_studio
            .selection_union_bounds()
            .unwrap_or_else(|| {
                let aw = self.state.design_studio.doc.artboard.width;
                let ah = self.state.design_studio.doc.artboard.height;
                [aw * 0.1, ah * 0.1, aw * 0.8, ah * 0.8]
            });
        self.state.design_studio.tool = DesignTool::Crop;
        self.state.design_studio.crop_rect_draft = Some(init_rect);
        self.state.design_studio.notice = Some(
            "裁剪模式：拖动九宫格裁剪框边缘调整范围，按 Enter 或点「确认裁剪」应用，Esc 取消"
                .to_owned(),
        );
        Task::none()
    }

    pub(super) fn design_apply_crop_draft(&mut self) -> Task<Message> {
        let Some([cx, cy, cw, ch]) = self.state.design_studio.crop_rect_draft.take() else {
            return Task::none();
        };
        let ids = self.state.design_studio.effective_selected_ids();
        self.state.design_studio.push_undo();
        if ids.is_empty() {
            let _ = rust_design::crop_document(&mut self.state.design_studio.doc, cx, cy, cw, ch);
            self.state.design_studio.notice =
                Some(format!("已裁剪画板至 {:.0}×{:.0}", cw, ch));
        } else {
            let mut cropped_count = 0usize;
            for id in &ids {
                if let Some(node) = self.state.design_studio.doc.find_node_mut(id)
                    && !node.locked
                    && node.crop_to_rect(cx, cy, cw, ch)
                {
                    cropped_count += 1;
                }
            }
            self.state.design_studio.notice = Some(format!(
                "已裁剪 {cropped_count} 个选中图层至 {:.0}×{:.0}（Ctrl+Z 可撤销）",
                cw, ch
            ));
        }
        self.state.design_studio.tool = DesignTool::Select;
        self.state.design_studio.mark_changed(true);
        Task::none()
    }

    pub(super) fn design_clear_layer_crop(&mut self, id: String) -> Task<Message> {
        if let Some(node) = self.state.design_studio.doc.find_node(&id)
            && node.clip_rect.is_some()
        {
            self.state.design_studio.push_undo();
            if let Some(n) = self.state.design_studio.doc.find_node_mut(&id) {
                n.clip_rect = None;
            }
            self.state.design_studio.mark_changed(false);
            self.state.design_studio.notice = Some("已恢复该图层原始裁剪范围".to_owned());
        }
        Task::none()
    }

    pub(super) fn design_pen_cut_last_handle_out(&mut self) -> Task<Message> {
        let has_handle_out = self
            .state
            .design_studio
            .pen_draft
            .last()
            .is_some_and(|last| last.handle_out.is_some());
        if has_handle_out {
            self.state.design_studio.push_pen_undo();
            if let Some(last) = self.state.design_studio.pen_draft.last_mut() {
                last.handle_out = None;
            }
            self.state.design_studio.canvas_revision =
                self.state.design_studio.canvas_revision.wrapping_add(1);
            self.state.design_studio.notice =
                Some("已切断出杆把点，下一段将从尖角出发".to_owned());
        }
        Task::none()
    }

    pub(super) fn design_insert_bezier_point(
        &mut self,
        id: String,
        seg_index: usize,
        t: f32,
    ) -> Task<Message> {
        let can_edit = self
            .state
            .design_studio
            .doc
            .find_node(&id)
            .is_some_and(|n| !n.locked && matches!(n.kind, rust_design::NodeKind::Path { .. }));
        if !can_edit {
            return Task::none();
        }
        self.state.design_studio.push_undo();
        let mut inserted = None;
        if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
            && let rust_design::NodeKind::Path { points, closed, .. } = &mut node.kind
        {
            inserted = rust_design::insert_point_on_path(points, *closed, seg_index, t);
        }
        if let Some(idx) = inserted {
            self.state.design_studio.selected_anchor = Some((id, idx));
            self.state.design_studio.mark_changed(false);
            self.state.design_studio.notice = Some("已在曲线上精确插入新锚点".to_owned());
        }
        Task::none()
    }

    pub(super) fn design_delete_bezier_point(&mut self, id: String, index: usize) -> Task<Message> {
        let can_del = self
            .state
            .design_studio
            .doc
            .find_node(&id)
            .is_some_and(|n| {
                !n.locked
                    && matches!(&n.kind, rust_design::NodeKind::Path { points, .. } if points.len() > 2 && index < points.len())
            });
        if !can_del {
            self.state.design_studio.notice = Some("路径至少需要保留 2 个锚点".to_owned());
            return Task::none();
        }
        self.state.design_studio.push_undo();
        if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
            && let rust_design::NodeKind::Path { points, .. } = &mut node.kind
            && rust_design::remove_point_from_path(points, index)
        {
            self.state.design_studio.selected_anchor = None;
            self.state.design_studio.mark_changed(false);
            self.state.design_studio.notice = Some("已删除锚点（Ctrl+Z 可撤销）".to_owned());
        }
        Task::none()
    }

    pub(super) fn design_bend_bezier_segment(
        &mut self,
        id: String,
        seg_index: usize,
        t: f32,
        delta: [f32; 2],
        commit_undo: bool,
    ) -> Task<Message> {
        if commit_undo {
            self.state.design_studio.push_undo();
        }
        if let Some(node) = self.state.design_studio.doc.find_node_mut(&id)
            && !node.locked
            && let rust_design::NodeKind::Path { points, closed, .. } = &mut node.kind
        {
            rust_design::bend_path_segment(points, *closed, seg_index, t, delta);
        }
        self.state.design_studio.mark_changed(false);
        Task::none()
    }
}

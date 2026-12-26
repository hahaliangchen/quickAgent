//! Authoring inputs and live post-stack Boolean links. `mesh` is always the published result.
use crate::{
    Edit, Element, Modifier, Scene3D, SceneNode, StackItem, Topology,
    boolean::{BooleanOp, boolean},
    curve::Curve,
    polygon::{Cage, key},
};
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Copy)]
pub struct BooleanLink {
    pub operand: u64,
    pub operation: BooleanOp,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParametricPrimitive {
    Box {
        width: f32,
        height: f32,
        depth: f32,
    },
    Cylinder {
        radius_top: f32,
        radius_bottom: f32,
        height: f32,
        segments: u32,
    },
    Sphere {
        radius: f32,
        segments: u32,
        rings: u32,
    },
    Cone {
        radius: f32,
        height: f32,
        segments: u32,
    },
    Torus {
        major_radius: f32,
        minor_radius: f32,
        major_segments: u32,
        minor_segments: u32,
    },
    Plane {
        width: f32,
        depth: f32,
        uv_repeat: f32,
    },
    Lathe {
        profile: Vec<[f32; 2]>,
        segments: u32,
    },
}

impl ParametricPrimitive {
    /// Sculpted Nordic ceramic amphora vase profile `(radius, y)` in meters (bottom to top).
    pub fn default_lathe_vase() -> Self {
        Self::Lathe {
            profile: vec![
                [0.002, 0.0],
                [0.072, 0.0],
                [0.088, 0.04],
                [0.105, 0.11],
                [0.096, 0.18],
                [0.062, 0.24],
                [0.044, 0.29],
                [0.052, 0.33],
                [0.046, 0.335],
                [0.036, 0.28],
            ],
            segments: 40,
        }
    }
    pub fn from_kind(kind: crate::PrimitiveKind) -> Self {
        match kind {
            crate::PrimitiveKind::Cube => Self::Box {
                width: 0.6,
                height: 0.6,
                depth: 0.6,
            },
            crate::PrimitiveKind::Sphere => Self::Sphere {
                radius: 0.35,
                segments: 32,
                rings: 20,
            },
            crate::PrimitiveKind::Cylinder => Self::Cylinder {
                radius_top: 0.28,
                radius_bottom: 0.28,
                height: 0.7,
                segments: 28,
            },
            crate::PrimitiveKind::Cone => Self::Cone {
                radius: 0.32,
                height: 0.72,
                segments: 28,
            },
            crate::PrimitiveKind::Torus => Self::Torus {
                major_radius: 0.34,
                minor_radius: 0.11,
                major_segments: 32,
                minor_segments: 18,
            },
            crate::PrimitiveKind::Plane => Self::Plane {
                width: 2.4,
                depth: 2.4,
                uv_repeat: 4.0,
            },
        }
    }

    pub fn validate(&self) -> Result<()> {
        let dim = |v: f32, name: &str| -> Result<()> {
            ensure!(v.is_finite() && (0.001..=1000.0).contains(&v), "{name}需在 0.001 到 1000 m 之间");
            Ok(())
        };
        match self {
            Self::Box { width, height, depth } => {
                dim(*width, "宽度")?;
                dim(*height, "高度")?;
                dim(*depth, "深度")?;
            }
            Self::Cylinder { radius_top, radius_bottom, height, segments } => {
                dim(*radius_top, "顶半径")?;
                dim(*radius_bottom, "底半径")?;
                dim(*height, "高度")?;
                ensure!((3..=128).contains(segments), "分段数需在 3 到 128 之间");
            }
            Self::Sphere { radius, segments, rings } => {
                dim(*radius, "半径")?;
                ensure!((6..=128).contains(segments) && (4..=64).contains(rings), "球体分段需在 6–128 × 4–64 之间");
            }
            Self::Cone { radius, height, segments } => {
                dim(*radius, "半径")?;
                dim(*height, "高度")?;
                ensure!((3..=128).contains(segments), "分段数需在 3 到 128 之间");
            }
            Self::Torus { major_radius, minor_radius, major_segments, minor_segments } => {
                dim(*major_radius, "主半径")?;
                dim(*minor_radius, "管半径")?;
                ensure!(*minor_radius < *major_radius * 0.99, "圆环管半径必须小于主半径");
                ensure!(
                    (6..=128).contains(major_segments) && (4..=64).contains(minor_segments),
                    "圆环分段需在 6–128 × 4–64 之间"
                );
            }
            Self::Plane { width, depth, uv_repeat } => {
                dim(*width, "宽度")?;
                dim(*depth, "深度")?;
                ensure!(uv_repeat.is_finite() && (0.01..=1000.0).contains(uv_repeat), "UV 重复次数无效");
            }
            Self::Lathe { profile, segments } => {
                ensure!((2..=128).contains(&profile.len()), "旋压轮廓点需在 2 到 128 个之间");
                ensure!((6..=128).contains(segments), "旋压分段数需在 6 到 128 之间");
                for &[r, y] in profile {
                    ensure!(
                        r.is_finite() && (0.0..=1000.0).contains(&r)
                            && y.is_finite() && (-1000.0..=1000.0).contains(&y),
                        "旋压轮廓坐标无效（半径需为 0..=1000 m）"
                    );
                }
            }
        }
        Ok(())
    }

    pub fn build_mesh(&self) -> Result<crate::MeshData> {
        self.validate()?;
        Ok(match self {
            Self::Box { width, height, depth } => crate::mesh::box_mesh(*width, *height, *depth),
            Self::Cylinder { radius_top, radius_bottom, height, segments } => {
                crate::mesh::cylinder_mesh(*radius_top, *radius_bottom, *height, *segments)
            }
            Self::Sphere { radius, segments, rings } => {
                crate::mesh::sphere_mesh(*radius, *segments, *rings)
            }
            Self::Cone { radius, height, segments } => {
                crate::mesh::cone_mesh(*radius, *height, *segments)
            }
            Self::Torus { major_radius, minor_radius, major_segments, minor_segments } => {
                crate::mesh::torus_mesh(*major_radius, *minor_radius, *major_segments, *minor_segments)
            }
            Self::Plane { width, depth, uv_repeat } => {
                crate::mesh::plane_mesh(*width, *depth, *uv_repeat)
            }
            Self::Lathe { profile, segments } => {
                let pts: Vec<(f32, f32)> = profile.iter().map(|&[r, y]| (r, y)).collect();
                crate::mesh::lathe_mesh(&pts, *segments)
            }
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub cage: Option<Cage>,
    pub curve: Option<Curve>,
    pub primitive: Option<ParametricPrimitive>,
    pub bevel_edges: Vec<[usize; 2]>,
    pub boolean: Option<BooleanLink>,
}
impl Model {
    pub fn empty(&self) -> bool {
        self.cage.is_none()
            && self.curve.is_none()
            && self.primitive.is_none()
            && self.bevel_edges.is_empty()
            && self.boolean.is_none()
    }
}
impl SceneNode {
    pub fn needs_v3(&self) -> bool {
        !self.model.empty()
            || self.modifiers.iter().any(|v| {
                matches!(
                    v.modifier,
                    Modifier::EdgeBevel { .. }
                        | Modifier::CatmullClark { .. }
                        | Modifier::RadialArray { .. }
                        | Modifier::Bend { .. }
                        | Modifier::Taper { .. }
                )
            })
    }
    pub fn rebuild_model(&mut self) -> Result<()> {
        ensure!(!self.is_group, "组合不能有建模数据");
        let sources = [
            self.model.cage.is_some(),
            self.model.curve.is_some(),
            self.model.primitive.is_some(),
        ]
        .into_iter()
        .filter(|&x| x)
        .count();
        ensure!(sources <= 1, "基元、曲线与多边形不能同时作为输入");
        if let Some(c) = &self.model.cage {
            self.mesh = c.mesh(false)?;
        }
        if let Some(path) = &self.model.curve {
            self.mesh = crate::eval_guard::cached_sweep(path)?.mesh(true)?;
        }
        if let Some(prim) = &self.model.primitive {
            self.mesh = prim.build_mesh()?;
        }
        if !self.model.bevel_edges.is_empty() {
            let edges = self
                .model
                .cage
                .as_ref()
                .context("选边倒角缺少多边形")?
                .edges();
            ensure!(
                self.model.bevel_edges.len() <= edges.len()
                    && self
                        .model
                        .bevel_edges
                        .iter()
                        .all(|e| edges.binary_search(e).is_ok()),
                "倒角边已失效"
            );
        }
        self.source_mesh = None;
        self.set_modifiers(self.modifiers.clone())
    }
    fn base_cage(&self) -> Result<Cage> {
        ensure!(!self.is_group, "请选择网格");
        if let Some(curve) = &self.model.curve {
            return curve.sweep();
        }
        if let Some(c) = &self.model.cage {
            return Ok(c.clone());
        }
        Cage::from_mesh(self.base_mesh(), true)
    }
    fn replace_cage(&mut self, c: Cage) -> Result<()> {
        self.model.cage = Some(c);
        self.model.curve = None;
        self.model.primitive = None;
        self.rebuild_model()
    }
}
/// Retain just one published Boolean result per linked node. Reuse only after
/// checking the actual geometry, link and relative transform, not a scene revision.
pub(crate) struct CutCache {
    id: u64,
    link: BooleanLink,
    relative: glam::Mat4,
    cutter: crate::MeshData,
    input: Arc<crate::MeshData>,
    result: crate::MeshData,
}
fn same_mesh(a: &crate::MeshData, b: &crate::MeshData) -> bool {
    a.indices == b.indices && a.vertices == b.vertices
}
impl Scene3D {
    pub(crate) fn detach_links(&mut self) -> Vec<CutCache> {
        let ids: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let mut budget = 16 * 1024 * 1024usize;
        let mut cache = vec![];
        for n in &self.nodes {
            let (Some(input), Some(link)) = (&n.uncut, n.model.boolean) else {
                continue;
            };
            let Some(&idx) = ids.get(&link.operand) else {
                continue;
            };
            let b = &self.nodes[idx];
            let bytes = (n.mesh.vertices.len() + b.mesh.vertices.len()) * 32
                + (n.mesh.indices.len() + b.mesh.indices.len()) * 4;
            if bytes > budget {
                continue;
            }
            budget -= bytes;
            cache.push(CutCache {
                id: n.id,
                link,
                relative: n.transform.matrix().inverse() * b.transform.matrix(),
                cutter: b.mesh.clone(),
                input: input.clone(),
                result: n.mesh.clone(),
            });
        }
        self.restore_inputs();
        cache
    }
    pub fn restore_inputs(&mut self) {
        for n in &mut self.nodes {
            if let Some(source) = n.uncut.take() {
                n.mesh = Arc::unwrap_or_clone(source);
            }
        }
    }
    /// Recompute linked nodes in dependency order. Never allow cycles or dangling cutters.
    pub fn resolve_booleans(&mut self) -> Result<()> {
        self.resolve_cached(vec![])
    }
    pub(crate) fn resolve_cached(&mut self, mut cache: Vec<CutCache>) -> Result<()> {
        self.restore_inputs();
        let mut pending: BTreeSet<_> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.model.boolean.map(|_| i))
            .collect();
        if pending.is_empty() {
            return Ok(());
        }
        ensure!(pending.len() <= 32, "实时布尔最多 32 个");
        let ids: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        while !pending.is_empty() {
            let mut next = None;
            for &i in &pending {
                let link = self.nodes[i].model.boolean.unwrap();
                let j = *ids
                    .get(&link.operand)
                    .context("请先解除布尔关联，再删除操作数")?;
                if !pending.contains(&j) {
                    next = Some((i, j, link.operation));
                    break;
                }
            }
            let (i, j, op) = next.context("布尔引用发生循环")?;
            pending.remove(&i);
            let (a, b) = (&self.nodes[i], &self.nodes[j]);
            ensure!(!a.is_group && !b.is_group, "布尔只能用于网格");
            let relative = a.transform.matrix().inverse() * b.transform.matrix();
            ensure!(relative.is_finite(), "布尔变换无效");
            if let Some(k) = cache.iter().position(|entry| {
                entry.id == a.id
                    && Some(entry.link) == a.model.boolean
                    && entry.relative == relative
                    && same_mesh(&entry.input, &a.mesh)
                    && same_mesh(&entry.cutter, &b.mesh)
            }) {
                let entry = cache.swap_remove(k);
                let a = &mut self.nodes[i];
                a.uncut = Some(entry.input);
                a.mesh = entry.result;
                continue;
            }
            let mut cutter = b.mesh.clone();
            for v in &mut cutter.vertices {
                v.pos = relative.transform_point3(v.pos.into()).into();
            }
            cutter.recompute_aabb();
            let result = boolean(&a.mesh, &cutter, op)
                .with_context(|| format!("布尔：{} / {}", a.name, b.name))?;
            let a = &mut self.nodes[i];
            a.uncut = Some(Arc::new(std::mem::replace(&mut a.mesh, result)));
        }
        Ok(())
    }
    /// Canonical geometry evaluation pipeline shared by single-frame export, offline rendering,
    /// and sequence rendering:
    /// 1) restore uncut inputs & upgrade modifier `render_levels`,
    /// 2) run fallible skeletal skinning (`try_evaluate_mesh`, preserving `tangents`/`uv1` and
    ///    explicitly failing on vertex-count mismatch, then clearing baked `skeleton`),
    /// 3) resolve booleans on final posed/skinned geometry.
    pub fn export_geometry(&self) -> Result<Self> {
        let mut result = self.clone();
        result.restore_inputs();
        for n in &mut result.nodes {
            let mut stack = n.modifiers.clone();
            let mut changed = false;
            for s in &mut stack {
                if s.enabled
                    && let Modifier::CatmullClark {
                        levels,
                        render_levels: Some(final_level),
                        ..
                    } = &mut s.modifier
                {
                    changed |= *levels != *final_level;
                    *levels = *final_level;
                }
            }
            if changed {
                n.set_modifiers(stack)?;
            }
            if let Some(skel) = n.skeleton.take() {
                n.mesh = skel
                    .try_evaluate_mesh(&n.mesh)
                    .with_context(|| format!("节点「{}」导出蒙皮失败", n.name))?;
            }
        }
        result.resolve_booleans()?;
        Ok(result)
    }

    /// Unified single-frame and sequence export evaluation at `frame`:
    /// applies timeline pose (node transforms, camera, lighting) + optional `physics` snapshot
    /// BEFORE running [`Self::export_geometry`] (modifiers -> fallible skinning -> booleans),
    /// ensuring single-frame export and sequence export produce identical geometry & error behavior.
    pub fn evaluate_frame_for_export(
        &self,
        frame: u32,
        physics: Option<&crate::PhysicsSnapshot>,
    ) -> Result<Self> {
        let mut posed = self.clone();
        posed.timeline.current_frame = frame.clamp(1, 10_000);
        if self.timeline.has_keyframes() {
            let pose = self.timeline.evaluate_pose_at(self, frame as f32);
            for node in &mut posed.nodes {
                if let Some(&t) = pose.node_transforms.get(&node.id) {
                    node.transform = t;
                }
            }
            if pose.camera.is_some() {
                posed.camera = pose.apply_camera(&posed.camera);
            }
            if let Some(lk) = pose.lighting {
                if let Some(sun) = posed.lights.first_mut() {
                    sun.intensity = lk.sun_intensity;
                    sun.position_or_dir = lk.sun_dir;
                }
                posed.ambient_intensity = lk.ambient_intensity;
                posed.exposure_ev = lk.exposure_ev;
                posed.sky_top = lk.sky_top;
                posed.sky_horizon = lk.sky_horizon;
                if lk.rect_light_radiance > 0.05 {
                    let mut rect = posed.rect_light.unwrap_or_else(|| crate::RectLight {
                        position: [-1.15, 2.05, 1.35],
                        target: [0.0, 0.72, 0.0],
                        size: [1.35, 0.95],
                        color: [1.0, 0.98, 0.95],
                        radiance: lk.rect_light_radiance,
                        shadows: true,
                    });
                    rect.radiance = lk.rect_light_radiance;
                    posed.rect_light = Some(rect);
                } else {
                    posed.rect_light = None;
                }
            }
        }
        if let Some(snap) = physics {
            posed = posed.with_physics_snapshot(snap);
        }
        posed.export_geometry()
    }
    fn active_mesh(&mut self) -> Result<&mut SceneNode> {
        self.selected_node_mut()
            .filter(|n| !n.is_group)
            .context("请先选中网格")
    }
    pub(crate) fn model_edit(&mut self, edit: Edit) -> Result<()> {
        match edit {
            Edit::AddCurve { curve } => {
                let mesh = curve.sweep()?.mesh(true)?;
                let id = self.add_node(
                    "贝塞尔放样",
                    "曲线",
                    Default::default(),
                    Default::default(),
                    mesh,
                );
                self.select_one(Some(id));
                self.active_mesh()?.model.curve = Some(curve);
            }
            Edit::UpdateCurve { curve } => {
                let node = self.active_mesh()?;
                ensure!(node.model.curve.is_some(), "当前对象不是参数曲线");
                node.model.curve = Some(curve);
                node.rebuild_model()?;
            }
            Edit::UpdatePrimitive { primitive } => {
                let node = self.active_mesh()?;
                ensure!(node.model.primitive.is_some(), "当前对象不是参数化基础几何体");
                primitive.validate()?;
                node.model.primitive = Some(primitive);
                node.rebuild_model()?;
            }
            Edit::Polygonize {} => {
                let node = self.active_mesh()?;
                let c = node.base_cage()?;
                // Replace the legacy box-only fillet with a true polygon edge modifier.
                for s in &mut node.modifiers {
                    if let Modifier::Bevel { width, segments } = s.modifier {
                        s.modifier = Modifier::EdgeBevel {
                            width,
                            segments,
                            profile: 0.5,
                            clamp: true,
                            angle: Some(30.),
                        };
                    }
                }
                node.replace_cage(c)?;
            }
            Edit::BakeGeometry {} => {
                let n = self.active_mesh()?;
                n.source_mesh = None;
                n.uncut = None;
                n.model = Model::default();
                n.modifiers.clear();
            }
            Edit::SetBoolean { operand, operation } => {
                let target = self.selected_id.context("未选中布尔主体")?;
                ensure!(operand != target, "布尔不能引用自身");
                self.active_mesh()?.model.boolean = Some(BooleanLink { operand, operation });
                self.select_one(Some(target));
            }
            Edit::ClearBoolean {} => {
                self.active_mesh()?
                    .model
                    .boolean
                    .take()
                    .context("没有布尔关联")?;
            }
            _ => bail!("无效的建模操作"),
        }
        self.bump_revision();
        Ok(())
    }
    pub(crate) fn poly_edit(&mut self, edit: Edit) -> Result<()> {
        let m = self.mesh_edit.as_ref().context("请先进入网格模式")?;
        let t = &m.topology;
        let node = self
            .selected_node()
            .filter(|n| n.id == m.object)
            .context("对象已改变")?;
        let mut cage = node.model.cage.clone().context("请先转多边形")?;
        let edges = || -> Result<Vec<[usize; 2]>> {
            ensure!(
                m.mode == Element::Edge && !m.ids.is_empty(),
                "请先选择多边形边"
            );
            Ok(m.ids.iter().map(|&i| t.edges[i]).collect())
        };
        let mut select = None;
        let mut preserve_ids = false;
        match edit {
            Edit::BevelEdges {
                width,
                segments,
                profile,
                clamp,
            } => {
                let selected = edges()?;
                let n = self.active_mesh()?;
                let item = StackItem {
                    enabled: true,
                    modifier: Modifier::EdgeBevel {
                        width,
                        segments,
                        profile,
                        clamp,
                        angle: None,
                    },
                };
                let mut stack = n.modifiers.clone();
                if matches!(
                    stack.first().map(|s| s.modifier),
                    Some(Modifier::EdgeBevel { .. })
                ) {
                    stack[0] = item;
                } else {
                    stack.insert(0, item);
                }
                n.model.bevel_edges = selected;
                n.set_modifiers(stack)?;
                self.mesh_edit = None;
                self.bump_revision();
                return Ok(());
            }
            Edit::SelectStrip {} | Edit::LoopCut { .. } => {
                let e = edges()?;
                ensure!(e.len() == 1, "请选择一条起始边");
                if let Edit::LoopCut { ratio, axis } = edit {
                    ensure!(axis.is_none(), "四边形边带不需要指定轴");
                    let cut_edges = cage.cut_strip(e[0], ratio.unwrap_or(0.5))?;
                    // Traceably propagate split bevel_edges onto their new halves; if a beveled
                    // edge cannot map cleanly, clear & report rather than binding wrong edges.
                    if !node.model.bevel_edges.is_empty() {
                        let valid_edges: BTreeSet<[usize; 2]> = cage.edges().into_iter().collect();
                        let mut next_bevels = BTreeSet::new();
                        let mut ambiguous = false;
                        for &be in &node.model.bevel_edges {
                            if valid_edges.contains(&be) {
                                next_bevels.insert(be);
                            } else {
                                // Find the unique newly inserted midpoint splitting `be`.
                                let a = cage.positions[be[0]];
                                let b = cage.positions[be[1]];
                                let ab = b - a;
                                let len2 = ab.length_squared().max(1e-12);
                                let mids: Vec<usize> = (0..cage.positions.len())
                                    .filter(|&k| {
                                        k != be[0]
                                            && k != be[1]
                                            && valid_edges.contains(&key(be[0], k))
                                            && valid_edges.contains(&key(k, be[1]))
                                            && {
                                                let t = (cage.positions[k] - a).dot(ab) / len2;
                                                (0.0..1.0).contains(&t)
                                                    && cage.positions[k]
                                                        .distance_squared(a + ab * t)
                                                        < 1e-8
                                            }
                                    })
                                    .collect();
                                if mids.len() == 1 {
                                    next_bevels.insert(key(be[0], mids[0]));
                                    next_bevels.insert(key(mids[0], be[1]));
                                } else {
                                    ambiguous = true;
                                }
                            }
                        }
                        if ambiguous {
                            bail!("环切导致选边倒角映射不唯一，请先清除选边倒角或重新选边");
                        }
                        self.active_mesh()?.model.bevel_edges = next_bevels.into_iter().collect();
                    }
                    select = Some(cut_edges);
                } else {
                    let ring = cage.strip(e[0])?;
                    let ids = ring
                        .keys()
                        .map(|k| t.edges.binary_search(k).unwrap())
                        .collect();
                    self.elements_mut()?.ids = ids;
                    return Ok(());
                }
            }
            Edit::SetCrease { enabled } => {
                let mut marked: BTreeSet<_> = cage.creases.iter().copied().collect();
                for e in edges()? {
                    if enabled {
                        marked.insert(e);
                    } else {
                        marked.remove(&e);
                    }
                }
                cage.creases = marked.into_iter().collect();
                preserve_ids = true;
            }
            Edit::MoveElements { .. } | Edit::ScaleElements { .. } => {
                let center = m.center().context("未选择元素")?;
                let (delta, factor) = match edit {
                    Edit::MoveElements { delta } => (
                        node.transform
                            .matrix()
                            .inverse()
                            .transform_vector3(delta.into()),
                        1.,
                    ),
                    Edit::ScaleElements { factor } => (Vec3::ZERO, factor),
                    _ => unreachable!(),
                };
                ensure!(
                    (0.001..=1000.).contains(&factor) && delta.is_finite(),
                    "变换参数无效"
                );
                for i in m.vertices() {
                    cage.positions[i] = center + (cage.positions[i] - center) * factor + delta;
                }
                preserve_ids = true;
            }
            Edit::ExtrudeFaces { distance } => {
                ensure!(
                    m.mode == Element::Face
                        && m.ids.len() == 1
                        && (1e-6..=10000.).contains(&distance.abs()),
                    "请选择一个多边形面并指定非零距离"
                );
                let i = *m.ids.first().unwrap();
                let shift = cage.normal(i) * distance;
                let old = cage.faces[i].clone();
                let start = cage.positions.len();
                for &v in &old {
                    cage.positions.push(cage.positions[v] + shift);
                }
                cage.faces[i] = (start..start + old.len()).collect();
                for (j, (a, b)) in crate::polygon::pairs(&old).enumerate() {
                    cage.faces
                        .push(vec![a, b, start + (j + 1) % old.len(), start + j]);
                    if !cage.uv.is_empty() {
                        cage.uv.push(vec![
                            glam::Vec2::ZERO,
                            glam::Vec2::X,
                            glam::Vec2::ONE,
                            glam::Vec2::Y,
                        ]);
                    }
                }
                preserve_ids = true;
            }
            _ => bail!("该工具需要三角网格，请先退出并烘焙几何"),
        }
        let next = Arc::new(Topology::from_cage(&cage)?);
        self.active_mesh()?.replace_cage(cage)?;
        let m = self.elements_mut()?;
        if let Some(selected) = select {
            m.ids = selected
                .iter()
                .map(|&[a, b]| next.edges.binary_search(&key(a, b)).unwrap())
                .collect();
            m.topology = next;
            m.notice = None;
        } else if preserve_ids {
            m.topology = next;
            m.notice = None;
        } else {
            m.remap_to_topology(next, "多边形编辑");
        }
        self.bump_revision();
        Ok(())
    }
}
#[cfg(test)]
mod tests;

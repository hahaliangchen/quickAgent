//! Object-local, ordered modifiers. `mesh` is the evaluated cache consumed by drawing,
//! picking, measurement and interchange exports. Only Q3D needs the original buffers.
pub(crate) mod surface;
#[cfg(test)]
mod tests;

use crate::{
    Axis, MeshData, SceneNode,
    mesh::{beveled_box_mesh, box_mesh},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MAX_STACK: usize = 16;
const MAX_VERTICES: usize = 500_000;
const MAX_FACES: usize = 500_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Modifier {
    CatmullClark {
        levels: u32,
        #[serde(default)]
        render_levels: Option<u32>,
        #[serde(default)]
        simple: bool,
    },
    EdgeBevel {
        width: f32,
        segments: u32,
        profile: f32,
        clamp: bool,
        #[serde(default)]
        angle: Option<f32>,
    },
    Bevel {
        width: f32,
        segments: u32,
    },
    WeightedNormal {
        weight: f32,
    },
    Subdivision {
        levels: u32,
    },
    Solidify {
        thickness: f32,
    },
    Mirror {
        axis: Axis,
        offset: f32,
    },
    Array {
        axis: Axis,
        count: u32,
        offset: f32,
    },
    RadialArray {
        axis: Axis,
        count: u32,
        #[serde(default)]
        radius: f32,
        #[serde(default = "default_radial_angle")]
        angle_deg: f32,
    },
    Bend {
        axis: Axis,
        angle_deg: f32,
    },
    Taper {
        axis: Axis,
        factor: f32,
    },
}

fn default_radial_angle() -> f32 {
    360.0
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackItem {
    pub enabled: bool,
    pub modifier: Modifier,
}

impl Modifier {
    pub fn label(self) -> &'static str {
        match self {
            Self::CatmullClark { .. } => "Catmull-Clark",
            Self::EdgeBevel { angle, .. } => {
                if angle.is_some() {
                    "锐边倒角"
                } else {
                    "选边倒角"
                }
            }
            Self::Bevel { .. } => "倒角",
            Self::WeightedNormal { .. } => "加权法线",
            Self::Subdivision { .. } => "细分曲面",
            Self::Solidify { .. } => "实体化",
            Self::Mirror { .. } => "镜像",
            Self::Array { .. } => "阵列",
            Self::RadialArray { .. } => "圆周阵列",
            Self::Bend { .. } => "弯曲形变",
            Self::Taper { .. } => "锥化形变",
        }
    }

    pub fn validate(self) -> Result<()> {
        match self {
            Self::CatmullClark {
                levels,
                render_levels,
                ..
            } => ensure!(
                (1..=3).contains(&levels) && (1..=3).contains(&render_levels.unwrap_or(levels)),
                "细分级别需为 1–3"
            ),
            Self::EdgeBevel {
                width,
                segments,
                profile,
                angle,
                ..
            } => ensure!(
                (0.00001..=100.).contains(&width)
                    && (1..=12).contains(&segments)
                    && (0.0..=1.).contains(&profile)
                    && (0.0..=180.).contains(&angle.unwrap_or(0.)),
                "倒角参数无效"
            ),
            Self::Bevel { width, segments } => ensure!(
                (0.00001..=100.).contains(&width) && (2..=12).contains(&segments),
                "倒角宽度或分段无效（2–12）"
            ),
            Self::WeightedNormal { weight } => {
                ensure!((0.0..=100.).contains(&weight), "法线权重需在 0–100 之间")
            }
            Self::Subdivision { levels } => ensure!((1..=3).contains(&levels), "细分级别需为 1–3"),
            Self::Solidify { thickness } => ensure!(
                (0.00001..=100.).contains(&thickness),
                "厚度需在 0.01–100000 mm 之间"
            ),
            Self::Mirror { offset, .. } => ensure!(offset.abs() <= 10000., "镜像平面偏移无效"),
            Self::Array { count, offset, .. } => ensure!(
                (2..=64).contains(&count) && (0.00001..=10000.).contains(&offset.abs()),
                "阵列数量需为 2–64，间距需非零"
            ),
            Self::RadialArray {
                count,
                radius,
                angle_deg,
                ..
            } => ensure!(
                (2..=64).contains(&count)
                    && radius.is_finite()
                    && radius.abs() <= 10000.0
                    && angle_deg.is_finite()
                    && (1.0..=360.0).contains(&angle_deg.abs()),
                "圆周阵列数量需为 2–64，角度 1°–360°"
            ),
            Self::Bend { angle_deg, .. } => ensure!(
                angle_deg.is_finite() && (-360.0..=360.0).contains(&angle_deg),
                "弯曲角度需在 -360° 到 360° 之间"
            ),
            Self::Taper { factor, .. } => ensure!(
                factor.is_finite() && (0.05..=4.0).contains(&factor),
                "锥化比例需在 0.05 到 4.0 之间"
            ),
        }
        Ok(())
    }

    fn evaluate(self, mut mesh: MeshData) -> Result<MeshData> {
        match self {
            Self::CatmullClark { .. } | Self::EdgeBevel { .. } => unreachable!("polygon stage"),
            Self::Bevel { width, segments } => {
                // Never approximate an arbitrary mesh with its bounding box. This first
                // bevel kernel requires the original, UV-mapped box topology.
                let size = mesh.aabb.max - mesh.aabb.min;
                let center = mesh.aabb.center();
                let template = box_mesh(size.x, size.y, size.z);
                ensure!(
                    mesh.indices == template.indices
                        && mesh.vertices.len() == 24
                        && mesh.vertices.iter().zip(&template.vertices).all(|(a, b)| {
                            let d = glam::Vec3::from_array(a.pos)
                                - center
                                - glam::Vec3::from_array(b.pos);
                            d.abs().cmple(size * 1e-5).all() && a.uv == b.uv
                        }),
                    "倒角仅支持原始长方体，请将倒角移到栈首或选择未倒角的立方体"
                );
                ensure!(
                    size.min_element() >= 0.0002 && width <= size.min_element() * 0.49,
                    "倒角宽度不能超过短边的 49%"
                );
                mesh = beveled_box_mesh(size.x, size.y, size.z, width, segments);
                if center != glam::Vec3::ZERO {
                    for v in &mut mesh.vertices {
                        v.pos = (glam::Vec3::from_array(v.pos) + center).to_array();
                    }
                    mesh.recompute_aabb();
                }
            }
            Self::WeightedNormal { weight } => surface::normals(&mut mesh, weight / 100., true),
            Self::Subdivision { levels } => {
                for _ in 0..levels {
                    mesh = surface::subdivide(&mesh)?;
                }
            }
            Self::Solidify { thickness } => mesh = surface::solidify(&mesh, thickness)?,
            Self::Mirror { axis, offset } => copies(&mut mesh, axis, 2, offset, true)?,
            Self::Array {
                axis,
                count,
                offset,
            } => copies(&mut mesh, axis, count, offset, false)?,
            Self::RadialArray {
                axis,
                count,
                radius,
                angle_deg,
            } => radial_copies(&mut mesh, axis, count, radius, angle_deg)?,
            Self::Bend { axis, angle_deg } => bend_mesh(&mut mesh, axis, angle_deg),
            Self::Taper { axis, factor } => taper_mesh(&mut mesh, axis, factor),
        }
        Ok(mesh)
    }
}

fn copies(mesh: &mut MeshData, axis: Axis, count: u32, offset: f32, mirror: bool) -> Result<()> {
    let a = axis as usize;
    let nv = mesh.vertices.len();
    let ni = mesh.indices.len();
    budget(nv * count as usize, ni / 3 * count as usize)?;
    for k in 1..count {
        crate::eval_guard::check_cancelled()?;
        let base = mesh.vertices.len() as u32;
        for i in 0..nv {
            let mut v = mesh.vertices[i];
            if mirror {
                v.pos[a] = 2. * offset - v.pos[a];
                v.normal[a] = -v.normal[a];
            } else {
                v.pos[a] += k as f32 * offset;
            }
            mesh.vertices.push(v);
        }
        for i in (0..ni).step_by(3) {
            let mut tri = [mesh.indices[i], mesh.indices[i + 1], mesh.indices[i + 2]];
            if mirror {
                tri.swap(1, 2);
            }
            mesh.indices.extend(tri.map(|v| v + base));
        }
    }
    mesh.recompute_aabb();
    Ok(())
}

fn radial_copies(
    mesh: &mut MeshData,
    axis: Axis,
    count: u32,
    radius: f32,
    angle_deg: f32,
) -> Result<()> {
    let nv = mesh.vertices.len();
    let ni = mesh.indices.len();
    budget(nv * count as usize, ni / 3 * count as usize)?;
    let axis_vec = glam::Vec3::from_array(axis.vector(1.0));
    let radial_shift = match axis {
        Axis::Y | Axis::Z => glam::Vec3::new(radius, 0.0, 0.0),
        Axis::X => glam::Vec3::new(0.0, radius, 0.0),
    };
    let full_circle = (angle_deg.abs() - 360.0).abs() < 1e-3;
    let step_deg = if full_circle {
        angle_deg / count as f32
    } else {
        angle_deg / (count - 1) as f32
    };
    let src_verts = std::mem::take(&mut mesh.vertices);
    let src_idx = std::mem::take(&mut mesh.indices);
    mesh.vertices.reserve(nv * count as usize);
    mesh.indices.reserve(ni * count as usize);
    for k in 0..count {
        crate::eval_guard::check_cancelled()?;
        let rot = glam::Quat::from_axis_angle(axis_vec, (k as f32 * step_deg).to_radians());
        let base = mesh.vertices.len() as u32;
        for v in &src_verts {
            let p = rot * (glam::Vec3::from_array(v.pos) + radial_shift);
            let n = (rot * glam::Vec3::from_array(v.normal)).normalize_or_zero();
            mesh.vertices.push(crate::Vertex3D::new(
                p.to_array(),
                if n.length_squared() > 1e-6 {
                    n.to_array()
                } else {
                    v.normal
                },
                v.uv,
            ));
        }
        for &idx in &src_idx {
            mesh.indices.push(base + idx);
        }
    }
    mesh.recompute_aabb();
    Ok(())
}

fn bend_mesh(mesh: &mut MeshData, axis: Axis, angle_deg: f32) {
    if angle_deg.abs() < 1e-4 || mesh.vertices.is_empty() {
        return;
    }
    let a = axis as usize;
    let b = match axis {
        Axis::Y | Axis::X => Axis::Z as usize,
        Axis::Z => Axis::Y as usize,
    };
    let min = mesh.aabb.min.to_array();
    let max = mesh.aabb.max.to_array();
    let span = max[a] - min[a];
    if span < 1e-5 {
        return;
    }
    let center = mesh.aabb.center().to_array();
    let theta = angle_deg.to_radians();
    let r = span / theta;
    for v in &mut mesh.vertices {
        let u = v.pos[a] - center[a];
        let w = v.pos[b] - center[b];
        let ang = u / r;
        let (sn, cs) = ang.sin_cos();
        let rad = r - w;
        v.pos[a] = center[a] + rad * sn;
        v.pos[b] = center[b] + (r - rad * cs);
    }
    surface::normals(mesh, 1.0, false);
    mesh.recompute_aabb();
}

fn taper_mesh(mesh: &mut MeshData, axis: Axis, factor: f32) {
    if (factor - 1.0).abs() < 1e-5 || mesh.vertices.is_empty() {
        return;
    }
    let a = axis as usize;
    let (o1, o2) = match axis {
        Axis::X => (1usize, 2usize),
        Axis::Y => (0usize, 2usize),
        Axis::Z => (0usize, 1usize),
    };
    let min_a = mesh.aabb.min.to_array()[a];
    let max_a = mesh.aabb.max.to_array()[a];
    let span = max_a - min_a;
    if span < 1e-5 {
        return;
    }
    let center = mesh.aabb.center().to_array();
    for v in &mut mesh.vertices {
        let t = ((v.pos[a] - min_a) / span).clamp(0.0, 1.0);
        let s = 1.0 + (factor - 1.0) * t;
        v.pos[o1] = center[o1] + (v.pos[o1] - center[o1]) * s;
        v.pos[o2] = center[o2] + (v.pos[o2] - center[o2]) * s;
    }
    surface::normals(mesh, 1.0, false);
    mesh.recompute_aabb();
}

fn budget(vertices: usize, faces: usize) -> Result<()> {
    ensure!(
        vertices <= MAX_VERTICES && faces <= MAX_FACES,
        "单个修改器结果超过 50 万顶点或三角面，请降低细分或阵列数量"
    );
    Ok(())
}

impl SceneNode {
    pub fn base_mesh(&self) -> &MeshData {
        self.source_mesh
            .as_deref()
            .or(self.uncut.as_deref())
            .unwrap_or(&self.mesh)
    }

    /// Evaluate off to the side first. A failed reorder must not change even the draft node.
    pub fn set_modifiers(&mut self, stack: Vec<StackItem>) -> Result<()> {
        ensure!(!self.is_group, "请选择具体网格，组合不能添加修改器");
        ensure!(stack.len() <= MAX_STACK, "每个物体最多 16 个修改器");
        let clear_binding = !stack
            .iter()
            .any(|s| matches!(s.modifier, Modifier::EdgeBevel { angle: None, .. }));
        if stack.is_empty() {
            self.model.bevel_edges.clear();
            if let Some(base) = self.source_mesh.take() {
                self.mesh = Arc::unwrap_or_clone(base);
            }
            self.modifiers.clear();
            return Ok(());
        }
        let base = self.base_mesh();
        budget(base.vertices.len(), base.triangle_count())?;
        ensure!(
            !base.indices.is_empty()
                && base.indices.len() % 3 == 0
                && base
                    .indices
                    .iter()
                    .all(|i| (*i as usize) < base.vertices.len()),
            "无效的三角网格"
        );
        let mut result = base.clone();
        let mut cage = self.model.cage.clone();
        if let Some(curve) = &self.model.curve {
            cage = Some(crate::eval_guard::cached_sweep(curve)?);
        }
        for (i, item) in stack.iter().enumerate() {
            crate::eval_guard::check_cancelled()?;
            item.modifier.validate()?;
            if !item.enabled {
                continue;
            }
            result = match item.modifier {
                Modifier::CatmullClark { .. } | Modifier::EdgeBevel { .. } => {
                    let source = match cage.take() {
                        Some(c) => c,
                        None => crate::polygon::Cage::from_mesh(&result, true)?,
                    };
                    let (refined, smooth) = match item.modifier {
                        Modifier::CatmullClark { levels, simple, .. } => {
                            (crate::catmull::subdivide(&source, levels, simple)?, !simple)
                        }
                        Modifier::EdgeBevel {
                            width,
                            segments,
                            profile,
                            clamp,
                            angle,
                        } => {
                            let edges = if let Some(min) = angle {
                                source.angle_edges(min)
                            } else {
                                ensure!(i == 0, "选边倒角必须位于栈首");
                                self.model.bevel_edges.clone()
                            };
                            (
                                crate::bevel::bevel(
                                    &source, &edges, width, segments, profile, clamp,
                                )?,
                                false,
                            )
                        }
                        _ => unreachable!(),
                    };
                    let m = refined.mesh(smooth)?;
                    cage = Some(refined);
                    m
                }
                other => {
                    if !matches!(other, Modifier::WeightedNormal { .. }) {
                        cage = None;
                    }
                    other
                        .evaluate(result)
                        .with_context(|| format!("修改器 {} · {}", i + 1, other.label()))?
                }
            };
            budget(result.vertices.len(), result.triangle_count())?;
            ensure!(
                !result.indices.is_empty()
                    && result.vertices.iter().all(|v| v
                        .pos
                        .into_iter()
                        .chain(v.normal)
                        .chain(v.uv)
                        .all(f32::is_finite)),
                "修改器生成了无效网格"
            );
        }
        let old = std::mem::replace(&mut self.mesh, result);
        if self.source_mesh.is_none() {
            self.source_mesh = Some(Arc::new(old));
        }
        if clear_binding {
            self.model.bevel_edges.clear();
        }
        self.modifiers = stack;
        Ok(())
    }

    pub(crate) fn change_stack(&mut self, edit: crate::Edit) -> Result<()> {
        use crate::Edit::*;
        let mut stack = self.modifiers.clone();
        match edit {
            AddModifier { modifier } => stack.push(StackItem {
                enabled: true,
                modifier,
            }),
            UpdateModifier { index, modifier } => {
                stack.get_mut(index).context("修改器不存在")?.modifier = modifier
            }
            SetModifierEnabled { index, enabled } => {
                stack.get_mut(index).context("修改器不存在")?.enabled = enabled
            }
            MoveModifier { index, to_index } => {
                ensure!(
                    index < stack.len() && to_index < stack.len(),
                    "修改器位置无效"
                );
                let item = stack.remove(index);
                stack.insert(to_index, item);
            }
            RemoveModifier { index } => {
                ensure!(index < stack.len(), "修改器不存在");
                stack.remove(index);
            }
            ApplyModifiers {} => {
                ensure!(
                    !stack.is_empty() && stack.iter().all(|m| m.enabled),
                    "请先启用或移除停用的修改器"
                );
                self.source_mesh = None;
                self.model.cage = None;
                self.model.curve = None;
                self.model.primitive = None;
                self.model.bevel_edges.clear();
                self.modifiers.clear();
                return Ok(());
            }
            _ => unreachable!(),
        }
        self.set_modifiers(stack)
    }
}

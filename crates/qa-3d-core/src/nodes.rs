//! Batch 5.2: Procedural Material Node Graphs, Parametric Geometry Node Graphs,
//! UV Texture Painting, DAG cycle detection, and unsupported-node export checks.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::edit::Axis;
use crate::eval_guard::check_cancelled;
use crate::mesh::{MeshData, Vertex3D};
use crate::model::ParametricPrimitive;
use crate::modifier::{Modifier, StackItem};
use crate::scene::{PbrMaterial, Scene3D, TextureImage};

const MAX_GRAPH_NODES: usize = 64;
const MAX_GRAPH_TRIS: usize = 500_000;
const MAX_GRAPH_VERTS: usize = 500_000;

// ── Material Node Graph ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaterialNodeKind {
    ColorConstant {
        color: [f32; 3],
    },
    ScalarConstant {
        value: f32,
    },
    Checker {
        scale: f32,
        color_a: [f32; 3],
        color_b: [f32; 3],
    },
    Noise {
        scale: f32,
        #[serde(default = "default_noise_detail")]
        detail: u32,
        color_a: [f32; 3],
        color_b: [f32; 3],
    },
    ColorRamp {
        input: u32,
        stops: Vec<(f32, [f32; 3])>,
    },
    MixColor {
        factor: f32,
        #[serde(default)]
        factor_node: Option<u32>,
        a: u32,
        b: u32,
    },
    BsdfOutput {
        #[serde(default)]
        base_color_node: Option<u32>,
        #[serde(default = "default_base_rgb")]
        base_color: [f32; 3],
        #[serde(default)]
        metallic: f32,
        #[serde(default = "default_roughness")]
        roughness: f32,
        #[serde(default)]
        transmission: f32,
        #[serde(default = "default_ior")]
        ior: f32,
        #[serde(default)]
        sheen: f32,
    },
}

fn default_noise_detail() -> u32 {
    3
}
fn default_base_rgb() -> [f32; 3] {
    [0.76, 0.78, 0.80]
}
fn default_roughness() -> f32 {
    0.55
}
fn default_ior() -> f32 {
    1.5
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialNode {
    pub id: u32,
    #[serde(flatten)]
    pub kind: MaterialNodeKind,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialGraph {
    pub nodes: Vec<MaterialNode>,
}

impl MaterialNode {
    fn inputs(&self) -> Vec<u32> {
        match &self.kind {
            MaterialNodeKind::ColorConstant { .. }
            | MaterialNodeKind::ScalarConstant { .. }
            | MaterialNodeKind::Checker { .. }
            | MaterialNodeKind::Noise { .. } => Vec::new(),
            MaterialNodeKind::ColorRamp { input, .. } => vec![*input],
            MaterialNodeKind::MixColor {
                factor_node, a, b, ..
            } => {
                let mut v = vec![*a, *b];
                if let Some(f) = factor_node {
                    v.push(*f);
                }
                v
            }
            MaterialNodeKind::BsdfOutput {
                base_color_node, ..
            } => base_color_node.into_iter().copied().collect(),
        }
    }
}

fn detect_cycle(edges: &HashMap<u32, Vec<u32>>) -> Result<()> {
    let mut state: HashMap<u32, u8> = HashMap::new(); // 0=unvisited, 1=visiting, 2=done
    fn dfs(
        u: u32,
        edges: &HashMap<u32, Vec<u32>>,
        state: &mut HashMap<u32, u8>,
        stack: &mut Vec<u32>,
    ) -> Result<()> {
        state.insert(u, 1);
        stack.push(u);
        if let Some(deps) = edges.get(&u) {
            for &v in deps {
                ensure!(edges.contains_key(&v), "节点 {u} 引用了不存在的输入节点 {v}");
                match state.get(&v).copied().unwrap_or(0) {
                    1 => bail!("检测到节点循环引用：节点 {u} -> {v}（调用链 {stack:?}）"),
                    0 => dfs(v, edges, state, stack)?,
                    _ => {}
                }
            }
        }
        stack.pop();
        state.insert(u, 2);
        Ok(())
    }
    let mut ids: Vec<u32> = edges.keys().copied().collect();
    ids.sort_unstable();
    let mut stack = Vec::new();
    for id in ids {
        if state.get(&id).copied().unwrap_or(0) == 0 {
            dfs(id, edges, &mut state, &mut stack)?;
        }
    }
    Ok(())
}

impl MaterialGraph {
    pub fn validate(&self) -> Result<u32> {
        ensure!(
            !self.nodes.is_empty() && self.nodes.len() <= MAX_GRAPH_NODES,
            "材质节点图需包含 1..={MAX_GRAPH_NODES} 个节点"
        );
        let mut edges = HashMap::new();
        let mut output_id = None;
        for n in &self.nodes {
            ensure!(
                edges.insert(n.id, n.inputs()).is_none(),
                "材质节点图存在重复节点 ID {}",
                n.id
            );
            if matches!(n.kind, MaterialNodeKind::BsdfOutput { .. }) {
                ensure!(output_id.is_none(), "材质节点图只能包含一个 bsdf_output 节点");
                output_id = Some(n.id);
            }
            match &n.kind {
                MaterialNodeKind::Checker { scale, .. } => {
                    ensure!(scale.is_finite() && *scale > 0.0 && *scale <= 512.0, "棋盘格缩放需在 0..=512 之间");
                }
                MaterialNodeKind::Noise { scale, detail, .. } => {
                    ensure!(scale.is_finite() && *scale > 0.0 && *scale <= 512.0, "噪声缩放需在 0..=512 之间");
                    ensure!((1..=6).contains(detail), "噪声细节层数需在 1..=6 之间");
                }
                MaterialNodeKind::ColorRamp { stops, .. } => {
                    ensure!((2..=16).contains(&stops.len()), "色带节点需包含 2..=16 个色标");
                }
                MaterialNodeKind::MixColor { factor, .. } => {
                    ensure!(factor.is_finite() && (0.0..=1.0).contains(factor), "混合系数需在 0..=1 之间");
                }
                MaterialNodeKind::BsdfOutput {
                    metallic,
                    roughness,
                    transmission,
                    ior,
                    sheen,
                    ..
                } => {
                    ensure!(
                        metallic.is_finite()
                            && roughness.is_finite()
                            && transmission.is_finite()
                            && ior.is_finite()
                            && sheen.is_finite()
                            && (1.0..=2.5).contains(ior),
                        "BSDF 输出材质参数无效"
                    );
                }
                _ => {}
            }
        }
        detect_cycle(&edges)?;
        output_id.context("材质节点图缺少 bsdf_output 输出节点")
    }

    /// Evaluate the material graph into a baked RGBA8 texture and physical PBR properties.
    pub fn evaluate(&self, resolution: u32) -> Result<(TextureImage, PbrMaterial)> {
        let out_id = self.validate()?;
        let size = resolution.clamp(32, 512);
        let map: HashMap<u32, &MaterialNode> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let out_node = map[&out_id];
        let MaterialNodeKind::BsdfOutput {
            base_color_node,
            base_color,
            metallic,
            roughness,
            transmission,
            ior,
            sheen,
        } = out_node.kind
        else {
            unreachable!()
        };

        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            if y % 32 == 0 {
                check_cancelled()?;
            }
            let v = (y as f32 + 0.5) / size as f32;
            for x in 0..size {
                let u = (x as f32 + 0.5) / size as f32;
                let rgb = if let Some(cid) = base_color_node {
                    eval_mat_node(cid, &map, u, v)
                } else {
                    Vec3::from_array(base_color)
                };
                rgba.push((rgb.x.clamp(0.0, 1.0) * 255.0).round() as u8);
                rgba.push((rgb.y.clamp(0.0, 1.0) * 255.0).round() as u8);
                rgba.push((rgb.z.clamp(0.0, 1.0) * 255.0).round() as u8);
                rgba.push(255);
            }
        }
        let mat = PbrMaterial {
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: metallic.clamp(0.0, 1.0),
            roughness: roughness.clamp(0.04, 1.0),
            transmission: transmission.clamp(0.0, 1.0),
            ior: ior.clamp(1.0, 2.5),
            sheen: sheen.clamp(0.0, 1.0),
            ..PbrMaterial::default()
        };
        Ok((
            TextureImage {
                width: size,
                height: size,
                rgba,
            },
            mat,
        ))
    }
}

fn hash2(x: i32, y: i32) -> f32 {
    let mut h = (x.wrapping_mul(374_761_393)).wrapping_add(y.wrapping_mul(668_265_263)) as u32;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn value_noise(u: f32, v: f32) -> f32 {
    let xi = u.floor() as i32;
    let yi = v.floor() as i32;
    let xf = u - u.floor();
    let yf = v - v.floor();
    let ux = xf * xf * (3.0 - 2.0 * xf);
    let uy = yf * yf * (3.0 - 2.0 * yf);
    let a = hash2(xi, yi);
    let b = hash2(xi + 1, yi);
    let c = hash2(xi, yi + 1);
    let d = hash2(xi + 1, yi + 1);
    (a + (b - a) * ux) + ((c + (d - c) * ux) - (a + (b - a) * ux)) * uy
}

fn fbm_noise(u: f32, v: f32, detail: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for _ in 0..detail.clamp(1, 6) {
        sum += amp * value_noise(u * freq, v * freq);
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    (sum / norm.max(1e-5)).clamp(0.0, 1.0)
}

fn eval_mat_node(id: u32, map: &HashMap<u32, &MaterialNode>, u: f32, v: f32) -> Vec3 {
    let Some(node) = map.get(&id) else {
        return Vec3::ONE;
    };
    match &node.kind {
        MaterialNodeKind::ColorConstant { color } => Vec3::from_array(*color),
        MaterialNodeKind::ScalarConstant { value } => Vec3::splat(value.clamp(0.0, 1.0)),
        MaterialNodeKind::Checker {
            scale,
            color_a,
            color_b,
        } => {
            let cx = (u * *scale).floor() as i32;
            let cy = (v * *scale).floor() as i32;
            if (cx + cy) & 1 == 0 {
                Vec3::from_array(*color_a)
            } else {
                Vec3::from_array(*color_b)
            }
        }
        MaterialNodeKind::Noise {
            scale,
            detail,
            color_a,
            color_b,
        } => {
            let t = fbm_noise(u * *scale, v * *scale, *detail);
            Vec3::from_array(*color_a).lerp(Vec3::from_array(*color_b), t)
        }
        MaterialNodeKind::ColorRamp { input, stops } => {
            let src = eval_mat_node(*input, map, u, v);
            let t = (0.2126 * src.x + 0.7152 * src.y + 0.0722 * src.z).clamp(0.0, 1.0);
            let mut sorted = stops.clone();
            sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
            if t <= sorted[0].0 {
                return Vec3::from_array(sorted[0].1);
            }
            for win in sorted.windows(2) {
                if t <= win[1].0 {
                    let span = (win[1].0 - win[0].0).max(1e-5);
                    let f = ((t - win[0].0) / span).clamp(0.0, 1.0);
                    return Vec3::from_array(win[0].1).lerp(Vec3::from_array(win[1].1), f);
                }
            }
            Vec3::from_array(sorted.last().unwrap().1)
        }
        MaterialNodeKind::MixColor {
            factor,
            factor_node,
            a,
            b,
        } => {
            let ca = eval_mat_node(*a, map, u, v);
            let cb = eval_mat_node(*b, map, u, v);
            let f = if let Some(fid) = factor_node {
                eval_mat_node(*fid, map, u, v).x.clamp(0.0, 1.0)
            } else {
                factor.clamp(0.0, 1.0)
            };
            ca.lerp(cb, f)
        }
        MaterialNodeKind::BsdfOutput {
            base_color_node,
            base_color,
            ..
        } => base_color_node
            .map(|cid| eval_mat_node(cid, map, u, v))
            .unwrap_or_else(|| Vec3::from_array(*base_color)),
    }
}

// ── Parametric Geometry Node Graph ───────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GeometryNodeKind {
    Primitive {
        primitive: ParametricPrimitive,
    },
    Transform {
        input: u32,
        #[serde(default)]
        position: [f32; 3],
        #[serde(default)]
        rotation_deg: [f32; 3],
        #[serde(default = "default_unit_scale")]
        scale: [f32; 3],
    },
    Array {
        input: u32,
        axis: Axis,
        count: u32,
        offset: f32,
    },
    RadialArray {
        input: u32,
        axis: Axis,
        count: u32,
        radius: f32,
        #[serde(default = "default_full_circle")]
        angle_deg: f32,
    },
    Subdivide {
        input: u32,
        levels: u32,
    },
    Merge {
        inputs: Vec<u32>,
    },
    GroupOutput {
        input: u32,
    },
}

fn default_unit_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_full_circle() -> f32 {
    360.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryNode {
    pub id: u32,
    #[serde(flatten)]
    pub kind: GeometryNodeKind,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeometryGraph {
    pub nodes: Vec<GeometryNode>,
}

impl GeometryNode {
    fn inputs(&self) -> Vec<u32> {
        match &self.kind {
            GeometryNodeKind::Primitive { .. } => Vec::new(),
            GeometryNodeKind::Transform { input, .. }
            | GeometryNodeKind::Array { input, .. }
            | GeometryNodeKind::RadialArray { input, .. }
            | GeometryNodeKind::Subdivide { input, .. }
            | GeometryNodeKind::GroupOutput { input } => vec![*input],
            GeometryNodeKind::Merge { inputs } => inputs.clone(),
        }
    }
}

impl GeometryGraph {
    pub fn validate(&self) -> Result<u32> {
        ensure!(
            !self.nodes.is_empty() && self.nodes.len() <= MAX_GRAPH_NODES,
            "几何节点图需包含 1..={MAX_GRAPH_NODES} 个节点"
        );
        let mut edges = HashMap::new();
        let mut output_id = None;
        for n in &self.nodes {
            ensure!(
                edges.insert(n.id, n.inputs()).is_none(),
                "几何节点图存在重复节点 ID {}",
                n.id
            );
            if matches!(n.kind, GeometryNodeKind::GroupOutput { .. }) {
                ensure!(output_id.is_none(), "几何节点图只能包含一个 group_output 节点");
                output_id = Some(n.id);
            }
            match &n.kind {
                GeometryNodeKind::Primitive { primitive } => primitive.validate()?,
                GeometryNodeKind::Transform {
                    position,
                    rotation_deg,
                    scale,
                    ..
                } => {
                    ensure!(
                        position.iter().chain(rotation_deg).chain(scale).all(|v| v.is_finite())
                            && scale.iter().all(|s| *s >= 0.01 && *s <= 100.0),
                        "几何变换节点参数无效"
                    );
                }
                GeometryNodeKind::Array { count, offset, .. } => {
                    ensure!((2..=64).contains(count) && offset.is_finite(), "阵列节点参数无效");
                }
                GeometryNodeKind::RadialArray {
                    count,
                    radius,
                    angle_deg,
                    ..
                } => {
                    ensure!(
                        (2..=64).contains(count)
                            && radius.is_finite()
                            && angle_deg.is_finite()
                            && angle_deg.abs() > 0.1
                            && angle_deg.abs() <= 360.0,
                        "圆周阵列节点参数无效"
                    );
                }
                GeometryNodeKind::Subdivide { levels, .. } => {
                    ensure!((1..=3).contains(levels), "细分节点级别需在 1..=3 之间");
                }
                GeometryNodeKind::Merge { inputs } => {
                    ensure!((1..=16).contains(&inputs.len()), "合并节点需包含 1..=16 个输入");
                }
                GeometryNodeKind::GroupOutput { .. } => {}
            }
        }
        detect_cycle(&edges)?;
        output_id.context("几何节点图缺少 group_output 输出节点")
    }

    pub fn evaluate_mesh(&self) -> Result<MeshData> {
        let out_id = self.validate()?;
        let map: HashMap<u32, &GeometryNode> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut cache: HashMap<u32, MeshData> = HashMap::new();
        eval_geo_node(out_id, &map, &mut cache)
    }
}

fn transform_mesh(mesh: &MeshData, pos: [f32; 3], rot_deg: [f32; 3], scale: [f32; 3]) -> MeshData {
    let q = Quat::from_euler(
        EulerRot::XYZ,
        rot_deg[0].to_radians(),
        rot_deg[1].to_radians(),
        rot_deg[2].to_radians(),
    );
    let mat = Mat4::from_scale_rotation_translation(
        Vec3::from_array(scale),
        q,
        Vec3::from_array(pos),
    );
    let normal_mat = mat.inverse().transpose();
    let vertices: Vec<Vertex3D> = mesh
        .vertices
        .iter()
        .map(|v| {
            let p = mat.transform_point3(Vec3::from_array(v.pos));
            let n = normal_mat
                .transform_vector3(Vec3::from_array(v.normal))
                .normalize_or_zero();
            let n = if n.length_squared() > 1e-6 { n } else { Vec3::Y };
            Vertex3D {
                pos: p.to_array(),
                normal: n.to_array(),
                uv: v.uv,
            }
        })
        .collect();
    MeshData::from_parts(vertices, mesh.indices.clone())
}

fn merge_meshes(parts: &[MeshData]) -> Result<MeshData> {
    let total_v: usize = parts.iter().map(|m| m.vertices.len()).sum();
    let total_i: usize = parts.iter().map(|m| m.indices.len()).sum();
    ensure!(
        total_v <= MAX_GRAPH_VERTS && total_i / 3 <= MAX_GRAPH_TRIS,
        "几何节点求值超过最大面数上限"
    );
    let mut verts = Vec::with_capacity(total_v);
    let mut idxs = Vec::with_capacity(total_i);
    for m in parts {
        let base = verts.len() as u32;
        verts.extend_from_slice(&m.vertices);
        idxs.extend(m.indices.iter().map(|&i| i + base));
    }
    Ok(MeshData::from_parts(verts, idxs))
}

fn apply_one_modifier(src: &MeshData, modifier: Modifier) -> Result<MeshData> {
    let mut temp = crate::Scene3D::new("eval");
    let id = temp.add_node(
        "tmp",
        "",
        Default::default(),
        Default::default(),
        src.clone(),
    );
    let node = temp.nodes.iter_mut().find(|n| n.id == id).unwrap();
    node.set_modifiers(vec![StackItem {
        enabled: true,
        modifier,
    }])?;
    Ok(node.mesh.clone())
}

fn eval_geo_node(
    id: u32,
    map: &HashMap<u32, &GeometryNode>,
    cache: &mut HashMap<u32, MeshData>,
) -> Result<MeshData> {
    check_cancelled()?;
    if let Some(m) = cache.get(&id) {
        return Ok(m.clone());
    }
    let node = map
        .get(&id)
        .with_context(|| format!("找不到几何节点 {id}"))?;
    let mesh = match &node.kind {
        GeometryNodeKind::Primitive { primitive } => primitive.build_mesh()?,
        GeometryNodeKind::Transform {
            input,
            position,
            rotation_deg,
            scale,
        } => {
            let src = eval_geo_node(*input, map, cache)?;
            transform_mesh(&src, *position, *rotation_deg, *scale)
        }
        GeometryNodeKind::Array {
            input,
            axis,
            count,
            offset,
        } => {
            let src = eval_geo_node(*input, map, cache)?;
            apply_one_modifier(
                &src,
                Modifier::Array {
                    axis: *axis,
                    count: *count,
                    offset: *offset,
                },
            )?
        }
        GeometryNodeKind::RadialArray {
            input,
            axis,
            count,
            radius,
            angle_deg,
        } => {
            let src = eval_geo_node(*input, map, cache)?;
            apply_one_modifier(
                &src,
                Modifier::RadialArray {
                    axis: *axis,
                    count: *count,
                    radius: *radius,
                    angle_deg: *angle_deg,
                },
            )?
        }
        GeometryNodeKind::Subdivide { input, levels } => {
            let src = eval_geo_node(*input, map, cache)?;
            apply_one_modifier(&src, Modifier::Subdivision { levels: *levels })?
        }
        GeometryNodeKind::Merge { inputs } => {
            let mut parts = Vec::with_capacity(inputs.len());
            for &inp in inputs {
                parts.push(eval_geo_node(inp, map, cache)?);
            }
            merge_meshes(&parts)?
        }
        GeometryNodeKind::GroupOutput { input } => eval_geo_node(*input, map, cache)?,
    };
    ensure!(
        mesh.vertices.len() <= MAX_GRAPH_VERTS && mesh.triangle_count() <= MAX_GRAPH_TRIS,
        "几何节点求值超过最大面数上限"
    );
    cache.insert(id, mesh.clone());
    Ok(mesh)
}

// ── Texture Painting ─────────────────────────────────────────────────────────

pub fn paint_texture_dab(
    scene: &mut Scene3D,
    uv: [f32; 2],
    radius: f32,
    color: [f32; 4],
    strength: f32,
    resolution: Option<u32>,
) -> Result<u32> {
    let active_id = scene
        .selected_id
        .context("请先选中一个网格对象再进行纹理绘制")?;
    paint_texture_dab_on_node(scene, active_id, uv, radius, color, strength, resolution)
}

pub fn paint_texture_dab_on_node(
    scene: &mut Scene3D,
    target_id: u64,
    uv: [f32; 2],
    radius: f32,
    color: [f32; 4],
    strength: f32,
    resolution: Option<u32>,
) -> Result<u32> {
    ensure!(
        uv[0].is_finite()
            && uv[1].is_finite()
            && (0.0..=1.0).contains(&uv[0])
            && (0.0..=1.0).contains(&uv[1]),
        "纹理绘制 UV 需在 0..=1 范围内"
    );
    ensure!(
        radius.is_finite() && (0.002..=0.5).contains(&radius),
        "笔刷半径需在 0.002..=0.5 之间"
    );
    ensure!(
        strength.is_finite() && (0.01..=1.0).contains(&strength),
        "笔刷强度需在 0.01..=1.0 之间"
    );
    let active_idx = scene
        .nodes
        .iter()
        .position(|n| n.id == target_id)
        .context("目标对象不存在")?;
    ensure!(!scene.nodes[active_idx].is_group, "组合容器不能直接进行纹理绘制");

    // Ensure the active node owns a dedicated writable texture slot (never mutate a texture shared by another node).
    let existing = scene.nodes[active_idx].material.base_color_tex;
    let shared_by_other = existing.is_some_and(|tid| {
        scene
            .nodes
            .iter()
            .enumerate()
            .any(|(i, n)| i != active_idx && n.material.base_color_tex == Some(tid))
    });
    let tex_idx = match existing {
        Some(tid) if !shared_by_other && (tid as usize) < scene.textures.len() => tid,
        Some(tid) if (tid as usize) < scene.textures.len() => {
            let cloned = scene.textures[tid as usize].clone();
            let next_id = scene.textures.len() as u32;
            scene.textures.push(cloned);
            scene.nodes[active_idx].material.base_color_tex = Some(next_id);
            next_id
        }
        _ => {
            let size = resolution.unwrap_or(256).clamp(32, 1024);
            let bc = scene.nodes[active_idx].material.base_color;
            let px = [
                (bc[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (bc[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (bc[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                255u8,
            ];
            let mut rgba = Vec::with_capacity((size * size * 4) as usize);
            for _ in 0..(size * size) {
                rgba.extend_from_slice(&px);
            }
            let next_id = scene.textures.len() as u32;
            scene.textures.push(TextureImage {
                width: size,
                height: size,
                rgba,
            });
            scene.nodes[active_idx].material.base_color_tex = Some(next_id);
            scene.nodes[active_idx].material.base_color = [1.0, 1.0, 1.0, bc[3]];
            next_id
        }
    };

    let tex = &mut scene.textures[tex_idx as usize];
    let w = tex.width as i32;
    let h = tex.height as i32;
    let cx = uv[0] * w as f32;
    let cy = uv[1] * h as f32;
    let rx = (radius * w as f32).max(1.0);
    let ry = (radius * h as f32).max(1.0);
    let min_x = ((cx - rx).floor() as i32).clamp(0, w - 1);
    let max_x = ((cx + rx).ceil() as i32).clamp(0, w - 1);
    let min_y = ((cy - ry).floor() as i32).clamp(0, h - 1);
    let max_y = ((cy + ry).ceil() as i32).clamp(0, h - 1);

    let alpha_mul = (color[3].clamp(0.0, 1.0) * strength).clamp(0.0, 1.0);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f32 + 0.5 - cx) / rx;
            let dy = (y as f32 + 0.5 - cy) / ry;
            let d2 = dx * dx + dy * dy;
            if d2 >= 1.0 {
                continue;
            }
            // Smooth cubic falloff
            let falloff = (1.0 - d2.sqrt()).clamp(0.0, 1.0);
            let a = (falloff * falloff * (3.0 - 2.0 * falloff) * alpha_mul).clamp(0.0, 1.0);
            let off = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                let dst = tex.rgba[off + c] as f32 / 255.0;
                let src = color[c].clamp(0.0, 1.0);
                tex.rgba[off + c] = ((dst * (1.0 - a) + src * a) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            tex.rgba[off + 3] = 255;
        }
    }
    scene.nodes[active_idx].material_graph = None;
    scene.bump_revision();
    Ok(tex_idx)
}

// ── Scene3D Node Evaluation & Export Warnings ────────────────────────────────

impl Scene3D {
    /// Apply a named MaterialGraph to every node referencing `name`, baking into a shared texture slot.
    pub fn apply_material_graph(&mut self, name: &str, resolution: u32) -> Result<usize> {
        let graph = self
            .material_graphs
            .get(name)
            .with_context(|| format!("未知材质节点图：{name}"))?
            .clone();
        let (tex, evaluated_mat) = graph.evaluate(resolution)?;
        let tex_idx = self.textures.len() as u32;
        self.textures.push(tex);
        let mut updated = 0usize;
        for node in &mut self.nodes {
            if !node.is_group && node.material_graph.as_deref() == Some(name) {
                node.material.base_color = evaluated_mat.base_color;
                node.material.metallic = evaluated_mat.metallic;
                node.material.roughness = evaluated_mat.roughness;
                node.material.transmission = evaluated_mat.transmission;
                node.material.ior = evaluated_mat.ior;
                node.material.sheen = evaluated_mat.sheen;
                node.material.base_color_tex = Some(tex_idx);
                node.material.tex = crate::ProceduralTex::None;
                updated += 1;
            }
        }
        Ok(updated)
    }

    /// Apply a named GeometryGraph to every node referencing `name`, keeping downstream modifiers intact.
    pub fn apply_geometry_graph(&mut self, name: &str) -> Result<usize> {
        let graph = self
            .geometry_graphs
            .get(name)
            .with_context(|| format!("未知几何节点图：{name}"))?
            .clone();
        let base_mesh = graph.evaluate_mesh()?;
        let mut updated = 0usize;
        for node in &mut self.nodes {
            if !node.is_group && node.geometry_graph.as_deref() == Some(name) {
                node.model.cage = None;
                node.model.curve = None;
                node.model.primitive = None;
                node.model.bevel_edges.clear();
                node.modifiers
                    .retain(|m| !matches!(m.modifier, Modifier::Bevel { .. }));
                node.mesh = base_mesh.clone();
                node.source_mesh = None;
                node.set_modifiers(node.modifiers.clone())?;
                updated += 1;
            }
        }
        Ok(updated)
    }

    /// List visible nodes that contain procedural node graphs or linked assets unsupported natively by GLB/OBJ.
    pub fn export_node_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        let visible: HashSet<u64> = self.visible_meshes().map(|n| n.id).collect();
        for node in &self.nodes {
            if !visible.contains(&node.id) {
                continue;
            }
            if let Some(mg) = node.material_graph.as_deref() {
                warnings.push(format!(
                    "节点「{}」(#{}) 使用程序化材质节点图「{mg}」，导出 GLB/OBJ 需烘焙为贴图",
                    node.name, node.id
                ));
            }
            if let Some(gg) = node.geometry_graph.as_deref() {
                warnings.push(format!(
                    "节点「{}」(#{}) 使用程序化几何节点图「{gg}」，导出 GLB/OBJ 需烘焙为静态网格",
                    node.name, node.id
                ));
            }
            if let Some(link) = node.asset_source.as_ref().filter(|l| l.shared) {
                warnings.push(format!(
                    "节点「{}」(#{}) 为资产库共享实例「{}」，导出外部格式将烘焙为独立网格",
                    node.name, node.id, link.asset_id
                ));
            }
        }
        warnings
    }

    /// Export evaluated geometry while checking for unsupported procedural graphs; requires explicit bake confirmation.
    pub fn export_geometry_checked(&self, confirm_bake: bool) -> Result<(Self, Vec<String>)> {
        let warnings = self.export_node_warnings();
        if !warnings.is_empty() && !confirm_bake {
            bail!(
                "场景包含 {} 项外部格式不支持的程序化节点/共享实例，请确认烘焙后导出（confirm_bake=true）：{}",
                warnings.len(),
                warnings.join("；")
            );
        }
        let evaluated = self.export_geometry()?;
        Ok((evaluated, warnings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PrimitiveKind;

    #[test]
    fn material_and_geometry_graphs_reject_cycles_share_instances_and_warn_on_export() {
        // 1. Cycle detection in MaterialGraph
        let cyclic_mat = MaterialGraph {
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::MixColor {
                        factor: 0.5,
                        factor_node: None,
                        a: 2,
                        b: 2,
                    },
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::ColorRamp {
                        input: 1,
                        stops: vec![(0.0, [0.0; 3]), (1.0, [1.0; 3])],
                    },
                },
                MaterialNode {
                    id: 3,
                    kind: MaterialNodeKind::BsdfOutput {
                        base_color_node: Some(1),
                        base_color: [1.0; 3],
                        metallic: 0.0,
                        roughness: 0.4,
                        transmission: 0.0,
                        ior: 1.5,
                        sheen: 0.0,
                    },
                },
            ],
        };
        assert!(
            cyclic_mat.validate().unwrap_err().to_string().contains("循环引用"),
            "cyclic material graph must be rejected"
        );

        // 2. Cycle detection in GeometryGraph
        let cyclic_geo = GeometryGraph {
            nodes: vec![
                GeometryNode {
                    id: 1,
                    kind: GeometryNodeKind::Transform {
                        input: 2,
                        position: [0.0; 3],
                        rotation_deg: [0.0; 3],
                        scale: [1.0; 3],
                    },
                },
                GeometryNode {
                    id: 2,
                    kind: GeometryNodeKind::Array {
                        input: 1,
                        axis: Axis::X,
                        count: 2,
                        offset: 0.5,
                    },
                },
                GeometryNode {
                    id: 3,
                    kind: GeometryNodeKind::GroupOutput { input: 2 },
                },
            ],
        };
        assert!(
            cyclic_geo.validate().unwrap_err().to_string().contains("循环引用"),
            "cyclic geometry graph must be rejected"
        );

        // 3. Shared vs detached geometry & material graphs + export bake confirmation
        let mut s = Scene3D::new("nodes_test");
        let a = s.add_primitive(PrimitiveKind::Cube);
        let b = s.add_primitive(PrimitiveKind::Cube);
        let geo_v1 = GeometryGraph {
            nodes: vec![
                GeometryNode {
                    id: 1,
                    kind: GeometryNodeKind::Primitive {
                        primitive: ParametricPrimitive::Box {
                            width: 0.2,
                            height: 0.2,
                            depth: 0.2,
                        },
                    },
                },
                GeometryNode {
                    id: 2,
                    kind: GeometryNodeKind::Array {
                        input: 1,
                        axis: Axis::X,
                        count: 2,
                        offset: 0.3,
                    },
                },
                GeometryNode {
                    id: 3,
                    kind: GeometryNodeKind::GroupOutput { input: 2 },
                },
            ],
        };
        s.geometry_graphs.insert("shelf_row".into(), geo_v1);
        s.nodes[0].geometry_graph = Some("shelf_row".into());
        s.nodes[1].geometry_graph = Some("shelf_row".into());
        assert_eq!(s.apply_geometry_graph("shelf_row").unwrap(), 2);
        assert_eq!(s.nodes[0].mesh.triangle_count(), 24);
        assert_eq!(s.nodes[1].mesh.triangle_count(), 24);

        // Detach node B into independent copy, then update shared graph to count=4
        s.nodes[1].geometry_graph = None;
        let geo_v2 = GeometryGraph {
            nodes: vec![
                GeometryNode {
                    id: 1,
                    kind: GeometryNodeKind::Primitive {
                        primitive: ParametricPrimitive::Box {
                            width: 0.2,
                            height: 0.2,
                            depth: 0.2,
                        },
                    },
                },
                GeometryNode {
                    id: 2,
                    kind: GeometryNodeKind::Array {
                        input: 1,
                        axis: Axis::X,
                        count: 4,
                        offset: 0.3,
                    },
                },
                GeometryNode {
                    id: 3,
                    kind: GeometryNodeKind::GroupOutput { input: 2 },
                },
            ],
        };
        s.geometry_graphs.insert("shelf_row".into(), geo_v2);
        assert_eq!(s.apply_geometry_graph("shelf_row").unwrap(), 1);
        assert_eq!(s.nodes[0].mesh.triangle_count(), 48, "shared node A updates");
        assert_eq!(s.nodes[1].mesh.triangle_count(), 24, "detached copy B stays intact");

        // Export without confirm_bake fails with explicit warning; confirm_bake=true succeeds
        assert!(s.export_geometry_checked(false).is_err());
        let (_baked, warnings) = s.export_geometry_checked(true).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("shelf_row"));

        // 4. Texture painting creates dedicated texture and paints pixels
        s.select_one(Some(b));
        let tid = paint_texture_dab(&mut s, [0.5, 0.5], 0.15, [0.9, 0.1, 0.1, 1.0], 1.0, Some(64))
            .unwrap();
        let tex = &s.textures[tid as usize];
        let center = ((32 * 64 + 32) * 4) as usize;
        assert!(tex.rgba[center] > 200 && tex.rgba[center + 1] < 50);
        let _ = a;
    }
}

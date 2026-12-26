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
    paint_texture_stroke_on_node(scene, target_id, None, uv, radius, color, strength, resolution)
}

/// Paint a continuous interpolated stroke segment (or single dab when `from_uv` is `None` or crosses a UV seam)
/// onto a node's dedicated writable `base_color_tex`.
pub fn paint_texture_stroke_on_node(
    scene: &mut Scene3D,
    target_id: u64,
    from_uv: Option<[f32; 2]>,
    to_uv: [f32; 2],
    radius: f32,
    color: [f32; 4],
    strength: f32,
    resolution: Option<u32>,
) -> Result<u32> {
    paint_texture_stroke_inner(
        scene,
        target_id,
        from_uv.map(|uv| (uv, None)),
        (to_uv, None),
        radius,
        color,
        strength,
        resolution,
    )
}

/// UV-island-aware stroke painting: interpolates continuously whenever `from_island == to_island`
/// (even for fast long drags >= 0.35), and NEVER interpolates across distinct UV islands (even if < 0.05).
pub fn paint_texture_stroke_with_island(
    scene: &mut Scene3D,
    target_id: u64,
    from_hit: Option<([f32; 2], u32)>,
    to_hit: ([f32; 2], u32),
    radius: f32,
    color: [f32; 4],
    strength: f32,
    resolution: Option<u32>,
) -> Result<u32> {
    paint_texture_stroke_inner(
        scene,
        target_id,
        from_hit.map(|(uv, isl)| (uv, Some(isl))),
        (to_hit.0, Some(to_hit.1)),
        radius,
        color,
        strength,
        resolution,
    )
}

fn paint_texture_stroke_inner(
    scene: &mut Scene3D,
    target_id: u64,
    from_hit: Option<([f32; 2], Option<u32>)>,
    to_hit: ([f32; 2], Option<u32>),
    radius: f32,
    color: [f32; 4],
    strength: f32,
    resolution: Option<u32>,
) -> Result<u32> {
    let (to_uv, to_island) = to_hit;
    let from_uv = from_hit.map(|(u, _)| u);
    let from_island = from_hit.and_then(|(_, isl)| isl);
    ensure!(
        to_uv[0].is_finite()
            && to_uv[1].is_finite()
            && (0.0..=1.0).contains(&to_uv[0])
            && (0.0..=1.0).contains(&to_uv[1]),
        "纹理绘制 UV 需在 0..=1 范围内"
    );
    if let Some(prev) = from_uv {
        ensure!(
            prev[0].is_finite()
                && prev[1].is_finite()
                && (0.0..=1.0).contains(&prev[0])
                && (0.0..=1.0).contains(&prev[1]),
            "纹理绘制起点 UV 需在 0..=1 范围内"
        );
    }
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

    // Ensure the active node owns a dedicated writable texture slot: never mutate a
    // texture shared by another node, another material channel on the same node, or
    // a saved shared material definition.
    let uses_slot = |mat: &crate::PbrMaterial, tid: u32, skip_base: bool| -> bool {
        (!skip_base && mat.base_color_tex == Some(tid))
            || mat.normal_tex == Some(tid)
            || mat.metallic_roughness_tex == Some(tid)
            || mat.occlusion_tex == Some(tid)
            || mat.emissive_tex == Some(tid)
    };
    let existing = scene.nodes[active_idx].material.base_color_tex;
    let shared_elsewhere = existing.is_some_and(|tid| {
        let used_by_nodes = scene
            .nodes
            .iter()
            .enumerate()
            .any(|(i, n)| uses_slot(&n.material, tid, i == active_idx));
        let used_by_shared = scene
            .shared_materials
            .values()
            .any(|m| uses_slot(m, tid, false));
        used_by_nodes || used_by_shared
    });
    let tex_idx = match existing {
        Some(tid) if !shared_elsewhere && (tid as usize) < scene.textures.len() => tid,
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

    let mut dabs = Vec::new();
    if let Some(prev) = from_uv {
        let du = to_uv[0] - prev[0];
        let dv = to_uv[1] - prev[1];
        let dist = du.hypot(dv);
        // Prefer exact topological UV island continuity when available; otherwise fall back to distance guard.
        let continuous = match (from_island, to_island) {
            (Some(a), Some(b)) => a == b && dist > 1e-4,
            _ => dist > 1e-4 && dist < 0.35,
        };
        if continuous {
            let step = (radius * 0.35).max(0.004);
            let max_steps = if from_island.is_some() && to_island.is_some() { 128 } else { 64 };
            let count = ((dist / step).ceil() as usize).clamp(1, max_steps);
            for i in 1..=count {
                let t = i as f32 / count as f32;
                dabs.push([prev[0] + du * t, prev[1] + dv * t]);
            }
        } else {
            dabs.push(to_uv);
        }
    } else {
        dabs.push(to_uv);
    }

    let tex = &mut scene.textures[tex_idx as usize];
    let w = tex.width as i32;
    let h = tex.height as i32;
    let rx = (radius * w as f32).max(1.0);
    let ry = (radius * h as f32).max(1.0);
    let alpha_mul = (color[3].clamp(0.0, 1.0) * strength).clamp(0.0, 1.0);

    for uv in dabs {
        let cx = uv[0] * w as f32;
        let cy = uv[1] * h as f32;
        let min_x = ((cx - rx).floor() as i32).clamp(0, w - 1);
        let max_x = ((cx + rx).ceil() as i32).clamp(0, w - 1);
        let min_y = ((cy - ry).floor() as i32).clamp(0, h - 1);
        let max_y = ((cy + ry).ceil() as i32).clamp(0, h - 1);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                let d2 = dx * dx + dy * dy;
                if d2 >= 1.0 {
                    continue;
                }
                let falloff = (1.0 - d2.sqrt()).clamp(0.0, 1.0);
                let a = (falloff * falloff * (3.0 - 2.0 * falloff) * alpha_mul).clamp(0.0, 1.0);
                let off = ((y * w + x) * 4) as usize;
                let dst_a = tex.rgba[off + 3] as f32 / 255.0;
                let out_a = (a + dst_a * (1.0 - a)).clamp(0.0, 1.0);
                if out_a > 1e-6 {
                    for c in 0..3 {
                        let dst = tex.rgba[off + c] as f32 / 255.0;
                        let src = color[c].clamp(0.0, 1.0);
                        let blended = (src * a + dst * dst_a * (1.0 - a)) / out_a;
                        tex.rgba[off + c] = (blended * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
                tex.rgba[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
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
    /// Compatible and disabled modifiers are never deleted; only an enabled legacy box-only `Modifier::Bevel`
    /// that cannot evaluate against the new non-box topology is gracefully disabled in-place (preserving the stack).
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
                node.mesh = base_mesh.clone();
                node.source_mesh = None;
                let existing = node.modifiers.clone();
                if let Err(first_err) = node.set_modifiers(existing.clone()) {
                    // Pinpoint ONLY the specific enabled Bevel modifier(s) that fail evaluation;
                    // healthy Bevel modifiers elsewhere in the stack MUST stay enabled!
                    let bevel_indices: Vec<usize> = existing
                        .iter()
                        .enumerate()
                        .filter_map(|(i, m)| {
                            (m.enabled && matches!(m.modifier, Modifier::Bevel { .. })).then_some(i)
                        })
                        .collect();
                    if bevel_indices.is_empty() {
                        return Err(first_err);
                    }
                    // Fast path: check from downstream backward so a downstream failing Bevel
                    // is disabled before touching an upstream healthy Bevel!
                    let mut fixed = false;
                    for &bi in bevel_indices.iter().rev() {
                        let mut trial = existing.clone();
                        trial[bi].enabled = false;
                        if node.set_modifiers(trial).is_ok() {
                            fixed = true;
                            break;
                        }
                    }
                    if !fixed {
                        // Greedy forward-prefix pinpointing: disable only the Bevel(s) whose prefix fails.
                        let mut adjusted = existing;
                        let mut active_prefix: Vec<crate::StackItem> = Vec::with_capacity(adjusted.len());
                        let mut disabled_any = false;
                        for item in &mut adjusted {
                            if item.enabled && matches!(item.modifier, Modifier::Bevel { .. }) {
                                active_prefix.push(item.clone());
                                if node.set_modifiers(active_prefix.clone()).is_err() {
                                    active_prefix.pop();
                                    item.enabled = false;
                                    active_prefix.push(item.clone());
                                    disabled_any = true;
                                }
                            } else {
                                active_prefix.push(item.clone());
                            }
                        }
                        if disabled_any {
                            node.set_modifiers(adjusted)
                                .with_context(|| format!("{first_err:#}"))?;
                        } else {
                            return Err(first_err);
                        }
                    }
                }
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

    #[test]
    fn uv_island_stroke_blocks_close_separate_islands_and_keeps_fast_same_island_drag() {
        let mut s = crate::default_cube_scene();
        let id = s.nodes[0].id;
        // 1. Two DIFFERENT UV islands that sit very close in UV space (dist = 0.08 < 0.35!)
        //    must NOT interpolate a streak across the midpoint.
        let tid = paint_texture_stroke_with_island(
            &mut s,
            id,
            Some(([0.20, 0.20], 0)),
            ([0.28, 0.20], 1),
            0.02,
            [0.95, 0.05, 0.05, 1.0],
            1.0,
            Some(64),
        )
        .unwrap();
        let mid_sep = ((13 * 64 + 15) * 4) as usize; // u ≈ 0.24, v ≈ 0.20
        assert!(
            s.textures[tid as usize].rgba[mid_sep] < 220
                || s.textures[tid as usize].rgba[mid_sep + 1] > 80,
            "separate UV islands must NOT bleed even when UV distance is only 0.08"
        );

        // 2. Fast drag across the SAME UV island with dist = 0.70 (>= 0.35!)
        //    MUST interpolate continuously through the midpoint.
        paint_texture_stroke_with_island(
            &mut s,
            id,
            Some(([0.15, 0.65], 2)),
            ([0.85, 0.65], 2),
            0.04,
            [0.05, 0.90, 0.15, 1.0],
            1.0,
            Some(64),
        )
        .unwrap();
        let mid_same = ((42 * 64 + 32) * 4) as usize; // u = 0.50, v ≈ 0.65
        assert!(
            s.textures[tid as usize].rgba[mid_same + 1] > 180
                && s.textures[tid as usize].rgba[mid_same] < 80,
            "same UV island fast drag (dist=0.70) MUST remain continuous through midpoint"
        );
    }

    #[test]
    fn pick_surface_uv_island_returns_distinct_ids_across_cube_faces() {
        let raw_box = crate::mesh::box_mesh(1.0, 1.0, 1.0);
        let islands = raw_box.compute_uv_islands();
        assert_eq!(islands.len(), 12);
        let unique: std::collections::HashSet<u32> = islands.iter().copied().collect();
        // Standard box_mesh has 6 faces with independent 0..1 UVs -> 6 distinct UV islands.
        assert_eq!(unique.len(), 6, "box_mesh should yield 6 distinct UV islands");
        // Verify two triangles on the same face share the same island ID.
        assert_eq!(islands[0], islands[1]);

        let mut s = crate::default_cube_scene();
        s.nodes[0].modifiers.clear();
        s.nodes[0].source_mesh = None;
        s.nodes[0].mesh = raw_box;
        let (hit_a, _, isl_a) = s.pick_surface_uv_island(0.5, 0.5, 16.0 / 9.0).unwrap();
        assert_eq!(hit_a, s.nodes[0].id);
        // Rotate cube 90° around Y so ray hits a different face -> different island ID!
        s.nodes[0].transform.rotation_deg = [0.0, 90.0, 0.0];
        let (hit_b, _, isl_b) = s.pick_surface_uv_island(0.5, 0.5, 16.0 / 9.0).unwrap();
        assert_eq!(hit_b, s.nodes[0].id);
        assert_ne!(isl_a, isl_b, "adjacent box faces must report distinct UV island IDs");
    }

    #[test]
    fn apply_geometry_graph_disables_only_the_failing_bevel_preserving_healthy_bevels() {
        let mut s = crate::default_cube_scene();
        // Put 2 valid-param Bevel modifiers in the stack: index 0 bevels the box cleanly
        // (turning it into a rounded non-box mesh); index 1 fails at evaluation time because
        // legacy box-only Bevel cannot run on the already-beveled non-box output of index 0!
        let m0 = crate::StackItem {
            enabled: true,
            modifier: Modifier::Bevel {
                width: 0.01,
                segments: 2,
            },
        };
        let m1 = crate::StackItem {
            enabled: true,
            modifier: Modifier::Bevel {
                width: 0.01,
                segments: 2,
            },
        };
        s.nodes[0].modifiers = vec![m0, m1];

        let box_graph = GeometryGraph {
            nodes: vec![
                GeometryNode {
                    id: 1,
                    kind: GeometryNodeKind::Primitive {
                        primitive: ParametricPrimitive::Box {
                            width: 0.6,
                            height: 0.6,
                            depth: 0.6,
                        },
                    },
                },
                GeometryNode {
                    id: 2,
                    kind: GeometryNodeKind::GroupOutput { input: 1 },
                },
            ],
        };
        s.geometry_graphs.insert("two_bevels".into(), box_graph);
        s.nodes[0].geometry_graph = Some("two_bevels".into());

        s.apply_geometry_graph("two_bevels").unwrap();
        assert_eq!(s.nodes[0].modifiers.len(), 2, "neither Bevel may be deleted");
        assert!(
            s.nodes[0].modifiers[0].enabled,
            "healthy Bevel at index 0 MUST remain enabled"
        );
        assert!(
            !s.nodes[0].modifiers[1].enabled,
            "only failing Bevel at index 1 should be disabled"
        );
    }

    #[test]
    fn pick_surface_uv_applies_material_uv_transform_and_stroke_interpolates_without_seam_streaks() {
        let mut s = crate::default_cube_scene();
        let id = s.nodes[0].id;
        // Pick default UV (identity transform)
        let (hit_id, uv_id) = s.pick_surface_uv(0.5, 0.5, 16.0 / 9.0).unwrap();
        assert_eq!(hit_id, id);

        // Apply scale=2.0, rotation=90°, offset=[0.25, 0.1] and verify pick_surface_uv matches PbrMaterial::transform_uv
        s.nodes[0].material.uv_scale = 2.0;
        s.nodes[0].material.uv_rotation_deg = 90.0;
        s.nodes[0].material.uv_offset = [0.25, 0.10];
        let expected = s.nodes[0].material.transform_uv(uv_id);
        let (_, uv_xf) = s.pick_surface_uv(0.5, 0.5, 16.0 / 9.0).unwrap();
        assert!((uv_xf[0] - expected[0]).abs() < 1e-4);
        assert!((uv_xf[1] - expected[1]).abs() < 1e-4);

        // Continuous stroke interpolation fills midpoint between two close UV samples
        let tid = paint_texture_stroke_on_node(
            &mut s,
            id,
            Some([0.20, 0.50]),
            [0.45, 0.50],
            0.04,
            [0.95, 0.05, 0.05, 1.0],
            1.0,
            Some(64),
        )
        .unwrap();
        let mid_px = ((32 * 64 + 21) * 4) as usize; // u ≈ 0.325, v = 0.5
        assert!(
            s.textures[tid as usize].rgba[mid_px] > 200
                && s.textures[tid as usize].rgba[mid_px + 1] < 60,
            "continuous stroke should paint midpoint pixel"
        );

        // Large UV jump across a seam (>= 0.35) must NOT paint a streak across the middle
        paint_texture_stroke_on_node(
            &mut s,
            id,
            Some([0.05, 0.15]),
            [0.95, 0.15],
            0.04,
            [0.05, 0.95, 0.05, 1.0],
            1.0,
            Some(64),
        )
        .unwrap();
        let seam_mid = ((10 * 64 + 32) * 4) as usize; // u = 0.5, v ≈ 0.15
        assert!(
            s.textures[tid as usize].rgba[seam_mid + 1] < 200
                || s.textures[tid as usize].rgba[seam_mid] > 100,
            "UV seam jump should not draw streak across midpoint"
        );
    }

    #[test]
    fn apply_geometry_graph_preserves_compatible_or_disabled_bevel_and_only_disables_incompatible() {
        // 1. Single-box geometry graph keeps compatible enabled Bevel active!
        let mut s = crate::default_cube_scene();
        let box_graph = GeometryGraph {
            nodes: vec![
                GeometryNode {
                    id: 1,
                    kind: GeometryNodeKind::Primitive {
                        primitive: ParametricPrimitive::Box {
                            width: 0.6,
                            height: 0.6,
                            depth: 0.6,
                        },
                    },
                },
                GeometryNode {
                    id: 2,
                    kind: GeometryNodeKind::GroupOutput { input: 1 },
                },
            ],
        };
        s.geometry_graphs.insert("box_only".into(), box_graph);
        s.nodes[0].geometry_graph = Some("box_only".into());
        s.apply_geometry_graph("box_only").unwrap();
        assert_eq!(s.nodes[0].modifiers.len(), 1);
        assert!(s.nodes[0].modifiers[0].enabled, "compatible Bevel stays enabled");

        // 2. Disabled Bevel is never deleted when applying an array geometry graph
        let arr_graph = GeometryGraph {
            nodes: vec![
                GeometryNode {
                    id: 1,
                    kind: GeometryNodeKind::Primitive {
                        primitive: ParametricPrimitive::Box {
                            width: 0.3,
                            height: 0.3,
                            depth: 0.3,
                        },
                    },
                },
                GeometryNode {
                    id: 2,
                    kind: GeometryNodeKind::Array {
                        input: 1,
                        axis: Axis::X,
                        count: 3,
                        offset: 0.4,
                    },
                },
                GeometryNode {
                    id: 3,
                    kind: GeometryNodeKind::GroupOutput { input: 2 },
                },
            ],
        };
        s.geometry_graphs.insert("arr".into(), arr_graph);
        s.nodes[0].geometry_graph = Some("arr".into());
        // Currently Bevel is enabled -> incompatible with 3-box array -> disabled in-place (NOT deleted!)
        s.apply_geometry_graph("arr").unwrap();
        assert_eq!(s.nodes[0].modifiers.len(), 1, "Bevel must remain in stack, not deleted");
        assert!(!s.nodes[0].modifiers[0].enabled, "incompatible Bevel should be disabled");
        assert_eq!(s.nodes[0].mesh.triangle_count(), 36);

        // Re-applying while Bevel is already disabled keeps it intact in stack
        s.apply_geometry_graph("arr").unwrap();
        assert_eq!(s.nodes[0].modifiers.len(), 1);
        assert!(!s.nodes[0].modifiers[0].enabled);

        // 3. Timeline::move_keyframe relocates keyframes and preserves interpolation
        let id = s.nodes[0].id;
        s.timeline
            .set_node_keyframe(id, 10, s.nodes[0].transform, crate::Interpolation::Step)
            .unwrap();
        assert!(s.timeline.move_keyframe("node", Some(id), 10, 42).unwrap());
        let track = &s.timeline.node_tracks[&id];
        assert_eq!(track.len(), 1);
        assert_eq!(track[0].frame, 42);
        assert_eq!(track[0].interpolation, crate::Interpolation::Step);
    }

    #[test]
    fn paint_texture_stroke_copies_shared_channel_textures_and_preserves_alpha() {
        let bind_slot = |mat: &mut crate::PbrMaterial, slot: usize, tid: u32| match slot {
            0 => mat.base_color_tex = Some(tid),
            1 => mat.normal_tex = Some(tid),
            2 => mat.metallic_roughness_tex = Some(tid),
            3 => mat.occlusion_tex = Some(tid),
            4 => mat.emissive_tex = Some(tid),
            _ => unreachable!(),
        };

        // 1. Parameterized COW across ALL 4 other texture slots on the SAME node
        for slot in 1..=4 {
            let mut s = crate::default_cube_scene();
            let node_id = s.nodes[0].id;
            let shared_tid = s.textures.len() as u32;
            s.textures.push(TextureImage {
                width: 16,
                height: 16,
                rgba: vec![128, 128, 255, 255].repeat(16 * 16),
            });
            s.nodes[0].material.base_color_tex = Some(shared_tid);
            bind_slot(&mut s.nodes[0].material, slot, shared_tid);
            let orig = s.textures[shared_tid as usize].rgba.clone();

            let painted_tid = paint_texture_stroke_on_node(
                &mut s, node_id, None, [0.5, 0.5], 0.2, [1.0, 0.0, 0.0, 1.0], 1.0, None,
            ).unwrap();
            assert_ne!(painted_tid, shared_tid, "same-node slot {slot} must trigger COW");
            assert_eq!(s.nodes[0].material.base_color_tex, Some(painted_tid));
            assert_eq!(s.textures[shared_tid as usize].rgba, orig, "same-node slot {slot} bytes must stay untouched");
        }

        // 2. Parameterized COW across ALL 5 texture slots on ANOTHER node
        for slot in 0..=4 {
            let mut s = crate::default_cube_scene();
            let node_id = s.nodes[0].id;
            let other_id = s.add_primitive(crate::PrimitiveKind::Cube);
            let shared_tid = s.textures.len() as u32;
            s.textures.push(TextureImage {
                width: 16,
                height: 16,
                rgba: vec![64, 128, 192, 255].repeat(16 * 16),
            });
            s.nodes[0].material.base_color_tex = Some(shared_tid);
            let other = s.nodes.iter_mut().find(|n| n.id == other_id).unwrap();
            bind_slot(&mut other.material, slot, shared_tid);
            let orig = s.textures[shared_tid as usize].rgba.clone();

            let painted_tid = paint_texture_stroke_on_node(
                &mut s, node_id, None, [0.5, 0.5], 0.2, [0.0, 1.0, 0.0, 1.0], 1.0, None,
            ).unwrap();
            assert_ne!(painted_tid, shared_tid, "other-node slot {slot} must trigger COW");
            assert_eq!(s.textures[shared_tid as usize].rgba, orig, "other-node slot {slot} bytes must stay untouched");
        }

        // 3. Parameterized COW across ALL 5 texture slots in `scene.shared_materials`
        for slot in 0..=4 {
            let mut s = crate::default_cube_scene();
            let node_id = s.nodes[0].id;
            let shared_tid = s.textures.len() as u32;
            s.textures.push(TextureImage {
                width: 16,
                height: 16,
                rgba: vec![90, 90, 90, 255].repeat(16 * 16),
            });
            s.nodes[0].material.base_color_tex = Some(shared_tid);
            let mut shared_mat = crate::PbrMaterial::default();
            bind_slot(&mut shared_mat, slot, shared_tid);
            s.shared_materials.insert(format!("shared_{slot}"), shared_mat);
            let orig = s.textures[shared_tid as usize].rgba.clone();

            let painted_tid = paint_texture_stroke_on_node(
                &mut s, node_id, None, [0.5, 0.5], 0.2, [0.0, 0.0, 1.0, 1.0], 1.0, None,
            ).unwrap();
            assert_ne!(painted_tid, shared_tid, "shared_materials slot {slot} must trigger COW");
            assert_eq!(s.textures[shared_tid as usize].rgba, orig, "shared_materials slot {slot} bytes must stay untouched");
        }

        // 4. Transparent (alpha=0) and semi-transparent (alpha=128) canvases composite via Porter-Duff source-over
        let mut s = crate::default_cube_scene();
        let node_id = s.nodes[0].id;
        let zero_tid = s.textures.len() as u32;
        s.textures.push(TextureImage {
            width: 32,
            height: 32,
            rgba: vec![0, 0, 0, 0].repeat(32 * 32),
        });
        s.nodes[0].material.base_color_tex = Some(zero_tid);
        paint_texture_stroke_on_node(
            &mut s, node_id, None, [0.5, 0.5], 0.25, [0.9, 0.2, 0.1, 0.5], 1.0, None,
        ).unwrap();
        let center_off = ((16 * 32 + 16) * 4) as usize;
        let zero_a = s.textures[zero_tid as usize].rgba[center_off + 3];
        assert!(zero_a > 80 && zero_a < 180, "alpha=0 canvas should composite ~128, got {zero_a}");
        assert_eq!(s.textures[zero_tid as usize].rgba[3], 0, "untouched corner must stay alpha=0");

        let semi_tid = s.textures.len() as u32;
        s.textures.push(TextureImage {
            width: 32,
            height: 32,
            rgba: vec![0, 0, 255, 128].repeat(32 * 32),
        });
        s.nodes[0].material.base_color_tex = Some(semi_tid);
        paint_texture_stroke_on_node(
            &mut s, node_id, None, [0.5, 0.5], 0.25, [1.0, 0.0, 0.0, 0.5], 1.0, None,
        ).unwrap();
        let semi_px = &s.textures[semi_tid as usize].rgba[center_off..center_off + 4];
        // Porter-Duff: a~0.5 over dst_a~0.5 -> out_a ~ 0.75 (~191), never slammed to 255; RGB blends red over blue
        assert!(semi_px[3] > 160 && semi_px[3] < 220, "semi-transparent canvas should composite ~191, got {}", semi_px[3]);
        assert!(semi_px[0] > 120 && semi_px[2] > 40, "RGB should blend source red over destination blue: {:?}", semi_px);
        assert_eq!(s.textures[semi_tid as usize].rgba[3], 128, "untouched corner must preserve original alpha=128");
    }
}

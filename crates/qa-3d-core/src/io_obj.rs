//! Wavefront `.obj` + `.mtl` importer & exporter with UVs, normals, groups, and PBR materials.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use glam::Vec3;

use crate::math::normalize_portable_path;
use crate::mesh::{MeshData, Vertex3D};
use crate::scene::{PbrMaterial, Scene3D};

/// Export all visible nodes in `scene` as a Wavefront `.obj` + sibling `.mtl` pair.
pub fn export_scene_obj_mtl(scene: &Scene3D, obj_path: &Path) -> Result<(String, String)> {
    let mtl_path = obj_path.with_extension("mtl");
    let mtl_name = mtl_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("scene.mtl");

    let mut obj = String::with_capacity(64 * 1024);
    let mut mtl = String::with_capacity(8 * 1024);
    let _ = writeln!(obj, "# QuickAgent 3D Studio Wavefront OBJ export");
    let _ = writeln!(obj, "mtllib {mtl_name}");
    let _ = writeln!(mtl, "# QuickAgent 3D Studio Material Library");

    let mut v_offset = 1usize;
    for (idx, node) in scene.nodes.iter().enumerate() {
        if !node.visible || node.mesh.indices.is_empty() {
            continue;
        }
        let mat_id = format!("mat_{idx}");
        let c = node.material.base_color;
        let shininess = ((1.0 - node.material.roughness.clamp(0.05, 1.0)).powi(2) * 256.0).max(4.0);
        let _ = writeln!(mtl, "\nnewmtl {mat_id}");
        let _ = writeln!(mtl, "Kd {:.4} {:.4} {:.4}", c[0], c[1], c[2]);
        let _ = writeln!(
            mtl,
            "Ks {:.4} {:.4} {:.4}",
            0.04 + node.material.metallic * 0.9,
            0.04 + node.material.metallic * 0.9,
            0.04 + node.material.metallic * 0.9
        );
        let _ = writeln!(mtl, "Ns {:.2}", shininess);
        let _ = writeln!(mtl, "d {:.4}", c[3]);
        if node.material.emissive.iter().any(|&e| e > 0.001) {
            let _ = writeln!(
                mtl,
                "Ke {:.4} {:.4} {:.4}",
                node.material.emissive[0], node.material.emissive[1], node.material.emissive[2]
            );
        }

        let safe_name: String = node
            .name
            .chars()
            .map(|ch| if ch.is_whitespace() { '_' } else { ch })
            .collect();
        let _ = writeln!(obj, "\no {safe_name}_{idx}");
        let _ = writeln!(obj, "usemtl {mat_id}");

        let model = node.transform.matrix();
        let normal_mat = model.inverse().transpose();
        for v in &node.mesh.vertices {
            let wp = model.transform_point3(Vec3::from_array(v.pos));
            let wn = normal_mat
                .transform_vector3(Vec3::from_array(v.normal))
                .normalize_or_zero();
            let _ = writeln!(obj, "v {:.5} {:.5} {:.5}", wp.x, wp.y, wp.z);
            let _ = writeln!(obj, "vt {:.5} {:.5}", v.uv[0], 1.0 - v.uv[1]);
            let _ = writeln!(obj, "vn {:.5} {:.5} {:.5}", wn.x, wn.y, wn.z);
        }
        for tri in node.mesh.indices.chunks_exact(3) {
            let a = v_offset + tri[0] as usize;
            let b = v_offset + tri[1] as usize;
            let c = v_offset + tri[2] as usize;
            let _ = writeln!(obj, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
        }
        v_offset += node.mesh.vertices.len();
    }

    if let Some(parent) = obj_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(obj_path, obj.as_bytes())
        .with_context(|| format!("failed to write OBJ: {}", normalize_portable_path(obj_path)))?;
    std::fs::write(&mtl_path, mtl.as_bytes())
        .with_context(|| format!("failed to write MTL: {}", normalize_portable_path(&mtl_path)))?;
    Ok((
        normalize_portable_path(obj_path),
        normalize_portable_path(&mtl_path),
    ))
}

/// Import one or more named `(name, MeshData, PbrMaterial)` objects from a Wavefront `.obj`
/// (automatically reading sibling `.mtl` diffuse/roughness/emissive if referenced).
pub fn import_obj_meshes(obj_path: &Path) -> Result<Vec<(String, MeshData, PbrMaterial)>> {
    let raw = std::fs::read_to_string(obj_path)
        .with_context(|| format!("无法读取 OBJ 文件：{}", normalize_portable_path(obj_path)))?;

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut mtls: HashMap<String, PbrMaterial> = HashMap::new();

    struct GroupAcc {
        name: String,
        mat_name: Option<String>,
        vertices: Vec<Vertex3D>,
        indices: Vec<u32>,
    }

    let mut groups: Vec<GroupAcc> = Vec::new();
    let mut cur_name = obj_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ImportedOBJ")
        .to_owned();
    let mut cur_mat: Option<String> = None;

    let ensure_group = |groups: &mut Vec<GroupAcc>, name: &str, mat: &Option<String>| -> usize {
        if let Some(last) = groups.last()
            && last.name == name
            && &last.mat_name == mat
        {
            return groups.len() - 1;
        }
        groups.push(GroupAcc {
            name: name.to_owned(),
            mat_name: mat.clone(),
            vertices: Vec::new(),
            indices: Vec::new(),
        });
        groups.len() - 1
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(cmd) = parts.next() else {
            continue;
        };
        match cmd {
            "mtllib" => {
                let rel = trimmed.strip_prefix("mtllib").unwrap_or("").trim();
                if !rel.is_empty()
                    && let Some(parent) = obj_path.parent()
                {
                    let mtl_p = parent.join(rel);
                    if mtl_p.is_file()
                        && let Ok(mtl_txt) = std::fs::read_to_string(&mtl_p)
                    {
                        parse_mtl(&mtl_txt, &mut mtls);
                    }
                }
            }
            "o" | "g" => {
                let n = trimmed[cmd.len()..].trim();
                if !n.is_empty() {
                    cur_name = n.to_owned();
                }
            }
            "usemtl" => {
                let m = trimmed.strip_prefix("usemtl").unwrap_or("").trim();
                cur_mat = if m.is_empty() { None } else { Some(m.to_owned()) };
            }
            "v" => {
                let x = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let y = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let z = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                positions.push([x, y, z]);
            }
            "vt" => {
                let u = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let v = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                uvs.push([u, 1.0 - v]);
            }
            "vn" => {
                let x = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let y = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0);
                let z = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                normals.push([x, y, z]);
            }
            "f" => {
                let toks: Vec<&str> = parts.collect();
                if toks.len() < 3 {
                    continue;
                }
                let gi = ensure_group(&mut groups, &cur_name, &cur_mat);
                let grp = &mut groups[gi];

                let mut face_verts = Vec::with_capacity(toks.len());
                for tok in &toks {
                    let mut segs = tok.split('/');
                    let vi = parse_obj_index(segs.next(), positions.len());
                    let vti = parse_obj_index(segs.next(), uvs.len());
                    let vni = parse_obj_index(segs.next(), normals.len());
                    let Some(p_idx) = vi else {
                        continue;
                    };
                    let pos = positions[p_idx];
                    let uv = vti.map(|i| uvs[i]).unwrap_or([0.0, 0.0]);
                    let norm = vni.map(|i| normals[i]).unwrap_or([0.0, 0.0, 0.0]);
                    face_verts.push((pos, norm, uv, vni.is_some()));
                }
                if face_verts.len() < 3 {
                    continue;
                }
                // Fan-triangulate polygons (triangles, quads, ngons)
                for i in 1..(face_verts.len() - 1) {
                    let v0 = face_verts[0];
                    let v1 = face_verts[i];
                    let v2 = face_verts[i + 1];
                    let fallback_n = (Vec3::from_array(v1.0) - Vec3::from_array(v0.0))
                        .cross(Vec3::from_array(v2.0) - Vec3::from_array(v0.0))
                        .normalize_or_zero();
                    let fn_arr = if fallback_n.length_squared() > 1e-6 {
                        fallback_n.to_array()
                    } else {
                        [0.0, 1.0, 0.0]
                    };
                    let base = grp.vertices.len() as u32;
                    for (pos, norm, uv, has_n) in [v0, v1, v2] {
                        grp.vertices
                            .push(Vertex3D::new(pos, if has_n { norm } else { fn_arr }, uv));
                    }
                    grp.indices.extend_from_slice(&[base, base + 1, base + 2]);
                }
            }
            _ => {}
        }
    }

    let mut out = Vec::new();
    for g in groups {
        if g.indices.is_empty() {
            continue;
        }
        let mat = g
            .mat_name
            .as_deref()
            .and_then(|m| mtls.get(m).copied())
            .unwrap_or_default();
        out.push((g.name, MeshData::from_parts(g.vertices, g.indices), mat));
    }
    if out.is_empty() {
        bail!("OBJ 文件中未解析到有效三角面片");
    }
    Ok(out)
}

fn parse_obj_index(raw: Option<&str>, len: usize) -> Option<usize> {
    let s = raw?.trim();
    if s.is_empty() || len == 0 {
        return None;
    }
    let idx = s.parse::<isize>().ok()?;
    if idx > 0 {
        let u = (idx - 1) as usize;
        (u < len).then_some(u)
    } else if idx < 0 {
        let u = len as isize + idx;
        (u >= 0 && (u as usize) < len).then_some(u as usize)
    } else {
        None
    }
}

fn parse_mtl(raw: &str, out: &mut HashMap<String, PbrMaterial>) {
    let mut cur: Option<String> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(cmd) = parts.next() else {
            continue;
        };
        match cmd {
            "newmtl" => {
                let name = trimmed.strip_prefix("newmtl").unwrap_or("").trim().to_owned();
                if !name.is_empty() {
                    out.entry(name.clone()).or_default();
                    cur = Some(name);
                }
            }
            "Kd" => {
                if let Some(ref key) = cur
                    && let Some(mat) = out.get_mut(key)
                {
                    let r = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
                    let g = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
                    let b = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
                    mat.base_color = [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), mat.base_color[3]];
                }
            }
            "Ns" => {
                if let Some(ref key) = cur
                    && let Some(mat) = out.get_mut(key)
                    && let Some(ns) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    mat.roughness = (1.0 - (ns.clamp(1.0, 512.0) / 512.0).sqrt()).clamp(0.08, 0.96);
                }
            }
            "d" => {
                if let Some(ref key) = cur
                    && let Some(mat) = out.get_mut(key)
                    && let Some(d) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    mat.base_color[3] = d.clamp(0.05, 1.0);
                }
            }
            "Ke" => {
                if let Some(ref key) = cur
                    && let Some(mat) = out.get_mut(key)
                {
                    let r = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    let g = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    let b = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    mat.emissive = [r.max(0.0), g.max(0.0), b.max(0.0)];
                }
            }
            _ => {}
        }
    }
}

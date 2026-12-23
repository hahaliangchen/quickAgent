//! Pure-Rust glTF 2.0 binary (`.glb`) importer & exporter (zero external crate dependencies).
//!
//! Exports valid glTF 2.0 `.glb` files with baked world-space positions, normals, UVs, uint32
//! indices, and `pbrMetallicRoughness` materials (directly openable in Blender, Windows 3D Viewer,
//! Godot, Unity, and Three.js). Imports standard `.glb` binary assets into QuickAgent 3D Studio.

use std::path::Path;

use anyhow::{Context, Result, bail};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};

use crate::math::normalize_portable_path;
use crate::mesh::{MeshData, Vertex3D};
use crate::scene::{PbrMaterial, Scene3D, TextureImage};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

/// Export all visible nodes in `scene` as a standard glTF 2.0 binary (`.glb`) file.
pub fn export_scene_glb(scene: &Scene3D, glb_path: &Path) -> Result<String> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut root_nodes: Vec<usize> = Vec::new();

    let push_bytes = |bin: &mut Vec<u8>, bytes: &[u8]| -> (usize, usize) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(bytes);
        (off, bytes.len())
    };

    for node in &scene.nodes {
        if !node.visible || node.mesh.indices.is_empty() || node.mesh.vertices.is_empty() {
            continue;
        }
        let model = node.transform.matrix();
        let normal_mat = model.inverse().transpose();

        let mut pos_bytes = Vec::with_capacity(node.mesh.vertices.len() * 12);
        let mut norm_bytes = Vec::with_capacity(node.mesh.vertices.len() * 12);
        let mut uv_bytes = Vec::with_capacity(node.mesh.vertices.len() * 8);
        let mut min_p = Vec3::splat(f32::INFINITY);
        let mut max_p = Vec3::splat(f32::NEG_INFINITY);

        for v in &node.mesh.vertices {
            let p = model.transform_point3(Vec3::from_array(v.pos));
            min_p = min_p.min(p);
            max_p = max_p.max(p);
            let n = normal_mat
                .transform_vector3(Vec3::from_array(v.normal))
                .normalize_or_zero();
            let n = if n.length_squared() > 1e-6 { n } else { Vec3::Y };
            for f in p.to_array() {
                pos_bytes.extend_from_slice(&f.to_le_bytes());
            }
            for f in n.to_array() {
                norm_bytes.extend_from_slice(&f.to_le_bytes());
            }
            for f in v.uv {
                uv_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mut idx_bytes = Vec::with_capacity(node.mesh.indices.len() * 4);
        for &i in &node.mesh.indices {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }

        let (p_off, p_len) = push_bytes(&mut bin, &pos_bytes);
        let p_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": p_off, "byteLength": p_len, "target": 34962 }));
        let p_acc = accessors.len();
        accessors.push(json!({
            "bufferView": p_bv,
            "componentType": 5126,
            "count": node.mesh.vertices.len(),
            "type": "VEC3",
            "min": [min_p.x, min_p.y, min_p.z],
            "max": [max_p.x, max_p.y, max_p.z],
        }));

        let (n_off, n_len) = push_bytes(&mut bin, &norm_bytes);
        let n_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": n_off, "byteLength": n_len, "target": 34962 }));
        let n_acc = accessors.len();
        accessors.push(json!({
            "bufferView": n_bv,
            "componentType": 5126,
            "count": node.mesh.vertices.len(),
            "type": "VEC3",
        }));

        let (u_off, u_len) = push_bytes(&mut bin, &uv_bytes);
        let u_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": u_off, "byteLength": u_len, "target": 34962 }));
        let u_acc = accessors.len();
        accessors.push(json!({
            "bufferView": u_bv,
            "componentType": 5126,
            "count": node.mesh.vertices.len(),
            "type": "VEC2",
        }));

        let (i_off, i_len) = push_bytes(&mut bin, &idx_bytes);
        let i_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": i_off, "byteLength": i_len, "target": 34963 }));
        let i_acc = accessors.len();
        accessors.push(json!({
            "bufferView": i_bv,
            "componentType": 5125,
            "count": node.mesh.indices.len(),
            "type": "SCALAR",
        }));

        let mat_idx = materials.len();
        let m = node.material;
        materials.push(json!({
            "name": format!("mat_{mat_idx}"),
            "pbrMetallicRoughness": {
                "baseColorFactor": m.base_color,
                "metallicFactor": m.metallic,
                "roughnessFactor": m.roughness,
            },
            "emissiveFactor": m.emissive,
            "doubleSided": true,
        }));

        let mesh_idx = meshes.len();
        meshes.push(json!({
            "name": node.name,
            "primitives": [{
                "attributes": {
                    "POSITION": p_acc,
                    "NORMAL": n_acc,
                    "TEXCOORD_0": u_acc,
                },
                "indices": i_acc,
                "material": mat_idx,
            }]
        }));

        let node_idx = nodes.len();
        nodes.push(json!({ "name": node.name, "mesh": mesh_idx }));
        root_nodes.push(node_idx);
    }

    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let doc = json!({
        "asset": { "version": "2.0", "generator": "QuickAgent 3D Studio" },
        "scene": 0,
        "scenes": [{ "name": scene.title, "nodes": root_nodes }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    let mut json_bytes = serde_json::to_vec(&doc)?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&GLB_VERSION.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    out.extend_from_slice(&bin);

    if let Some(parent) = glb_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(glb_path, &out)
        .with_context(|| format!("failed to write GLB: {}", normalize_portable_path(glb_path)))?;
    Ok(normalize_portable_path(glb_path))
}

/// Import all mesh primitives from a standard glTF 2.0 binary (`.glb`) file (discarding textures).
pub fn import_glb_meshes(glb_path: &Path) -> Result<Vec<(String, MeshData, PbrMaterial)>> {
    Ok(import_glb_scene_assets(glb_path)?.0)
}

/// Import all mesh primitives AND embedded baseColor image textures from a standard glTF 2.0 `.glb`.
pub fn import_glb_scene_assets(
    glb_path: &Path,
) -> Result<(Vec<(String, MeshData, PbrMaterial)>, Vec<TextureImage>)> {
    let data = std::fs::read(glb_path)
        .with_context(|| format!("无法读取 GLB 文件：{}", normalize_portable_path(glb_path)))?;
    if data.len() < 20 {
        bail!("无效的 GLB 文件（长度不足）");
    }
    let magic = u32::from_le_bytes(data[0..4].try_into().unwrap());
    let ver = u32::from_le_bytes(data[4..8].try_into().unwrap());
    if magic != GLB_MAGIC || ver != GLB_VERSION {
        bail!("仅支持标准 glTF 2.0 二进制 (.glb) 文件");
    }

    let mut pos = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: Option<&[u8]> = None;
    while pos + 8 <= data.len() {
        let len = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap());
        pos += 8;
        if pos + len > data.len() {
            break;
        }
        match kind {
            CHUNK_JSON => json_slice = Some(&data[pos..pos + len]),
            CHUNK_BIN => bin_slice = Some(&data[pos..pos + len]),
            _ => {}
        }
        pos += len;
    }

    let doc: Value = serde_json::from_slice(
        json_slice.ok_or_else(|| anyhow::anyhow!("GLB 缺少 JSON 区块"))?,
    )?;
    let bin = bin_slice.unwrap_or(&[]);
    let buffer_views = doc["bufferViews"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let accessors = doc["accessors"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let meshes = doc["meshes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let materials = doc["materials"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let nodes = doc["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let textures_json = doc["textures"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let images_json = doc["images"].as_array().map(Vec::as_slice).unwrap_or(&[]);

    // Decode embedded PNG/JPEG/WebP images referenced by glTF textures
    let mut decoded_images: Vec<Option<u32>> = vec![None; images_json.len()];
    let mut out_textures: Vec<TextureImage> = Vec::new();
    for (img_idx, img_val) in images_json.iter().enumerate() {
        if let Some(bv_idx) = img_val["bufferView"].as_u64().map(|v| v as usize)
            && let Some(bv) = buffer_views.get(bv_idx)
        {
            let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
            let len = bv["byteLength"].as_u64().unwrap_or(0) as usize;
            if off + len <= bin.len()
                && let Ok(dyn_img) = image::load_from_memory(&bin[off..off + len])
            {
                let rgba_img = if dyn_img.width() > 2048 || dyn_img.height() > 2048 {
                    dyn_img
                        .resize(2048, 2048, image::imageops::FilterType::Triangle)
                        .to_rgba8()
                } else {
                    dyn_img.to_rgba8()
                };
                let slot = out_textures.len() as u32;
                out_textures.push(TextureImage {
                    width: rgba_img.width(),
                    height: rgba_img.height(),
                    rgba: rgba_img.into_raw(),
                });
                decoded_images[img_idx] = Some(slot);
            }
        }
    }
    let resolve_tex_slot = |tex_idx: usize| -> Option<u32> {
        let src_img = textures_json.get(tex_idx)?["source"].as_u64()? as usize;
        decoded_images.get(src_img).copied().flatten()
    };

    // Compute world transforms for every node
    let mut world_mats = vec![Mat4::IDENTITY; nodes.len()];
    let mut has_parent = vec![false; nodes.len()];
    for n in nodes {
        if let Some(children) = n["children"].as_array() {
            for c in children {
                if let Some(ci) = c.as_u64().map(|v| v as usize)
                    && ci < has_parent.len()
                {
                    has_parent[ci] = true;
                }
            }
        }
    }
    fn walk_node(nodes: &[Value], idx: usize, parent_mat: Mat4, out: &mut [Mat4]) {
        if idx >= nodes.len() {
            return;
        }
        let local = node_local_matrix(&nodes[idx]);
        let world = parent_mat * local;
        out[idx] = world;
        if let Some(children) = nodes[idx]["children"].as_array() {
            for c in children {
                if let Some(ci) = c.as_u64().map(|v| v as usize) {
                    walk_node(nodes, ci, world, out);
                }
            }
        }
    }
    for i in 0..nodes.len() {
        if !has_parent[i] {
            walk_node(nodes, i, Mat4::IDENTITY, &mut world_mats);
        }
    }

    let mut out = Vec::new();
    let fallback_stem = glb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ImportedGLB")
        .to_owned();

    let mut emit_mesh = |mesh_idx: usize, node_name: &str, world: Mat4| {
        let Some(mesh_val) = meshes.get(mesh_idx) else {
            return;
        };
        let Some(prims) = mesh_val["primitives"].as_array() else {
            return;
        };
        let normal_mat = world.inverse().transpose();
        for (pi, prim) in prims.iter().enumerate() {
            let Some(pos_acc) = prim["attributes"]["POSITION"].as_u64().map(|v| v as usize) else {
                continue;
            };
            let positions = read_vec3_accessor(accessors, buffer_views, bin, pos_acc);
            if positions.is_empty() {
                continue;
            }
            let normals = prim["attributes"]["NORMAL"]
                .as_u64()
                .map(|i| read_vec3_accessor(accessors, buffer_views, bin, i as usize))
                .unwrap_or_default();
            let uvs = prim["attributes"]["TEXCOORD_0"]
                .as_u64()
                .map(|i| read_vec2_accessor(accessors, buffer_views, bin, i as usize))
                .unwrap_or_default();
            let indices = if let Some(ia) = prim["indices"].as_u64() {
                read_indices_accessor(accessors, buffer_views, bin, ia as usize)
            } else {
                (0..positions.len() as u32).collect()
            };
            if indices.len() < 3 {
                continue;
            }

            let mut verts = Vec::with_capacity(positions.len());
            for (vi, &p) in positions.iter().enumerate() {
                let wp = world.transform_point3(Vec3::from_array(p));
                let wn = normals
                    .get(vi)
                    .map(|&n| normal_mat.transform_vector3(Vec3::from_array(n)).normalize_or_zero())
                    .filter(|v| v.length_squared() > 1e-6)
                    .unwrap_or(Vec3::Y);
                let uv = uvs.get(vi).copied().unwrap_or([0.0, 0.0]);
                verts.push(Vertex3D::new(wp.to_array(), wn.to_array(), uv));
            }
            // Compute flat face normals if source GLB had no NORMAL attribute
            if normals.is_empty() {
                let mut flat_verts = Vec::with_capacity(indices.len());
                let mut flat_idx = Vec::with_capacity(indices.len());
                for tri in indices.chunks_exact(3) {
                    let a = verts[tri[0] as usize];
                    let b = verts[tri[1] as usize];
                    let c = verts[tri[2] as usize];
                    let n = (Vec3::from_array(b.pos) - Vec3::from_array(a.pos))
                        .cross(Vec3::from_array(c.pos) - Vec3::from_array(a.pos))
                        .normalize_or_zero();
                    let n_arr = if n.length_squared() > 1e-6 { n.to_array() } else { [0.0, 1.0, 0.0] };
                    let base = flat_verts.len() as u32;
                    for mut v in [a, b, c] {
                        v.normal = n_arr;
                        flat_verts.push(v);
                    }
                    flat_idx.extend_from_slice(&[base, base + 1, base + 2]);
                }
                verts = flat_verts;
                let mat = parse_glb_material(
                materials,
                prim["material"].as_u64().map(|v| v as usize),
                &resolve_tex_slot,
            );
                let label = if prims.len() > 1 {
                    format!("{node_name}_{pi}")
                } else {
                    node_name.to_owned()
                };
                out.push((label, MeshData::from_parts(verts, flat_idx), mat));
                continue;
            }

            let mat = parse_glb_material(
                materials,
                prim["material"].as_u64().map(|v| v as usize),
                &resolve_tex_slot,
            );
            let label = if prims.len() > 1 {
                format!("{node_name}_{pi}")
            } else {
                node_name.to_owned()
            };
            out.push((label, MeshData::from_parts(verts, indices), mat));
        }
    };

    if !nodes.is_empty() {
        for (ni, n) in nodes.iter().enumerate() {
            if let Some(mi) = n["mesh"].as_u64().map(|v| v as usize) {
                let name = n["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&fallback_stem);
                emit_mesh(mi, name, world_mats[ni]);
            }
        }
    } else {
        for mi in 0..meshes.len() {
            emit_mesh(mi, &fallback_stem, Mat4::IDENTITY);
        }
    }

    if out.is_empty() {
        bail!("GLB 文件中未找到可导入的三角网格");
    }
    Ok((out, out_textures))
}

fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(arr) = node["matrix"].as_array()
        && arr.len() == 16
    {
        let mut m = [0.0f32; 16];
        for (i, v) in arr.iter().enumerate() {
            m[i] = v.as_f64().unwrap_or(0.0) as f32;
        }
        return Mat4::from_cols_array(&m);
    }
    let t = node["translation"]
        .as_array()
        .filter(|a| a.len() == 3)
        .map(|a| {
            Vec3::new(
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
            )
        })
        .unwrap_or(Vec3::ZERO);
    let r = node["rotation"]
        .as_array()
        .filter(|a| a.len() == 4)
        .map(|a| {
            Quat::from_xyzw(
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
                a[3].as_f64().unwrap_or(1.0) as f32,
            )
        })
        .unwrap_or(Quat::IDENTITY);
    let s = node["scale"]
        .as_array()
        .filter(|a| a.len() == 3)
        .map(|a| {
            Vec3::new(
                a[0].as_f64().unwrap_or(1.0) as f32,
                a[1].as_f64().unwrap_or(1.0) as f32,
                a[2].as_f64().unwrap_or(1.0) as f32,
            )
        })
        .unwrap_or(Vec3::ONE);
    Mat4::from_scale_rotation_translation(s, r, t)
}

fn parse_glb_material(
    materials: &[Value],
    idx: Option<usize>,
    resolve_tex: &dyn Fn(usize) -> Option<u32>,
) -> PbrMaterial {
    let Some(m) = idx.and_then(|i| materials.get(i)) else {
        return PbrMaterial::default();
    };
    let pbr = &m["pbrMetallicRoughness"];
    let mut base = [0.78f32, 0.78, 0.80, 1.0];
    if let Some(arr) = pbr["baseColorFactor"].as_array()
        && arr.len() >= 3
    {
        base[0] = arr[0].as_f64().unwrap_or(0.78) as f32;
        base[1] = arr[1].as_f64().unwrap_or(0.78) as f32;
        base[2] = arr[2].as_f64().unwrap_or(0.80) as f32;
        if let Some(a) = arr.get(3).and_then(Value::as_f64) {
            base[3] = a as f32;
        }
    }
    let metallic = pbr["metallicFactor"].as_f64().unwrap_or(0.0) as f32;
    let roughness = pbr["roughnessFactor"].as_f64().unwrap_or(0.55) as f32;
    let base_color_tex = pbr["baseColorTexture"]["index"]
        .as_u64()
        .and_then(|ti| resolve_tex(ti as usize));
    let mut emissive = [0.0f32; 3];
    if let Some(arr) = m["emissiveFactor"].as_array()
        && arr.len() == 3
    {
        emissive[0] = arr[0].as_f64().unwrap_or(0.0) as f32;
        emissive[1] = arr[1].as_f64().unwrap_or(0.0) as f32;
        emissive[2] = arr[2].as_f64().unwrap_or(0.0) as f32;
    }
    PbrMaterial {
        base_color: base,
        metallic: metallic.clamp(0.0, 1.0),
        roughness: roughness.clamp(0.04, 1.0),
        emissive,
        base_color_tex,
        ..PbrMaterial::default()
    }
}

fn accessor_slice<'a>(
    accessors: &[Value],
    bvs: &[Value],
    bin: &'a [u8],
    idx: usize,
) -> Option<(&'a [u8], usize, usize, u64)> {
    let acc = accessors.get(idx)?;
    let bv_idx = acc["bufferView"].as_u64()? as usize;
    let bv = bvs.get(bv_idx)?;
    let count = acc["count"].as_u64()? as usize;
    let comp = acc["componentType"].as_u64()?;
    let bv_off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
    let acc_off = acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = bv["byteStride"].as_u64().unwrap_or(0) as usize;
    let start = bv_off + acc_off;
    if start >= bin.len() {
        return None;
    }
    Some((&bin[start..], count, stride, comp))
}

fn read_vec3_accessor(accessors: &[Value], bvs: &[Value], bin: &[u8], idx: usize) -> Vec<[f32; 3]> {
    let Some((slice, count, stride, comp)) = accessor_slice(accessors, bvs, bin, idx) else {
        return Vec::new();
    };
    if comp != 5126 {
        return Vec::new();
    }
    let step = stride.max(12);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * step;
        if o + 12 > slice.len() {
            break;
        }
        let x = f32::from_le_bytes(slice[o..o + 4].try_into().unwrap());
        let y = f32::from_le_bytes(slice[o + 4..o + 8].try_into().unwrap());
        let z = f32::from_le_bytes(slice[o + 8..o + 12].try_into().unwrap());
        out.push([x, y, z]);
    }
    out
}

fn read_vec2_accessor(accessors: &[Value], bvs: &[Value], bin: &[u8], idx: usize) -> Vec<[f32; 2]> {
    let Some((slice, count, stride, comp)) = accessor_slice(accessors, bvs, bin, idx) else {
        return Vec::new();
    };
    if comp != 5126 {
        return Vec::new();
    }
    let step = stride.max(8);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * step;
        if o + 8 > slice.len() {
            break;
        }
        let u = f32::from_le_bytes(slice[o..o + 4].try_into().unwrap());
        let v = f32::from_le_bytes(slice[o + 4..o + 8].try_into().unwrap());
        out.push([u, v]);
    }
    out
}

fn read_indices_accessor(accessors: &[Value], bvs: &[Value], bin: &[u8], idx: usize) -> Vec<u32> {
    let Some((slice, count, stride, comp)) = accessor_slice(accessors, bvs, bin, idx) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(count);
    match comp {
        5125 => {
            let step = stride.max(4);
            for i in 0..count {
                let o = i * step;
                if o + 4 > slice.len() {
                    break;
                }
                out.push(u32::from_le_bytes(slice[o..o + 4].try_into().unwrap()));
            }
        }
        5123 => {
            let step = stride.max(2);
            for i in 0..count {
                let o = i * step;
                if o + 2 > slice.len() {
                    break;
                }
                out.push(u16::from_le_bytes(slice[o..o + 2].try_into().unwrap()) as u32);
            }
        }
        5121 => {
            let step = stride.max(1);
            for i in 0..count {
                let o = i * step;
                if o >= slice.len() {
                    break;
                }
                out.push(slice[o] as u32);
            }
        }
        _ => {}
    }
    out
}

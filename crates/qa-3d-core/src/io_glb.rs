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

fn linear_to_srgb(v: f32) -> f32 {
    if v >= 1.0 { 1.0 } else if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Export all visible nodes in `scene` as a standard glTF 2.0 binary file.
pub fn export_scene_glb(scene: &Scene3D, glb_path: &Path) -> Result<String> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut root_nodes: Vec<usize> = Vec::new();
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut exported = std::collections::HashMap::<u32, usize>::new();
    let mut uses_emissive_strength = false;

    let push_bytes = |bin: &mut Vec<u8>, bytes: &[u8]| -> (usize, usize) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(bytes);
        (off, bytes.len())
    };

    for node in scene.visible_meshes() {
        if node.mesh.indices.is_empty() || node.mesh.vertices.is_empty() {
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
        let mut base = m.base_color.map(|v| v.clamp(0.0, 1.0));
        for c in &mut base[..3] {
            *c = srgb_to_linear(*c);
        }
        let strength = m.emissive.into_iter().fold(1.0_f32, f32::max);
        let mut mat = json!({
            "name": format!("mat_{mat_idx}"),
            "pbrMetallicRoughness": {
                "baseColorFactor": base,
                "metallicFactor": m.metallic.clamp(0.0, 1.0),
                "roughnessFactor": m.roughness.clamp(0.0, 1.0),
            },
            "emissiveFactor": m.emissive.map(|v| v.max(0.0) / strength),
            "doubleSided": true,
        });
        if strength > 1.0 {
            uses_emissive_strength = true;
            mat["extensions"]["KHR_materials_emissive_strength"] = json!({"emissiveStrength": strength});
        }
        if m.alpha_cutoff > 0.0 {
            mat["alphaMode"] = json!("MASK");
            mat["alphaCutoff"] = json!(m.alpha_cutoff.clamp(0.01, 0.99));
        } else if base[3] < 1.0 {
            mat["alphaMode"] = json!("BLEND");
        }
        // Reuse one PNG and texture per scene slot, including packed ORM images.
        let mut texture = |slot: Option<u32>| -> Result<Option<usize>> {
            use image::ImageEncoder;
            let Some(slot) = slot else { return Ok(None) };
            if let Some(&index) = exported.get(&slot) {
                return Ok(Some(index));
            }
            let Some(img) = scene.textures.get(slot as usize) else { return Ok(None) };
            let size = (img.width as usize).checked_mul(img.height as usize)
                .and_then(|n| n.checked_mul(4));
            if img.rgba.is_empty() || size != Some(img.rgba.len()) {
                return Ok(None);
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png).write_image(
                &img.rgba, img.width, img.height, image::ExtendedColorType::Rgba8,
            )?;
            let (offset, len) = push_bytes(&mut bin, &png);
            let index = textures.len();
            textures.push(json!({"source": images.len()}));
            images.push(json!({"bufferView": buffer_views.len(), "mimeType": "image/png"}));
            buffer_views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": len}));
            exported.insert(slot, index);
            Ok(Some(index))
        };
        let pbr = &mut mat["pbrMetallicRoughness"];
        if let Some(i) = texture(m.base_color_tex)? {
            pbr["baseColorTexture"] = json!({"index": i});
        }
        if let Some(i) = texture(m.metallic_roughness_tex)? {
            pbr["metallicRoughnessTexture"] = json!({"index": i});
        }
        if let Some(i) = texture(m.normal_tex)? {
            mat["normalTexture"] = json!({"index": i, "scale": m.normal_scale});
        }
        if let Some(i) = texture(m.occlusion_tex)? {
            mat["occlusionTexture"] = json!({"index": i, "strength": m.occlusion_strength.clamp(0.0, 1.0)});
        }
        if let Some(i) = texture(m.emissive_tex)? {
            mat["emissiveTexture"] = json!({"index": i});
        }
        materials.push(mat);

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

    let mut doc = json!({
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
    if !images.is_empty() {
        doc["images"] = Value::Array(images);
        doc["textures"] = Value::Array(textures);
    }
    if uses_emissive_strength {
        doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
    }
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
    let (mut meshes, _) = import_glb_scene_assets(glb_path)?;
    for (_, _, material) in &mut meshes {
        material.relocate_textures(0, 0);
    }
    Ok(meshes)
}

/// Import all mesh primitives and embedded PBR images from a glTF 2.0 binary file.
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
    if let Some(req_exts) = doc["extensionsRequired"].as_array()
        && req_exts
            .iter()
            .any(|v| v.as_str() == Some("KHR_draco_mesh_compression"))
    {
        bail!("该 GLB 使用了 Draco 网格压缩 (KHR_draco_mesh_compression)，请先在 Blender / gltf-transform 中解压后重新导入");
    }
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
            if bv["buffer"].as_u64().unwrap_or(0) == 0
                && off.checked_add(len).is_some_and(|end| end <= bin.len())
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
            let raw_tangents = prim["attributes"]["TANGENT"]
                .as_u64()
                .map(|i| read_vec4_accessor(accessors, buffer_views, bin, i as usize))
                .unwrap_or_default();
            let uvs = prim["attributes"]["TEXCOORD_0"]
                .as_u64()
                .map(|i| read_vec2_accessor(accessors, buffer_views, bin, i as usize))
                .unwrap_or_default();
            let uv1s = prim["attributes"]["TEXCOORD_1"]
                .as_u64()
                .map(|i| read_vec2_accessor(accessors, buffer_views, bin, i as usize))
                .unwrap_or_default();
            let mut indices = if let Some(ia) = prim["indices"].as_u64() {
                read_indices_accessor(accessors, buffer_views, bin, ia as usize)
            } else {
                (0..positions.len() as u32).collect()
            };
            if indices.len() < 3 || indices.iter().any(|&i| i as usize >= positions.len()) {
                continue;
            }

            let det_sign = if world.determinant() < 0.0 { -1.0 } else { 1.0 };
            let mut verts = Vec::with_capacity(positions.len());
            let mut out_tangents = if raw_tangents.len() == positions.len() {
                Vec::with_capacity(positions.len())
            } else {
                Vec::new()
            };
            for (vi, &p) in positions.iter().enumerate() {
                let wp = world.transform_point3(Vec3::from_array(p));
                let wn = normals
                    .get(vi)
                    .map(|&n| normal_mat.transform_vector3(Vec3::from_array(n)).normalize_or_zero())
                    .filter(|v| v.length_squared() > 1e-6)
                    .unwrap_or(Vec3::Y);
                let uv = uvs.get(vi).copied().unwrap_or([0.0, 0.0]);
                verts.push(Vertex3D::new(wp.to_array(), wn.to_array(), uv));
                if raw_tangents.len() == positions.len() {
                    let rt = raw_tangents[vi];
                    let wt = world.transform_vector3(Vec3::new(rt[0], rt[1], rt[2])).normalize_or_zero();
                    let w = if rt[3] < 0.0 { -1.0 } else { 1.0 } * det_sign;
                    if wt.length_squared() > 1e-6 {
                        out_tangents.push([wt.x, wt.y, wt.z, w]);
                    } else {
                        out_tangents.push([0.0, 0.0, 0.0, 0.0]);
                    }
                }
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
                indices = flat_idx;
                out_tangents.clear();
            }

            let mat = parse_glb_material(
                materials,
                prim["material"].as_u64().map(|v| v as usize),
                &|i| (uvs.len() == positions.len() || uv1s.len() == positions.len()).then(|| resolve_tex_slot(i)).flatten(),
            );
            let label = if prims.len() > 1 {
                format!("{node_name}_{pi}")
            } else {
                node_name.to_owned()
            };
            let mut mesh_data = MeshData::from_parts(verts, indices);
            if uv1s.len() == mesh_data.vertices.len() {
                mesh_data.uv1 = uv1s;
            }
            if out_tangents.len() == mesh_data.vertices.len() {
                mesh_data.tangents = out_tangents;
            } else if uvs.len() == positions.len() && mat.normal_tex.is_some() {
                mesh_data.ensure_tangents();
            }
            out.push((label, mesh_data, mat));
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
    let m = idx.and_then(|i| materials.get(i)).unwrap_or(&Value::Null);
    let pbr = &m["pbrMetallicRoughness"];
    let factor = |v: &Value| v.as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    let texture = |info: &Value| {
        let tc = info["texCoord"].as_u64().unwrap_or(0);
        if tc > 1 {
            return None;
        }
        resolve_tex(usize::try_from(info["index"].as_u64()?).ok()?)
    };
    let mut base: [f32; 4] = std::array::from_fn(|i| factor(&pbr["baseColorFactor"][i]));
    for c in &mut base[..3] {
        *c = linear_to_srgb(*c).clamp(0.0, 1.0);
    }
    let alpha_mode = m["alphaMode"].as_str().unwrap_or("OPAQUE");
    let alpha_cutoff = match alpha_mode {
        "MASK" => m["alphaCutoff"].as_f64().unwrap_or(0.5).clamp(0.01, 0.99) as f32,
        "OPAQUE" => {
            // Ignore alpha on opaque glTF materials so irrelevant mask alpha never triggers sorting bugs.
            base[3] = 1.0;
            0.0
        }
        _ => 0.0,
    };
    let exts = &m["extensions"];
    let transmission = exts["KHR_materials_transmission"]["transmissionFactor"]
        .as_f64()
        .unwrap_or(0.0)
        .clamp(0.0, 1.0) as f32;
    let ior = exts["KHR_materials_ior"]["ior"]
        .as_f64()
        .unwrap_or(1.5)
        .clamp(1.0, 2.5) as f32;
    let sheen_ext = &exts["KHR_materials_sheen"];
    let (sheen, sheen_tint) = if sheen_ext.is_object() {
        let sc: [f32; 3] = std::array::from_fn(|i| {
            linear_to_srgb(sheen_ext["sheenColorFactor"][i].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32)
        });
        let mag = sc[0].max(sc[1]).max(sc[2]);
        (mag.clamp(0.0, 1.0), if mag > 0.001 { sc } else { [0.95, 0.95, 0.97] })
    } else {
        (0.0, [0.95, 0.95, 0.97])
    };
    let aniso_ext = &exts["KHR_materials_anisotropy"];
    let anisotropy = aniso_ext["anisotropyStrength"]
        .as_f64()
        .unwrap_or(0.0)
        .clamp(-1.0, 1.0) as f32;
    let anisotropy_rotation_deg = aniso_ext["anisotropyRotation"]
        .as_f64()
        .unwrap_or(0.0)
        .to_degrees() as f32;
    let roughness = factor(&pbr["roughnessFactor"]);
    let (clearcoat, clearcoat_roughness) = if exts["KHR_materials_clearcoat"].is_object() {
        let cc = exts["KHR_materials_clearcoat"]["clearcoatFactor"]
            .as_f64()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0) as f32;
        let cc_r = exts["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"]
            .as_f64()
            .unwrap_or(0.08)
            .clamp(0.02, 1.0) as f32;
        (cc, cc_r)
    } else {
        (0.0, 0.08)
    };
    let xform = [&pbr["baseColorTexture"], &pbr["metallicRoughnessTexture"], &m["normalTexture"]]
        .into_iter()
        .find_map(|info| {
            let xf = &info["extensions"]["KHR_texture_transform"];
            xf.is_object().then_some(xf)
        });
    let (uv_scale, uv_offset, uv_rotation_deg) = if let Some(xf) = xform {
        let sx = xf["scale"][0].as_f64().unwrap_or(1.0) as f32;
        let sy = xf["scale"][1].as_f64().unwrap_or(1.0) as f32;
        let ox = xf["offset"][0].as_f64().unwrap_or(0.0) as f32;
        let oy = xf["offset"][1].as_f64().unwrap_or(0.0) as f32;
        let rot = xf["rotation"].as_f64().unwrap_or(0.0).to_degrees() as f32;
        (((sx + sy) * 0.5).clamp(0.05, 100.0), [ox, oy], rot)
    } else {
        (1.0, [0.0, 0.0], 0.0)
    };
    let strength = exts["KHR_materials_emissive_strength"]["emissiveStrength"]
        .as_f64().unwrap_or(1.0).max(0.0) as f32;
    PbrMaterial {
        base_color: base,
        metallic: factor(&pbr["metallicFactor"]),
        roughness,
        emissive: std::array::from_fn(|i| {
            m["emissiveFactor"][i].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32 * strength
        }),
        uv_scale,
        uv_offset,
        uv_rotation_deg,
        transmission,
        ior,
        anisotropy,
        anisotropy_rotation_deg,
        sheen,
        sheen_tint,
        base_color_tex: texture(&pbr["baseColorTexture"]),
        metallic_roughness_tex: texture(&pbr["metallicRoughnessTexture"]),
        normal_tex: texture(&m["normalTexture"]),
        normal_scale: m["normalTexture"]["scale"].as_f64().unwrap_or(1.0) as f32,
        occlusion_tex: texture(&m["occlusionTexture"]),
        occlusion_strength: factor(&m["occlusionTexture"]["strength"]),
        emissive_tex: texture(&m["emissiveTexture"]),
        alpha_cutoff,
        clearcoat,
        clearcoat_roughness,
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
    if bv["buffer"].as_u64().unwrap_or(0) != 0 {
        return None;
    }
    let end = bv_off.checked_add(bv["byteLength"].as_u64()? as usize)?;
    let slice = bin.get(bv_off.checked_add(acc_off)?..end)?;
    if count > slice.len() || stride > 252 {
        return None;
    }
    Some((slice, count, stride, comp))
}

fn read_vec4_accessor(accessors: &[Value], bvs: &[Value], bin: &[u8], idx: usize) -> Vec<[f32; 4]> {
    let Some((slice, count, stride, comp)) = accessor_slice(accessors, bvs, bin, idx) else {
        return Vec::new();
    };
    if comp != 5126 {
        return Vec::new();
    }
    let step = stride.max(16);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * step;
        if o + 16 > slice.len() {
            break;
        }
        let x = f32::from_le_bytes(slice[o..o + 4].try_into().unwrap());
        let y = f32::from_le_bytes(slice[o + 4..o + 8].try_into().unwrap());
        let z = f32::from_le_bytes(slice[o + 8..o + 12].try_into().unwrap());
        let w = f32::from_le_bytes(slice[o + 12..o + 16].try_into().unwrap());
        out.push([x, y, z, w]);
    }
    out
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
    let acc = &accessors[idx];
    if acc["type"] != "VEC2" {
        return Vec::new();
    }
    let normalized = acc["normalized"].as_bool().unwrap_or(false);
    let width = match (comp, normalized) {
        (5126, false) => 4,
        (5123, true) => 2,
        (5121, true) => 1,
        _ => return Vec::new(),
    };
    let step = if stride == 0 { width * 2 } else { stride };
    if step < width * 2 || slice.len() < width * 2 || count > 1 + (slice.len() - width * 2) / step {
        return Vec::new();
    }
    let read = |offset: usize| match width {
        1 => slice[offset] as f32 / 255.0,
        2 => u16::from_le_bytes(slice[offset..offset + 2].try_into().unwrap()) as f32 / 65535.0,
        _ => f32::from_le_bytes(slice[offset..offset + 4].try_into().unwrap()),
    };
    (0..count).map(|i| [read(i * step), read(i * step + width)]).collect()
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

fn read_scalar_accessor(accessors: &[Value], bvs: &[Value], bin: &[u8], idx: usize) -> Vec<f32> {
    let Some((slice, count, stride, comp)) = accessor_slice(accessors, bvs, bin, idx) else {
        return Vec::new();
    };
    if comp != 5126 {
        return Vec::new();
    }
    let step = stride.max(4);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * step;
        if o + 4 > slice.len() {
            break;
        }
        out.push(f32::from_le_bytes(slice[o..o + 4].try_into().unwrap()));
    }
    out
}

/// Import standard glTF 2.0 node keyframe animations (`translation`, `rotation`, `scale`)
/// into `scene.timeline` mapped at `fps` (default 30 FPS). Returns imported keyframe count.
pub fn import_glb_animations(
    glb_path: &Path,
    scene: &mut Scene3D,
    node_ids_by_name: &std::collections::HashMap<String, u64>,
    fps: f32,
) -> Result<usize> {
    let data = std::fs::read(glb_path)?;
    if data.len() < 20 {
        return Ok(0);
    }
    let mut pos = 12usize;
    let mut json_slice = None;
    let mut bin_slice = None;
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
    let Some(js) = json_slice else { return Ok(0) };
    let doc: Value = serde_json::from_slice(js)?;
    let bin = bin_slice.unwrap_or(&[]);
    let Some(anims) = doc["animations"].as_array() else { return Ok(0) };
    let nodes = doc["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let bvs = doc["bufferViews"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let accs = doc["accessors"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let fps = fps.clamp(1.0, 120.0);
    let mut imported = 0usize;
    if let Some(anim) = anims.first()
        && let Some(channels) = anim["channels"].as_array()
        && let Some(samplers) = anim["samplers"].as_array()
    {
        let mut by_node_frame: std::collections::BTreeMap<(u64, u32), crate::Transform3D> =
            std::collections::BTreeMap::new();
        for ch in channels {
            let Some(ni) = ch["target"]["node"].as_u64().map(|v| v as usize) else { continue };
            let Some(si) = ch["sampler"].as_u64().map(|v| v as usize) else { continue };
            let Some(path) = ch["target"]["path"].as_str() else { continue };
            let Some(node_name) = nodes.get(ni).and_then(|n| n["name"].as_str()) else { continue };
            let Some(&node_id) = node_ids_by_name.get(node_name) else { continue };
            let Some(base_t) = scene.nodes.iter().find(|n| n.id == node_id).map(|n| n.transform) else { continue };
            let Some(sampler) = samplers.get(si) else { continue };
            let times = sampler["input"]
                .as_u64()
                .map(|i| read_scalar_accessor(accs, bvs, bin, i as usize))
                .unwrap_or_default();
            let Some(out_acc) = sampler["output"].as_u64().map(|i| i as usize) else { continue };
            match path {
                "translation" => {
                    let vals = read_vec3_accessor(accs, bvs, bin, out_acc);
                    for (t, v) in times.into_iter().zip(vals) {
                        let f = ((t * fps).round().max(0.0) as u32).saturating_add(1);
                        let entry = by_node_frame.entry((node_id, f)).or_insert(base_t);
                        entry.position = v;
                    }
                }
                "rotation" => {
                    let vals = read_vec4_accessor(accs, bvs, bin, out_acc);
                    for (t, q) in times.into_iter().zip(vals) {
                        let f = ((t * fps).round().max(0.0) as u32).saturating_add(1);
                        let quat = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
                        let (rx, ry, rz) = quat.to_euler(glam::EulerRot::XYZ);
                        let entry = by_node_frame.entry((node_id, f)).or_insert(base_t);
                        entry.rotation_deg = [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()];
                    }
                }
                "scale" => {
                    let vals = read_vec3_accessor(accs, bvs, bin, out_acc);
                    for (t, v) in times.into_iter().zip(vals) {
                        let f = ((t * fps).round().max(0.0) as u32).saturating_add(1);
                        let entry = by_node_frame.entry((node_id, f)).or_insert(base_t);
                        entry.scale = v;
                    }
                }
                _ => {}
            }
        }
        for ((node_id, frame), tr) in by_node_frame {
            if scene
                .timeline
                .set_node_keyframe(node_id, frame, tr, crate::Interpolation::Linear)
                .is_ok()
            {
                imported += 1;
            }
        }
    }
    if imported > 0 {
        scene.bump_revision();
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_material_and_gltf_defaults() {
        let old: PbrMaterial = serde_json::from_value(json!({"base_color_tex": 3})).unwrap();
        assert_eq!(old, PbrMaterial { base_color_tex: Some(3), ..Default::default() });
        let material = json!({
            "normalTexture": {"index": 1, "texCoord": 2},
            "emissiveTexture": {"index": 0},
            "occlusionTexture": {"index": 2, "texCoord": 1}
        });
        let m = parse_glb_material(&[material], Some(0), &|i| Some(i as u32));
        assert_eq!(m.base_color, [1.0; 4]);
        assert_eq!((m.metallic, m.roughness), (1.0, 1.0));
        assert_eq!(m.normal_tex, None);
        assert_eq!(m.occlusion_tex, Some(2));
        assert_eq!(m.emissive_tex, Some(0));
        assert_eq!(m.emissive, [0.0; 3]);
        assert_eq!((m.normal_scale, m.occlusion_strength), (1.0, 1.0));
        let ext_mat = json!({
            "alphaMode": "MASK",
            "alphaCutoff": 0.35,
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 0.2],
                "baseColorTexture": {
                    "index": 0,
                    "extensions": { "KHR_texture_transform": { "scale": [2.0, 2.0], "offset": [0.1, 0.2] } }
                }
            },
            "extensions": {
                "KHR_materials_transmission": { "transmissionFactor": 0.85 },
                "KHR_materials_ior": { "ior": 1.45 },
                "KHR_materials_sheen": { "sheenColorFactor": [0.5, 0.5, 0.5] },
                "KHR_materials_anisotropy": { "anisotropyStrength": 0.6 }
            }
        });
        let em = parse_glb_material(&[ext_mat], Some(0), &|i| Some(i as u32));
        assert!((em.alpha_cutoff - 0.35).abs() < 1e-5);
        assert!((em.transmission - 0.85).abs() < 1e-5);
        assert!((em.ior - 1.45).abs() < 1e-5);
        assert!(em.sheen > 0.5);
        assert!((em.anisotropy - 0.6).abs() < 1e-5);
        assert!((em.uv_scale - 2.0).abs() < 1e-5);
        assert!((em.uv_offset[0] - 0.1).abs() < 1e-5);
        let opaque_mat = json!({
            "alphaMode": "OPAQUE",
            "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 0.1] }
        });
        assert_eq!(parse_glb_material(&[opaque_mat], Some(0), &|_| None).base_color[3], 1.0);
    }

    #[test]
    fn normalized_texcoord_offsets_and_stride() {
        let views = [json!({"byteOffset": 4, "byteLength": 16, "byteStride": 8})];
        let mut acc = [json!({"bufferView": 0, "byteOffset": 4, "type": "VEC2",
            "componentType": 5121, "normalized": true, "count": 2})];
        let mut bytes = [0; 20];
        bytes[8..12].copy_from_slice(&[255, 255, 0, 0]);
        bytes[16..20].copy_from_slice(&[0, 128, 255, 255]);
        let uv = read_vec2_accessor(&acc, &views, &bytes, 0);
        assert_eq!(uv, vec![[1.0, 1.0], [0.0, 128.0 / 255.0]]);
        acc[0]["componentType"] = json!(5123);
        let uv = read_vec2_accessor(&acc, &views, &bytes, 0);
        assert_eq!(uv, vec![[1.0, 0.0], [32768.0 / 65535.0, 1.0]]);
        assert!(read_vec2_accessor(&acc, &views, &bytes[..19], 0).is_empty());
    }

    #[test]
    fn glb_pbr_png_roundtrip_and_relocation() -> Result<()> {
        let mut scene = Scene3D::new("test");
        scene.add_primitive(crate::PrimitiveKind::Cube);
        scene.textures = (0..5).map(|i| TextureImage {
            width: 1, height: 1, rgba: vec![i, 64, 128, 255],
        }).collect();
        scene.nodes[0].mesh.vertices[0].uv = [0.25, 0.75];
        scene.nodes[0].material = PbrMaterial {
            base_color: [0.5, 0.02, 1.0, 0.6], metallic: 0.25, roughness: 0.0,
            emissive: [2.0, 0.5, 0.0], normal_scale: 1.5, occlusion_strength: 0.4,
            base_color_tex: Some(4), normal_tex: Some(2), metallic_roughness_tex: Some(3),
            occlusion_tex: Some(3), emissive_tex: Some(1), ..Default::default()
        };
        scene.duplicate_selected();
        let path = std::env::temp_dir().join(format!("qa-pbr-{}.glb", std::process::id()));
        export_scene_glb(&scene, &path)?;
        let bytes = std::fs::read(&path)?;
        let imported = import_glb_scene_assets(&path);
        std::fs::remove_file(path)?;
        let (meshes, images) = imported?;
        let len = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
        let doc: Value = serde_json::from_slice(&bytes[20..20 + len])?;
        let base = &doc["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"];
        assert!((base[0].as_f64().unwrap() - 0.21404114).abs() < 1e-6);
        assert_eq!(doc["textures"].as_array().unwrap().len(), 4);
        assert_eq!(images.len(), 4);
        for image in doc["images"].as_array().unwrap() {
            assert_eq!(image["mimeType"], "image/png");
            let view = &doc["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
            assert_eq!(view["byteOffset"].as_u64().unwrap() % 4, 0);
            assert!(view.get("target").is_none());
        }
        assert_eq!(meshes.len(), 2);
        assert_eq!(meshes[0].1.vertices[0].uv, [0.25, 0.75]);
        let mut m = meshes[0].2;
        assert_eq!(m, meshes[1].2);
        for (a, b) in m.base_color.into_iter().zip(scene.nodes[0].material.base_color) {
            assert!((a - b).abs() < 1e-6);
        }
        assert_eq!(m.emissive, [2.0, 0.5, 0.0]);
        assert_eq!((m.metallic, m.roughness), (0.25, 0.0));
        assert_eq!((m.normal_scale, m.occlusion_strength), (1.5, 0.4));
        m.relocate_textures(7, images.len());
        for (slot, source) in [(m.base_color_tex, 4), (m.normal_tex, 2),
            (m.metallic_roughness_tex, 3), (m.occlusion_tex, 3), (m.emissive_tex, 1)] {
            assert_eq!(images[slot.unwrap() as usize - 7].rgba, scene.textures[source].rgba);
        }
        Ok(())
    }
}

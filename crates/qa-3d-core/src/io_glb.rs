//! Pure-Rust glTF 2.0 binary (`.glb`) importer & exporter (including `KHR_draco_mesh_compression`).
//!
//! Exports valid glTF 2.0 `.glb` files with baked world-space positions, normals, UVs, uint32
//! indices, and `pbrMetallicRoughness` materials (directly openable in Blender, Windows 3D Viewer,
//! Godot, Unity, and Three.js). Imports standard and Draco-compressed `.glb` binary assets into
//! QuickAgent 3D Studio.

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
            "doubleSided": m.double_sided,
        });
        if strength > 1.0 {
            uses_emissive_strength = true;
            mat["extensions"]["KHR_materials_emissive_strength"] = json!({"emissiveStrength": strength});
        }
        if m.alpha_cutoff > 0.0 {
            mat["alphaMode"] = json!("MASK");
            mat["alphaCutoff"] = json!(m.alpha_cutoff.clamp(0.01, 0.99));
        } else if m.alpha_blend || base[3] < 1.0 {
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
    let mut draco_cache: std::collections::HashMap<(usize, usize), DecodedPrimitiveData> =
        std::collections::HashMap::new();
    let fallback_stem = glb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ImportedGLB")
        .to_owned();

    let mut emit_mesh = |mesh_idx: usize, node_name: &str, world: Mat4| -> Result<()> {
        let Some(mesh_val) = meshes.get(mesh_idx) else {
            return Ok(());
        };
        let Some(prims) = mesh_val["primitives"].as_array() else {
            return Ok(());
        };
        let normal_mat = world.inverse().transpose();
        for (pi, prim) in prims.iter().enumerate() {
            if prim["mode"].as_u64().unwrap_or(4) != 4 {
                continue;
            }
            let decoded = if prim["extensions"]["KHR_draco_mesh_compression"].is_object() {
                if !draco_cache.contains_key(&(mesh_idx, pi)) {
                    let draco_ext = &prim["extensions"]["KHR_draco_mesh_compression"];
                    let data =
                        decode_draco_primitive(prim, draco_ext, accessors, buffer_views, bin)?;
                    draco_cache.insert((mesh_idx, pi), data);
                }
                draco_cache[&(mesh_idx, pi)].clone()
            } else {
                let Some(pos_acc) = prim["attributes"]["POSITION"].as_u64().map(|v| v as usize)
                else {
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
                let tangents = prim["attributes"]["TANGENT"]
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
                let indices = if let Some(ia) = prim["indices"].as_u64() {
                    read_indices_accessor(accessors, buffer_views, bin, ia as usize)
                } else {
                    (0..positions.len() as u32).collect()
                };
                DecodedPrimitiveData {
                    positions,
                    normals,
                    tangents,
                    uvs,
                    uv1s,
                    indices,
                }
            };
            let DecodedPrimitiveData {
                positions,
                normals,
                tangents: raw_tangents,
                uvs,
                uv1s,
                mut indices,
            } = decoded;
            if positions.is_empty() {
                continue;
            }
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
        Ok(())
    };

    if !nodes.is_empty() {
        for (ni, n) in nodes.iter().enumerate() {
            if let Some(mi) = n["mesh"].as_u64().map(|v| v as usize) {
                let name = n["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&fallback_stem);
                emit_mesh(mi, name, world_mats[ni])?;
            }
        }
    } else {
        for mi in 0..meshes.len() {
            emit_mesh(mi, &fallback_stem, Mat4::IDENTITY)?;
        }
    }

    if out.is_empty() {
        bail!("GLB 文件中未找到可导入的三角网格");
    }
    Ok((out, out_textures))
}

#[derive(Clone)]
struct DecodedPrimitiveData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
    uvs: Vec<[f32; 2]>,
    uv1s: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

fn draco_norm_scale(att: &draco_core::PointAttribute, gltf_normalized: bool) -> Option<(f32, bool)> {
    if !(gltf_normalized || att.normalized()) {
        return None;
    }
    match att.data_type() {
        draco_core::DataType::Uint8 => Some((1.0 / 255.0, false)),
        draco_core::DataType::Uint16 => Some((1.0 / 65535.0, false)),
        draco_core::DataType::Int8 => Some((1.0 / 127.0, true)),
        draco_core::DataType::Int16 => Some((1.0 / 32767.0, true)),
        _ => None,
    }
}

fn read_draco_f32s<const N: usize>(
    att: &draco_core::PointAttribute,
    num_points: usize,
    gltf_normalized: bool,
) -> Vec<[f32; N]> {
    let mut flat = att.read_f32s(num_points, N);
    if let Some((scale, signed)) = draco_norm_scale(att, gltf_normalized) {
        for v in &mut flat {
            *v = if signed {
                (*v * scale).max(-1.0)
            } else {
                *v * scale
            };
        }
    }
    flat.chunks_exact(N)
        .map(|c| std::array::from_fn(|i| c[i]))
        .collect()
}

fn decode_draco_primitive(
    prim: &Value,
    draco_ext: &Value,
    accessors: &[Value],
    buffer_views: &[Value],
    bin: &[u8],
) -> Result<DecodedPrimitiveData> {
    let bv_idx = draco_ext["bufferView"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("Draco 扩展缺少 bufferView"))? as usize;
    let bv = buffer_views
        .get(bv_idx)
        .ok_or_else(|| anyhow::anyhow!("Draco bufferView {bv_idx} 越界"))?;
    if bv["buffer"].as_u64().unwrap_or(0) != 0 {
        bail!("Draco 扩展引用了非内嵌外部 buffer");
    }
    let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
    let len = bv["byteLength"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("Draco bufferView 缺少 byteLength"))? as usize;
    let end = off
        .checked_add(len)
        .filter(|&e| e <= bin.len())
        .ok_or_else(|| anyhow::anyhow!("Draco bufferView 数据越界"))?;
    let drc_bytes = &bin[off..end];

    let limits = draco_core::DecodeLimits::default()
        .with_max_points(10_000_000)
        .with_max_faces(20_000_000)
        .with_max_decoded_bytes(512 << 20);
    let drc_mesh = draco_core::MeshDecoder::new()
        .decode_bytes(drc_bytes, limits)
        .map_err(|e| anyhow::anyhow!("Draco 网格解码失败 (bufferView {bv_idx}): {e}"))?;

    let num_points = drc_mesh.num_points();
    let draco_attrs = draco_ext["attributes"].as_object();
    let lookup_draco = |semantic: &str| -> Option<(&draco_core::PointAttribute, bool)> {
        let uid = draco_attrs?.get(semantic)?.as_u64()? as u32;
        let att = drc_mesh.attribute_by_unique_id(uid)?;
        let gltf_norm = prim["attributes"][semantic]
            .as_u64()
            .and_then(|idx| accessors.get(idx as usize))
            .and_then(|acc| acc["normalized"].as_bool())
            .unwrap_or(false);
        Some((att, gltf_norm))
    };

    let positions = if let Some((att, norm)) = lookup_draco("POSITION") {
        read_draco_f32s::<3>(att, num_points, norm)
    } else if let Some(pos_acc) = prim["attributes"]["POSITION"].as_u64().map(|v| v as usize) {
        read_vec3_accessor(accessors, buffer_views, bin, pos_acc)
    } else {
        Vec::new()
    };
    if !positions.iter().all(|p| p.iter().all(|x| x.is_finite())) {
        bail!("Draco 解码出的顶点位置包含非有限值");
    }

    let normals = if let Some((att, norm)) = lookup_draco("NORMAL") {
        read_draco_f32s::<3>(att, num_points, norm)
    } else {
        prim["attributes"]["NORMAL"]
            .as_u64()
            .map(|i| read_vec3_accessor(accessors, buffer_views, bin, i as usize))
            .unwrap_or_default()
    };

    let tangents = if let Some((att, norm)) = lookup_draco("TANGENT") {
        read_draco_f32s::<4>(att, num_points, norm)
    } else {
        prim["attributes"]["TANGENT"]
            .as_u64()
            .map(|i| read_vec4_accessor(accessors, buffer_views, bin, i as usize))
            .unwrap_or_default()
    };

    let uvs = if let Some((att, norm)) = lookup_draco("TEXCOORD_0") {
        read_draco_f32s::<2>(att, num_points, norm)
    } else {
        prim["attributes"]["TEXCOORD_0"]
            .as_u64()
            .map(|i| read_vec2_accessor(accessors, buffer_views, bin, i as usize))
            .unwrap_or_default()
    };

    let uv1s = if let Some((att, norm)) = lookup_draco("TEXCOORD_1") {
        read_draco_f32s::<2>(att, num_points, norm)
    } else {
        prim["attributes"]["TEXCOORD_1"]
            .as_u64()
            .map(|i| read_vec2_accessor(accessors, buffer_views, bin, i as usize))
            .unwrap_or_default()
    };

    let mut indices = Vec::with_capacity(drc_mesh.num_faces() * 3);
    for face in drc_mesh.faces() {
        indices.push(face[0].0);
        indices.push(face[1].0);
        indices.push(face[2].0);
    }

    Ok(DecodedPrimitiveData {
        positions,
        normals,
        tangents,
        uvs,
        uv1s,
        indices,
    })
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
        double_sided: m["doubleSided"].as_bool().unwrap_or(false),
        occlusion_uv_set: if m["occlusionTexture"]["texCoord"].as_u64() == Some(1) {
            1
        } else {
            0
        },
        alpha_blend: alpha_mode == "BLEND",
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

/// Result metadata returned by [`import_glb_into_scene`].
#[derive(Debug, Clone)]
pub struct GlbImportReport {
    pub imported_ids: Vec<u64>,
    pub textures_loaded: usize,
    pub animation_keyframes: usize,
    pub animated_nodes: usize,
    pub bounds: crate::Aabb3,
}

#[derive(Clone, Copy)]
enum GlbAnimPath {
    Translation,
    Rotation,
    Scale,
}

#[derive(Clone, Copy)]
enum GlbAnimInterp {
    Linear,
    Step,
    CubicSpline,
}

enum GlbAnimValues {
    Vec3(Vec<[f32; 3]>),
    Quat(Vec<[f32; 4]>),
}

struct GlbAnimChannel {
    node: usize,
    path: GlbAnimPath,
    interp: GlbAnimInterp,
    times: Vec<f32>,
    values: GlbAnimValues,
}

fn node_local_trs(node: &Value) -> (Vec3, Quat, Vec3) {
    if let Some(arr) = node["matrix"].as_array()
        && arr.len() == 16
    {
        let mut m = [0.0f32; 16];
        for (i, v) in arr.iter().enumerate() {
            m[i] = v.as_f64().unwrap_or(0.0) as f32;
        }
        let mat = Mat4::from_cols_array(&m);
        if mat.determinant().abs() > 1e-12 {
            let (s, r, t) = mat.to_scale_rotation_translation();
            if s.is_finite() && r.is_finite() && t.is_finite() {
                return (t, r.normalize(), s);
            }
        }
        return (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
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
            .normalize()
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
    (t, r, s)
}

fn decompose_mat4_transform(mat: Mat4) -> Option<crate::Transform3D> {
    if mat.determinant().abs() <= 1e-12 {
        return None;
    }
    let (scale, rot, pos) = mat.to_scale_rotation_translation();
    if !(scale.is_finite()
        && rot.is_finite()
        && pos.is_finite()
        && scale.x.abs() > 1e-6
        && scale.y.abs() > 1e-6
        && scale.z.abs() > 1e-6)
    {
        return None;
    }
    let (ry, rx, rz) = rot.normalize().to_euler(glam::EulerRot::YXZ);
    Some(crate::Transform3D {
        position: pos.to_array(),
        rotation_deg: [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()],
        scale: scale.to_array(),
    })
}

fn unwrap_angle_deg(prev: f32, curr: f32) -> f32 {
    let mut delta = (curr - prev) % 360.0;
    if delta > 180.0 {
        delta -= 360.0;
    } else if delta < -180.0 {
        delta += 360.0;
    }
    prev + delta
}

fn transforms_nearly_equal(a: &crate::Transform3D, b: &crate::Transform3D) -> bool {
    let p_ok = a
        .position
        .iter()
        .zip(&b.position)
        .all(|(x, y)| (x - y).abs() < 1e-4);
    let r_ok = a
        .rotation_deg
        .iter()
        .zip(&b.rotation_deg)
        .all(|(x, y)| (x - y).abs() < 0.05);
    let s_ok = a
        .scale
        .iter()
        .zip(&b.scale)
        .all(|(x, y)| (x - y).abs() < 1e-4);
    p_ok && r_ok && s_ok
}

fn sample_channel_vec3(ch: &GlbAnimChannel, time: f32) -> Option<Vec3> {
    let GlbAnimValues::Vec3(vals) = &ch.values else {
        return None;
    };
    let n = ch.times.len();
    if n == 0 {
        return None;
    }
    let stride = matches!(ch.interp, GlbAnimInterp::CubicSpline)
        .then_some(3)
        .unwrap_or(1);
    let val_at = |k: usize| -> Option<Vec3> {
        let idx = if stride == 3 { k * 3 + 1 } else { k };
        vals.get(idx).copied().map(Vec3::from_array)
    };
    if n == 1 || time <= ch.times[0] {
        return val_at(0);
    }
    if time >= ch.times[n - 1] {
        return val_at(n - 1);
    }
    let hi = ch.times.partition_point(|&tk| tk <= time).clamp(1, n - 1);
    let lo = hi - 1;
    let dt = (ch.times[hi] - ch.times[lo]).max(1e-6);
    let u = ((time - ch.times[lo]) / dt).clamp(0.0, 1.0);
    match ch.interp {
        GlbAnimInterp::Step => val_at(lo),
        GlbAnimInterp::Linear => Some(val_at(lo)?.lerp(val_at(hi)?, u)),
        GlbAnimInterp::CubicSpline => {
            let v0 = Vec3::from_array(*vals.get(lo * 3 + 1)?);
            let b0 = Vec3::from_array(*vals.get(lo * 3 + 2)?);
            let a1 = Vec3::from_array(*vals.get(hi * 3)?);
            let v1 = Vec3::from_array(*vals.get(hi * 3 + 1)?);
            let u2 = u * u;
            let u3 = u2 * u;
            Some(
                (2.0 * u3 - 3.0 * u2 + 1.0) * v0
                    + (u3 - 2.0 * u2 + u) * dt * b0
                    + (-2.0 * u3 + 3.0 * u2) * v1
                    + (u3 - u2) * dt * a1,
            )
        }
    }
}

fn sample_channel_quat(ch: &GlbAnimChannel, time: f32) -> Option<Quat> {
    let GlbAnimValues::Quat(vals) = &ch.values else {
        return None;
    };
    let n = ch.times.len();
    if n == 0 {
        return None;
    }
    let stride = matches!(ch.interp, GlbAnimInterp::CubicSpline)
        .then_some(3)
        .unwrap_or(1);
    let q_at = |k: usize| -> Option<Quat> {
        let idx = if stride == 3 { k * 3 + 1 } else { k };
        vals.get(idx)
            .copied()
            .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
    };
    if n == 1 || time <= ch.times[0] {
        return q_at(0);
    }
    if time >= ch.times[n - 1] {
        return q_at(n - 1);
    }
    let hi = ch.times.partition_point(|&tk| tk <= time).clamp(1, n - 1);
    let lo = hi - 1;
    let dt = (ch.times[hi] - ch.times[lo]).max(1e-6);
    let u = ((time - ch.times[lo]) / dt).clamp(0.0, 1.0);
    match ch.interp {
        GlbAnimInterp::Step => q_at(lo),
        GlbAnimInterp::Linear => {
            let qa = q_at(lo)?;
            let mut qb = q_at(hi)?;
            if qa.dot(qb) < 0.0 {
                qb = -qb;
            }
            Some(qa.slerp(qb, u).normalize())
        }
        GlbAnimInterp::CubicSpline => {
            let v0 = glam::Vec4::from_array(*vals.get(lo * 3 + 1)?);
            let b0 = glam::Vec4::from_array(*vals.get(lo * 3 + 2)?);
            let a1 = glam::Vec4::from_array(*vals.get(hi * 3)?);
            let v1 = glam::Vec4::from_array(*vals.get(hi * 3 + 1)?);
            let u2 = u * u;
            let u3 = u2 * u;
            let res = (2.0 * u3 - 3.0 * u2 + 1.0) * v0
                + (u3 - 2.0 * u2 + u) * dt * b0
                + (-2.0 * u3 + 3.0 * u2) * v1
                + (u3 - u2) * dt * a1;
            Some(Quat::from_xyzw(res.x, res.y, res.z, res.w).normalize())
        }
    }
}

/// Import a glTF 2.0 `.glb` (including Draco-compressed meshes, PBR textures, `doubleSided`,
/// `TEXCOORD_1` AO maps, and full multi-level parent/child keyframe animations) directly into
/// `scene`.
///
/// Nodes affected by an animated glTF ancestor keep local-space mesh geometry and receive
/// world-space animated transforms on `scene.timeline`, so even deeply nested glTF hierarchies
/// (like `LittlestTokyo.glb`) animate accurately without breaking rest geometry.
pub fn import_glb_into_scene(
    glb_path: &Path,
    scene: &mut Scene3D,
    fps: f32,
) -> Result<GlbImportReport> {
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

    // Decode embedded PNG/JPEG/WebP images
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

    // Build parent links, topological order, base TRS, and rest world matrices
    let mut parent_of: Vec<Option<usize>> = vec![None; nodes.len()];
    for (pi, n) in nodes.iter().enumerate() {
        if let Some(children) = n["children"].as_array() {
            for c in children {
                if let Some(ci) = c.as_u64().map(|v| v as usize)
                    && ci < nodes.len()
                {
                    parent_of[ci] = Some(pi);
                }
            }
        }
    }
    let mut topo_order: Vec<usize> = Vec::with_capacity(nodes.len());
    let mut visited = vec![false; nodes.len()];
    fn push_topo(
        nodes: &[Value],
        idx: usize,
        visited: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        if idx >= nodes.len() || visited[idx] {
            return;
        }
        visited[idx] = true;
        order.push(idx);
        if let Some(children) = nodes[idx]["children"].as_array() {
            for c in children {
                if let Some(ci) = c.as_u64().map(|v| v as usize) {
                    push_topo(nodes, ci, visited, order);
                }
            }
        }
    }
    for i in 0..nodes.len() {
        if parent_of[i].is_none() {
            push_topo(nodes, i, &mut visited, &mut topo_order);
        }
    }
    for i in 0..nodes.len() {
        if !visited[i] {
            push_topo(nodes, i, &mut visited, &mut topo_order);
        }
    }

    let base_trs: Vec<(Vec3, Quat, Vec3)> = nodes.iter().map(node_local_trs).collect();
    let mut rest_world = vec![Mat4::IDENTITY; nodes.len()];
    for &ni in &topo_order {
        let local = node_local_matrix(&nodes[ni]);
        rest_world[ni] = match parent_of[ni] {
            Some(p) => rest_world[p] * local,
            None => local,
        };
    }

    // Parse first animation clip (supporting multi-level parent hierarchy channels)
    let mut anim_channels: Vec<GlbAnimChannel> = Vec::new();
    let mut targeted_nodes = std::collections::HashSet::<usize>::new();
    let mut max_time = 0.0f32;
    if let Some(anim) = doc["animations"].as_array().and_then(|a| a.first())
        && let Some(channels) = anim["channels"].as_array()
        && let Some(samplers) = anim["samplers"].as_array()
    {
        for ch in channels {
            let Some(ni) = ch["target"]["node"].as_u64().map(|v| v as usize) else {
                continue;
            };
            if ni >= nodes.len() {
                continue;
            }
            let Some(si) = ch["sampler"].as_u64().map(|v| v as usize) else {
                continue;
            };
            let Some(sampler) = samplers.get(si) else {
                continue;
            };
            let path = match ch["target"]["path"].as_str() {
                Some("translation") => GlbAnimPath::Translation,
                Some("rotation") => GlbAnimPath::Rotation,
                Some("scale") => GlbAnimPath::Scale,
                _ => continue,
            };
            let interp = match sampler["interpolation"].as_str() {
                Some("STEP") => GlbAnimInterp::Step,
                Some("CUBICSPLINE") => GlbAnimInterp::CubicSpline,
                _ => GlbAnimInterp::Linear,
            };
            let Some(in_acc) = sampler["input"].as_u64().map(|v| v as usize) else {
                continue;
            };
            let Some(out_acc) = sampler["output"].as_u64().map(|v| v as usize) else {
                continue;
            };
            let times = read_scalar_accessor(accessors, buffer_views, bin, in_acc);
            if times.is_empty() {
                continue;
            }
            let values = match path {
                GlbAnimPath::Translation | GlbAnimPath::Scale => {
                    let v = read_vec3_accessor(accessors, buffer_views, bin, out_acc);
                    if v.is_empty() {
                        continue;
                    }
                    GlbAnimValues::Vec3(v)
                }
                GlbAnimPath::Rotation => {
                    let v = read_vec4_accessor(accessors, buffer_views, bin, out_acc);
                    if v.is_empty() {
                        continue;
                    }
                    GlbAnimValues::Quat(v)
                }
            };
            if let Some(&last_t) = times.last()
                && last_t.is_finite()
                && last_t > max_time
            {
                max_time = last_t;
            }
            targeted_nodes.insert(ni);
            anim_channels.push(GlbAnimChannel {
                node: ni,
                path,
                interp,
                times,
                values,
            });
        }
    }
    max_time = max_time.min(120.0);

    let is_node_animated = |mut ni: usize| -> bool {
        let mut hops = 0usize;
        while hops <= nodes.len() {
            if targeted_nodes.contains(&ni) {
                return true;
            }
            match parent_of[ni] {
                Some(p) => {
                    ni = p;
                    hops += 1;
                }
                None => break,
            }
        }
        false
    };

    let tex_count = out_textures.len();
    let tex_remap = scene.append_dedup_textures(out_textures);

    let mut draco_cache: std::collections::HashMap<(usize, usize), DecodedPrimitiveData> =
        std::collections::HashMap::new();
    let fallback_stem = glb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ImportedGLB")
        .to_owned();

    let mut imported_ids = Vec::new();
    let mut animated_bindings: Vec<(u64, usize)> = Vec::new();
    let mut bounds = crate::Aabb3::empty();

    let mut emit_into_scene =
        |mesh_idx: usize,
         node_name: &str,
         world: Mat4,
         gltf_ni: Option<usize>,
         scene: &mut Scene3D|
         -> Result<()> {
            let Some(mesh_val) = meshes.get(mesh_idx) else {
                return Ok(());
            };
            let Some(prims) = mesh_val["primitives"].as_array() else {
                return Ok(());
            };
            let anim_decomposed = gltf_ni
                .filter(|&ni| max_time > 1e-4 && is_node_animated(ni))
                .and_then(|_| {
                    let t = decompose_mat4_transform(world)?;
                    (t.scale[0] * t.scale[1] * t.scale[2] > 0.0).then_some(t)
                });
            let (bake_mat, node_transform, keep_animated) = match anim_decomposed {
                Some(tr) => (Mat4::IDENTITY, tr, true),
                None => (world, crate::Transform3D::default(), false),
            };
            let normal_mat = bake_mat.inverse().transpose();
            let det_sign = if bake_mat.determinant() < 0.0 { -1.0 } else { 1.0 };

            for (pi, prim) in prims.iter().enumerate() {
                if prim["mode"].as_u64().unwrap_or(4) != 4 {
                    continue;
                }
                let decoded = if prim["extensions"]["KHR_draco_mesh_compression"].is_object() {
                    if !draco_cache.contains_key(&(mesh_idx, pi)) {
                        let draco_ext = &prim["extensions"]["KHR_draco_mesh_compression"];
                        let data =
                            decode_draco_primitive(prim, draco_ext, accessors, buffer_views, bin)?;
                        draco_cache.insert((mesh_idx, pi), data);
                    }
                    draco_cache[&(mesh_idx, pi)].clone()
                } else {
                    let Some(pos_acc) =
                        prim["attributes"]["POSITION"].as_u64().map(|v| v as usize)
                    else {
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
                    let tangents = prim["attributes"]["TANGENT"]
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
                    let indices = if let Some(ia) = prim["indices"].as_u64() {
                        read_indices_accessor(accessors, buffer_views, bin, ia as usize)
                    } else {
                        (0..positions.len() as u32).collect()
                    };
                    DecodedPrimitiveData {
                        positions,
                        normals,
                        tangents,
                        uvs,
                        uv1s,
                        indices,
                    }
                };
                let DecodedPrimitiveData {
                    positions,
                    normals,
                    tangents: raw_tangents,
                    uvs,
                    uv1s,
                    mut indices,
                } = decoded;
                if positions.is_empty()
                    || indices.len() < 3
                    || indices.iter().any(|&i| i as usize >= positions.len())
                {
                    continue;
                }

                let mut verts = Vec::with_capacity(positions.len());
                let mut out_tangents = if raw_tangents.len() == positions.len() {
                    Vec::with_capacity(positions.len())
                } else {
                    Vec::new()
                };
                for (vi, &p) in positions.iter().enumerate() {
                    let wp = bake_mat.transform_point3(Vec3::from_array(p));
                    let wn = normals
                        .get(vi)
                        .map(|&n| {
                            normal_mat
                                .transform_vector3(Vec3::from_array(n))
                                .normalize_or_zero()
                        })
                        .filter(|v| v.length_squared() > 1e-6)
                        .unwrap_or(Vec3::Y);
                    let uv = uvs.get(vi).copied().unwrap_or([0.0, 0.0]);
                    verts.push(Vertex3D::new(wp.to_array(), wn.to_array(), uv));
                    if raw_tangents.len() == positions.len() {
                        let rt = raw_tangents[vi];
                        let wt = bake_mat
                            .transform_vector3(Vec3::new(rt[0], rt[1], rt[2]))
                            .normalize_or_zero();
                        let w = if rt[3] < 0.0 { -1.0 } else { 1.0 } * det_sign;
                        if wt.length_squared() > 1e-6 {
                            out_tangents.push([wt.x, wt.y, wt.z, w]);
                        } else {
                            out_tangents.push([0.0, 0.0, 0.0, 0.0]);
                        }
                    }
                }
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
                        let n_arr = if n.length_squared() > 1e-6 {
                            n.to_array()
                        } else {
                            [0.0, 1.0, 0.0]
                        };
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

                let mut mat = parse_glb_material(
                    materials,
                    prim["material"].as_u64().map(|v| v as usize),
                    &|i| {
                        (uvs.len() == positions.len() || uv1s.len() == positions.len())
                            .then(|| resolve_tex_slot(i))
                            .flatten()
                    },
                );
                mat.remap_textures(&tex_remap);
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

                bounds.merge(&mesh_data.aabb.transformed(node_transform.matrix()));
                let id = scene.add_node(label, "导入资产", node_transform, mat, mesh_data);
                imported_ids.push(id);
                if keep_animated
                    && let Some(ni) = gltf_ni
                {
                    animated_bindings.push((id, ni));
                }
            }
            Ok(())
        };

    if !nodes.is_empty() {
        for (ni, n) in nodes.iter().enumerate() {
            if let Some(mi) = n["mesh"].as_u64().map(|v| v as usize) {
                let name = n["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| meshes.get(mi).and_then(|m| m["name"].as_str()).filter(|s| !s.is_empty()))
                    .unwrap_or(&fallback_stem);
                emit_into_scene(mi, name, rest_world[ni], Some(ni), scene)?;
            }
        }
    } else {
        for mi in 0..meshes.len() {
            emit_into_scene(mi, &fallback_stem, Mat4::IDENTITY, None, scene)?;
        }
    }

    if imported_ids.is_empty() {
        bail!("GLB 文件中未找到可导入的三角网格");
    }

    // Evaluate glTF hierarchy animation at project/target FPS and populate scene.timeline.
    // Preserves existing project FPS/range/current_frame instead of overwriting them, and emits
    // hold/STEP boundary keyframes so stationary plateaus and STEP jumps never drift into slow ramps.
    let mut animation_keyframes = 0usize;
    let mut animated_node_set = std::collections::HashSet::<u64>::new();
    if !animated_bindings.is_empty() && !anim_channels.is_empty() && max_time > 1e-4 {
        let has_existing_timeline = scene.timeline.has_keyframes()
            || scene.timeline.fps != 24
            || scene.timeline.frame_start != 1
            || scene.timeline.frame_end != 120;
        let fps_u32 = if has_existing_timeline {
            scene.timeline.fps.clamp(1, 120)
        } else {
            fps.round().clamp(1.0, 120.0) as u32
        };
        let total_frames = ((max_time * fps_u32 as f32).ceil() as u32 + 1).clamp(2, 10_000);
        if has_existing_timeline {
            if total_frames > scene.timeline.frame_end {
                let _ = scene
                    .timeline
                    .set_range(None, None, Some(total_frames));
            }
        } else {
            let _ = scene
                .timeline
                .set_range(Some(fps_u32), Some(1), Some(total_frames));
        }

        // Propagate whether any affecting animation channel uses STEP interpolation.
        let mut node_has_step = vec![false; nodes.len()];
        for ch in &anim_channels {
            if matches!(ch.interp, GlbAnimInterp::Step) {
                node_has_step[ch.node] = true;
            }
        }
        for &ni in &topo_order {
            if let Some(p) = parent_of[ni]
                && node_has_step[p]
            {
                node_has_step[ni] = true;
            }
        }

        let mut prev_rot = std::collections::HashMap::<u64, [f32; 3]>::new();
        let mut prev_emitted = std::collections::HashMap::<u64, (u32, crate::Transform3D)>::new();
        let mut pending_hold = std::collections::HashMap::<u64, (u32, crate::Transform3D)>::new();
        let mut frame_world = vec![Mat4::IDENTITY; nodes.len()];
        let mut local_trs = vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); nodes.len()];

        for frame in 1..=total_frames {
            let t = ((frame - 1) as f32 / fps_u32 as f32).min(max_time);
            local_trs.copy_from_slice(&base_trs);
            for ch in &anim_channels {
                match ch.path {
                    GlbAnimPath::Translation => {
                        if let Some(v) = sample_channel_vec3(ch, t) {
                            local_trs[ch.node].0 = v;
                        }
                    }
                    GlbAnimPath::Rotation => {
                        if let Some(q) = sample_channel_quat(ch, t) {
                            local_trs[ch.node].1 = q;
                        }
                    }
                    GlbAnimPath::Scale => {
                        if let Some(v) = sample_channel_vec3(ch, t) {
                            local_trs[ch.node].2 = v;
                        }
                    }
                }
            }
            for &ni in &topo_order {
                let (tr, rot, sc) = local_trs[ni];
                let local = Mat4::from_scale_rotation_translation(sc, rot, tr);
                frame_world[ni] = match parent_of[ni] {
                    Some(p) => frame_world[p] * local,
                    None => local,
                };
            }
            for &(scene_id, gltf_ni) in &animated_bindings {
                let Some(mut tr) = decompose_mat4_transform(frame_world[gltf_ni]) else {
                    continue;
                };
                if let Some(&pr) = prev_rot.get(&scene_id) {
                    tr.rotation_deg = [
                        unwrap_angle_deg(pr[0], tr.rotation_deg[0]),
                        unwrap_angle_deg(pr[1], tr.rotation_deg[1]),
                        unwrap_angle_deg(pr[2], tr.rotation_deg[2]),
                    ];
                }
                prev_rot.insert(scene_id, tr.rotation_deg);

                if frame == 1 {
                    if let Some(node) = scene.nodes.iter_mut().find(|n| n.id == scene_id) {
                        node.transform = tr;
                    }
                }

                let is_step_node = node_has_step[gltf_ni];
                let same_as_prev = prev_emitted
                    .get(&scene_id)
                    .is_some_and(|(_, prev)| transforms_nearly_equal(prev, &tr));

                if frame == 1 {
                    let interp = if is_step_node {
                        crate::Interpolation::Step
                    } else {
                        crate::Interpolation::Linear
                    };
                    if scene
                        .timeline
                        .set_node_keyframe(scene_id, frame, tr, interp)
                        .is_ok()
                    {
                        prev_emitted.insert(scene_id, (frame, tr));
                        animation_keyframes += 1;
                        animated_node_set.insert(scene_id);
                    }
                    continue;
                }

                if same_as_prev {
                    if frame == total_frames {
                        // Emit closing hold keyframe at end of clip
                        if scene
                            .timeline
                            .set_node_keyframe(scene_id, frame, tr, crate::Interpolation::Linear)
                            .is_ok()
                        {
                            prev_emitted.insert(scene_id, (frame, tr));
                            pending_hold.remove(&scene_id);
                            animation_keyframes += 1;
                            animated_node_set.insert(scene_id);
                        }
                    } else {
                        pending_hold.insert(scene_id, (frame, tr));
                    }
                    continue;
                }

                // Value changed: flush hold-end boundary keyframe first so holds never drift!
                if let Some((hold_frame, hold_tr)) = pending_hold.remove(&scene_id) {
                    let hold_interp = if is_step_node && hold_frame + 1 == frame {
                        crate::Interpolation::Step
                    } else {
                        crate::Interpolation::Linear
                    };
                    if scene
                        .timeline
                        .set_node_keyframe(scene_id, hold_frame, hold_tr, hold_interp)
                        .is_ok()
                    {
                        prev_emitted.insert(scene_id, (hold_frame, hold_tr));
                        animation_keyframes += 1;
                        animated_node_set.insert(scene_id);
                    }
                } else if is_step_node
                    && let Some(&(prev_f, prev_tr)) = prev_emitted.get(&scene_id)
                    && prev_f + 1 == frame
                {
                    let _ = scene.timeline.set_node_keyframe(
                        scene_id,
                        prev_f,
                        prev_tr,
                        crate::Interpolation::Step,
                    );
                }

                let cur_interp = if is_step_node {
                    crate::Interpolation::Step
                } else {
                    crate::Interpolation::Linear
                };
                if scene
                    .timeline
                    .set_node_keyframe(scene_id, frame, tr, cur_interp)
                    .is_ok()
                {
                    prev_emitted.insert(scene_id, (frame, tr));
                    animation_keyframes += 1;
                    animated_node_set.insert(scene_id);
                }
            }
        }
        if animation_keyframes > 0 {
            if !has_existing_timeline {
                let _ = scene.timeline.set_current_frame(1);
            }
            scene.bump_revision();
        }
    }

    Ok(GlbImportReport {
        imported_ids,
        textures_loaded: tex_count,
        animation_keyframes,
        animated_nodes: animated_node_set.len(),
        bounds,
    })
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
        let mut by_node_frame: std::collections::BTreeMap<
            (u64, u32),
            (crate::Transform3D, crate::Interpolation),
        > = std::collections::BTreeMap::new();
        for ch in channels {
            let Some(ni) = ch["target"]["node"].as_u64().map(|v| v as usize) else { continue };
            let Some(si) = ch["sampler"].as_u64().map(|v| v as usize) else { continue };
            let Some(path) = ch["target"]["path"].as_str() else { continue };
            let Some(node_name) = nodes.get(ni).and_then(|n| n["name"].as_str()) else { continue };
            let Some(&node_id) = node_ids_by_name.get(node_name) else { continue };
            let Some(base_t) = scene.nodes.iter().find(|n| n.id == node_id).map(|n| n.transform) else { continue };
            let Some(sampler) = samplers.get(si) else { continue };
            let interp = match sampler["interpolation"].as_str() {
                Some("STEP") => crate::Interpolation::Step,
                _ => crate::Interpolation::Linear,
            };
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
                        let entry = by_node_frame.entry((node_id, f)).or_insert((base_t, interp));
                        entry.0.position = v;
                        if interp == crate::Interpolation::Step {
                            entry.1 = crate::Interpolation::Step;
                        }
                    }
                }
                "rotation" => {
                    let vals = read_vec4_accessor(accs, bvs, bin, out_acc);
                    for (t, q) in times.into_iter().zip(vals) {
                        let f = ((t * fps).round().max(0.0) as u32).saturating_add(1);
                        let quat = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
                        let (rx, ry, rz) = quat.to_euler(glam::EulerRot::XYZ);
                        let entry = by_node_frame.entry((node_id, f)).or_insert((base_t, interp));
                        entry.0.rotation_deg = [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()];
                        if interp == crate::Interpolation::Step {
                            entry.1 = crate::Interpolation::Step;
                        }
                    }
                }
                "scale" => {
                    let vals = read_vec3_accessor(accs, bvs, bin, out_acc);
                    for (t, v) in times.into_iter().zip(vals) {
                        let f = ((t * fps).round().max(0.0) as u32).saturating_add(1);
                        let entry = by_node_frame.entry((node_id, f)).or_insert((base_t, interp));
                        entry.0.scale = v;
                        if interp == crate::Interpolation::Step {
                            entry.1 = crate::Interpolation::Step;
                        }
                    }
                }
                _ => {}
            }
        }
        for ((node_id, frame), (tr, interp)) in by_node_frame {
            if scene
                .timeline
                .set_node_keyframe(node_id, frame, tr, interp)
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
        assert_eq!(m.occlusion_uv_set, 1);
        assert!(!m.double_sided);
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

    #[test]
    fn glb_draco_compressed_mesh_imports_positions_normals_uvs_and_transforms() -> Result<()> {
        use draco_core::{
            DataType, EncoderOptions, GeometryAttributeType, Mesh as DracoMesh, MeshEncoder,
            PointAttribute, PointIndex,
        };
        use image::ImageEncoder;

        let src_mesh = crate::mesh::box_mesh(1.0, 2.0, 3.0);
        let n_verts = src_mesh.vertices.len();

        let mut drc = DracoMesh::new();
        let mut pos_att = PointAttribute::new();
        pos_att.init(GeometryAttributeType::Position, 3, DataType::Float32, false, n_verts);
        let mut norm_att = PointAttribute::new();
        norm_att.init(GeometryAttributeType::Normal, 3, DataType::Float32, false, n_verts);
        let mut uv_att = PointAttribute::new();
        uv_att.init(GeometryAttributeType::TexCoord, 2, DataType::Float32, false, n_verts);
        for (i, v) in src_mesh.vertices.iter().enumerate() {
            for (c, f) in v.pos.iter().enumerate() {
                pos_att.buffer_mut().write(i * 12 + c * 4, &f.to_le_bytes());
            }
            for (c, f) in v.normal.iter().enumerate() {
                norm_att.buffer_mut().write(i * 12 + c * 4, &f.to_le_bytes());
            }
            for (c, f) in v.uv.iter().enumerate() {
                uv_att.buffer_mut().write(i * 8 + c * 4, &f.to_le_bytes());
            }
        }
        let pos_uid = drc.add_attribute(pos_att) as u32;
        let norm_uid = drc.add_attribute(norm_att) as u32;
        let uv_uid = drc.add_attribute(uv_att) as u32;
        for tri in src_mesh.indices.chunks_exact(3) {
            drc.add_face([PointIndex(tri[0]), PointIndex(tri[1]), PointIndex(tri[2])]);
        }

        let mut opts = EncoderOptions::new();
        opts.set_attribute_int(pos_uid as i32, "quantization_bits", 14);
        opts.set_attribute_int(norm_uid as i32, "quantization_bits", 10);
        opts.set_attribute_int(uv_uid as i32, "quantization_bits", 12);
        let drc_bytes = MeshEncoder::encode_to_vec(drc, &opts)
            .map_err(|e| anyhow::anyhow!("draco encode failed: {e}"))?;

        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[200, 80, 40, 255], 1, 1, image::ExtendedColorType::Rgba8)?;

        let mut bin = drc_bytes.clone();
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let png_off = bin.len();
        bin.extend_from_slice(&png);
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let doc = json!({
            "asset": { "version": "2.0" },
            "extensionsUsed": ["KHR_draco_mesh_compression"],
            "extensionsRequired": ["KHR_draco_mesh_compression"],
            "scene": 0,
            "scenes": [{ "nodes": [0, 1] }],
            "nodes": [
                { "name": "TowerMain", "mesh": 0, "translation": [2.0, 1.0, -3.0] },
                { "name": "TowerClone", "mesh": 0, "translation": [-4.0, 0.0, 5.0] }
            ],
            "meshes": [{
                "name": "HeritageBox",
                "primitives": [{
                    "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                    "indices": 3,
                    "material": 0,
                    "extensions": {
                        "KHR_draco_mesh_compression": {
                            "bufferView": 0,
                            "attributes": {
                                "POSITION": pos_uid,
                                "NORMAL": norm_uid,
                                "TEXCOORD_0": uv_uid
                            }
                        }
                    }
                }]
            }],
            "materials": [{
                "pbrMetallicRoughness": {
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.6
                }
            }],
            "textures": [{ "source": 0 }],
            "images": [{ "bufferView": 1, "mimeType": "image/png" }],
            "accessors": [
                { "componentType": 5126, "count": n_verts, "type": "VEC3" },
                { "componentType": 5126, "count": n_verts, "type": "VEC3" },
                { "componentType": 5126, "count": n_verts, "type": "VEC2" },
                { "componentType": 5125, "count": src_mesh.indices.len(), "type": "SCALAR" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": drc_bytes.len() },
                { "buffer": 0, "byteOffset": png_off, "byteLength": png.len() }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });

        let mut json_bytes = serde_json::to_vec(&doc)?;
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        glb.extend_from_slice(&GLB_VERSION.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin);

        let path = std::env::temp_dir().join(format!("qa-draco-test-{}.glb", std::process::id()));
        std::fs::write(&path, &glb)?;
        let imported = import_glb_scene_assets(&path);
        let _ = std::fs::remove_file(&path);
        let (meshes, textures) = imported?;

        assert_eq!(meshes.len(), 2);
        assert_eq!(textures.len(), 1);
        assert_eq!(textures[0].rgba, vec![200, 80, 40, 255]);
        assert_eq!(meshes[0].0, "TowerMain");
        assert_eq!(meshes[0].1.triangle_count(), src_mesh.triangle_count());
        assert_eq!(meshes[0].2.base_color_tex, Some(0));
        assert!((meshes[0].1.aabb.min - Vec3::new(1.5, 0.0, -4.5)).length() < 0.01);
        assert!((meshes[0].1.aabb.max - Vec3::new(2.5, 2.0, -1.5)).length() < 0.01);

        assert_eq!(meshes[1].0, "TowerClone");
        assert_eq!(meshes[1].1.triangle_count(), src_mesh.triangle_count());
        assert!((meshes[1].1.aabb.min - Vec3::new(-4.5, -1.0, 3.5)).length() < 0.01);
        assert!((meshes[1].1.aabb.max - Vec3::new(-3.5, 1.0, 6.5)).length() < 0.01);

        // Corrupt Draco bitstream should return a clear error rather than panicking.
        let mut corrupt_doc = doc.clone();
        corrupt_doc["bufferViews"][0]["byteLength"] = json!(8);
        let mut bad_json = serde_json::to_vec(&corrupt_doc)?;
        while bad_json.len() % 4 != 0 {
            bad_json.push(b' ');
        }
        let bad_bin = vec![0xDEu8, 0xAD, 0xBE, 0xEF, 0, 0, 0, 0];
        let bad_total = 12 + 8 + bad_json.len() + 8 + bad_bin.len();
        let mut bad_glb = Vec::with_capacity(bad_total);
        bad_glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        bad_glb.extend_from_slice(&GLB_VERSION.to_le_bytes());
        bad_glb.extend_from_slice(&(bad_total as u32).to_le_bytes());
        bad_glb.extend_from_slice(&(bad_json.len() as u32).to_le_bytes());
        bad_glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        bad_glb.extend_from_slice(&bad_json);
        bad_glb.extend_from_slice(&(bad_bin.len() as u32).to_le_bytes());
        bad_glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        bad_glb.extend_from_slice(&bad_bin);

        let bad_path =
            std::env::temp_dir().join(format!("qa-draco-bad-{}.glb", std::process::id()));
        std::fs::write(&bad_path, &bad_glb)?;
        let err = import_glb_scene_assets(&bad_path).unwrap_err();
        let _ = std::fs::remove_file(&bad_path);
        assert!(
            format!("{err:#}").contains("Draco"),
            "expected Draco error message, got: {err:#}"
        );
        Ok(())
    }

    #[test]
    fn glb_hierarchical_animation_imports_parent_driven_mesh_keyframes() -> Result<()> {
        // Build a GLB where an empty parent group node ("TramParent") is animated
        // (translation + Y rotation) and drives a child mesh node ("TramBody").
        let mesh = crate::mesh::box_mesh(1.0, 0.5, 2.0);
        let mut bin = Vec::new();
        let push = |bin: &mut Vec<u8>, bytes: &[u8]| -> (usize, usize) {
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let off = bin.len();
            bin.extend_from_slice(bytes);
            (off, bytes.len())
        };
        let mut pos_b = Vec::new();
        let mut norm_b = Vec::new();
        for v in &mesh.vertices {
            for f in v.pos {
                pos_b.extend_from_slice(&f.to_le_bytes());
            }
            for f in v.normal {
                norm_b.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mut idx_b = Vec::new();
        for &i in &mesh.indices {
            idx_b.extend_from_slice(&i.to_le_bytes());
        }
        let times_b: Vec<u8> = [0.0f32, 1.0].into_iter().flat_map(f32::to_le_bytes).collect();
        let trans_b: Vec<u8> = [0.0f32, 0.0, 0.0, 4.0, 0.0, -2.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let q0 = Quat::IDENTITY;
        let q1 = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let rot_b: Vec<u8> = [q0.x, q0.y, q0.z, q0.w, q1.x, q1.y, q1.z, q1.w]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();

        let (p_off, p_len) = push(&mut bin, &pos_b);
        let (n_off, n_len) = push(&mut bin, &norm_b);
        let (i_off, i_len) = push(&mut bin, &idx_b);
        let (t_off, t_len) = push(&mut bin, &times_b);
        let (tr_off, tr_len) = push(&mut bin, &trans_b);
        let (r_off, r_len) = push(&mut bin, &rot_b);
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [
                { "name": "TramParent", "children": [1] },
                { "name": "TramBody", "mesh": 0, "translation": [0.0, 1.0, 0.0] }
            ],
            "meshes": [{
                "name": "TramMesh",
                "primitives": [{
                    "attributes": { "POSITION": 0, "NORMAL": 1 },
                    "indices": 2,
                    "material": 0
                }]
            }],
            "materials": [{
                "name": "OutlineMat",
                "doubleSided": false,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.2, 0.5, 0.4, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.5
                }
            }],
            "animations": [{
                "name": "Take 001",
                "channels": [
                    { "sampler": 0, "target": { "node": 0, "path": "translation" } },
                    { "sampler": 1, "target": { "node": 0, "path": "rotation" } }
                ],
                "samplers": [
                    { "input": 3, "interpolation": "LINEAR", "output": 4 },
                    { "input": 3, "interpolation": "LINEAR", "output": 5 }
                ]
            }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": mesh.vertices.len(), "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": mesh.vertices.len(), "type": "VEC3" },
                { "bufferView": 2, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR" },
                { "bufferView": 3, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 4, "componentType": 5126, "count": 2, "type": "VEC3" },
                { "bufferView": 5, "componentType": 5126, "count": 2, "type": "VEC4" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": p_off, "byteLength": p_len },
                { "buffer": 0, "byteOffset": n_off, "byteLength": n_len },
                { "buffer": 0, "byteOffset": i_off, "byteLength": i_len },
                { "buffer": 0, "byteOffset": t_off, "byteLength": t_len },
                { "buffer": 0, "byteOffset": tr_off, "byteLength": tr_len },
                { "buffer": 0, "byteOffset": r_off, "byteLength": r_len }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let mut json_b = serde_json::to_vec(&doc)?;
        while json_b.len() % 4 != 0 {
            json_b.push(b' ');
        }
        let total = 12 + 8 + json_b.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        glb.extend_from_slice(&GLB_VERSION.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_b.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        glb.extend_from_slice(&json_b);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin);

        let path = std::env::temp_dir().join(format!("qa-hier-anim-{}.glb", std::process::id()));
        std::fs::write(&path, &glb)?;
        let mut scene = Scene3D::new("hier");
        let report = import_glb_into_scene(&path, &mut scene, 24.0);
        let _ = std::fs::remove_file(&path);
        let report = report?;

        assert_eq!(report.imported_ids.len(), 1);
        assert_eq!(report.animated_nodes, 1);
        assert!(report.animation_keyframes >= 20);
        assert!(!scene.nodes[0].material.double_sided);

        // Frame 1: at (0, 1, 0), rot_y ≈ 0°
        let f1 = scene.timeline.evaluate_scene(&scene, 1);
        assert!((Vec3::from_array(f1.nodes[0].transform.position) - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-3);
        // Last frame (25): at (4, 1, -2), rot_y ≈ 90°
        let end = scene.timeline.frame_end;
        let f_end = scene.timeline.evaluate_scene(&scene, end);
        assert!((Vec3::from_array(f_end.nodes[0].transform.position) - Vec3::new(4.0, 1.0, -2.0)).length() < 1e-2);
        assert!((f_end.nodes[0].transform.rotation_deg[1] - 90.0).abs() < 1.0);
        Ok(())
    }

    #[test]
    fn glb_animation_import_preserves_project_timeline_and_hold_step_boundaries() -> Result<()> {
        let mesh = crate::mesh::box_mesh(0.4, 0.4, 0.4);
        let mut bin = Vec::<u8>::new();
        let pad4 = |b: &mut Vec<u8>| {
            while b.len() % 4 != 0 {
                b.push(0);
            }
        };
        let push_f32s = |b: &mut Vec<u8>, vals: &[f32]| -> (usize, usize) {
            pad4(b);
            let off = b.len();
            for &v in vals {
                b.extend_from_slice(&v.to_le_bytes());
            }
            (off, b.len() - off)
        };
        let push_u32s = |b: &mut Vec<u8>, vals: &[u32]| -> (usize, usize) {
            pad4(b);
            let off = b.len();
            for &v in vals {
                b.extend_from_slice(&v.to_le_bytes());
            }
            (off, b.len() - off)
        };

        let pos: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.pos).collect();
        let nrm: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.normal).collect();
        let (p_off, p_len) = push_f32s(&mut bin, &pos);
        let (n_off, n_len) = push_f32s(&mut bin, &nrm);
        let (i_off, i_len) = push_u32s(&mut bin, &mesh.indices);

        // STEP animation: holds at X=0.0 from 0.0s..0.5s, jumps to X=5.0 at 0.5s, holds until 1.0s
        let (t_off, t_len) = push_f32s(&mut bin, &[0.0, 0.5, 1.0]);
        let (tr_off, tr_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 5.0, 0.0, 0.0]);
        pad4(&mut bin);

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "Stepper", "mesh": 0 }],
            "meshes": [{
                "name": "Box",
                "primitives": [{ "attributes": { "POSITION": 0, "NORMAL": 1 }, "indices": 2 }]
            }],
            "animations": [{
                "name": "StepHold",
                "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }],
                "samplers": [{ "input": 3, "interpolation": "STEP", "output": 4 }]
            }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": mesh.vertices.len(), "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": mesh.vertices.len(), "type": "VEC3" },
                { "bufferView": 2, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR" },
                { "bufferView": 3, "componentType": 5126, "count": 3, "type": "SCALAR" },
                { "bufferView": 4, "componentType": 5126, "count": 3, "type": "VEC3" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": p_off, "byteLength": p_len },
                { "buffer": 0, "byteOffset": n_off, "byteLength": n_len },
                { "buffer": 0, "byteOffset": i_off, "byteLength": i_len },
                { "buffer": 0, "byteOffset": t_off, "byteLength": t_len },
                { "buffer": 0, "byteOffset": tr_off, "byteLength": tr_len }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let mut json_b = serde_json::to_vec(&doc)?;
        while json_b.len() % 4 != 0 {
            json_b.push(b' ');
        }
        let total = 12 + 8 + json_b.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        glb.extend_from_slice(&GLB_VERSION.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_b.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        glb.extend_from_slice(&json_b);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin);

        let path = std::env::temp_dir().join(format!("qa-step-hold-{}.glb", std::process::id()));
        std::fs::write(&path, &glb)?;

        // Existing project timeline: 30 FPS, frames 5..=180, current frame 12
        let mut scene = Scene3D::new("existing_project");
        let existing_id = scene.add_primitive(crate::PrimitiveKind::Cube);
        scene.timeline.set_range(Some(30), Some(5), Some(180))?;
        scene.timeline.set_current_frame(12)?;
        scene.timeline.set_node_keyframe(
            existing_id,
            5,
            scene.nodes[0].transform,
            crate::Interpolation::Linear,
        )?;

        let report = import_glb_into_scene(&path, &mut scene, 24.0);
        let _ = std::fs::remove_file(&path);
        let report = report?;
        let imported_id = report.imported_ids[0];

        // 1. Existing project FPS / range / current_frame MUST NOT be overwritten
        assert_eq!(scene.timeline.fps, 30);
        assert_eq!(scene.timeline.frame_start, 5);
        assert_eq!(scene.timeline.frame_end, 180);
        assert_eq!(scene.timeline.current_frame, 12);

        // 2. Hold plateau & STEP boundary preserved: frames 1..=15 (and sub-frame 15.5) stay at X=0.0, then frame 16 jumps to X=5.0
        for &f in &[1.0f32, 8.0, 14.0, 15.0, 15.5] {
            let x = scene.timeline.evaluate_pose_at(&scene, f).node_transforms[&imported_id].position[0];
            assert!(x.abs() < 1e-3, "expected hold at X=0.0 on frame {f}, got {x}");
        }
        for &f in &[16.0f32, 24.0, 31.0] {
            let x = scene.timeline.evaluate_pose_at(&scene, f).node_transforms[&imported_id].position[0];
            assert!((x - 5.0).abs() < 1e-3, "expected stepped X=5.0 on frame {f}, got {x}");
        }
        Ok(())
    }

    #[test]
    fn glb_linear_hold_then_move_preserves_hold_boundary_without_early_drift() -> Result<()> {
        let mesh = crate::mesh::box_mesh(0.4, 0.4, 0.4);
        let mut bin = Vec::<u8>::new();
        let pad4 = |b: &mut Vec<u8>| {
            while b.len() % 4 != 0 {
                b.push(0);
            }
        };
        let push_f32s = |b: &mut Vec<u8>, vals: &[f32]| -> (usize, usize) {
            pad4(b);
            let off = b.len();
            for &v in vals {
                b.extend_from_slice(&v.to_le_bytes());
            }
            (off, b.len() - off)
        };
        let push_u32s = |b: &mut Vec<u8>, vals: &[u32]| -> (usize, usize) {
            pad4(b);
            let off = b.len();
            for &v in vals {
                b.extend_from_slice(&v.to_le_bytes());
            }
            (off, b.len() - off)
        };

        let pos: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.pos).collect();
        let nrm: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.normal).collect();
        let (p_off, p_len) = push_f32s(&mut bin, &pos);
        let (n_off, n_len) = push_f32s(&mut bin, &nrm);
        let (i_off, i_len) = push_u32s(&mut bin, &mesh.indices);

        // Pure LINEAR animation: holds flat at X=0.0 across 0.0s..0.5s, then ramps linearly to X=6.0 at 1.0s
        let (t_off, t_len) = push_f32s(&mut bin, &[0.0, 0.5, 1.0]);
        let (tr_off, tr_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 6.0, 0.0, 0.0]);
        pad4(&mut bin);

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "LinearHold", "mesh": 0 }],
            "meshes": [{
                "name": "Box",
                "primitives": [{ "attributes": { "POSITION": 0, "NORMAL": 1 }, "indices": 2 }]
            }],
            "animations": [{
                "name": "LinearHoldRamp",
                "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }],
                "samplers": [{ "input": 3, "interpolation": "LINEAR", "output": 4 }]
            }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": mesh.vertices.len(), "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": mesh.vertices.len(), "type": "VEC3" },
                { "bufferView": 2, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR" },
                { "bufferView": 3, "componentType": 5126, "count": 3, "type": "SCALAR" },
                { "bufferView": 4, "componentType": 5126, "count": 3, "type": "VEC3" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": p_off, "byteLength": p_len },
                { "buffer": 0, "byteOffset": n_off, "byteLength": n_len },
                { "buffer": 0, "byteOffset": i_off, "byteLength": i_len },
                { "buffer": 0, "byteOffset": t_off, "byteLength": t_len },
                { "buffer": 0, "byteOffset": tr_off, "byteLength": tr_len }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let mut json_b = serde_json::to_vec(&doc)?;
        while json_b.len() % 4 != 0 {
            json_b.push(b' ');
        }
        let total = 12 + 8 + json_b.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        glb.extend_from_slice(&GLB_VERSION.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_b.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        glb.extend_from_slice(&json_b);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin);

        let path = std::env::temp_dir().join(format!("qa-linear-hold-{}.glb", std::process::id()));
        std::fs::write(&path, &glb)?;

        let mut scene = Scene3D::new("linear_hold");
        let report = import_glb_into_scene(&path, &mut scene, 24.0);
        let _ = std::fs::remove_file(&path);
        let report = report?;
        let id = report.imported_ids[0];

        // 24fps: frame 1 = 0.0s, frame 13 = 0.5s -> entire hold plateau must stay at X=0.0 (no early drift!)
        for &f in &[1.0f32, 4.0, 8.0, 12.0, 13.0] {
            let x = scene.timeline.evaluate_pose_at(&scene, f).node_transforms[&id].position[0];
            assert!(x.abs() < 1e-3, "pure LINEAR hold drifted early on frame {f}: x={x}");
        }
        // Frame 19 = 0.75s (midpoint of 0.5..1.0s ramp) -> X=3.0; Frame 25 = 1.0s -> X=6.0
        let x_mid = scene.timeline.evaluate_pose_at(&scene, 19.0).node_transforms[&id].position[0];
        assert!((x_mid - 3.0).abs() < 0.05, "expected linear ramp midpoint x≈3.0 on frame 19, got {x_mid}");
        let x_end = scene.timeline.evaluate_pose_at(&scene, 25.0).node_transforms[&id].position[0];
        assert!((x_end - 6.0).abs() < 1e-3, "expected end x=6.0 on frame 25, got {x_end}");
        Ok(())
    }
}

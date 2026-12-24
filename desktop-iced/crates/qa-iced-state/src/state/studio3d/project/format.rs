//! Q3D v1 (plain) / v2 (stack) / v3 (polygon, curve, CSG): signature, gzip stream (CRC32), length-prefixed JSON metadata,
//! little-endian mesh buffers, raw RGBA8 textures and baked RGBA16F environment.
//! No embedded paths, external references or executable data.
use super::Document;
use anyhow::{Context, Result, ensure};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use qa_3d_core::{Environment, MeshData, Scene3D, Vertex3D};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"Q3D\0\x01\0\0\0";
const STACK_MAGIC: &[u8; 8] = b"Q3D\0\x02\0\0\0";
const MODEL_MAGIC: &[u8; 8] = b"Q3D\0\x03\0\0\0";
const MAX_META: usize = 16 << 20;
const MAX_DATA: usize = 512 << 20;

#[derive(Serialize, Deserialize)]
struct Sky {
    name: String,
    width: u32,
    diffuse: [[f32; 4]; 9],
}

impl Sky {
    fn layout(&self) -> Result<(u32, usize)> {
        let w = self.width;
        ensure!(
            w.is_power_of_two() && (4..=1024).contains(&w),
            "环境光尺寸无效"
        );
        let levels = w.ilog2().min(6) + 1;
        let words = (0..levels)
            .map(|i| (w >> i) * ((w / 2) >> i).max(1) * 4)
            .sum::<u32>();
        Ok((levels, words as usize))
    }
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    document: Document,
    meshes: Vec<(usize, usize)>,
    sky: Option<Sky>,
}

fn account_evaluated_mesh(budget: &mut usize, mesh: &MeshData) -> Result<()> {
    let bytes = mesh.vertices.len() * 32 + mesh.indices.len() * 4;
    *budget = budget
        .checked_sub(bytes)
        .context("工程修改器结果超过 512 MiB")?;
    Ok(())
}

impl Manifest {
    fn validate(&self) -> Result<()> {
        let s = &self.document.scene;
        ensure!(
            s.nodes.len() <= 50_000 && s.nodes.len() == self.meshes.len(),
            "工程节点数量无效"
        );
        ensure!((1..(1u64 << 53)).contains(&s.next_id), "无效的对象编号");
        ensure!(
            s.snap_step == 0. || (0.001..=100.).contains(&s.snap_step),
            "无效的吸附步长"
        );
        for cam in std::iter::once(s.camera).chain(self.document.initial_camera) {
            ensure!(
                cam.distance > 0. && (1.0..179.).contains(&cam.fov_y_deg),
                "相机参数无效"
            );
        }
        let mut parents = HashMap::new();
        let mut budget = MAX_DATA;
        let mut reserve = |n: usize, size: usize| -> Result<()> {
            ensure!(n <= budget / size, "工程数据超过 512 MiB");
            budget -= n * size;
            Ok(())
        };
        for (n, &(vertices, indices)) in s.nodes.iter().zip(&self.meshes) {
            ensure!(
                n.id > 0 && n.id < s.next_id && parents.insert(n.id, n.parent_id).is_none(),
                "重复或无效的对象编号"
            );
            ensure!(
                n.mesh.vertices.is_empty() && n.mesh.indices.is_empty(),
                "工程清单中不能内嵌网格"
            );
            ensure!(
                indices % 3 == 0
                    && if n.is_group {
                        vertices == 0 && indices == 0
                    } else {
                        vertices > 0 && indices > 0
                    },
                "网格尺寸无效"
            );
            ensure!(!n.is_group || n.modifiers.is_empty(), "组合不能有修改器");
            reserve(vertices, 32)?;
            reserve(indices, 4)?;
            let m = &n.material;
            for slot in [
                m.base_color_tex,
                m.emissive_tex,
                m.normal_tex,
                m.metallic_roughness_tex,
                m.occlusion_tex,
            ]
            .into_iter()
            .flatten()
            {
                ensure!((slot as usize) < s.textures.len(), "材质引用了缺失的贴图");
            }
            ensure!(
                n.transform.matrix().inverse().is_finite(),
                "不可逆的对象变换"
            );
        }
        for n in &s.nodes {
            let mut next = n.parent_id;
            let mut depth = 0;
            while let Some(parent) = next {
                depth += 1;
                ensure!(depth <= 256 && parent != n.id, "层级过深或存在循环父级");
                next = *parents.get(&parent).context("父级不存在")?;
            }
        }
        let mut selected = HashSet::new();
        ensure!(
            s.selected_id.is_some() || s.secondary_ids.is_empty(),
            "缺少活动对象"
        );
        for id in s.selected_ids() {
            ensure!(
                parents.contains_key(&id) && selected.insert(id),
                "选中对象无效"
            );
        }
        for t in &s.textures {
            ensure!(
                (1..=2048).contains(&t.width) && (1..=2048).contains(&t.height),
                "贴图尺寸无效"
            );
            reserve((t.width * t.height) as usize, 4)?;
        }
        if let Some(sky) = &self.sky {
            reserve(sky.layout()?.1, 2)?;
        }
        Ok(())
    }
}

fn check_mesh(mesh: &MeshData) -> Result<()> {
    ensure!(
        mesh.indices
            .iter()
            .all(|&i| (i as usize) < mesh.vertices.len()),
        "三角形索引超出范围"
    );
    ensure!(
        mesh.vertices.iter().all(|v| v
            .pos
            .into_iter()
            .chain(v.normal)
            .chain(v.uv)
            .all(f32::is_finite)),
        "顶点数据无效"
    );
    Ok(())
}

// Consume the detached snapshot rather than duplicating large buffers in the encoder.
fn encode(mut doc: Document, file: &mut File) -> Result<()> {
    let mut meshes = Vec::new();
    let mut buffers = Vec::new();
    let mut evaluated = MAX_DATA;
    doc.scene.restore_inputs();
    let mut magic = if doc.scene.nodes.iter().any(|n| n.needs_v3()) {
        MODEL_MAGIC
    } else {
        MAGIC
    };
    for node in &mut doc.scene.nodes {
        if !node.modifiers.is_empty() {
            if magic == MAGIC {
                magic = STACK_MAGIC;
            }
            check_mesh(&node.mesh)?;
            account_evaluated_mesh(&mut evaluated, &node.mesh)?;
            node.mesh = node.base_mesh().clone();
        }
        let mesh = &mut node.mesh;
        check_mesh(mesh)?;
        meshes.push((mesh.vertices.len(), mesh.indices.len()));
        buffers.push((
            std::mem::take(&mut mesh.vertices),
            std::mem::take(&mut mesh.indices),
        ));
    }
    let env = doc.scene.environment.take();
    let sky = env.as_ref().map(|e| Sky {
        name: e.name.clone(),
        width: e.width,
        diffuse: e.diffuse,
    });
    let manifest = Manifest {
        document: doc,
        meshes,
        sky,
    };
    manifest.validate()?;
    let meta = serde_json::to_vec(&manifest)?;
    ensure!(meta.len() <= MAX_META, "工程清单超过 16 MiB");
    // serde_json encodes non-finite floats as null. Never replace a good file with unreadable data.
    serde_json::from_slice::<Manifest>(&meta)?.validate()?;
    file.write_all(magic)?;
    let mut out = BufWriter::with_capacity(64 << 10, GzEncoder::new(file, Compression::fast()));
    out.write_all(&(meta.len() as u32).to_le_bytes())?;
    out.write_all(&meta)?;
    for (vertices, indices) in buffers {
        for v in vertices {
            for x in v.pos.into_iter().chain(v.normal).chain(v.uv) {
                out.write_all(&x.to_le_bytes())?;
            }
        }
        for i in indices {
            out.write_all(&i.to_le_bytes())?;
        }
    }
    for t in &manifest.document.scene.textures {
        ensure!(
            t.rgba.len() == (t.width * t.height * 4) as usize,
            "贴图像素不完整"
        );
        out.write_all(&t.rgba)?;
    }
    if let (Some(e), Some(sky)) = (env, manifest.sky) {
        ensure!(
            sky.layout()? == (e.levels, e.rgba16.len()),
            "环境数据不完整"
        );
        for x in &e.rgba16 {
            out.write_all(&x.to_le_bytes())?;
        }
    }
    out.into_inner().map_err(|e| e.into_error())?.finish()?;
    Ok(())
}

pub fn save(document: Document, path: &Path, overwrite: bool) -> Result<()> {
    let parent = path.parent().context("工程目录不存在")?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    encode(document, tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    if overwrite {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

fn bytes<const N: usize>(reader: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0; N];
    reader.read_exact(&mut b)?;
    Ok(b)
}

pub fn load(path: &Path) -> Result<Document> {
    let mut file = BufReader::new(File::open(path)?);
    let magic = bytes::<8>(&mut file)?;
    ensure!(
        magic == *MAGIC || magic == *STACK_MAGIC || magic == *MODEL_MAGIC,
        "不是 Q3D 工程或版本不支持"
    );
    let mut input = BufReader::with_capacity(64 << 10, GzDecoder::new(&mut file));
    let size = u32::from_le_bytes(bytes(&mut input)?) as usize;
    ensure!(size <= MAX_META, "工程清单过大");
    let mut meta = vec![0; size];
    input.read_exact(&mut meta)?;
    let mut manifest: Manifest = serde_json::from_slice(&meta)?;
    manifest.validate()?;
    // Reject incompatible manifests before allocating binary mesh and texture data.
    // The header is outside the gzip checksum. A flipped bit turns v2 into v3.
    ensure!(
        magic != *MODEL_MAGIC || manifest.document.scene.nodes.iter().any(|n| n.needs_v3()),
        "Q3D v3 文件头与工程内容不符"
    );
    for node in &manifest.document.scene.nodes {
        ensure!(
            magic == *MODEL_MAGIC || !node.needs_v3(),
            "多边形、曲线和布尔关联需要 Q3D v3"
        );
        ensure!(
            magic != *MAGIC || node.modifiers.is_empty(),
            "修改器需要 Q3D v2 或 v3"
        );
    }
    let Scene3D {
        nodes,
        textures,
        environment,
        ..
    } = &mut manifest.document.scene;
    for (n, (v, i)) in nodes.iter_mut().zip(manifest.meshes) {
        if n.is_group {
            n.mesh.aabb = qa_3d_core::Aabb3::empty();
            n.mesh.aabb.include(Default::default());
            continue;
        }
        for _ in 0..v {
            let mut vertex = Vertex3D::new([0.; 3], [0.; 3], [0.; 2]);
            for x in vertex
                .pos
                .iter_mut()
                .chain(&mut vertex.normal)
                .chain(&mut vertex.uv)
            {
                *x = f32::from_le_bytes(bytes(&mut input)?);
            }
            n.mesh.vertices.push(vertex);
        }
        for _ in 0..i {
            n.mesh.indices.push(u32::from_le_bytes(bytes(&mut input)?));
        }
        check_mesh(&n.mesh)?;
        n.mesh.recompute_aabb();
    }
    for t in textures {
        t.rgba.resize((t.width * t.height * 4) as usize, 0);
        input.read_exact(&mut t.rgba)?;
    }
    if let Some(sky) = manifest.sky {
        let (levels, count) = sky.layout()?;
        let mut rgba16 = Vec::with_capacity(count);
        for _ in 0..count {
            let x = u16::from_le_bytes(bytes(&mut input)?);
            ensure!(x & 0x7c00 != 0x7c00, "环境光像素无效");
            rgba16.push(x);
        }
        *environment = Some(
            Environment {
                name: sky.name,
                id: Environment::next_id(),
                diffuse: sky.diffuse,
                levels,
                width: sky.width,
                rgba16,
            }
            .into(),
        );
    }
    // Read through the gzip trailer, including its checksum, before exposing any state.
    ensure!(
        input.fill_buf()?.is_empty() && file.fill_buf()?.is_empty(),
        "工程尾部存在多余数据"
    );
    let mut evaluated = MAX_DATA;
    for node in &mut manifest.document.scene.nodes {
        if node.needs_v3() {
            node.rebuild_model()?;
            account_evaluated_mesh(&mut evaluated, &node.mesh)?;
        } else if !node.modifiers.is_empty() {
            let stack = std::mem::take(&mut node.modifiers);
            node.set_modifiers(stack)?;
            account_evaluated_mesh(&mut evaluated, &node.mesh)?;
        }
    }
    manifest.document.scene.resolve_booleans()?;
    for n in &manifest.document.scene.nodes {
        if n.model.boolean.is_some() {
            account_evaluated_mesh(&mut evaluated, &n.mesh)?;
        }
    }
    Ok(manifest.document)
}

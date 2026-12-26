//! Q3D v1 (plain) / v2 (stack) / v3 (polygon, curve, CSG) / v4 (deduplicated mesh pool + binary tangents/uv1):
//! signature, gzip stream (CRC32), length-prefixed JSON metadata,
//! little-endian mesh buffers, raw RGBA8 textures and baked RGBA16F environment.
//! No embedded paths, external references or executable data.
use super::Document;
use anyhow::{Context, Result, ensure};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use qa_3d_core::{Environment, MeshData, Scene3D, Vertex3D};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    fs::File,
    hash::{Hash, Hasher},
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"Q3D\0\x01\0\0\0";
const STACK_MAGIC: &[u8; 8] = b"Q3D\0\x02\0\0\0";
const MODEL_MAGIC: &[u8; 8] = b"Q3D\0\x03\0\0\0";
const POOL_MAGIC: &[u8; 8] = b"Q3D\0\x04\0\0\0";
const MAX_META: usize = 16 << 20;
const MAX_DATA: usize = 512 << 20;
/// Cap total expanded vertex/index/tangent/uv1 memory across all instanced nodes on load
/// so shared-pool files can hold large scenes while preventing OOM zip-bombs.
const MAX_EXPANDED_DATA: usize = 2 << 30;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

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
struct PooledMesh {
    vertices: usize,
    indices: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    tangents: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    uv1: usize,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    document: Document,
    /// Legacy v1–v3 per-node `(vertices, indices)`. Empty when `mesh_pool` is used (v4).
    #[serde(default)]
    meshes: Vec<(usize, usize)>,
    /// Q3D v4 content-deduplicated binary mesh pool (vertices, indices, tangents, uv1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mesh_pool: Vec<PooledMesh>,
    /// Q3D v4 per-node index into `mesh_pool` (`None` for group nodes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    node_meshes: Vec<Option<usize>>,
    sky: Option<Sky>,
}

struct MeshBlob {
    vertices: Vec<Vertex3D>,
    indices: Vec<u32>,
    tangents: Vec<[f32; 4]>,
    uv1: Vec<[f32; 2]>,
}

impl MeshBlob {
    fn has_extra_channels(&self) -> bool {
        !self.tangents.is_empty() || !self.uv1.is_empty()
    }

    fn hash_bits(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.vertices.len().hash(&mut h);
        self.indices.len().hash(&mut h);
        self.tangents.len().hash(&mut h);
        self.uv1.len().hash(&mut h);
        for v in &self.vertices {
            for x in v.pos.into_iter().chain(v.normal).chain(v.uv) {
                x.to_bits().hash(&mut h);
            }
        }
        self.indices.hash(&mut h);
        for t in &self.tangents {
            for x in *t {
                x.to_bits().hash(&mut h);
            }
        }
        for u in &self.uv1 {
            for x in *u {
                x.to_bits().hash(&mut h);
            }
        }
        h.finish()
    }

    fn exact_eq(&self, other: &Self) -> bool {
        self.vertices.len() == other.vertices.len()
            && self.indices == other.indices
            && self.tangents.len() == other.tangents.len()
            && self.uv1.len() == other.uv1.len()
            && self.vertices.iter().zip(&other.vertices).all(|(a, b)| {
                a.pos
                    .into_iter()
                    .chain(a.normal)
                    .chain(a.uv)
                    .zip(b.pos.into_iter().chain(b.normal).chain(b.uv))
                    .all(|(x, y)| x.to_bits() == y.to_bits())
            })
            && self
                .tangents
                .iter()
                .zip(&other.tangents)
                .all(|(a, b)| a.into_iter().zip(*b).all(|(x, y)| x.to_bits() == y.to_bits()))
            && self
                .uv1
                .iter()
                .zip(&other.uv1)
                .all(|(a, b)| a.into_iter().zip(*b).all(|(x, y)| x.to_bits() == y.to_bits()))
    }
}

fn account_evaluated_mesh(budget: &mut usize, mesh: &MeshData) -> Result<()> {
    let bytes = mesh.vertices.len() * 32
        + mesh.indices.len() * 4
        + mesh.tangents.len() * 16
        + mesh.uv1.len() * 8;
    *budget = budget
        .checked_sub(bytes)
        .context("工程修改器结果超过 512 MiB")?;
    Ok(())
}

impl Manifest {
    fn uses_pool(&self) -> bool {
        !self.mesh_pool.is_empty() || !self.node_meshes.is_empty()
    }

    fn validate(&self, is_v4: bool) -> Result<()> {
        let s = &self.document.scene;
        ensure!(s.nodes.len() <= 50_000, "工程节点数量无效");
        if is_v4 {
            ensure!(
                self.meshes.is_empty() && self.node_meshes.len() == s.nodes.len(),
                "Q3D v4 网格池清单无效"
            );
            ensure!(
                !self.mesh_pool.is_empty() || s.nodes.iter().all(|n| n.is_group),
                "Q3D v4 缺少共享网格池"
            );
        } else {
            ensure!(
                !self.uses_pool() && s.nodes.len() == self.meshes.len(),
                "工程节点数量无效"
            );
        }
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

        if is_v4 {
            for pm in &self.mesh_pool {
                ensure!(
                    pm.vertices > 0 && pm.indices > 0 && pm.indices % 3 == 0,
                    "网格尺寸无效"
                );
                ensure!(
                    pm.tangents == 0 || pm.tangents == pm.vertices,
                    "切线尺寸无效"
                );
                ensure!(pm.uv1 == 0 || pm.uv1 == pm.vertices, "第二 UV 尺寸无效");
                reserve(pm.vertices, 32)?;
                reserve(pm.indices, 4)?;
                reserve(pm.tangents, 16)?;
                reserve(pm.uv1, 8)?;
            }
            let mut expanded_budget = MAX_EXPANDED_DATA;
            let mut reserve_expanded = |n: usize, size: usize| -> Result<()> {
                ensure!(n <= expanded_budget / size, "工程展开后网格数据超过 2 GiB");
                expanded_budget -= n * size;
                Ok(())
            };
            let mut referenced = vec![false; self.mesh_pool.len()];
            for (n, &mesh_ref) in s.nodes.iter().zip(&self.node_meshes) {
                ensure!(
                    n.id > 0 && n.id < s.next_id && parents.insert(n.id, n.parent_id).is_none(),
                    "重复或无效的对象编号"
                );
                ensure!(
                    n.mesh.vertices.is_empty()
                        && n.mesh.indices.is_empty()
                        && n.mesh.tangents.is_empty()
                        && n.mesh.uv1.is_empty(),
                    "工程清单中不能内嵌网格"
                );
                ensure!(!n.is_group || n.modifiers.is_empty(), "组合不能有修改器");
                if n.is_group {
                    ensure!(mesh_ref.is_none(), "组合不能引用网格");
                } else {
                    let pool_idx = mesh_ref.context("网格缺少共享池引用")?;
                    let pm = self.mesh_pool.get(pool_idx).context("共享网格索引越界")?;
                    referenced[pool_idx] = true;
                    reserve_expanded(pm.vertices, 32)?;
                    reserve_expanded(pm.indices, 4)?;
                    reserve_expanded(pm.tangents, 16)?;
                    reserve_expanded(pm.uv1, 8)?;
                }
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
            ensure!(
                referenced.into_iter().all(|used| used),
                "存在未引用的共享网格"
            );
        } else {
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
    ensure!(
        mesh.tangents.is_empty() || mesh.tangents.len() == mesh.vertices.len(),
        "切线数量与顶点数不匹配"
    );
    ensure!(
        mesh.tangents
            .iter()
            .all(|t| t.iter().all(|x| x.is_finite())),
        "切线数据无效"
    );
    ensure!(
        mesh.uv1.is_empty() || mesh.uv1.len() == mesh.vertices.len(),
        "第二 UV 数量与顶点数不匹配"
    );
    ensure!(
        mesh.uv1.iter().all(|u| u.iter().all(|x| x.is_finite())),
        "第二 UV 数据无效"
    );
    Ok(())
}

fn write_blob(out: &mut impl Write, blob: &MeshBlob) -> Result<()> {
    for v in &blob.vertices {
        for x in v.pos.into_iter().chain(v.normal).chain(v.uv) {
            out.write_all(&x.to_le_bytes())?;
        }
    }
    for &i in &blob.indices {
        out.write_all(&i.to_le_bytes())?;
    }
    for t in &blob.tangents {
        for x in *t {
            out.write_all(&x.to_le_bytes())?;
        }
    }
    for u in &blob.uv1 {
        for x in *u {
            out.write_all(&x.to_le_bytes())?;
        }
    }
    Ok(())
}

// Consume the detached snapshot rather than duplicating large buffers in the encoder.
fn encode(mut doc: Document, file: &mut File) -> Result<()> {
    let mut evaluated = MAX_DATA;
    doc.scene.restore_inputs();
    let mut legacy_magic = if doc.scene.nodes.iter().any(|n| n.needs_v3()) {
        MODEL_MAGIC
    } else {
        MAGIC
    };

    let mut pool_blobs: Vec<MeshBlob> = Vec::new();
    let mut pool_buckets: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut node_meshes: Vec<Option<usize>> = Vec::with_capacity(doc.scene.nodes.len());
    let mut has_extra_channels = false;
    let mut non_group_count = 0usize;

    for node in &mut doc.scene.nodes {
        if !node.modifiers.is_empty() {
            if legacy_magic == MAGIC {
                legacy_magic = STACK_MAGIC;
            }
            check_mesh(&node.mesh)?;
            account_evaluated_mesh(&mut evaluated, &node.mesh)?;
            node.mesh = node.base_mesh().clone();
        }
        let mesh = &mut node.mesh;
        check_mesh(mesh)?;
        let blob = MeshBlob {
            vertices: std::mem::take(&mut mesh.vertices),
            indices: std::mem::take(&mut mesh.indices),
            tangents: std::mem::take(&mut mesh.tangents),
            uv1: std::mem::take(&mut mesh.uv1),
        };
        if node.is_group {
            ensure!(
                blob.vertices.is_empty()
                    && blob.indices.is_empty()
                    && blob.tangents.is_empty()
                    && blob.uv1.is_empty(),
                "网格尺寸无效"
            );
            node_meshes.push(None);
            continue;
        }
        non_group_count += 1;
        has_extra_channels |= blob.has_extra_channels();
        let hash = blob.hash_bits();
        let existing = pool_buckets.get(&hash).and_then(|candidates| {
            candidates
                .iter()
                .copied()
                .find(|&idx| pool_blobs[idx].exact_eq(&blob))
        });
        let pool_idx = if let Some(idx) = existing {
            idx
        } else {
            let idx = pool_blobs.len();
            pool_blobs.push(blob);
            pool_buckets.entry(hash).or_default().push(idx);
            idx
        };
        node_meshes.push(Some(pool_idx));
    }

    let has_duplicates = non_group_count > pool_blobs.len();
    let use_v4 = has_extra_channels || has_duplicates;
    let magic = if use_v4 { POOL_MAGIC } else { legacy_magic };

    let env = doc.scene.environment.take();
    let sky = env.as_ref().map(|e| Sky {
        name: e.name.clone(),
        width: e.width,
        diffuse: e.diffuse,
    });

    let (manifest, ordered_blobs): (Manifest, Vec<MeshBlob>) = if use_v4 {
        let mesh_pool = pool_blobs
            .iter()
            .map(|b| PooledMesh {
                vertices: b.vertices.len(),
                indices: b.indices.len(),
                tangents: b.tangents.len(),
                uv1: b.uv1.len(),
            })
            .collect();
        (
            Manifest {
                document: doc,
                meshes: Vec::new(),
                mesh_pool,
                node_meshes,
                sky,
            },
            pool_blobs,
        )
    } else {
        // Zero duplicates and no extra channels: emit legacy v1/v2/v3 layout byte-for-byte.
        let mut meshes = Vec::with_capacity(node_meshes.len());
        let mut slots: Vec<Option<MeshBlob>> = pool_blobs.into_iter().map(Some).collect();
        let mut legacy_blobs = Vec::with_capacity(node_meshes.len());
        for mesh_ref in node_meshes {
            if let Some(idx) = mesh_ref {
                let b = slots[idx].take().expect("unique legacy mesh");
                meshes.push((b.vertices.len(), b.indices.len()));
                legacy_blobs.push(b);
            } else {
                meshes.push((0, 0));
                legacy_blobs.push(MeshBlob {
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    tangents: Vec::new(),
                    uv1: Vec::new(),
                });
            }
        }
        (
            Manifest {
                document: doc,
                meshes,
                mesh_pool: Vec::new(),
                node_meshes: Vec::new(),
                sky,
            },
            legacy_blobs,
        )
    };

    manifest.validate(use_v4)?;
    let meta = serde_json::to_vec(&manifest)?;
    ensure!(meta.len() <= MAX_META, "工程清单超过 16 MiB");
    // serde_json encodes non-finite floats as null. Never replace a good file with unreadable data.
    serde_json::from_slice::<Manifest>(&meta)?.validate(use_v4)?;
    file.write_all(magic)?;
    let mut out = BufWriter::with_capacity(64 << 10, GzEncoder::new(file, Compression::fast()));
    out.write_all(&(meta.len() as u32).to_le_bytes())?;
    out.write_all(&meta)?;
    for blob in &ordered_blobs {
        write_blob(&mut out, blob)?;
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

fn read_mesh_buffers(
    input: &mut impl Read,
    v_count: usize,
    i_count: usize,
    t_count: usize,
    uv1_count: usize,
) -> Result<MeshData> {
    let mut vertices = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        let mut vertex = Vertex3D::new([0.; 3], [0.; 3], [0.; 2]);
        for x in vertex
            .pos
            .iter_mut()
            .chain(&mut vertex.normal)
            .chain(&mut vertex.uv)
        {
            *x = f32::from_le_bytes(bytes(input)?);
        }
        vertices.push(vertex);
    }
    let mut indices = Vec::with_capacity(i_count);
    for _ in 0..i_count {
        indices.push(u32::from_le_bytes(bytes(input)?));
    }
    let mut tangents = Vec::with_capacity(t_count);
    for _ in 0..t_count {
        tangents.push([
            f32::from_le_bytes(bytes(input)?),
            f32::from_le_bytes(bytes(input)?),
            f32::from_le_bytes(bytes(input)?),
            f32::from_le_bytes(bytes(input)?),
        ]);
    }
    let mut uv1 = Vec::with_capacity(uv1_count);
    for _ in 0..uv1_count {
        uv1.push([
            f32::from_le_bytes(bytes(input)?),
            f32::from_le_bytes(bytes(input)?),
        ]);
    }
    let mut mesh = MeshData::from_parts(vertices, indices);
    mesh.tangents = tangents;
    mesh.uv1 = uv1;
    check_mesh(&mesh)?;
    Ok(mesh)
}

pub fn load(path: &Path) -> Result<Document> {
    let mut file = BufReader::new(File::open(path)?);
    let magic = bytes::<8>(&mut file)?;
    ensure!(
        magic == *MAGIC || magic == *STACK_MAGIC || magic == *MODEL_MAGIC || magic == *POOL_MAGIC,
        "不是 Q3D 工程或版本不支持"
    );
    let is_v4 = magic == *POOL_MAGIC;
    let mut input = BufReader::with_capacity(64 << 10, GzDecoder::new(&mut file));
    let size = u32::from_le_bytes(bytes(&mut input)?) as usize;
    ensure!(size <= MAX_META, "工程清单过大");
    let mut meta = vec![0; size];
    input.read_exact(&mut meta)?;
    let mut manifest: Manifest = serde_json::from_slice(&meta)?;
    manifest.validate(is_v4)?;
    // Reject incompatible manifests before allocating binary mesh and texture data.
    // The header is outside the gzip checksum. A flipped bit turns v2 into v3.
    ensure!(
        magic != *MODEL_MAGIC || manifest.document.scene.nodes.iter().any(|n| n.needs_v3()),
        "Q3D v3 文件头与工程内容不符"
    );
    if !is_v4 {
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
    }
    let Scene3D {
        nodes,
        textures,
        environment,
        ..
    } = &mut manifest.document.scene;
    if is_v4 {
        let mut pool = Vec::with_capacity(manifest.mesh_pool.len());
        for pm in &manifest.mesh_pool {
            pool.push(read_mesh_buffers(
                &mut input,
                pm.vertices,
                pm.indices,
                pm.tangents,
                pm.uv1,
            )?);
        }
        // Track remaining uses so the last referencing node moves instead of cloning.
        let mut remaining = vec![0usize; pool.len()];
        for idx in manifest.node_meshes.iter().flatten() {
            remaining[*idx] += 1;
        }
        let mut pool_slots: Vec<Option<MeshData>> = pool.into_iter().map(Some).collect();
        for (n, mesh_ref) in nodes.iter_mut().zip(manifest.node_meshes) {
            if n.is_group {
                n.mesh.aabb = qa_3d_core::Aabb3::empty();
                n.mesh.aabb.include(Default::default());
                continue;
            }
            let idx = mesh_ref.context("网格缺少共享池引用")?;
            remaining[idx] -= 1;
            n.mesh = if remaining[idx] == 0 {
                pool_slots[idx].take().context("共享网格池状态异常")?
            } else {
                pool_slots[idx]
                    .as_ref()
                    .context("共享网格池状态异常")?
                    .clone()
            };
        }
    } else {
        for (n, (v, i)) in nodes.iter_mut().zip(manifest.meshes) {
            if n.is_group {
                n.mesh.aabb = qa_3d_core::Aabb3::empty();
                n.mesh.aabb.include(Default::default());
                continue;
            }
            let legacy_tangents = std::mem::take(&mut n.mesh.tangents);
            let legacy_uv1 = std::mem::take(&mut n.mesh.uv1);
            let mut mesh = read_mesh_buffers(&mut input, v, i, 0, 0)?;
            if legacy_tangents.len() == mesh.vertices.len() {
                mesh.tangents = legacy_tangents;
            }
            if legacy_uv1.len() == mesh.vertices.len() {
                mesh.uv1 = legacy_uv1;
            }
            check_mesh(&mesh)?;
            n.mesh = mesh;
        }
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

use super::*;
use crate::{Edit, Vertex3D};

impl Scene3D {
    pub(crate) fn deform(&mut self, cmd: Edit) -> Result<()> {
        let selection = self.mesh_edit.as_ref().context("请先进入网格编辑模式")?;
        let node = self
            .selected_node()
            .filter(|n| n.id == selection.object)
            .context("网格已切换")?;
        let t = &selection.topology;
        let center = selection.center().context("请先选择元素")?;
        let mut mesh = node.base_mesh().clone();
        let model = node.transform.matrix();
        let extrude = matches!(cmd, Edit::ExtrudeFaces { .. });
        match cmd {
            Edit::ExtrudeFaces { distance } => {
                ensure!(selection.mode == Element::Face, "请切换到面模式");
                ensure!(
                    (0.000001..=10000.).contains(&distance.abs()),
                    "挤出距离无效"
                );
                t.extrude(&mut mesh, &selection.ids, distance)?;
            }
            Edit::MoveElements { .. } | Edit::ScaleElements { .. } => {
                let vertices = selection.vertices();
                let (shift, scale) = match cmd {
                    Edit::MoveElements { delta } => {
                        let d = model.inverse().transform_vector3(Vec3::from_array(delta));
                        ensure!(d.is_finite() && d != Vec3::ZERO, "移动量无效");
                        (d, 1.)
                    }
                    Edit::ScaleElements { factor } => {
                        ensure!(
                            vertices.len() > 1 && (0.001..=1000.).contains(&factor),
                            "缩放至少需要两个点，倍率应在 0.001–1000 之间"
                        );
                        (Vec3::ZERO, factor)
                    }
                    _ => unreachable!(),
                };
                for (v, &id) in mesh.vertices.iter_mut().zip(&t.render_ids) {
                    if vertices.contains(&id) {
                        let p = t.positions[id];
                        v.pos = (p + shift + (p - center) * (scale - 1.)).to_array();
                    }
                }
            }
            _ => unreachable!(),
        }
        ensure!(
            mesh.vertices
                .iter()
                .all(|v| v.pos.iter().all(|x| x.abs() <= 1e6)),
            "顶点坐标超出范围"
        );
        mesh.recompute_aabb();
        let next = Topology::build(&mesh)?;
        if extrude {
            let added = mesh.triangle_count() - node.base_mesh().triangle_count();
            ensure!(
                next.faces.len() == t.faces.len() + added
                    && next.render_faces.starts_with(&t.render_faces),
                "挤出导致面退化，请增大步长或调整选区"
            );
        } else {
            ensure!(
                next.render_ids == t.render_ids && next.render_faces == t.render_faces,
                "变换会合并顶点或产生退化面"
            );
        }
        // Preserve authored normals away from the edited patch. Keep the normal
        // splits at hard corners, but smooth UV duplicates with the same normal.
        let base = node.base_mesh();
        let mut touched = vec![false; mesh.vertices.len()];
        let mut normals = vec![Vec3::ZERO; mesh.vertices.len()];
        for tri in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from_array(mesh.vertices[tri[i] as usize].pos));
            let n = (b - a).cross(c - a);
            let changed = extrude
                || tri
                    .iter()
                    .any(|&v| base.vertices[v as usize].pos != mesh.vertices[v as usize].pos);
            for &v in tri {
                normals[v as usize] += n;
                touched[v as usize] |= changed;
            }
        }
        let key = |i: usize, v: &Vertex3D| {
            (
                next.render_ids[i],
                (Vec3::from_array(v.normal) * 10000.).round().as_ivec3(),
            )
        };
        let mut sums = HashMap::new();
        for (i, v) in mesh.vertices.iter().enumerate() {
            if v.normal != [0.; 3] {
                let entry = sums.entry(key(i, v)).or_insert((Vec3::ZERO, false));
                entry.0 += normals[i];
                entry.1 |= touched[i];
            }
        }
        for (i, v) in mesh.vertices.iter_mut().enumerate() {
            let (n, changed) = sums.get(&key(i, v)).copied().unwrap_or((normals[i], true));
            if changed && let Some(mut unit) = n.try_normalize() {
                if unit.dot(Vec3::from_array(v.normal)) < 0. {
                    unit = -unit;
                }
                v.normal = unit.to_array();
            }
        }
        self.publish_mesh(mesh, next)
    }

    pub(super) fn publish_mesh(&mut self, mesh: MeshData, next: Topology) -> Result<()> {
        let node = self.selected_node().context("未选择物体")?;
        let mut updated = node.clone();
        updated.source_mesh = None;
        updated.model.primitive = None;
        updated.mesh = mesh;
        updated
            .set_modifiers(node.modifiers.clone())
            .context("变形与当前修改器不兼容，请先停用或移除相关修改器")?;
        *self.selected_node_mut().unwrap() = updated;
        self.elements_mut()?.topology = Arc::new(next);
        self.bump_revision();
        Ok(())
    }
}

impl Topology {
    // Move the selected cap in place so its face IDs remain stable. Only boundary
    // half-edges get side walls. Keep the original UVs on the cap and split the sides.
    fn extrude(&self, m: &mut MeshData, faces: &BTreeSet<usize>, distance: f32) -> Result<()> {
        let seed = *faces.first().context("未选择面")?;
        let n = self.normal(seed);
        let mut boundary = Vec::new();
        let mut outgoing = BTreeSet::new();
        let mut reached = BTreeSet::from([seed]);
        let mut todo = vec![seed];
        while let Some(f) = todo.pop() {
            ensure!(self.normal(f).dot(n) > 0.999999, "仅支持同向共面的连续区域");
            for h in &self.halves[3 * f..3 * f + 3] {
                if let Some(next) = h
                    .twin
                    .map(|i| self.halves[i].face)
                    .filter(|i| faces.contains(i))
                {
                    if reached.insert(next) {
                        todo.push(next);
                    }
                } else {
                    ensure!(outgoing.insert(h.origin), "选区边界自接触");
                    boundary.push([
                        self.positions[h.origin],
                        self.positions[self.halves[h.next].origin],
                    ]);
                }
            }
        }
        ensure!(
            reached.len() == faces.len() && !boundary.is_empty(),
            "请选择连续且有边界的面区"
        );
        ensure!(
            m.triangle_count() + 2 * boundary.len() <= 50_000,
            "挤出后超过 5 万面"
        );
        let delta = n * distance;
        let mut cap = HashMap::new();
        for &face in faces {
            let raw = self.render_faces[face];
            for index in &mut m.indices[raw * 3..raw * 3 + 3] {
                let old = *index as usize;
                *index = *cap.entry(old).or_insert_with(|| {
                    let mut v = m.vertices[old];
                    v.pos = (self.positions[self.render_ids[old]] + delta).to_array();
                    m.vertices.push(v);
                    m.vertices.len() as u32 - 1
                });
            }
        }
        for [a, b] in &boundary {
            let start = m.vertices.len() as u32;
            for (p, uv) in [
                (*a, [0., 0.]),
                (*b, [1., 0.]),
                (*b + delta, [1., 1.]),
                (*a + delta, [0., 1.]),
            ] {
                m.vertices.push(Vertex3D::new(p.to_array(), [0.; 3], uv));
            }
            m.indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        }
        super::reshape::compact(m);
        Ok(())
    }
}

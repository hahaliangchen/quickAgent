//! Connectivity-changing edits. Build the replacement and translate its selection
//! before publishing either; a modifier or topology failure leaves the cage intact.
use super::*;
use crate::Edit;

pub(super) enum Target {
    Faces(BTreeSet<usize>),
    Edges(Vec<[u32; 2]>), // render indices; may be distinct on the two sides of a seam
    Vertex(u32),
}
impl Target {
    fn resolve(self, t: &Topology) -> Result<(Element, BTreeSet<usize>)> {
        Ok(match self {
            Self::Faces(ids) => {
                ensure!(ids.iter().all(|&i| i < t.faces.len()), "面选区无效");
                (Element::Face, ids)
            }
            Self::Vertex(i) => (Element::Vertex, BTreeSet::from([t.render_ids[i as usize]])),
            Self::Edges(segments) => {
                let mut keys = BTreeSet::new();
                for pair in segments {
                    let mut ends = pair.map(|v| t.render_ids[v as usize]);
                    ends.sort_unstable();
                    keys.insert(ends);
                }
                let ids: BTreeSet<_> = t
                    .edges
                    .iter()
                    .enumerate()
                    .filter_map(|(i, k)| keys.contains(k).then_some(i))
                    .collect();
                ensure!(ids.len() == keys.len(), "无法恢复新边选区");
                (Element::Edge, ids)
            }
        })
    }
}

impl Scene3D {
    pub(crate) fn reshape(&mut self, command: Edit) -> Result<()> {
        let sel = self.mesh_edit.as_ref().context("请先进入网格编辑模式")?;
        let node = self
            .selected_node()
            .filter(|n| n.id == sel.object)
            .context("网格已切换")?;
        ensure!(!sel.ids.is_empty(), "请先选择元素");
        let t = &sel.topology;
        let mut mesh = node.base_mesh().clone();
        // Normalise face indices once: procedural poles can contain zero-area triangles.
        if mesh.triangle_count() != t.faces.len() {
            mesh.indices = t
                .render_faces
                .iter()
                .flat_map(|&f| mesh.indices[3 * f..3 * f + 3].iter().copied())
                .collect();
        }
        let target = match command {
            Edit::InsetFaces { distance } => sel.inset(&mut mesh, distance)?,
            Edit::SubdivideEdges {} => sel.split(&mut mesh, None)?,
            Edit::LoopCut { axis, ratio } => {
                sel.split(&mut mesh, Some((axis, ratio.unwrap_or(0.5))))?
            }
            Edit::MergeVertices {} => sel.merge(&mut mesh)?,
            Edit::FillHole {} => sel.fill(&mut mesh)?,
            Edit::DeleteFaces {} => sel.remove_faces(&mut mesh)?,
            _ => unreachable!(),
        };
        ensure!(
            mesh.vertices
                .iter()
                .all(|v| v.pos.iter().all(|x| x.abs() <= 1e6)
                    && v.normal.iter().chain(&v.uv).all(|x| x.is_finite())),
            "运算产生无效顶点"
        );
        mesh.recompute_aabb();
        let next = Topology::build(&mesh)?;
        ensure!(
            next.faces.len() == mesh.triangle_count(),
            "编辑会产生退化面，请调整选区或参数"
        );
        next.validate_fans()?;
        let (mode, ids) = target.resolve(&next)?;
        self.publish_mesh(mesh, next)?;
        let selection = self.elements_mut()?;
        selection.mode = mode;
        selection.ids = ids;
        Ok(())
    }
}

impl Topology {
    // Twin checks alone miss pinches: two disconnected face fans can touch at a vertex.
    fn validate_fans(&self) -> Result<()> {
        let mut seen = vec![false; self.halves.len()];
        let mut visited = vec![false; self.positions.len()];
        let mut triangles = BTreeSet::new();
        for mut tri in self.faces.iter().copied() {
            tri.sort_unstable();
            ensure!(triangles.insert(tri), "存在重复三角面");
        }
        for (start, h) in self.halves.iter().enumerate() {
            if seen[start] {
                continue;
            }
            ensure!(!visited[h.origin], "编辑会产生非流形顶点");
            visited[h.origin] = true;
            let mut todo = vec![start];
            while let Some(i) = todo.pop() {
                if std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                let he = &self.halves[i];
                if let Some(j) = he.twin {
                    todo.push(self.halves[j].next);
                }
                let prev = self.halves[he.next].next;
                if let Some(j) = self.halves[prev].twin {
                    todo.push(j);
                }
            }
        }
        Ok(())
    }
}

/// Remove unreferenced render vertices without welding texture seams or hard normals.
pub(super) fn compact(m: &mut MeshData) -> Vec<Option<u32>> {
    let mut remap = vec![None; m.vertices.len()];
    for &id in &m.indices {
        remap[id as usize] = Some(0);
    }
    for (id, index) in remap.iter_mut().flatten().enumerate() {
        *index = id as u32;
    }
    let mut keep = remap.iter();
    m.vertices.retain(|_| keep.next().unwrap().is_some());
    for id in &mut m.indices {
        *id = remap[*id as usize].unwrap();
    }
    remap
}

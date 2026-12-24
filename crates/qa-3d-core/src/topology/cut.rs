//! Conforming edge splits. Use welded positions for connectivity and render
//! endpoints for interpolation so a UV seam gets two distinct texture samples.
use super::{reshape::Target, *};
use crate::Vertex3D;

impl MeshSelection {
    // Walk only the intersection component containing the seed. On a triangulated
    // cage a cut crosses face diagonals too; never cut another disconnected shell.
    fn section(&self, axis: Option<Axis>, ratio: f32) -> Result<HashMap<usize, f32>> {
        let t = &self.topology;
        ensure!(self.ids.len() == 1, "请选择一条跨越切面的边");
        ensure!((0.001..=0.999).contains(&ratio), "环切比例需为 0.001–0.999");
        let seed = *self.ids.first().unwrap();
        let [p, q] = t.edges[seed].map(|i| t.positions[i]);
        let a = axis.map(|x| x as usize).unwrap_or_else(|| {
            let d = (p - q).abs();
            if d.x >= d.y && d.x >= d.z {
                0
            } else if d.y >= d.z {
                1
            } else {
                2
            }
        });
        let level = p[a].min(q[a]) + (q[a] - p[a]).abs() * ratio;
        let eps = (q[a] - p[a]).abs() * 1e-6;
        ensure!(eps > 0., "选中边与切面平行，请更换方向");
        let start = t.halves.iter().find(|h| h.edge == seed).unwrap().face;
        let mut visited = BTreeSet::new();
        let mut cuts = HashMap::new();
        let mut stack = vec![start];
        while let Some(f) = stack.pop() {
            if !visited.insert(f) {
                continue;
            }
            let mut crossings = 0;
            for he in &t.halves[3 * f..3 * f + 3] {
                let [u, v] = t.edges[he.edge].map(|i| t.positions[i][a] - level);
                ensure!(
                    u.abs() > eps && v.abs() > eps,
                    "切面正好经过现有顶点，请调整比例"
                );
                if u.signum() == v.signum() {
                    continue;
                }
                cuts.insert(he.edge, u / (u - v));
                crossings += 1;
                let twin = he.twin.context("截面遇到开放边界，不能形成闭环")?;
                stack.push(t.halves[twin].face);
            }
            ensure!(crossings == 2, "截面无法闭合");
        }
        Ok(cuts)
    }

    pub(super) fn split(
        &self,
        m: &mut MeshData,
        section: Option<(Option<Axis>, f32)>,
    ) -> Result<Target> {
        ensure!(self.mode == Element::Edge, "请先选择边");
        let t = &self.topology;
        let cuts = if let Some((axis, ratio)) = section {
            self.section(axis, ratio)?
        } else {
            self.ids.iter().map(|&id| (id, 0.5)).collect()
        };
        let extra = t
            .halves
            .iter()
            .filter(|h| cuts.contains_key(&h.edge))
            .count();
        ensure!(extra + t.faces.len() <= 50_000, "切分后超过 5 万三角面");
        let mut cache = HashMap::new();
        let mut selected = Vec::new();
        let mut out = Vec::with_capacity((extra + t.faces.len()) * 3);
        for (f, tri) in m.indices.chunks_exact(3).enumerate() {
            let mut mid = [None; 3];
            for i in 0..3 {
                let edge = t.halves[f * 3 + i].edge;
                let Some(&k) = cuts.get(&edge) else { continue };
                let [lo, hi] = t.edges[edge];
                let (mut x, mut y) = (tri[i], tri[(i + 1) % 3]);
                if t.render_ids[x as usize] != lo {
                    std::mem::swap(&mut x, &mut y);
                }
                let index = *cache.entry((x, y)).or_insert_with(|| {
                    let a = m.vertices[x as usize];
                    let b = m.vertices[y as usize];
                    let p = t.positions[lo].lerp(t.positions[hi], k);
                    let n = Vec3::from_array(a.normal)
                        .lerp(Vec3::from_array(b.normal), k)
                        .normalize_or_zero();
                    let uv = [0, 1].map(|j| a.uv[j] * (1. - k) + b.uv[j] * k);
                    m.vertices
                        .push(Vertex3D::new(p.to_array(), n.to_array(), uv));
                    (m.vertices.len() - 1) as u32
                });
                mid[i] = Some(index);
                if section.is_none() {
                    selected.extend([[x, index], [index, y]]);
                }
            }
            match mid.iter().flatten().count() {
                0 => out.extend_from_slice(tri),
                1 => {
                    let i = mid.iter().position(Option::is_some).unwrap();
                    let [a, b, c] = [0, 1, 2].map(|j| tri[(i + j) % 3]);
                    let x = mid[i].unwrap();
                    out.extend([a, x, c, x, b, c]);
                }
                2 => {
                    let i = (mid.iter().position(Option::is_none).unwrap() + 1) % 3;
                    let [a, b, c] = [0, 1, 2].map(|j| tri[(i + j) % 3]);
                    let (x, y) = (mid[i].unwrap(), mid[(i + 1) % 3].unwrap());
                    out.extend([x, b, y, a, x, y, a, y, c]);
                    if section.is_some() {
                        selected.push([x, y]);
                    }
                }
                _ => {
                    let [a, b, c] = [tri[0], tri[1], tri[2]];
                    let [x, y, z] = mid.map(Option::unwrap);
                    out.extend([a, x, z, b, y, x, c, z, y, x, y, z]);
                }
            }
        }
        m.indices = out;
        Ok(Target::Edges(selected))
    }
}

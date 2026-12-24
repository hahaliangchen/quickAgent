//! Edits on selected planar patches and boundary loops.
use super::{
    reshape::{Target, compact},
    *,
};
use crate::Vertex3D;
use std::collections::HashSet;

fn cycle(next: &HashMap<usize, usize>, start: usize) -> Result<Vec<usize>> {
    let mut ring = vec![start];
    let mut v = start;
    loop {
        v = *next.get(&v).context("边界不闭合")?;
        if v == start {
            break;
        }
        ensure!(ring.len() < next.len(), "边界存在分叉");
        ring.push(v);
    }
    ensure!(ring.len() >= 3, "至少需要三条边");
    Ok(ring)
}

impl MeshSelection {
    pub(super) fn remove_faces(&self, m: &mut MeshData) -> Result<Target> {
        ensure!(self.mode == Element::Face, "请先选择面");
        let t = &self.topology;
        ensure!(self.ids.len() < t.faces.len(), "不能移除整个网格");
        let mut border = Vec::new();
        let mut keep = Vec::new();
        for (f, tri) in m.indices.chunks_exact(3).enumerate() {
            if self.ids.contains(&f) {
                continue;
            }
            for i in 0..3 {
                if let Some(j) = t.halves[f * 3 + i].twin
                    && self.ids.contains(&t.halves[j].face)
                {
                    border.push([tri[i], tri[(i + 1) % 3]]);
                }
            }
            keep.extend_from_slice(tri);
        }
        m.indices = keep;
        let remap = compact(m);
        Ok(Target::Edges(
            border
                .into_iter()
                .map(|pair| pair.map(|i| remap[i as usize].unwrap()))
                .collect(),
        ))
    }

    pub(super) fn merge(&self, m: &mut MeshData) -> Result<Target> {
        ensure!(
            self.mode == Element::Vertex && self.ids.len() >= 2,
            "请选择至少两个相连顶点"
        );
        let t = &self.topology;
        let mut neighbors = vec![vec![]; t.positions.len()];
        for &[a, b] in &t.edges {
            if self.ids.contains(&a) && self.ids.contains(&b) {
                neighbors[a].push(b);
                neighbors[b].push(a);
            }
        }
        let mut todo = vec![*self.ids.first().unwrap()];
        let mut seen = HashSet::new();
        while let Some(i) = todo.pop() {
            if seen.insert(i) {
                todo.extend(&neighbors[i]);
            }
        }
        ensure!(seen.len() == self.ids.len(), "仅能合并由边相连的顶点");
        let center = self.center().unwrap();
        for (v, id) in m.vertices.iter_mut().zip(&t.render_ids) {
            if seen.contains(id) {
                v.pos = center.to_array();
            }
        }
        let mut keep = Vec::new();
        let mut merged = None;
        let mut dirty = HashSet::new();
        let mut normals = vec![Vec3::ZERO; m.vertices.len()];
        for (f, tri) in m.indices.chunks_exact(3).enumerate() {
            let moved = t.faces[f].map(|v| seen.contains(&v));
            if moved.iter().filter(|&&x| x).count() > 1 {
                continue;
            }
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from_array(m.vertices[tri[i] as usize].pos));
            let n = (b - a).cross(c - a);
            if let Some(i) = moved.iter().position(|&x| x) {
                ensure!(n.dot(t.normal(f)) > 0., "合并会导致面翻转或退化");
                merged = Some(tri[i]);
                dirty.extend(tri.iter().copied());
            }
            for &id in tri {
                normals[id as usize] += n;
            }
            keep.extend_from_slice(tri);
        }
        for id in dirty {
            let v = &mut m.vertices[id as usize];
            if let Some(n) = normals[id as usize].try_normalize() {
                v.normal = if n.dot(Vec3::from_array(v.normal)) < 0. {
                    -n
                } else {
                    n
                }
                .to_array();
            }
        }
        let index = merged.context("合并会移除整个连通区域")?;
        m.indices = keep;
        let remap = compact(m);
        // Render vertices retain per-corner UVs. The new topology welds their positions.
        Ok(Target::Vertex(remap[index as usize].unwrap()))
    }

    pub(super) fn inset(&self, m: &mut MeshData, distance: f32) -> Result<Target> {
        ensure!(self.mode == Element::Face, "请先选择面");
        ensure!((1e-6..=10000.).contains(&distance), "内插宽度必须为正数");
        let t = &self.topology;
        let seed = *self.ids.first().unwrap();
        let n = t.normal(seed);
        let mut next = HashMap::new();
        let mut sides = Vec::new();
        let mut reached = HashSet::new();
        let mut todo = vec![seed];
        while let Some(f) = todo.pop() {
            if !reached.insert(f) {
                continue;
            }
            ensure!(t.normal(f).dot(n) > 0.999999, "内插要求同向共面区域");
            for i in 0..3 {
                let h = &t.halves[f * 3 + i];
                if let Some(other) = h
                    .twin
                    .map(|j| t.halves[j].face)
                    .filter(|j| self.ids.contains(j))
                {
                    todo.push(other);
                } else {
                    ensure!(
                        next.insert(h.origin, t.halves[h.next].origin).is_none(),
                        "选区边界自接触"
                    );
                    sides.push([m.indices[f * 3 + i], m.indices[f * 3 + (i + 1) % 3]]);
                }
            }
        }
        ensure!(
            reached.len() == self.ids.len() && !next.is_empty(),
            "请选择连续面区"
        );
        let ring = cycle(&next, t.render_ids[sides[0][0] as usize])?;
        ensure!(ring.len() == next.len(), "暂不支持带孔区域内插");
        ensure!(
            m.triangle_count() + 2 * ring.len() <= 50000,
            "内插后超过 5 万面"
        );
        let mut inner = HashMap::new();
        for (i, &id) in ring.iter().enumerate() {
            let p = t.positions[id];
            let a = (p - t.positions[ring[(i + ring.len() - 1) % ring.len()]]).normalize();
            let b = (t.positions[next[&id]] - p).normalize();
            ensure!(
                a.cross(b).dot(n) >= -1e-6 && a.dot(b) > -0.999999,
                "仅支持凸面区域内插"
            );
            // Intersection of the two adjacent inward-offset lines, not radial scaling.
            inner.insert(id, p + n.cross(a + b) * (distance / (1. + a.dot(b))));
        }
        for (&a, &b) in &next {
            ensure!(
                (inner[&b] - inner[&a]).dot(t.positions[b] - t.positions[a]) > 0.,
                "内插过宽，边已相交"
            );
        }
        let mut cap = HashMap::new();
        for &f in &self.ids {
            let mut points = t.faces[f].map(|v| t.positions[v]);
            let [a, b, c] = points;
            let area = (b - a).cross(c - a).dot(n);
            let uv = [0, 1, 2].map(|i| m.vertices[m.indices[3 * f + i] as usize].uv);
            for (i, p) in points.iter_mut().enumerate() {
                let Some(&pos) = inner.get(&t.faces[f][i]) else {
                    continue;
                };
                *p = pos;
                let raw = &mut m.indices[3 * f + i];
                let old = *raw;
                *raw = *cap.entry(old).or_insert_with(|| {
                    let mut v = m.vertices[old as usize];
                    v.pos = pos.to_array();
                    let u = (pos - a).cross(c - a).dot(n) / area;
                    let w = (b - a).cross(pos - a).dot(n) / area;
                    v.uv = [0, 1].map(|j| (1. - u - w) * uv[0][j] + u * uv[1][j] + w * uv[2][j]);
                    m.vertices.push(v);
                    m.vertices.len() as u32 - 1
                });
            }
            let [x, y, z] = points;
            ensure!((y - x).cross(z - x).dot(n) > 0., "内插过宽，内部面会翻转");
        }
        for [a, b] in sides {
            m.indices.extend([a, b, cap[&b], a, cap[&b], cap[&a]]);
        }
        Ok(Target::Faces(self.ids.clone()))
    }

    pub(super) fn fill(&self, m: &mut MeshData) -> Result<Target> {
        ensure!(self.mode == Element::Edge, "请选中孔边");
        let t = &self.topology;
        let mut next = HashMap::new();
        let mut edges = HashMap::new();
        for h in t.halves.iter().filter(|h| h.twin.is_none()) {
            let end = t.halves[h.next].origin;
            // Reverse each exposed half-edge so the new cap has opposite winding.
            ensure!(next.insert(end, h.origin).is_none(), "边界分叉，无法补面");
            edges.insert(end, h.edge);
        }
        let seed = *self.ids.first().unwrap();
        let start = t.edges[seed][0];
        ensure!(next.contains_key(&start), "请选择开放边界上的边");
        let ring = cycle(&next, start)?;
        let boundary: BTreeSet<_> = ring.iter().map(|v| edges[v]).collect();
        ensure!(
            boundary.contains(&seed) && (self.ids.len() == 1 || self.ids == boundary),
            "请选择单条孔边或一个完整孔环"
        );
        ensure!(ring.len() <= 512, "单孔最多支持 512 条边");
        let p: Vec<_> = ring.iter().map(|&i| t.positions[i]).collect();
        let center = p.iter().sum::<Vec3>() / p.len() as f32;
        let area = (0..p.len())
            .map(|i| (p[i] - center).cross(p[(i + 1) % p.len()] - center))
            .sum::<Vec3>();
        let n = area.try_normalize().context("孔边界退化")?;
        let extent = p.iter().map(|x| x.distance(center)).fold(0f32, f32::max);
        ensure!(
            p.iter()
                .all(|&x| (x - center).dot(n).abs() <= extent * 1e-5),
            "仅能补平面孔"
        );
        // Reject the outer contour of an already filled planar sheet.
        for &v in &ring {
            let w = next[&v];
            let old = t.halves.iter().find(|h| h.edge == edges[&v]).unwrap();
            let other = t.positions[t.halves[t.halves[old.next].next].origin];
            ensure!(
                (t.positions[w] - t.positions[v])
                    .cross(other - t.positions[v])
                    .dot(n)
                    <= 0.000001 * extent * extent
                    || (other - center).dot(n).abs() > extent * 1e-5,
                "边界内已有面，不能重复封盖"
            );
        }
        let start = m.vertices.len() as u32;
        let u = (p[1] - p[0]).normalize();
        let v = n.cross(u);
        for &x in &p {
            let uv = [u, v].map(|axis| 0.5 + axis.dot(x - center) / (2. * extent));
            m.vertices
                .push(Vertex3D::new(x.to_array(), n.to_array(), uv));
        }
        let first = m.triangle_count();
        let mut polygon: Vec<_> = (0..p.len()).collect();
        let side = |i: usize, j: usize, k: usize| (p[j] - p[i]).cross(p[k] - p[i]).dot(n);
        let eps = extent * extent * 1e-8;
        while polygon.len() >= 3 {
            let len = polygon.len();
            let mut ear = None;
            for i in 0..len {
                let (a, b, c) = (
                    polygon[(i + len - 1) % len],
                    polygon[i],
                    polygon[(i + 1) % len],
                );
                if side(a, b, c) <= eps {
                    continue;
                }
                if polygon.iter().any(|&k| {
                    k != a
                        && k != b
                        && k != c
                        && side(a, b, k) >= -eps
                        && side(b, c, k) >= -eps
                        && side(c, a, k) >= -eps
                }) {
                    continue;
                }
                m.indices.extend([a, b, c].map(|j| start + j as u32));
                ear = Some(i);
                break;
            }
            polygon.remove(ear.context("无法三角化，请检查孔的边界")?);
        }
        Ok(Target::Faces((first..m.triangle_count()).collect()))
    }
}

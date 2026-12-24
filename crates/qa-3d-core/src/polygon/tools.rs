use super::*;
use std::collections::BTreeMap;

impl Cage {
    /// Walk across opposite edges of incident quads. Propagate the directed start
    /// so non-midpoint cuts cannot zig-zag when adjacent faces reverse winding.
    pub fn strip(&self, seed: [usize; 2]) -> Result<BTreeMap<[usize; 2], usize>> {
        let mut adj: HashMap<_, Vec<_>> = HashMap::new();
        for (i, f) in self.faces.iter().enumerate() {
            for (j, (a, b)) in pairs(f).enumerate() {
                adj.entry(key(a, b)).or_default().push((i, j));
            }
        }
        let mut ring = BTreeMap::new();
        let mut stack = vec![(seed, seed[0])];
        while let Some((e, start)) = stack.pop() {
            if let Some(old) = ring.insert(e, start) {
                ensure!(old == start, "边带方向不一致");
                continue;
            }
            for &(i, j) in adj.get(&e).context("边不存在")? {
                let f = &self.faces[i];
                ensure!(f.len() == 4, "边带遇到非四边形面");
                let (a, b) = (f[(j + 3) % 4], f[(j + 2) % 4]);
                stack.push((key(a, b), if start == f[j] { a } else { b }));
            }
        }
        Ok(ring)
    }
    pub fn cut_strip(&mut self, seed: [usize; 2], ratio: f32) -> Result<Vec<[usize; 2]>> {
        ensure!((0.001..=0.999).contains(&ratio), "环切位置越界");
        let strip = self.strip(seed)?;
        let mut points = BTreeMap::new();
        for (&e, &a) in &strip {
            let b = if a == e[0] { e[1] } else { e[0] };
            points.insert(e, self.positions.len());
            self.positions
                .push(self.positions[a].lerp(self.positions[b], ratio));
        }
        let mut selected = vec![];
        for i in 0..self.faces.len() {
            let f = &self.faces[i];
            let hits: Vec<_> = pairs(f)
                .enumerate()
                .filter(|&(_, (a, b))| strip.contains_key(&key(a, b)))
                .collect();
            if hits.is_empty() {
                continue;
            }
            ensure!(hits.len() == 2, "环切在面内自交");
            let j = hits[0].0;
            let [a, b, c, d] = [0, 1, 2, 3].map(|k| f[(j + k) % 4]);
            let ab = key(a, b);
            let cd = key(c, d);
            let (x, y) = (points[&ab], points[&cd]);
            if !self.uv.is_empty() {
                let [u, v, w, z] = [0, 1, 2, 3].map(|k| self.uv[i][(j + k) % 4]);
                let r = u.lerp(v, if strip[&ab] == a { ratio } else { 1. - ratio });
                let s = w.lerp(z, if strip[&cd] == c { ratio } else { 1. - ratio });
                self.uv[i] = vec![u, r, s, z];
                self.uv.push(vec![r, v, w, s]);
            }
            self.faces[i] = vec![a, x, y, d];
            self.faces.push(vec![x, b, c, y]);
            selected.push(key(x, y));
        }
        for e in std::mem::take(&mut self.creases) {
            if let Some(&x) = points.get(&e) {
                self.creases.extend([key(e[0], x), key(x, e[1])]);
            } else {
                self.creases.push(e);
            }
        }
        Ok(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_cube_cut_and_bevel() -> Result<()> {
        let mut c = Cage::from_mesh(&crate::mesh::box_mesh(1., 1., 1.), true)?;
        assert_eq!(
            (c.positions.len(), c.edges().len(), c.faces.len()),
            (8, 12, 6)
        );
        let first = c.edges()[0];
        let b = crate::bevel::bevel(&c, &[first], 0.03, 3, 0.5, true)?;
        assert!(b.mesh(false)?.triangle_count() > 12);
        assert_eq!(c.cut_strip(first, 0.3)?.len(), 4);
        assert_eq!(c.faces.len(), 10);
        assert_eq!(c.mesh(false)?.triangle_count(), 20);
        Ok(())
    }
    #[test]
    fn concave_polygon() -> Result<()> {
        let c = Cage {
            positions: [[0., 0.], [2., 0.], [2., 2.], [1., 0.5], [0., 2.]]
                .map(|[x, y]| Vec3::new(x, y, 0.))
                .into(),
            faces: vec![vec![0, 1, 2, 3, 4]],
            ..Default::default()
        };
        assert_eq!(c.mesh(false)?.triangle_count(), 3);
        Ok(())
    }
}

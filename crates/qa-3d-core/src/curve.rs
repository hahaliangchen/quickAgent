//! Cubic Bézier sweep. Controls are absolute; tilt is unwrapped in degrees.

use crate::polygon::{Cage, key};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandleMode {
    #[default]
    Auto,
    /// Keep both lengths, taking the axis from the outgoing handle when possible.
    Aligned,
    Free,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Knot {
    pub position: [f32; 3],
    pub left: [f32; 3],
    pub right: [f32; 3],
    pub mode: HandleMode,
    pub scale: f32,
    pub tilt: f32,
}

impl Default for Knot {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            left: [0.0; 3],
            right: [0.0; 3],
            mode: HandleMode::Auto,
            scale: 1.0,
            tilt: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Profile {
    #[default]
    Circle,
    /// Half extents (radius, radius * aspect).
    Rectangle { aspect: f32 },
    /// Simple polygon in units of local radius; omit the duplicate closing point.
    Custom { points: Vec<[f32; 2]> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curve {
    pub points: Vec<Knot>,
    pub closed: bool,
    pub caps: bool,
    pub radius: f32,
    pub sides: u32,
    /// Absolute thickness; zero disables the inner surface.
    pub wall: f32,
    /// Centerline chord error in model units.
    pub tolerance: f32,
    pub profile: Profile,
}

impl Default for Curve {
    fn default() -> Self {
        let mut path = Self {
            points: [[-1., 0., 0.], [0., 1., 0.2], [1., 0., 0.]]
                .map(|position| Knot {
                    position,
                    ..Knot::default()
                })
                .into(),
            closed: false,
            caps: true,
            radius: 0.05,
            sides: 16,
            wall: 0.0,
            tolerance: 0.005,
            profile: Profile::Circle,
        };
        for i in 0..path.points.len() {
            let [left, right] = path.handles(i);
            path.points[i].left = left.to_array();
            path.points[i].right = right.to_array();
        }
        path
    }
}

impl Curve {
    fn handles(&self, i: usize) -> [Vec3; 2] {
        let n = self.points.len();
        let k = &self.points[i];
        let p = Vec3::from(k.position);
        let l = Vec3::from(k.left);
        let r = Vec3::from(k.right);
        let start = !self.closed && i == 0;
        let end = !self.closed && i + 1 == n;
        match k.mode {
            HandleMode::Free => [l, r],
            HandleMode::Aligned => {
                let axis = if end || p == r { p - l } else { r - p };
                let axis = axis.normalize_or_zero();
                [p - axis * p.distance(l), p + axis * p.distance(r)]
            }
            HandleMode::Auto => {
                let mut a = p - Vec3::from(self.points[(i + n - 1) % n].position);
                let mut b = Vec3::from(self.points[(i + 1) % n].position) - p;
                if start {
                    a = b;
                }
                if end {
                    b = a;
                }
                let (la, lb) = (a.length(), b.length());
                let (da, db) = (a.normalize_or_zero(), b.normalize_or_zero());
                let axis = (da + db).normalize_or_zero();
                // Clamp auto-handle lengths on sharp bends with uneven adjacent spans so a long
                // segment doesn't overshoot laterally when meeting a short steep segment.
                let align = da.dot(db).clamp(0.0, 1.0);
                let blend = align * align;
                let min_len = la.min(lb);
                let left_len = (min_len + (la - min_len) * blend) / 3.0;
                let right_len = (min_len + (lb - min_len) * blend) / 3.0;
                [p - axis * left_len, p + axis * right_len]
            }
        }
    }

    fn samples(&self) -> Result<Vec<Sample>> {
        let n = self.points.len();
        let min = if self.closed { 3 } else { 2 };
        ensure!((min..=1024).contains(&n), "曲线点数无效");
        ensure!((1e-5..=1e4).contains(&self.radius), "半径无效");
        ensure!((1e-6..=1e5).contains(&self.tolerance), "曲线容差无效");
        ensure!((0.0..=1e5).contains(&self.wall), "壁厚无效");
        let mut length = 0.0;
        for (i, k) in self.points.iter().enumerate() {
            for v in [k.position, k.left, k.right] {
                ensure!(v.iter().all(|x| x.abs() <= 1e6), "曲线坐标无效");
            }
            let radius = k.scale * self.radius;
            ensure!((1e-5..=1e5).contains(&radius), "截面缩放无效");
            ensure!(k.tilt.abs() <= 36000.0, "倾角无效");
            if i > 0 || self.closed {
                let prev = self.points[(i + n - 1) % n].position;
                let d = Vec3::from(prev).distance(Vec3::from(k.position));
                ensure!(d > 1e-6, "相邻曲线点重合");
                length += d;
            }
        }
        // Limit each share of the closed-frame seam correction to 15 degrees.
        let step = if self.closed {
            length / 12.
        } else {
            f32::INFINITY
        };
        let attrs = |k: &Knot| Vec2::new(k.scale * self.radius, k.tilt);
        let mut out = Vec::new();
        let segments = if self.closed { n } else { n - 1 };
        for i in 0..segments {
            let j = (i + 1) % n;
            let (a, b) = (&self.points[i], &self.points[j]);
            let span = [
                a.position.into(),
                self.handles(i)[1],
                self.handles(j)[0],
                b.position.into(),
            ];
            subdivide(span, attrs(a), attrs(b), self.tolerance, step, 0, &mut out)?;
        }
        transport(&mut out, self.closed)?;
        Ok(out)
    }
}

struct Sample {
    p: Vec3,
    tangent: Vec3,
    axis: Vec3,
    attrs: Vec2, // Local radius and tilt in degrees.
    v: f32,
}

fn bisect(a: Vec3, b: Vec3) -> Result<Vec3> {
    ensure!(a.dot(b) > -0.9999, "曲线存在折返");
    Ok((a + b).normalize())
}

fn subdivide(
    [a, b, c, d]: [Vec3; 4],
    from: Vec2,
    to: Vec2,
    tolerance: f32,
    step: f32,
    depth: u8,
    out: &mut Vec<Sample>,
) -> Result<()> {
    let chord = d - a;
    let len = chord.length();
    let dir = chord.normalize_or_zero();
    let near = |p: Vec3| {
        let offset = p - a;
        (offset - dir * offset.dot(dir).clamp(0., len)).length() <= tolerance
    };
    let start = if b != a {
        b - a
    } else if c != a {
        c - a
    } else {
        chord
    };
    let end = if d != c {
        d - c
    } else if d != b {
        d - b
    } else {
        chord
    };
    let (s, t) = (start.normalize_or_zero(), end.normalize_or_zero());
    if len > step
        || !near(b)
        || !near(c)
        || (from.y - to.y).abs() > 15.
        || s.dot(dir) < 0.98
        || t.dot(dir) < 0.98
    {
        ensure!(depth < 18, "曲线细分过深");
        let ab = (a + b) * 0.5;
        let bc = (b + c) * 0.5;
        let cd = (c + d) * 0.5;
        let l = (ab + bc) * 0.5;
        let r = (bc + cd) * 0.5;
        let mid = (l + r) * 0.5;
        let half = (from + to) * 0.5;
        subdivide([a, ab, l, mid], from, half, tolerance, step, depth + 1, out)?;
        return subdivide([mid, r, cd, d], half, to, tolerance, step, depth + 1, out);
    }
    ensure!(len > 1e-7 && out.len() < 16384, "采样过密");
    let sample = |p, tangent, attrs, v| Sample {
        p,
        tangent,
        attrs,
        v,
        axis: Vec3::ZERO,
    };
    let mut v = 0.;
    if let Some(last) = out.last_mut() {
        last.tangent = bisect(last.tangent, s)?;
        v = last.v;
    } else {
        out.push(sample(a, s, from, v));
    }
    out.push(sample(d, t, to, v + len));
    Ok(())
}

fn transport(rows: &mut [Sample], closed: bool) -> Result<()> {
    let last = rows.len() - 1;
    if closed {
        let seam = bisect(rows[last].tangent, rows[0].tangent)?;
        rows[0].tangent = seam;
        rows[last].tangent = seam;
    }
    let total = rows[last].v;
    let first = rows[0].tangent;
    let up = if first.y.abs() < 0.95 {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let initial = up.cross(first).normalize();
    let (mut x, mut prev) = (initial, first);
    for row in &mut *rows {
        // Shortest rotation from prev to t applied to an orthogonal vector.
        let t = row.tangent;
        let denom = 1. + prev.dot(t);
        ensure!(denom > 1e-5, "曲线转角过大");
        x -= (prev + t) * (x.dot(t) / denom);
        x = t.cross(x).cross(t).normalize_or_zero();
        ensure!(x.length_squared() > 0.9, "曲线标架退化");
        row.axis = x;
        row.v /= total;
        prev = t;
    }
    let roll = if closed {
        first.dot(x.cross(initial)).atan2(x.dot(initial))
    } else {
        0.
    };
    for row in rows {
        let (s, c) = (row.attrs.y.to_radians() + roll * row.v).sin_cos();
        row.axis = row.axis * c + row.tangent.cross(row.axis) * s;
    }
    Ok(())
}

fn intersects(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let lo = a.min(b).max(c.min(d));
    let hi = a.max(b).min(c.max(d));
    if lo.x > hi.x || lo.y > hi.y {
        return false;
    }
    let side = |a: Vec2, b: Vec2, c: Vec2| {
        (b.as_dvec2() - a.as_dvec2()).perp_dot(c.as_dvec2() - a.as_dvec2())
    };
    side(a, b, c) * side(a, b, d) <= 0. && side(c, d, a) * side(c, d, b) <= 0.
}

struct Section {
    outline: Vec<Vec2>,
    inset: Vec<Vec2>,
    u: Vec<f32>,
}

impl Curve {
    fn section(&self, min_radius: f32) -> Result<Section> {
        let mut p: Vec<Vec2> = match &self.profile {
            Profile::Circle => {
                ensure!(self.wall < min_radius, "壁厚过大");
                ensure!((3..=256).contains(&self.sides), "截面边数无效");
                (0..self.sides)
                    .map(|i| Vec2::from_angle(TAU * i as f32 / self.sides as f32))
                    .collect()
            }
            Profile::Rectangle { aspect } => {
                let h = *aspect;
                ensure!((1e-4..=1000.).contains(&h), "截面比例无效");
                vec![
                    Vec2::new(-1., -h),
                    Vec2::new(1., -h),
                    Vec2::new(1., h),
                    Vec2::new(-1., h),
                ]
            }
            Profile::Custom { points } => {
                ensure!((3..=256).contains(&points.len()), "截面点数无效");
                ensure!(
                    points.iter().flatten().all(|v| v.abs() <= 1000.),
                    "截面坐标无效"
                );
                points.iter().copied().map(Vec2::from).collect()
            }
        };
        let n = p.len();
        let area: f64 = (0..n)
            .map(|i| p[i].as_dvec2().perp_dot(p[(i + 1) % n].as_dvec2()))
            .sum();
        ensure!(area.abs() > 1e-10, "截面面积过小");
        if area < 0. {
            p[1..].reverse();
        }
        let mut inset = Vec::with_capacity(n);
        let mut u = vec![0.];
        for i in 0..n {
            let a = p[i] - p[(i + n - 1) % n];
            let b = p[(i + 1) % n] - p[i];
            ensure!(a.length() > 1e-6 && b.length() > 1e-6, "截面点重合");
            u.push(u[i] + b.length());
            let (a, b) = (a.normalize(), b.normalize());
            ensure!(a.perp_dot(b).abs() > 1e-5, "截面转角退化");
            // Parallel polygon offset with mitered corners, or radial circle inset.
            let inward = if self.profile == Profile::Circle {
                -p[i]
            } else {
                let sum = a.perp() + b.perp();
                sum * (2. / sum.length_squared())
            };
            inset.push(inward * self.wall);
        }
        let perimeter = u[n];
        for x in &mut u {
            *x /= perimeter;
        }
        // At the narrowest knot, check the whole offset strip for collisions.
        let mut vertices = p.clone();
        let mut edges = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            edges.push((i, j));
            if self.wall > 0. {
                let a = p[i] + inset[i] / min_radius;
                let b = p[j] + inset[j] / min_radius;
                ensure!(a != p[i] && (b - a).dot(p[j] - p[i]) > 0., "壁厚无效");
                vertices.push(a);
                edges.extend([(n + i, n + j), (i, n + i)]);
            }
        }
        for (i, &(a, b)) in edges.iter().enumerate() {
            for &(c, d) in &edges[..i] {
                if a != c && a != d && b != c && b != d {
                    let hit = intersects(vertices[a], vertices[b], vertices[c], vertices[d]);
                    ensure!(!hit, "截面或内壁自交");
                }
            }
        }
        Ok(Section {
            outline: p,
            inset,
            u,
        })
    }

    /// Sweep into shared rings with per-corner UV seams. Closed paths ignore caps.
    pub fn sweep(&self) -> Result<Cage> {
        crate::eval_guard::check_cancelled()?;
        let rows = self.samples()?;
        let min_radius = rows.iter().map(|r| r.attrs.x).fold(f32::INFINITY, f32::min);
        let section = self.section(min_radius)?;
        let count = rows.len() - usize::from(self.closed);
        let n = section.outline.len();
        let layers = if self.wall > 0. { 2 } else { 1 };
        let stride = layers * n;
        ensure!(count * stride <= 100_000, "扫掠顶点过多");
        let mut cage = Cage::default();
        cage.positions.reserve(count * stride);
        for (i, row) in rows[..count].iter().enumerate() {
            let x = row.axis;
            let y = row.tangent.cross(x);
            let mut local = Vec::with_capacity(stride);
            for layer in 0..layers {
                for j in 0..n {
                    let mut q = section.outline[j] * row.attrs.x;
                    if layer == 1 {
                        q += section.inset[j];
                    }
                    local.push(q);
                    let point = row.p + x * q.x + y * q.y;
                    ensure!(point.abs().max_element() <= 1e7, "扫掠坐标过大");
                    if layer == 1 {
                        ensure!(point != cage.positions[i * stride + j], "壁厚过小");
                    }
                    cage.positions.push(point);
                }
            }
            if self.caps && !self.closed && (i == 0 || i + 1 == count) {
                cap(&mut cage, i * stride, n, &local, i == 0);
            }
        }
        for (i, pair) in rows.windows(2).enumerate() {
            let (v, w) = (pair[0].v, pair[1].v);
            for layer in 0..layers {
                let a = i * stride + layer * n;
                let b = (i + 1) % count * stride + layer * n;
                for j in 0..n {
                    let k = (j + 1) % n;
                    let (u, t) = (section.u[j], section.u[j + 1]);
                    let p = &cage.positions;
                    ensure!(p[a + j] != p[a + k] && p[b + j] != p[b + k], "截面边退化");
                    ensure!(p[a + j] != p[b + j], "扫掠边退化");
                    let mut face = vec![a + j, a + k, b + k, b + j];
                    let mut uv = vec![
                        Vec2::new(u, v),
                        Vec2::new(t, v),
                        Vec2::new(t, w),
                        Vec2::new(u, w),
                    ];
                    if layer == 1 {
                        face.reverse();
                        uv.reverse();
                    }
                    cage.faces.push(face);
                    cage.uv.push(uv);
                    if self.profile != Profile::Circle {
                        cage.creases.push(key(a + j, b + j));
                    }
                }
            }
        }
        cage.creases.sort_unstable();
        cage.validate()?;
        Ok(cage)
    }
}

fn cap(cage: &mut Cage, base: usize, n: usize, local: &[Vec2], start: bool) {
    let min = local.iter().copied().fold(local[0], Vec2::min);
    let max = local.iter().copied().fold(local[0], Vec2::max);
    let mut face = |mut indices: Vec<usize>| {
        if start {
            indices.reverse();
        }
        cage.uv.push(
            indices
                .iter()
                .map(|&i| (local[i] - min) / (max - min))
                .collect(),
        );
        cage.faces
            .push(indices.into_iter().map(|i| base + i).collect());
    };
    if local.len() == n {
        face((0..n).collect());
    }
    for i in 0..n {
        let j = (i + 1) % n;
        cage.creases.push(key(base + i, base + j));
        if local.len() > n {
            face(vec![i, j, n + j, n + i]);
            cage.creases.push(key(base + n + i, base + n + j));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn line() -> Curve {
        let tip = Knot {
            position: [0., 0., 2.],
            ..Knot::default()
        };
        Curve {
            points: vec![Knot::default(), tip],
            radius: 0.25,
            sides: 8,
            ..Curve::default()
        }
    }

    fn manifold(c: &Cage) {
        let mut edges = BTreeMap::new();
        assert_eq!(c.faces.len(), c.uv.len());
        for (face, uv) in c.faces.iter().zip(&c.uv) {
            assert_eq!(face.len(), uv.len());
            assert!(uv.iter().all(|p| p.is_finite()));
            for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                let entry = edges.entry(key(a, b)).or_insert([0, 0]);
                entry[usize::from(a < b)] += 1;
            }
        }
        assert!(edges.values().all(|pair| *pair == [1, 1]));
        let mesh = c.mesh(false).unwrap();
        assert!(mesh.triangle_count() >= c.faces.len());
    }

    #[test]
    fn adaptive_sampling_and_handles() {
        let mut curve = Curve::default();
        let coarse = curve.sweep().unwrap();
        manifold(&coarse);
        curve.tolerance *= 0.1;
        assert!(curve.sweep().unwrap().positions.len() > coarse.positions.len());
        let k = &mut curve.points[1];
        k.mode = HandleMode::Aligned;
        k.left = [0., 0.5, 0.2];
        k.right = [0.3, 1., 0.2];
        assert_eq!(curve.handles(1)[0], Vec3::new(-0.5, 1., 0.2));
        curve.points[1].mode = HandleMode::Free;
        assert_eq!(curve.handles(1)[0], Vec3::new(0., 0.5, 0.2));
    }

    #[test]
    fn hollow_has_opposite_windings_and_annular_caps() {
        let mut curve = line();
        curve.wall = 0.05;
        let cage = curve.sweep().unwrap();
        manifold(&cage);
        assert_eq!(cage.positions.len(), 32);
        assert_eq!(cage.faces.len(), 32);
        for f in &cage.faces {
            assert_eq!(f.len(), 4);
            let p = |i: usize| cage.positions[f[i]];
            let normal = (p(1) - p(0)).cross(p(2) - p(0));
            if f.iter().all(|v| *v < 16) {
                assert!(normal.z < 0.);
            } else if f.iter().all(|v| *v >= 16) {
                assert!(normal.z > 0.);
            } else {
                let radial = p(0).truncate();
                assert_eq!(normal.truncate().dot(radial) > 0., f[0] % 16 < 8);
            }
        }
        curve.caps = false;
        assert_eq!(curve.sweep().unwrap().faces.len(), 16);
    }

    #[test]
    fn straight_twist_taper_and_custom_profile() {
        let mut curve = line();
        curve.profile = Profile::Rectangle { aspect: 0.5 };
        curve.points[1].tilt = 450.;
        curve.points[1].scale = 2.;
        let cage = curve.sweep().unwrap();
        manifold(&cage);
        assert!(cage.positions.len() > 4 * 30);
        let end = cage.positions[cage.positions.len() - 4];
        assert!(end.distance(Vec3::new(0.25, -0.5, 2.)) < 1e-5);
        curve.points[1].tilt = 0.;
        curve.profile = Profile::Custom {
            points: vec![[0., 1.], [1., -1.], [-1., -1.]],
        };
        curve.wall = 0.02;
        manifold(&curve.sweep().unwrap());
    }

    #[test]
    fn nonplanar_loop_welds_seam_but_splits_uv() {
        let mut curve = Curve {
            closed: true,
            ..Curve::default()
        };
        curve.points.push(Knot {
            position: [0.4, -0.8, 1.],
            ..Knot::default()
        });
        let rows = curve.samples().unwrap();
        assert!(rows[0].axis.distance(rows.last().unwrap().axis) < 1e-5);
        let cage = curve.sweep().unwrap();
        manifold(&cage);
        assert_eq!(
            cage.positions.len(),
            (rows.len() - 1) * curve.sides as usize
        );
        assert_eq!(cage.faces.len(), cage.positions.len());
        assert_eq!(cage.uv[0][0], Vec2::ZERO);
        assert_eq!(cage.uv.last().unwrap()[2], Vec2::ONE);
    }

    #[test]
    fn rejects_invalid_inputs() {
        let mut curve = line();
        curve.sides = u32::MAX;
        assert!(curve.sweep().is_err());
        curve.sides = 8;
        curve.wall = 0.3;
        assert!(curve.sweep().is_err());
        curve.wall = 0.;
        curve.profile = Profile::Custom {
            points: vec![[0., 0.], [2., 2.], [0., 2.], [1., 0.]],
        };
        assert!(curve.sweep().is_err());
        curve.profile = Profile::Circle;
        curve.points[1].position = [0.; 3];
        assert!(curve.sweep().is_err());
        curve.points[1].position[0] = f32::NAN;
        assert!(curve.sweep().is_err());
    }

    #[test]
    fn auto_handles_clamp_overshoot_on_uneven_right_angle() {
        // Long horizontal span (0.13 m) meeting a short vertical drop (0.025 m) at 90 degrees.
        let curve = Curve {
            points: [
                [0.34, 0.7555, -0.23],
                [0.47, 0.7555, -0.24],
                [0.48, 0.7300, -0.24],
                [0.48, 0.5000, -0.24],
            ]
            .map(|position| Knot {
                position,
                ..Knot::default()
            })
            .into(),
            closed: false,
            caps: true,
            radius: 0.0055,
            sides: 16,
            wall: 0.0,
            tolerance: 0.001,
            profile: Profile::Circle,
        };
        let rows = curve.samples().unwrap();
        let max_y = rows.iter().map(|s| s.p.y).fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_y - 0.7555 < 0.004,
            "uneven auto bend should not overshoot upward (got lift = {:.5} m)",
            max_y - 0.7555
        );
        manifold(&curve.sweep().unwrap());
    }
}

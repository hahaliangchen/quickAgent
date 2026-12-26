//! Exact world-space mesh surface distance, penetration detection, and feature snap queries.
//! Distinguishes AABB broad-phase overlap from true triangle-soup separation/touching/penetration.

use crate::Aabb3;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

const TOUCH_EPS: f32 = 1e-4;
const CROSS_EPS: f32 = 1e-4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// World AABBs are already separated.
    Separated,
    /// World AABBs overlap, but true triangle surfaces are strictly separated.
    AabbOverlapOnly,
    /// True triangle surfaces touch within tolerance without penetrating.
    Touching,
    /// True triangle surfaces strictly cross or one solid encloses the other.
    Intersecting,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WorldTri {
    pub v: [Vec3; 3],
    pub aabb: Aabb3,
    pub centroid: Vec3,
    pub normal: Vec3,
}

impl WorldTri {
    pub fn new(a: Vec3, b: Vec3, c: Vec3) -> Self {
        let mut aabb = Aabb3::empty();
        aabb.include(a);
        aabb.include(b);
        aabb.include(c);
        let normal = (b - a).cross(c - a).normalize_or_zero();
        Self {
            v: [a, b, c],
            aabb,
            centroid: (a + b + c) / 3.0,
            normal,
        }
    }
}

#[derive(Debug, Clone)]
enum BvhNode {
    Leaf {
        aabb: Aabb3,
        start: usize,
        len: usize,
    },
    Branch {
        aabb: Aabb3,
        left: usize,
        right: usize,
    },
}

impl BvhNode {
    fn aabb(&self) -> Aabb3 {
        match *self {
            Self::Leaf { aabb, .. } | Self::Branch { aabb, .. } => aabb,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TriBvh {
    pub tris: Vec<WorldTri>,
    nodes: Vec<BvhNode>,
}

impl TriBvh {
    pub fn build(mut tris: Vec<WorldTri>) -> Self {
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            let len = tris.len();
            build_node(&mut tris, 0, len, &mut nodes);
        }
        Self { tris, nodes }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Closest point on this triangle soup to query point `p`, returning `(dist_sq, point, face_normal)`.
    pub fn closest_point(&self, p: Vec3) -> Option<(f32, Vec3, Vec3)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_sq = f32::INFINITY;
        let mut best_pt = Vec3::ZERO;
        let mut best_n = Vec3::Y;
        let mut stack = vec![0usize];
        while let Some(idx) = stack.pop() {
            match self.nodes[idx] {
                BvhNode::Leaf { aabb, start, len } => {
                    if point_aabb_dist_sq(p, aabb) >= best_sq {
                        continue;
                    }
                    for tri in &self.tris[start..start + len] {
                        let q = closest_point_on_triangle(p, tri.v[0], tri.v[1], tri.v[2]);
                        let d2 = p.distance_squared(q);
                        if d2 < best_sq {
                            best_sq = d2;
                            best_pt = q;
                            best_n = tri.normal;
                        }
                    }
                }
                BvhNode::Branch { aabb, left, right } => {
                    if point_aabb_dist_sq(p, aabb) >= best_sq {
                        continue;
                    }
                    let dl = point_aabb_dist_sq(p, self.nodes[left].aabb());
                    let dr = point_aabb_dist_sq(p, self.nodes[right].aabb());
                    if dl < dr {
                        if dr < best_sq {
                            stack.push(right);
                        }
                        if dl < best_sq {
                            stack.push(left);
                        }
                    } else {
                        if dl < best_sq {
                            stack.push(left);
                        }
                        if dr < best_sq {
                            stack.push(right);
                        }
                    }
                }
            }
        }
        best_sq.is_finite().then_some((best_sq, best_pt, best_n))
    }

    /// Odd-parity ray test along +X (with jittered secondary ray) to detect strict interior containment.
    pub fn contains_point_strictly(&self, p: Vec3) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        // Only treat as strictly inside if clearly away from the surface itself.
        if let Some((d2, _, _)) = self.closest_point(p)
            && d2 <= CROSS_EPS * CROSS_EPS * 4.0
        {
            return false;
        }
        let dirs = [
            Vec3::new(0.9713, 0.1731, 0.1632).normalize(),
            Vec3::new(-0.3127, 0.9142, 0.2578).normalize(),
            Vec3::new(0.2141, -0.3812, 0.8994).normalize(),
        ];
        let mut inside_votes = 0u32;
        for dir in dirs {
            let mut hits = 0usize;
            let mut stack = vec![0usize];
            while let Some(idx) = stack.pop() {
                match self.nodes[idx] {
                    BvhNode::Leaf { aabb, start, len } => {
                        if !ray_hits_aabb(p, dir, aabb) {
                            continue;
                        }
                        for tri in &self.tris[start..start + len] {
                            if ray_hits_triangle(p, dir, tri.v[0], tri.v[1], tri.v[2]).is_some() {
                                hits += 1;
                            }
                        }
                    }
                    BvhNode::Branch { aabb, left, right } => {
                        if !ray_hits_aabb(p, dir, aabb) {
                            continue;
                        }
                        stack.push(left);
                        stack.push(right);
                    }
                }
            }
            if hits % 2 == 1 {
                inside_votes += 1;
            }
        }
        inside_votes >= 2
    }
}

fn build_node(tris: &mut [WorldTri], start: usize, len: usize, nodes: &mut Vec<BvhNode>) -> usize {
    let mut aabb = Aabb3::empty();
    let mut cbox = Aabb3::empty();
    for t in &tris[start..start + len] {
        aabb.merge(&t.aabb);
        cbox.include(t.centroid);
    }
    let idx = nodes.len();
    if len <= 8 {
        nodes.push(BvhNode::Leaf { aabb, start, len });
        return idx;
    }
    let ext = cbox.max - cbox.min;
    let axis = if ext.x >= ext.y && ext.x >= ext.z {
        0
    } else if ext.y >= ext.z {
        1
    } else {
        2
    };
    let mid = len / 2;
    tris[start..start + len].select_nth_unstable_by(mid, |a, b| {
        a.centroid[axis]
            .partial_cmp(&b.centroid[axis])
            .unwrap_or(Ordering::Equal)
    });
    nodes.push(BvhNode::Leaf { aabb, start, len }); // placeholder
    let left = build_node(tris, start, mid, nodes);
    let right = build_node(tris, start + mid, len - mid, nodes);
    nodes[idx] = BvhNode::Branch { aabb, left, right };
    idx
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SurfaceQuery {
    pub distance: f32,
    pub intersecting: bool,
    pub relation: Relation,
    pub closest_a: Vec3,
    pub closest_b: Vec3,
    pub normal_b: Vec3,
}

#[derive(Clone, Copy)]
struct PairEntry {
    lb_sq: f32,
    a: usize,
    b: usize,
}
impl PartialEq for PairEntry {
    fn eq(&self, other: &Self) -> bool {
        self.lb_sq.to_bits() == other.lb_sq.to_bits()
    }
}
impl Eq for PairEntry {}
impl PartialOrd for PairEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for PairEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by lower-bound squared distance.
        other
            .lb_sq
            .partial_cmp(&self.lb_sq)
            .unwrap_or(Ordering::Equal)
    }
}

pub(crate) fn query_pair_surface(
    bvh_a: &TriBvh,
    bvh_b: &TriBvh,
    aabb_overlap: bool,
) -> SurfaceQuery {
    // 1. Check strict triangle-triangle penetration only if AABBs overlap.
    if aabb_overlap
        && let Some((hit_pt, hit_n)) = find_strict_penetration(bvh_a, bvh_b)
    {
        return SurfaceQuery {
            distance: 0.0,
            intersecting: true,
            relation: Relation::Intersecting,
            closest_a: hit_pt,
            closest_b: hit_pt,
            normal_b: hit_n,
        };
    }

    // 2. Check strict containment / interior overlap (handles both complete enclosure and
    //    flush-cap penetration where edges graze coplanar boundary planes while interior
    //    faces enter the other solid).
    if aabb_overlap {
        let root_b = bvh_b.nodes[0].aabb();
        for t in &bvh_a.tris {
            if aabb_overlaps(t.aabb, root_b) && bvh_b.contains_point_strictly(t.centroid) {
                return SurfaceQuery {
                    distance: 0.0,
                    intersecting: true,
                    relation: Relation::Intersecting,
                    closest_a: t.centroid,
                    closest_b: t.centroid,
                    normal_b: t.normal,
                };
            }
        }
        let root_a = bvh_a.nodes[0].aabb();
        for t in &bvh_b.tris {
            if aabb_overlaps(t.aabb, root_a) && bvh_a.contains_point_strictly(t.centroid) {
                return SurfaceQuery {
                    distance: 0.0,
                    intersecting: true,
                    relation: Relation::Intersecting,
                    closest_a: t.centroid,
                    closest_b: t.centroid,
                    normal_b: t.normal,
                };
            }
        }
    }

    // 3. Best-first dual-BVH exact minimum Euclidean surface distance.
    let mut best_sq = f32::INFINITY;
    let mut best_a = Vec3::ZERO;
    let mut best_b = Vec3::ZERO;
    let mut best_nb = Vec3::Y;

    let mut heap = BinaryHeap::new();
    let root_lb = aabb_dist_sq(bvh_a.nodes[0].aabb(), bvh_b.nodes[0].aabb());
    heap.push(PairEntry {
        lb_sq: root_lb,
        a: 0,
        b: 0,
    });

    while let Some(PairEntry { lb_sq, a, b }) = heap.pop() {
        if lb_sq >= best_sq {
            break;
        }
        match (&bvh_a.nodes[a], &bvh_b.nodes[b]) {
            (
                BvhNode::Leaf {
                    start: sa,
                    len: la,
                    ..
                },
                BvhNode::Leaf {
                    start: sb,
                    len: lb,
                    ..
                },
            ) => {
                for ta in &bvh_a.tris[*sa..*sa + *la] {
                    for tb in &bvh_b.tris[*sb..*sb + *lb] {
                        if aabb_dist_sq(ta.aabb, tb.aabb) >= best_sq {
                            continue;
                        }
                        let (pa, pb) = closest_points_between_triangles(ta.v, tb.v);
                        let d2 = pa.distance_squared(pb);
                        if d2 < best_sq {
                            best_sq = d2;
                            best_a = pa;
                            best_b = pb;
                            best_nb = tb.normal;
                            if best_sq <= 1e-12 {
                                break;
                            }
                        }
                    }
                    if best_sq <= 1e-12 {
                        break;
                    }
                }
            }
            (BvhNode::Branch { left, right, .. }, BvhNode::Leaf { .. }) => {
                for child in [*left, *right] {
                    let d2 = aabb_dist_sq(bvh_a.nodes[child].aabb(), bvh_b.nodes[b].aabb());
                    if d2 < best_sq {
                        heap.push(PairEntry {
                            lb_sq: d2,
                            a: child,
                            b,
                        });
                    }
                }
            }
            (BvhNode::Leaf { .. }, BvhNode::Branch { left, right, .. }) => {
                for child in [*left, *right] {
                    let d2 = aabb_dist_sq(bvh_a.nodes[a].aabb(), bvh_b.nodes[child].aabb());
                    if d2 < best_sq {
                        heap.push(PairEntry {
                            lb_sq: d2,
                            a,
                            b: child,
                        });
                    }
                }
            }
            (
                BvhNode::Branch {
                    aabb: ba,
                    left: la,
                    right: ra,
                },
                BvhNode::Branch {
                    aabb: bb,
                    left: lb,
                    right: rb,
                },
            ) => {
                let ext_a = (ba.max - ba.min).length_squared();
                let ext_b = (bb.max - bb.min).length_squared();
                if ext_a >= ext_b {
                    for child in [*la, *ra] {
                        let d2 = aabb_dist_sq(bvh_a.nodes[child].aabb(), *bb);
                        if d2 < best_sq {
                            heap.push(PairEntry {
                                lb_sq: d2,
                                a: child,
                                b,
                            });
                        }
                    }
                } else {
                    for child in [*lb, *rb] {
                        let d2 = aabb_dist_sq(*ba, bvh_b.nodes[child].aabb());
                        if d2 < best_sq {
                            heap.push(PairEntry {
                                lb_sq: d2,
                                a,
                                b: child,
                            });
                        }
                    }
                }
            }
        }
    }

    let dist = best_sq.max(0.0).sqrt();
    let relation = if dist <= TOUCH_EPS {
        Relation::Touching
    } else if aabb_overlap {
        Relation::AabbOverlapOnly
    } else {
        Relation::Separated
    };
    SurfaceQuery {
        distance: if dist <= TOUCH_EPS { 0.0 } else { dist },
        intersecting: false,
        relation,
        closest_a: best_a,
        closest_b: best_b,
        normal_b: best_nb,
    }
}

fn find_strict_penetration(bvh_a: &TriBvh, bvh_b: &TriBvh) -> Option<(Vec3, Vec3)> {
    let mut stack = vec![(0usize, 0usize)];
    while let Some((a, b)) = stack.pop() {
        let ba = bvh_a.nodes[a].aabb();
        let bb = bvh_b.nodes[b].aabb();
        if !aabb_overlaps(ba, bb) {
            continue;
        }
        match (&bvh_a.nodes[a], &bvh_b.nodes[b]) {
            (
                BvhNode::Leaf {
                    start: sa,
                    len: la,
                    ..
                },
                BvhNode::Leaf {
                    start: sb,
                    len: lb,
                    ..
                },
            ) => {
                for ta in &bvh_a.tris[*sa..*sa + *la] {
                    for tb in &bvh_b.tris[*sb..*sb + *lb] {
                        if !aabb_overlaps(ta.aabb, tb.aabb) {
                            continue;
                        }
                        if let Some(hit) = triangles_strictly_cross(ta, tb, bvh_a, bvh_b) {
                            return Some((hit, tb.normal));
                        }
                    }
                }
            }
            (BvhNode::Branch { left, right, .. }, BvhNode::Leaf { .. }) => {
                stack.push((*left, b));
                stack.push((*right, b));
            }
            (BvhNode::Leaf { .. }, BvhNode::Branch { left, right, .. }) => {
                stack.push((a, *left));
                stack.push((a, *right));
            }
            (
                BvhNode::Branch {
                    left: la,
                    right: ra,
                    ..
                },
                BvhNode::Branch {
                    left: lb,
                    right: rb,
                    ..
                },
            ) => {
                let ext_a = (ba.max - ba.min).length_squared();
                let ext_b = (bb.max - bb.min).length_squared();
                if ext_a >= ext_b {
                    stack.push((*la, b));
                    stack.push((*ra, b));
                } else {
                    stack.push((a, *lb));
                    stack.push((a, *rb));
                }
            }
        }
    }
    None
}

fn triangles_strictly_cross(
    ta: &WorldTri,
    tb: &WorldTri,
    bvh_a: &TriBvh,
    bvh_b: &TriBvh,
) -> Option<Vec3> {
    if ta.normal.length_squared() < 1e-10 || tb.normal.length_squared() < 1e-10 {
        return None;
    }
    if let Some(hit) = edges_strictly_pierce_tri(ta.v, tb.v, tb.normal, bvh_b) {
        return Some(hit);
    }
    edges_strictly_pierce_tri(tb.v, ta.v, ta.normal, bvh_a)
}

fn edges_strictly_pierce_tri(
    edges_tri: [Vec3; 3],
    target: [Vec3; 3],
    target_n: Vec3,
    target_bvh: &TriBvh,
) -> Option<Vec3> {
    let origin = target[0];
    let d = [
        (edges_tri[0] - origin).dot(target_n),
        (edges_tri[1] - origin).dot(target_n),
        (edges_tri[2] - origin).dot(target_n),
    ];
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        let (di, dj) = (d[i], d[j]);
        if (di > CROSS_EPS && dj < -CROSS_EPS) || (di < -CROSS_EPS && dj > CROSS_EPS) {
            let t = di / (di - dj);
            let hit = edges_tri[i] + (edges_tri[j] - edges_tri[i]) * t;
            match point_in_triangle_classify(hit, target[0], target[1], target[2], target_n) {
                TriHit::Interior => return Some(hit),
                TriHit::Boundary => {
                    // Boundary hit (could be flush grazing OR crossing a shared quad diagonal):
                    // confirm true penetration by checking if either side enters the target interior.
                    let mid_a = (edges_tri[i] + hit) * 0.5;
                    let mid_b = (edges_tri[j] + hit) * 0.5;
                    if target_bvh.contains_point_strictly(mid_a)
                        || target_bvh.contains_point_strictly(mid_b)
                    {
                        return Some(hit);
                    }
                }
                TriHit::Outside => {}
            }
        }
    }
    None
}

enum TriHit {
    Interior,
    Boundary,
    Outside,
}

fn point_in_triangle_classify(p: Vec3, a: Vec3, b: Vec3, c: Vec3, n: Vec3) -> TriHit {
    let e0 = (b - a).cross(p - a).dot(n);
    let e1 = (c - b).cross(p - b).dot(n);
    let e2 = (a - c).cross(p - c).dot(n);
    let area2 = (b - a).cross(c - a).length();
    if area2 < 1e-10 {
        return TriHit::Outside;
    }
    let eps = 1e-5 * area2;
    if e0 > eps && e1 > eps && e2 > eps {
        TriHit::Interior
    } else if e0 >= -eps && e1 >= -eps && e2 >= -eps {
        TriHit::Boundary
    } else {
        TriHit::Outside
    }
}

fn aabb_overlaps(a: Aabb3, b: Aabb3) -> bool {
    a.min.x <= b.max.x + TOUCH_EPS
        && a.max.x >= b.min.x - TOUCH_EPS
        && a.min.y <= b.max.y + TOUCH_EPS
        && a.max.y >= b.min.y - TOUCH_EPS
        && a.min.z <= b.max.z + TOUCH_EPS
        && a.max.z >= b.min.z - TOUCH_EPS
}

fn aabb_dist_sq(a: Aabb3, b: Aabb3) -> f32 {
    let gap = (a.min.max(b.min) - a.max.min(b.max)).max(Vec3::ZERO);
    gap.length_squared()
}

fn point_aabb_dist_sq(p: Vec3, b: Aabb3) -> f32 {
    let clamped = p.clamp(b.min, b.max);
    p.distance_squared(clamped)
}

fn ray_hits_aabb(orig: Vec3, dir: Vec3, b: Aabb3) -> bool {
    let mut tmin = 0.0f32;
    let mut tmax = f32::INFINITY;
    for i in 0..3 {
        if dir[i].abs() < 1e-8 {
            if orig[i] < b.min[i] || orig[i] > b.max[i] {
                return false;
            }
        } else {
            let inv = 1.0 / dir[i];
            let mut t1 = (b.min[i] - orig[i]) * inv;
            let mut t2 = (b.max[i] - orig[i]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return false;
            }
        }
    }
    tmax >= 0.0
}

fn ray_hits_triangle(orig: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-8 {
        return None;
    }
    let inv = 1.0 / det;
    let s = orig - a;
    let u = inv * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = inv * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inv * e2.dot(q);
    (t > 1e-6).then_some(t)
}

/// Closest point on triangle `(a, b, c)` to point `p` (Ericson §5.1.5).
pub(super) fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = va + vb + vc;
    if denom.abs() < 1e-12 {
        return a;
    }
    let v = vb / denom;
    let w = vc / denom;
    a + ab * v + ac * w
}

/// Closest points between 3D line segments `(p1, q1)` and `(p2, q2)` (Ericson §5.1.9).
pub(super) fn closest_points_between_segments(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if a <= 1e-12 && e <= 1e-12 {
        (0.0, 0.0)
    } else if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p1 + d1 * s, p2 + d2 * t)
}

/// Exact closest point pair `(pa, pb)` between two 3D triangles.
fn closest_points_between_triangles(a: [Vec3; 3], b: [Vec3; 3]) -> (Vec3, Vec3) {
    let mut best_sq = f32::INFINITY;
    let mut best = (a[0], b[0]);

    // 6 vertex-to-triangle checks
    for &va in &a {
        let pb = closest_point_on_triangle(va, b[0], b[1], b[2]);
        let d2 = va.distance_squared(pb);
        if d2 < best_sq {
            best_sq = d2;
            best = (va, pb);
        }
    }
    for &vb in &b {
        let pa = closest_point_on_triangle(vb, a[0], a[1], a[2]);
        let d2 = pa.distance_squared(vb);
        if d2 < best_sq {
            best_sq = d2;
            best = (pa, vb);
        }
    }
    // 9 edge-to-edge checks
    for (i0, i1) in [(0, 1), (1, 2), (2, 0)] {
        for (j0, j1) in [(0, 1), (1, 2), (2, 0)] {
            let (pa, pb) = closest_points_between_segments(a[i0], a[i1], b[j0], b[j1]);
            let d2 = pa.distance_squared(pb);
            if d2 < best_sq {
                best_sq = d2;
                best = (pa, pb);
            }
        }
    }
    best
}

pub(super) fn closest_point_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-12 {
        return a;
    }
    let t = (p - a).dot(ab) / len2;
    a + ab * t.clamp(0.0, 1.0)
}

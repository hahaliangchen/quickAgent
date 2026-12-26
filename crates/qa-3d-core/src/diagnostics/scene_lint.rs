//! Whole-scene deterministic geometry linter & assembly contact graph.
//! Checks per-node watertightness, non-manifold edges, connected shell count, floor clearance
//! (`ground_gap_y`), and exact BVH pairwise contact/interpenetration graph to catch floating or
//! clashing parts deterministically in milliseconds.

use super::{diagnose_node, quantize_pos};
use crate::spatial::surface::{Relation, TriBvh, WorldTri, query_pair_surface};
use crate::{Aabb3, MeshData, Scene3D};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeLintItem {
    pub id: u64,
    pub name: String,
    pub watertight: bool,
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    pub degenerate_triangles: usize,
    pub non_planar_faces: usize,
    pub inverted_winding: bool,
    pub connected_shells: usize,
    pub ground_gap_y: f32,
    pub grounded: bool,
    pub sinking: bool,
    pub contact_count: usize,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactEdge {
    pub node_a: u64,
    pub node_b: u64,
    pub name_a: String,
    pub name_b: String,
    pub relation: Relation,
    pub surface_distance: f32,
    pub intersecting: bool,
    pub closest_a: [f32; 3],
    pub closest_b: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneLintReport {
    pub contact_tolerance_m: f32,
    pub checked_nodes: usize,
    pub nodes: Vec<NodeLintItem>,
    pub contacts: Vec<ContactEdge>,
    pub intersecting_pairs: usize,
    pub floating_nodes: Vec<u64>,
    pub ungrounded_components: Vec<Vec<u64>>,
    pub sinking_nodes: Vec<u64>,
    pub non_watertight_nodes: Vec<u64>,
    pub non_manifold_nodes: Vec<u64>,
    pub multi_shell_nodes: Vec<u64>,
    pub overall_healthy: bool,
    pub summary: String,
}

/// Count topologically connected shells in a mesh by welding co-located vertices (1e-5 m grid)
/// and finding connected components across valid triangles.
pub fn count_connected_shells(mesh: &MeshData) -> usize {
    if mesh.indices.len() < 3 || mesh.vertices.is_empty() {
        return 0;
    }
    let mut pos_map: HashMap<[i64; 3], usize> = HashMap::new();
    let mut welded_id = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let q = quantize_pos(v.pos, 1e-5);
        let next = pos_map.len();
        let id = *pos_map.entry(q).or_insert(next);
        welded_id.push(id);
    }
    let n_verts = pos_map.len();
    let mut parent: Vec<usize> = (0..n_verts).collect();
    let mut used = vec![false; n_verts];

    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[rb] = ra;
        }
    }

    for tri in mesh.indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= welded_id.len() || i1 >= welded_id.len() || i2 >= welded_id.len() {
            continue;
        }
        let (w0, w1, w2) = (welded_id[i0], welded_id[i1], welded_id[i2]);
        if w0 == w1 || w1 == w2 || w2 == w0 {
            continue;
        }
        used[w0] = true;
        used[w1] = true;
        used[w2] = true;
        union(&mut parent, w0, w1);
        union(&mut parent, w1, w2);
    }

    let mut roots = HashSet::new();
    for (v, &is_used) in used.iter().enumerate() {
        if is_used {
            roots.insert(find(&mut parent, v));
        }
    }
    roots.len()
}

struct PreparedNode {
    id: u64,
    name: String,
    aabb: Aabb3,
    bvh: TriBvh,
}

/// Run deterministic whole-scene geometry & assembly contact inspection.
/// `contact_tolerance_m` defines the maximum surface gap (meters) considered touching/grounded (default 0.002 m).
pub fn lint_scene(
    scene: &Scene3D,
    contact_tolerance_m: f32,
    include_hidden: bool,
) -> SceneLintReport {
    let tol = if contact_tolerance_m.is_finite() {
        contact_tolerance_m.clamp(1e-5, 0.5)
    } else {
        0.002
    };

    let mut items = Vec::new();
    let mut prepared = Vec::new();
    let mut non_watertight_nodes = Vec::new();
    let mut non_manifold_nodes = Vec::new();
    let mut multi_shell_nodes = Vec::new();
    let mut sinking_nodes = Vec::new();

    for row in scene.tree_rows() {
        let n = row.node;
        if n.is_group || (!include_hidden && !row.visible) {
            continue;
        }
        let Ok(diag) = diagnose_node(n) else {
            continue;
        };
        let connected_shells = count_connected_shells(&n.mesh);
        let m = n.transform.matrix();
        let world_verts: Vec<Vec3> = n
            .mesh
            .vertices
            .iter()
            .map(|v| m.transform_point3(Vec3::from(v.pos)))
            .collect();
        let mut aabb = Aabb3::empty();
        for &p in &world_verts {
            aabb.include(p);
        }
        let mut tris = Vec::with_capacity(n.mesh.indices.len() / 3);
        for tri in n.mesh.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 < world_verts.len() && i1 < world_verts.len() && i2 < world_verts.len() {
                tris.push(WorldTri::new(world_verts[i0], world_verts[i1], world_verts[i2]));
            }
        }
        let ground_gap_y = if aabb.is_valid() { aabb.min.y } else { 0.0 };
        let sinking = ground_gap_y < -tol;
        let grounded = ground_gap_y <= tol && !sinking;

        let mut issues = diag.issues.clone();
        if connected_shells > 1 {
            issues.push(format!("包含 {connected_shells} 个互不连通的浮壳"));
            multi_shell_nodes.push(n.id);
        }
        if !diag.watertight {
            non_watertight_nodes.push(n.id);
        }
        if diag.non_manifold_edges > 0 {
            non_manifold_nodes.push(n.id);
        }
        if sinking {
            issues.push(format!("低于地面 {:.4} m（穿地）", -ground_gap_y));
            sinking_nodes.push(n.id);
        }

        items.push(NodeLintItem {
            id: n.id,
            name: n.name.clone(),
            watertight: diag.watertight,
            open_edges: diag.open_edges,
            non_manifold_edges: diag.non_manifold_edges,
            degenerate_triangles: diag.degenerate_triangles,
            non_planar_faces: diag.non_planar_faces,
            inverted_winding: diag.inverted_winding,
            connected_shells,
            ground_gap_y: (ground_gap_y * 100_000.0).round() / 100_000.0,
            grounded,
            sinking,
            contact_count: 0,
            issues,
        });
        prepared.push(PreparedNode {
            id: n.id,
            name: n.name.clone(),
            aabb,
            bvh: TriBvh::build(tris),
        });
    }

    // Build pairwise exact BVH contact graph with AABB broad-phase culling
    let n_count = prepared.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_count];
    let mut contacts = Vec::new();
    let mut intersecting_pairs = 0usize;

    for i in 0..n_count {
        if prepared[i].bvh.is_empty() || !prepared[i].aabb.is_valid() {
            continue;
        }
        for j in (i + 1)..n_count {
            if prepared[j].bvh.is_empty() || !prepared[j].aabb.is_valid() {
                continue;
            }
            let a = prepared[i].aabb;
            let b = prepared[j].aabb;
            let axis_gap = a.min.max(b.min) - a.max.min(b.max);
            let box_clearance = axis_gap.max(Vec3::ZERO).length();
            if box_clearance > tol {
                continue;
            }
            let surf = query_pair_surface(&prepared[i].bvh, &prepared[j].bvh, box_clearance <= 1e-4);
            if surf.intersecting || surf.distance <= tol {
                let relation = if surf.intersecting {
                    intersecting_pairs += 1;
                    Relation::Intersecting
                } else {
                    Relation::Touching
                };
                adj[i].push(j);
                adj[j].push(i);
                items[i].contact_count += 1;
                items[j].contact_count += 1;
                contacts.push(ContactEdge {
                    node_a: prepared[i].id,
                    node_b: prepared[j].id,
                    name_a: prepared[i].name.clone(),
                    name_b: prepared[j].name.clone(),
                    relation,
                    surface_distance: (surf.distance * 100_000.0).round() / 100_000.0,
                    intersecting: surf.intersecting,
                    closest_a: surf.closest_a.to_array(),
                    closest_b: surf.closest_b.to_array(),
                });
            }
        }
    }

    // Connected components & grounding propagation
    let mut visited = vec![false; n_count];
    let mut floating_nodes = Vec::new();
    let mut ungrounded_components = Vec::new();

    for i in 0..n_count {
        if items[i].ground_gap_y > tol && adj[i].is_empty() {
            floating_nodes.push(items[i].id);
            let gap = items[i].ground_gap_y;
            items[i]
                .issues
                .push(format!("悬空孤件（距地 {gap:.4} m，无任何接触件）"));
        }
    }

    for start in 0..n_count {
        if visited[start] {
            continue;
        }
        let mut queue = VecDeque::new();
        let mut comp = BTreeSet::new();
        let mut touches_floor = false;
        visited[start] = true;
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            comp.insert(items[u].id);
            if items[u].ground_gap_y <= tol {
                touches_floor = true;
            }
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
        if !touches_floor {
            ungrounded_components.push(comp.into_iter().collect());
        }
    }

    let any_topology_issue = items.iter().any(|it| {
        !it.watertight
            || it.non_manifold_edges > 0
            || it.degenerate_triangles > 0
            || it.inverted_winding
    });
    let overall_healthy = !any_topology_issue
        && intersecting_pairs == 0
        && floating_nodes.is_empty()
        && ungrounded_components.is_empty()
        && sinking_nodes.is_empty();

    let summary = if overall_healthy {
        format!(
            "体检通过：{} 个物体全部水密且贴地连通，{} 条接触边，无穿模/悬空",
            items.len(),
            contacts.len()
        )
    } else {
        let mut parts = Vec::new();
        if !non_watertight_nodes.is_empty() {
            parts.push(format!("{} 个非水密网格", non_watertight_nodes.len()));
        }
        if !non_manifold_nodes.is_empty() {
            parts.push(format!("{} 个含非流形边", non_manifold_nodes.len()));
        }
        if !multi_shell_nodes.is_empty() {
            parts.push(format!("{} 个含多浮壳", multi_shell_nodes.len()));
        }
        if intersecting_pairs > 0 {
            parts.push(format!("{intersecting_pairs} 处穿模"));
        }
        if !floating_nodes.is_empty() {
            parts.push(format!("{} 个悬空孤件", floating_nodes.len()));
        }
        if !ungrounded_components.is_empty() {
            parts.push(format!("{} 组未接地连通组件", ungrounded_components.len()));
        }
        if !sinking_nodes.is_empty() {
            parts.push(format!("{} 个穿地物体", sinking_nodes.len()));
        }
        format!("体检发现问题（共 {} 个物体）：{}", items.len(), parts.join("、"))
    };

    SceneLintReport {
        contact_tolerance_m: tol,
        checked_nodes: items.len(),
        nodes: items,
        contacts,
        intersecting_pairs,
        floating_nodes,
        ungrounded_components,
        sinking_nodes,
        non_watertight_nodes,
        non_manifold_nodes,
        multi_shell_nodes,
        overall_healthy,
        summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Transform3D, mesh::box_mesh};

    #[test]
    fn lint_scene_detects_stacked_contacts_floating_parts_intersections_and_multi_shells() {
        // 1. Healthy grounded stack: Base [0..1] + Top [1..2] flush touching at Y=1.0
        let mut s = Scene3D::new("assembly_lint");
        let base = s.add_node(
            "Base",
            "",
            Transform3D::from_pos(0.0, 0.5, 0.0),
            Default::default(),
            box_mesh(1.0, 1.0, 1.0),
        );
        let top = s.add_node(
            "Top",
            "",
            Transform3D::from_pos(0.0, 1.5, 0.0),
            Default::default(),
            box_mesh(0.6, 1.0, 0.6),
        );
        let r_ok = lint_scene(&s, 0.002, false);
        assert!(r_ok.overall_healthy, "expected healthy stack: {}", r_ok.summary);
        assert_eq!(r_ok.checked_nodes, 2);
        assert_eq!(r_ok.contacts.len(), 1);
        assert_eq!(r_ok.contacts[0].relation, Relation::Touching);
        assert!(!r_ok.contacts[0].intersecting);
        assert!(r_ok.floating_nodes.is_empty());
        assert!(r_ok.ungrounded_components.is_empty());
        assert_eq!(r_ok.nodes[0].connected_shells, 1);
        assert!(r_ok.nodes[0].grounded);

        // 2. Add a floating isolated handle 2cm above Top (Y = 2.02..2.22)
        let floater = s.add_node(
            "FloatingHandle",
            "",
            Transform3D::from_pos(0.0, 2.12, 0.0),
            Default::default(),
            box_mesh(0.2, 0.2, 0.2),
        );
        let r_float = lint_scene(&s, 0.002, false);
        assert!(!r_float.overall_healthy);
        assert_eq!(r_float.floating_nodes, vec![floater]);
        assert_eq!(r_float.ungrounded_components, vec![vec![floater]]);

        // 3. Move Top down by 0.2m so it interpenetrates Base -> flagged as Intersecting
        s.nodes.iter_mut().find(|n| n.id == top).unwrap().transform.position[1] = 1.3;
        let r_clash = lint_scene(&s, 0.002, false);
        assert!(!r_clash.overall_healthy);
        assert_eq!(r_clash.intersecting_pairs, 1);
        assert!(r_clash.contacts.iter().any(|c| c.node_a == base && c.node_b == top && c.intersecting));

        // 4. Multi-shell mesh (2 disjoint boxes in one MeshData) + sinking below Y=0
        let mut combined = box_mesh(0.4, 0.4, 0.4);
        let second = box_mesh(0.4, 0.4, 0.4);
        let offset = combined.vertices.len() as u32;
        for mut v in second.vertices {
            v.pos[0] += 2.0;
            combined.vertices.push(v);
        }
        for idx in second.indices {
            combined.indices.push(idx + offset);
        }
        combined.recompute_aabb();
        let multi = s.add_node(
            "MultiShellSinker",
            "",
            Transform3D::from_pos(3.0, 0.0, 0.0), // min.y = -0.2 -> sinking!
            Default::default(),
            combined,
        );
        let r_multi = lint_scene(&s, 0.002, false);
        assert!(r_multi.multi_shell_nodes.contains(&multi));
        assert!(r_multi.sinking_nodes.contains(&multi));
        let multi_item = r_multi.nodes.iter().find(|x| x.id == multi).unwrap();
        assert_eq!(multi_item.connected_shells, 2);
        assert!(multi_item.sinking);
    }
}

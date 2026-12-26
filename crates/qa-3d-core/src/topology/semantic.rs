//! Semantic element selectors (inspired by declarative CAD/Sculta workflows) so AI and
//! procedural tools can target geometric regions (`top`, `outer_rim`, `sharp_edges`,
//! `largest_face`, etc.) deterministically without guessing raw vertex/edge/face indices.

use super::{Element, Topology};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticSelector {
    Top,
    Bottom,
    Left,
    Right,
    Front,
    Back,
    Sides,
    OuterRim,
    VerticalEdges,
    HorizontalEdges,
    SharpEdges,
    Boundary,
    LargestFace,
}

impl SemanticSelector {
    /// Natural element mode when the caller invokes `select_semantic` without an explicit mode.
    pub fn preferred_mode(self) -> Element {
        match self {
            Self::Top
            | Self::Bottom
            | Self::Left
            | Self::Right
            | Self::Front
            | Self::Back
            | Self::Sides
            | Self::LargestFace => Element::Face,
            Self::OuterRim
            | Self::VerticalEdges
            | Self::HorizontalEdges
            | Self::SharpEdges
            | Self::Boundary => Element::Edge,
        }
    }

    /// True when the selector is explicitly edge-oriented even if the mesh is currently in face mode.
    pub fn prefers_edge_switch(self) -> bool {
        matches!(
            self,
            Self::OuterRim | Self::VerticalEdges | Self::HorizontalEdges | Self::SharpEdges
        )
    }
}

impl Topology {
    /// Area of face `face_id` (works on both triangle and polygon topologies).
    pub fn face_area(&self, face_id: usize) -> f32 {
        let f = self.face(face_id);
        if f.len() < 3 {
            return 0.0;
        }
        let p0 = self.positions[f[0]];
        let mut area_vec = Vec3::ZERO;
        for win in f[1..].windows(2) {
            area_vec += (self.positions[win[0]] - p0).cross(self.positions[win[1]] - p0);
        }
        0.5 * area_vec.length()
    }

    fn face_ids_for_selector(&self, selector: SemanticSelector, angle_deg: f32) -> BTreeSet<usize> {
        let face_count = self.count(Element::Face);
        let cos_thr = angle_deg.to_radians().cos();
        let sin_thr = angle_deg.to_radians().sin();
        let mut out = BTreeSet::new();

        match selector {
            SemanticSelector::Top => {
                for f in 0..face_count {
                    if self.normal(f).y >= cos_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::Bottom => {
                for f in 0..face_count {
                    if self.normal(f).y <= -cos_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::Right => {
                for f in 0..face_count {
                    if self.normal(f).x >= cos_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::Left => {
                for f in 0..face_count {
                    if self.normal(f).x <= -cos_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::Front => {
                for f in 0..face_count {
                    if self.normal(f).z >= cos_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::Back => {
                for f in 0..face_count {
                    if self.normal(f).z <= -cos_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::Sides => {
                for f in 0..face_count {
                    let n = self.normal(f);
                    if n.length_squared() > 1e-8 && n.y.abs() <= sin_thr {
                        out.insert(f);
                    }
                }
            }
            SemanticSelector::LargestFace => {
                let mut best = 0.0f32;
                let areas: Vec<f32> = (0..face_count)
                    .map(|f| {
                        let a = self.face_area(f);
                        if a > best {
                            best = a;
                        }
                        a
                    })
                    .collect();
                if best > 1e-10 {
                    let cut = best * (1.0 - 1e-4);
                    for (f, a) in areas.into_iter().enumerate() {
                        if a >= cut {
                            out.insert(f);
                        }
                    }
                }
            }
            SemanticSelector::Boundary => {
                for h in &self.halves {
                    if h.twin.is_none() {
                        out.insert(h.face);
                    }
                }
            }
            SemanticSelector::OuterRim
            | SemanticSelector::VerticalEdges
            | SemanticSelector::HorizontalEdges
            | SemanticSelector::SharpEdges => {
                let edges = self.edge_ids_for_selector(selector, angle_deg);
                for h in &self.halves {
                    if edges.contains(&h.edge) {
                        out.insert(h.face);
                    }
                }
            }
        }
        out
    }

    /// Internal triangulation diagonals on non-polygonal meshes (two adjacent coplanar triangles).
    fn coplanar_tri_diagonals(&self) -> BTreeSet<usize> {
        let mut diags = BTreeSet::new();
        if self.polygonal() {
            return diags;
        }
        for h in &self.halves {
            let Some(tw) = h.twin else {
                continue;
            };
            let other_face = self.halves[tw].face;
            if other_face == h.face {
                continue;
            }
            let n1 = self.normal(h.face);
            let n2 = self.normal(other_face);
            if n1.length_squared() > 1e-8
                && n2.length_squared() > 1e-8
                && n1.dot(n2) > 0.9999
            {
                diags.insert(h.edge);
            }
        }
        diags
    }

    fn edge_ids_for_selector(&self, selector: SemanticSelector, angle_deg: f32) -> BTreeSet<usize> {
        let cos_thr = angle_deg.to_radians().cos();
        let sin_thr = angle_deg.to_radians().sin();
        let mut out = BTreeSet::new();

        match selector {
            SemanticSelector::Boundary => {
                for h in &self.halves {
                    if h.twin.is_none() {
                        out.insert(h.edge);
                    }
                }
            }
            SemanticSelector::SharpEdges => {
                for h in &self.halves {
                    let Some(tw) = h.twin else {
                        continue;
                    };
                    let other_face = self.halves[tw].face;
                    if other_face == h.face {
                        continue;
                    }
                    let n1 = self.normal(h.face);
                    let n2 = self.normal(other_face);
                    if n1.length_squared() > 1e-8
                        && n2.length_squared() > 1e-8
                        && n1.dot(n2) <= cos_thr
                    {
                        out.insert(h.edge);
                    }
                }
            }
            SemanticSelector::VerticalEdges => {
                let diags = self.coplanar_tri_diagonals();
                for (eid, &[a, b]) in self.edges.iter().enumerate() {
                    if diags.contains(&eid) {
                        continue;
                    }
                    let dir = (self.positions[b] - self.positions[a]).normalize_or_zero();
                    if dir.length_squared() > 1e-8 && dir.y.abs() >= cos_thr {
                        out.insert(eid);
                    }
                }
            }
            SemanticSelector::HorizontalEdges => {
                let diags = self.coplanar_tri_diagonals();
                for (eid, &[a, b]) in self.edges.iter().enumerate() {
                    if diags.contains(&eid) {
                        continue;
                    }
                    let dir = (self.positions[b] - self.positions[a]).normalize_or_zero();
                    if dir.length_squared() > 1e-8 && dir.y.abs() <= sin_thr {
                        out.insert(eid);
                    }
                }
            }
            SemanticSelector::OuterRim => {
                // Perimeter edges of Top faces (shared with a non-Top face, or open boundary of a Top face).
                let top_faces = self.face_ids_for_selector(SemanticSelector::Top, angle_deg);
                if !top_faces.is_empty() {
                    for &f in &top_faces {
                        for h in self.face_halves(f) {
                            let is_rim = match h.twin {
                                None => true,
                                Some(tw) => !top_faces.contains(&self.halves[tw].face),
                            };
                            if is_rim {
                                out.insert(h.edge);
                            }
                        }
                    }
                } else if let (Some(min_y), Some(max_y)) = (
                    self.positions.iter().map(|p| p.y).reduce(f32::min),
                    self.positions.iter().map(|p| p.y).reduce(f32::max),
                ) {
                    // Fallback for open vertical shells (e.g. hollow cup walls without top cap): top-most horizontal edges.
                    let tol = ((max_y - min_y).abs() * 1e-3).max(1e-4);
                    for (eid, &[a, b]) in self.edges.iter().enumerate() {
                        if (self.positions[a].y - max_y).abs() <= tol
                            && (self.positions[b].y - max_y).abs() <= tol
                        {
                            out.insert(eid);
                        }
                    }
                }
            }
            SemanticSelector::Top
            | SemanticSelector::Bottom
            | SemanticSelector::Left
            | SemanticSelector::Right
            | SemanticSelector::Front
            | SemanticSelector::Back
            | SemanticSelector::Sides
            | SemanticSelector::LargestFace => {
                let faces = self.face_ids_for_selector(selector, angle_deg);
                for &f in &faces {
                    for h in self.face_halves(f) {
                        out.insert(h.edge);
                    }
                }
            }
        }
        out
    }

    /// Deterministically select vertices, edges, or faces by geometric semantics.
    /// `threshold_deg` controls angular tolerance / sharp-edge dihedral cutoff (default 30 deg).
    pub fn select_semantic(
        &self,
        mode: Element,
        selector: SemanticSelector,
        threshold_deg: Option<f32>,
    ) -> Vec<usize> {
        let angle_deg = threshold_deg.unwrap_or(30.0).clamp(0.5, 89.5);
        let ids: BTreeSet<usize> = match mode {
            Element::Face => self.face_ids_for_selector(selector, angle_deg),
            Element::Edge => self.edge_ids_for_selector(selector, angle_deg),
            Element::Vertex => match selector {
                SemanticSelector::Boundary
                | SemanticSelector::SharpEdges
                | SemanticSelector::VerticalEdges
                | SemanticSelector::HorizontalEdges
                | SemanticSelector::OuterRim => {
                    let edges = self.edge_ids_for_selector(selector, angle_deg);
                    let mut verts = BTreeSet::new();
                    for eid in edges {
                        let [a, b] = self.edges[eid];
                        verts.insert(a);
                        verts.insert(b);
                    }
                    verts
                }
                _ => {
                    let faces = self.face_ids_for_selector(selector, angle_deg);
                    let mut verts = BTreeSet::new();
                    for f in faces {
                        for &v in self.face(f) {
                            verts.insert(v);
                        }
                    }
                    verts
                }
            },
        };
        ids.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{box_mesh, cylinder_mesh, plane_mesh};
    use crate::polygon::Cage;

    #[test]
    fn semantic_selectors_work_on_polygon_cube_cylinder_and_open_plane() {
        // 1. Polygonized cube (6 quad faces, 12 edges, 8 vertices)
        let cube_cage = Cage::from_mesh(&box_mesh(1.0, 2.0, 1.0), true).unwrap();
        let topo = Topology::from_cage(&cube_cage).unwrap();

        let top = topo.select_semantic(Element::Face, SemanticSelector::Top, None);
        let bottom = topo.select_semantic(Element::Face, SemanticSelector::Bottom, None);
        let sides = topo.select_semantic(Element::Face, SemanticSelector::Sides, None);
        assert_eq!(top.len(), 1);
        assert_eq!(bottom.len(), 1);
        assert_eq!(sides.len(), 4);
        assert_eq!(topo.select_semantic(Element::Face, SemanticSelector::Left, None).len(), 1);
        assert_eq!(topo.select_semantic(Element::Face, SemanticSelector::Right, None).len(), 1);
        assert_eq!(topo.select_semantic(Element::Face, SemanticSelector::Front, None).len(), 1);
        assert_eq!(topo.select_semantic(Element::Face, SemanticSelector::Back, None).len(), 1);

        // Tall box (1x2x1): the 4 side faces (area 2.0) are larger than top/bottom (area 1.0)
        let largest = topo.select_semantic(Element::Face, SemanticSelector::LargestFace, None);
        assert_eq!(largest.len(), 4);

        // Edges: 4 vertical, 8 horizontal, 4 outer_rim (top perimeter), 12 sharp, 0 boundary
        assert_eq!(topo.select_semantic(Element::Edge, SemanticSelector::VerticalEdges, None).len(), 4);
        assert_eq!(topo.select_semantic(Element::Edge, SemanticSelector::HorizontalEdges, None).len(), 8);
        assert_eq!(topo.select_semantic(Element::Edge, SemanticSelector::OuterRim, None).len(), 4);
        assert_eq!(topo.select_semantic(Element::Edge, SemanticSelector::SharpEdges, None).len(), 12);
        assert!(topo.select_semantic(Element::Edge, SemanticSelector::Boundary, None).is_empty());

        // 2. Triangulated cube: sharp_edges ignores coplanar diagonal edges (still exactly 12!)
        let tri_topo = Topology::build(&box_mesh(1.0, 1.0, 1.0)).unwrap();
        assert_eq!(tri_topo.select_semantic(Element::Face, SemanticSelector::Top, None).len(), 2);
        assert_eq!(tri_topo.select_semantic(Element::Edge, SemanticSelector::OuterRim, None).len(), 4);
        assert_eq!(tri_topo.select_semantic(Element::Edge, SemanticSelector::SharpEdges, None).len(), 12);

        // 3. Cylinder: outer_rim picks the 16 top cap perimeter edges
        let cyl = Topology::build(&cylinder_mesh(0.5, 0.5, 1.0, 16)).unwrap();
        assert_eq!(cyl.select_semantic(Element::Edge, SemanticSelector::OuterRim, None).len(), 16);
        assert_eq!(cyl.select_semantic(Element::Edge, SemanticSelector::VerticalEdges, None).len(), 16);

        // 4. Open plane: boundary picks 4 perimeter edges
        let plane = Topology::build(&plane_mesh(2.0, 2.0, 1.0)).unwrap();
        assert_eq!(plane.select_semantic(Element::Edge, SemanticSelector::Boundary, None).len(), 4);
    }
}

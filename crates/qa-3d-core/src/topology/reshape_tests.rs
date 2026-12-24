use super::*;
use crate::{Edit, PrimitiveKind, default_cube_scene};
fn cube(mode: Element, ids: &[usize]) -> Scene3D {
    let mut s = default_cube_scene();
    apply(&mut s, Edit::RemoveModifier { index: 0 });
    select(&mut s, mode, ids);
    s
}
fn select(s: &mut Scene3D, mode: Element, ids: &[usize]) {
    apply(s, Edit::MeshMode { mode: Some(mode) });
    apply(
        s,
        Edit::SelectElements {
            ids: ids.to_vec(),
            extend: false,
        },
    );
}
fn apply(s: &mut Scene3D, op: Edit) {
    op.apply_to_draft(s, false).unwrap();
}
fn current(s: &Scene3D) -> &MeshSelection {
    s.mesh_edit.as_ref().unwrap()
}
fn closed(s: &Scene3D) {
    let t = &current(s).topology;
    assert!(t.halves.iter().all(|h| h.twin.is_some()));
    assert_eq!(t.faces.len() + t.positions.len(), t.edges.len() + 2);
}
fn rejected(s: &mut Scene3D, cmd: Edit) {
    let before = s.selected_node().unwrap().mesh.clone();
    let ids = current(s).ids.clone();
    let rev = s.revision;
    assert!(cmd.apply_to_draft(s, false).is_err());
    assert_eq!(s.revision, rev);
    assert_eq!(current(s).ids, ids);
    assert_eq!(s.selected_node().unwrap().mesh.vertices, before.vertices);
    assert_eq!(s.selected_node().unwrap().mesh.indices, before.indices);
}
#[test]
fn inset_then_recess_keeps_selected_cap_and_closed_shell() {
    let mut s = cube(Element::Face, &[0, 1]);
    rejected(&mut s, Edit::InsetFaces { distance: 0.5 });
    rejected(&mut s, Edit::InsetFaces { distance: f32::NAN });
    apply(&mut s, Edit::InsetFaces { distance: 0.1 });
    closed(&s);
    let sel = current(&s);
    assert_eq!(sel.ids, BTreeSet::from([0, 1]));
    assert_eq!(sel.topology.faces.len(), 20);
    for id in sel.vertices() {
        let p = sel.topology.positions[id];
        assert!((p.x.abs() - 0.4).abs() < 1e-6 && (p.y.abs() - 0.4).abs() < 1e-6);
    }
    apply(&mut s, Edit::ExtrudeFaces { distance: -0.05 });
    closed(&s);
    assert_eq!(current(&s).topology.faces.len(), 28);
    assert!((current(&s).center().unwrap().z - 0.45).abs() < 1e-5);
}
#[test]
fn shared_edge_split_interpolates_both_uv_charts() {
    let mut s = cube(Element::Edge, &[0]);
    apply(&mut s, Edit::SubdivideEdges {});
    closed(&s);
    let sel = current(&s);
    assert_eq!(sel.ids.len(), 2);
    assert_eq!(sel.topology.positions.len(), 9);
    assert_eq!(sel.topology.faces.len(), 14);
    let verts = &s.nodes[0].mesh.vertices;
    assert_eq!(verts.len(), 26);
    assert_eq!(verts[24].pos, verts[25].pos);
    assert_ne!(verts[24].normal, verts[25].normal);
    assert_eq!(verts[24].uv, [0.5, 1.]);
}
#[test]
fn subdivision_all_edges_and_merged_midpoint() {
    let mut s = cube(Element::Edge, &(0..18).collect::<Vec<_>>());
    apply(&mut s, Edit::SubdivideEdges {});
    closed(&s);
    assert_eq!(current(&s).topology.faces.len(), 48);
    assert_eq!(current(&s).ids.len(), 36);
    let mut s = cube(Element::Vertex, &[0, 1]);
    apply(&mut s, Edit::MergeVertices {});
    closed(&s);
    assert_eq!(current(&s).topology.positions.len(), 7);
    assert_eq!(current(&s).topology.faces.len(), 10);
    assert_eq!(current(&s).center().unwrap(), Vec3::new(0., -0.5, 0.5));
}
#[test]
fn cut_follows_only_seed_component_and_selects_closed_section() {
    let mut s = cube(Element::Edge, &[0]);
    rejected(
        &mut s,
        Edit::LoopCut {
            axis: Some(Axis::Y),
            ratio: None,
        },
    );
    rejected(
        &mut s,
        Edit::LoopCut {
            axis: None,
            ratio: Some(1.),
        },
    );
    apply(
        &mut s,
        Edit::LoopCut {
            axis: None,
            ratio: Some(0.25),
        },
    );
    closed(&s);
    let sel = current(&s);
    assert_eq!(sel.ids.len(), 8);
    assert_eq!(sel.topology.faces.len(), 28);
    assert!(
        sel.vertices()
            .iter()
            .all(|&i| (sel.topology.positions[i].x + 0.25).abs() < 1e-5)
    );
    apply(&mut s, Edit::ScaleElements { factor: 0.9 });
    closed(&s);
}
#[test]
fn open_and_fill_a_cube_by_boundary_or_single_seed() {
    for whole in [false, true] {
        let mut s = cube(Element::Face, &[8, 9]);
        apply(&mut s, Edit::DeleteFaces {});
        let sel = current(&s);
        assert_eq!(sel.mode, Element::Edge);
        assert_eq!(sel.ids.len(), 4);
        let seed = *sel.ids.first().unwrap();
        if !whole {
            select(&mut s, Element::Edge, &[seed]);
        }
        apply(&mut s, Edit::FillHole {});
        closed(&s);
        let sel = current(&s);
        assert_eq!(sel.mode, Element::Face);
        assert_eq!(sel.ids.len(), 2);
        assert!(
            sel.ids
                .iter()
                .all(|&f| sel.topology.normal(f).dot(Vec3::Y) > 0.9999)
        );
    }
}
#[test]
fn invalid_selection_and_open_sheet_are_not_corrupted() {
    let mut s = cube(Element::Face, &[0, 2]);
    rejected(&mut s, Edit::InsetFaces { distance: 0.02 });
    rejected(&mut s, Edit::SubdivideEdges {});
    select(&mut s, Element::Vertex, &[0, 4]);
    rejected(&mut s, Edit::MergeVertices {});
    select(&mut s, Element::Edge, &[0]);
    rejected(&mut s, Edit::FillHole {});
    s.add_primitive(PrimitiveKind::Plane);
    select(&mut s, Element::Edge, &[0]);
    rejected(
        &mut s,
        Edit::LoopCut {
            axis: None,
            ratio: None,
        },
    );
    rejected(&mut s, Edit::FillHole {});
}

use super::*;
use crate::{Edit, PrimitiveKind, default_cube_scene, workstation_lab_scene};
fn apply(s: &mut Scene3D, op: Edit) {
    op.apply_to_draft(s, false).unwrap();
}
#[test]
fn manifold_cube_and_open_plane() {
    let mut s = default_cube_scene();
    let t = Topology::build(s.nodes[0].base_mesh()).unwrap();
    assert_eq!(
        (t.positions.len(), t.edges.len(), t.faces.len()),
        (8, 18, 12)
    );
    for (i, h) in t.halves.iter().enumerate() {
        let rev = &t.halves[h.twin.unwrap()];
        assert_eq!(rev.twin, Some(i));
        assert_eq!(rev.origin, t.halves[h.next].origin);
        assert_eq!(t.halves[t.halves[h.next].next].next, i);
    }
    s.add_primitive(PrimitiveKind::Plane);
    let t = Topology::build(s.selected_node().unwrap().base_mesh()).unwrap();
    assert_eq!(t.halves.iter().filter(|h| h.twin.is_none()).count(), 4);
}
#[test]
fn pot_ring_scales_at_seam() {
    let mut s = workstation_lab_scene();
    let id = s
        .nodes
        .iter()
        .find(|n| n.name.contains("红陶圆腹"))
        .unwrap()
        .id;
    s.select_one(Some(id));
    s.set_mesh_mode(Some(Element::Edge)).unwrap();
    let t = &s.mesh_edit.as_ref().unwrap().topology;
    let seed = t
        .edges
        .iter()
        .position(|&[a, b]| t.positions[a].y == 0.458 && t.positions[b].y == 0.458)
        .unwrap();
    s.elements_mut().unwrap().select(vec![seed], false).unwrap();
    s.elements_mut().unwrap().expand(None).unwrap();
    assert_eq!(s.mesh_edit.as_ref().unwrap().ids.len(), 128);
    apply(&mut s, Edit::ScaleElements { factor: 1.05 });
    let rim: Vec<_> = s
        .selected_node()
        .unwrap()
        .mesh
        .vertices
        .iter()
        .filter(|v| (v.pos[1] - 0.458).abs() < 1e-5)
        .collect();
    assert_eq!(rim.len(), 129);
    assert_eq!(rim[0].pos, rim[128].pos);
    assert_ne!(rim[0].uv, rim[128].uv);
    assert!((rim[0].pos[0] - 0.238 * 1.05).abs() < 1e-5);
}
#[test]
fn extrude_cap_only_builds_perimeter_walls() {
    let mut s = default_cube_scene();
    apply(&mut s, Edit::RemoveModifier { index: 0 });
    s.set_mesh_mode(Some(Element::Face)).unwrap();
    s.elements_mut().unwrap().select(vec![8], false).unwrap();
    s.elements_mut().unwrap().expand(None).unwrap();
    assert_eq!(s.mesh_edit.as_ref().unwrap().ids.len(), 2);
    apply(&mut s, Edit::ExtrudeFaces { distance: 0.125 });
    let t = &s.mesh_edit.as_ref().unwrap().topology;
    assert_eq!(t.faces.len(), 20);
    assert!(t.halves.iter().all(|h| h.twin.is_some()));
    assert_eq!(s.nodes[0].mesh.aabb.max.y, 0.625);
    assert!(
        Edit::ExtrudeFaces { distance: f32::NAN }
            .apply_to_draft(&mut s, false)
            .is_err()
    );
}
#[test]
fn world_motion_respects_object_transform_and_rejects_collapsed_faces() {
    let mut s = default_cube_scene();
    apply(&mut s, Edit::RemoveModifier { index: 0 });
    let model = s.nodes[0]
        .transform
        .with_rot_deg(12., 45., 5.)
        .with_scale(2., 0.5, 1.);
    s.nodes[0].transform = model;
    s.set_mesh_mode(Some(Element::Vertex)).unwrap();
    s.elements_mut().unwrap().select(vec![0], false).unwrap();
    let before = s.mesh_edit.as_ref().unwrap().world_center(model).unwrap();
    apply(
        &mut s,
        Edit::MoveElements {
            delta: [0.1, 0., 0.],
        },
    );
    let after = s.mesh_edit.as_ref().unwrap().world_center(model).unwrap();
    assert!((Vec3::from_array(after) - Vec3::from_array(before) - 0.1 * Vec3::X).length() < 1e-5);
    s.nodes[0].transform = Transform3D::default();
    let t = &s.mesh_edit.as_ref().unwrap().topology;
    let delta = (t.positions[1] - t.positions[0]).to_array();
    let original = s.nodes[0].mesh.vertices.clone();
    assert!(
        Edit::MoveElements { delta }
            .apply_to_draft(&mut s, false)
            .is_err()
    );
    assert_eq!(s.nodes[0].mesh.vertices, original);
}

#[test]
fn primitives_and_bad_indices() {
    let mut s = default_cube_scene();
    for kind in [
        PrimitiveKind::Sphere,
        PrimitiveKind::Cone,
        PrimitiveKind::Cylinder,
        PrimitiveKind::Torus,
    ] {
        s.add_primitive(kind);
        s.set_mesh_mode(Some(Element::Vertex)).unwrap();
        assert!(
            s.elements_mut()
                .unwrap()
                .select(vec![usize::MAX], false)
                .is_err()
        );
    }
}

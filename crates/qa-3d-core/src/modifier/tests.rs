use super::*;
use crate::{Edit, PrimitiveKind, Scene3D};
fn scene(kind: PrimitiveKind) -> Scene3D {
    let mut s = Scene3D::new("test");
    s.add_primitive(kind);
    s
}
fn add(s: &mut Scene3D, modifier: Modifier) -> Result<()> {
    Edit::AddModifier { modifier }.apply_to_draft(s, false)
}
#[test]
fn bevel_rebuilds_from_base_and_removing_last_restores_exact_uvs() -> Result<()> {
    let mut s = scene(PrimitiveKind::Cube);
    let base = s.nodes[0].mesh.clone();
    let revision = s.revision;
    add(
        &mut s,
        Modifier::Bevel {
            width: 0.01,
            segments: 3,
        },
    )?;
    let first = s.nodes[0].mesh.clone();
    assert!(first.triangle_count() > 12 && s.revision > revision);
    assert_eq!(first.aabb, base.aabb);
    let modifier = Modifier::Bevel {
        width: 0.02,
        segments: 4,
    };
    Edit::UpdateModifier { index: 0, modifier }.apply_to_draft(&mut s, false)?;
    assert!(s.nodes[0].mesh.triangle_count() > first.triangle_count());
    Edit::SetModifierEnabled {
        index: 0,
        enabled: false,
    }
    .apply_to_draft(&mut s, false)?;
    assert_eq!(s.nodes[0].mesh.vertices, base.vertices);
    Edit::RemoveModifier { index: 0 }.apply_to_draft(&mut s, false)?;
    assert!(s.nodes[0].source_mesh.is_none());
    assert_eq!(s.nodes[0].mesh.indices, base.indices);
    Ok(())
}
#[test]
fn area_weighted_normals_keep_positions_and_adjust_shared_corners() -> Result<()> {
    let mut s = scene(PrimitiveKind::Cube);
    s.nodes[0].mesh = box_mesh(1., 0.1, 1.);
    add(&mut s, Modifier::WeightedNormal { weight: 100. })?;
    let node = &s.nodes[0];
    for (a, b) in node.base_mesh().vertices.iter().zip(&node.mesh.vertices) {
        assert_eq!(a.pos, b.pos);
        assert!(b.normal[1].abs() > 0.98);
        assert!((glam::Vec3::from_array(b.normal).length() - 1.).abs() < 1e-5);
    }
    Ok(())
}
#[test]
fn loop_subdivision_welds_seams_and_respects_boundaries() -> Result<()> {
    let mut s = scene(PrimitiveKind::Cube);
    add(&mut s, Modifier::Subdivision { levels: 2 })?;
    let m = &s.nodes[0].mesh;
    assert_eq!(m.triangle_count(), 12 * 16);
    assert!(m.aabb.max.x < 0.3);
    assert!(
        m.vertices
            .iter()
            .all(|v| glam::Vec3::from_array(v.normal).is_normalized())
    );
    let mut s = scene(PrimitiveKind::Plane);
    add(&mut s, Modifier::Subdivision { levels: 1 })?;
    assert!((s.nodes[0].mesh.vertices[0].pos[0] + 0.9).abs() < 1e-5);
    Ok(())
}
#[test]
fn plane_gets_closed_shell_with_outward_winding() -> Result<()> {
    let mut s = scene(PrimitiveKind::Plane);
    add(&mut s, Modifier::Solidify { thickness: 0.02 })?;
    let m = &s.nodes[0].mesh;
    assert_eq!(m.triangle_count(), 12);
    assert_eq!(m.aabb.min.y, -0.02);
    assert_eq!(m.aabb.max.y, 0.);
    for tri in m.indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|i| glam::Vec3::from_array(m.vertices[tri[i] as usize].pos));
        assert!((b - a).cross(c - a).dot(a - m.aabb.center()) > 0.);
    }
    Ok(())
}
#[test]
fn reorder_mirror_array_and_bake_change_bounds_and_keep_winding() -> Result<()> {
    let mut s = scene(PrimitiveKind::Cube);
    add(
        &mut s,
        Modifier::Mirror {
            axis: Axis::X,
            offset: 1.,
        },
    )?;
    add(
        &mut s,
        Modifier::Array {
            axis: Axis::X,
            count: 3,
            offset: 4.,
        },
    )?;
    assert_eq!(s.nodes[0].mesh.triangle_count(), 72);
    assert_eq!(s.nodes[0].mesh.aabb.max.x, 10.3);
    Edit::MoveModifier {
        index: 1,
        to_index: 0,
    }
    .apply_to_draft(&mut s, false)?;
    assert!((s.nodes[0].mesh.aabb.min.x + 6.3).abs() < 1e-5);
    Edit::ApplyModifiers {}.apply_to_draft(&mut s, false)?;
    assert!(s.nodes[0].modifiers.is_empty());
    assert_eq!(s.nodes[0].base_mesh().triangle_count(), 72);
    for tri in s.nodes[0].mesh.indices.chunks_exact(3) {
        let m = &s.nodes[0].mesh;
        let [a, b, c] = [0, 1, 2].map(|i| glam::Vec3::from_array(m.vertices[tri[i] as usize].pos));
        assert!(
            (b - a)
                .cross(c - a)
                .dot(glam::Vec3::from_array(m.vertices[tri[0] as usize].normal))
                > 0.
        );
    }
    Ok(())
}
#[test]
fn incompatible_or_excessive_stacks_fail_without_changing_outputs() -> Result<()> {
    let mut s = scene(PrimitiveKind::Sphere);
    let revision = s.revision;
    assert!(
        add(
            &mut s,
            Modifier::Bevel {
                width: 0.01,
                segments: 3
            }
        )
        .is_err()
    );
    assert!(
        add(
            &mut s,
            Modifier::Solidify {
                thickness: f32::NAN
            }
        )
        .is_err()
    );
    assert_eq!(s.revision, revision);
    add(&mut s, Modifier::Subdivision { levels: 1 })?;
    let before = s.nodes[0].mesh.vertices.clone();
    let modifier = Modifier::Array {
        axis: Axis::X,
        count: 64,
        offset: 1.,
    };
    add(&mut s, modifier)?;
    assert!(add(&mut s, modifier).is_err());
    Edit::RemoveModifier { index: 1 }.apply_to_draft(&mut s, false)?;
    assert_eq!(s.nodes[0].mesh.vertices, before);
    Ok(())
}

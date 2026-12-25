use super::*;
use crate::mesh::{box_mesh, cylinder_mesh};
fn desk() -> Scene3D {
    let mut s = Scene3D::new("Desk");
    let a = s.add_node(
        "桌面",
        "",
        Default::default(),
        Default::default(),
        box_mesh(1.6, 0.04, 0.8),
    );
    s.add_node(
        "孔",
        "",
        Default::default(),
        Default::default(),
        cylinder_mesh(0.05, 0.05, 0.2, 16),
    );
    s.nodes[1].transform.position = [0.48, 0., -0.24];
    s.nodes[1].visible = false;
    s.select_one(Some(a));
    s
}
fn run(s: &mut Scene3D, ops: Vec<Edit>) -> Result<()> {
    for op in ops {
        op.apply_to_draft(s, false)?;
    }
    Ok(())
}
#[test]
fn desk_live_drill_after_fillet() -> Result<()> {
    use Edit::*;
    let mut s = desk();
    let b = s.nodes[1].id;
    run(
        &mut s,
        vec![
            Polygonize {},
            MeshMode {
                mode: Some(Element::Edge),
            },
            SelectElements {
                ids: (0..12).collect(),
                extend: false,
            },
            BevelEdges {
                width: 0.003,
                segments: 2,
                profile: 0.5,
                clamp: true,
            },
            SetBoolean {
                operand: b,
                operation: BooleanOp::Difference,
            },
        ],
    )?;
    let old = s.nodes[0].mesh.vertices.clone();
    assert!(s.nodes[0].mesh.triangle_count() > 100);
    run(
        &mut s,
        vec![
            Select { id: b },
            Translate {
                delta: [-0.1, 0., 0.],
            },
        ],
    )?;
    assert_ne!(old, s.nodes[0].mesh.vertices);
    let a = s.nodes[0].id;
    assert!(
        SetBoolean {
            operand: a,
            operation: BooleanOp::Union
        }
        .apply_to_draft(&mut s.clone(), false)
        .is_err()
    );
    run(&mut s, vec![Select { id: a }, ClearBoolean {}])?;
    assert_eq!(s.nodes[0].model.bevel_edges.len(), 12);
    Ok(())
}
#[test]
fn polygon_selection_extrudes_real_quads() -> Result<()> {
    use Edit::*;
    let mut s = desk();
    run(
        &mut s,
        vec![
            Polygonize {},
            MeshMode {
                mode: Some(Element::Face),
            },
            SelectElements {
                ids: vec![1],
                extend: false,
            },
        ],
    )?;
    let m = s.mesh_edit.as_ref().unwrap();
    assert_eq!(m.vertices().len(), 4);
    assert_eq!(m.topology.halves.len(), 24);
    run(
        &mut s,
        vec![
            ExtrudeFaces { distance: 0.01 },
            MeshMode {
                mode: Some(Element::Edge),
            },
            SelectElements {
                ids: vec![2],
                extend: false,
            },
            SelectStrip {},
        ],
    )?;
    assert_eq!(
        s.mesh_edit.as_ref().unwrap().topology.count(Element::Face),
        10
    );
    Ok(())
}
#[test]
fn live_curve_and_subdivision_output() -> Result<()> {
    use Edit::*;
    let mut s = desk();
    run(
        &mut s,
        vec![
            Polygonize {},
            AddModifier {
                modifier: Modifier::CatmullClark {
                    levels: 1,
                    render_levels: Some(2),
                    simple: false,
                },
            },
            AddCurve {
                curve: Curve::default(),
            },
        ],
    )?;
    assert_eq!(s.nodes[0].mesh.triangle_count(), 48);
    assert_eq!(s.export_geometry()?.nodes[0].mesh.triangle_count(), 192);
    let path = Curve {
        radius: 0.02,
        ..Curve::default()
    };
    run(
        &mut s,
        vec![UpdateCurve {
            curve: path.clone(),
        }],
    )?;
    assert_eq!(s.selected_node().unwrap().model.curve.as_ref(), Some(&path));
    run(&mut s, vec![Polygonize {}])?;
    assert!(s.selected_node().unwrap().model.cage.is_some());
    Ok(())
}
#[test]
fn parametric_primitive_and_radial_array_recompute_non_destructively() -> Result<()> {
    use crate::{Axis, ParametricPrimitive, PrimitiveKind};
    use Edit::*;
    let mut s = Scene3D::new("chair_test");
    run(
        &mut s,
        vec![
            Add {
                kind: PrimitiveKind::Cylinder,
                position: None,
            },
            UpdatePrimitive {
                primitive: ParametricPrimitive::Cylinder {
                    radius_top: 0.025,
                    radius_bottom: 0.025,
                    height: 0.05,
                    segments: 16,
                },
            },
            AddModifier {
                modifier: Modifier::RadialArray {
                    axis: Axis::Y,
                    count: 5,
                    radius: 0.30,
                    angle_deg: 360.0,
                },
            },
        ],
    )?;
    let n = s.selected_node().unwrap();
    let base_tris = n.base_mesh().triangle_count();
    assert_eq!(n.mesh.triangle_count(), base_tris * 5);
    assert!((n.mesh.aabb.max.x - 0.325).abs() < 1e-3, "{:?}", n.mesh.aabb);
    // Adjust primitive height & radial wheelbase non-destructively (variant 2!)
    run(
        &mut s,
        vec![
            UpdatePrimitive {
                primitive: ParametricPrimitive::Cylinder {
                    radius_top: 0.03,
                    radius_bottom: 0.03,
                    height: 0.06,
                    segments: 16,
                },
            },
            UpdateModifier {
                index: 0,
                modifier: Modifier::RadialArray {
                    axis: Axis::Y,
                    count: 5,
                    radius: 0.34,
                    angle_deg: 360.0,
                },
            },
        ],
    )?;
    let n2 = s.selected_node().unwrap();
    assert!((n2.mesh.aabb.max.x - 0.37).abs() < 1e-3, "{:?}", n2.mesh.aabb);
    assert!(((n2.mesh.aabb.max.y - n2.mesh.aabb.min.y) - 0.06).abs() < 1e-3);
    Ok(())
}

#[test]
fn lathe_deformers_emissive_lights_new_scene_and_image_texture_work() -> Result<()> {
    use crate::{Axis, Light3D, LightKind, Modifier, PrimitiveKind, ProceduralTex};
    use Edit::*;

    let mut s = crate::workstation_lab_scene();
    assert!(!s.nodes.is_empty());

    // 1. NewScene wipes even unselectable legacy room shells cleanly
    run(&mut s, vec![NewScene { title: Some("拟真工作室测试".into()) }])?;
    assert!(s.nodes.is_empty());
    assert_eq!(s.title, "拟真工作室测试");

    // 2. Add with explicit position ignores workstation 0.42 scaling
    run(
        &mut s,
        vec![
            Add {
                kind: PrimitiveKind::Cube,
                position: Some([1.2, 0.5, -0.8]),
            },
            Rename { name: "弧形椅背".into() },
            AddModifier {
                modifier: Modifier::Subdivision { levels: 2 },
            },
            AddModifier {
                modifier: Modifier::Bend {
                    axis: Axis::Y,
                    angle_deg: 40.0,
                },
            },
            AddModifier {
                modifier: Modifier::Taper {
                    axis: Axis::Y,
                    factor: 0.75,
                },
            },
            SetTexture { texture: ProceduralTex::LinenWeave },
            SetCastShadow { enabled: false },
            UpdateMaterial {
                uv_scale: Some(2.0),
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: Some(0.4),
                sheen_tint: None,
                emissive: Some([2.5, 2.0, 1.2]),
            },
        ],
    )?;
    let back = s.selected_node().unwrap();
    assert_eq!(back.transform.position, [1.2, 0.5, -0.8]);
    assert_eq!(back.transform.scale, [1.0, 1.0, 1.0]);
    assert!(!back.cast_shadow);
    assert_eq!(back.material.emissive, [2.5, 2.0, 1.2]);
    assert_eq!(back.material.tex, ProceduralTex::LinenWeave);
    assert!(back.mesh.triangle_count() > 100);

    // 3. AddLathe + SelectByName + custom PNG image texture round-trip
    run(
        &mut s,
        vec![
            AddLathe {
                profile: None,
                segments: Some(32),
                position: Some([-0.5, 0.0, -0.2]),
            },
            Rename { name: "手工白陶花瓶".into() },
            SelectByName { name: "弧形椅背".into(), extend: false },
        ],
    )?;
    assert_eq!(s.selected_node().unwrap().name, "弧形椅背");

    let tmp = std::env::temp_dir().join(format!("qa3d_tex_test_{}.png", std::process::id()));
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([220, 140, 90, 255]));
    img.save(&tmp)?;
    run(
        &mut s,
        vec![
            SelectByName { name: "手工白陶花瓶".into(), extend: false },
            SetImageTexture { path: tmp.to_string_lossy().into_owned() },
        ],
    )?;
    let vase = s.selected_node().unwrap();
    assert!(vase.material.base_color_tex.is_some());
    assert_eq!(s.textures.len(), 1);
    run(&mut s, vec![ClearImageTexture {}])?;
    assert!(s.selected_node().unwrap().material.base_color_tex.is_none());
    let _ = std::fs::remove_file(&tmp);

    // 4. Multi-light add/update/remove up to 8 lights
    let initial_lights = s.lights.len();
    for i in 0..3 {
        run(
            &mut s,
            vec![AddLight {
                light: Light3D {
                    name: format!("暖灯 #{i}"),
                    kind: LightKind::Point,
                    position_or_dir: [i as f32, 1.5, -0.5],
                    color: [1.0, 0.85, 0.65],
                    intensity: 2.2,
                    cast_shadows: false,
                },
            }],
        )?;
    }
    assert_eq!(s.lights.len(), initial_lights + 3);
    let last_idx = s.lights.len() - 1;
    run(
        &mut s,
        vec![UpdateLight {
            index: last_idx,
            light: Light3D {
                name: "台灯主光".into(),
                kind: LightKind::Point,
                position_or_dir: [-0.8, 1.2, -0.7],
                color: [1.0, 0.9, 0.72],
                intensity: 3.5,
                cast_shadows: false,
            },
        }],
    )?;
    assert_eq!(s.lights[last_idx].name, "台灯主光");
    assert_eq!(s.lights[last_idx].intensity, 3.5);
    run(&mut s, vec![RemoveLight { index: last_idx }])?;
    assert_eq!(s.lights.len(), initial_lights + 2);
    Ok(())
}

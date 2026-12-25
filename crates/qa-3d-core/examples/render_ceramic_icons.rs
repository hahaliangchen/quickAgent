//! Generates the 6 soft-ceramic 3D primitive PNG icons for QuickAgent Modeling Factory
//! using qa-3d-core's own offline PBR path tracer with transparent background.

use std::path::PathBuf;

use image::{RgbaImage, imageops::FilterType};
use qa_3d_core::{
    Camera3D, Edit, ExportBackground, Light3D, LightKind, Modifier, PathTraceOptions, PbrMaterial,
    RectLight, Scene3D, StackItem, Transform3D, mesh, pathtracer::render_pathtrace,
};

fn base_studio_scene() -> Scene3D {
    let mut s = Scene3D::new("ceramic_icon");
    s.show_grid = false;
    s.show_gizmo = false;
    s.ambient_intensity = 0.22;
    s.exposure_ev = -0.30;
    s.sky_top = [0.84, 0.82, 0.78];
    s.sky_horizon = [0.60, 0.57, 0.53];
    s.lights = vec![
        Light3D {
            name: "Key".into(),
            kind: LightKind::Directional,
            position_or_dir: [-0.70, 0.85, 0.45],
            color: [1.0, 0.97, 0.92],
            intensity: 2.15,
            cast_shadows: true,
        },
        Light3D {
            name: "Rim".into(),
            kind: LightKind::Directional,
            position_or_dir: [0.80, 0.15, -0.35],
            color: [0.86, 0.91, 1.0],
            intensity: 0.45,
            cast_shadows: false,
        },
    ];
    s.rect_light = Some(RectLight {
        position: [-1.5, 2.3, 1.6],
        target: [0.0, 0.0, 0.0],
        size: [0.9, 0.9],
        color: [1.0, 0.99, 0.96],
        radiance: 2.4,
        shadows: true,
    });
    s.camera = Camera3D {
        target: [0.0, 0.0, 0.0],
        yaw_deg: 36.0,
        pitch_deg: 24.0,
        distance: 2.0,
        fov_y_deg: 32.0,
        orthographic: false,
        focal_length_mm: 58.0,
        focus_distance: 2.0,
        f_stop: 0.0,
    };
    s
}

fn ceramic_mat(rgba: [f32; 4], roughness: f32) -> PbrMaterial {
    PbrMaterial {
        base_color: rgba,
        metallic: 0.03,
        roughness,
        sheen: 0.20,
        sheen_tint: [1.0, 0.98, 0.94],
        ..PbrMaterial::default()
    }
}

fn render_icon(scene: &Scene3D, fill_scale: f32, out_path: &PathBuf) {
    let mut framed = scene.clone();
    let bounds = framed.scene_aabb();
    if bounds.is_valid() {
        framed.camera.target = bounds.center().to_array();
        let radius = (bounds.max - bounds.min).length() * 0.5;
        let half_fov = (framed.camera.fov_y_deg * 0.5).to_radians();
        framed.camera.distance = (radius / half_fov.sin()) * fill_scale;
    }
    let out = render_pathtrace(
        &framed,
        PathTraceOptions {
            width: 256,
            height: 256,
            samples: 64,
            max_bounces: 4,
            seed: 42,
            denoise: true,
            background: ExportBackground::Transparent,
        },
        None,
    )
    .expect("path trace icon");
    let img = RgbaImage::from_raw(out.width, out.height, out.display_rgba).expect("rgba image");
    let resized = image::imageops::resize(&img, 128, 128, FilterType::Lanczos3);
    resized.save(out_path).expect("save png");
    println!("Rendered {}", out_path.display());
}

fn main() {
    let out_dir = PathBuf::from("desktop-iced/assets/studio3d-icons");
    std::fs::create_dir_all(&out_dir).unwrap();

    // 1. Cube — warm ivory beveled porcelain with clear 3-tone shading
    {
        let mut s = base_studio_scene();
        s.add_node(
            "Cube",
            "Icon",
            Transform3D::default(),
            ceramic_mat([0.84, 0.79, 0.72, 1.0], 0.24),
            mesh::box_mesh(1.0, 1.0, 1.0),
        );
        s.nodes[0]
            .set_modifiers(vec![StackItem {
                enabled: true,
                modifier: Modifier::Bevel {
                    width: 0.13,
                    segments: 5,
                },
            }])
            .unwrap();
        render_icon(&s, 1.05, &out_dir.join("cube.png"));
    }

    // 2. Sphere — tactile warm-pearl porcelain sphere
    {
        let mut s = base_studio_scene();
        s.add_node(
            "Sphere",
            "Icon",
            Transform3D::default(),
            ceramic_mat([0.81, 0.77, 0.71, 1.0], 0.18),
            mesh::sphere_mesh(0.58, 48, 32),
        );
        render_icon(&s, 1.12, &out_dir.join("sphere.png"));
    }

    // 3. Cylinder — soft celadon-sage glazed ceramic cylinder
    {
        let mut s = base_studio_scene();
        s.add_node(
            "Cylinder",
            "Icon",
            Transform3D::default(),
            ceramic_mat([0.67, 0.78, 0.72, 1.0], 0.22),
            mesh::cylinder_mesh(0.46, 0.46, 0.96, 48),
        );
        render_icon(&s, 1.08, &out_dir.join("cylinder.png"));
    }

    // 4. Torus — rich coral-terracotta glazed ceramic ring (echoing studio3d.png!)
    {
        let mut s = base_studio_scene();
        s.add_node(
            "Torus",
            "Icon",
            Transform3D {
                rotation_deg: [46.0, -22.0, 14.0],
                ..Default::default()
            },
            ceramic_mat([0.85, 0.30, 0.17, 1.0], 0.20),
            mesh::torus_mesh(0.46, 0.18, 48, 28),
        );
        render_icon(&s, 0.82, &out_dir.join("torus.png"));
    }

    // 5. Plane — beveled warm porcelain tile slab
    {
        let mut s = base_studio_scene();
        s.add_node(
            "Plane",
            "Icon",
            Transform3D::default(),
            ceramic_mat([0.83, 0.78, 0.71, 1.0], 0.24),
            mesh::box_mesh(1.15, 0.18, 1.15),
        );
        s.nodes[0]
            .set_modifiers(vec![StackItem {
                enabled: true,
                modifier: Modifier::Bevel {
                    width: 0.05,
                    segments: 4,
                },
            }])
            .unwrap();
        s.camera.pitch_deg = 32.0;
        render_icon(&s, 1.08, &out_dir.join("plane.png"));
    }

    // 6. Curve — mist-teal glazed ceramic S-curve tube + satin-gold endpoint beads
    {
        let mut s = base_studio_scene();
        let mut curve = qa_3d_core::curve::Curve::default();
        curve.radius = 0.085;
        Edit::AddCurve {
            curve: curve.clone(),
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        s.nodes[0].material = ceramic_mat([0.14, 0.46, 0.56, 1.0], 0.20);
        let gold = PbrMaterial {
            base_color: [0.86, 0.64, 0.22, 1.0],
            metallic: 0.72,
            roughness: 0.20,
            ..PbrMaterial::default()
        };
        if let (Some(first), Some(last)) = (curve.points.first(), curve.points.last()) {
            let base_pos = s.nodes[0].transform.position;
            for pt in [first.position, last.position] {
                s.add_node(
                    "Bead",
                    "Icon",
                    Transform3D {
                        position: [
                            base_pos[0] + pt[0],
                            base_pos[1] + pt[1],
                            base_pos[2] + pt[2],
                        ],
                        ..Default::default()
                    },
                    gold.clone(),
                    mesh::sphere_mesh(0.115, 24, 16),
                );
            }
        }
        s.camera.yaw_deg = 18.0;
        s.camera.pitch_deg = 36.0;
        render_icon(&s, 0.96, &out_dir.join("curve.png"));
    }
}

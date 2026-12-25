//! Built-in 3D Studio preset scenes:
//! 1. `workstation_lab_scene()` — High-craft sunlit natural-oak workstation benchmark
//!    (「工位实验室 · 原木日光」: standing desk, 3-drawer cabinet, ergonomic chair, monitor,
//!    keyboard/mouse, orange architect lamp, mug/notebook, ribbed terracotta potted plant,
//!    3-panel tall sunlit window, speckled carpet & corner walls).
//! 2. `default_cube_scene()` — Clean Blender-style startup scene.

use glam::{Mat4, Quat, Vec3};
use std::f32::consts::TAU;

use crate::math::Transform3D;
use crate::mesh::{
    MeshData, beveled_box_mesh, box_mesh, curved_ergonomic_backrest_mesh, curved_seat_cushion_mesh,
    cylinder_mesh, lathe_mesh, leaf_blade_mesh, plane_mesh, sphere_mesh, torus_mesh, tube_mesh,
};
use crate::scene::{Camera3D, Light3D, LightKind, PbrMaterial, ProceduralTex, Scene3D};

/// Classic minimal Blender startup scene: studio beveled cube on grid.
pub fn default_cube_scene() -> Scene3D {
    let mut s = Scene3D::new("默认场景 · 立方体");
    s.show_grid = true;
    s.camera = Camera3D {
        target: [0.0, 0.35, 0.0],
        yaw_deg: -38.0,
        pitch_deg: 24.0,
        distance: 3.2,
        fov_y_deg: 38.0,
        orthographic: false,
        focus_distance: 3.2,
        ..Camera3D::default()
    };
    s.camera.sync_focal_from_fov();
    let id = s.add_node(
        "默认立方体",
        "基础几何",
        Transform3D::from_pos(0.0, 0.5, 0.0),
        PbrMaterial::solid(0.76, 0.78, 0.82, 0.05, 0.36),
        box_mesh(1.0, 1.0, 1.0),
    );
    s.nodes.last_mut().unwrap().set_modifiers(vec![crate::StackItem {
        enabled: true,
        modifier: crate::Modifier::Bevel { width: 0.045, segments: 4 },
    }]).expect("valid preset box bevel");
    s.selected_id = Some(id);
    s
}

/// High-craft sunlit modern office workstation benchmark scene (「工位实验室 · 原木日光」).
pub fn workstation_lab_scene() -> Scene3D {
    let mut s = Scene3D::new("工位实验室 · 原木日光");
    s.show_grid = false;
    s.show_gizmo = true;
    s.sky_top = [0.91, 0.94, 0.97];
    s.sky_horizon = [0.97, 0.96, 0.94];
    s.ambient_intensity = 0.44;
    s.bounce_strength = 0.8;
    s.camera = Camera3D {
        target: [0.04, 0.66, -0.06],
        yaw_deg: 21.0,
        pitch_deg: 19.0,
        distance: 4.05,
        fov_y_deg: 36.0,
        orthographic: false,
        focus_distance: 4.05,
        ..Camera3D::default()
    };
    s.camera.sync_focal_from_fov();
    s.lights = vec![
        Light3D {
            name: "窗外主日光 (Sun)".into(),
            kind: LightKind::Directional,
            position_or_dir: [-0.74, 0.56, 0.37],
            color: [1.0, 0.97, 0.91],
            intensity: 2.35,
            cast_shadows: true,
        },
        Light3D {
            name: "室内漫反射补光".into(),
            kind: LightKind::Directional,
            position_or_dir: [0.52, 0.62, 0.58],
            color: [0.88, 0.92, 0.98],
            intensity: 0.68,
            cast_shadows: false,
        },
        Light3D {
            name: "台灯暖点光".into(),
            kind: LightKind::Point,
            position_or_dir: [-0.46, 1.12, -0.18],
            color: [1.0, 0.86, 0.68],
            intensity: 0.75,
            cast_shadows: false,
        },
    ];

    // ── Shared PBR Materials ──────────────────────────────────────────────────
    let mat_carpet = PbrMaterial::solid(0.32, 0.31, 0.30, 0.0, 0.95)
        .with_tex(ProceduralTex::OfficeCarpet, 8.5);
    let mat_wall = PbrMaterial::solid(0.91, 0.91, 0.90, 0.0, 0.88);
    let mat_window_frame = PbrMaterial::solid(0.96, 0.96, 0.95, 0.05, 0.38);
    let mat_window_glass = PbrMaterial::solid(0.98, 0.97, 0.94, 0.0, 0.15)
        .with_tex(ProceduralTex::FrostedWindow, 1.0)
        .with_emissive(0.45, 0.44, 0.41);
    let mat_oak = PbrMaterial::solid(0.74, 0.55, 0.35, 0.0, 0.36)
        .with_tex(ProceduralTex::WoodOak, 2.2);
    let mat_leg_white = PbrMaterial::solid(0.90, 0.91, 0.92, 0.24, 0.30);
    let mat_slate_blue = PbrMaterial::solid(0.18, 0.30, 0.43, 0.35, 0.30);
    let mat_cab_dark = PbrMaterial::solid(0.10, 0.12, 0.15, 0.18, 0.38);
    let mat_chair_dark = PbrMaterial::solid(0.13, 0.19, 0.23, 0.06, 0.46);
    let mat_chair_mesh = PbrMaterial::solid(0.11, 0.15, 0.18, 0.02, 0.74)
        .with_tex(ProceduralTex::MeshFabric, 18.0);
    let mat_chrome = PbrMaterial::solid(0.88, 0.90, 0.93, 0.94, 0.14)
        .with_tex(ProceduralTex::BrushedMetal, 4.0);
    let mat_rubber = PbrMaterial::solid(0.08, 0.09, 0.10, 0.02, 0.68);
    let mat_monitor_bezel = PbrMaterial::solid(0.09, 0.10, 0.13, 0.25, 0.32);
    let mat_monitor_screen = PbrMaterial::solid(0.95, 0.95, 0.95, 0.0, 0.16)
        .with_tex(ProceduralTex::ForestWallpaper, 1.0);
    let mat_desk_mat = PbrMaterial::solid(0.58, 0.54, 0.50, 0.0, 0.86);
    let mat_keycaps = PbrMaterial::solid(0.09, 0.10, 0.12, 0.05, 0.50);
    let mat_white_ceramic = PbrMaterial::solid(0.94, 0.93, 0.91, 0.02, 0.20);
    let mat_lamp_orange = PbrMaterial::solid(0.88, 0.28, 0.08, 0.22, 0.26);
    let mat_notebook = PbrMaterial::solid(0.49, 0.39, 0.29, 0.0, 0.72);
    let mat_terracotta = PbrMaterial::solid(0.73, 0.40, 0.24, 0.0, 0.76)
        .with_tex(ProceduralTex::Terracotta, 2.0);
    let mat_soil = PbrMaterial::solid(0.21, 0.16, 0.12, 0.0, 0.96);
    let mat_stem = PbrMaterial::solid(0.20, 0.42, 0.14, 0.0, 0.62);
    let mat_leaf = PbrMaterial::solid(0.28, 0.52, 0.19, 0.0, 0.42)
        .with_tex(ProceduralTex::LeafVein, 1.0);

    // ── 1. Architectural Corner Room & 3-Panel Sunlit Window ──────────────────
    let floor_id = s.add_node(
        "地毯地面",
        "建筑空间",
        Transform3D::from_pos(0.8, 0.0, 0.4),
        mat_carpet,
        plane_mesh(8.5, 7.0, 1.0),
    );
    if let Some(n) = s.nodes.iter_mut().find(|n| n.id == floor_id) {
        n.selectable = false;
        n.cast_shadow = false;
    }

    let back_wall_id = s.add_node(
        "后侧白墙",
        "建筑空间",
        Transform3D::from_pos(1.2, 1.6, -1.02),
        mat_wall,
        box_mesh(8.5, 3.4, 0.08),
    );
    if let Some(n) = s.nodes.iter_mut().find(|n| n.id == back_wall_id) {
        n.selectable = false;
        n.cast_shadow = false;
    }

    // Baseboard skirting along back wall for realistic architectural grounding
    let skirt_id = s.add_node(
        "墙角踢脚线",
        "建筑空间",
        Transform3D::from_pos(1.2, 0.055, -0.97),
        mat_window_frame,
        beveled_box_mesh(8.5, 0.11, 0.024, 0.004, 2),
    );
    if let Some(n) = s.nodes.iter_mut().find(|n| n.id == skirt_id) {
        n.selectable = false;
        n.cast_shadow = false;
    }

    // Left sunlit 3-panel window wall (X = -1.68)
    let win_glass_id = s.add_node(
        "落地窗磨砂玻璃",
        "建筑空间",
        Transform3D::from_pos(-1.72, 1.5, 0.45),
        mat_window_glass,
        box_mesh(0.03, 2.85, 3.3),
    );
    if let Some(n) = s.nodes.iter_mut().find(|n| n.id == win_glass_id) {
        n.selectable = false;
        n.cast_shadow = false;
    }
    let mut win_frame = MeshData::from_parts(Vec::new(), Vec::new());
    // Beveled sill + top header + 4 vertical mullions creating 3 tall window bays
    win_frame.merge_other(
        &beveled_box_mesh(0.15, 0.16, 3.4, 0.010, 3),
        Mat4::from_translation(Vec3::new(0.0, 0.08, 0.0)),
    );
    win_frame.merge_other(
        &beveled_box_mesh(0.14, 0.12, 3.4, 0.008, 2),
        Mat4::from_translation(Vec3::new(0.0, 2.88, 0.0)),
    );
    for mz in [-1.52f32, -0.52, 0.52, 1.52] {
        win_frame.merge_other(
            &beveled_box_mesh(0.12, 2.84, 0.11, 0.008, 3),
            Mat4::from_translation(Vec3::new(0.0, 1.48, mz)),
        );
    }
    let wf_id = s.add_node(
        "落地窗框与窗棂",
        "建筑空间",
        Transform3D::from_pos(-1.68, 0.0, 0.45),
        mat_window_frame,
        win_frame,
    );
    if let Some(n) = s.nodes.iter_mut().find(|n| n.id == wf_id) {
        n.selectable = false;
    }

    // ── 2. Natural Oak Standing Desk (tabletop + T-legs + blue accent collars) ─
    let desk_y = 0.745f32;
    let desk_z = -0.34f32;
    let desk_w = 1.56f32;
    let desk_d = 0.74f32;

    s.add_node(
        "原木桌面",
        "升降办公桌",
        Transform3D::from_pos(0.0, desk_y, desk_z),
        mat_oak,
        box_mesh(desk_w, 0.042, desk_d),
    );
    s.nodes.last_mut().unwrap().set_modifiers(vec![crate::StackItem {
        enabled: true,
        modifier: crate::Modifier::Bevel { width: 0.007, segments: 3 },
    }]).expect("valid preset box bevel");

    let mut legs_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    let mut collars_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    for side in [-1.0f32, 1.0f32] {
        let lx = side * 0.62;
        legs_mesh.merge_other(
            &beveled_box_mesh(0.075, 0.036, 0.62, 0.006, 3),
            Mat4::from_translation(Vec3::new(lx, 0.018, 0.0)),
        );
        legs_mesh.merge_other(
            &beveled_box_mesh(0.072, 0.36, 0.072, 0.006, 3),
            Mat4::from_translation(Vec3::new(lx, 0.21, 0.0)),
        );
        legs_mesh.merge_other(
            &beveled_box_mesh(0.062, 0.35, 0.062, 0.005, 3),
            Mat4::from_translation(Vec3::new(lx, 0.56, 0.0)),
        );
        legs_mesh.merge_other(
            &beveled_box_mesh(0.06, 0.032, 0.52, 0.004, 2),
            Mat4::from_translation(Vec3::new(lx, 0.715, 0.0)),
        );
        collars_mesh.merge_other(
            &beveled_box_mesh(0.080, 0.038, 0.080, 0.005, 3),
            Mat4::from_translation(Vec3::new(lx, 0.39, 0.0)),
        );
    }
    // Under-desk longitudinal support rail
    legs_mesh.merge_other(
        &box_mesh(1.22, 0.04, 0.05),
        Mat4::from_translation(Vec3::new(0.0, 0.705, -0.06)),
    );
    s.add_node(
        "升降桌金属支架",
        "升降办公桌",
        Transform3D::from_pos(0.0, 0.0, desk_z),
        mat_leg_white,
        legs_mesh,
    );
    s.add_node(
        "桌腿蓝灰饰环",
        "升降办公桌",
        Transform3D::from_pos(0.0, 0.0, desk_z),
        mat_slate_blue,
        collars_mesh,
    );

    // ── 3. Three-Drawer Rolling File Cabinet (under right side of desk) ───────
    let cab_x = 0.33f32;
    let cab_z = desk_z + 0.04;
    let mut cab_shell = MeshData::from_parts(Vec::new(), Vec::new());
    cab_shell.merge_other(
        &beveled_box_mesh(0.39, 0.56, 0.48, 0.007, 3),
        Mat4::from_translation(Vec3::new(0.0, 0.31, 0.0)),
    );
    // 4 casters underneath
    for (cx, cz) in [(-0.14, -0.18), (0.14, -0.18), (-0.14, 0.18), (0.14, 0.18)] {
        cab_shell.merge_other(
            &cylinder_mesh(0.022, 0.022, 0.024, 12),
            Mat4::from_translation(Vec3::new(cx, 0.022, cz)),
        );
    }
    s.add_node(
        "文件柜深色主体",
        "三层文件柜",
        Transform3D::from_pos(cab_x, 0.0, cab_z),
        mat_cab_dark,
        cab_shell,
    );

    let mut drawers_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    let mut handles_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    for (dy, dh) in [(0.495f32, 0.140f32), (0.335, 0.150), (0.145, 0.190)] {
        drawers_mesh.merge_other(
            &beveled_box_mesh(0.362, dh, 0.024, 0.005, 3),
            Mat4::from_translation(Vec3::new(0.0, dy, 0.246)),
        );
        handles_mesh.merge_other(
            &beveled_box_mesh(0.115, 0.018, 0.014, 0.004, 2),
            Mat4::from_translation(Vec3::new(0.0, dy + dh * 0.24, 0.262)),
        );
    }
    // Keyhole accent on top-right of first drawer
    handles_mesh.merge_other(
        &cylinder_mesh(0.010, 0.010, 0.012, 12),
        Mat4::from_translation(Vec3::new(0.135, 0.535, 0.258))
            * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2),
    );
    s.add_node(
        "文件柜白色抽屉",
        "三层文件柜",
        Transform3D::from_pos(cab_x, 0.0, cab_z),
        mat_leg_white,
        drawers_mesh,
    );
    s.add_node(
        "文件柜蓝灰拉手",
        "三层文件柜",
        Transform3D::from_pos(cab_x, 0.0, cab_z),
        mat_slate_blue,
        handles_mesh,
    );

    // ── 4. Ergonomic Office Chair (5-star chrome base, curved back, headrest) ─
    let chair_x = -0.50f32;
    let chair_z = 0.50f32;
    let chair_rot_y = 104.0f32; // side-3/4 profile facing toward desk & monitor like the photo

    let mut base_chrome = MeshData::from_parts(Vec::new(), Vec::new());
    let mut base_wheels = MeshData::from_parts(Vec::new(), Vec::new());
    // Central hub & pneumatic gas lift
    base_chrome.merge_other(
        &cylinder_mesh(0.042, 0.036, 0.10, 20),
        Mat4::from_translation(Vec3::new(0.0, 0.11, 0.0)),
    );
    base_wheels.merge_other(
        &cylinder_mesh(0.028, 0.026, 0.27, 20),
        Mat4::from_translation(Vec3::new(0.0, 0.27, 0.0)),
    );
    // 5 star arms + twin casters (beveled brushed aluminum)
    for i in 0..5 {
        let ang = (i as f32 / 5.0) * TAU + 0.35;
        let rot = Mat4::from_rotation_y(ang);
        base_chrome.merge_other(
            &beveled_box_mesh(0.036, 0.026, 0.31, 0.007, 3),
            rot * Mat4::from_translation(Vec3::new(0.0, 0.095, 0.155))
                * Mat4::from_rotation_x(0.14),
        );
        base_wheels.merge_other(
            &cylinder_mesh(0.028, 0.028, 0.042, 16),
            rot * Mat4::from_translation(Vec3::new(0.0, 0.028, 0.305))
                * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
        );
        base_wheels.merge_other(
            &cylinder_mesh(0.012, 0.012, 0.045, 10),
            rot * Mat4::from_translation(Vec3::new(0.0, 0.062, 0.305)),
        );
    }
    // Armrest chrome upright struts + headrest metallic post
    for sx in [-0.27f32, 0.27] {
        base_chrome.merge_other(
            &box_mesh(0.026, 0.21, 0.032),
            Mat4::from_translation(Vec3::new(sx, 0.56, 0.02)),
        );
    }
    base_chrome.merge_other(
        &cylinder_mesh(0.016, 0.016, 0.14, 14),
        Mat4::from_translation(Vec3::new(0.0, 1.07, -0.22)),
    );
    s.add_node(
        "座椅金属五爪与支架",
        "人体工学椅",
        Transform3D::from_pos(chair_x, 0.0, chair_z).with_rot_deg(0.0, chair_rot_y, 0.0),
        mat_chrome,
        base_chrome,
    );
    s.add_node(
        "座椅万向轮与气压杆",
        "人体工学椅",
        Transform3D::from_pos(chair_x, 0.0, chair_z).with_rot_deg(0.0, chair_rot_y, 0.0),
        mat_rubber,
        base_wheels,
    );

    // Sculpted waterfall seat cushion + S-curve ergonomic high backrest + contoured headrest
    let mut chair_body = MeshData::from_parts(Vec::new(), Vec::new());
    chair_body.merge_other(
        &curved_seat_cushion_mesh(0.50, 0.49, 0.082),
        Mat4::from_translation(Vec3::new(0.0, 0.456, 0.015)),
    );
    chair_body.merge_other(
        &curved_ergonomic_backrest_mesh(0.46, 0.56, 0.056),
        Mat4::from_translation(Vec3::new(0.0, 0.76, -0.225)) * Mat4::from_rotation_x(-0.08),
    );
    // Curved headrest pillow + beveled soft PU armrest pads on dark chair shell
    chair_body.merge_other(
        &sphere_mesh(0.095, 24, 16),
        Mat4::from_translation(Vec3::new(0.0, 1.155, -0.195))
            * Mat4::from_scale(Vec3::new(1.18, 0.54, 0.46)),
    );
    for sx in [-0.27f32, 0.27] {
        chair_body.merge_other(
            &beveled_box_mesh(0.078, 0.030, 0.26, 0.010, 3),
            Mat4::from_translation(Vec3::new(sx, 0.675, 0.03)),
        );
    }
    s.add_node(
        "座椅座垫靠背与头枕",
        "人体工学椅",
        Transform3D::from_pos(chair_x, 0.0, chair_z).with_rot_deg(0.0, chair_rot_y, 0.0),
        mat_chair_dark,
        chair_body,
    );

    // Breathable curved inner lumbar mesh panel
    let mut chair_pads = MeshData::from_parts(Vec::new(), Vec::new());
    chair_pads.merge_other(
        &curved_ergonomic_backrest_mesh(0.39, 0.48, 0.022),
        Mat4::from_translation(Vec3::new(0.0, 0.76, -0.192)) * Mat4::from_rotation_x(-0.08),
    );
    s.add_node(
        "座椅扶手与网布靠垫",
        "人体工学椅",
        Transform3D::from_pos(chair_x, 0.0, chair_z).with_rot_deg(0.0, chair_rot_y, 0.0),
        mat_chair_mesh,
        chair_pads,
    );

    // ── 5. Desktop Props (Monitor, Desk Mat, Keyboard, Mouse, Lamp, Mug, Book) ─
    let top_y = desk_y + 0.021;

    // Monitor stand + slim bezel + sunlit forest wallpaper display
    let mut mon_stand = MeshData::from_parts(Vec::new(), Vec::new());
    mon_stand.merge_other(&box_mesh(0.24, 0.016, 0.16), Mat4::from_translation(Vec3::new(0.0, 0.008, 0.0)));
    mon_stand.merge_other(&box_mesh(0.055, 0.24, 0.032), Mat4::from_translation(Vec3::new(0.0, 0.13, -0.04)));
    s.add_node(
        "显示器蓝灰支架",
        "桌面设备",
        Transform3D::from_pos(0.02, top_y, desk_z - 0.16),
        mat_slate_blue,
        mon_stand,
    );
    s.add_node(
        "显示器机身边框",
        "桌面设备",
        Transform3D::from_pos(0.02, top_y + 0.315, desk_z - 0.15),
        mat_monitor_bezel,
        beveled_box_mesh(0.64, 0.37, 0.026, 0.005, 3),
    );
    s.add_node(
        "显示器森林壁纸屏",
        "桌面设备",
        Transform3D::from_pos(0.02, top_y + 0.318, desk_z - 0.135),
        mat_monitor_screen,
        box_mesh(0.61, 0.335, 0.004),
    );

    // Desk mat + mechanical keyboard + sculpted mouse
    s.add_node(
        "浅灰棕桌垫",
        "桌面设备",
        Transform3D::from_pos(-0.02, top_y + 0.0025, desk_z + 0.14),
        mat_desk_mat,
        beveled_box_mesh(0.76, 0.005, 0.30, 0.002, 2),
    );
    s.add_node(
        "键盘白色底座",
        "桌面设备",
        Transform3D::from_pos(-0.11, top_y + 0.013, desk_z + 0.13),
        mat_white_ceramic,
        beveled_box_mesh(0.36, 0.016, 0.135, 0.004, 2),
    );
    let mut keys_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    for row in 0..4 {
        let kz = -0.042 + row as f32 * 0.027;
        keys_mesh.merge_other(
            &beveled_box_mesh(0.335, 0.011, 0.021, 0.003, 2),
            Mat4::from_translation(Vec3::new(0.0, 0.0, kz)),
        );
    }
    s.add_node(
        "机械键盘键帽",
        "桌面设备",
        Transform3D::from_pos(-0.11, top_y + 0.025, desk_z + 0.13),
        mat_keycaps,
        keys_mesh,
    );
    s.add_node(
        "白色无线鼠标",
        "桌面设备",
        Transform3D::from_pos(0.19, top_y + 0.018, desk_z + 0.14),
        mat_white_ceramic,
        sphere_mesh(0.048, 20, 14),
    );
    if let Some(m) = s.nodes.last_mut() {
        m.transform.scale = [0.68, 0.42, 1.15];
    }

    // Orange Articulated Architect Desk Lamp (left corner of desk)
    let lamp_x = -0.56f32;
    let lamp_z = desk_z - 0.12;
    let mut lamp_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    // Circular weighted base
    lamp_mesh.merge_other(
        &cylinder_mesh(0.068, 0.062, 0.020, 24),
        Mat4::from_translation(Vec3::new(0.0, 0.010, 0.0)),
    );
    // Lower double-bar articulated arm (leaning back-right)
    let p0 = Vec3::new(0.0, 0.02, 0.0);
    let p1 = Vec3::new(-0.08, 0.25, -0.04);
    let p2 = Vec3::new(0.07, 0.45, 0.02);
    lamp_mesh.merge_other(&tube_mesh(&[p0, p1], 0.009, 0.008, 10), Mat4::IDENTITY);
    lamp_mesh.merge_other(
        &tube_mesh(&[p0 + Vec3::new(0.016, 0.0, 0.0), p1 + Vec3::new(0.016, 0.0, 0.0)], 0.006, 0.006, 8),
        Mat4::IDENTITY,
    );
    lamp_mesh.merge_other(&sphere_mesh(0.016, 12, 10), Mat4::from_translation(p1));
    // Upper articulated arm
    lamp_mesh.merge_other(&tube_mesh(&[p1, p2], 0.008, 0.007, 10), Mat4::IDENTITY);
    lamp_mesh.merge_other(&sphere_mesh(0.015, 12, 10), Mat4::from_translation(p2));
    // Lathe bell shade tilted downward toward desk center
    let shade_profile = [
        (0.076, 0.0),
        (0.066, 0.035),
        (0.045, 0.085),
        (0.024, 0.125),
        (0.016, 0.145),
    ];
    let shade = lathe_mesh(&shade_profile, 24);
    let shade_xform = Mat4::from_translation(p2 + Vec3::new(0.045, -0.065, 0.025))
        * Mat4::from_quat(Quat::from_euler(glam::EulerRot::YXZ, 0.35, 0.0, -0.78));
    lamp_mesh.merge_other(&shade, shade_xform);
    let lamp_id = s.add_node(
        "亮橙折臂台灯",
        "桌面道具",
        Transform3D::from_pos(lamp_x, top_y, lamp_z),
        mat_lamp_orange,
        lamp_mesh,
    );
    s.selected_id = Some(lamp_id);

    // White Ceramic Coffee Mug (lathed cup + torus handle)
    let mug_x = 0.48f32;
    let mug_z = desk_z + 0.04;
    let mut mug_mesh = lathe_mesh(
        &[(0.034, 0.0), (0.038, 0.006), (0.039, 0.088), (0.036, 0.092), (0.033, 0.088), (0.032, 0.012)],
        24,
    );
    mug_mesh.merge_other(
        &torus_mesh(0.024, 0.0055, 18, 10),
        Mat4::from_translation(Vec3::new(0.038, 0.048, 0.0))
            * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2),
    );
    s.add_node(
        "白色马克杯",
        "桌面道具",
        Transform3D::from_pos(mug_x, top_y, mug_z),
        mat_white_ceramic,
        mug_mesh,
    );

    // Brown Notebook on right side (beveled cover)
    s.add_node(
        "棕色笔记本",
        "桌面道具",
        Transform3D::from_pos(0.45, top_y + 0.009, desk_z + 0.21).with_rot_deg(0.0, -8.0, 0.0),
        mat_notebook,
        beveled_box_mesh(0.18, 0.018, 0.23, 0.004, 2),
    );

    // ── 6. Large Ribbed Terracotta Potted Plant (right side of desk) ──────────
    let pot_x = 1.12f32;
    let pot_z = 0.02f32;
    let pot_profile = [
        (0.001, 0.0),
        (0.175, 0.0),
        (0.215, 0.06),
        (0.265, 0.16),
        (0.285, 0.25),
        (0.272, 0.34),
        (0.255, 0.39),
        (0.278, 0.42), // rolled rim belly
        (0.284, 0.455),
        (0.262, 0.472), // top lip
        (0.238, 0.458),
        (0.230, 0.39),
    ];
    s.add_node(
        "红陶圆腹大花盆",
        "绿植盆栽",
        Transform3D::from_pos(pot_x, 0.0, pot_z),
        mat_terracotta,
        lathe_mesh(&pot_profile, 128),
    );
    s.add_node(
        "花盆培养土",
        "绿植盆栽",
        Transform3D::from_pos(pot_x, 0.415, pot_z),
        mat_soil,
        cylinder_mesh(0.236, 0.232, 0.04, 96),
    );

    // Curved stems + 20 heart/arrowhead botanical leaves fanning out naturally
    let mut stems_mesh = MeshData::from_parts(Vec::new(), Vec::new());
    let mut leaves_mesh = MeshData::from_parts(Vec::new(), Vec::new());

    let leaf_specs: &[(f32, f32, f32, f32, f32, f32)] = &[
        // (azimuth_deg, stem_height, spread_r, leaf_len, leaf_w, pitch_deg)
        (0.0, 0.38, 0.16, 0.24, 0.18, 18.0),
        (28.0, 0.44, 0.20, 0.26, 0.20, 24.0),
        (58.0, 0.34, 0.22, 0.27, 0.21, 32.0),
        (92.0, 0.42, 0.19, 0.25, 0.19, 26.0),
        (125.0, 0.36, 0.21, 0.24, 0.18, 30.0),
        (160.0, 0.45, 0.18, 0.25, 0.19, 22.0),
        (195.0, 0.35, 0.22, 0.26, 0.20, 28.0),
        (225.0, 0.41, 0.24, 0.29, 0.22, 34.0),
        (258.0, 0.33, 0.25, 0.28, 0.22, 36.0),
        (292.0, 0.46, 0.20, 0.26, 0.20, 20.0),
        (325.0, 0.39, 0.21, 0.25, 0.19, 26.0),
        // Upper crown leaves
        (15.0, 0.56, 0.11, 0.22, 0.17, 12.0),
        (75.0, 0.54, 0.13, 0.23, 0.17, 16.0),
        (140.0, 0.58, 0.12, 0.21, 0.16, 14.0),
        (210.0, 0.55, 0.14, 0.24, 0.18, 18.0),
        (275.0, 0.57, 0.12, 0.22, 0.17, 15.0),
        (338.0, 0.52, 0.14, 0.23, 0.18, 17.0),
        // Lower draping rim leaves
        (45.0, 0.24, 0.24, 0.24, 0.18, 42.0),
        (180.0, 0.25, 0.23, 0.23, 0.18, 40.0),
        (240.0, 0.22, 0.25, 0.25, 0.19, 44.0),
    ];

    for (idx, &(az_deg, stem_h, spread, len, width, pitch_deg)) in leaf_specs.iter().enumerate() {
        let az = az_deg.to_radians();
        let dir_xz = Vec3::new(az.sin(), 0.0, az.cos());
        let root = Vec3::new(dir_xz.x * 0.05, 0.41, dir_xz.z * 0.05);
        let mid = Vec3::new(
            dir_xz.x * (spread * 0.58),
            0.41 + stem_h * 0.62,
            dir_xz.z * (spread * 0.58),
        );
        let tip = Vec3::new(dir_xz.x * spread, 0.41 + stem_h, dir_xz.z * spread);
        stems_mesh.merge_other(&tube_mesh(&[root, mid, tip], 0.0085, 0.0045, 7), Mat4::IDENTITY);

        let blade = leaf_blade_mesh(len, width, 0.042);
        let roll = ((idx as f32 * 1.7).sin()) * 0.18;
        let q = Quat::from_euler(glam::EulerRot::YXZ, az, pitch_deg.to_radians(), roll);
        leaves_mesh.merge_other(&blade, Mat4::from_rotation_translation(q, tip));
    }

    s.add_node(
        "绿植茎干",
        "绿植盆栽",
        Transform3D::from_pos(pot_x, 0.0, pot_z),
        mat_stem,
        stems_mesh,
    );
    s.add_node(
        "心形叶脉绿叶群",
        "绿植盆栽",
        Transform3D::from_pos(pot_x, 0.0, pot_z),
        mat_leaf,
        leaves_mesh,
    );

    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io_glb::{export_scene_glb, import_glb_meshes};
    use crate::io_obj::{export_scene_obj_mtl, import_obj_meshes};

    #[test]
    fn workstation_preset_builds_cleanly_and_supports_ray_picking() {
        let scene = workstation_lab_scene();
        let (vis, verts, tris) = scene.total_stats();
        assert!(vis >= 20, "expected >= 20 scene parts, got {vis}");
        assert!(verts > 5_000 && tris > 5_000, "expected rich geometry, got {verts}v / {tris}t");

        // Scanning rays across the workstation viewport should pick multiple selectable objects
        let hits: Vec<u64> = [(0.50, 0.44), (0.50, 0.56), (0.36, 0.60), (0.72, 0.55)]
            .into_iter()
            .filter_map(|(u, v)| scene.pick_node(u, v, 16.0 / 9.0))
            .collect();
        assert!(!hits.is_empty(), "viewport rays should pick selectable workstation objects");
    }

    #[test]
    fn obj_mtl_and_glb_roundtrip_preserve_geometry_and_materials() {
        let scene = default_cube_scene();
        let tmp = std::env::temp_dir().join(format!("qa_3d_core_io_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let expected_tris = scene.nodes[0].mesh.triangle_count();
        let expected_rough = scene.nodes[0].material.roughness;
        let obj_path = tmp.join("cube.obj");
        let (_, mtl_path) = export_scene_obj_mtl(&scene, &obj_path).unwrap();
        assert!(std::path::Path::new(&mtl_path).is_file());
        let imported_obj = import_obj_meshes(&obj_path).unwrap();
        assert_eq!(imported_obj.len(), 1);
        assert_eq!(imported_obj[0].1.triangle_count(), expected_tris);

        let glb_path = tmp.join("cube.glb");
        export_scene_glb(&scene, &glb_path).unwrap();
        let imported_glb = import_glb_meshes(&glb_path).unwrap();
        assert_eq!(imported_glb.len(), 1);
        assert_eq!(imported_glb[0].1.triangle_count(), expected_tris);
        assert!((imported_glb[0].2.roughness - expected_rough).abs() < 0.01);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

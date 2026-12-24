export class Studio3DCameraNavigation {
  static tags = ["rust","camera","orbit","pan","zoom","framing","orthographic","studio3d","projection"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "crates/qa-3d-core/src/scene.rs",
    "crates/qa-3d-core/src/scene.rs::Camera3D::proj_matrix",
    "crates/qa-3d-core/src/scene.rs::Camera3D::orbit",
    "crates/qa-3d-core/src/scene.rs::Camera3D::target_half_height",
    "crates/qa-3d-core/src/scene.rs::Camera3D::pan_viewport",
    "crates/qa-3d-core/src/scene.rs::Camera3D::zoom_at",
    "crates/qa-3d-core/src/scene.rs::Camera3D::frame_bounds",
    "crates/qa-3d-core/src/scene.rs::navigation_tests", "crates/qa-3d-core/src/scene.rs::Camera3D::eye", "crates/qa-3d-core/src/scene.rs::Camera3D::view_matrix"
  ];
  static rules = [
    "Camera3D 的 proj_matrix 用 target_half_height() 作为正交半高（正交半宽 = 半高 × aspect，near 0.05、far 80），透视分支用 perspective_rh(fov_y_deg, aspect)，因此正交与透视切换时画面中心尺度保持连续。",
    "target_half_height 在透视下是 distance × tan(fov_y/2)，正交下是 (distance × 0.42).max(0.2)，两者都与视口尺寸无关。",
    "orbit 把像素增量直接乘固定灵敏度（yaw 减 dx × 0.42°/px、pitch 加 dy × 0.35°/px，pitch 夹在 ±85°），不读取视口尺寸，因此传入混有窗口偏移或控件局部偏移的错误坐标会立刻表现为视角跳转。",
    "pan_viewport(dx, dy, height) 按目标平面的可见半高换算：scale = 2 × target_half_height / height，把 (-dx, dy, 0) 经 view 矩阵逆转置变换到世界坐标后加到 target，使拖动时目标平面随光标等量移动。",
    "zoom_at 先记录缩放前的 target_half_height，调用 zoom 后取差值，再把光标归一化坐标 (nx, ny) 转为 NDC（x 乘 aspect）并经 view 逆转置映射，乘差值加到 target；缩放与到达距离上下限（0.45..30）时光标下的目标平面点都不漂移。",
    "frame_bounds 以包围盒对角线长度 × 0.55 为半径，按窄边比例 narrow = aspect.clamp(0.1, 1.0) 缩小取景：透视 fit = sin(atan(tan(fov_y / 2) × narrow))，正交 fit = 0.42 × narrow，distance = (radius / fit).clamp(0.45, 30)；只改 target 与 distance，保留 yaw/pitch 朝向，无效或非有限的包围盒直接忽略。",
    "相机导航回归由 scene.rs 的 navigation_tests 覆盖：pan_tracks_pixels_and_zoom_preserves_cursor_anchor 在透视与正交下断言平移产生等量投影位移、连续缩放后光标锚点不漂移；frame_selected_keeps_orientation_and_fits_portrait_views 断言框选后朝向不变且包围盒各角都落在剪裁体内。", "Camera3D::eye 在 pitch_deg 恰好为 90 时把视点直接放在目标正上方 distance × +Y（不走一般球坐标分支），view_matrix 对应把上方向换成 -Z，避免正俯视时 look_at_rh 与 +Y 上方向共线导致视图退化；其他俯仰角仍用 +Y。"
  ];
  static summary = "建模工厂 Camera3D 的相机数学：透视为 distance × tan(fov/2)、正交为 distance × 0.42 的可见半高换算，orbit 用固定像素灵敏度，pan_viewport 按视口逻辑高度与可见半高把像素位移变为世界平移，zoom_at 以视图逆转置保持光标下目标平面点不动，frame_bounds 按视口宽高比缩小取景并保留朝向。";
  static methods = [];
  static provenance = [{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":7,"seq":7501,"note":"archivist update","updated_at":"2026-12-24T12:58:10.658741400+00:00"}];
}

export class WorkstationLabPreset {
  static tags = ["rust","preset","scene","tessellation","studio3d","lathe","workstation"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "crates/qa-3d-core/src/presets.rs",
    "crates/qa-3d-core/src/presets.rs::workstation_lab_scene", "desktop-iced/crates/qa-iced-state/src/state/studio3d.rs::Studio3DState::workstation", "crates/qa-3d-core/src/presets.rs::default_cube_scene"
  ];
  static rules = [
    "工位实验室预设的红陶圆腹花盆由 lathe_mesh 按 128 段绕轴细分生成、培养土圆柱按 96 段生成，曲面细分写在预设构造函数里，修改预设只影响之后新建的场景，不会改写已保存的场景文件。",
    "该预设的初始机位是 target [0.04, 0.66, -0.06]、yaw 21°、pitch 19°、distance 4.05、fov 36° 的透视相机，并关闭网格、打开坐标轴。", "工位实验室预设载入时由 Studio3DState::workstation() 把同名 group 且成员不少于两个的对象提升为可编辑的组合节点并沿用分类名，不重新编号网格；只有单个成员的分类保持平铺。", "工位实验室的「原木桌面」是 1560×42×740 mm 的 box_mesh 加 Bevel{7 mm, 3 段} 修改器栈，默认立方体是 1 m 立方体加 Bevel{45 mm, 4 段} 栈；两者在预设构造时用 set_modifiers 求值，选中对象即可直接改倒角参数，不必重新生成整个模型。"
  ];
  static summary = "qa-3d-core 的「工位实验室 · 原木日光」基准场景与默认立方体场景：固定初始透视机位、关闭网格并开启坐标轴，红陶花盆用 128 段旋转体细分、培养土圆柱用 96 段，原木桌面与默认立方体以 Bevel 修改器栈表达倒角。";
  static methods = [];
  static provenance = [{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":6,"seq":6416,"note":"archivist update","updated_at":"2026-12-24T12:43:00.402197200+00:00"},{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":9,"seq":9834,"note":"archivist update","updated_at":"2026-12-24T13:30:12.275195100+00:00"}];
}

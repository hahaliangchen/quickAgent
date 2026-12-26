export class Studio3DRigidBodySimulation {
  static tags = ["rust","physics","rigid-body","studio3d","qa-3d-core","deterministic","sequence-render","timeline","preview-sync"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "crates/qa-3d-core/src/physics.rs",
    "crates/qa-3d-core/src/physics.rs::simulate_rigid_bodies_frames",
    "crates/qa-3d-core/src/physics.rs::simulate_rigid_bodies",
    "crates/qa-3d-core/src/physics.rs::snapshot_bodies",
    "crates/qa-3d-core/src/physics.rs::BodySim::compute_local_bounds",
    "crates/qa-3d-core/src/physics.rs::tests::sequence_simulation_matches_single_frame_uses_frame1_initial_pose_and_tracks_moving_static",
    "crates/qa-3d-core/src/lib.rs",
    "desktop-iced/src/app/update_studio3d/sequence.rs::SequenceJob::render_with_cancel",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d.rs::Studio3DState::viewport_render_bundle",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d.rs::render_cache_tests::viewport_render_bundle_preserves_physics_preview_during_timeline_playback",
    "desktop-iced/src/app/update_studio3d/p1_handlers.rs::QuickAgentApp::handle_p1_studio3d",
    "desktop-iced/crates/qa-iced-office/src/office/studio3d/timeline.rs::view_timeline_bar"
  ];
  static rules = [
    "刚体物理的唯一实现是 qa-3d-core physics.rs 的 simulate_rigid_bodies_frames(rest_scene, frames, fps)：桌面预览、AI 预览与序列渲染共用这套固定子步核心，simulate_rigid_bodies 只是向它请求单帧再取出快照的包装。",
    "物理初态统一取第 1 帧：存在时间轴节点轨道时用 evaluate_pose_at 评估的第 1 帧姿态初始化刚体变换与包围盒，否则用节点静止变换；动态刚体此后只由物理步进推进，绝不用目标帧关键帧重新初始化。",
    "带关键帧的 Static 刚体在步进中跟随连续时间轴姿态并作为运动学碰撞体传递速度；模拟绝不修改传入的 rest_scene，结果经 Scene3D::with_physics_snapshot 叠加到克隆场景上。",
    "模拟是确定性的：刚体按节点 id 排序后步进，子步数 clamp 1..32、fps clamp 1..120，同一输入在不同调用路径得到一致结果；序列渲染因此只在帧循环前对 base_exported 调用一次 simulate_rigid_bodies_frames 并按帧取 PhysicsSnapshot，不要逐帧把目标帧关键帧当起点重跑。",
    "物理预览与时间轴播放共存时 physics_preview 必须优先于关键帧求值：Studio3DState::viewport_render_bundle 在 timeline_playing 且存在关键帧时先 evaluate_scene_at 再套用 physics_preview 与拖拽 preview；p1_handlers 的 TimelineTick、TimelineFrame 与 ScrubFrame 在 physics_preview 激活且整数帧变化时重新模拟到当前帧。",
    "时间轴面板的刚体按钮以当前播放头帧 cur 发起 SimulatePhysicsPreview(cur)，不要抬高帧号凑步数，否则预览姿态与播放头不同帧。",
    "验证物理同步用 physics::tests::sequence_simulation_matches_single_frame_uses_frame1_initial_pose_and_tracks_moving_static 与 render_cache_tests::viewport_render_bundle_preserves_physics_preview_during_timeline_playback：前者断言序列多帧模拟与单帧 simulate_rigid_bodies 一致且动态体初态取第 1 帧，后者断言播放中视口 bundle 保留物理快照落点而不是被关键帧覆盖。"
  ];
  static summary = "qa-3d-core 刚体物理与各渲染路径的同步契约：固定子步模拟一律从第 1 帧初态起步，运动学静态体跟随关键帧，动态体不被目标帧关键帧重置；序列渲染在循环前一次预模拟，桌面 GPU 视口与时间轴播放期间保留 physics_preview 快照并按帧号刷新。";
  static methods = [];
}
export class Studio3DAnimationInterpolation {
  static tags = ["rust","animation","keyframe","quaternion","slerp","euler","yxz","studio3d","qa-3d-core"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "crates/qa-3d-core/src/animation.rs",
    "crates/qa-3d-core/src/animation.rs::interpolate_rotation",
    "crates/qa-3d-core/src/animation.rs::lerp_transform",
    "crates/qa-3d-core/src/animation.rs::tests::subframes_follow_the_vehicle_across_yxz_branch_changes",
    "crates/qa-3d-core/src/animation.rs::tests::rotation_interpolation_keeps_key_values_and_authored_turns", "crates/qa-3d-core/src/animation.rs::Timeline::move_keyframe", "crates/qa-3d-core/src/animation.rs::tests::move_keyframe_only_moves_selected_node_and_blocks_target_frame_conflicts"
  ];
  static rules =   [
    "动画关键帧旋转插值 interpolate_rotation 在 t=0/1 时直接返回端点关键帧的 rotation_deg；位移与缩放仍由 lerp_transform 做分量线性插值。",
    "当旋转只在一个轴变化、或任一轴的角度差绝对值超过 180°（主动多圈旋转）时，interpolate_rotation 继续用欧拉分量线性插值 lerp3，以保留关键帧原值与作者设定的长转；其余多轴变化才走四元数。",
    "多轴旋转走最短弧 slerp：两端欧拉角先转四元数做 slerp，再用半角和差还原 YXZ 欧拉角（yaw = atan2(y+z, w−x) + atan2(y−z, w+x)，roll = 前者减后者，pitch = 2·atan2(√((w+x)²+(y−z)²) − √((w−x)²+(y+z)²), 两者和)），避免 pitch 跨 ±90° 时 yaw 与 roll 同时跳 180° 造成姿态瞬间翻横。",
    "GLB 导入会把每个旋转通道展开到与上一关键帧相差半圈以内，因此关键帧对之间的多轴欧拉跳变属于同一姿态的等价表示，不应改成逐轴线性插值。",
    "回归测试 subframes_follow_the_vehicle_across_yxz_branch_changes 用跨极点的关键帧对断言每个子帧的四元数点积大于 0.99999（比较姿态而非欧拉数值）；rotation_interpolation_keeps_key_values_and_authored_turns 断言端点关键帧逐字返回且主动多圈旋转不被改短。",
    "排查动画播放时的姿态抽搐应比较相邻帧姿态四元数的夹角（或点积）而不是欧拉角数值是否连续，因为同一姿态在 YXZ 下有多个等价欧拉表示。", "Timeline::move_keyframe 只移动指定轨道上的单条关键帧：target=\"node\" 必须带 node_id，缺省时报「拖动对象关键帧前请先选中目标物体（汇总轨道为只读，不支持连带拖动）」；选中物体在 from_frame 没有关键帧时，若其他物体在该帧有关键帧则报错「已阻止连带拖动其他物体」，否则返回 Ok(false)，不存在遍历修改全部 node_tracks 的回退分支。", "move_keyframe 在 node、camera、lighting 三条轨道上都检查目标帧：to_frame 已存在关键帧时返回错误（消息含「已阻止覆盖」），源帧与目标帧的关键帧都保持原样；to_frame 超出 frame_start..=frame_end 报错，from_frame == to_frame 返回 Ok(false)，target 不是这三类时报「不支持的关键帧轨道」。", "回归测试 move_keyframe_only_moves_selected_node_and_blocks_target_frame_conflicts 覆盖无选中物体拒绝、选中物体源帧无关键帧拒绝且不改动其他物体、目标帧冲突拒绝并保留两端关键帧、合法移动只改选中物体，以及相机与灯光轨道的目标帧冲突拒绝。"
  ];
  static summary = "qa-3d-core 动画关键帧的变换插值：位移与缩放分量线性插值，旋转在单轴或多圈旋转时保持欧拉分量线性插值，多轴跨极点时改用四元数最短弧 slerp 并以半角和差还原 YXZ，端点关键帧原样保留；Timeline::move_keyframe 只移动指定轨道上的单条关键帧，目标帧冲突与未选中物体的汇总拖动都被显式拒绝。";
  static methods = [];
  static provenance = [{"task_id":"task_2c0bfe6923c8392734ca45a801521931","turn":3,"seq":458,"note":"archivist update","updated_at":"2026-12-26T04:09:10.109540900+00:00"}];
}

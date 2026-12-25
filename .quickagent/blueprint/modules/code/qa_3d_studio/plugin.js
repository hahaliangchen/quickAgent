export class Studio3DAiToolSurface {
  static tags = ["studio3d","ai-tool","builtin-plugin","tools-json","offline-render","sequence-render","shared-scene"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["src/server/builtin_plugins/studio3d/tools.json","src/server/builtin_plugins/studio3d/mod.rs","src/server/builtin_plugins/studio3d/SKILL.md","crates/qa-3d-core/src/pathtracer.rs","crates/qa-3d-core/src/animation.rs","crates/qa-3d-core/src/rig.rs","crates/qa-3d-core/src/physics.rs","crates/qa-3d-core/src/nodes.rs","crates/qa-3d-core/src/assets.rs","crates/qa-3d-renderer/src/offscreen.rs"];
  static rules = [
    "建模工厂的 AI 接口声明在项目内置 studio3d 插件包：工具清单在 src/server/builtin_plugins/studio3d/tools.json，覆盖场景读取（get_scene）、编辑（edit）、测量（measure）、拓扑与几何诊断（diagnose）、视口与多视图捕获（capture_viewport）、离线路径追踪渲染（render_offline）、资产库（asset_library）、动画序列渲染（render_sequence）、物理模拟（simulate_physics）以及工程保存与打开（save_project 与 open_project）；清单内容与宿主实际暴露的工具一致。",
    "AI 与桌面共用同一份 Scene3D 与同一条编辑事务与撤销栈，编辑操作经统一 Edit 命令集提交，不存在 AI 专用的场景副本。",
    "动画、骨骼、物理、节点图与资产的数据结构位于 qa-3d-core（animation.rs、rig.rs、physics.rs、nodes.rs、assets.rs），由 studio3d 插件的工具入口暴露给 AI，桌面端与 AI 操作同一份文档状态。",
    
    "验证方法：在 qa-3d-core 与 qa-3d-renderer 运行 cargo test，覆盖路径追踪、材质节点、时间轴、骨骼、刚体、布尔打孔、透明玻璃与 WGPU 离屏渲染；这些验证在 Linux 离屏 WGPU 与 MCP 自动化下完成，Windows、macOS 与真人桌面配合真实 LLM 的完整工作流尚未验收。", "AI 的离线路径追踪与动画序列渲染任务已把取消令牌贯通到实际调用链，可在执行中取消；离线路径追踪输出分辨率上限为 3840×2160，序列渲染单次最多 600 帧。"
  ];
  static summary = "建模工厂的 AI 工具面：studio3d 内置插件把场景读写、编辑、测量、诊断、视口捕获、离线路径追踪、资产库、动画序列渲染、物理模拟与工程保存打开暴露给 AI，与桌面共用同一份 Scene3D 与编辑事务；离线与序列渲染任务已接入取消令牌，离线输出上限 3840×2160，序列渲染单次最多 600 帧。";
  static provenance = [{"task_id":"task_8effc9d130df29bd81a982adabb61646","turn":2,"seq":1653,"note":"archivist update","updated_at":"2026-12-25T04:39:59.528422611+00:00"}];
}
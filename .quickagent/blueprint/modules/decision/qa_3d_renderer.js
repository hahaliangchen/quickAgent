export class RenderQualityUpgrade {
  static tags = ["3d", "studio3d", "rendering", "hdri", "hdr", "taa", "progressive-sampling", "pbr", "ssao", "shadow", "quality-assurance", "agent-tools", "proposal"];
  static kind = "design-decision";
  static domain = "decision";
  static anchors = [
    "crates/qa-3d-renderer/src/pipeline.rs",
    "crates/qa-3d-renderer/src/offscreen.rs",
    "desktop-iced/crates/qa-iced-office/src/office/studio3d/viewport.rs", "crates/qa-3d-core/src/mesh.rs", "crates/qa-3d-renderer/src/sampling.rs", "crates/qa-3d-core/src/scene.rs", "desktop-iced/src/app/update_studio3d.rs", "crates/qa-3d-core/src/lighting.rs", "crates/qa-3d-renderer/src/lighting.rs", "crates/qa-3d-renderer/src/mips.rs", "crates/qa-3d-renderer/src/temporal.rs", "crates/qa-3d-renderer/src/material.rs", "crates/qa-3d-core/src/io_glb.rs", "desktop-iced/crates/qa-iced-office/src/office/studio3d/inspector.rs",
  ];
  static rules = [
    
    
    
    "现有渲染单元测试只统计特定颜色像素数量，不能衡量画质是否提升；建议建立固定质量测试场景：抗锯齿斜线、细杆与远距棋盘格，粗糙度/金属度球体阵列，Cornell Box 室内光照，镜面与磨砂反射，不同高度的悬空与接触阴影，以及缓慢旋转相机检查闪烁与重影。",
    "消费者视角的验收标准是画面像专业实时渲染器：材质质感稳定、边缘无闪烁、光照与场景一致，而不是技术清单更全。",
    "建议为建模 Agent 增加渲染自检工具：渲染预览、法线/深度/阴影/AO 通道、参数对比、光照与曝光检查、材质与贴图检查、环境设置和最终出图，让 Agent 形成生成、渲染、自检、调整的循环。这些接口目前尚未实现。", "建模仿真渲染的改进方向是提升渲染质量而非叠加更多效果。优先级：边缘/几何/高光连续性与光照/阴影/接触关系同为第一优先；材质真实性、反射、间接光照第二；色彩、曝光、色调映射第三；照片级路径追踪在最后。线性 HDR 缓冲随两个优先专项同步建设，但它是底层计算基础，不是先做艺术调色。", "抗锯齿要分层解决：几何层（真实半径倒角、合理曲面细分、连续法线）、光栅层（MSAA 与正确覆盖率）、材质层（Mipmap、各向异性过滤、程序纹理带限）、光照层（法线方差过滤、高光抗锯齿）、最终成像层（高质量降采样、静止渐进采样、时间域 AA）。只在光栅层与最终成像层叠加技术，收益会越来越低。", "光照按空间尺度分层：毫米级（接触阴影、微尺度 AO）、厘米级（精细阴影、PCSS）、米级（面积光、自适应阴影贴图）、房间级（HDRI、GI、路径追踪）。真实感来自这些尺度之间的衔接，而不是把某个尺度做得更亮或更黑。", "渲染升级的视觉验收至少包含：桌沿斜线放大后过渡连续且不靠整体模糊、显示器边框在缓慢旋转中宽度稳定、木纹不出现闪点与摩尔纹、毫米级薄片能产生符合光照方向的可辨投影、接触处紧实且远离接触点后逐渐柔化、关闭全部光照贡献后不出现无来源的补光；并录制同一相机运动轨迹对比边缘稳定性、闪烁、拖影与帧时间。", "多帧累积只收敛整体画面，不能替代几何边缘的空间重建过滤；验收边缘质量仍要在同尺度下沿轮廓测量并结合成图观感，不能只凭收敛或采样次数判定。", "HDR/EXR 环境贴图、球谐漫反射辐照度与 GGX 预过滤环境高光已经落地，并支持环境旋转；BRDF LUT、内置摄影棚/自然窗光/户外/纯黑环境预设与曝光控制仍属建议。", "光照升级的验收按成分拆分：环境旋转、矩形面积光开关、面积光投影开关与屏幕空间反弹光强度各自用逐像素差异确认独立贡献，而不是只看一张综合成图；相机缓慢旋转时测得的相邻帧差包含正常相机运动，不能直接等同于闪烁程度。", "抗锯齿分层已落地几何层（真实半径倒角）、光栅层（4× MSAA + 1.5× SSAA）、材质层（完整 mip 链 + 8× 各向异性）、最终成像层（FXAA、静止渐进累积与基于上一帧重投影的运动时间抗锯齿）；原生分辨率 + FXAA 极速档、MSAA/TAA 均衡档与高光抗锯齿仍属待做建议。", "静止渐进渲染是写实光影模式停止操作后的路径：交互帧走运动重投影，静止后按 4→8→16 次累积，导出用 32 次；每次同时改变子像素位置、日光方向与面积光取样点，并在 GPU 线性缓冲中累积。单盏矩形面积光及其独立投影、屏幕空间反射与五类标准 PBR 贴图已落地；多面积光、更细的光源采样与多次反弹 GI 仍属建议。", "运动时间抗锯齿的验收以每个机位的多次静止采样图为参考，比较运动帧相对参考的误差与帧间误差，不能把相邻帧差直接当作闪烁程度；运动帧还应与同机位的全新单帧对照，确认重投影确实改变了结果。", "下一阶段优先级转向建模编辑工作流：先做三维变换控制器与快捷键、多选与吸附，再做场景树与父子关系、集合与工程保存，随后是倒角、细分曲面、实体化、布尔与加权法线等非破坏性修改器和网格编辑；多次反弹 GI、玻璃与高级材质、景深与独立路径追踪出图排在其后。", "产品定位是 AI 原生建模 + 手动编辑 + 高质量实时渲染，不以复制完整 Blender 为目标；现有 Rust + WGPU 实时渲染器保留并继续扩展，高质量离线路径追踪另立引擎，避免写实出图牺牲交互流畅度。"
  ];
  static summary = "建模工厂渲染升级以画质为先：真实半径倒角、静止渐进累积（成对子像素抖动、GPU 线性历史累积、可调日光角径半影采样）、运动重投影时间抗锯齿、HDR/EXR 环境贴图与球谐漫反射、GGX 环境预过滤、单盏矩形面积光及其独立投影、屏幕空间单次反弹光、屏幕空间反射、五类标准 PBR 贴图、完整 mip 链与 8× 各向异性过滤均已落地；渲染侧剩余项是多次反弹 GI、高光抗锯齿、多面积光、玻璃与高级材质，色彩与色调映射排后，最后才是独立路径追踪出图；下一阶段的开发优先级已转向建模编辑工作流（三维变换控制器与快捷键、场景树与父子关系、非破坏性修改器与网格编辑）；同时建立固定质量测试场景和 Agent 渲染自检闭环。";
  static provenance = [{"task_id":"task_a6a943e20a25805031f52347c17a0382","turn":2,"seq":2150,"note":"archivist update","updated_at":"2026-12-23T16:00:16.842214200+00:00"},{"task_id":"task_a6a943e20a25805031f52347c17a0382","turn":6,"seq":4302,"note":"archivist update","updated_at":"2026-12-23T16:35:24.776180400+00:00"},{"task_id":"task_a6a943e20a25805031f52347c17a0382","turn":7,"seq":5962,"note":"archivist update","updated_at":"2026-12-23T16:51:31.382082700+00:00"},{"task_id":"task_a6a943e20a25805031f52347c17a0382","turn":8,"seq":8265,"note":"archivist update","updated_at":"2026-12-23T17:29:08.832503100+00:00"},{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":2,"seq":2306,"note":"archivist update","updated_at":"2026-12-24T11:57:26.065050+00:00"}];
}

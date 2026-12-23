export class SnowAccumulation {
  static tags = ["iced", "snow", "cpu", "height-field", "tiny-skia", "damage-tracking"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/snow_effect.rs", "desktop-iced/src/views/snow_effect.rs::SnowfallProgram"];
  static rules = ["GPU 绘制雪面时复用原有高度场，不在 CPU 上生成整张雪面纹理。", "iced_tiny_skia 0.14.1 会逐个脏区遍历图层并检查相交。排查软件回退下的飘雪卡顿时，应区分雪花模拟与多处重绘的开销；尚无性能测量确认瓶颈。", "CPU 飘雪已做性能优化。优化前的 88 片雪花、约 30 次/秒是历史基线，不应直接当作优化后的参数。移动前后的位置都可能需要重绘，合并后的脏区数不能按雪花数的两倍推定。"];
  static summary = "CPU 负责雪花运动和沉积模拟，维护输入框积雪的动态高度场。";
  static provenance = [{"task_id":"task_dc449bc7a55a9851dae887254967534c","turn":10,"seq":4687,"note":"CPU 飘雪已优化，原有雪花数量与更新频率仅作历史基线。","updated_at":""}];
}

export class SnowSurfaceRenderer {
  static tags = ["iced", "snow", "wgpu", "wgsl", "software-fallback"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/snow_effect/surface.rs"];
  static rules = ["首版 GPU 路径每帧上传的参数和高度数据合计 544 字节。", "多尺度噪声塑造雪堆，雪层沿边框下垂并在圆角收拢；浅色和深色主题使用不同材质参数。", "GPU 不可用时自动回退到原有软件绘制；离屏对照覆盖浅色、深色 GPU 雪面和软件回退。"];
  static summary = "输入框雪面复用 iced 的 wgpu 渲染通道，由 WGSL 根据积雪高度场绘制轮廓、材质和光照。";
  static provenance = [{"task_id":"task_dc449bc7a55a9851dae887254967534c","turn":4,"seq":1600,"note":"雪面使用 iced 的 wgpu 通道并保留软件回退。","updated_at":""}];
}

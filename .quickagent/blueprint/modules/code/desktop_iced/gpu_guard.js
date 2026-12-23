export class WindowsGpuGuard {
  static tags = ["iced", "windows", "software-fallback", "cross-platform", "renderer-selection", "gpu"];
  static kind = "compatibility-rule";
  static domain = "code";
  static anchors = [ "desktop-iced/src/views/extra_views/modal_settings.rs"];
  static rules = ["默认「自动选择」由程序选择可用的图形后端。", "「GPU 优先」每次启动都重试 GPU，不受以往降级记录限制；重试不代表 GPU 一定可用。", "「CPU 兼容」主动使用软件渲染，适用于存在驱动兼容问题的设备。", "排查飘雪卡顿或雪面差异时，核对正常桌面运行时显示的实际图形接口和显卡名称，不能只凭偏好或外观判断后端。"];
  static summary = "「设置 → 通用设置 → 渲染与性能」管理跨平台渲染偏好。此前 Windows 降级记录可能使后续启动长期停留在软件渲染；现在可用 GPU 优先重新尝试。";
  static provenance = [{"task_id":"task_0382d7e5db16d9c7fc9480ba6f211cf9","turn":1,"seq":743,"note":"移除已失效的 gpu_guard.rs 锚点，保留渲染设置入口。","updated_at":""}];
}

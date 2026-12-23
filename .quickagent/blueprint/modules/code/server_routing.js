export class BlueprintFallbackStatus {
  static tags = ["axum", "blueprint", "routing", "http-status"];
  static kind = "routing-behavior";
  static anchors = [ "src/server/builtin_plugins/blueprint/routes.rs"];
  static rules = ["看到此日报登录场景的 Blueprint 403 时，先确认本地路由注册状态；不要把兜底返回的状态码当作公司日报服务的凭据校验结果。", "建议将 Blueprint 校验限定在自身路由，让缺失接口正常返回 404，并保留 Blueprint 自身的访问限制；本轮未实施。"];
  static summary = "日报登录路由未注册时，请求落入受 Blueprint 校验包裹的默认兜底；该校验让本应返回的 404 变为本地 403，请求未进入日报登录处理器，也未到达公司日报服务。";
  static provenance = [{"task_id":"task_e6e1e381d670f900dd8fa280e620de7c","turn":1,"seq":978,"note":"移除 1 个失效锚点，保留有效文件定位。","updated_at":""}];
}

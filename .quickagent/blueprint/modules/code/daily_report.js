export class DailyReportAvailability {
  static tags = ["daily-report", "desktop", "feature-gate"];
  static kind = "code-component";
  static anchors = ["desktop-iced/src/views/extra_views/office_and_plugins.rs"];
  static rules = ["排查默认桌面版日报登录失败时，先确认所连接的后端是否提供日报 API；缺少路由时，修改密码或改用 Token 不能解决本地报错。", "需要使用日报时，连接启用了 internal-daily-report 的内部版后端。", "建议将桌面日报入口显示与所连接后端的实际能力绑定；本轮未实施。", "将公司网页登录、QuickAgent 插件登录和日报数据操作分别验证。判断网页登录是否成功，核对登录请求、登录后页面和错误弹窗；首页「常见问题 TOP5」中的「数据库连接失败 · 12 次」是统计项，不是实时登录报错，也不能据此判断当前数据库不可用。本次公司网页登录请求返回 HTTP 200，正常进入 /index，未出现数据库错误弹窗；QuickAgent 插件登录、日报列表和提交均未验证。"];
  static summary = "默认 QuickAgent 桌面版固定显示工作日报入口，但后端仅在编译时启用 internal-daily-report 才注册日报 API；入口可见不代表登录接口可用。";
  static provenance = [{"task_id":"task_e6e1e381d670f900dd8fa280e620de7c","turn":1,"seq":978,"note":"移除 3 个失效锚点，保留有效文件定位。","updated_at":""}];
}

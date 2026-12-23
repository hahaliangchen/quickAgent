export class SessionMigrationProposal {
  static tags = [ "session-migration", "workspace", "project-switch", "iced"];
  static kind = "design-decision";
  static anchors = ["src/context/session_browser.rs", "desktop-iced/src/app/update_shell.rs", "src/context/project_notes.rs", "desktop-iced/src/app/session_switch.rs", "src/context/session_browser/workspace_switch.rs"];
  static rules = ["发起切换时重新检查代码会话、注册情况和忙碌状态。", "切换后保留草稿并更新分组，拒绝过期刷新。切换失败或成功回执晚到时，不得覆盖用户当前的选择。", "切换项目与访问工作区外文件是不同操作；审批提案不要求先迁移会话。"];
  static summary = "桌面端支持为当前代码会话切换项目。切换时保留草稿并重新分组，会话归属与工作区外文件审批分开处理。";
  static provenance = [{"task_id":"task_e6e1e381d670f900dd8fa280e620de7c","turn":3,"seq":3838,"note":"项目切换测试覆盖状态复核、草稿保留、重新分组和过期回执。","updated_at":""}];
}

export class OutsideWorkspaceApprovalProposal {
  static tags = ["proposal", "outside-workspace", "tool-approval"];
  static kind = "policy-proposal";
  static anchors = ["src/runtime/single_agent/host_tools.rs", "src/tools/tool_approvals.rs", "desktop-iced/src/views/chat/approval.rs", "src/runtime/single_agent/host_tools/edit_targets.rs", "src/runtime/single_agent/host_tools/edit_tests.rs"];
  static rules = ["提案要求「执行前询问」模式在操作前弹窗确认，「完全权限」模式直接批准。现有证据未逐项确认两种模式的实际行为。"];
  static summary = "工作区外文件操作的审批提案：由权限模式决定是否弹窗，不以当前项目作为会话的固定访问边界。";
  static provenance = [{"task_id":"task_d2c7a280e3f5a9b696d4fb6d3e75ea29","turn":1,"seq":902,"note":"移除图谱标记失效的两个审批状态文件锚点。","updated_at":""}];
}

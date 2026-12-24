export class SessionSidebarScope {
  static tags = ["agent", "sidebar", "session-switch", "session-scope"];
  static kind = "design-requirement";
  static anchors = ["frontend/src/components/Sidebar.tsx", "frontend/src/sidebarModel.ts", "frontend/src/useAgentWorkspace.ts"];
  static rules = ["从会话 A 切到会话 B 后，侧边栏应显示 B 的内容，不得继续展示 A 的内容。"];
  static summary = "用户要求侧边栏内容归属当前会话，切换会话时同步切换。尚未验证实现。";
  static provenance = [{"task_id":"task_43f95107910145f81346dee035eb32c6","turn":2,"seq":511,"note":"用户指出切换会话后侧边栏未随之切换。","updated_at":""}];
}

export class AgentPaperLayout {
  static tags = ["agent", "sidebar", "flat-layout", "paper", "illustrations", "iced", "preview", "inspector", "changes-card", "file-diff", "composer", "missing-file", "image-preview", "unsupported-preview", "open-in-file-manager", "reveal-in-folder", "cross-platform", "preview-fallback", "directory-link", "http-404"];
  static kind = "design-requirement";
  static anchors = ["frontend/src/components/Sidebar.tsx", "frontend/src/components/AgentPage.tsx", "desktop-iced/src/app/update_preview.rs", "desktop-iced/src/views/right_panel/inspector.rs", "desktop-iced/src/views/chat/changes_card.rs", "desktop-iced/src/views/right_panel/file_diff.rs", "desktop-iced/src/views/chat/composer.rs", "desktop-iced/src/app/local_files.rs", "desktop-iced/src/app/update_preview.rs::QuickAgentApp::update_preview", "desktop-iced/src/views/chat/composer.rs::view_target_composer"];
  static rules = ["侧边栏内容直接平铺，避免多层容器相互嵌套。", "取消 Agent 界面右上角和左下角的插画。", "参考 Codex 的简洁感，区域分隔只需去掉分割线。", "桌面端在聊天区的「已编辑 N 个文件」卡片中列出全部变更文件，列表超出可见高度时可用滚轮浏览。", "右侧只预览当前文件的差异，不重复展示变更文件列表。", "桌面端聊天输入框内部不显示分割线。", "排查本地图片无法定位时，先确认实际文件仍存在；已编辑文件列表可能保留已删除文件的历史记录。", "据本轮完成摘要，文件删除或恢复时软件会自动更新文件列表；现有证据未确认预览自动刷新或删除标记与提示已实现。", "预览降级统一为一条规则：任何无法预览的文件都提供打开系统文件管理器的入口，而不是只提示不支持预览或让用户重新下载。", "跨平台文件定位：Windows 用 Explorer，macOS 用 Finder，Linux 用 FileManager1 接口定位到该文件所在位置。", "安全规则：文件管理器入口只定位文件，不直接执行安装包或二进制。", "聊天记录中指向目录的链接属于可用路径，不应提示文件已删除；点击目录直接打开系统文件管理器，不进入文档预览标签页。", "桌面端聊天输入框不显示事件数或事件树导航入口；事件树导航归属执行流与蓝图视图。"];
  static summary = "用户要求 Agent 侧栏平铺，去掉角落插画和分割线。桌面端预览与右侧检查器已按 Codex 的简洁风格调整，未逐项验证上述要求。 变更预览的布局要求是聊天区展示完整文件列表，右侧只显示当前文件的差异。 无法预览的文件改为提供打开系统文件浏览器的入口。";
  static provenance = [{"task_id":"task_9fa7a292cca0248695110733ac4c5792","turn":24,"seq":16401,"note":"archivist update","updated_at":"2026-12-24T02:26:43.686080209+00:00"}];
}

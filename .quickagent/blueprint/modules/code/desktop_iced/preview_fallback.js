export class PreviewLinkDispatch {
  static tags = ["iced", "preview", "directory", "file-manager", "http-404", "local-files", "workspace-link", "headless-test"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "desktop-iced/src/app/update_preview.rs::QuickAgentApp::update_preview",
    "desktop-iced/crates/qa-iced-kernel/src/client_chat.rs::KernelClient::workspace_doc_response",
    "desktop-iced/src/app/local_files.rs::Watch::scan",
    "desktop-iced/src/headless/tests.rs::preview_fallback_directory_links_skip_the_document_tab"
  ];
  static rules = [
    "点击指向目录的链接时，在扩展名分派之前就转给系统文件管理器；即使目录名像 PDF 或图片，也不要交给只支持普通文件的 workspace-file 预览接口。",
    "目录被当成文件请求会得到 HTTP 404 与 workspace file not found，这不代表文件丢失或打包失败；workspace_doc_response 现把 404 转成「文件不存在或当前会话无法访问」的中文提示。",
    "本地文件可用性检查把目录视为存在，避免聊天记录中的目录链接被误判为已删除文件；工作区不可访问或权限错误不算删除。",
    "可用性检查使用 transcript_workspace 的工作区根，并对链接路径做反斜杠到斜杠的归一化。",
    "预览降级时目录链接跳过文档标签页，由 headless 测试 preview_fallback_directory_links_skip_the_document_tab 覆盖。"
  ];
  static summary = "桌面端文件链接点击与可用性判定：目录直接交给系统文件管理器，404 转为中文提示，目录不再被当作缺失文件。";
}

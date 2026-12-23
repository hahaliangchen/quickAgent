export class MarkdownImageParsing {
  static tags = ["iced", "markdown", "image", "html-img", "link-pills"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/crates/qa-iced-ui/src/markdown_view/parser.rs::MarkdownImage", "desktop-iced/crates/qa-iced-ui/src/markdown_view/parser.rs::image_at", "desktop-iced/crates/qa-iced-ui/src/markdown_view/parser.rs::html_image_at", "desktop-iced/crates/qa-iced-ui/src/markdown_view/parser.rs::extract_markdown_links", "desktop-iced/crates/qa-iced-ui/src/markdown_view/tests.rs::html_image_dimensions_are_optional_and_capped", "desktop-iced/crates/qa-iced-ui/src/markdown_view/tests.rs::html_images_skip_code_escapes_and_incomplete_or_ambiguous_tags", "desktop-iced/crates/qa-iced-ui/src/markdown_view/tests.rs::bottom_link_pills_hide_images_and_sources_but_keep_other_downloads_and_web_urls"];
  static rules = ["同一回复中 Markdown 图片正常而 <img> 原样显示时，先检查图片语法识别，不要直接判定为本地图片加载失败。", "扩展图片语法时保留对空格和成对括号路径的支持，并跳过代码和转义内容。", "HTML 图片尺寸可选且有上限；跳过代码、转义内容和不完整或有歧义的标签。", "回复末尾不列出图片及其来源链接，保留其他下载项和普通网页链接。"];
  static summary = "桌面端在 qa-iced-ui 中分别用 image_at 和 html_image_at 识别 Markdown 与 HTML 图片。回复末尾的链接由 extract_markdown_links 单独提取，隐藏图片下载按钮不会移除这些链接。";
  static provenance = [{"task_id":"task_ba9849ac0e1d33fd6abac9ba99d5e659","turn":12,"seq":4424,"note":"图片解析支持 HTML；末尾链接过滤图片和图片来源，保留其他下载项及网页链接。","updated_at":""}];
}

export class MarkdownImagePathGuard {
  static tags = ["iced", "markdown", "image", "workspace-path"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/crates/qa-iced-ui/src/markdown_view/tests.rs::markdown_image_paths_resolve_relative_to_the_document_but_never_escape_the_workspace", "desktop-iced/crates/qa-iced-ui/src/markdown_view/tests.rs::html_images_use_the_same_local_and_task_scoped_sources"];
  static rules = ["新增图片语法时，本地图片引用仍须遵守文档相对路径和工作区边界限制。"];
  static summary = "桌面端 Markdown 本地图片路径相对文档解析，解析结果不得越出工作区。";
  static provenance = [{"task_id":"task_ba9849ac0e1d33fd6abac9ba99d5e659","turn":12,"seq":4424,"note":"图片路径边界测试迁至 qa-iced-ui，HTML 图片共用来源。","updated_at":""}];
}

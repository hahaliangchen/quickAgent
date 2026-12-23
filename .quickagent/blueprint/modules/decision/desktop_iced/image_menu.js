export class ImageContextMenu {
  static tags = ["desktop-iced", "image", "context-menu", "download", "clipboard"];
  static kind = "design-requirement";
  static anchors = ["desktop-iced/crates/qa-iced-ui/src/ui/image_menu.rs", "desktop-iced/crates/qa-iced-ui/src/markdown_view/tests.rs::bottom_link_pills_hide_images_and_sources_but_keep_other_downloads_and_web_urls"];
  static rules = ["隐藏常驻下载入口，但保留右键下载。", "「复制」复制图片内容，「复制地址」复制图片地址，两者分开显示。", "图片下载保留在右键菜单中，回复末尾不再重复显示图片或其来源链接。"];
  static summary = "桌面端图片不常驻显示下载按钮。右键点击图片时，浮窗只提供「下载」「复制」「复制地址」三项。";
  static provenance = [{"task_id":"task_ba9849ac0e1d33fd6abac9ba99d5e659","turn":12,"seq":4424,"note":"图片右键菜单与回复末尾链接是两个独立入口。","updated_at":""}];
}

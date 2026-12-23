export class IcedContainerClipping {
  static tags = ["iced","container","clipping","border-radius"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/extra_views/modal_settings.rs::view_settings_modal_card"];
  static rules = ["圆角父容器内有贴边的独立子层背景时，不要依赖 .clip(true) 使子层沿父容器圆弧裁剪；让子层的外侧角匹配父容器，内部接缝保持直角。"];
  static summary = "iced_widget 0.14.2 的 src/container.rs 中，Container 的 .clip(true) 按矩形边界裁剪，不会按容器背景的圆角轮廓裁剪子内容。";
  static provenance = [{"task_id":"task_c463b4c3df917093fbb37acb807f6dfc","turn":10,"seq":3957,"note":"确认 iced_widget 0.14.2 的容器裁剪是矩形裁剪。","updated_at":""}];
}

export class SettingsModalCornerRendering {
  static tags = ["iced","settings-modal","sidebar","border-radius"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/extra_views/modal_settings.rs::view_settings_modal_card","desktop-iced/src/views/extra_views/modal_settings.rs::SETTINGS_MODAL_RADIUS"];
  static rules = ["侧栏左上、左下角与弹窗底板共用 22px 圆角；右侧两角保持直角，与内容区贴合。","复查圆角渲染时，检查浅色和深色主题的离屏截图，确认左上、左下角均无方块或底色越出圆弧。"];
  static summary = "设置弹窗的独立半透明侧栏原先使用直角，背景越过底板左上、左下圆弧并与遮罩混色，并非系统窗口透明。修复后，侧栏左侧与底板共用 22px 圆角，右侧与内容区的交界保持笔直。";
  static provenance = [{"task_id":"task_c463b4c3df917093fbb37acb807f6dfc","turn":11,"seq":4189,"note":"设置弹窗侧栏与底板共用 22px 外侧圆角；浅色、深色离屏截图均未见溢色。","updated_at":""}];
}

export class FlowGraphTurnStrip {
  static tags = ["iced","flow-graph","horizontal-scroll","toolbar-layout"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/right_panel/flow_graph.rs::view_flow_canvas"];
  static rules = ["仅在轮次内容横向溢出时显示滚动条；未溢出时不预留滚动条空间。","默认露出最近几轮，允许向左滚回并选中较早的轮次。","右侧统计和最终回复入口不随轮次横向滚动，也不被轮次内容挤成竖排。"];
  static summary = "流程图工具栏把剩余宽度分给轮次栏；右侧统计和「查看最终回复」独立于轮次滚动区。";
  static provenance = [{"task_id":"task_c463b4c3df917093fbb37acb807f6dfc","turn":12,"seq":4700,"note":"轮次栏仅在横向溢出时显示滚动条，右侧控件独立于滚动区。","updated_at":""}];
}

export class FlowGraphTurnStripHeadlessRegression {
  static tags = ["iced","flow-graph","headless","regression"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/right_panel/flow_graph.rs::view_flow_canvas"];
  static rules = ["在 24 轮的浅色窄窗、深色宽窗中，确认能向左滚回并选中第 1 轮，且右侧按钮位置不变。","在单轮场景中，确认不显示横向滚动条，也不预留滚动条空间。"];
  static summary = "用多轮溢出和单轮不溢出的离屏场景验证流程图轮次栏。";
  static provenance = [{"task_id":"task_43f95107910145f81346dee035eb32c6","turn":3,"seq":1735,"note":"旧离屏入口失效，回归规则改锚到被测的流程图轮次栏。","updated_at":""}];
}

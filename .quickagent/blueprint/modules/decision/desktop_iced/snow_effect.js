export class LightSnowMaterialProposal {
  static kind = "design-decision";
  static tags = ["iced", "snow", "light-theme", "implemented"];
  static domain = "decision";
  static anchors = ["desktop-iced/src/views/snow_effect/snow.wgsl", "desktop-iced/src/views/snow_effect.rs", "desktop-iced/src/views/chat/composer.rs"];
  static rules = ["浅色雪顶不画连续蓝边，受光处融入白底；微暖白反光过渡到冷白雪面，冰蓝集中在背光面和下垂部分。", "减淡阴影并扩大柔化范围；输入框霜边不透明度从 46% 降至 15%，保留四角冰霜结晶。", "GPU 雪面和软件回退同步调整浅色配色，深色主题保持不变。"];
  static summary = "浅色输入框积雪已采用「冬日晨光」，用雪层内部明暗表现厚度；深色「月光积雪」沿用原光照和材质参数。";
  static provenance = [{"task_id":"task_dc449bc7a55a9851dae887254967534c","turn":6,"seq":2221,"note":"浅色「冬日晨光」已采用，深色材质不变。","updated_at":""}];
}

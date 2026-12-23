export class WeatherForecastState {
  static tags = ["iced", "weather", "forecast", "cache", "privacy", "nmc", "forecast-fallback", "ip-location"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [ "desktop-iced/src/app/update_weather.rs::request_forecast", "desktop-iced/src/app/update_weather.rs::update_weather", "desktop-iced/src/views/weather.rs::report", "desktop-iced/src/app/update_weather.rs::weather_ip_first_use_fetches_and_displays_harbin_at_night", "desktop-iced/src/app/update_weather.rs::weather_lookup_never_overwrites_search_city_or_manual_background"];
  static rules = ["切换接口来源时，不向新来源发送旧来源的站点。", "请求失败时保留缓存；不序列化搜索记录。", "用户忘记站点后，忽略先前请求的迟到响应。", "中央气象台的实况天气现象为「-」时，气温、湿度和风速仍可能有效。客户端回退到预报现象并标注来源，例如「晴 · 预报」。", "Auto 只表示背景跟随天气。若当前城市和天气数据都为空，仅显示 IP 推荐城市不会显示气温或触发天气背景。", "首次使用「IP 定位并启用」时，定位成功后自动选中城市并请求天气，无需再点击城市名。", "IP 定位结果不得覆盖用户搜索选定的城市或手动设置的背景。"];
  static summary = "四时天气默认从国内中央气象台获取预报，也支持自定义天气接口。";
  static provenance = [{"task_id":"task_ca409f444ea3d6485f36125c757e889f","turn":1,"seq":1346,"note":"移除天气预报类的三个失效锚点，保留更新、测试及视图入口。","updated_at":""}];
}

export class WeatherAmbience {
  static tags = ["iced", "weather", "ambience", "snow", "readability", "rain", "composer", "water-beads", "wgpu", "wgsl", "sunbeams", "light-theme", "dark-theme", "edge-fade", "diurnal", "moonlight"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["desktop-iced/src/views/weather.rs", "desktop-iced/src/views/weather/ambience.rs", "desktop-iced/src/app/update_weather.rs::weather_forget_ignores_late_response_and_manual_snow_works_offline", "desktop-iced/src/views/weather/ambience.rs::rainfall", "desktop-iced/src/views/weather/ambience.rs::streak", "desktop-iced/src/views/chat/conversation.rs::view_conversation", "desktop-iced/src/views/chat/mod.rs", "desktop-iced/src/views/composer_shader.rs::Material", "desktop-iced/src/views/weather/glass.rs", "desktop-iced/src/views/weather/glass/beads.rs", "desktop-iced/src/views/weather/ambience/paper.rs", "desktop-iced/src/views/weather/ambience/sky.rs", "desktop-iced/src/weather.rs::effect", "desktop-iced/src/weather/solar.rs"];
  static rules = ["以现有飘雪效果为参照：能辨认天气，但不遮挡或干扰阅读 Agent 的内容。", "离线时仍可手动开启飘雪。", "雨丝可穿过整个聊天正文，不限于两侧。中央阅读区比两侧更透明，顶部和底部渐隐。", "聊天降雨叠层始终避开输入框，即使输入框扩展为多行也不得覆盖。欢迎页使用雨天背景。", "GPU 模式下雨丝随风略微倾斜，以不同长度、速度和透明度表现远近；CPU 兼容模式保留静态雨丝。", "雨天输入框使用 iced、wgpu 和 WGSL 绘制玻璃水珠，圆角处可见水珠滑落。输入框的湿润感来自自身材质，而非聊天背景雨丝。", "深色「雨夜窗边」用冷银蓝反光、弧形高光、内部聚光和微弱接触阴影表现水珠。", "浅色「雨后清晨」使用更透明的青灰色水珠，弱化轮廓，保持白底清爽。", "天气背景不刻意避开中央阅读区。浅色主题下应能辨认天气，深色主题下应能看出明暗层次，两者都要保持正文清晰。", "天空背景用 smoothstep 做非对称渐隐：左侧占宽度的 23%，右侧占 16%；顶部占高度的 16%，底部占 32%。四角叠加过渡，中央保留完整强度。", "边缘渐隐到完全透明，露出 Agent 的主题底色和植物装饰。避免向白色渐变或整体降低透明度，让天空在侧栏和输入框附近自然消散。", "晴天白昼用 GPU 光照着色器绘制从右上方斜射入聊天区的多层光束，表现阳光的来向。", "真实天气联动时，实况或回退预报决定天气现象，时段决定光照。「晴 · 预报」不等于白昼。", "晴天晨曦从左侧泛起杏黄晨光，白昼可见金色光束与浮尘，日落时转为紫罗兰色与橘红色晚霞。", "深浅主题都能呈现晴夜。夜间以冷蓝环境光、月牙、月晕、缓慢闪烁的星辰和月光下的浮尘表现晴空。", "夜间光照也影响输入框雨珠和积雪，不只改变天空背景。"];
  static summary = "聊天区按天气现象和昼夜时段共同呈现环境光，支持真实天气联动和手动切换。晴天从晨曦过渡到晴夜，雨珠和积雪也随昼夜改变光照，正文保持清晰。";
  static provenance = [{"task_id":"task_dc449bc7a55a9851dae887254967534c","turn":19,"seq":10633,"note":"补充昼夜光照，修正晴天始终显示日光的旧规则。","updated_at":""}];
}

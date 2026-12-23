export class PromptCacheDiagnosis {
  static tags = ["prompt-cache", "token-usage", "model-request", "responses", "developer-prefix"];
  static kind = "diagnostic";
  static anchors = ["src/model/model_transport.rs", "src/runtime/single_agent/model_call.rs", "desktop-iced/src/views/chat/composer_usage.rs", "src/model/model_stream.rs", "src/model/parts/model_stream_tests.inc.rs"];
  static rules = ["会话命中率用命中 Token 总数除以输入 Token 总数。hermitCrab 三轮合计 177,356 / 370,091 ≈ 47.92%，费用 $1.8759424，与界面 48% 和 $1.88 一致。", "按顺序计算上次输入减本次缓存命中。该样本 11 组中 10 组相差 13,979 Token，prompt_cache_key 和 instructions 均未变。遇到固定差值先核对系统提示词位置，不把该数值当通用阈值。", "Chat 转 Responses 时，模型名转为 ASCII 小写后仅以 gpt-6.2 开头才把系统提示词放到 input[0]（role: developer）。gpt-6.3-astra 仍用 instructions。升级模型时核对该分支及测试 gpt_6_2_moves_instructions_into_the_developer_input_prefix。", "用户报告的 gpt-6.3-astra 第二轮热缓存对照中，直连 OpenAI 和经 sub2api 结果一致：固定提示词放在 instructions 时命中 0/4,973，放在首条 developer 消息时命中 4,952/4,984（99.4%）；直连再加 40 个工具时命中 4,968/5,000。该对照支持优先排查字段位置，不能推断所有模型均不缓存 instructions。"];
  static summary = "排查 Responses 缓存低命中率时，先复核用量回执和相邻请求差值，再核对模型版本是否触发 developer 前缀转换，并对照不同路由的热缓存回执。";
  static provenance = [{"task_id":"task_9fa7a292cca0248695110733ac4c5792","turn":5,"seq":2366,"note":"移除已不存在的失效锚点 desktop-iced/src/kernel/extractors.rs，保留有效文件定位。","updated_at":""}];
}

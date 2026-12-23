export class ChatStreamGuard {
  static tags = ["rust", "model-stream", "repetition-guard", "stream-limits", "tool-call-arguments", "diagnostic"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "src/model/model_stream.rs",
    "src/model/model_stream.rs::Limits",
    "src/model/model_stream.rs::check_tool_arguments",
    "src/model/parts/model_stream_tests.inc.rs"
  ];
  static rules = [
    "模型流解析层带周期重复检测：在尾部窗口内枚举周期 1..=MAX_PERIOD(512)，满足最小长度与最小重复次数即判定为退化重复循环；命中时该次 push 返回空 delta。",
    "Limits::WORKER 为 max_total_bytes 64 MiB、max_line_bytes 16 MiB、max_tool_argument_bytes 512 KiB；工具调用参数超过 max_tool_argument_bytes 时 check_tool_arguments 报错「tool call arguments exceeded {limit} bytes」。",
    "排查任务失败时先区分模型流层与工具层：重复循环与参数超限都由 model_stream.rs 的流解析守卫触发，发生在工具调用执行之前，不能据此判定数据库、文件等工具或插件报错。",
    "Responses 事件中的 function_call（response.output_item.added 与 response.output_item.done）在 ChatStream 内合并成 chat 的 tool_calls，tool_progress 报告 name 与 argument_bytes，response.completed 结束该流。"
  ];
  static summary = "model_stream.rs 的流解析守卫：周期重复检测中止退化输出，Limits::WORKER 限制行与工具参数体积；这些失败发生在工具执行之前，排查时先与工具或插件报错区分。";
}

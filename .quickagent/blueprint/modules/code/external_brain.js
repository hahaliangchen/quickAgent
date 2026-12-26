export class ExternalBrainBridge {
  static tags = ["external-agent", "mcp", "bidirectional-inbox", "run-js-vm", "observer-goal", "antigravity", "zero-quota"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "src/runtime/single_agent/external_driver.rs::begin_turn",
    "src/runtime/single_agent/external_driver.rs::read_contracts",
    "src/runtime/single_agent/external_driver.rs::run_js",
    "src/runtime/single_agent/external_driver.rs::finish_turn",
    "src/server/agent_service/external.rs::handle_external_send_message",
    "src/server/agent_service/external.rs::create_external_session",
    "src/server/agent_service/external.rs::external_contracts",
    "src/server/agent_service/external.rs::external_run_js",
    "src/server/agent_service/external.rs::external_finish_turn",
    "src/server/agent_service/external.rs::external_poll_inbox",
    "src/server/agent_service/routes.rs::send_message",
    "src/server/builtin_plugins/blueprint/observer_daemon.rs::dispatch_observer_prompt",
    "src/server/builtin_plugins/blueprint/observer_daemon.rs::on_task_turn_finished",
    "src/context/interjections.rs::submit_parts",
    "src/server/ai_proxy/mod.rs",
    "scripts/quickagent_mcp.py",
  ];
  static rules = [
    "外部大脑托管会话在 agent_tasks 中以 provider_name='external' 标识，零消耗 QuickAgent 主模型配额，且不要求 QuickAgent 配置上游主模型即可创建和运行。",
    "外部会话的 /agent/external/sessions* 路由复用 single_agent 的 ContextEngine、JsStepRunner 与 Runtime::new_repl，支持按轮次隔离的持久化 Rust JS VM、预加载 BP.* 蓝图模块、全套宿主库（io/code_index/blueprint/studio3d/headless_ui/git/process 等）与标准 .d.ts 契约查询。",
    "routes::send_message 入口优先识别 provider_name='external' 并转交 external::handle_external_send_message：无论是桌面用户续聊还是 Blueprint Observer Goal 的 dispatch_internal_turn（request_id 前缀 kernel-obs-goal-），均统一初始化下一轮 VM、写入 SQLite agent_external_inbox 并通过每任务 Notify 唤醒长轮询。",
    "运行中插话（interjections::submit_parts）与观察者巡检完成（observer_daemon::on_task_turn_finished）均会调用 notify_external_task 唤醒外部代理；external_finish_turn 默认在存在未消费插话时返回 status='interjected'（除非显式传 force=true），防止漏接中途纠偏。",
    "observer_daemon::dispatch_observer_prompt 继承被观察会话模型时必须过滤 provider_name='external'，避免观察者误继承外部占位通道而无法调用自身模型（如 DeepSeek）。",
    "scripts/quickagent_mcp.py 暴露 5 个外部大脑双向 MCP 工具：qa_ext_open_session、qa_ext_contracts、qa_ext_run_js、qa_ext_finish_turn、qa_ext_wait_input。",
    "external_run_js 使用 ActiveRunCleanup RAII Drop 守卫并在 external_finish_turn 清理 cancellations，防止客户端超时断连后残留并发锁；tool_approvals::decide 必须在同一事务中删除 tool_approval_pending，wait_with 通过 PendingApprovalGuard 在提前 drop 时自动清理，且 awaiting 与 session_browser::decorate_batch 仅对 status='running' 且未写入 tool_approvals 的任务显示待确认。",
    "approval_review::review 必须经 resolve_review_model（外部占位模型如 Antigravity 回退 state.default_model）与 build_wire_body 适配全部 4 种协议（OpenAI Responses 用 responses_request 生成 input、Google Gemini 生成 contents、Anthropic Messages 与 Chat Completions），并用 send_for_model 发送请求。",
  ];
  static summary = "QuickAgent 外部大脑双向托管通道：支持 Antigravity 等外部 Agent 以 provider='external' 挂载为侧边栏会话，零主模型额度调用原生 Rust JS VM 与全部宿主库，并与蓝图归档器及蓝图观察者（含 Goal 自动推进与运行中插话）形成全双工闭环。";
}

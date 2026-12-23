export class BlueprintArchivistModel {
  static tags = ["blueprint", "archivist", "model-routing", "background-task", "async-archival", "turn-evidence", "evidence-card", "per-workspace-queue", "diagnosis", "turn-evidence-changes", "restart-recovery", "interrupted-state", "verification-field", "change-summary-field", "evidence-preservation", "tool-call-failure", "knowledge-pollution", "stale-rule-correction", "conflict-detection", "run-record-vs-rule", "semantic-consistency-check"];
  static kind = "ops-behavior";
  static anchors = [
    "src/server/agent_service/routes.rs#AUTO_ARCHIVIST_PREFERRED_MODEL",
    "src/server/agent_service/routes.rs#find_model_in_provider_routes",
    "src/server/agent_service/routes.rs#task_provider_name",
    "src/server/builtin_plugins/blueprint/archivist.rs",
    ".quickagent/blueprint/modules/decision/agent_ui.js", "src/server/builtin_plugins/blueprint/turn_evidence.rs#fit_card", "src/server/builtin_plugins/blueprint/turn_evidence.rs#CARD_LIMIT", "src/server/builtin_plugins/blueprint/turn_evidence.rs#record_paths", "src/server/builtin_plugins/blueprint/turn_evidence.rs#is_worth_archiving", "src/server/builtin_plugins/blueprint/archivist.rs#on_main_turn_finished", "src/server/builtin_plugins/blueprint/archivist.rs#should_run_archivist", "src/server/builtin_plugins/blueprint/turn_evidence/changes.rs", ".quickagent/blueprint/modules/ops/blueprint_archivist.js", ".quickagent/blueprint/relations.json", "src/server/builtin_plugins/blueprint/archivist/quality.rs", "src/server/builtin_plugins/blueprint/archivist/recovery.rs", "src/runtime/single_agent/host_tools.rs", "src/server/agent_service/db.rs"
  ];
  static rules = ["主对话与 Blueprint Archivist 分别选模型。查某次实际使用的模型，应核对对应归档子任务的请求记录，不能从主模型或默认配置推断。", "主轮结束后才按工作区串行处理，排队按任务和轮次去重。off 禁止归档，always 允许，其他模式要求已有蓝图。纯验证轮也可能归档。", "证据卡按序列化字节计：有修改时预算 64 KiB，无修改时 32 KiB。最终回答先保留首尾、上限 6000 字符；超额先裁背景等列表，最后才缩短回答。", "修改文件和变更符号分别最多收集 128 项。变更摘要依据成功写入及工作区变更；有前后快照时做 AST 比较，问号标记的符号只作线索。", "源码查证分两类：io.read_lines 只读本轮变更快照；已有蓝图锚点与本轮成功全文读取的源码交集，可以提供归档前冻结的受限摘录。摘录不是历史差异。", "归档更新已有类时，先读 namespace 的 code_hash，在同一次 patch_class_metadata 中用 remove_rules 和 add_rules 替换旧事实。同步检查摘要、关系标签与端点；不要用示例数据试写。", "长期规则只描述可复用约束与验证方法。单次执行信息留在历史证据。语义告警能提示运行数据和同句式限值冲突，不等于对所有知识的事实核查。", "重启后持有服务锁的实例核对未完成归档。已尝试写入的任务不可盲目重放；先核对原模块与关系。仅符合恢复条件且未尝试写入的最新轮可自动补跑一次。"
  ];
  static summary = "异步归档按工作区排队，使用轮次证据和受限源码查证维护长期知识，并在重启后核对中断任务。";
  static provenance = [{"task_id":"task_9fa7a292cca0248695110733ac4c5792","turn":10,"seq":null,"note":"核对工程实现，替换过期规则并移出单次运行数据","updated_at":"2026-12-23T07:39:03.822Z"}];
}

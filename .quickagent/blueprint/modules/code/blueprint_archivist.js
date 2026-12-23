export class ArchivistQualityGate {
  static tags = ["blueprint", "archivist", "validation", "knowledge-quality", "provenance", "upsert-relations", "source-verification"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::transient",
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::stable",
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::conflicting",
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::check_rules",
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::validate",
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::review",
    "src/server/builtin_plugins/blueprint/archivist/quality.rs::reference_lines",
    "src/server/builtin_plugins/blueprint/archivist.rs::prepare_write",
    "src/server/builtin_plugins/blueprint/archivist.rs::enforce_write_provenance",
    "src/runtime/single_agent/host_tools.rs::business_tool_inner"
  ];
  static rules = [
    "后台归档的写入校验只在 prepare_write 拦截 patch_class_metadata、upsert_relations、upsert_module；手工 patch 不按轮次摘要校验。",
    "规则与摘要不得包含 PID、具体时刻、轮次、临时目录或单次测试计数；也不要写「旧规则已失效」式免责声明，应改用 remove_rules 精确删除原规则后再 add_rules。",
    "remove_rules 必须逐字匹配现有规则，同一规则不能同时添加和删除；同一限制句式仅数值不同会被判为冲突，要求在同一次 patch 中替换并同步更新关系。",
    "归档 upsert_relations 只允许增量（禁止 replace_all），source_entity 与 target_entity 必须命中现有图谱实体 ID，label 和 invariant 同样走稳定内容校验。",
    "来源标注同时处理原生工具名和 mcp_ 前缀：归档子任务的 patch_class_metadata 由 enforce_write_provenance 强制写入 add_provenance（父 task_id、turn、seq），anchors 与 note 归一为 add_anchors/note；relations 支持把 edges 转为 relations。",
    "受限源码查证取「已有蓝图锚点 ∩ 本轮成功全文读取文件」的冻结摘录；蓝图锚点本身不授权读取文件，也不给归档子进程实时文件工具。",
    "review 只输出 execution_details 和 conflicting_limits 两类语义告警，属确定性规则提示，不等于事实核查。"
  ];
  static summary = "后台归档写入前的质量与来源校验：拒绝运行数据、同句式限值冲突和示例关系，并强制补全归档来源与受限源码摘录。";
}

export class ArchivistRecovery {
  static tags = ["blueprint", "archivist", "restart-recovery", "interrupted-state", "idempotency"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "src/server/builtin_plugins/blueprint/archivist/recovery.rs::reconcile",
    "src/server/builtin_plugins/blueprint/archivist/recovery.rs::retryable",
    "src/server/builtin_plugins/blueprint/archivist/recovery.rs::resume",
    "src/server/builtin_plugins/blueprint/archivist.rs::on_main_turn_finished",
    "src/server/agent_service/db.rs::recover_orphaned_tasks",
    "src/server/ai_proxy/mod.rs::AgentServices::start_maintenance",
    "desktop-iced/src/views/right_panel/flow_graph.rs::view_flow_canvas"
  ];
  static rules = [
    "重启后由持有服务锁的实例在 start_maintenance 调用 recovery::resume 核对中断归档；已尝试写入的任务只标记 interrupted 并追加 blueprint/archivist_status 事件，不自动重放。",
    "自动补跑只针对 archivist_status='interrupted'、worth_archiving=1、父任务已完成、touched_blueprint_json.retry=1 且同任务没有更高轮次记录的任务，单次最多 8 个；补跑前重新核对任务工作区与归档模式。",
    "未尝试写入与已部分写入的中断任务不可同等处理：先 reconcile，再由 retryable 筛选可补跑项。",
    "归档状态经 blueprint/archivist_status 事件写入证据卡，桌面端轮次条需能区分 interrupted 中断态。"
  ];
  static summary = "重启恢复：核对中断的蓝图归档任务，保守地只补跑未尝试写入且符合条件的最新轮次。";
}

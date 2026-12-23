export class SessionEventTreeArchitectureProposal {
  static tags = ["event-tree", "session-tree", "cost-accounting", "incremental-metrics", "context-compaction", "multi-agent", "architecture-proposal"];
  static kind = "architecture-proposal";
  static anchors = [];
  static rules = [
    "以会话为根节点，把聊天、执行事件、子 Agent 和工具调用组织成同一棵事件树；物理层仍用扁平的持久化事件流，树只是逻辑索引。",
    "统计分成原始事件 Event Log、节点树索引 Tree Index、可增量更新的统计摘要 Metrics 三层，统一访问接口供聊天、执行流、蓝图、AI 上下文和统计共用。",
    "父节点汇总费用时只累加自身未计入的消耗，已经汇总到父节点的子节点费用不得再次计费。",
    "并行子树不能直接相加耗时，需要同时区分墙钟经过时间和各节点累计工作时间。",
    "新增事件只更新自身与关联祖节点的统计，不每次遍历整棵树。",
    "删除或回退分支时保留历史实际消耗，区分当前分支费用与会话历史累计消费。",
    "树结构只表达归属；共享结果、跨节点引用等多 Agent 依赖另用关联边，不强行改成父子关系。",
    "实施分四阶段：统一事件树与节点生命周期并兼容历史数据，统一节点级统计，共享事件树的分层展示，统一上下文（子树摘要、按需检索、历史回溯、分支与重试）。",
    "现有可复用的基础是独立执行帧、模型用量事件、事件时间戳、已持久化事件流和节点历史查询；任意节点分支与重试仍需开发。",
    "建议按阶段迁移而非一次性重构；本轮只做可行性判断，没有代码改动，方案尚未实施。",
  ];
  static summary = "为 QuickAgent 提出的以会话为根的统一事件树架构：物理存储扁平化、逻辑组织树形化、统计计算增量化、界面展示按需化，把费用、Token、耗时、执行状态与上下文统一归到节点。属于尚未实施的设计提案。";
}

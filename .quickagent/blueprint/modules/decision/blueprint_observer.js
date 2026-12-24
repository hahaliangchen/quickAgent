export class ObserverDraftAndGoalProposal {
  static tags = ["blueprint-observer", "ghost-text", "tab-accept", "goal-mode", "auto-continue", "guardrails", "design-proposal"];
  static kind = "design-proposal";
  static anchors = ["src/server/builtin_plugins/blueprint/observer.rs", "src/server/builtin_plugins/blueprint/observer_daemon.rs", "desktop-iced/src/views/chat/composer.rs", "frontend/src/components/Composer.tsx", "frontend/src/experimental/blueprintObserver/BlueprintObserverHost.tsx", "desktop-iced/src/views/right_panel/observer.rs", "frontend/src/composerGhost.ts", "frontend/src/experimental/blueprintObserver/observerProtocol.ts", "src/server/builtin_plugins/blueprint/routes.rs", "src/server/agent_service/routes.rs", "desktop-iced/crates/qa-iced-kernel/src/types_and_parsers.rs", "desktop-iced/src/app/update_blueprint.rs"];
  static rules = [
    
    "建议用 Ghost Text 覆盖层加「Tab 采纳 · Esc 忽略」角标实现输入框建议，不借用原生 placeholder；仅在输入框为空且 @ / / 补全菜单未打开时，Tab 才把建议填入草稿，不自动发送。",
    "建议按严重程度分层：会话刚失败、中断或已完成但仍有未竟事项时用输入框幽灵建议；会话运行中偏离、卡死或越界时仍用醒目的提醒卡片，避免被忽略。",
    "建议 Goal 代理状态按会话存放在 blueprint_observer_links 中（goal_enabled、goal_text、max_auto_turns、auto_turns_used、goal_status），不复用全局单例的观察者配置。",
    "观察者与主会话的边界是只读决策由内核算子执行：不为观察者开放写、执行或发消息的工具权限，自动继续由内核调用既有内部派发入口。",
    "代理驱动的护栏包括：最大自动轮数上限、无进展或指令重复时自动退回需要用户、删除或生产发布等高风险操作强制停下来问人、用户在主会话手动发送或停止即暂停、仅对用户明确授权的 watched_task_id 生效。", "两项能力已实现：观察者通过 draft_next 建议把下一步指令作为输入框幽灵建议呈现（Tab 填入草稿、Esc 忽略，不自动发送），并在观察者聊天里用 observer-suggestion JSON 块的 goal_control 控制会话级 Goal 代理。", "Goal 代理期间观察者面板顶部显示状态条（目标、已用轮数、暂停/继续/清除入口），仅当 goal.status 不为 idle 时显示。"
    
  ];
  static summary = "蓝图观察者的两项能力：输入框幽灵建议（draft_next/need_user 走 Tab 采纳、Esc 忽略）与会话级 Goal 代理驱动；已按原设计落地到 Rust 内核、Web 前端和 Desktop Iced，含 5 项硬护栏。";
  static provenance = [{"task_id":"task_4499785fcef95494f329de76b5bbaa98","turn":2,"seq":813,"note":"archivist update","updated_at":"2026-12-24T04:45:33.144320922+00:00"}];
}
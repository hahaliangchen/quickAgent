export class ObserverGoalProxy {
  static tags = ["blueprint-observer", "goal-mode", "auto-continue", "guardrails", "draft-next", "ghost-text", "composer", "desktop-iced", "rust-kernel"];
  static kind = "code-component";
  static anchors = [
    "src/server/builtin_plugins/blueprint/observer_daemon.rs",
    "src/server/builtin_plugins/blueprint/routes.rs",
    "src/server/builtin_plugins/blueprint/observer.rs",
    "src/server/agent_service/routes.rs",
    "frontend/src/composerGhost.ts",
    "frontend/src/components/Composer.tsx",
    "frontend/src/experimental/blueprintObserver/observerProtocol.ts",
    "frontend/src/experimental/blueprintObserver/BlueprintObserverHost.tsx",
    "desktop-iced/src/views/chat/composer.rs",
    "desktop-iced/src/views/right_panel/observer.rs",
    "desktop-iced/crates/qa-iced-kernel/src/types_and_parsers.rs",
    "desktop-iced/crates/qa-iced-state/src/state/mod.rs",
    "desktop-iced/src/app/update_blueprint.rs",
  ];
  static rules = [
    
    "控制接口 POST /api/blueprint/observer/goal 接收 watched_task_id、op、goal、max_auto_turns；op 支持 start/enable/set、resume、pause/stop、clear/reset/disable，max_auto_turns 一律钳制到 1–30，未知 op 返回 400。",
    "start 会重置 auto_turns_used、stagnant_count、last_auto_prompt 与 last_auto_error_sig；resume 仅在已有非空目标文本时生效，且轮数已用尽时清零重计；pause 不改目标文本，clear 把整个 goal 复原为默认值。",
    "5 项硬护栏在 handle_observer_turn_finished_sync 中按序判定：轮数上限转 need_user、停滞或重复指令熔断、高风险关键词拦截、仅主会话非 running/cancelling 时自动派发、仅对启用目标代理的 watched_task_id 生效。",
    "is_high_risk_auto_prompt 用子串匹配关键词表（rm -rf、drop table、truncate table、git push --force/-f、git reset --hard、git clean -fd、mkfs、dd if=、sudo、发布生产/重启线上等）；命中即拒绝自动派发，改为 need_user 并把建议降级为 draft_next。",
    "停滞判定用 normalize_for_dedup（去掉空白与 ASCII 标点并转小写）比较本次与上次自动指令，stagnant_count 达到 2 或两条指令归一后相同即熔断；报错签名取自最近一条 turn/end 事件的 reason.message。",
    "need_user 建议带非空 interject 时，内核把它改写为 action=draft_next 并重写 suggestion id，让用户用 Tab 接管；go_done（goal_done）建议则置 status=done 并关闭代理。",
    "用户手动接管走 HTTP 的 continue_task / cancel_task 时调用 pause_goal_on_user_action 暂停该会话处于 active 的目标代理；内部自动派发路径不经过该函数，不会自暂停。",
    "输入框幽灵建议的桥接是 frontend/src/composerGhost.ts：按 taskId 保存 ComposerGhostSuggestion，用 CustomEvent composer:ghost-suggestion 通知订阅者；id/text/reason 未变时不重复派发事件，clearComposerGhost 可校验 expectedId。",
    "Composer 只在草稿为空、非运行/提交中且补全菜单未打开时响应幽灵建议：Tab 把建议文本写入草稿并清掉该建议（不自动发送），Escape 只清除并触发 onDismiss。",
    "Desktop Iced 端由 AppRuntime::active_observer_ghost 过滤可见建议：主会话未运行、should_interject 为真、interject 非空、action 为 draft_next 或 need_user 且未被 dismissed 时才返回；Tab/Esc 走 Message::ObserverAcceptGhost（写入 draft 并 dismiss）与 ObserverDismissGhost。",
    "前端 BlueprintObserverHost 把 draft_next/need_user 建议送入输入框幽灵建议桥，并用 isGhostDraftSuggestion 关闭对应的浮动弹窗；goal.status 不为 idle 时显示带暂停/继续/清除按钮的 Goal 状态条。",
    "parseObserverSuggestion 识别包含 should_interject、interject、action 或 goal_control 的 JSON 代码块并取最后一块；goal_control 只取 op 与非空 goal、max_auto_turns（钳制 1–30），整型字段非法时丢弃该项。",
    "观察者系统提示要求：draft_next 仅在主会话中断、报错停下或完成但仍有未竟事项时使用；auto_continue / goal_done / need_user 仅在收到「代理目标模式」且目标未达成时使用，观察者本身仍保持只读，由内核代为派发。", "会话级 Goal 状态按会话存在 blueprint_observer_links 的列中（goal_enabled、goal_text、goal_status、goal_reason、max_auto_turns、auto_turns_used、last_auto_prompt、last_auto_error_sig、stagnant_count），对应 ObserverLinkState.goal 的 ObserverGoalState；status 取 idle/active/paused/done/need_user，默认 idle、max_auto_turns=8。",
  ];
  static summary = "蓝图观察者会话级 Goal 代理与输入框幽灵建议的后端实现：goal 状态机、控制接口、5 项自动推进护栏、观察者提示与前后端交互协议。";
  static provenance = [{"task_id":"task_4499785fcef95494f329de76b5bbaa98","turn":2,"seq":813,"note":"archivist update","updated_at":"2026-12-24T04:46:03.778576649+00:00"}];
}

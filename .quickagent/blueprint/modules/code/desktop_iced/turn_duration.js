export class TurnDurationBadge {
  static tags = ["iced", "chat", "turn-duration", "event-index", "historical-turns", "footer-badge"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "desktop-iced/crates/qa-iced-state/src/state/event_index.rs::EventIndex::turn_duration_ms",
    "desktop-iced/crates/qa-iced-state/src/state/event_index.rs::EventIndex::note_turn_range",
    "desktop-iced/crates/qa-iced-state/src/state/event_index.rs::EventIndex::prepend",
    "desktop-iced/src/views/chat/mod.rs::compute_historical_turn_duration_badge",
    "desktop-iced/src/views/chat/transcript.rs::assistant_body_seqs_by_turn",
    "desktop-iced/src/views/chat/transcript.rs::view_chat_transcript",
    "desktop-iced/src/views/chat/message_blocks.rs::view_message_block",
    "desktop-iced/src/views/chat/tests.rs::historical_turn_duration_is_available_for_each_assistant_turn"
  ];
  static rules = [
    "每轮耗时按事件里的 turn 号独立记录：EventIndex.turn_ranges 在 turn/start 或 user/message 事件写入开始时间，在 turn/end 写入结束时间；EventIndex::turn_duration_ms(turn) 只在起止时间都已知、end > start 且 start > 0 时返回差值。",
    "向前翻页加载更早历史（EventIndex::prepend）也会对更早事件调用 note_turn_range 回填各轮时间范围，所以加载更早对话后历史轮次仍能算出耗时；没有 turn/end 的进行中轮次没有完成时长。",
    "历史轮次耗时归属：assistant_body_seqs_by_turn 取每轮最后一条非空且非提问的助手正文 seq，再经 compute_historical_turn_duration_badge 生成 Completed 徽章；message_blocks 的非流式 footer 中，最新最终回复用 finished_duration_badge，其余按 seq 查 historical_duration_badges。",
    "历史或收官徽章在时长不足 1 秒时不显示；运行中、已中断、已失败、已取消即使不足 1 秒也显示状态徽章，只是省略具体秒数。",
    "排查某轮没有耗时徽章时，先确认该轮同时存在 turn/start（或 user/message）与 turn/end 事件：缺少任一边界时 turn_duration_ms 返回 None，界面不会显示该轮徽章。"
  ];
  static summary = "桌面端每轮耗时按 turn 独立记录在 EventIndex.turn_ranges，历史轮次的助手最终回复 footer 显示各自的耗时徽章，不再只显示全局最新一轮。";
}

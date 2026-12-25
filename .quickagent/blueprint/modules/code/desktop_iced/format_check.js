export class RustEditionFormatCheck {
  static tags = ["rustfmt", "edition-2024", "let-chains", "format-check", "toolchain"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "desktop-iced/crates/qa-iced-state/src/state/event_index.rs::EventIndex::prepend",
    "desktop-iced/src/views/chat/transcript.rs::assistant_body_seqs_by_turn"
  ];
  static rules = [
    "仓库 Rust 代码使用 let chains（if 条件后直接接 let Some(...) = ...，见 EventIndex::prepend 与 assistant_body_seqs_by_turn），格式检查必须带 --edition 2024；用旧 edition 运行 rustfmt 会把 let chains 报成 let chains are only allowed in Rust 2024 的解析错误，这既不是格式差异也不是编译错误。",
    "全仓 rustfmt --check 返回非零只表示存在既有格式差异，不代表编译或功能失败；除非任务专门要求格式化，不要为了通过格式检查整文件重排无关代码。"
  ];
  static summary = "桌面端 Rust 代码依赖 Rust 2024 edition 的 let chains 语法；rustfmt --check 需要带 --edition 2024，旧 edition 的 let chains 报错与全仓既有格式差异都不是编译失败。";
}

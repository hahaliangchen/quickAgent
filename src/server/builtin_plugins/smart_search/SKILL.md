---
name: smart-search
description: Pure-Rust in-process HermitCrab Code Vector Base & Blueprint CodeKG retrieval (`smart_search__recall`, `smart_search__locate`), incremental ingestion (`smart_search__ingest`), polarity conflict screening (`smart_search__check_conflict`), and full workspace sync (`smart_search__train_from_blueprint`).
---

# 寄居蟹向量底座 × 蓝图代码知识图谱检索 (`smart_search`)

使用 `require("smart_search")` 或直接调用 `smart_search__*` 工具，通过内置纯 Rust 寄居蟹引擎（零 Python、零外置进程、零端口，SQLite WAL 持久化 + 极性劈开 64D 向量几何 + 双向 CodeKG 绑定），打通**底层全仓源码向量库（精确起止行号）**与**顶层蓝图架构知识图谱（规则、决策、多跳关系链）**。

## 架构层次

- **底层（寄居蟹向量底座）**：自动增量同步 `codex_state.db` 中的全仓 4 语言代码符号（`rust_symbols` / `ts_symbols` / `python_symbols` / `go_symbols` + `symbol_business_contexts`）以及 SQLite 工作记忆与历史对话碎片，使用寄居蟹在线演化 64D 向量直接编码，保留精确 `file_path:start_line-end_line`。
- **顶层（蓝图 CodeKG 图谱索引）**：将蓝图节点的 `anchors`（`path::Symbol` / `path`）双向绑定到底层代码符号向量：
  - **自顶向下**：蓝图命中项自动实时注水 `resolved_anchors`（精确 `start_line..end_line` 与签名）。
  - **自底向上**：直接命中的代码符号（`code_hits`）携带 `bound_blueprints` 向上关联所属蓝图模块与多跳依赖链；尚未入图的源码符号标记为 `blueprint_blind_spot: true` 并汇总到 `blueprint_blind_spots`。

## 核心工作流

1. **统一检索（优先于盲搜）**：
   - 调用 `smart_search__recall({ query, scope?, source_kind?, top_k? })` 或 `smart_search__locate({ query, top_k? })`。
   - 一次返回：`hits`（蓝图与记忆命中，附带实时行号 `resolved_anchors`）、`code_hits`（底层全仓代码符号向量命中，含精确 `start_line..end_line` 与 `bound_blueprints`）、`blueprint_blind_spots`（蓝图未覆盖的代码热点）、`opposite_polarity_hits`（严格隔离的反极性记录）、`multi_hop_chains`（多跳因果/依赖链）以及 `inferred_targets`。
2. **变更前规则/决策冲突安检**：
   - 调用 `smart_search__check_conflict({ title, content, anchors, trajectories })`，利用 64D 极性劈开几何检测与既有生效记忆的矛盾。
3. **增量写入与过期失效**：
   - 调用 `smart_search__ingest(...)` / `smart_search__learn(...)` / `smart_search__feedback(...)` 写入高价值决策、踩坑经验或检索确认；
   - 旧规则被推翻或代码重构时，调用 `smart_search__invalidate({ record_id | source_ref | anchor_path, superseded_by })` 精准标旧。
4. **全量/增量同步**：
   - 调用 `smart_search__train_from_blueprint({})` 或 `smart_search__index({})` 同步蓝图模块与关系、SQLite 工作/架构/对话记忆以及全仓代码符号向量绑定（查询时也会自动做 0.1ms 水印检测按需刷新）。
5. **查看状态**：
   - 调用 `smart_search__status({})` 查看活跃记忆、词表、在线步数、`code_vectors`（总符号数/已绑定蓝图数/未入图数）与老师队列状态。

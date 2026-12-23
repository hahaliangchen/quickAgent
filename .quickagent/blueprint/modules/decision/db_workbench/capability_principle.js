export class DatabaseCapabilityPrinciple {
  static kind = "design-principle";
  static anchors = ["bundled_plugins/db/SKILL.md","desktop-iced/src/views/db/studio.rs","office/crates/db-server/src/studio.rs"];
  static tags = ["db-workbench","design-principle","human-visual-first","ai-structured-operation","sql-last-resort","unified-operation-layer","audit","regression-test"];
  static rules = ["数据库能力遵循「软件能力优先，AI 代操作其次，SQL 作为最后手段」：先补齐人工可视化操作能力，再让 AI 以结构化工具操作同一能力，SQL 编辑器只是最后兜底入口。","每新增一个数据库功能，需同步提供人工可视化操作入口、AI 结构化操作接口、权限与风险控制、操作结果及审计记录、自动化回归测试五项。","人工与 AI 操作共用同一数据库操作层，不维护两套彼此独立的操作逻辑；在该层统一做权限校验、变更预览与审计，再适配 SQLite、MySQL、PostgreSQL 等数据库驱动。"];
  static summary = "数据库工作台的能力补齐原则：人工可视化能力优先，AI 通过同一操作层的结构化工具复用同一能力，SQL 只作最后手段；每个新功能需同时具备人工入口、AI 接口、权限风险控制、审计记录与回归测试。";
}
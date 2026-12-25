export class SessionMetaSchema {
  static tags = ["rust", "session-browser", "sqlite", "schema-migration", "agent-session-meta", "task-decoration"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["src/context/session_browser.rs", "src/context/session_browser.rs::decorate"];
  static rules = ["会话 UI 元数据存在 SQLite 表 agent_session_meta（task_id 主键，列为 title、pinned、archived、workspace）；建表用 CREATE TABLE IF NOT EXISTS，新增字段走 crate::context::database::add_column(conn, \"agent_session_meta\", 列名, 定义) 的加列迁移，kind（TEXT NOT NULL DEFAULT 'code'）、watched_task_id（TEXT）、previous_workspace（TEXT）就是这样加的（session_browser.rs:29-32），因此给会话加一个元数据字段不需要新建表。", "decorate(conn, root, task) 以 task_id 查询 agent_session_meta 的 title,pinned,archived,workspace,kind（无记录时用 Default 元组），再查 plugin_sessions 的 plugin_id 与 agent_service::permission_mode_for(conn, id)，把 pinned、archived、workspace 写回任务 JSON；新增的会话元数据列只要在 decorate 里读出并塞进返回 JSON，就能随任务数据一起返回。", "库初始化由 schema_with_default_project(conn, root, default_project) 完成，default_project 由启动参数决定：存在 --desktop-agent 参数时为 false，只有初始库需要写入默认项目（fresh && default_project）时才写。"];
  static summary = "session_browser 的会话元数据存储：agent_session_meta 表用 CREATE TABLE IF NOT EXISTS 建表、用 database::add_column 逐列迁移（kind / watched_task_id / previous_workspace 是先例），所以扩展会话元数据不必新建表；decorate 从该表读出 pinned/archived/workspace 等并写回任务 JSON。";
}
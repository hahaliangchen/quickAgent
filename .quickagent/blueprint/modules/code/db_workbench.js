export class SqlExecutionGuard {
  static kind = "code-component";
  static anchors = ["office/crates/db-server/src/sql_guard.rs","office/crates/db-server/src/service.rs","desktop-iced/src/app/update_db.rs"];
  static tags = ["db-workbench","sql-guard","single-statement","read-only-query","db-server","desktop-iced","error-diagnosis"];
  static rules = ["报错「HTTP 400: exactly one SQL statement is required」来自 db-server 的 SQL 守卫：一次只允许提交一条语句，同时提交多条建索引语句会在进入数据库执行前被拦截，与 PostgreSQL 本身或用户权限无关。","桌面 SQL 编辑器的「执行」按钮固定调用 db_query 只读查询接口；CREATE INDEX、CREATE TABLE、ALTER、INSERT、UPDATE、DELETE 即使拆成单条也会被只读校验拒绝，当前执行路径仅支持只读查询与 EXPLAIN。","db-server 已提供独立写入接口且 SQL 守卫放行 CREATE INDEX，桌面端未接入该路径；排查写操作失败时先区分单语句限制、只读接口限制和写入路径未接入三种原因。","选中部分 SQL 后点击执行仍提交整个编辑框内容，当前不提供按选区执行。","排查同类报错先核对 HTTP 400 文案与 SQL 守卫校验点，再确认用户数据库侧是否存在数据或权限问题；急着建索引可先用外部客户端，建唯一索引前需确认目标列无重复值。"];
  static summary = "数据库工作台 SQL 执行通路的现状：db-server 限制一次一条语句，桌面端执行按钮只走只读查询接口，写入接口虽支持 CREATE INDEX 但未接入编辑器。";
}
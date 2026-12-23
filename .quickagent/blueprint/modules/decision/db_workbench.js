export class SqlEditorExecutionProposal {
  static kind = "design-decision";
  static anchors = ["desktop-iced/src/app/update_db.rs","office/crates/db-server/src/service.rs","office/crates/db-server/src/sql_guard.rs"];
  static tags = ["db-workbench","sql-editor","design-decision","multi-statement","selection-execute","transaction","proposal"];
  static rules = ["交互提案：Ctrl+Enter 执行光标所在语句，选中后 Ctrl+Enter 只执行选区，Ctrl+Shift+Enter 执行全部；本轮未实施。","按 SQL 类型路由执行接口，只读查询走 db_query，写入走写入接口；保留只读连接与生产环境限制，危险操作二次确认。","多语句拆分必须使用 SQL 解析器，不能按分号直接切分，否则 PostgreSQL 函数体、字符串和注释会被误切。","多语句顺序执行时逐条显示结果与耗时，失败即停并标出未执行语句；数据库支持时提供事务模式整体回滚。"];
  static summary = "为数据库工作台 SQL 编辑器补齐执行机制的提案：选区/光标语句执行、按类型路由只读与写入接口、解析器驱动的多语句执行与事务回滚，均未实施。";
}
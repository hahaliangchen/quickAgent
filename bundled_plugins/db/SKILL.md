---
name: db
description: 在工作区内浏览数据库、运行只读 SQL，并与 Excel 交换数据。
---

# 数据库工作台

先用 db__list_connections 查看当前工作区关联的连接和检测到的 SQLite 文件，再用 db__inspect_schema 核对表、主键和列类型。二选一传 connection_id 或 sqlite_path（QuickAgent 自身的 `codex_state.db` 支持随时只读查询，完全权限模式下也可访问工作区外 SQLite 文件）。不要把凭据放进 SQL、聊天记录或工作区；连接档案由本地服务保管。

工作台未覆盖的分析使用 db__query，绑定参数（SQLite/MySQL 为 ?，PostgreSQL 为 $1、$2）。如需稳定分页，按唯一键排序并使用 next_offset。单行过大时保持 offset 不变，使用 next_fragment_offset 逐段拼接 fragment；得到完整字符串后再解析 JSON。查询计划默认不执行查询，生产环境不启用 ANALYZE。

任何写操作先展示目标环境和 SQL 供用户确认；生产环境只有明确同意才传 confirm_prod: true。只读连接不接受写入。导出走 db__export_xlsx，整表只传 schema、table 和 output_path（不写 SQL），使用工作区相对路径，再用 Excel 插件查看。导入先使用 db__import_xlsx 的 preview 核对列和类型，确认后才能建表导入或追加。

## UI 操作 vs SQL 过滤（核心原则：能用 UI 定位就用 UI，保留用户上下文）
- **能直接操作 UI 定位/浏览的，优先调用 `db__focus_view`（保留整表全部列与前后相邻行）**：
  - 打开/找某张表、高亮选中整列或整行、在表中定位并滚到某条记录 → 先在需要时用 `db__inspect_schema` 确认表名/列名，然后直接调用 `db__focus_view({ connection_id?, schema?, table?, column?, row?, offset?, range?, find_column?, find_value? })`。
  - 这会像人工一样在左侧树展开高亮该表、打开完整表视图并滚到目标位置高亮，用户可以顺便继续查看相邻的列与行；大表目标不在首页时，可传 `offset` 跳到目标所在分页再配合 `find_column`/`find_value` 滚动高亮，而无需用 `WHERE` 过滤掉其余数据。
  - **禁止**为了“高亮某列”或“定位某条记录”去跑 `SELECT 单列` 或 `LIMIT 1` SQL 把整表缩成单列/单行。
## 结构化操作优先

- 需要显示结构、过滤或排序时使用 db__studio_action。指定 connection_id 或 sqlite_path，再传 schema、table 和 intent。例：`{"action":"browse","filter":{"column":"city","op":"=","value":"杭州"},"sort":"id","descending":true}`。structure 打开结构视图，单纯定位仍走 focus_view。
- 先检查元数据，再提交结构化变更；不要自行拼 SQL。批量索引示例：`{"action":"create_index","indexes":[{"name":"uk_city_code","columns":["adcode"],"unique":true},{"name":"ix_phone","columns":["phone_code"]}]}`。drop_index 使用 name；add_column 使用 column，create_table 使用 columns（name/data_type/primary_key/not_null），rename_column 使用 from/to。
- copy_table 传 to 和 with_data（默认 false），只复制结果列，不保留主外键、索引和默认值，不能当作备份。rename_table 传 to。仅用户明确指定目标与意图时才可准备 clear_table 或 drop_table；必须提示级联风险并由用户手输表名，不得代确认。
- 新增字段可带 not_null、default_value（常量字符串，不是 SQL 表达式）。alter_column 指定 name 和 change：{kind:set_default,value}、{kind:drop_default} 支持 PostgreSQL/MySQL；{kind:type,data_type}、{kind:set_not_null}、{kind:drop_not_null} 仅 PostgreSQL。禁止自动重建 SQLite 表。
- edit_rows 使用 changes:{version:1,updates:[{keys,column,previous,value}],inserts:[{列名:值}],deletes:[{keys,previous}]}。传全部主键和真实旧值，禁止猜测；删除需整行快照。不支持或校验失败先报告原因，禁止降级成 SQL 绕过保护。
- 结构化写入只生成工作台审核草案，等待用户点击确认，不能声称已提交。不要把待审核操作再次用 execute 执行。仅在工作台无法表达且用户明确批准时才使用原始写入。

- 聚合、联查等无法通过界面完成的分析才用参数化查询：
  - `db__query` 默认静默在后台执行（`show_in_ui` 默认为 `false`），做分析/计数/抽样探针时**不会**抢占或覆盖用户当前打开的表标签。
  - 只有当用户明确要求**在左侧表格界面展示**某条过滤/排序/联查结果（如“只看张三今天的日报，帮我列在表里”、“过滤金额 > 1000 的订单给我看”）时，才在 `db__query` 中传 `show_in_ui: true`（同步到独立「AI 查询」标签，不破坏整表标签）；若还需在结果里高亮某列/某行，可在之后调一次不传 `table` 的 `db__focus_view({ column?, row? })`。

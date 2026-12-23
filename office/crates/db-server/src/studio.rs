//! DB Studio is a planner first. The plugin RPC can only prepare structured actions.
//! Desktop confirmation re-plans against the current connection before any write.
use crate::{
    config::{Kind, Profile},
    drivers::{self, Command, DbDriver, Driver},
    grid_patch::GridPatch,
    sql_guard,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Intent {
    Script {
        sql: String,
        cursor: Option<usize>,
    },
    RenameTable {
        to: String,
    },
    CopyTable {
        to: String,
        #[serde(default)]
        with_data: bool,
    },
    ClearTable,
    DropTable,
    AlterColumn {
        name: String,
        change: Attribute,
    },
    Structure,
    Browse {
        filter: Option<Filter>,
        sort: Option<String>,
        #[serde(default)]
        descending: bool,
    },
    CreateIndex {
        indexes: Vec<Index>,
    },
    DropIndex {
        name: String,
    },
    AddColumn {
        column: Column,
    },
    RenameColumn {
        from: String,
        to: String,
    },
    CreateTable {
        columns: Vec<Column>,
    },
    EditRows {
        changes: GridPatch,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    column: String,
    op: String,
    value: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    name: String,
    columns: Vec<String>,
    #[serde(default)]
    unique: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Column {
    name: String,
    data_type: String,
    #[serde(default)]
    primary_key: bool,
    #[serde(default)]
    not_null: bool,
    default_value: Option<String>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Attribute {
    Type { data_type: String },
    SetDefault { value: String },
    DropDefault,
    SetNotNull,
    DropNotNull,
}

// Defaults are literal values, never expressions. Reject escape-sensitive input
// so MySQL/PG string modes cannot change the boundaries of the constant.
fn default_sql(value: &str) -> Result<String> {
    ensure!(
        value.len() <= 512 && !value.contains('\\') && !value.chars().any(char::is_control),
        "默认值限 512 字节，不支持反斜杠和控制字符"
    );
    Ok(format!("'{}'", value.replace('\'', "''")))
}
fn alter_sql(kind: Kind, target: &str, name: &str, change: Attribute) -> Result<String> {
    ensure!(
        kind != Kind::Sqlite,
        "SQLite 修改已有列属性需要重建表，未执行"
    );
    let suffix = match change {
        Attribute::SetDefault { value } => format!("SET DEFAULT {}", default_sql(&value)?),
        Attribute::DropDefault => "DROP DEFAULT".to_owned(),
        _ if kind != Kind::Postgres => bail!("此操作仅支持 PostgreSQL，避免覆盖其他字段属性"),
        Attribute::Type { data_type } => format!("TYPE {}", field_type(&data_type)?),
        Attribute::SetNotNull => "SET NOT NULL".to_owned(),
        Attribute::DropNotNull => "DROP NOT NULL".to_owned(),
    };
    Ok(format!(
        "ALTER TABLE {target} ALTER COLUMN {} {suffix}",
        drivers::quote(kind, name)?
    ))
}
fn field_type(data_type: &str) -> Result<&'static str> {
    Ok(match data_type.to_ascii_lowercase().as_str() {
        "text" => "TEXT",
        "integer" => "INTEGER",
        "bigint" => "BIGINT",
        "boolean" => "BOOLEAN",
        "date" => "DATE",
        "timestamp" => "TIMESTAMP",
        "decimal" => "DECIMAL(18, 4)",
        "varchar" => "VARCHAR(255)",
        _ => bail!("不支持的字段类型"),
    })
}
fn column_sql(kind: Kind, c: &Column) -> Result<String> {
    let ty = field_type(&c.data_type)?;
    let default = match c.default_value.as_deref() {
        Some(value) => format!(" DEFAULT {}", default_sql(value)?),
        None => String::new(),
    };
    Ok(format!(
        "{} {ty}{default}{}{}",
        drivers::quote(kind, &c.name)?,
        if c.not_null { " NOT NULL" } else { "" },
        if c.primary_key { " PRIMARY KEY" } else { "" }
    ))
}
fn plan_indexes(
    kind: Kind,
    schema: &str,
    table: &str,
    detail: &Value,
    indexes: Vec<Index>,
) -> Result<Vec<String>> {
    ensure!((1..=32).contains(&indexes.len()), "一次可创建 1–32 个索引");
    let mut names = HashSet::new();
    let target = if kind == Kind::Sqlite {
        drivers::quote(kind, table)?
    } else {
        drivers::qualified(kind, schema, table)?
    };
    indexes
        .into_iter()
        .map(|index| {
            ensure!(
                names.insert(index.name.clone()) && !has(detail, "indexes", &index.name),
                "索引名称重复：{}",
                index.name
            );
            ensure!(
                (1..=16).contains(&index.columns.len()),
                "每个索引选择 1–16 列"
            );
            let mut seen = HashSet::new();
            let cols = index
                .columns
                .iter()
                .map(|name| {
                    ensure!(
                        seen.insert(name) && has(detail, "columns", name),
                        "列不存在或重复：{name}"
                    );
                    drivers::quote(kind, name)
                })
                .collect::<Result<Vec<_>>>()?;
            let unique = if index.unique { "UNIQUE " } else { "" };
            let name = drivers::quote(kind, &index.name)?;
            Ok(format!(
                "CREATE {unique}INDEX {name} ON {target} ({})",
                cols.join(", ")
            ))
        })
        .collect()
}
fn has(detail: &Value, key: &str, name: &str) -> bool {
    detail[key]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["name"] == name))
}
fn cmd(sql: String) -> Command {
    Command {
        sql,
        params: vec![],
        expect_one: false,
    }
}

pub(crate) async fn run(
    p: &Profile,
    d: &Driver,
    schema: &str,
    table: &str,
    input: &Value,
    rpc: bool,
) -> Result<Value> {
    let kind = p.driver;
    let intent: Intent =
        serde_json::from_value(input["intent"].clone()).context("无效的工作台操作")?;
    let reviewed = &input["reviewed"];
    let apply = !reviewed.is_null();
    ensure!(
        !rpc || (!apply
            && !matches!(intent, Intent::Script { .. })
            && input.get("confirm_prod").is_none()),
        "AI 只能准备结构化操作，不能提交或传入 SQL"
    );
    let source = json!({"id":p.id,"name":p.name,"driver":kind,"env":p.env,"database":p.database,"file":p.file_path,"host":p.host,"port":p.port,"user":p.username});
    let mut definition = None;
    let mut steps = vec![];
    let mut commands = vec![];
    if let Intent::Script { sql, cursor } = intent {
        for (write, sql) in sql_guard::script(kind, &sql, cursor)? {
            steps.push(json!({"write":write,"sql":sql}));
            if write {
                commands.push(cmd(sql));
            }
        }
    } else {
        ensure!(
            kind != Kind::Sqlite || schema == "main",
            "SQLite 仅支持 main"
        );
        let target = drivers::qualified(kind, schema, table)?;
        let detail = if matches!(intent, Intent::CreateTable { .. } | Intent::EditRows { .. }) {
            Value::Null
        } else {
            let detail = d.describe_table(schema, table, false).await?;
            ensure!(
                matches!(intent, Intent::Structure | Intent::Browse { .. })
                    || detail["kind"] == "table",
                "只能修改基表"
            );
            detail
        };
        if matches!(
            intent,
            Intent::RenameTable { .. }
                | Intent::ClearTable
                | Intent::DropTable
                | Intent::AlterColumn { .. }
                | Intent::CopyTable { .. }
        ) {
            // Include the source definition in the review so schema drift invalidates the draft.
            definition = Some(detail.clone());
        }
        let ddl = match intent {
            Intent::Structure | Intent::Browse { .. } => {
                ensure!(!apply, "浏览操作不可提交");
                if let Intent::Browse {
                    filter,
                    sort,
                    descending,
                } = intent
                {
                    ensure!(!descending || sort.is_some(), "降序需要指定排序列");
                    if let Some(sort) = sort {
                        ensure!(has(&detail, "columns", &sort), "排序列不存在");
                    }
                    if let Some(f) = filter {
                        ensure!(has(&detail, "columns", &f.column), "筛选列不存在");
                        ensure!(
                            matches!(
                                f.op.as_str(),
                                "=" | "!="
                                    | ">"
                                    | ">="
                                    | "<"
                                    | "<="
                                    | "LIKE"
                                    | "IS NULL"
                                    | "IS NOT NULL"
                            ),
                            "不支持的筛选条件"
                        );
                        ensure!(f.value.is_some() || f.op.starts_with("IS "), "缺少筛选值");
                    }
                }
                return Ok(json!({"status":"navigation_requested","schema":schema,"table":table}));
            }
            Intent::CreateIndex { indexes } => plan_indexes(kind, schema, table, &detail, indexes)?,
            Intent::RenameTable { to } => {
                ensure!(to != table, "新表名不能与原表名相同");
                vec![format!(
                    "ALTER TABLE {target} RENAME TO {}",
                    drivers::quote(kind, &to)?
                )]
            }
            Intent::CopyTable { to, with_data } => {
                ensure!(to != table, "目标表不能与原表相同");
                let dest = drivers::qualified(kind, schema, &to)?;
                let predicate = if with_data { "" } else { " WHERE 1=0" };
                vec![format!(
                    "CREATE TABLE {dest} AS SELECT * FROM {target}{predicate}"
                )]
            }
            Intent::ClearTable => vec![format!("DELETE FROM {target}")],
            Intent::DropTable => vec![format!("DROP TABLE {target}")],
            Intent::AlterColumn { name, change } => {
                let col = detail["columns"]
                    .as_array()
                    .and_then(|a| a.iter().find(|c| c["name"] == name))
                    .context("字段不存在")?;
                ensure!(
                    col["generated"] != true && col["primary_key"] != true,
                    "不支持修改生成列或主键属性"
                );
                vec![alter_sql(kind, &target, &name, change)?]
            }
            Intent::DropIndex { name } => {
                ensure!(has(&detail, "indexes", &name), "索引不存在");
                let index = drivers::quote(kind, &name)?;
                vec![match kind {
                    Kind::Mysql => format!("DROP INDEX {index} ON {target}"),
                    _ => format!("DROP INDEX {}", drivers::qualified(kind, schema, &name)?),
                }]
            }
            Intent::AddColumn { column } => {
                ensure!(
                    !column.primary_key && !has(&detail, "columns", &column.name),
                    "不允许追加主键或重复列"
                );
                vec![format!(
                    "ALTER TABLE {target} ADD COLUMN {}",
                    column_sql(kind, &column)?
                )]
            }
            Intent::RenameColumn { from, to } => {
                ensure!(
                    has(&detail, "columns", &from) && !has(&detail, "columns", &to),
                    "原列不存在或目标列已存在"
                );
                vec![format!(
                    "ALTER TABLE {target} RENAME COLUMN {} TO {}",
                    drivers::quote(kind, &from)?,
                    drivers::quote(kind, &to)?
                )]
            }
            Intent::CreateTable { columns } => {
                let mut seen = HashSet::new();
                ensure!(
                    (1..=128).contains(&columns.len())
                        && columns.iter().all(|c| seen.insert(&c.name))
                        && columns.iter().filter(|c| c.primary_key).count() <= 1,
                    "请指定 1–128 个不重复字段，最多一个主键"
                );
                let fields = columns
                    .iter()
                    .map(|c| column_sql(kind, c))
                    .collect::<Result<Vec<_>>>()?;
                vec![format!("CREATE TABLE {target} ({})", fields.join(", "))]
            }
            Intent::EditRows { changes } => {
                commands = changes.commands(d, kind, schema, table).await?.0;
                vec![]
            }
            Intent::Script { .. } => unreachable!(),
        };
        for sql in ddl {
            sql_guard::write(kind, &sql)?;
            commands.push(cmd(sql));
        }
        steps = commands
            .iter()
            .map(|c| json!({"write":true,"sql":c.sql,"params":c.params}))
            .collect();
    }
    ensure!(
        commands.is_empty() || !p.read_only,
        "只读连接禁止写入 (read_only)"
    );
    let mixed = !commands.is_empty() && commands.len() != steps.len();
    let mut plan = json!({"source":source,"schema":schema,"table":table,"steps":steps,"writes":commands.len(),"mixed":mixed,"status":if commands.is_empty(){"query"}else{"awaiting_confirmation"}});
    if let Some(before) = definition {
        plan["before"] = before;
        plan["action"] = input["intent"]["action"].clone();
        plan["destructive"] = json!(matches!(
            plan["action"].as_str(),
            Some("drop_table" | "clear_table")
        ));
    }
    ensure!(
        serde_json::to_vec(&plan)?.len() <= 512 * 1024,
        "预览过大，请拆分操作"
    );
    if !apply {
        return Ok(plan);
    }
    ensure!(reviewed == &plan, "连接或操作发生变化，请重新预览");
    ensure!(!commands.is_empty(), "只读语句请走查询接口");
    if plan["destructive"] == true {
        ensure!(
            input["confirm_table"].as_str() == Some(table),
            "请手动输入完整表名确认清空或删除"
        );
    }
    p.require_write(input["confirm_prod"] == true)?;
    if mixed {
        let at = input["step"]
            .as_u64()
            .context("混合批次必须按顺序确认执行")? as usize;
        ensure!(
            steps.get(at).is_some_and(|s| s["write"] == true),
            "无效的执行位置"
        );
        let index = steps[..at].iter().filter(|s| s["write"] == true).count();
        commands = vec![commands[index].clone()];
    }
    let report = d.execute_report(&commands).await?;
    Ok(json!({"results":report,"rows_affected":report.iter().map(|s|s.rows_affected).sum::<u64>()}))
}

#[cfg(test)]
mod table_design_tests {
    use super::*;

    #[test]
    fn literal_defaults_and_alterations_are_dialect_checked() {
        assert!(default_sql("untrusted\\'").is_err());
        assert!(field_type("text;drop table x").is_err());
        assert!(alter_sql(Kind::Sqlite, "t", "c", Attribute::DropDefault).is_err());
        assert!(alter_sql(Kind::Mysql, "t", "c", Attribute::SetNotNull).is_err());
        for kind in [Kind::Mysql, Kind::Postgres] {
            let target = drivers::qualified(kind, "demo", "t").unwrap();
            let sql = alter_sql(
                kind,
                &target,
                "c",
                Attribute::SetDefault {
                    value: "O'Brien".into(),
                },
            )
            .unwrap();
            assert!(sql.ends_with("SET DEFAULT 'O''Brien'"));
            sql_guard::write(kind, &sql).unwrap();
        }
        for change in [
            Attribute::SetNotNull,
            Attribute::DropNotNull,
            Attribute::Type {
                data_type: "bigint".into(),
            },
        ] {
            let sql = alter_sql(Kind::Postgres, "t", "c", change).unwrap();
            sql_guard::write(Kind::Postgres, &sql).unwrap();
        }
    }
}

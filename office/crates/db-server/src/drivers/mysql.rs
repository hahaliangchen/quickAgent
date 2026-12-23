use super::{
    pools::{
        ACQUIRE_TIMEOUT, IDLE_TIMEOUT, MAX_CONNECTIONS, ReadConnection, run_remote_read,
        until_cancelled,
    },
    *,
};
use crate::diagnostics::{self, Phase};
use anyhow::Context;
use futures_util::TryStreamExt;
use sqlx::{
    Column as _, Connection, Executor, MySql, Row, TypeInfo, ValueRef,
    mysql::{MySqlArguments, MySqlConnectOptions, MySqlPoolOptions, MySqlRow, MySqlSslMode},
};

pub struct Mysql {
    pool: sqlx::Pool<MySql>,
}

const SELECT_TIMEOUT_MS: u64 = 25_000;

// Apply once per pooled connection on connect so read queries do not pay extra
// round-trips on every page turn. Preserve stricter existing limits, and degrade
// gracefully on servers/proxies (e.g. MySQL 5.6, TiDB) that expose neither variable.
fn is_optional_timeout_var_error(error: &sqlx::Error) -> bool {
    matches!(
        error,
        sqlx::Error::Database(db)
            if db
                .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
                .is_some_and(|e| matches!(e.number(), 1193 | 1227 | 1238))
    )
}

async fn configure_select_timeout(
    conn: &mut sqlx::MySqlConnection,
) -> std::result::Result<(), sqlx::Error> {
    match sqlx::query_scalar::<_, u64>("SELECT CAST(@@SESSION.max_execution_time AS UNSIGNED)")
        .fetch_one(&mut *conn)
        .await
    {
        Ok(ms) if ms == 0 || ms > SELECT_TIMEOUT_MS => {
            match sqlx::query("SET SESSION max_execution_time = ?")
                .bind(SELECT_TIMEOUT_MS)
                .execute(&mut *conn)
                .await
            {
                Ok(_) => Ok(()),
                Err(e) if is_optional_timeout_var_error(&e) => Ok(()),
                Err(e) => Err(e),
            }
        }
        Ok(_) => Ok(()),
        Err(e) if is_optional_timeout_var_error(&e) => {
            match sqlx::query_scalar::<_, sqlx::types::Decimal>(
                "SELECT CAST(@@SESSION.max_statement_time AS DECIMAL(20,6))",
            )
            .fetch_one(&mut *conn)
            .await
            {
                Ok(seconds) => {
                    let limit = SELECT_TIMEOUT_MS / 1000;
                    if seconds.is_zero() || seconds > sqlx::types::Decimal::from(limit) {
                        match sqlx::query("SET SESSION max_statement_time = ?")
                            .bind(limit)
                            .execute(&mut *conn)
                            .await
                        {
                            Ok(_) => Ok(()),
                            Err(e) if is_optional_timeout_var_error(&e) => Ok(()),
                            Err(e) => Err(e),
                        }
                    } else {
                        Ok(())
                    }
                }
                Err(e) if is_optional_timeout_var_error(&e) => Ok(()),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

struct ReadIdentity {
    thread: u64,
    token: String,
}

impl ReadIdentity {
    async fn register(conn: &mut sqlx::MySqlConnection) -> Result<Self> {
        let token = format!("db-studio-{}", uuid::Uuid::new_v4());
        let (locked, thread): (Option<i64>, u64) = sqlx::query_as(
            "SELECT CAST(GET_LOCK(?, 0) AS SIGNED), CAST(CONNECTION_ID() AS UNSIGNED)",
        )
        .bind(&token)
        .fetch_one(conn)
        .await?;
        ensure!(locked == Some(1), "could not mark MySQL read session");
        Ok(Self { thread, token })
    }

    async fn release(self, conn: &mut sqlx::MySqlConnection) -> Result<bool> {
        let released: Option<i64> = sqlx::query_scalar("SELECT CAST(RELEASE_LOCK(?) AS SIGNED)")
            .bind(self.token)
            .fetch_one(conn)
            .await?;
        Ok(released == Some(1))
    }
}
impl Mysql {
    pub fn new(p: &Profile) -> Self {
        let ssl = match p.ssl_mode.as_deref() {
            Some("disabled") => MySqlSslMode::Disabled,
            Some("required") => MySqlSslMode::Required,
            Some("verify_ca") => MySqlSslMode::VerifyCa,
            Some("verify_full") => MySqlSslMode::VerifyIdentity,
            _ => MySqlSslMode::Preferred,
        };
        let options = MySqlConnectOptions::new()
            .host(p.host.as_deref().unwrap_or_default())
            .port(p.port.unwrap_or(3306))
            .username(p.username.as_deref().unwrap_or_default())
            .database(p.database.as_deref().unwrap_or_default())
            .ssl_mode(ssl);
        let options = if let Some(pass) = &p.password {
            options.password(pass)
        } else {
            options
        };

        Self {
            pool: MySqlPoolOptions::new()
                .max_connections(MAX_CONNECTIONS)
                .acquire_timeout(ACQUIRE_TIMEOUT)
                .idle_timeout(IDLE_TIMEOUT)
                .after_connect(|conn, _| Box::pin(async move { configure_select_timeout(conn).await }))
                .connect_lazy_with(options),
        }
    }

    async fn cancel_read(&self, identity: &ReadIdentity) -> Result<()> {
        let mut control = sqlx::MySqlConnection::connect_with(&self.pool.connect_options()).await?;
        // Keep the check and KILL on the same server session. A fresh/recycled thread
        // will not own the random lock. MySQL cannot make this check atomic with KILL;
        // keep the original connection checked out through the control attempt.
        let mut tx = control.begin().await?;
        let owner: Option<u64> = sqlx::query_scalar(
            "SELECT CAST(IS_USED_LOCK(?) AS UNSIGNED) WHERE CONNECTION_ID() <> ?",
        )
        .bind(&identity.token)
        .bind(identity.thread)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
        if owner == Some(identity.thread) {
            let kill = format!("KILL QUERY {}", identity.thread);
            (&mut *tx).execute(kill.as_str()).await?;
        }
        Ok(())
    }

    async fn acquire(&self) -> Result<sqlx::pool::PoolConnection<MySql>> {
        diagnostics::phase(Phase::Acquire);
        let conn = self.pool.acquire().await?;
        diagnostics::phase(Phase::Sql);
        Ok(conn)
    }
}
fn query<'a>(
    sql: &'a str,
    params: &[Value],
) -> Result<sqlx::query::Query<'a, MySql, MySqlArguments>> {
    let mut q = sqlx::query(sql);
    for v in params {
        q = match v {
            Value::Null => q.bind(Option::<String>::None),
            Value::Bool(v) => q.bind(*v),
            Value::Number(v) => {
                if let Some(n) = v.as_i64() {
                    q.bind(n)
                } else if let Some(n) = v.as_u64() {
                    q.bind(n)
                } else {
                    q.bind(v.as_f64().context("invalid number")?)
                }
            }
            Value::String(v) => q.bind(v.clone()),
            _ => {
                if let Some(data) = bind_blob(v)? {
                    q.bind(data)
                } else {
                    q.bind(sqlx::types::Json(v.clone()))
                }
            }
        };
    }
    Ok(q)
}
fn row_values(r: &MySqlRow) -> Result<Vec<Value>> {
    (0..r.len())
        .map(|i| {
            let raw = r.try_get_raw(i)?;
            if raw.is_null() {
                return Ok(Value::Null);
            }
            let t = r.columns()[i].type_info().name();

            Ok(match t {
                "BOOLEAN" => json!(r.try_get_unchecked::<bool, _>(i)?),
                "TINYINT UNSIGNED" | "SMALLINT UNSIGNED" | "INT UNSIGNED"
                | "MEDIUMINT UNSIGNED" | "BIGINT UNSIGNED" => safe_u64(r.try_get_unchecked(i)?),
                "TINYINT" | "SMALLINT" | "INT" | "MEDIUMINT" | "BIGINT" | "YEAR" => {
                    safe_i64(r.try_get_unchecked(i)?)
                }
                "FLOAT" => json!(r.try_get_unchecked::<f32, _>(i)?),
                "DOUBLE" => json!(r.try_get_unchecked::<f64, _>(i)?),
                "DECIMAL" => json!(r.try_get_unchecked::<String, _>(i)?),
                "DATE" => json!(r.try_get_unchecked::<chrono::NaiveDate, _>(i)?),
                "DATETIME" => json!(r.try_get_unchecked::<chrono::NaiveDateTime, _>(i)?),
                "TIMESTAMP" => json!(r.try_get_unchecked::<chrono::DateTime<chrono::Utc>, _>(i)?),
                "TIME" => json!(
                    r.try_get_unchecked::<sqlx::mysql::types::MySqlTime, _>(i)?
                        .to_string()
                ),
                "JSON" => r.try_get_unchecked::<sqlx::types::Json<Value>, _>(i)?.0,
                "BIT" | "BINARY" | "VARBINARY" | "TINYBLOB" | "BLOB" | "MEDIUMBLOB"
                | "LONGBLOB" | "GEOMETRY" => blob(r.try_get_unchecked(i)?),
                _ => json!(r.try_get_unchecked::<String, _>(i)?),
            })
        })
        .collect()
}
fn mysql_opt_text(r: &MySqlRow, i: usize) -> Result<Option<String>> {
    let raw = r.try_get_raw(i)?;
    if raw.is_null() {
        return Ok(None);
    }
    if let Ok(text) = r.try_get::<String, _>(i) {
        return Ok(Some(text));
    }
    let bytes: Vec<u8> = r.try_get(i)?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

fn mysql_text(r: &MySqlRow, i: usize) -> Result<String> {
    Ok(mysql_opt_text(r, i)?.unwrap_or_default())
}

impl DbDriver for Mysql {
    async fn test_conn(&self) -> Result<String> {
        let mut c = self.acquire().await?;
        let row = sqlx::query("SELECT VERSION()").fetch_one(&mut *c).await?;
        mysql_text(&row, 0)
    }
    async fn list_schemas(&self) -> Result<Vec<String>> {
        let mut c = self.acquire().await?;
        let rows = sqlx::query("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME NOT IN ('information_schema','performance_schema','mysql','sys') ORDER BY SCHEMA_NAME LIMIT 10001")
            .fetch_all(&mut *c)
            .await?;
        rows.iter().map(|r| mysql_text(r, 0)).collect()
    }
    async fn list_tables(&self, schema: &str) -> Result<Vec<Value>> {
        let mut c = self.acquire().await?;
        let rows = sqlx::query("SELECT TABLE_NAME,TABLE_TYPE,CAST(TABLE_ROWS AS UNSIGNED) FROM information_schema.TABLES WHERE TABLE_SCHEMA=? ORDER BY TABLE_NAME LIMIT 10001")
            .bind(schema)
            .fetch_all(&mut *c)
            .await?;
        rows.iter()
            .map(|r| {
                let name = mysql_text(r, 0)?;
                let kind = if mysql_text(r, 1)? == "BASE TABLE" {
                    "table"
                } else {
                    "view"
                };
                let estimated_rows = r.try_get::<Option<u64>, _>(2)?.map(safe_u64);
                Ok(json!({"name": name, "kind": kind, "estimated_rows": estimated_rows}))
            })
            .collect()
    }
    async fn describe_table(&self, schema: &str, table: &str, ddl: bool) -> Result<Value> {
        let mut c = self.acquire().await?;
        let table_kind_row = sqlx::query(
            "SELECT TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA=? AND TABLE_NAME=?",
        )
        .bind(schema)
        .bind(table)
        .fetch_optional(&mut *c)
        .await?
        .context("table not found")?;
        let table_kind = mysql_text(&table_kind_row, 0)?;
        let kind = if table_kind == "BASE TABLE" {
            "table"
        } else {
            "view"
        };
        let cols = sqlx::query("SELECT COLUMN_NAME,COLUMN_TYPE,IS_NULLABLE,COLUMN_DEFAULT,EXTRA FROM information_schema.COLUMNS WHERE TABLE_SCHEMA=? AND TABLE_NAME=? ORDER BY ORDINAL_POSITION")
            .bind(schema)
            .bind(table)
            .fetch_all(&mut *c)
            .await?;
        let key_rows = sqlx::query("SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA=? AND TABLE_NAME=? AND CONSTRAINT_NAME='PRIMARY' ORDER BY ORDINAL_POSITION")
            .bind(schema)
            .bind(table)
            .fetch_all(&mut *c)
            .await?;
        let keys: Vec<String> = key_rows
            .iter()
            .map(|r| mysql_text(r, 0))
            .collect::<Result<_>>()?;
        let columns: Vec<Value> = cols
            .iter()
            .map(|r| {
                let name = mysql_text(r, 0)?;
                let col_type = mysql_text(r, 1)?;
                let nullable = mysql_text(r, 2)? == "YES";
                let default = mysql_opt_text(r, 3)?;
                let extra = mysql_text(r, 4)?;
                Ok(json!({
                    "name": name,
                    "type": col_type,
                    "nullable": nullable,
                    "default": default,
                    "primary_key": keys.contains(&name),
                    "generated": extra.contains("GENERATED"),
                }))
            })
            .collect::<Result<_>>()?;
        let indexes = sqlx::query("SELECT INDEX_NAME,CAST(NON_UNIQUE AS SIGNED),COLUMN_NAME, CAST(SUB_PART IS NULL AS SIGNED), INDEX_TYPE FROM information_schema.STATISTICS WHERE TABLE_SCHEMA=? AND TABLE_NAME=? ORDER BY INDEX_NAME,SEQ_IN_INDEX")
            .bind(schema)
            .bind(table)
            .fetch_all(&mut *c)
            .await?;
        let mut grouped = std::collections::BTreeMap::<String, (bool, Vec<Option<String>>, Vec<Option<String>>)>::new();
        for r in indexes {
            let idx_name = mysql_text(&r, 0)?;
            let non_unique = r.try_get::<i64, _>(1)? == 0;
            let col_name = mysql_opt_text(&r, 2)?;
            let full_btree = r.try_get::<i64, _>(3)? != 0
                && mysql_text(&r, 4)?.eq_ignore_ascii_case("BTREE");
            let entry = grouped.entry(idx_name).or_insert_with(|| (non_unique, vec![], vec![]));
            entry.1.push(col_name.clone());
            entry.2.push(if full_btree { col_name } else { None });
        }
        let indexes = grouped
            .into_iter()
            .map(|(n, (u, c, full))| json!({"name":n,"unique":u,"columns":c,"full_btree_columns":full}))
            .collect::<Vec<_>>();
        let fks = sqlx::query("SELECT k.CONSTRAINT_NAME,k.COLUMN_NAME,k.REFERENCED_TABLE_SCHEMA,k.REFERENCED_TABLE_NAME,k.REFERENCED_COLUMN_NAME,r.UPDATE_RULE,r.DELETE_RULE FROM information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS r ON r.CONSTRAINT_SCHEMA=k.CONSTRAINT_SCHEMA AND r.TABLE_NAME=k.TABLE_NAME AND r.CONSTRAINT_NAME=k.CONSTRAINT_NAME WHERE k.TABLE_SCHEMA=? AND k.TABLE_NAME=? AND k.REFERENCED_TABLE_NAME IS NOT NULL ORDER BY k.CONSTRAINT_NAME,k.ORDINAL_POSITION")
            .bind(schema)
            .bind(table)
            .fetch_all(&mut *c)
            .await?;
        let foreign: Vec<Value> = fks
            .iter()
            .map(|r| {
                Ok(json!({
                    "name": mysql_text(r, 0)?,
                    "column": mysql_text(r, 1)?,
                    "references_schema": mysql_text(r, 2)?,
                    "references_table": mysql_text(r, 3)?,
                    "references_column": mysql_text(r, 4)?,
                    "on_update": mysql_text(r, 5)?,
                    "on_delete": mysql_text(r, 6)?,
                }))
            })
            .collect::<Result<_>>()?;
        let create = if ddl {
            let stmt = format!(
                "SHOW CREATE {} {}",
                if kind == "table" { "TABLE" } else { "VIEW" },
                qualified(Kind::Mysql, schema, table)?
            );
            let row = sqlx::query(&stmt).fetch_one(&mut *c).await?;
            Some(mysql_text(&row, 1)?)
        } else {
            None
        };
        Ok(
            json!({"schema":schema,"table":table,"kind":kind,"columns":columns,"primary_key":keys,"indexes":indexes,"foreign_keys":foreign,"ddl":create}),
        )
    }
    async fn query_readonly(
        &self,
        sql: &str,
        params: &[Value],
        window: Window,
        cancel: Option<&ReadCancel>,
    ) -> Result<Page> {
        let mut c = ReadConnection::new(until_cancelled(cancel, self.acquire()).await?);
        let (mut tx, identity) = until_cancelled(cancel, async {
            let conn = c.connection();
            let mut tx = conn.begin_with("START TRANSACTION READ ONLY").await?;
            let identity = if cancel.is_some() {
                Some(ReadIdentity::register(&mut tx).await?)
            } else {
                None
            };
            Ok((tx, identity))
        })
        .await?;

        let read = async {
            let mut page = Page::default();
            let mut stream = query(sql, params)?.fetch(&mut *tx);
            let mut skipped = 0;
            let mut bytes = 0;
            while let Some(row) = stream.try_next().await? {
                if cancel.is_some_and(ReadCancel::is_cancelled) {
                    return Err(QueryCancelled.into());
                }
                if page.columns.is_empty() {
                    page.columns = row
                        .columns()
                        .iter()
                        .map(|c| Column {
                            name: c.name().into(),
                            data_type: c.type_info().name().into(),
                        })
                        .collect();
                }
                if skipped < window.skip {
                    skipped += 1;
                    continue;
                }
                diagnostics::phase(Phase::Encode);
                let keep_reading = add_row(&mut page, row_values(&row)?, &mut bytes, window)?;
                diagnostics::phase(Phase::Sql);
                if !keep_reading {
                    break;
                }
            }
            drop(stream);
            if page.columns.is_empty() {
                page.columns = (&mut *tx)
                    .describe(sql)
                    .await?
                    .columns()
                    .iter()
                    .map(|c| Column {
                        name: c.name().into(),
                        data_type: c.type_info().name().into(),
                    })
                    .collect();
            }
            tx.rollback().await?;
            Ok(page)
        };
        let page = run_remote_read(cancel, read, async {
            if let Some(identity) = &identity {
                let _ = self.cancel_read(identity).await;
            }
        })
        .await?;

        let reusable = if let Some(identity) = identity {
            until_cancelled(cancel, async { identity.release(c.connection()).await }).await?
        } else {
            true
        };
        if reusable {
            c.release();
        }
        Ok(page)
    }
    async fn execute_write(&self, commands: &[Command]) -> Result<u64> {
        Ok(self.execute_report(commands).await?.iter().map(|s| s.rows_affected).sum())
    }
    async fn execute_report(&self, commands: &[Command]) -> Result<Vec<super::WriteStep>> {
        let mut c = self.acquire().await?;
        let mut tx = c.begin().await?;
        let mut report = Vec::with_capacity(commands.len());
        for (i, cmd) in commands.iter().enumerate() {
            let start = std::time::Instant::now();
            let affected = query(&cmd.sql, &cmd.params)?
                .execute(&mut *tx)
                .await.map_err(|e| anyhow::anyhow!("第 {} 条执行失败，后续已停止：{e}", i + 1))?
                .rows_affected();
            ensure!(
                !cmd.expect_one || affected == 1,
                "row changed since preview; no changes committed"
            );
            report.push(super::WriteStep {
                rows_affected: affected,
                elapsed_ms: start.elapsed().as_millis(),
            });
        }
        tx.commit().await?;
        Ok(report)
    }
    async fn explain(
        &self,
        sql: &str,
        params: &[Value],
        analyze: bool,
        window: Window,
    ) -> Result<Page> {
        let prefix = if analyze {
            "EXPLAIN ANALYZE"
        } else {
            "EXPLAIN FORMAT=JSON"
        };
        self.query_readonly(&format!("{prefix} {sql}"), params, window, None)
            .await
    }
}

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
    Column as _, Connection, Executor, Postgres, Row, TypeInfo, ValueRef,
    postgres::{PgArguments, PgConnectOptions, PgPoolOptions, PgRow, PgSslMode},
};
use std::time::Duration;

pub struct PgDriver {
    pool: sqlx::Pool<Postgres>,
}

struct ReadIdentity {
    pid: i32,
    token: i64,
}

impl ReadIdentity {
    async fn register(conn: &mut sqlx::PgConnection) -> Result<Self> {
        let token = uuid::Uuid::new_v4().as_u128() as i64;
        let (locked, pid): (bool, i32) = sqlx::query_as(
            "SELECT pg_catalog.pg_try_advisory_xact_lock($1), pg_catalog.pg_backend_pid()",
        )
        .bind(token)
        .fetch_one(conn)
        .await?;
        ensure!(locked, "could not mark PostgreSQL read session");
        Ok(Self { pid, token })
    }
}

// SQLx 0.8 keeps BackendKeyData private. Verify the per-transaction lock and signal in
// one server statement. The held read lease keeps the lock alive in the normal case;
// the server-side check also rejects a stale PID or a control session on another server.
const CANCEL_READ: &str = "SELECT CASE WHEN $1 <> pg_catalog.pg_backend_pid() AND EXISTS (
    SELECT 1 FROM pg_catalog.pg_locks
    WHERE locktype = 'advisory' AND pid = $1 AND granted AND objsubid = 1
      AND classid = (($2::bigint >> 32) & 4294967295)::oid
      AND objid = ($2::bigint & 4294967295)::oid
) THEN pg_catalog.pg_cancel_backend($1) ELSE false END";
impl PgDriver {
    pub fn new(p: &Profile) -> Self {
        let ssl = match p.ssl_mode.as_deref() {
            Some("disabled") => PgSslMode::Disable,
            Some("required") => PgSslMode::Require,
            Some("verify_ca") => PgSslMode::VerifyCa,
            Some("verify_full") => PgSslMode::VerifyFull,
            _ => PgSslMode::Prefer,
        };
        let options = PgConnectOptions::new()
            .host(p.host.as_deref().unwrap_or_default())
            .port(p.port.unwrap_or(5432))
            .username(p.username.as_deref().unwrap_or_default())
            .database(p.database.as_deref().unwrap_or_default())
            .ssl_mode(ssl);
        let options = if let Some(pass) = &p.password {
            options.password(pass)
        } else {
            options
        };
        let options = options.options([("statement_timeout", "25000"), ("lock_timeout", "5000")]);
        Self {
            pool: PgPoolOptions::new()
                .max_connections(MAX_CONNECTIONS)
                .acquire_timeout(ACQUIRE_TIMEOUT)
                .idle_timeout(IDLE_TIMEOUT)
                .after_release(|conn, _| {
                    Box::pin(async move {
                        // SQL can leave session-level state even after a read-only rollback.
                        let reset = async {
                            conn.clear_cached_statements().await?;
                            conn.execute("DISCARD ALL").await?;
                            Ok::<_, sqlx::Error>(())
                        };
                        Ok(matches!(
                            tokio::time::timeout(Duration::from_secs(2), reset).await,
                            Ok(Ok(()))
                        ))
                    })
                })
                .connect_lazy_with(options),
        }
    }

    async fn cancel_read(&self, identity: ReadIdentity) -> Result<()> {
        // Do not queue for the same pool: all its leases may be running reads.
        let mut control = sqlx::PgConnection::connect_with(&self.pool.connect_options()).await?;
        let _: bool = sqlx::query_scalar(CANCEL_READ)
            .bind(identity.pid)
            .bind(identity.token)
            .fetch_one(&mut control)
            .await?;
        Ok(())
    }

    async fn acquire(&self) -> Result<sqlx::pool::PoolConnection<Postgres>> {
        diagnostics::phase(Phase::Acquire);
        let conn = self.pool.acquire().await?;
        diagnostics::phase(Phase::Sql);
        Ok(conn)
    }
}
fn query<'a>(
    sql: &'a str,
    params: &[Value],
) -> Result<sqlx::query::Query<'a, Postgres, PgArguments>> {
    let mut q = sqlx::query(sql);
    for v in params {
        q = match v {
            Value::Null => q.bind(Option::<String>::None),
            Value::Bool(v) => q.bind(*v),
            Value::Number(v) => {
                if let Some(n) = v.as_i64() {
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
fn regular_value(r: &PgRow, i: usize, t: &str) -> Result<Value> {
    macro_rules! array {
        ($ty:ty) => { json!(r.try_get_unchecked::<Vec<Option<$ty>>, _>(i)?) };
    }
    Ok(match t {
        "BOOL" => json!(r.try_get_unchecked::<bool, _>(i)?),
        "INT2" => json!(r.try_get_unchecked::<i16, _>(i)?),
        "INT4" => json!(r.try_get_unchecked::<i32, _>(i)?),
        "INT8" => safe_i64(r.try_get_unchecked(i)?),
        "FLOAT4" => json!(r.try_get_unchecked::<f32, _>(i)?),
        "FLOAT8" => json!(r.try_get_unchecked::<f64, _>(i)?),
        "NUMERIC" => json!(r.try_get_unchecked::<rust_decimal::Decimal, _>(i)?.to_string()),
        "UUID" => json!(r.try_get_unchecked::<uuid::Uuid, _>(i)?),
        "DATE" => json!(r.try_get_unchecked::<chrono::NaiveDate, _>(i)?),
        "TIME" => json!(r.try_get_unchecked::<chrono::NaiveTime, _>(i)?),
        "TIMESTAMP" => json!(r.try_get_unchecked::<chrono::NaiveDateTime, _>(i)?),
        "TIMESTAMPTZ" => json!(r.try_get_unchecked::<chrono::DateTime<chrono::Utc>, _>(i)?),
        "JSON" | "JSONB" => r.try_get_unchecked::<sqlx::types::Json<Value>, _>(i)?.0,
        "BYTEA" => blob(r.try_get_unchecked(i)?),
        "BOOL[]" => array!(bool),
        "INT2[]" => array!(i16),
        "INT4[]" => array!(i32),
        "INT8[]" => json!(r.try_get_unchecked::<Vec<Option<i64>>, _>(i)?
            .into_iter().map(|v| v.map_or(Value::Null, safe_i64)).collect::<Vec<_>>()),
        "FLOAT4[]" => array!(f32),
        "FLOAT8[]" => array!(f64),
        "NUMERIC[]" => array!(rust_decimal::Decimal),
        "UUID[]" => array!(uuid::Uuid),
        "JSON[]" | "JSONB[]" => array!(Value),
        "TEXT[]" | "VARCHAR[]" | "BPCHAR[]" | "CHAR[]" | "NAME[]" => array!(String),
        "DATE[]" => array!(chrono::NaiveDate),
        "TIMESTAMP[]" => array!(chrono::NaiveDateTime),
        "TIMESTAMPTZ[]" => array!(chrono::DateTime<chrono::Utc>),
        _ => json!(r.try_get_unchecked::<String, _>(i).map_err(|_| anyhow!(
            "unsupported PostgreSQL result type {t}; cast it to text or JSON"
        ))?),
    })
}

fn row_values(r: &PgRow, grid_snapshot: bool) -> Result<Vec<Value>> {
    (0..r.len())
        .map(|i| {
            let raw = r.try_get_raw(i)?;
            if raw.is_null() {
                return Ok(Value::Null);
            }
            let ty = r.columns()[i].type_info();
            let t = ty.name();
            if !grid_snapshot {
                return regular_value(r, i, t);
            }
            let binary = raw.format() == sqlx::postgres::PgValueFormat::Binary;
            let bytes = raw.as_bytes().map_err(anyhow::Error::msg)?;
            let snapshot = |value| -> Result<Value> {
                ensure!(binary, "expected PostgreSQL binary result for {t}");
                let oid = ty.oid().context("missing PostgreSQL snapshot type OID")?;
                let size = u32::try_from(bytes.len())?;
                let mut record = Vec::with_capacity(12 + bytes.len());
                record.extend_from_slice(&1_u32.to_be_bytes());
                record.extend_from_slice(&oid.0.to_be_bytes());
                record.extend_from_slice(&size.to_be_bytes());
                record.extend_from_slice(bytes);
                Ok(json!({"$pg_binary_snapshot": blob(record), "value": value}))
            };
            if matches!(ty.kind(), sqlx::postgres::PgTypeKind::Array(_)) {
                // A JSON array alone loses PostgreSQL dimensions, lower bounds and
                // distinctions such as SQL NULL vs a JSON null array element.
                // Keep the decoded value, when available, for display only.
                macro_rules! array {
                    ($ty:ty) => {
                        r.try_get_unchecked::<Vec<Option<$ty>>, _>(i).ok().map(|v| json!(v))
                    };
                }
                let value = match t {
                    "BOOL[]" => array!(bool),
                    "INT2[]" => array!(i16),
                    "INT4[]" => array!(i32),
                    "INT8[]" => r.try_get_unchecked::<Vec<Option<i64>>, _>(i).ok().map(|v| {
                        json!(v.into_iter().map(|x| x.map_or(Value::Null, safe_i64)).collect::<Vec<_>>())
                    }),
                    "FLOAT4[]" => array!(f32),
                    "FLOAT8[]" => array!(f64),
                    "NUMERIC[]" => array!(rust_decimal::Decimal),
                    "UUID[]" => array!(uuid::Uuid),
                    "JSON[]" | "JSONB[]" => array!(Value),
                    "TEXT[]" | "VARCHAR[]" | "CHAR[]" | "NAME[]" => array!(String),
                    _ => None,
                };
                return snapshot(value);
            }
            Ok(match t {
                "BOOL" => json!(r.try_get_unchecked::<bool, _>(i)?),
                "INT2" => json!(r.try_get_unchecked::<i16, _>(i)?),
                "INT4" => json!(r.try_get_unchecked::<i32, _>(i)?),
                "INT8" => safe_i64(r.try_get_unchecked(i)?),
                "FLOAT4" => {
                    let n = r.try_get_unchecked::<f32, _>(i)?;
                    if n.is_nan() {
                        return snapshot(Some(json!("NaN")));
                    }
                    json!(pg_float_text(n.into(), || n.to_string()))
                }
                "FLOAT8" => {
                    let n = r.try_get_unchecked::<f64, _>(i)?;
                    if n.is_nan() {
                        return snapshot(Some(json!("NaN")));
                    }
                    json!(pg_float_text(n, || n.to_string()))
                }
                "NUMERIC" if binary => json!(pg_numeric_text(bytes)?),
                "UUID" => json!(r.try_get_unchecked::<uuid::Uuid, _>(i)?),
                "DATE" if binary => {
                    use chrono::Datelike;
                    let days = i32::from_be_bytes(bytes.try_into()?);
                    let date = chrono::NaiveDate::from_ymd_opt(2000, 1, 1)
                        .and_then(|d| d.checked_add_signed(chrono::Duration::days(days.into())));
                    match date.filter(|d| (1..=9999).contains(&d.year())) {
                        Some(date) => json!(date),
                        None => return snapshot(None),
                    }
                }
                "TIME" if binary && bytes == 86_400_000_000_i64.to_be_bytes() => json!("24:00:00"),
                "TIME" => json!(r.try_get_unchecked::<chrono::NaiveTime, _>(i)?),
                "TIMESTAMP" | "TIMESTAMPTZ" if binary => {
                    use chrono::Datelike;
                    let micros = i64::from_be_bytes(bytes.try_into()?);
                    let date = chrono::NaiveDate::from_ymd_opt(2000, 1, 1)
                        .and_then(|d| d.and_hms_opt(0, 0, 0))
                        .and_then(|d| d.checked_add_signed(chrono::Duration::microseconds(micros)));
                    match date.filter(|d| (1..=9999).contains(&d.year())) {
                        Some(date) if t == "TIMESTAMPTZ" => json!(date.and_utc()),
                        Some(date) => json!(date),
                        None => return snapshot(None),
                    }
                }
                "JSON" | "JSONB" => json!(pg_json_text(bytes, t == "JSONB" && binary)?),
                "BYTEA" => blob(r.try_get_unchecked(i)?),
                "TEXT" | "VARCHAR" | "CHAR" | "NAME" | "NUMERIC" | "DATE" | "TIMESTAMP" | "TIMESTAMPTZ" => {
                    json!(r.try_get_unchecked::<String, _>(i)?)
                }
                _ => {
                    let value = r.try_get_unchecked::<String, _>(i).map_err(|_| anyhow!(
                        "unsupported PostgreSQL result type {t}; cast it to text or JSON"
                    ))?;
                    return snapshot(Some(json!(value)));
                }
            })
        })
        .collect()
}

fn pg_json_text(bytes: &[u8], versioned: bool) -> Result<&str> {
    // Do not deserialize through serde_json::Value: SQL NULL, JSON null, JSON
    // scalars, duplicate keys and numeric precision all matter to the guard.
    let text = if versioned {
        bytes.strip_prefix(&[1]).context("unsupported PostgreSQL JSONB version")?
    } else {
        bytes
    };
    Ok(std::str::from_utf8(text)?)
}

fn pg_float_text(n: f64, finite: impl FnOnce() -> String) -> String {
    if n.is_infinite() {
        if n.is_sign_negative() { "-Infinity" } else { "Infinity" }.into()
    } else {
        // Do not round-trip through a JSON number (including signed zero).
        finite()
    }
}

fn pg_numeric_text(bytes: &[u8]) -> Result<String> {
    use std::fmt::Write as _;

    // NUMERIC's binary format stores base-10,000 groups and the original
    // scale. Converting through a fixed-width decimal can round the snapshot.
    ensure!(bytes.len() >= 8, "invalid PostgreSQL numeric header");
    let group = |i| u16::from_be_bytes([bytes[i], bytes[i + 1]]);
    let count = usize::from(group(0));
    let weight = i32::from(i16::from_be_bytes([bytes[2], bytes[3]]));
    let scale = usize::from(group(6));
    ensure!(bytes.len() == 8 + count * 2, "invalid PostgreSQL numeric length");
    let negative = match group(4) {
        0x0000 => false,
        0x4000 => true,
        0xC000 => return Ok("NaN".into()),
        0xD000 => return Ok("Infinity".into()),
        0xF000 => return Ok("-Infinity".into()),
        _ => anyhow::bail!("invalid PostgreSQL numeric sign"),
    };
    let at = |power: i32| {
        usize::try_from(weight - power).ok().filter(|&i| i < count)
            .map_or(0, |i| group(8 + i * 2))
    };
    let mut text = String::new();
    if negative {
        text.push('-');
    }
    let first = weight.max(0);
    write!(text, "{}", at(first))?;
    for power in (0..first).rev() {
        write!(text, "{:04}", at(power))?;
    }
    if scale != 0 {
        text.push('.');
        let fraction_start = text.len();
        for i in 1..=scale.div_ceil(4) {
            write!(text, "{:04}", at(-(i as i32)))?;
        }
        text.truncate(fraction_start + scale);
    }
    Ok(text)
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[tokio::test]
    async fn postgres_cancels_a_running_server_statement() -> Result<()> {
        let Ok(database) = std::env::var("DB_STUDIO_TEST_POSTGRES") else { return Ok(()); };
        let options = PgConnectOptions::new()
            .database(&database)
            .host(&std::env::var("PGHOST").unwrap_or_else(|_| "127.0.0.1".into()))
            .port(std::env::var("PGPORT").unwrap_or_else(|_| "5432".into()).parse()?)
            .username(&std::env::var("PGUSER").unwrap_or_else(|_| "postgres".into()));
        let options = match std::env::var("PGPASSWORD") {
            Ok(password) => options.password(&password),
            Err(_) => options,
        };
        let mut observer = sqlx::PgConnection::connect_with(&options).await?;
        let mut original = sqlx::PgConnection::connect_with(&options).await?;
        let mut tx = original.begin_with("BEGIN READ ONLY").await?;
        let identity = ReadIdentity::register(&mut tx).await?;
        let request = async {
            sqlx::query("SELECT pg_catalog.pg_sleep(20)").execute(&mut *tx).await
        };
        let control = async {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let running: bool = sqlx::query_scalar("SELECT EXISTS (SELECT FROM pg_catalog.pg_stat_activity WHERE pid=$1 AND wait_event='PgSleep')")
                        .bind(identity.pid).fetch_one(&mut observer).await?;
                    if running { break; }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let sent: bool = sqlx::query_scalar(CANCEL_READ)
                    .bind(identity.pid).bind(identity.token).fetch_one(&mut observer).await?;
                ensure!(sent, "server refused PostgreSQL cancellation");
                Ok::<_, anyhow::Error>(())
            }).await?
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(6), async {
            let (result, sent) = tokio::join!(request, control);
            Ok::<_, anyhow::Error>((result, sent?))
        }).await??;
        let error = result.expect_err("the database should interrupt the sleep");
        assert_eq!(error.as_database_error().and_then(|e| e.code()).as_deref(), Some("57014"));
        Ok(())
    }

    #[test]
    fn json_snapshot_keeps_the_server_text() -> Result<()> {
        assert_eq!(pg_json_text(b"null", false)?, "null");
        assert_eq!(pg_json_text(b"\"null\"", false)?, "\"null\"");
        assert_eq!(pg_json_text(b"\x01[1.00, null]", true)?, "[1.00, null]");
        assert!(pg_json_text(b"\x02null", true).is_err());
        Ok(())
    }

    #[test]
    fn numeric_snapshot_preserves_scale_and_precision() -> Result<()> {
        let data = [
            7, 2, 0x4000, 13, 1234, 5678, 9012, 3456, 7890, 1234, 5000,
        ];
        let wire: Vec<_> = data.into_iter().flat_map(u16::to_be_bytes).collect();
        assert_eq!(pg_numeric_text(&wire)?, "-123456789012.3456789012345");
        let data = [1, 0xfffe, 0, 8, 1];
        let wire: Vec<_> = data.into_iter().flat_map(u16::to_be_bytes).collect();
        assert_eq!(pg_numeric_text(&wire)?, "0.00000001");
        Ok(())
    }
}

impl DbDriver for PgDriver {
    async fn test_conn(&self) -> Result<String> {
        let mut c = self.acquire().await?;
        Ok(sqlx::query_scalar("SELECT version()")
            .fetch_one(&mut *c)
            .await?)
    }
    async fn list_schemas(&self) -> Result<Vec<String>> {
        let mut c = self.acquire().await?;
        Ok(sqlx::query_scalar("SELECT schema_name FROM information_schema.schemata WHERE schema_name NOT IN ('pg_catalog','information_schema') AND schema_name NOT LIKE 'pg_toast%' ORDER BY schema_name LIMIT 10001").fetch_all(&mut *c).await?)
    }
    async fn list_tables(&self, schema: &str) -> Result<Vec<Value>> {
        let mut c = self.acquire().await?;
        let rows=sqlx::query("SELECT c.relname,c.relkind::text,CASE WHEN c.reltuples < 0 THEN NULL ELSE c.reltuples::bigint END FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname=$1 AND c.relkind IN ('r','p','v','m','f') AND pg_catalog.has_table_privilege(c.oid,'SELECT') ORDER BY c.relname LIMIT 10001").bind(schema).fetch_all(&mut *c).await?;
        Ok(rows.iter().map(|r|json!({"name":r.get::<String,_>(0),"kind":match r.get::<String,_>(1).as_str(){"v"|"m"=>"view","f"=>"foreign_table",_=>"table"},"estimated_rows":r.get::<Option<i64>,_>(2).map(safe_i64)})).collect())
    }
    async fn describe_table(&self, schema: &str, table: &str, ddl: bool) -> Result<Value> {
        let mut c = self.acquire().await?;
        let kind_raw=sqlx::query_scalar::<_,String>("SELECT c.relkind::text FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname=$1 AND c.relname=$2 AND c.relkind IN ('r','p','v','m','f') AND pg_catalog.has_table_privilege(c.oid,'SELECT')").bind(schema).bind(table).fetch_optional(&mut *c).await?.context("table not found or inaccessible")?;
        let kind = match kind_raw.as_str() {
            "v" | "m" => "view",
            "f" => "foreign_table",
            _ => "table",
        };
        let cols=sqlx::query("SELECT a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,pg_catalog.pg_get_expr(d.adbin,d.adrelid),a.attgenerated::text,a.attidentity::text FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid=c.oid AND d.adnum=a.attnum WHERE n.nspname=$1 AND c.relname=$2 AND a.attnum>0 AND NOT a.attisdropped ORDER BY a.attnum").bind(schema).bind(table).fetch_all(&mut *c).await?;
        let keys:Vec<String>=sqlx::query_scalar("SELECT a.attname FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace CROSS JOIN LATERAL unnest(i.indkey) WITH ORDINALITY AS k(num,pos) JOIN pg_catalog.pg_attribute a ON a.attrelid=c.oid AND a.attnum=k.num WHERE n.nspname=$1 AND c.relname=$2 AND i.indisprimary AND k.pos<=i.indnkeyatts ORDER BY k.pos").bind(schema).bind(table).fetch_all(&mut *c).await?;
        let columns=cols.iter().map(|r|{let name=r.get::<String,_>(0); json!({"name":name,"type":r.get::<String,_>(1),"nullable":!r.get::<bool,_>(2),"default":r.get::<Option<String>,_>(3),"primary_key":keys.contains(&name),"generated":!r.get::<String,_>(4).is_empty() || !r.get::<String,_>(5).is_empty()})}).collect::<Vec<_>>();
        // A valid partitioned PK enforces uniqueness over the parent scan;
        // ordinary inheritance does not. Only advertise natural-order B-tree
        // keys using the column's own collation and built-in default opclass.
        let idx = sqlx::query(
            r#"SELECT ci.relname, i.indisunique, pg_catalog.pg_get_indexdef(i.indexrelid),
                      i.indisprimary,
                      CASE WHEN i.indisvalid AND i.indisready AND i.indislive
                                 AND i.indpred IS NULL AND i.indexprs IS NULL
                                 AND am.amname = 'btree'
                                 AND ((c.relkind = 'p' AND ci.relkind = 'I')
                                      OR (c.relkind = 'r' AND ci.relkind = 'i'
                                          AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_inherits h
                                                          WHERE h.inhparent = c.oid)))
                           THEN path.columns END
               FROM pg_catalog.pg_index i
               JOIN pg_catalog.pg_class c ON c.oid = i.indrelid
               JOIN pg_catalog.pg_class ci ON ci.oid = i.indexrelid
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
               LEFT JOIN pg_catalog.pg_am am ON am.oid = ci.relam
               CROSS JOIN LATERAL (
                   SELECT CASE WHEN count(*) = i.indnkeyatts THEN
                                  array_agg(a.attname::text ORDER BY k.pos) END AS columns
                   FROM unnest(i.indkey) WITH ORDINALITY AS k(num, pos)
                   JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid AND a.attnum = k.num
                   JOIN pg_catalog.pg_opclass oc ON oc.oid = i.indclass[(k.pos - 1)::int]
                   WHERE k.pos <= i.indnkeyatts AND NOT a.attisdropped
                     AND i.indoption[(k.pos - 1)::int] = 0
                     AND i.indcollation[(k.pos - 1)::int] = a.attcollation
                     AND a.atttypid IN ('pg_catalog.int2'::regtype, 'pg_catalog.int4'::regtype,
                         'pg_catalog.int8'::regtype, 'pg_catalog.text'::regtype,
                         'pg_catalog.varchar'::regtype, 'pg_catalog.bpchar'::regtype,
                         'pg_catalog.uuid'::regtype,
                         'pg_catalog.date'::regtype, 'pg_catalog.time'::regtype,
                         'pg_catalog.timestamp'::regtype, 'pg_catalog.timestamptz'::regtype)
                     AND oc.opcdefault AND oc.opcnamespace = 'pg_catalog'::regnamespace
                     AND (oc.opcintype = a.atttypid OR (a.atttypid = 'pg_catalog.varchar'::regtype
                                                       AND oc.opcintype = 'pg_catalog.text'::regtype))
               ) path
               WHERE n.nspname = $1 AND c.relname = $2
               ORDER BY ci.relname"#,
        )
        .bind(schema)
        .bind(table)
        .fetch_all(&mut *c)
        .await?;
        let mut seek_primary_key = false;
        let indexes = idx
            .iter()
            .map(|r| {
                let path = r.get::<Option<Vec<String>>, _>(4);
                if r.get::<bool, _>(3) && path.as_ref() == Some(&keys) && !keys.is_empty() {
                    seek_primary_key = true;
                }
                json!({
                    "name": r.get::<String, _>(0), "unique": r.get::<bool, _>(1),
                    "ddl": r.get::<String, _>(2), "seek_columns": path,
                })
            })
            .collect::<Vec<_>>();
        let constraints=sqlx::query("SELECT k.conname,k.contype::text,pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname=$1 AND c.relname=$2 ORDER BY k.conname").bind(schema).bind(table).fetch_all(&mut *c).await?;
        let foreign = constraints
            .iter()
            .filter(|r| r.get::<String, _>(1) == "f")
            .map(|r| json!({"name":r.get::<String,_>(0),"definition":r.get::<String,_>(2)}))
            .collect::<Vec<_>>();
        let create = if !ddl {
            None
        } else if kind == "view" {
            let view = qualified(Kind::Postgres, schema, table)?;
            let def: String =
                sqlx::query_scalar("SELECT pg_catalog.pg_get_viewdef($1::text::regclass,true)")
                    .bind(&view)
                    .fetch_one(&mut *c)
                    .await?;
            Some(format!(
                "CREATE {}VIEW {view} AS {def}",
                if kind_raw == "m" { "MATERIALIZED " } else { "" }
            ))
        } else {
            let defs = constraints
                .iter()
                .filter(|r| r.get::<String, _>(1) != "p")
                .map(|r| {
                    Ok(format!(
                        "CONSTRAINT {} {}",
                        quote(Kind::Postgres, &r.get::<String, _>(0))?,
                        r.get::<String, _>(2)
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            Some(ddl_synthetic(
                Kind::Postgres,
                schema,
                table,
                &columns,
                &keys,
                &defs,
            )?)
        };
        Ok(
            json!({"schema":schema,"table":table,"kind":kind,"columns":columns,"primary_key":keys,"seek_primary_key":seek_primary_key,"indexes":indexes,"foreign_keys":foreign,"ddl":create}),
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
            let mut tx = c.connection().begin_with("BEGIN READ ONLY").await?;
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
                let keep_reading = add_row(&mut page, row_values(&row, window.grid_snapshot)?, &mut bytes, window)?;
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
            if let Some(identity) = identity {
                let _ = self.cancel_read(identity).await;
            }
        })
        .await?;
        c.release();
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
            "EXPLAIN (ANALYZE TRUE, FORMAT JSON)"
        } else {
            "EXPLAIN (FORMAT JSON)"
        };
        self.query_readonly(&format!("{prefix} {sql}"), params, window, None)
            .await
    }
}

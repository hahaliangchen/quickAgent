use crate::{
    config::{Config, Environment, Kind, Profile},
    diagnostics::{self, Diagnostics, Phase},
    drivers::{self, Command, DbDriver, Driver, Pools, QueryRegistry, ReadCancel, Window},
    grid_patch::{self, GridPatch, Patch},
    sql_guard,
    workspace::{SqliteAccessPolicy, Workspace},
    xlsx_bridge,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlparser::ast::Statement;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const JSON_BUDGET: usize = 185 * 1024;
const TOUCH_INTERVAL: Duration = Duration::from_secs(60);
#[derive(Clone)]
pub struct Service {
    config: Config,
    diagnostics: Diagnostics,
    pools: Arc<Pools>,
    queries: Arc<QueryRegistry>,
    touches: Arc<Mutex<HashMap<(PathBuf, String), Instant>>>,
    default_root: PathBuf,
    attachments: Arc<Mutex<HashMap<uuid::Uuid, Arc<tempfile::TempDir>>>>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Target {
    pub connection_id: Option<String>,
    pub sqlite_path: Option<String>,
    attachment_id: Option<uuid::Uuid>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Args {
    #[serde(flatten)]
    target: Target,
    schema: Option<String>,
    table: Option<String>,
    include_ddl: bool,
    include_workspace_sqlite: Option<bool>,
    test_connection: bool,
    sql: String,
    statements: Vec<String>,
    params: Vec<Value>,
    limit: Option<usize>,
    offset: usize,
    fragment_offset: usize,
    confirm_prod: bool,
    analyze: bool,
    output_path: Option<String>,
    sheet_name: Option<String>,
    max_rows: Option<usize>,
    overwrite: bool,
    xlsx_path: Option<String>,
    xlsx_base64: Option<String>,
    sheet: Option<String>,
    table_name: Option<String>,
    mode: Option<String>,
    patch: Vec<Patch>,
    grid_patch: Option<GridPatch>,
    grid_snapshot: bool,
    preview: bool,
}
pub enum Output {
    Json(Value),
    Xlsx(Vec<u8>),
}
fn parse<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|_| anyhow::anyhow!("invalid request fields or types"))
}
impl Service {
    pub fn new() -> Result<Self> {
        let default_root = std::env::var_os("DB_STUDIO_WORKSPACE_ROOT")
            .map(PathBuf::from)
            .unwrap_or(std::env::current_dir()?);
        let config = Config::from_env()?;
        Ok(Self {
            diagnostics: Diagnostics::new(config.data_dir()),
            pools: Default::default(),
            queries: Default::default(),
            touches: Default::default(),
            config,
            default_root,
            attachments: Default::default(),
        })
    }
    #[cfg(test)]
    pub(crate) fn with_test_diagnostics(mut self, root: &std::path::Path) -> Self {
        self.diagnostics = Diagnostics::new(root);
        self
    }

    pub fn attach(&self, bytes: &[u8]) -> Result<Value> {
        ensure!(
            bytes.len() <= 32 * 1024 * 1024 && bytes.starts_with(b"SQLite format 3\0"),
            "expected a SQLite database snapshot of at most 32 MiB"
        );
        let mut attachments = self
            .attachments
            .lock()
            .map_err(|_| anyhow::anyhow!("attachment store unavailable"))?;
        ensure!(
            attachments.len() < 16,
            "attachment limit reached; restart the local service to clear snapshots"
        );
        let dir = tempfile::tempdir()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
        }
        std::fs::write(dir.path().join("attachment.sqlite"), bytes)?;
        let id = uuid::Uuid::new_v4();
        attachments.insert(id, Arc::new(dir));
        Ok(json!({"attachment_id":id}))
    }
    fn workspace(&self, root: Option<&str>) -> Result<Workspace> {
        self.workspace_with_policy(root, SqliteAccessPolicy::default())
    }
    fn workspace_with_policy(
        &self,
        root: Option<&str>,
        policy: SqliteAccessPolicy,
    ) -> Result<Workspace> {
        Workspace::open_with_policy(
            root.unwrap_or(
                self.default_root
                    .to_str()
                    .context("workspace path is not UTF-8")?,
            ),
            policy,
        )
    }
    fn profile(&self, w: &Workspace, target: &Target, action: &str) -> Result<Profile> {
        match (&target.connection_id, &target.sqlite_path) {
            (Some(id), None) => self.config.get(&w.root, id),
            (None, Some(path)) => {
                let read_only = w.is_readonly_sqlite(path)
                    || matches!(action, "query" | "explain" | "inspect_schema" | "export_xlsx");
                Ok(Profile {
                    name: path.clone(),
                    read_only,
                    file_path: Some(path.clone()),
                    ..Profile::default()
                })
            }
            _ => bail!("provide exactly one of connection_id or sqlite_path"),
        }
    }
    pub fn delete(&self, root: Option<&str>, id: &str) -> Result<Value> {
        let workspace_root = self.workspace(root)?.root;
        self.config.delete(&workspace_root, id)?;
        self.pools.evict_profile(&workspace_root, id);
        self.touches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(workspace_root, id.to_owned()));
        Ok(json!({"deleted":id}))
    }
    fn touch_if_stale(&self, root: &std::path::Path, id: &str) -> Result<()> {
        let key = (root.to_path_buf(), id.to_owned());
        {
            let touches = self.touches.lock().unwrap_or_else(|e| e.into_inner());
            if touches
                .get(&key)
                .is_some_and(|at| at.elapsed() < TOUCH_INTERVAL)
            {
                return Ok(());
            }
        }
        self.config.touch(root, id)?;
        let mut touches = self.touches.lock().unwrap_or_else(|e| e.into_inner());
        if touches.len() >= 512 {
            touches.retain(|_, at| at.elapsed() < TOUCH_INTERVAL);
        }
        touches.insert(key, Instant::now());
        Ok(())
    }
    pub async fn call(
        &self,
        action: &str,
        root: Option<&str>,
        input: Value,
        rpc: bool,
    ) -> Result<Output> {
        self.observe(action, None, self.call_inner(action, root, input, rpc))
            .await
    }
    pub(crate) async fn observe<T>(
        &self,
        action: &str,
        id: Option<uuid::Uuid>,
        future: impl std::future::Future<Output = T>,
    ) -> T {
        self.diagnostics.run(action, id, future).await
    }
    pub(crate) async fn call_inner(
        &self,
        action: &str,
        root: Option<&str>,
        input: Value,
        rpc: bool,
    ) -> Result<Output> {
        self.call_inner_with_id_and_policy(
            action,
            root,
            SqliteAccessPolicy::default(),
            input,
            rpc,
            None,
        )
        .await
    }

    pub(crate) async fn call_inner_with_policy(
        &self,
        action: &str,
        root: Option<&str>,
        policy: SqliteAccessPolicy,
        input: Value,
        rpc: bool,
    ) -> Result<Output> {
        self.call_inner_with_id_and_policy(action, root, policy, input, rpc, None)
            .await
    }

    pub(crate) fn cancel_query(&self, id: uuid::Uuid, early: bool) -> &'static str {
        if self.queries.cancel(id) {
            "registered"
        } else if early && self.queries.cancel_early(id) {
            "pending"
        } else {
            "finished"
        }
    }

    pub(crate) async fn call_inner_with_id(
        &self,
        action: &str,
        root: Option<&str>,
        input: Value,
        rpc: bool,
        id: Option<uuid::Uuid>,
    ) -> Result<Output> {
        self.call_inner_with_id_and_policy(
            action,
            root,
            SqliteAccessPolicy::default(),
            input,
            rpc,
            id,
        )
        .await
    }

    async fn call_inner_with_id_and_policy(
        &self,
        action: &str,
        root: Option<&str>,
        policy: SqliteAccessPolicy,
        input: Value,
        rpc: bool,
        id: Option<uuid::Uuid>,
    ) -> Result<Output> {
        let mut query = match id.filter(|_| matches!(action, "query" | "inspect_schema")) {
            Some(id) => match self.queries.register(id) {
                Ok(query) => Some(query),
                Err(e) => {
                    diagnostics::fail(diagnostics::Category::InvalidRequest);
                    diagnostics::complete();
                    return Err(e);
                }
            },
            None => None,
        };
        let cancel = query.as_ref().map(|q| q.signal());
        let request = async {
            let dispatch = self.dispatch(action, root, policy, input, rpc, cancel);
            if action == "inspect_schema" {
                tokio::select! {
                    biased;
                    _ = ReadCancel::wait(cancel) => Err(drivers::QueryCancelled.into()),
                    result = dispatch => result,
                }
            } else {
                dispatch.await
            }
        };
        let result = diagnostics::deadline(Duration::from_secs(55), request).await?;
        let result = if query.as_mut().is_some_and(|q| q.finish()) {
            Err(drivers::QueryCancelled.into())
        } else {
            result
        };
        match &result {
            Ok(Output::Json(value)) => {
                let rows = value
                    .get("rows")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .or_else(|| value.get("rows")?.as_u64()?.try_into().ok());
                diagnostics::counts(rows, value.get("rows_affected").and_then(Value::as_u64));
            }
            Ok(Output::Xlsx(data)) => diagnostics::response_bytes(Some(data.len() as u64)),
            Err(error) => diagnostics::fail_from(error),
        }
        diagnostics::complete();
        result
    }
    async fn dispatch(
        &self,
        action: &str,
        root: Option<&str>,
        policy: SqliteAccessPolicy,
        input: Value,
        rpc: bool,
        cancel: Option<&ReadCancel>,
    ) -> Result<Output> {
        diagnostics::phase(Phase::Resolve);
        let w = self.workspace_with_policy(root, policy)?;
        diagnostics::phase(Phase::Request);
        let args: Args = parse(input.clone())?;
        if matches!(action, "query" | "explain" | "inspect_schema") {
            diagnostics::window(args.offset, args.limit);
        }
        ensure!(args.offset <= 10_000_000, "offset exceeds 10000000");
        if action == "list_connections" {
            let profiles = self
                .config
                .list(&w.root)?
                .iter()
                .map(Profile::public)
                .collect::<Vec<_>>();
            let workspace_sqlite = if args.include_workspace_sqlite.unwrap_or(true) {
                w.discover()?
                    .into_iter()
                    .map(|p| json!({"path":p}))
                    .collect()
            } else {
                vec![]
            };
            if rpc {
                let items = profiles
                    .into_iter()
                    .map(|v| json!({"kind":"connection","item":v}))
                    .chain(
                        workspace_sqlite
                            .into_iter()
                            .map(|v| json!({"kind":"sqlite","item":v})),
                    )
                    .collect();
                let mut page = paginate(items, &args, true)?;
                page["connections"] = json!(
                    page["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|x| x["kind"] == "connection")
                        .map(|x| &x["item"])
                        .collect::<Vec<_>>()
                );
                page["workspace_sqlite"] = json!(
                    page["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|x| x["kind"] == "sqlite")
                        .map(|x| &x["item"])
                        .collect::<Vec<_>>()
                );
                if page.get("fragment").is_none() {
                    page.as_object_mut().unwrap().remove("items");
                }
                return Ok(Output::Json(page));
            }
            return Ok(Output::Json(
                json!({"connections":profiles,"workspace_sqlite":workspace_sqlite}),
            ));
        }
        if matches!(action, "save_connection" | "test_connection") {
            let requested: Profile = parse(input)?;
            diagnostics::driver(requested.driver);
            let p = self.config.prepare(&w.root, requested)?;
            if action == "save_connection" {
                self.pools.evict_profile(&w.root, &p.id);
            }
            diagnostics::phase(Phase::Resolve);
            if p.driver == Kind::Sqlite {
                w.sqlite(p.file_path.as_deref().unwrap_or_default(), !p.read_only)?;
            }
            let test = if args.test_connection || action == "test_connection" {
                Some(match self.test(&w, &p).await {
                    Ok(version) => json!({"ok":true,"version":version}),
                    Err(e) => {
                        diagnostics::fail_from(&e);
                        json!({"ok":false,"error":p.clean_error(e).to_string()})
                    }
                })
            } else {
                None
            };
            let answer = if action == "save_connection" {
                diagnostics::phase(Phase::Finalize);
                let public = self.config.save(&w.root, p.clone())?.public();
                json!({"connection":public,"test":test})
            } else {
                test.unwrap_or(Value::Null)
            };
            return Ok(Output::Json(redact(answer, p.password.as_deref())));
        }
        if action == "focus_view" {
            ensure!(input.is_object(), "arguments must be an object");
            let obj = input.as_object().unwrap();
            let has_selector = ["table", "column", "row", "range", "find_value", "offset"]
                .iter()
                .any(|k| obj.get(*k).is_some_and(|v| !v.is_null()));
            ensure!(
                has_selector,
                "focus_view requires at least one of table, column, row, range, find_value, or offset"
            );
            return Ok(Output::Json(json!({
                "focused": true,
                "connection_id": obj.get("connection_id").cloned().unwrap_or(Value::Null),
                "sqlite_path": obj.get("sqlite_path").cloned().unwrap_or(Value::Null),
                "schema": obj.get("schema").cloned().unwrap_or(Value::Null),
                "table": obj.get("table").cloned().unwrap_or(Value::Null),
                "column": obj.get("column").cloned().unwrap_or(Value::Null),
                "row": obj.get("row").cloned().unwrap_or(Value::Null),
                "offset": obj.get("offset").cloned().unwrap_or(Value::Null),
                "range": obj.get("range").cloned().unwrap_or(Value::Null),
                "find_column": obj.get("find_column").cloned().unwrap_or(Value::Null),
                "find_value": obj.get("find_value").cloned().unwrap_or(Value::Null),
            })));
        }
        if action == "present_diagnosis" {
            ensure!(input.is_object(), "arguments must be an object");
            let obj = input.as_object().unwrap();
            let title = obj
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            ensure!(!title.is_empty(), "present_diagnosis requires a non-empty title");
            let nodes = obj
                .get("nodes")
                .and_then(Value::as_array)
                .filter(|arr| !arr.is_empty())
                .ok_or_else(|| anyhow::anyhow!("present_diagnosis requires a non-empty nodes array"))?;
            let edges = obj
                .get("edges")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let proposals = obj
                .get("proposals")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            // Validate target connection / sqlite_path upfront so hallucinated IDs fail early
            if args.target.connection_id.is_some() || args.target.sqlite_path.is_some() {
                let _ = self.profile(&w, &args.target, action)?;
            }
            return Ok(Output::Json(json!({
                "presented": true,
                "connection_id": obj.get("connection_id").cloned().unwrap_or(Value::Null),
                "sqlite_path": obj.get("sqlite_path").cloned().unwrap_or(Value::Null),
                "title": title,
                "summary": obj.get("summary").cloned().unwrap_or_else(|| json!("")),
                "mode": obj.get("mode").cloned().unwrap_or_else(|| json!("hybrid")),
                "node_count": nodes.len(),
                "edge_count": edges.len(),
                "proposal_count": proposals.len(),
                "nodes": nodes,
                "edges": edges,
                "proposals": proposals,
            })));
        }
        // Preview is independent of any DB connection and cannot write.
        if action == "import_xlsx" && args.mode.as_deref().unwrap_or("preview") == "preview" {
            let book = read_import(&w, &args, rpc)?;
            let mut preview = book.preview();
            if rpc {
                preview["rows"] = paginate(
                    book.rows.into_iter().map(|r| json!(r)).collect(),
                    &args,
                    true,
                )?;
            }
            return Ok(Output::Json(preview));
        }
        diagnostics::phase(Phase::Resolve);
        let attachment = if let Some(id) = args.target.attachment_id {
            ensure!(
                !rpc && args.target.connection_id.is_none() && args.target.sqlite_path.is_none(),
                "invalid attachment target"
            );
            Some(
                self.attachments
                    .lock()
                    .map_err(|_| anyhow::anyhow!("attachment store unavailable"))?
                    .get(&id)
                    .cloned()
                    .context("attachment expired")?,
            )
        } else {
            None
        };
        let (p, attachment_root) = if let Some(dir) = &attachment {
            let private = Workspace::open(dir.path().to_str().context("invalid attachment path")?)?;
            (
                Profile {
                    name: "SQLite attachment".into(),
                    read_only: true,
                    file_path: Some("attachment.sqlite".into()),
                    ..Profile::default()
                },
                Some(private),
            )
        } else {
            (self.profile(&w, &args.target, action)?, None)
        };
        diagnostics::driver(p.driver);
        if action == "studio_action" {
            // Planning must not create a missing SQLite file or enable write access.
            if rpc {
                ensure!(input.as_object().is_some_and(|obj|obj.keys().all(|key|matches!(key.as_str(),
                    "connection_id"|"sqlite_path"|"schema"|"table"|"intent"))), "AI 仅能传入目标与结构化操作");
            }
            let mut open_profile = p.clone();
            if input["reviewed"].is_null() || rpc { open_profile.read_only = true; }
            let driver = self.pools.open(attachment_root.as_ref().unwrap_or(&w), &open_profile)?;
            let default = match p.driver {
                Kind::Postgres => "public", Kind::Mysql => p.database.as_deref().context("missing database")?,
                Kind::Sqlite => "main",
            };
            let schema = args.schema.as_deref().unwrap_or(default);
            let table = args.table.as_deref().unwrap_or_default();
            let result = crate::studio::run(&p, &driver, schema, table, &input, rpc).await
                .map_err(|e| p.clean_error(e))?;
            ensure_studio_preview_safe(&p, schema, table, &result, rpc)?;
            let mut response = result;
            if rpc {
                response["workspace_root"] = json!(w.root.to_string_lossy().replace('\\', "/"));
            }
            return Ok(Output::Json(response));
        }
        let result = self
            .on_driver(
                action,
                &w,
                attachment_root.as_ref().unwrap_or(&w),
                &p,
                &args,
                rpc,
                cancel,
            )
            .await
            .map_err(|e| {
                diagnostics::fail_from(&e);
                p.clean_error(e)
            })?;
        diagnostics::phase(Phase::Finalize);
        if action == "query" && !p.id.is_empty() {
            self.touch_if_stale(&w.root, &p.id)?;
        }
        diagnostics::phase(Phase::Encode);
        Ok(match result {
            Output::Json(v) => Output::Json(redact(v, p.password.as_deref())),
            other => other,
        })
    }
    async fn on_driver(
        &self,
        action: &str,
        w: &Workspace,
        driver_root: &Workspace,
        p: &Profile,
        a: &Args,
        rpc: bool,
        cancel: Option<&ReadCancel>,
    ) -> Result<Output> {
        let start = Instant::now();
        diagnostics::phase(Phase::Connect);
        let d = self.pools.open(driver_root, p)?;
        diagnostics::phase(Phase::Validate);
        let default_schema = match p.driver {
            Kind::Sqlite => "main",
            Kind::Mysql => p.database.as_deref().context("missing database")?,
            Kind::Postgres => "public",
        };
        let schema = a.schema.as_deref().unwrap_or(default_schema);
        let limit = limit(a, 200)?;
        if matches!(action, "query" | "explain" | "inspect_schema") {
            diagnostics::window(a.offset, Some(limit));
        }
        let bytes = if rpc {
            JSON_BUDGET - 8192
        } else {
            8 * 1024 * 1024
        };
        let window = Window {
            limit,
            skip: a.offset,
            bytes,
            grid_snapshot: false,
        };
        let json = match action {
            "inspect_schema" => match (&a.schema, &a.table) {
                (_, Some(table)) => {
                    let detail = d.describe_table(schema, table, a.include_ddl).await?;
                    if rpc && serde_json::to_vec(&detail)?.len() > JSON_BUDGET {
                        fragment(&detail, 0, a.fragment_offset)?
                    } else {
                        detail
                    }
                }
                (Some(schema), None) => {
                    let mut result = paginate(d.list_tables(schema).await?, a, rpc)?;
                    rename_items(&mut result, "tables");
                    result["schema"] = json!(schema);
                    result
                }
                (None, None) => {
                    let mut result = paginate(
                        d.list_schemas()
                            .await?
                            .into_iter()
                            .map(Value::String)
                            .collect(),
                        a,
                        rpc,
                    )?;
                    rename_items(&mut result, "schemas");
                    result["default_schema"] = json!(default_schema);
                    result
                }
            },
            "query" | "explain" => {
                let stmt = sql_guard::readonly(p.driver, &a.sql)?;
                let (page, editable) = if action == "explain" {
                    ensure!(
                        matches!(stmt, Statement::Query(_)),
                        "EXPLAIN requires SELECT"
                    );
                    ensure!(
                        !a.analyze || p.env != Environment::Prod,
                        "EXPLAIN ANALYZE is forbidden in prod"
                    );
                    (
                        d.explain(&stmt.to_string(), &a.params, a.analyze, window)
                            .await?,
                        None,
                    )
                } else {
                    let (sql, skip) = sql_guard::paged(&stmt, limit + 1, a.offset);
                    let page = d
                        .query_readonly(
                            &sql, &a.params,
                            Window { skip, grid_snapshot: a.grid_snapshot && !rpc, ..window },
                            cancel,
                        )
                        .await?;
                    let editable = if !p.read_only && !rpc {
                        if let Some((found, table)) = sql_guard::editable_source(&stmt, p.driver) {
                            let found = found.as_deref().unwrap_or(default_schema);
                            let detail = tokio::select! {
                                biased;
                                _ = ReadCancel::wait(cancel) => return Err(drivers::QueryCancelled.into()),
                                detail = d.describe_table(found, &table, false) => detail,
                            };
                            if let Ok(detail) = detail {
                                let keys = detail["primary_key"]
                                    .as_array()
                                    .map(Vec::as_slice)
                                    .unwrap_or_default();
                                let columns = detail["columns"]
                                    .as_array()
                                    .map(Vec::as_slice)
                                    .unwrap_or_default();
                                let names = page
                                    .columns
                                    .iter()
                                    .map(|c| c.name.as_str())
                                    .collect::<Vec<_>>();
                                if detail["kind"] == "table"
                                    && !keys.is_empty()
                                    && keys
                                        .iter()
                                        .all(|k| k.as_str().is_some_and(|n| names.contains(&n)))
                                    && names.len() == columns.len()
                                    && names
                                        .iter()
                                        .zip(columns)
                                        .all(|(&name, c)| c["name"] == name)
                                {
                                    Some(
                                        json!({"schema":found,"table":table,"primary_key":keys,"columns":columns.iter().filter(|c|c["generated"]!=true && c["primary_key"]!=true).map(|c|&c["name"]).collect::<Vec<_>>() }),
                                    )
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    (page, editable)
                };
                diagnostics::phase(Phase::Encode);
                let next = a.offset + page.rows.len();
                let first = page.rows.first();
                if rpc
                    && first.is_some_and(|r| {
                        serde_json::to_vec(r).is_ok_and(|x| x.len() > JSON_BUDGET - 8192)
                    })
                {
                    fragment(
                        &json!({"columns":page.columns,"row":first}),
                        a.offset,
                        a.fragment_offset,
                    )?
                } else {
                    ensure!(a.fragment_offset == 0, "invalid fragment_offset");
                    let mut answer = json!({"columns":page.columns,"rows":page.rows,"offset":a.offset,"limit":limit,"truncated":page.truncated,"next_offset":page.truncated.then_some(next),"elapsed_ms":start.elapsed().as_millis(),"editable_table":editable});
                    if rpc && serde_json::to_vec(&answer)?.len() > JSON_BUDGET {
                        answer = fragment(&answer, a.offset, a.fragment_offset)?;
                    }
                    answer
                }
            }
            "execute" => {
                if a.preview {
                    ensure!(!p.read_only, "connection is read_only");
                } else {
                    p.require_write(a.confirm_prod)?;
                }
                if let Some(grid_patch) = &a.grid_patch {
                    ensure!(
                        a.patch.is_empty()
                            && a.sql.is_empty()
                            && a.statements.is_empty()
                            && a.params.is_empty(),
                        "grid_patch cannot be combined with SQL, statements, params or legacy patch"
                    );
                    let (commands, changes) = grid_patch
                        .commands(
                            &d,
                            p.driver,
                            schema,
                            a.table.as_deref().context("grid patch requires table")?,
                        )
                        .await?;
                    if a.preview {
                        write_preview(&commands)
                    } else {
                        let rows = d.execute_write(&commands).await?;
                        json!({"grid_patch_version":1,"operations_applied":changes,"rows_affected":rows,"elapsed_ms":start.elapsed().as_millis()})
                    }
                } else if !a.statements.is_empty() {
                    ensure!(
                        a.sql.is_empty() && a.patch.is_empty() && a.params.is_empty(),
                        "statements cannot be combined with sql, params or legacy patch"
                    );
                    let mut commands = Vec::with_capacity(a.statements.len());
                    for raw in &a.statements {
                        let trimmed = raw.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        commands.push(Command {
                            sql: sql_guard::write(p.driver, trimmed)?,
                            params: Vec::new(),
                            expect_one: false,
                        });
                    }
                    ensure!(!commands.is_empty(), "statements contains no executable SQL");
                    if a.preview {
                        write_preview(&commands)
                    } else {
                        let rows = d.execute_write(&commands).await?;
                        json!({
                            "statements_executed": commands.len(),
                            "rows_affected": rows,
                            "elapsed_ms": start.elapsed().as_millis(),
                        })
                    }
                } else {
                    let commands = if a.patch.is_empty() {
                        vec![Command {
                            sql: sql_guard::write(p.driver, &a.sql)?,
                            params: a.params.clone(),
                            expect_one: false,
                        }]
                    } else {
                        ensure!(a.sql.is_empty(), "SQL and patch cannot be combined");
                        patches(
                            &d,
                            p.driver,
                            schema,
                            a.table.as_deref().context("patch requires table")?,
                            &a.patch,
                        )
                        .await?
                    };
                    if a.preview {
                        write_preview(&commands)
                    } else {
                        json!({"rows_affected":d.execute_write(&commands).await?,"elapsed_ms":start.elapsed().as_millis()})
                    }
                }
            }
            "export_xlsx" => {
                let stmt = if let Some(table) = a.table.as_deref() {
                    ensure!(a.sql.is_empty() && a.params.is_empty(), "整表导出不能同时传入 SQL 或参数");
                    let table = drivers::qualified(p.driver, schema, table)?;
                    sql_guard::readonly(p.driver, &format!("SELECT * FROM {table}"))?
                } else {
                    sql_guard::readonly(p.driver, &a.sql)?
                };
                let max = a.max_rows.unwrap_or(50000);
                ensure!((1..=50000).contains(&max), "max_rows must be 1..50000");
                let (sql, skip) = sql_guard::paged(&stmt, max + 1, 0);
                let mut page = d
                    .query_readonly(
                        &sql,
                        &a.params,
                        Window {
                            limit: max,
                            skip,
                            bytes: 32 * 1024 * 1024,
                            grid_snapshot: false,
                        },
                        None,
                    )
                    .await?;
                if let Some(secret) = p.password.as_deref().filter(|s| !s.is_empty()) {
                    for col in &mut page.columns {
                        col.name = col.name.replace(secret, "[redacted]");
                    }
                    for row in &mut page.rows {
                        for v in row {
                            *v = redact(std::mem::take(v), Some(secret));
                        }
                    }
                }
                diagnostics::phase(Phase::Encode);
                let answer =
                    xlsx_bridge::export(&page, a.sheet_name.as_deref().unwrap_or("Query result"))?;
                if let Some(path) = &a.output_path {
                    w.write_xlsx(path, &answer, a.overwrite)?;
                    json!({"path":path,"rows":page.rows.len(),"truncated":page.truncated,"elapsed_ms":start.elapsed().as_millis()})
                } else {
                    ensure!(!rpc, "output_path is required for tools");
                    return Ok(Output::Xlsx(answer));
                }
            }
            "import_xlsx" => {
                let mode = a.mode.as_deref().unwrap_or("preview");
                ensure!(
                    matches!(mode, "create_and_insert" | "append"),
                    "invalid import mode"
                );
                p.require_write(a.confirm_prod)?;
                let table = a.table_name.as_deref().context("table_name is required")?;
                let book = read_import(w, a, rpc)?;
                let cmds = book.commands(p.driver, schema, table, mode == "create_and_insert")?;
                if p.driver == Kind::Mysql && mode == "create_and_insert" {
                    // MySQL implicitly commits DDL. Roll back the inserts and drop a table created by us on failure.
                    d.execute_write(&cmds[..1]).await?;
                    if let Err(error) = d.execute_write(&cmds[1..]).await {
                        let cleanup = Command {
                            sql: format!(
                                "DROP TABLE {}",
                                drivers::qualified(p.driver, schema, table)?
                            ),
                            params: vec![],
                            expect_one: false,
                        };
                        d.execute_write(&[cleanup])
                            .await
                            .context("insert failed and new MySQL table could not be removed")?;
                        return Err(error);
                    }
                } else {
                    d.execute_write(&cmds).await?;
                }
                json!({"table":table,"schema":schema,"sheet":book.sheet,"rows_inserted":book.rows.len()})
            }
            _ => bail!("unknown operation"),
        };
        Ok(Output::Json(json))
    }
    async fn test(&self, w: &Workspace, p: &Profile) -> Result<String> {
        diagnostics::phase(Phase::Connect);
        self.pools.open(w, p)?.test_conn().await
    }
}
fn read_import(w: &Workspace, a: &Args, rpc: bool) -> Result<xlsx_bridge::Import> {
    let bytes = match (&a.xlsx_path, &a.xlsx_base64) {
        (Some(path), None) => w.read_xlsx(path)?,
        (None, Some(encoded)) if !rpc => STANDARD.decode(encoded)?,
        _ => bail!("provide one workbook path or upload"),
    };
    xlsx_bridge::Import::read(&bytes, a.sheet.as_deref())
}
fn limit(a: &Args, default: usize) -> Result<usize> {
    let limit = a.limit.unwrap_or(default);
    ensure!((1..=1000).contains(&limit), "limit must be 1..1000");
    Ok(limit)
}
fn rename_items(v: &mut Value, key: &str) {
    if let Some(obj) = v.as_object_mut()
        && let Some(items) = obj.remove("items")
    {
        obj.insert(key.into(), items);
    }
}
fn paginate(items: Vec<Value>, a: &Args, rpc: bool) -> Result<Value> {
    let count = items.len();
    let mut output = Vec::new();
    let mut bytes = 0;
    for item in items.into_iter().skip(a.offset).take(limit(a, 200)?) {
        let size = serde_json::to_vec(&item)?.len() + 1;
        if rpc && bytes + size > JSON_BUDGET - 4096 {
            if output.is_empty() {
                return fragment(&item, a.offset, a.fragment_offset);
            }
            break;
        }
        bytes += size;
        output.push(item);
    }
    ensure!(a.fragment_offset == 0, "invalid fragment_offset");
    let next = a.offset + output.len();
    Ok(
        json!({"items":output,"offset":a.offset,"total":count,"truncated":next<count,"next_offset":(next<count).then_some(next)}),
    )
}
fn fragment(value: &Value, offset: usize, start: usize) -> Result<Value> {
    let encoded = serde_json::to_string(value)?;
    ensure!(
        start < encoded.len() && encoded.is_char_boundary(start),
        "invalid fragment_offset"
    );
    let mut end = (start + 28 * 1024).min(encoded.len());
    while !encoded.is_char_boundary(end) {
        end -= 1;
    }
    Ok(
        json!({"fragment":&encoded[start..end],"offset":offset,"next_fragment_offset":(end<encoded.len()).then_some(end),"next_offset":(end==encoded.len()).then_some(offset+1),"truncated":true}),
    )
}
fn redact(mut value: Value, secret: Option<&str>) -> Value {
    fn walk(v: &mut Value, s: &str) {
        match v {
            Value::String(v) => *v = v.replace(s, "[redacted]"),
            Value::Array(a) => {
                for x in a {
                    walk(x, s);
                }
            }
            Value::Object(o) => {
                if let Some(snapshot) = o.get_mut("$pg_binary_snapshot") {
                    // An encoded snapshot must not bypass the normal response redaction.
                    if drivers::bind_blob(snapshot).ok().flatten().is_none_or(|raw| {
                        raw.windows(s.len()).any(|bytes| bytes == s.as_bytes())
                    }) {
                        *snapshot = Value::Null;
                    }
                }
                for (key, x) in o {
                    if key != "$pg_binary_snapshot" {
                        walk(x, s);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(s) = secret.filter(|s| !s.is_empty()) {
        walk(&mut value, s);
    }
    value
}
/// Guard AI RPC studio previews against accidentally echoing a real connection password
/// inside data-bearing fields (`before`, `steps`, `results`) without false-positiving on
/// non-secret connection metadata (`source.driver = "postgres"`, `source.user = "postgres"`,
/// `schema = "public"`, `status = "query"`, etc.) or blocking the local desktop user's own SQL.
fn ensure_studio_preview_safe(
    p: &Profile,
    schema: &str,
    table: &str,
    result: &Value,
    rpc: bool,
) -> Result<()> {
    if !rpc {
        return Ok(());
    }
    let Some(secret) = p.password.as_deref().filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let driver = match p.driver {
        Kind::Sqlite => "sqlite",
        Kind::Mysql => "mysql",
        Kind::Postgres => "postgres",
    };
    let env = match p.env {
        crate::config::Environment::Dev => "dev",
        crate::config::Environment::Staging => "staging",
        crate::config::Environment::Prod => "prod",
    };
    // If a dev DB reuses a public identifier as its password (e.g. user=postgres, pass=postgres),
    // substring checks on table/column DDL metadata would permanently false-positive.
    let same_as_public_ident = [
        Some(driver),
        Some(env),
        Some(schema),
        Some(table),
        p.username.as_deref(),
        p.database.as_deref(),
        p.host.as_deref(),
        Some(p.name.as_str()),
    ]
    .into_iter()
    .flatten()
    .any(|ident| !ident.is_empty() && ident == secret);
    if same_as_public_ident {
        return Ok(());
    }
    for key in ["before", "steps", "results"] {
        if let Some(field) = result.get(key) {
            let safe = redact(field.clone(), Some(secret));
            ensure!(safe == *field, "预览包含凭据，已阻止返回");
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn binary_grid_snapshot_does_not_bypass_secret_redaction() {
    let snapshot = drivers::blob(b"binary fixture secret marker".to_vec());
    let result = redact(json!({"$pg_binary_snapshot": snapshot, "value": ["fixture secret"]}), Some("fixture secret"));
    assert!(result["$pg_binary_snapshot"].is_null());
    assert_eq!(result["value"][0], "[redacted]");
}

#[cfg(test)]
#[test]
fn studio_preview_guard_allows_common_dev_passwords_and_blocks_real_rpc_leaks() {
    let pg = Profile {
        id: "conn-1".into(),
        name: "云网本地数据库".into(),
        driver: Kind::Postgres,
        env: crate::config::Environment::Dev,
        host: Some("127.0.0.1".into()),
        port: Some(5432),
        database: Some("cloud_db".into()),
        username: Some("postgres".into()),
        password: Some("postgres".into()),
        ..Profile::default()
    };
    let plan = json!({
        "source": {"driver": "postgres", "env": "dev", "user": "postgres", "database": "cloud_db"},
        "schema": "public",
        "table": "airag_app",
        "steps": [{"write": false, "sql": "select * from airag_app"}],
        "status": "query",
    });
    // Desktop SQL editor & AI RPC must not false-positive when local password == "postgres"
    ensure_studio_preview_safe(&pg, "public", "airag_app", &plan, false).unwrap();
    ensure_studio_preview_safe(&pg, "public", "airag_app", &plan, true).unwrap();

    // Desktop human SQL editor also allows passwords that happen to be substrings of user SQL (e.g. "app")
    let short_pw = Profile {
        password: Some("app".into()),
        ..pg.clone()
    };
    ensure_studio_preview_safe(&short_pw, "public", "airag_app", &plan, false).unwrap();

    // AI RPC MUST still block if a real non-identifier password leaks into table metadata/steps
    let real_secret = Profile {
        password: Some("SuperSecretProdPass#99".into()),
        ..pg
    };
    let leaked = json!({
        "source": {"driver": "postgres", "user": "postgres"},
        "before": {"columns": [{"name": "token", "default": "'SuperSecretProdPass#99'"}]},
        "steps": [],
    });
    let err = ensure_studio_preview_safe(&real_secret, "public", "airag_app", &leaked, true)
        .unwrap_err()
        .to_string();
    assert!(err.contains("预览包含凭据"), "unexpected error: {err}");
}

fn write_preview(commands: &[Command]) -> Value {
    json!({"statements":commands.iter().map(|c|json!({"sql":c.sql,"params":c.params})).collect::<Vec<_>>()})
}

async fn patches(
    d: &Driver,
    kind: Kind,
    schema: &str,
    table: &str,
    patches: &[Patch],
) -> Result<Vec<Command>> {
    grid_patch::require_transactional_driver(kind)?;
    ensure!(patches.len() <= 1000, "too many pending changes");
    let detail = d.describe_table(schema, table, false).await?;
    ensure!(detail["kind"] == "table", "patch requires a base table");
    let keys = detail["primary_key"]
        .as_array()
        .context("missing table key metadata")?;
    ensure!(!keys.is_empty(), "patch requires a primary key");
    let cols = detail["columns"]
        .as_array()
        .context("missing column metadata")?;
    let table = drivers::qualified(kind, schema, table)?;
    let action = if kind == Kind::Sqlite { " OR ABORT" } else { "" };
    let collation = if kind == Kind::Sqlite { " COLLATE BINARY" } else { "" };
    let mut cmds = Vec::new();
    for change in patches {
        ensure!(
            cols.iter().any(|col| col["name"] == change.column
                && col["generated"] != true
                && col["primary_key"] != true),
            "column is not editable"
        );
        ensure!(
            keys.len() == change.keys.len(),
            "all primary key values are required"
        );
        let col = drivers::quote(kind, &change.column)?;
        let assign = if change.value.is_null() {
            "NULL".to_owned()
        } else {
            drivers::placeholder(kind, 1)
        };
        let mut params = if change.value.is_null() {
            vec![]
        } else {
            vec![change.value.clone()]
        };
        let mut filters = Vec::new();
        for keyspec in keys {
            let key = keyspec.as_str().context("invalid key metadata")?;
            let value = change
                .keys
                .get(key)
                .filter(|v| !v.is_null())
                .context("invalid primary key value")?;
            params.push(value.clone());
            filters.push(format!(
                "{}{collation} = {}",
                drivers::quote(kind, key)?,
                drivers::placeholder(kind, params.len())
            ));
        }
        if change.previous.is_null() {
            filters.push(format!("{col} IS NULL"));
        } else {
            params.push(change.previous.clone());
            filters.push(format!(
                "{col}{collation} = {}",
                drivers::placeholder(kind, params.len())
            ));
        }
        cmds.push(Command {
            sql: format!(
                "UPDATE{action} {table} SET {col} = {assign} WHERE {}",
                filters.join(" AND ")
            ),
            params,
            expect_one: true,
        });
    }
    Ok(cmds)
}

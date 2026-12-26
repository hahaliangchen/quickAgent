//! External-brain hosted sessions (`provider_name = "external"`).
//!
//! Allows an external AI agent (such as Antigravity over MCP) to mount itself as
//! a first-class QuickAgent sidebar session:
//! - Runs incremental `run_js` code programs inside QuickAgent's native Rust JS VM
//!   with full host library access (`io`, `code_index`, `blueprint`, `BP.*`,
//!   `studio3d`, `headless_ui`, `git`, `process`, ...) at ZERO QuickAgent LLM quota.
//! - Receives bidirectional follow-up turns from BOTH the QuickAgent desktop user
//!   and the Blueprint Observer autonomous Goal loop (`observer_daemon`), plus live
//!   mid-turn interjections, via a durable SQLite inbox (`agent_external_inbox`)
//!   backed by per-task `tokio::sync::Notify` wakeups.
//! - On `finish_turn`, triggers the exact same post-turn hooks as native sessions:
//!   `Blueprint Archivist` and `Blueprint Observer`.

use super::{
    ActiveTask, AgentServiceState, ContinueTaskRequest, PermissionMode,
    db::cleanup_finished_task_data, now, open_db, uuid_like,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path as StdPath,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

pub(crate) const EXTERNAL_PROVIDER_NAME: &str = "external";

pub(crate) fn is_external_provider(provider: Option<&str>) -> bool {
    provider
        .map(str::trim)
        .is_some_and(|p| p.eq_ignore_ascii_case(EXTERNAL_PROVIDER_NAME))
}

static EXTERNAL_NOTIFIERS: LazyLock<Mutex<HashMap<String, Arc<Notify>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn task_notifier(task_id: &str) -> Arc<Notify> {
    let mut map = EXTERNAL_NOTIFIERS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(task_id.to_owned())
        .or_insert_with(|| Arc::new(Notify::new()))
        .clone()
}

pub(crate) fn notify_external_task(task_id: &str) {
    let notifier = {
        let map = EXTERNAL_NOTIFIERS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.get(task_id).cloned()
    };
    if let Some(notify) = notifier {
        notify.notify_waiters();
    }
}

pub(crate) fn ensure_inbox_schema(conn: &Connection) -> anyhow::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_external_inbox (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            source TEXT NOT NULL,
            turn INTEGER NOT NULL DEFAULT 0,
            prompt TEXT NOT NULL,
            request_id TEXT,
            created_at INTEGER NOT NULL,
            consumed_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_agent_external_inbox_pending
            ON agent_external_inbox(task_id, consumed_at, id);",
    )?;
    Ok(())
}

fn enqueue_inbox_tx(
    tx: &Transaction<'_>,
    task_id: &str,
    kind: &str,
    source: &str,
    turn: usize,
    prompt: &str,
    request_id: Option<&str>,
) -> anyhow::Result<i64> {
    ensure_inbox_schema(tx)?;
    tx.execute(
        "INSERT INTO agent_external_inbox(task_id, kind, source, turn, prompt, request_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![task_id, kind, source, turn as i64, prompt, request_id, now()],
    )?;
    Ok(tx.last_insert_rowid())
}

pub(crate) fn is_external_task(root: &StdPath, task_id: &str) -> bool {
    let Ok(conn) = open_db(root) else {
        return false;
    };
    let provider: Option<String> = conn
        .query_row(
            "SELECT provider_name FROM agent_tasks WHERE id = ?1",
            [task_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    is_external_provider(provider.as_deref())
}

#[derive(Debug, Clone)]
struct ExternalTaskMeta {
    model: String,
    status: String,
    turn: usize,
    permission_mode: PermissionMode,
}

fn load_external_task_meta(root: &StdPath, task_id: &str) -> anyhow::Result<Option<ExternalTaskMeta>> {
    let conn = open_db(root)?;
    let row: Option<(String, String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT model, status, provider_name, permission_mode FROM agent_tasks WHERE id = ?1",
            [task_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((model, status, provider_name, permission_mode)) = row else {
        return Ok(None);
    };
    anyhow::ensure!(
        is_external_provider(provider_name.as_deref()),
        "task `{task_id}` is not an external-brain session"
    );
    let turn: usize = conn
        .query_row(
            "SELECT COALESCE(MAX(CAST(json_extract(data,'$.turn') AS INTEGER)), 0)
             FROM agent_task_events WHERE task_id = ?1 AND kind = 'turn/start'",
            [task_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as usize;
    let permission_mode = permission_mode
        .as_deref()
        .and_then(PermissionMode::parse)
        .unwrap_or(PermissionMode::AutoReview);
    Ok(Some(ExternalTaskMeta {
        model,
        status,
        turn,
        permission_mode,
    }))
}

/// Intercepts `agent_service::send_message` whenever the target task is hosted by
/// an external brain (`provider_name = "external"`). Used identically by user
/// follow-ups (`POST /agent/tasks/{id}/messages`) and Observer Goal auto-dispatch
/// (`observer_daemon::on_task_turn_finished` -> `dispatch_internal_turn`).
pub(crate) async fn handle_external_send_message(
    state: AgentServiceState,
    task_id: String,
    request: ContinueTaskRequest,
) -> (StatusCode, Value) {
    let mut state = state.with_latest_config().await;
    if state.plugin_cancel.is_cancelled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error": "agent task plugin is stopped"}),
        );
    }
    let prompt = if request.prompt.trim().is_empty() {
        request
            .content
            .iter()
            .filter(|p| p["type"] == "text")
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        request.prompt.trim().to_owned()
    };
    if prompt.is_empty() && request.content.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error": "prompt must not be empty"}),
        );
    }
    let attachment_policy = match crate::media::attachments::policy(&state, &task_id) {
        Ok(p) => p,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, json!({"error": e.to_string()}));
        }
    };

    let source = if request
        .request_id
        .as_deref()
        .is_some_and(|id| id.starts_with("kernel-obs-goal-"))
    {
        "observer_goal"
    } else if request
        .request_id
        .as_deref()
        .is_some_and(|id| id.starts_with("kernel-"))
    {
        "system"
    } else {
        "user"
    };

    let root = state.workspace.root().to_path_buf();
    let tid = task_id.clone();
    let req_prompt = prompt.clone();
    let req_content = request.content.clone();
    let req_id = request.request_id.clone();
    let req_perm = request.permission_mode;
    let title = if prompt.is_empty() {
        "附件消息".to_owned()
    } else {
        prompt.clone()
    };

    enum LoadResult {
        AlreadyAccepted,
        InvalidAttachment(String),
        NotFound,
        Busy,
        Ready {
            model: String,
            permission_mode: PermissionMode,
            turn: usize,
        },
    }

    let loaded = tokio::task::spawn_blocking(move || -> anyhow::Result<LoadResult> {
        let mut conn = open_db(&root)?;
        ensure_inbox_schema(&conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(request_id) = &req_id {
            match crate::media::attachments::already(
                &tx,
                &tid,
                request_id,
                &req_prompt,
                &req_content,
            ) {
                Ok(true) => return Ok(LoadResult::AlreadyAccepted),
                Ok(false) => {}
                Err(e) => return Ok(LoadResult::InvalidAttachment(e.to_string())),
            }
        }
        let row: Option<(String, String, Option<String>)> = tx
            .query_row(
                "SELECT model, status, permission_mode FROM agent_tasks WHERE id = ?1",
                [&tid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((model, status, saved_perm)) = row else {
            return Ok(LoadResult::NotFound);
        };
        if !matches!(
            status.as_str(),
            "draft" | "completed" | "failed" | "cancelled" | "max_steps" | "interrupted"
        ) {
            return Ok(LoadResult::Busy);
        }
        let last_event_turn: usize = tx
            .query_row(
                "SELECT COALESCE(MAX(CAST(json_extract(data,'$.turn') AS INTEGER)), 0)
                 FROM agent_task_events WHERE task_id = ?1",
                [&tid],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;
        let turn = crate::media::attachments::next_turn(&tx, &tid, last_event_turn)?;
        let permission_mode = req_perm
            .or_else(|| saved_perm.as_deref().and_then(PermissionMode::parse))
            .unwrap_or(PermissionMode::AutoReview);
        if let Err(e) = crate::media::attachments::admit(
            &tx,
            &root,
            &tid,
            turn,
            &req_prompt,
            &req_content,
            req_id.as_deref(),
            attachment_policy.as_deref(),
        ) {
            return Ok(LoadResult::InvalidAttachment(e.to_string()));
        }
        let changed = tx.execute(
            "UPDATE agent_tasks
             SET status = 'running', updated_at = ?2,
                 prompt = CASE WHEN prompt = '' THEN ?4 ELSE prompt END,
                 permission_mode = ?5
             WHERE id = ?1 AND status = ?3",
            params![tid, now(), status, title, permission_mode.as_str()],
        )?;
        if changed == 0 {
            return Ok(LoadResult::Busy);
        }
        enqueue_inbox_tx(
            &tx,
            &tid,
            "turn",
            source,
            turn,
            &req_prompt,
            req_id.as_deref(),
        )?;
        tx.commit()?;
        Ok(LoadResult::Ready {
            model,
            permission_mode,
            turn,
        })
    })
    .await;

    let (model, permission_mode, turn) = match loaded {
        Ok(Ok(LoadResult::AlreadyAccepted)) => {
            return (
                StatusCode::ACCEPTED,
                json!({"task_id": task_id, "already_accepted": true, "external": true}),
            );
        }
        Ok(Ok(LoadResult::InvalidAttachment(err))) => {
            return (StatusCode::BAD_REQUEST, json!({"error": err}));
        }
        Ok(Ok(LoadResult::NotFound)) => {
            return (StatusCode::NOT_FOUND, json!({"error": "task not found"}));
        }
        Ok(Ok(LoadResult::Busy)) => {
            return (
                StatusCode::CONFLICT,
                json!({"error": "task is still running"}),
            );
        }
        Ok(Ok(LoadResult::Ready {
            model,
            permission_mode,
            turn,
        })) => (model, permission_mode, turn),
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": "could not prepare external turn"}),
            );
        }
    };

    state.permission_mode = permission_mode;
    let cancel = state.plugin_cancel.child_token();
    if let Err(err) = crate::runtime::single_agent::external_driver::begin_turn(
        &state,
        &task_id,
        &model,
        prompt,
        turn,
        &cancel,
    )
    .await
    {
        tracing::error!(task_id = %task_id, error = %err, "failed to initialize external turn VM");
        let _ = super::finish(&state, &task_id, "failed").await;
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": format!("failed to initialize external turn: {err:#}")}),
        );
    }

    notify_external_task(&task_id);
    (
        StatusCode::ACCEPTED,
        json!({
            "task_id": task_id,
            "status": "running",
            "turn": turn,
            "external": true,
            "source": source,
        }),
    )
}

#[derive(Debug, Default, Deserialize)]
pub struct CreateExternalSessionRequest {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<PermissionMode>,
    #[serde(default)]
    pub observer_goal: Option<String>,
    #[serde(default)]
    pub observer_max_auto_turns: Option<i64>,
}

pub async fn create_external_session(
    State(state): State<AgentServiceState>,
    Json(input): Json<CreateExternalSessionRequest>,
) -> impl IntoResponse {
    let mut state = state.with_latest_config().await;
    if state.plugin_cancel.is_cancelled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "agent task plugin is stopped"})),
        );
    }
    let root = state.workspace.root().to_path_buf();
    let kind = match input.kind.as_deref() {
        Some("chat") => "chat",
        _ => "code",
    };
    let selected_workspace = match input.workspace.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(path) => match std::fs::canonicalize(path) {
            Ok(p) if p.is_dir() => crate::tools::file_edit::strip_verbatim_prefix(&p),
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": "workspace directory does not exist"})),
                );
            }
        },
        None if kind == "chat" => match crate::context::session_browser::chat_assets_dir(&root) {
            Ok(dir) => dir,
            Err(err) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": format!("could not prepare chat assets dir: {err:#}")})),
                );
            }
        },
        None => root.clone(),
    };
    let model = input
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Antigravity")
        .to_owned();
    let permission_mode = input.permission_mode.unwrap_or(PermissionMode::AutoReview);
    let prompt = input.prompt.trim().to_owned();
    let title = input
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let initial_status = if prompt.is_empty() { "completed" } else { "running" };
    let task_id = format!("task_{}", uuid_like());
    let ws_display = selected_workspace.to_string_lossy().replace('\\', "/");

    let insert_id = task_id.clone();
    let insert_model = model.clone();
    let insert_prompt = prompt.clone();
    let insert_title = title.clone();
    let insert_root = root.clone();
    let insert_ws = selected_workspace.to_string_lossy().into_owned();
    let goal_text = input
        .observer_goal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let goal_max = input.observer_max_auto_turns;

    let db_res = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<Value>> {
        let mut conn = open_db(&insert_root)?;
        ensure_inbox_schema(&conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ts = now();
        tx.execute(
            "INSERT INTO agent_tasks(id, prompt, model, status, created_at, updated_at, provider_name, permission_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)",
            params![
                insert_id,
                insert_prompt,
                insert_model,
                initial_status,
                ts,
                EXTERNAL_PROVIDER_NAME,
                permission_mode.as_str()
            ],
        )?;
        tx.execute(
            "INSERT INTO agent_session_meta(task_id, title, archived, workspace, kind)
             VALUES (?1, ?2, 0, ?3, ?4)",
            params![insert_id, insert_title, insert_ws, kind],
        )?;
        tx.commit()?;
        let goal_state = if let Some(goal) = goal_text {
            let link = crate::server::builtin_plugins::blueprint::observer_daemon::apply_goal_action(
                &insert_root,
                &insert_id,
                "start",
                Some(&goal),
                goal_max,
            )?;
            Some(serde_json::to_value(link.goal)?)
        } else {
            None
        };
        Ok(goal_state)
    })
    .await;

    let observer_goal = match db_res {
        Ok(Ok(g)) => g,
        Ok(Err(err)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("could not create external session: {err:#}")})),
            );
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("external session worker failed: {err}")})),
            );
        }
    };

    if prompt.is_empty() {
        return (
            StatusCode::CREATED,
            Json(json!({
                "task_id": task_id,
                "status": "completed",
                "turn": 0,
                "provider": EXTERNAL_PROVIDER_NAME,
                "model": model,
                "workspace": ws_display,
                "permission_mode": permission_mode.as_str(),
                "observer_goal": observer_goal,
            })),
        );
    }

    state.permission_mode = permission_mode;
    let cancel = state.plugin_cancel.child_token();
    match crate::runtime::single_agent::external_driver::begin_turn(
        &state,
        &task_id,
        &model,
        prompt,
        1,
        &cancel,
    )
    .await
    {
        Ok(started) => (
            StatusCode::CREATED,
            Json(json!({
                "task_id": task_id,
                "status": "running",
                "turn": started.turn,
                "provider": EXTERNAL_PROVIDER_NAME,
                "model": model,
                "workspace": ws_display,
                "permission_mode": permission_mode.as_str(),
                "libraries": started.libraries,
                "turn_context": started.turn_context,
                "declarations_overview": started.declarations_overview,
                "observer_goal": observer_goal,
            })),
        ),
        Err(err) => {
            let _ = super::finish(&state, &task_id, "failed").await;
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("failed to begin external turn 1: {err:#}")})),
            )
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct ExternalContractsQuery {
    #[serde(default)]
    pub libraries: Option<String>,
    #[serde(default)]
    pub methods: Option<String>,
    #[serde(default)]
    pub overview: Option<bool>,
}

pub async fn external_contracts(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Query(query): Query<ExternalContractsQuery>,
) -> impl IntoResponse {
    let mut state = state.with_latest_config().await;
    let root = state.workspace.root().to_path_buf();
    let tid = task_id.clone();
    let meta = match tokio::task::spawn_blocking(move || load_external_task_meta(&root, &tid)).await
    {
        Ok(Ok(Some(m))) => m,
        Ok(Ok(None)) => {
            return (StatusCode::NOT_FOUND, Json(json!({"error": "task not found"})));
        }
        Ok(Err(err)) => {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": err.to_string()})));
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err.to_string()})),
            );
        }
    };
    state.permission_mode = meta.permission_mode;

    let mut args = json!({});
    if let Some(libs) = query.libraries.as_deref() {
        let list: Vec<String> = libs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if !list.is_empty() {
            args["libraries"] = json!(list);
        }
    }
    if let Some(methods) = query.methods.as_deref() {
        let list: Vec<String> = methods
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if !list.is_empty() {
            args["methods"] = json!(list);
        }
    }
    if let Some(overview) = query.overview {
        args["overview"] = json!(overview);
    }

    let cancel = state.plugin_cancel.child_token();
    match crate::runtime::single_agent::external_driver::read_contracts(
        &state,
        &task_id,
        &meta.model,
        meta.turn.max(1),
        &args,
        &cancel,
    )
    .await
    {
        Ok((value, is_error)) => {
            let status = if is_error {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::OK
            };
            (status, Json(value))
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("{err:#}")})),
        ),
    }
}

#[derive(Debug, Deserialize)]
pub struct ExternalRunJsRequest {
    pub code: String,
    #[serde(default)]
    pub buffers: BTreeMap<String, String>,
    #[serde(default)]
    pub progress_note: Option<String>,
}

pub async fn external_run_js(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Json(input): Json<ExternalRunJsRequest>,
) -> impl IntoResponse {
    let mut state = state.with_latest_config().await;
    if state.plugin_cancel.is_cancelled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "agent task plugin is stopped"})),
        );
    }
    let root = state.workspace.root().to_path_buf();
    let tid = task_id.clone();
    let meta = match tokio::task::spawn_blocking(move || load_external_task_meta(&root, &tid)).await
    {
        Ok(Ok(Some(m))) => m,
        Ok(Ok(None)) => {
            return (StatusCode::NOT_FOUND, Json(json!({"error": "task not found"})));
        }
        Ok(Err(err)) => {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": err.to_string()})));
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err.to_string()})),
            );
        }
    };
    if meta.status != "running" || meta.turn == 0 {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "external session has no active running turn; wait for or start a turn first"})),
        );
    }

    state.permission_mode = meta.permission_mode;
    let cancel = state.plugin_cancel.child_token();
    let run_id = uuid_like();
    let active = ActiveTask::new(run_id.clone(), cancel.clone());
    struct ActiveRunCleanup {
        cancellations: Arc<tokio::sync::Mutex<HashMap<String, ActiveTask>>>,
        task_id: String,
        run_id: String,
        cancel: tokio_util::sync::CancellationToken,
    }
    impl Drop for ActiveRunCleanup {
        fn drop(&mut self) {
            self.cancel.cancel();
            let cancellations = self.cancellations.clone();
            let task_id = self.task_id.clone();
            let run_id = self.run_id.clone();
            if let Ok(mut guard) = cancellations.try_lock() {
                if guard.get(&task_id).is_some_and(|e| e.run_id == run_id)
                    && let Some(entry) = guard.remove(&task_id)
                {
                    entry.finished.cancel();
                }
            } else {
                tokio::spawn(async move {
                    let mut guard = cancellations.lock().await;
                    if guard.get(&task_id).is_some_and(|e| e.run_id == run_id)
                        && let Some(entry) = guard.remove(&task_id)
                    {
                        entry.finished.cancel();
                    }
                });
            }
        }
    }

    {
        let mut guard = state.cancellations.lock().await;
        if guard.contains_key(&task_id) {
            return (
                StatusCode::CONFLICT,
                Json(json!({"error": "another run_js step is already executing on this session"})),
            );
        }
        guard.insert(task_id.clone(), active.clone());
    }
    let _cleanup = ActiveRunCleanup {
        cancellations: state.cancellations.clone(),
        task_id: task_id.clone(),
        run_id: run_id.clone(),
        cancel: cancel.clone(),
    };

    let result = crate::runtime::single_agent::external_driver::run_js(
        &state,
        &task_id,
        &meta.model,
        meta.turn,
        input.code,
        input.buffers,
        input.progress_note,
        &cancel,
    )
    .await;
    drop(_cleanup);

    match result {
        Ok(outcome) => {
            if outcome.turn_finished {
                let _ = cleanup_finished_task_data(state.workspace.root(), &task_id).await;
                crate::server::builtin_plugins::blueprint::archivist::on_main_turn_finished(
                    state.clone(),
                    task_id.clone(),
                );
                crate::server::builtin_plugins::blueprint::observer_daemon::on_task_turn_finished(
                    state.clone(),
                    task_id.clone(),
                );
            }
            (StatusCode::OK, Json(json!(outcome)))
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("{err:#}")})),
        ),
    }
}

#[derive(Debug, Deserialize)]
pub struct ExternalFinishTurnRequest {
    pub reply: String,
    #[serde(default)]
    pub force: bool,
    #[serde(default = "default_true")]
    pub trigger_archivist: bool,
    #[serde(default = "default_true")]
    pub trigger_observer: bool,
}

fn default_true() -> bool {
    true
}

pub async fn external_finish_turn(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Json(input): Json<ExternalFinishTurnRequest>,
) -> impl IntoResponse {
    let mut state = state.with_latest_config().await;
    let root = state.workspace.root().to_path_buf();
    let tid = task_id.clone();
    let meta = match tokio::task::spawn_blocking(move || load_external_task_meta(&root, &tid)).await
    {
        Ok(Ok(Some(m))) => m,
        Ok(Ok(None)) => {
            return (StatusCode::NOT_FOUND, Json(json!({"error": "task not found"})));
        }
        Ok(Err(err)) => {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": err.to_string()})));
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err.to_string()})),
            );
        }
    };
    if meta.status != "running" || meta.turn == 0 {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "external session is not in an active running turn"})),
        );
    }

    state.permission_mode = meta.permission_mode;
    let cancel = state.plugin_cancel.child_token();
    let outcome = match crate::runtime::single_agent::external_driver::finish_turn(
        &state,
        &task_id,
        &meta.model,
        meta.turn,
        input.reply,
        input.force,
        &cancel,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("{err:#}")})),
            );
        }
    };

    if outcome.status == "completed" {
        if let Some(entry) = state.cancellations.lock().await.remove(&task_id) {
            entry.token.cancel();
            entry.finished.cancel();
        }
        let _ = cleanup_finished_task_data(state.workspace.root(), &task_id).await;
        if input.trigger_archivist {
            crate::server::builtin_plugins::blueprint::archivist::on_main_turn_finished(
                state.clone(),
                task_id.clone(),
            );
        }
        if input.trigger_observer {
            crate::server::builtin_plugins::blueprint::observer_daemon::on_task_turn_finished(
                state.clone(),
                task_id.clone(),
            );
        }
    }

    (
        StatusCode::OK,
        Json(json!({
            "task_id": task_id,
            "turn": outcome.turn,
            "status": outcome.status,
            "pending_interjections": outcome.pending_interjections,
            "archivist_triggered": outcome.status == "completed" && input.trigger_archivist,
            "observer_triggered": outcome.status == "completed" && input.trigger_observer,
        })),
    )
}

#[derive(Debug, Default, Deserialize)]
pub struct ExternalInboxQuery {
    #[serde(default)]
    pub wait_seconds: Option<u64>,
    #[serde(default)]
    pub consume: Option<bool>,
    #[serde(default)]
    pub after_observer_seq: Option<i64>,
}

#[derive(Debug, Serialize)]
struct InboxItem {
    id: i64,
    kind: String,
    source: String,
    turn: usize,
    prompt: String,
    request_id: Option<String>,
    created_at: i64,
}

#[derive(Debug, Serialize)]
struct PendingInterjection {
    seq: i64,
    text: String,
}

#[derive(Debug, Serialize)]
struct InboxSnapshot {
    task_id: String,
    task_status: String,
    turn: usize,
    items: Vec<InboxItem>,
    interjections: Vec<PendingInterjection>,
    observer: Value,
    has_new_observer_update: bool,
}

fn read_inbox_snapshot(
    root: &StdPath,
    task_id: &str,
    consume: bool,
    after_observer_seq: Option<i64>,
) -> anyhow::Result<Option<InboxSnapshot>> {
    let mut conn = open_db(root)?;
    ensure_inbox_schema(&conn)?;
    crate::context::interjections::schema(&conn)?;
    let _ = crate::server::builtin_plugins::blueprint::observer_daemon::ensure_schema(&conn);

    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT status, provider_name FROM agent_tasks WHERE id = ?1",
            [task_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((task_status, provider_name)) = row else {
        return Ok(None);
    };
    anyhow::ensure!(
        is_external_provider(provider_name.as_deref()),
        "task `{task_id}` is not an external-brain session"
    );

    let turn: usize = conn
        .query_row(
            "SELECT COALESCE(MAX(CAST(json_extract(data,'$.turn') AS INTEGER)), 0)
             FROM agent_task_events WHERE task_id = ?1 AND kind = 'turn/start'",
            [task_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as usize;

    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let items: Vec<InboxItem> = {
        let mut stmt = tx.prepare(
            "SELECT id, kind, source, turn, prompt, request_id, created_at
             FROM agent_external_inbox
             WHERE task_id = ?1 AND consumed_at IS NULL
             ORDER BY id ASC",
        )?;
        stmt.query_map([task_id], |r| {
            Ok(InboxItem {
                id: r.get(0)?,
                kind: r.get(1)?,
                source: r.get(2)?,
                turn: r.get::<_, i64>(3)?.max(0) as usize,
                prompt: r.get(4)?,
                request_id: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if consume && !items.is_empty() {
        let ts = now();
        for item in &items {
            tx.execute(
                "UPDATE agent_external_inbox SET consumed_at = ?2 WHERE id = ?1",
                params![item.id, ts],
            )?;
        }
    }
    let interjections: Vec<PendingInterjection> = {
        let mut stmt = tx.prepare(
            "SELECT seq, text FROM agent_interjections
             WHERE task_id = ?1 AND delivered = 0 ORDER BY seq ASC",
        )?;
        stmt.query_map([task_id], |r| {
            Ok(PendingInterjection {
                seq: r.get(0)?,
                text: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.commit()?;

    let link = crate::server::builtin_plugins::blueprint::observer_daemon::load_link(root, task_id)
        .unwrap_or_default();
    let (observer_status, observer_latest_reply, observer_latest_seq) =
        if let Some(obs_id) = link.observer_task_id.as_deref() {
            let status: Option<String> = conn
                .query_row(
                    "SELECT status FROM agent_tasks WHERE id = ?1",
                    [obs_id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let reply_row: Option<(i64, String)> = conn
                .query_row(
                    "SELECT seq, COALESCE(json_extract(data,'$.message.content'),'')
                     FROM agent_task_events
                     WHERE task_id = ?1 AND kind = 'assistant/message'
                     ORDER BY seq DESC LIMIT 1",
                    [obs_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match reply_row {
                Some((seq, text)) => (status, Some(text), seq),
                None => (status, None, 0),
            }
        } else {
            (None, None, 0)
        };

    let post_turn_pending = link
        .observer_task_id
        .as_deref()
        .is_some_and(crate::server::builtin_plugins::blueprint::observer_daemon::is_observer_post_turn_pending);
    let observer_settled = !post_turn_pending
        && match observer_status.as_deref() {
            Some("running") => false,
            Some("completed") => {
                observer_latest_seq <= 0 || link.last_applied_seq >= observer_latest_seq
            }
            _ => true,
        };
    let has_new_observer_update = after_observer_seq
        .is_some_and(|after| observer_latest_seq > after && observer_settled);

    let observer = json!({
        "observer_task_id": link.observer_task_id,
        "observer_status": observer_status,
        "observer_latest_seq": observer_latest_seq,
        "observer_latest_reply": observer_latest_reply,
        "last_inspected_seq": link.last_inspected_seq,
        "last_applied_seq": link.last_applied_seq,
        "post_turn_pending": post_turn_pending,
        "goal": link.goal,
        "latest_suggestion": link.latest_suggestion,
    });

    Ok(Some(InboxSnapshot {
        task_id: task_id.to_owned(),
        task_status,
        turn,
        items,
        interjections,
        observer,
        has_new_observer_update,
    }))
}

pub async fn external_poll_inbox(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Query(query): Query<ExternalInboxQuery>,
) -> impl IntoResponse {
    let wait_seconds = query.wait_seconds.unwrap_or(0).min(180);
    let consume = query.consume.unwrap_or(true);
    let after_obs_seq = query.after_observer_seq;
    let deadline = Instant::now() + Duration::from_secs(wait_seconds);
    let notifier = task_notifier(&task_id);

    loop {
        let notified = notifier.notified();
        let root = state.workspace.root().to_path_buf();
        let tid = task_id.clone();
        let snap = match tokio::task::spawn_blocking(move || {
            read_inbox_snapshot(&root, &tid, consume, after_obs_seq)
        })
        .await
        {
            Ok(Ok(Some(s))) => s,
            Ok(Ok(None)) => {
                return (StatusCode::NOT_FOUND, Json(json!({"error": "task not found"})));
            }
            Ok(Err(err)) => {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": err.to_string()})));
            }
            Err(err) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": err.to_string()})),
                );
            }
        };

        let ready = !snap.items.is_empty()
            || !snap.interjections.is_empty()
            || snap.has_new_observer_update;
        let now_instant = Instant::now();
        if ready || now_instant >= deadline || state.plugin_cancel.is_cancelled() {
            return (
                StatusCode::OK,
                Json(json!({
                    "task_id": snap.task_id,
                    "status": snap.task_status,
                    "turn": snap.turn,
                    "items": snap.items,
                    "interjections": snap.interjections,
                    "observer": snap.observer,
                    "has_new_observer_update": snap.has_new_observer_update,
                    "timed_out": !ready && wait_seconds > 0,
                })),
            );
        }

        let remaining = deadline.saturating_duration_since(now_instant);
        let sleep_slice = remaining.min(Duration::from_millis(1000));
        tokio::select! {
            _ = notified => {}
            _ = tokio::time::sleep(sleep_slice) => {}
            _ = state.plugin_cancel.cancelled() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::agent_service::{AgentServiceState, ContinueTaskRequest, PermissionMode};
    use crate::tools::Workspace;
    use tempfile::TempDir;
    use tokio_util::sync::CancellationToken;

    fn test_state(root: &StdPath) -> AgentServiceState {
        AgentServiceState {
            workspace: Arc::new(Workspace::new(root.to_path_buf()).unwrap()),
            model_client: reqwest::Client::new(),
            model_request_slots: Arc::new(tokio::sync::Semaphore::new(3)),
            provider_url: String::new(), // Deliberately empty: external sessions must need zero LLM config.
            api_key: String::new(),
            provider_name: String::new(),
            provider_routes: HashMap::new(),
            default_model: String::new(),
            model_map: HashMap::new(),
            reasoning_effort: None,
            fast_mode: false,
            permission_mode: PermissionMode::AutoReview,
            visual: Default::default(),
            visual_tool_settings: Default::default(),
            image_generation_settings: Default::default(),
            delegate_agent_settings: Default::default(),
            blueprint_archivist_settings: Default::default(),
            blueprint_archivist_mode: "off".into(),
            config: None,
            config_path: None,
            tool_catalog: None,
            plugin_cancel: CancellationToken::new(),
            cancellations: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }

    #[tokio::test]
    async fn external_session_runs_js_finishes_turn_and_receives_bidirectional_inbox_without_llm() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("hello.txt"), "hello external vm\n").unwrap();
        let state = test_state(dir.path());

        // 1. Open external session with turn 1 (even with ZERO QuickAgent LLM configured).
        let resp = create_external_session(
            State(state.clone()),
            Json(CreateExternalSessionRequest {
                workspace: Some(dir.path().to_string_lossy().into_owned()),
                prompt: "Inspect hello.txt via JS VM".into(),
                model: Some("Antigravity".into()),
                permission_mode: Some(PermissionMode::AutoReview),
                ..Default::default()
            }),
        )
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let opened: Value = serde_json::from_slice(&body_bytes).unwrap();
        let task_id = opened["task_id"].as_str().unwrap().to_owned();
        assert_eq!(opened["turn"], 1);
        assert_eq!(opened["provider"], "external");
        assert!(opened["libraries"].as_array().unwrap().iter().any(|l| l == "io"));

        // 2. Execute incremental JS inside the live per-turn Rust JS VM using `io.read`.
        let js_resp = external_run_js(
            State(state.clone()),
            Path(task_id.clone()),
            Json(ExternalRunJsRequest {
                code: r#"const f = io.read({ path: "hello.txt" }); const first = f.head(1); first;"#.into(),
                buffers: BTreeMap::new(),
                progress_note: Some("Reading hello.txt".into()),
            }),
        )
        .await
        .into_response();
        assert_eq!(js_resp.status(), StatusCode::OK);
        let js_bytes = axum::body::to_bytes(js_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let js_out: Value = serde_json::from_slice(&js_bytes).unwrap();
        assert_eq!(js_out["is_error"], false);
        assert!(
            js_out["output"]
                .as_str()
                .unwrap_or_default()
                .contains("hello external vm"),
            "unexpected JS output: {js_out}"
        );

        // 3. Finish turn 1 (archivist/observer hooks disabled in unit test since no LLM configured).
        let fin_resp = external_finish_turn(
            State(state.clone()),
            Path(task_id.clone()),
            Json(ExternalFinishTurnRequest {
                reply: "Confirmed hello.txt contains `hello external vm`.".into(),
                force: false,
                trigger_archivist: false,
                trigger_observer: false,
            }),
        )
        .await
        .into_response();
        assert_eq!(fin_resp.status(), StatusCode::OK);

        // 4. Simulate Observer Goal auto-dispatching turn 2 via `send_message`!
        let (status, dispatched) = crate::server::agent_service::send_message(
            state.clone(),
            task_id.clone(),
            ContinueTaskRequest {
                program_resource: None,
                prompt: "请再检查一下第二行并补充测试".into(),
                content: Vec::new(),
                request_id: Some("kernel-obs-goal-test-1".into()),
                model: None,
                provider: None,
                reasoning_effort: None,
                fast_mode: None,
                permission_mode: None,
            },
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "dispatch failed: {dispatched}");
        assert_eq!(dispatched["turn"], 2);
        assert_eq!(dispatched["external"], true);
        assert_eq!(dispatched["source"], "observer_goal");

        // 5. External brain polls inbox and receives Observer Goal's turn 2 command cleanly.
        let inbox_resp = external_poll_inbox(
            State(state.clone()),
            Path(task_id.clone()),
            Query(ExternalInboxQuery {
                wait_seconds: Some(0),
                consume: Some(true),
                after_observer_seq: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(inbox_resp.status(), StatusCode::OK);
        let inbox_bytes = axum::body::to_bytes(inbox_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let inbox: Value = serde_json::from_slice(&inbox_bytes).unwrap();
        assert_eq!(inbox["turn"], 2);
        assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
        assert_eq!(inbox["items"][0]["source"], "observer_goal");
        assert_eq!(inbox["items"][0]["prompt"], "请再检查一下第二行并补充测试");

        // 6. Verify turn 2 already has a fresh live VM ready for `run_js`!
        let js2_resp = external_run_js(
            State(state.clone()),
            Path(task_id.clone()),
            Json(ExternalRunJsRequest {
                code: "const x = 40 + 2; x;".into(),
                buffers: BTreeMap::new(),
                progress_note: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(js2_resp.status(), StatusCode::OK);
        let js2_bytes = axum::body::to_bytes(js2_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let js2_out: Value = serde_json::from_slice(&js2_bytes).unwrap();
        assert!(js2_out["output"].as_str().unwrap_or_default().contains("42"));

        // 7. Mid-turn interjection surfaces in inbox and pauses finish_turn(force=false).
        crate::context::interjections::submit(dir.path(), &task_id, "顺便检查下边界条件").unwrap();
        let fin2_resp = external_finish_turn(
            State(state.clone()),
            Path(task_id.clone()),
            Json(ExternalFinishTurnRequest {
                reply: "准备结束".into(),
                force: false,
                trigger_archivist: false,
                trigger_observer: false,
            }),
        )
        .await
        .into_response();
        assert_eq!(fin2_resp.status(), StatusCode::OK);
        let fin2_bytes = axum::body::to_bytes(fin2_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let fin2: Value = serde_json::from_slice(&fin2_bytes).unwrap();
        assert_eq!(fin2["status"], "interjected");
        assert!(
            fin2["pending_interjections"][0]
                .as_str()
                .unwrap_or_default()
                .contains("顺便检查下边界条件")
        );

        // 8. Contracts endpoint returns real `.d.ts` declarations for `io`.
        let c_resp = external_contracts(
            State(state.clone()),
            Path(task_id.clone()),
            Query(ExternalContractsQuery {
                libraries: Some("io".into()),
                methods: None,
                overview: Some(false),
            }),
        )
        .await
        .into_response();
        assert_eq!(c_resp.status(), StatusCode::OK);
        let c_bytes = axum::body::to_bytes(c_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let contracts: Value = serde_json::from_slice(&c_bytes).unwrap();
        assert!(
            contracts["declarations"]
                .as_str()
                .unwrap_or_default()
                .contains("declare namespace io")
        );
    }

    #[tokio::test]
    async fn external_inbox_waits_for_observer_post_turn_before_signaling_update() {
        let dir = TempDir::new().unwrap();
        let state = test_state(dir.path());
        let create_resp = create_external_session(
            State(state.clone()),
            Json(CreateExternalSessionRequest {
                workspace: Some(dir.path().to_string_lossy().into_owned()),
                prompt: "initial task".into(),
                title: Some("Wakeup Race Test".into()),
                kind: Some("code".into()),
                model: None,
                permission_mode: Some(PermissionMode::FullAccess),
                observer_goal: Some("complete goal".into()),
                observer_max_auto_turns: Some(5),
            }),
        )
        .await
        .into_response();
        assert_eq!(create_resp.status(), StatusCode::CREATED);
        let body = axum::body::to_bytes(create_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let created: Value = serde_json::from_slice(&body).unwrap();
        let task_id = created["task_id"].as_str().unwrap().to_owned();

        // Simulate a linked observer task whose LLM turn just finished (status='completed' +
        // assistant/message seq=10), BEFORE `handle_observer_turn_finished_sync` has persisted
        // `last_applied_seq` and dispatched the next turn.
        let obs_id = "task_obs_race_1";
        {
            let conn = open_db(dir.path()).unwrap();
            let ts = now();
            conn.execute(
                "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,provider_name)
                 VALUES (?1,'inspect','deepseek','completed',?2,?2,'deepseek')",
                params![obs_id, ts],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data)
                 VALUES (?1, 10, ?3, 'assistant/message', ?2)",
                params![
                    obs_id,
                    json!({"message":{"content":"```json\n{\"should_interject\":true,\"action\":\"goal_done\",\"severity\":\"info\",\"title\":\"ok\",\"reason\":\"all green\",\"interject\":\"\"}\n```"}}).to_string(),
                    ts
                ],
            )
            .unwrap();
            conn.execute(
                "UPDATE blueprint_observer_links SET observer_task_id = ?2, last_applied_seq = 0 WHERE watched_task_id = ?1",
                params![task_id, obs_id],
            )
            .unwrap();
        }

        // Before post-turn sync runs, `has_new_observer_update` MUST stay false so
        // `external_poll_inbox` does not wake prematurely with empty items.
        let snap_before = read_inbox_snapshot(dir.path(), &task_id, false, Some(5))
            .unwrap()
            .unwrap();
        assert!(!snap_before.has_new_observer_update);

        // Once post-turn sync completes, `last_applied_seq` advances to 10 and snapshot wakes cleanly.
        crate::server::builtin_plugins::blueprint::observer_daemon::handle_observer_turn_finished_sync(
            dir.path(),
            obs_id,
            &task_id,
        )
        .unwrap();
        let snap_after = read_inbox_snapshot(dir.path(), &task_id, false, Some(5))
            .unwrap()
            .unwrap();
        assert!(snap_after.has_new_observer_update);
        assert_eq!(snap_after.observer["last_applied_seq"], json!(10));
        assert_eq!(snap_after.observer["goal"]["status"], json!("done"));
    }
}

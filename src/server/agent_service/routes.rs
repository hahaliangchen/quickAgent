//! HTTP/SSE handlers and task lifecycle entry points.

use super::{
    ActiveTask, AgentProviderRoute, AgentServiceState, ContinueTaskRequest,
    CreateTaskRequest, DraftSessionInput, FileQuery, GetEventsQuery, ListTasksQuery, PermissionMode,
    StreamEventsQuery, UpdateTaskRequest, db::cleanup_finished_task_data, emit, finish, now,
    open_db, save_permission_mode, uuid_like,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures::{StreamExt, stream};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};
use tokio_util::sync::CancellationToken;

async fn clear_active_task(state: &AgentServiceState, task_id: &str, run_id: &str) {
    let removed = {
        let mut active = state.cancellations.lock().await;
        if active
            .get(task_id)
            .is_some_and(|entry| entry.run_id == run_id)
        {
            active.remove(task_id)
        } else {
            None
        }
    };
    if let Some(entry) = removed {
        entry.finished.cancel();
    }
}

fn task_provider_name(
    routes: &HashMap<String, AgentProviderRoute>,
    default_name: &str,
    saved_name: Option<&str>,
    model: &str,
) -> Option<String> {
    if routes.is_empty() {
        return Some(default_name.to_owned());
    }
    if let Some(name) = saved_name.filter(|name| !name.is_empty()) {
        return routes
            .get(name)
            .filter(|route| route.models.contains_key(model))
            .map(|_| name.to_owned());
    }
    if routes
        .get(default_name)
        .is_some_and(|route| route.models.contains_key(model))
    {
        return Some(default_name.to_owned());
    }
    let mut matches = routes
        .iter()
        .filter(|(_, route)| route.models.contains_key(model));
    let name = matches.next()?.0.clone();
    matches.next().is_none().then_some(name)
}

pub async fn create_draft_task(
    State(state): State<AgentServiceState>,
    input: Option<Json<DraftSessionInput>>,
) -> impl IntoResponse {
    let (status, body) = create_draft_session(state, input.map(|Json(i)| i).unwrap_or_default()).await;
    (status, Json(body)).into_response()
}

pub(crate) async fn create_draft_session(
    state: AgentServiceState,
    input: DraftSessionInput,
) -> (StatusCode, Value) {
    let state = state.with_latest_config().await;
    if state.plugin_cancel.is_cancelled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error":"agent task plugin is stopped"}),
        );
    }
    let task_id = format!("task_{}", uuid_like());
    let root = state.workspace.root().to_path_buf();
    let kind = match input.kind.as_deref() {
        Some("chat") => "chat",
        Some("observer") => "observer",
        Some("blueprint") => "blueprint",
        _ => "code",
    };
    let watched_task_id = input
        .watched_task_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let archived = i32::from(matches!(kind, "observer" | "blueprint"));
    let selected_workspace = match input.workspace {
        Some(path) => match std::fs::canonicalize(path) {
            Ok(path) if path.is_dir() => crate::tools::file_edit::strip_verbatim_prefix(&path),
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    json!({"error":"项目目录不存在"}),
                );
            }
        },
        None if kind == "chat" => match crate::context::session_browser::chat_assets_dir(&root) {
            Ok(dir) => dir,
            Err(error) => {
                tracing::error!(%error, "could not prepare chat assets folder");
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({"error": format!("could not prepare chat assets folder: {error:#}")}),
                );
            }
        },
        None => root.clone(),
    };
    let initial_app = input
        .initial_app
        .as_deref()
        .and_then(crate::context::session_browser::normalize_app_slot)
        .map(str::to_owned);
    let model = state.default_model.clone();
    let provider_name = state.provider_name.clone();
    let reasoning_effort = state.reasoning_effort.clone();
    let fast_mode = state.fast_mode;
    let id = task_id.clone();
    let inserted = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let mut conn = open_db(&root)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ts = now();
        tx.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,provider_name,reasoning_effort,fast_mode) VALUES (?1,'',?2,'draft',?3,?3,?4,?5,?6)",
            params![id, model, ts, provider_name, reasoning_effort, fast_mode],
        )?;
        tx.execute(
            "INSERT INTO agent_session_meta(task_id,archived,workspace,kind,watched_task_id) VALUES (?1,?2,?3,?4,?5)",
            params![id, archived, selected_workspace.to_string_lossy(), kind, watched_task_id],
        )?;
        if let Some(slot) = initial_app {
            tx.execute(
                "INSERT OR IGNORE INTO agent_session_apps(task_id,slot_id,source,added_by,added_at,removed_at) VALUES (?1,?2,'auto','dock',?3,NULL)",
                params![id, slot, ts],
            )?;
        }
        tx.commit()?;
        Ok(())
    }).await;
    match inserted {
        Ok(Ok(())) => (StatusCode::CREATED, json!({"task_id":task_id})),
        Ok(Err(error)) => {
            tracing::error!(%error, "could not create session");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": format!("could not create session: {error:#}")}),
            )
        }
        Err(error) => {
            tracing::error!(%error, "create session worker failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": format!("could not create session: {error}")}),
            )
        }
    }
}

enum ResumeLoad {
    InvalidAttachment(String),
    AlreadyAccepted,
    Ready {
        model: String,
        provider_name: String,
        reasoning_effort: Option<String>,
        fast_mode: bool,
        permission_mode: PermissionMode,
        turn: usize,
    },
    NotFound,
    ChildTask,
    Busy,
    ModelUnavailable,
}

pub async fn create_task(
    State(state): State<AgentServiceState>,
    Json(request): Json<CreateTaskRequest>,
) -> impl IntoResponse {
    let mut state = state.with_latest_config().await;
    state.permission_mode = request.permission_mode;
    if state.plugin_cancel.is_cancelled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"agent task plugin is stopped"})),
        )
            .into_response();
    }
    let prompt = request.prompt.trim().to_owned();
    if prompt.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"prompt must not be empty"})),
        )
            .into_response();
    }
    if state.provider_url.is_empty() || state.default_model.is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"agent model provider is not configured"})),
        )
            .into_response();
    }
    let model = match request.model {
        Some(requested) => match state.model_map.get(&requested).cloned().or_else(|| {
            state
                .model_map
                .values()
                .any(|value| value == &requested)
                .then_some(requested)
        }) {
            Some(model) => model,
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error":"model is not configured"})),
                )
                    .into_response();
            }
        },
        None => state.default_model.clone(),
    };
    let task_id = format!("task_{}", uuid_like());
    let root = state.workspace.root().to_path_buf();
    let provider_name = state.provider_name.clone();
    let reasoning_effort = state.reasoning_effort.clone();
    let fast_mode = state.fast_mode;
    let insert = tokio::task::spawn_blocking({
        let task_id = task_id.clone(); let prompt = prompt.clone(); let model = model.clone();
        let root = root.clone(); move || -> anyhow::Result<()> {
            let conn = open_db(&root)?;
            conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,provider_name,reasoning_effort,fast_mode) VALUES (?1,?2,?3,'running',?4,?4,?5,?6,?7)", params![task_id,prompt,model,now(),provider_name,reasoning_effort,fast_mode])?;
            Ok(())
        }
    }).await;
    if !matches!(insert, Ok(Ok(()))) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"could not create task"})),
        )
            .into_response();
    }
    let cancel = state.plugin_cancel.child_token();
    let run_id = uuid_like();
    let active = ActiveTask::new(run_id.clone(), cancel.clone());
    state
        .cancellations
        .lock()
        .await
        .insert(task_id.clone(), active.clone());
    let runner_state = state.clone();
    let runner_id = task_id.clone();
    spawn_supervised_task(
        runner_state,
        runner_id,
        active,
        model,
        prompt,
        1,
        false,
        None,
    );
    (StatusCode::ACCEPTED, Json(json!({"task_id":task_id,"status":"running","events_url":format!("/agent/tasks/{task_id}/events")}))).into_response()
}

pub async fn workspace_files(
    State(state): State<AgentServiceState>,
    Query(query): Query<FileQuery>,
) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let q = query.q.unwrap_or_default();
    let files =
        tokio::task::spawn_blocking(move || crate::server::composer_catalog::search_files(&root, &q))
            .await
            .unwrap_or_default();
    Json(json!({"files": files})).into_response()
}

pub async fn slash_commands(State(state): State<AgentServiceState>) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let mut commands = serde_json::to_value(
        tokio::task::spawn_blocking(move || crate::server::composer_catalog::slash_commands(&root))
            .await
            .unwrap_or_default(),
    )
    .unwrap_or(json!([]));
    if let Some(catalog) = state.tool_catalog {
        for skill in catalog.packages.skills().as_array().into_iter().flatten() {
            if !commands
                .as_array()
                .unwrap()
                .iter()
                .any(|command| command["name"] == skill["name"])
            {
                commands.as_array_mut().unwrap().push(skill.clone());
            }
        }
    }
    Json(json!({"commands": commands})).into_response()
}

pub async fn continue_task(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Json(request): Json<ContinueTaskRequest>,
) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let tid = task_id.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crate::server::builtin_plugins::blueprint::observer_daemon::pause_goal_on_user_action(
            &root,
            &tid,
            "用户已手动接管主会话，自动代理已暂停。",
        )
    })
    .await;
    let (status, data) = send_message(state, task_id, request).await;
    (status, Json(data)).into_response()
}

pub(crate) async fn send_message(
    state: AgentServiceState,
    task_id: String,
    mut request: ContinueTaskRequest,
) -> (StatusCode, Value) {
    // External-brain sessions (`provider_name = "external"`) never invoke
    // QuickAgent's own LLM provider; route both user follow-ups and Observer
    // Goal auto-dispatches into the bidirectional external inbox + live VM.
    if super::external::is_external_task(state.workspace.root(), &task_id) {
        return super::external::handle_external_send_message(state, task_id, request).await;
    }
    let mut state = state.with_latest_config().await;
    if let Err(error) = crate::model::model_catalog::prepare_turn(&mut state, &task_id, &mut request).await
    {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error":format!("{error:#}")}),
        );
    }
    if state.plugin_cancel.is_cancelled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error":"agent task plugin is stopped"}),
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
            json!({"error":"prompt must not be empty"}),
        );
    }
    if state.provider_url.is_empty() || state.default_model.is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error":"agent model provider is not configured"}),
        );
    }
    let root = state.workspace.root().to_path_buf();
    let read_id = task_id.clone();
    let default_model = state.default_model.clone();
    let default_provider = state.provider_name.clone();
    let default_effort = state.reasoning_effort.clone();
    let default_fast_mode = state.fast_mode;
    let routes = state.provider_routes.clone();
    let title = if prompt.is_empty() {
        "附件消息".to_owned()
    } else {
        prompt.clone()
    };
    let attachment_content = request.content.clone();
    let attachment_prompt = prompt.clone();
    let attachment_request_id = request.request_id.clone();
    let attachment_policy = match crate::media::attachments::policy(&state, &task_id) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                json!({"error":e.to_string()}),
            );
        }
    };
    let req_model = request.model.clone();
    let req_provider = request.provider.clone();
    let req_effort = request.reasoning_effort.clone();
    let req_fast = request.fast_mode;
    let req_permission = request.permission_mode;
    let program_resource = request.program_resource.clone();
    if program_resource.is_some()
        && crate::server::plugin_sessions::owner(state.workspace.root(), &task_id)
            .ok()
            .flatten()
            .is_none()
    {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error":"program resources require a plugin session"}),
        );
    }
    let loaded = tokio::task::spawn_blocking(move || -> anyhow::Result<ResumeLoad> {
        let mut conn = open_db(&root)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(request_id)=&attachment_request_id {
            match crate::media::attachments::already(&tx,&read_id,request_id,&attachment_prompt,&attachment_content) {
                Ok(true)=>return Ok(ResumeLoad::AlreadyAccepted), Ok(false)=>{},
                Err(e)=>return Ok(ResumeLoad::InvalidAttachment(e.to_string())),
            }
        }
        let task: Option<(String, String, Option<String>, Option<String>, Option<String>, i64, Option<String>)> = tx.query_row(
            "SELECT model,status,parent_task_id,provider_name,reasoning_effort,fast_mode,permission_mode FROM agent_tasks WHERE id=?1", [&read_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)),
        ).optional()?;
        let Some((model, status, parent_id, saved_provider, saved_effort, saved_fast_mode, saved_permission)) = task else { return Ok(ResumeLoad::NotFound); };
        if parent_id.is_some() { return Ok(ResumeLoad::ChildTask); }
        if !matches!(status.as_str(), "draft" | "completed" | "failed" | "cancelled" | "max_steps" | "interrupted") {
            return Ok(ResumeLoad::Busy);
        }
        let events = crate::context::session_history::load_events(&tx, &read_id, &Default::default())?
            .into_iter().map(|event| {
                let mut data = event.data()?;
                data["_replay_source"] = crate::context::session_history::event_source(&read_id,event.seq,event.time,&event.kind,&data);
                Ok((event.kind,data))
            }).collect::<anyhow::Result<Vec<_>>>()?;
        // The single-agent runtime restores its durable window itself, including
        // importing legacy records without requiring legacy native tool pairs.
        let last_event_turn = events.iter().filter_map(|(_,data)|data["turn"].as_u64()).max().unwrap_or(0) as usize;
        let turn = crate::media::attachments::next_turn(&tx, &read_id, last_event_turn)?;
        // This chat's own level, chosen in the composer or sent with this message.
        // A chat that never stored one asks first.
        let permission_mode = req_permission
            .or_else(|| saved_permission.as_deref().and_then(PermissionMode::parse))
            .unwrap_or_default();
        let (model, provider_name, reasoning_effort, fast_mode) = if status == "draft" {
            let m = req_model.unwrap_or(default_model);
            let p = req_provider.or(saved_provider).unwrap_or(default_provider);
            let e = req_effort.or(saved_effort).or(default_effort);
            let f = req_fast.unwrap_or_else(|| saved_fast_mode != 0 || default_fast_mode);
            (m, p, e, f)
        } else {
            // Externally imported sessions (e.g. Claude Code / Codex) store `model = ""`
            // until their first QuickAgent turn; fall back to the active default model.
            let unassigned_model = model.trim().is_empty();
            let target_model = req_model
                .filter(|m| !m.trim().is_empty())
                .or_else(|| (!unassigned_model).then_some(model))
                .unwrap_or(default_model);
            let target_provider = req_provider
                .filter(|p| !p.trim().is_empty())
                .or_else(|| saved_provider.filter(|p| !p.trim().is_empty()));
            let Some(provider_name) = task_provider_name(&routes, &default_provider, target_provider.as_deref(), &target_model)
                else { return Ok(ResumeLoad::ModelUnavailable); };
            let reasoning_effort = if unassigned_model {
                req_effort.or(saved_effort).or(default_effort)
            } else {
                req_effort.or(saved_effort)
            };
            let fast_mode = if unassigned_model {
                req_fast.unwrap_or_else(|| saved_fast_mode != 0 || default_fast_mode)
            } else {
                req_fast.unwrap_or(saved_fast_mode != 0)
            };
            (target_model, provider_name, reasoning_effort, fast_mode)
        };
        let reasoning_effort=reasoning_effort.filter(|e|!e.is_empty());
        if let Err(e)=crate::media::attachments::admit(&tx,&root,&read_id,turn,&attachment_prompt,&attachment_content,attachment_request_id.as_deref(),attachment_policy.as_deref()) {
            return Ok(ResumeLoad::InvalidAttachment(e.to_string()));
        }
        let changed = tx.execute(
            "UPDATE agent_tasks SET model=?2,status='running',updated_at=?3,prompt=CASE WHEN prompt='' THEN ?5 ELSE prompt END,provider_name=?6,reasoning_effort=?7,fast_mode=?8,permission_mode=?9 WHERE id=?1 AND status=?4",
            params![read_id, model, now(), status, title, provider_name, reasoning_effort, fast_mode, permission_mode.as_str()],
        )?;
        if changed == 0 { return Ok(ResumeLoad::Busy); }
        tx.commit()?;
        Ok(ResumeLoad::Ready { model, provider_name, reasoning_effort, fast_mode, permission_mode, turn })
    }).await;
    let (model, provider_name, reasoning_effort, fast_mode, permission_mode, turn) = match loaded {
        Ok(Ok(ResumeLoad::AlreadyAccepted)) => {
            return (
                StatusCode::ACCEPTED,
                json!({"task_id":task_id,"already_accepted":true}),
            );
        }
        Ok(Ok(ResumeLoad::InvalidAttachment(error))) => {
            return (StatusCode::BAD_REQUEST, json!({"error":error}));
        }
        Ok(Ok(ResumeLoad::Ready {
            model,
            provider_name,
            reasoning_effort,
            fast_mode,
            permission_mode,
            turn,
        })) => (
            model,
            provider_name,
            reasoning_effort,
            fast_mode,
            permission_mode,
            turn,
        ),
        Ok(Ok(ResumeLoad::NotFound)) => {
            return (
                StatusCode::NOT_FOUND,
                json!({"error":"task not found"}),
            );
        }
        Ok(Ok(ResumeLoad::ChildTask)) => {
            return (
                StatusCode::BAD_REQUEST,
                json!({"error":"subagent tasks cannot receive follow-up messages"}),
            );
        }
        Ok(Ok(ResumeLoad::Busy)) => {
            return (
                StatusCode::CONFLICT,
                json!({"error":"task is still running"}),
            );
        }
        Ok(Ok(ResumeLoad::ModelUnavailable)) => {
            return (
                StatusCode::CONFLICT,
                json!({"error":"task model is no longer configured"}),
            );
        }
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error":"could not load task history"}),
            );
        }
    };
    if !state.use_provider(&provider_name) {
        return (
            StatusCode::CONFLICT,
            json!({"error":"task provider is no longer configured"}),
        );
    }
    state.reasoning_effort = reasoning_effort;
    state.fast_mode = fast_mode;
    state.permission_mode = permission_mode;
    let cancel = state.plugin_cancel.child_token();
    let run_id = uuid_like();
    let active = ActiveTask::new(run_id.clone(), cancel.clone());
    state
        .cancellations
        .lock()
        .await
        .insert(task_id.clone(), active.clone());
    let runner_state = state.clone();
    let runner_id = task_id.clone();
    spawn_supervised_task(
        runner_state,
        runner_id,
        active,
        model,
        prompt,
        turn,
        false,
        program_resource,
    );
    (
        StatusCode::ACCEPTED,
        json!({"task_id":task_id,"status":"running","turn":turn}),
    )
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct HttpEvent {
    pub seq: i64,
    pub time: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: Box<serde_json::value::RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_op: Option<String>,
}

use crate::context::session_history::{EventQuery, StoredEvent, load_events};

impl TryFrom<StoredEvent> for HttpEvent {
    type Error = serde_json::Error;
    fn try_from(event: StoredEvent) -> Result<Self, Self::Error> {
        Ok(Self {
            seq: event.seq,
            time: event.time,
            kind: event.kind,
            data: serde_json::value::RawValue::from_string(event.raw)?,
            surface_op: event.surface_op,
        })
    }
}

pub(super) const RESULT_THRESHOLD: usize = 16 * 1024;
const PREVIEW_BYTES: usize = 4 * 1024;
const MAX_PAIR_LOOKBACK: usize = 80;

fn truncate_text(text: &mut String, remaining: &mut usize) {
    text.truncate(text.floor_char_boundary(*remaining));
    *remaining -= text.len();
}

/// Fast upper-bounded JSON byte estimator that short-circuits as soon as `limit` is exceeded,
/// avoiding multi-megabyte `serde_json::to_vec` allocations just to test a threshold.
fn approx_json_exceeds(value: &Value, limit: usize) -> bool {
    fn visit(value: &Value, remaining: &mut usize) -> bool {
        match value {
            Value::Null => {
                if *remaining < 4 { return true; }
                *remaining -= 4;
            }
            Value::Bool(b) => {
                let n = if *b { 4 } else { 5 };
                if *remaining < n { return true; }
                *remaining -= n;
            }
            Value::Number(_) => {
                if *remaining < 8 { return true; }
                *remaining -= 8;
            }
            Value::String(s) => {
                let n = s.len().saturating_add(2);
                if *remaining < n { return true; }
                *remaining -= n;
            }
            Value::Array(items) => {
                if *remaining < 2 { return true; }
                *remaining -= 2;
                for item in items {
                    if *remaining == 0 || visit(item, remaining) { return true; }
                    *remaining = remaining.saturating_sub(1);
                }
            }
            Value::Object(map) => {
                if *remaining < 2 { return true; }
                *remaining -= 2;
                for (k, v) in map {
                    let overhead = k.len().saturating_add(4);
                    if *remaining < overhead { return true; }
                    *remaining -= overhead;
                    if visit(v, remaining) { return true; }
                }
            }
        }
        false
    }
    let mut rem = limit;
    visit(value, &mut rem)
}

fn summarize_tool_result_object(seq: i64, full_bytes: usize, object: &mut serde_json::Map<String, Value>) {
    let mut remaining = PREVIEW_BYTES;
    if let Some(content) = object.get_mut("message").and_then(|message| message.get_mut("content")) {
        match content {
            Value::String(text) => truncate_text(text, &mut remaining),
            Value::Array(parts) => {
                parts.truncate(16);
                for part in parts {
                    if let Some(text) = part.get_mut("text").and_then(|text| match text {
                        Value::String(text) => Some(text),
                        _ => None,
                    }) {
                        truncate_text(text, &mut remaining);
                    } else if approx_json_exceeds(part, 1024) {
                        *part = json!({"type": part["type"]});
                    }
                }
            }
            _ => *content = Value::Null,
        }
    }
    if let Some(result) = object.get_mut("meta").and_then(|meta| meta.get_mut("result"))
        && approx_json_exceeds(result, PREVIEW_BYTES)
    {
        let mut summary = serde_json::Map::new();
        for key in [
            "name", "status", "is_error", "child_task_id", "node_id", "asset_id",
            "error", "message", "diff", "summary", "added", "deleted", "exit_code", "session_id",
        ] {
            if let Some(value) = result.get(key) {
                let mut value = value.clone();
                if let Value::String(text) = &mut value {
                    truncate_text(text, &mut 512_usize);
                }
                if !approx_json_exceeds(&value, 512) {
                    summary.insert(key.to_owned(), value);
                }
            }
        }
        if let Some(diff) = result.get("diff").and_then(Value::as_object) {
            let stats: serde_json::Map<_, _> = ["added", "deleted", "insertions", "deletions"]
                .into_iter()
                .filter_map(|key| {
                    diff.get(key)
                        .filter(|value| value.is_number())
                        .map(|value| (key.to_owned(), value.clone()))
                })
                .collect();
            if !stats.is_empty() && !summary.contains_key("diff") {
                summary.insert("diff".into(), Value::Object(stats));
            }
        }
        *result = Value::Object(summary);
    }
    object.insert("truncated".into(), json!(true));
    object.insert("full_bytes".into(), json!(full_bytes));
    object.insert("detail_seq".into(), json!(seq));
}

pub(super) fn build_tool_preview_from_value(seq: i64, full_bytes: usize, value: &Value) -> anyhow::Result<String> {
    let mut data = value.clone();
    if let Some(object) = data.as_object_mut() {
        summarize_tool_result_object(seq, full_bytes, object);
    }
    Ok(serde_json::to_string(&data)?)
}

fn build_tool_preview_from_raw(seq: i64, raw: &str) -> anyhow::Result<String> {
    let mut data: Value = serde_json::from_str(raw)?;
    if let Some(object) = data.as_object_mut() {
        summarize_tool_result_object(seq, raw.len(), object);
    }
    Ok(serde_json::to_string(&data)?)
}

fn tool_preview(event: &mut StoredEvent) -> anyhow::Result<()> {
    event.raw = build_tool_preview_from_raw(event.seq, &event.raw)?;
    Ok(())
}

fn is_internal_debug_event(kind: &str) -> bool {
    matches!(kind, "debug/context_request" | "debug/context_end")
}

fn tool_call_id_in_raw(raw: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct MsgRef<'a> {
        #[serde(rename = "toolCallId")]
        tool_call_id_camel: Option<&'a str>,
        tool_call_id: Option<&'a str>,
        source: Option<SourceRef<'a>>,
    }
    #[derive(serde::Deserialize)]
    struct SourceRef<'a> {
        #[serde(rename = "callId")]
        call_id_camel: Option<&'a str>,
        call_id: Option<&'a str>,
    }
    #[derive(serde::Deserialize)]
    struct CallRef<'a> {
        #[serde(rename = "callId")]
        call_id_camel: Option<&'a str>,
        call_id: Option<&'a str>,
        id: Option<&'a str>,
        message: Option<MsgRef<'a>>,
    }
    let parsed: CallRef<'_> = serde_json::from_str(raw).ok()?;
    parsed
        .message
        .as_ref()
        .and_then(|m| {
            m.source
                .as_ref()
                .and_then(|s| s.call_id_camel.or(s.call_id))
                .or(m.tool_call_id_camel)
                .or(m.tool_call_id)
        })
        .or(parsed.call_id_camel)
        .or(parsed.call_id)
        .or(parsed.id)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn persist_backfilled_previews(conn: &mut rusqlite::Connection, task_id: &str, previews: &[(i64, String)]) {
    if previews.is_empty() {
        return;
    }
    // Never block history reads when another connection holds SQLite's write lock:
    // try to acquire an immediate transaction with a zero busy timeout and skip if busy.
    let _ = conn.busy_timeout(std::time::Duration::from_millis(0));
    if let Ok(tx) = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
        if let Ok(mut stmt) = tx.prepare(
            "INSERT OR REPLACE INTO agent_task_event_previews(task_id, seq, preview_data) VALUES (?1, ?2, ?3)",
        ) {
            for (seq, preview) in previews {
                let _ = stmt.execute(rusqlite::params![task_id, seq, preview]);
            }
        }
        let _ = tx.commit();
    }
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
}

fn fetch_and_preview_large_tool_result(
    conn: &rusqlite::Connection,
    task_id: &str,
    seq: i64,
    backfill: &mut Vec<(i64, String)>,
) -> anyhow::Result<String> {
    let raw: String = conn.query_row(
        "SELECT data FROM agent_task_events WHERE task_id=?1 AND seq=?2",
        rusqlite::params![task_id, seq],
        |row| row.get(0),
    )?;
    let preview = if raw.len() > RESULT_THRESHOLD {
        let p = build_tool_preview_from_raw(seq, &raw)?;
        backfill.push((seq, p.clone()));
        p
    } else {
        raw
    };
    Ok(preview)
}

mod history_metrics;

fn history_events(
    conn: &mut rusqlite::Connection,
    task_id: &str,
    before_seq: Option<i64>,
    limit: Option<usize>,
    include_debug: bool,
) -> anyhow::Result<(Vec<HttpEvent>, Option<i64>, bool, Option<i64>)> {
    use std::collections::HashSet;
    let mut ended = HashSet::new();
    let mut delivered = HashSet::new();
    let mut snapshots = HashSet::new();
    let mut plans = HashSet::new();
    let mut unmatched_calls = HashSet::<String>::new();
    let mut output: Vec<HttpEvent> = Vec::new();
    let mut backfill = Vec::<(i64, String)>::new();
    let mut has_more = false;

    let high_water: Option<i64> = conn
        .query_row(
            "SELECT MAX(seq) FROM agent_task_events WHERE task_id=?1",
            [task_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();

    {
        // Work backwards: only a later event can supersede a delta or snapshot.
        // Zero-overflow fast path: use precomputed `agent_task_event_previews` and `octet_length(e.data)`
        // so SQLite never walks multi-megabyte `tool/result` overflow pages.
        let mut statement = conn.prepare(
            "SELECT e.seq, e.timestamp, e.kind, \
                    CASE \
                        WHEN e.kind = 'tool/result' AND p.preview_data IS NOT NULL THEN p.preview_data \
                        WHEN e.kind = 'tool/result' AND octet_length(e.data) > ?2 THEN NULL \
                        ELSE e.data \
                    END AS payload, \
                    e.surface_op \
             FROM agent_task_events e \
             LEFT JOIN agent_task_event_previews p \
               ON p.task_id = e.task_id AND p.seq = e.seq \
             WHERE e.task_id = ?1 \
               AND (?3 IS NULL OR e.seq < ?3) \
               AND (?4 = 1 OR e.kind NOT IN ('debug/context_request', 'debug/context_end')) \
             ORDER BY e.seq DESC",
        )?;
        let mut rows = statement.query(rusqlite::params![
            task_id,
            RESULT_THRESHOLD as i64,
            before_seq,
            if include_debug { 1i64 } else { 0i64 },
        ])?;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let time: i64 = row.get(1)?;
            let kind: String = row.get(2)?;
            let payload: Option<String> = row.get(3)?;
            let surface_op: Option<String> = row.get(4)?;

            if let Some(lim) = limit
                && output.len() >= lim
                && (unmatched_calls.is_empty() || output.len() >= lim + MAX_PAIR_LOOKBACK)
            {
                has_more = true;
                break;
            }

            let raw = match payload {
                Some(raw) => raw,
                None => fetch_and_preview_large_tool_result(conn, task_id, seq, &mut backfill)?,
            };

            if matches!(
                kind.as_str(),
                "turn/end" | "assistant/message" | "assistant/delta" | "workspace/changes" | "plan/updated"
            ) {
                #[derive(serde::Deserialize)]
                struct Coordinates<'a> {
                    turn: Option<u64>,
                    step: Option<u64>,
                    task_node_id: Option<&'a str>,
                }
                let data: Coordinates<'_> = serde_json::from_str(&raw)?;
                if let Some(turn) = data.turn {
                    let slot = (turn, data.step.unwrap_or(0), data.task_node_id.unwrap_or("").to_owned());
                    match kind.as_str() {
                        "turn/end" => { ended.insert(turn); }
                        "assistant/message" => { delivered.insert(slot); }
                        "assistant/delta" if ended.contains(&turn) || delivered.contains(&slot) => continue,
                        "workspace/changes" if !snapshots.insert(turn) => continue,
                        "plan/updated" if !plans.insert(turn) => continue,
                        _ => {}
                    }
                }
            }

            if limit.is_some() {
                if kind == "tool/result" {
                    if let Some(cid) = tool_call_id_in_raw(&raw) {
                        unmatched_calls.insert(cid);
                    }
                } else if kind == "tool/call"
                    && let Some(cid) = tool_call_id_in_raw(&raw)
                {
                    unmatched_calls.remove(&cid);
                }
            }

            let event = StoredEvent { seq, time, kind, raw, surface_op };
            output.push(event.try_into()?);
        }
    }

    persist_backfilled_previews(conn, task_id, &backfill);
    output.reverse();
    let oldest_seq = output.first().map(|e| e.seq);
    Ok((output, high_water, has_more, oldest_seq))
}

fn incremental_events(
    conn: &mut rusqlite::Connection,
    task_id: &str,
    after_seq: i64,
    include_debug: bool,
) -> anyhow::Result<(Vec<HttpEvent>, bool, Option<i64>, bool, Option<i64>)> {
    let max_seq: Option<i64> = conn
        .query_row(
            "SELECT MAX(seq) FROM agent_task_events WHERE task_id=?1",
            [task_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if max_seq.map_or(after_seq >= 0, |m| m < after_seq) {
        let (events, hw, has_more, oldest_seq) =
            history_events(conn, task_id, None, None, include_debug)?;
        return Ok((events, true, hw, has_more, oldest_seq));
    }
    if max_seq == Some(after_seq) {
        return Ok((Vec::new(), false, max_seq, false, None));
    }
    let mut output: Vec<HttpEvent> = Vec::new();
    let mut backfill = Vec::<(i64, String)>::new();
    {
        let mut statement = conn.prepare(
            "SELECT e.seq, e.timestamp, e.kind, \
                    CASE \
                        WHEN e.kind = 'tool/result' AND p.preview_data IS NOT NULL THEN p.preview_data \
                        WHEN e.kind = 'tool/result' AND octet_length(e.data) > ?2 THEN NULL \
                        ELSE e.data \
                    END AS payload, \
                    e.surface_op \
             FROM agent_task_events e \
             LEFT JOIN agent_task_event_previews p \
               ON p.task_id = e.task_id AND p.seq = e.seq \
             WHERE e.task_id = ?1 \
               AND e.seq > ?3 \
               AND (?4 = 1 OR e.kind NOT IN ('debug/context_request', 'debug/context_end')) \
             ORDER BY e.seq ASC",
        )?;
        let mut rows = statement.query(rusqlite::params![
            task_id,
            RESULT_THRESHOLD as i64,
            after_seq,
            if include_debug { 1i64 } else { 0i64 },
        ])?;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let time: i64 = row.get(1)?;
            let kind: String = row.get(2)?;
            let payload: Option<String> = row.get(3)?;
            let surface_op: Option<String> = row.get(4)?;
            let raw = match payload {
                Some(raw) => raw,
                None => fetch_and_preview_large_tool_result(conn, task_id, seq, &mut backfill)?,
            };
            let event = StoredEvent { seq, time, kind, raw, surface_op };
            output.push(event.try_into()?);
        }
    }
    persist_backfilled_previews(conn, task_id, &backfill);
    let oldest_seq = output.first().map(|e| e.seq);
    Ok((output, false, max_seq, false, oldest_seq))
}

pub async fn get_events(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Query(query): Query<GetEventsQuery>,
) -> impl IntoResponse {
    match read_task_events_page(
        &state,
        task_id,
        query.after_seq,
        query.before_seq,
        query.limit,
        query.include_debug,
    )
    .await
    {
        Ok(page) => Json(page).into_response(),
        Err(_) => event_read_error(),
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct TaskEventsPage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<crate::session_metrics::HistoryMetrics>,
    pub events: Vec<HttpEvent>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_water: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_seq: Option<i64>,
}

pub(crate) async fn read_task_events_page(
    state: &AgentServiceState,
    task_id: String,
    after_seq: Option<i64>,
    before_seq: Option<i64>,
    limit: Option<usize>,
    include_debug: bool,
) -> anyhow::Result<TaskEventsPage> {
    let root = state.workspace.root().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut conn = open_db(&root)?;
        let (events, reset, high_water, has_more, oldest_seq) = if let Some(after_seq) = after_seq {
            incremental_events(&mut conn, &task_id, after_seq, include_debug)?
        } else {
            let clean_limit = limit.filter(|&l| l > 0);
            let (events, high_water, has_more, oldest_seq) =
                history_events(&mut conn, &task_id, before_seq, clean_limit, include_debug)?;
            (events, false, high_water, has_more, oldest_seq)
        };
        let metrics = if reset || (before_seq.is_none() && after_seq.is_none()) {
            let through = high_water.or_else(|| events.last().map(|e| e.seq)).unwrap_or(-1);
            match crate::context::session_history::tree::store::metrics(&conn, &task_id, through)? {
                Some(metrics) => Some(metrics),
                None => Some(history_metrics::read(&conn, &task_id, through)?),
            }
        } else {
            None
        };
        let page = TaskEventsPage {
            metrics,
            events,
            reset,
            high_water,
            has_more,
            oldest_seq,
        };
        drop(conn);
        if after_seq.is_none() && page.events.len() > 64 {
            crate::memory_trim::collect(false);
        }
        Ok(page)
    })
    .await?
}

pub async fn get_event(
    State(state): State<AgentServiceState>,
    Path((task_id, seq)): Path<(String, i64)>,
) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let result = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<HttpEvent>> {
        load_events(&open_db(&root)?, &task_id, &EventQuery { exact: Some(seq), ..Default::default() })?
            .pop().map(HttpEvent::try_from).transpose().map_err(Into::into)
    }).await;
    match result {
        Ok(Ok(Some(event))) => Json(event).into_response(),
        Ok(Ok(None)) => (StatusCode::NOT_FOUND, Json(json!({"error":"event not found"}))).into_response(),
        _ => event_read_error(),
    }
}

fn event_read_error() -> axum::response::Response {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error":"could not read task events"}))).into_response()
}

pub async fn stream_events(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Query(query): Query<StreamEventsQuery>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|seq| *seq >= 0)
        .unwrap_or(-1)
        .max(query.since.unwrap_or(-1));
    let events = task_event_stream(state, task_id, last_event_id, query.preview).map(|event| {
        let id = event.seq.to_string();
        Event::default().event("session/event").id(id).json_data(event)
    });
    Sse::new(events).keep_alive(KeepAlive::default())
}

pub(crate) fn task_event_stream(
    state: AgentServiceState,
    task_id: String,
    last_event_id: i64,
    preview: bool,
) -> impl futures::Stream<Item = HttpEvent> + Send + 'static {
    let sender = super::db::subscribe_task_events(state.workspace.root(), &task_id);
    let receiver = sender.subscribe();
    stream::unfold(
        (
            state,
            task_id,
            last_event_id,
            preview,
            (sender, receiver),
            std::collections::VecDeque::<HttpEvent>::new(),
        ),
        |(state, task_id, mut last_seq, preview, (sender, mut receiver), mut pending)| async move {
            loop {
                if let Some(event) = pending.pop_front() {
                    last_seq = event.seq;
                    return Some((event, (state, task_id, last_seq, preview, (sender, receiver), pending)));
                }
                let root = state.workspace.root().to_path_buf();
                let read_id = task_id.clone();
                let read = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                    let mut conn = open_db(&root)?;
                    // Status and events must come from the same snapshot; otherwise a
                    // concurrent finish could close the stream before its final event.
                    let tx = conn.transaction()?;
                    let raw_events = load_events(
                        &tx,
                        &read_id,
                        &EventQuery {
                            after: Some(last_seq),
                            oldest: Some(32),
                            ..Default::default()
                        },
                    )?;
                    let scanned_tail = raw_events.last().map(|ev| ev.seq);
                    let mut out = std::collections::VecDeque::with_capacity(raw_events.len());
                    for mut ev in raw_events {
                        if preview {
                            if is_internal_debug_event(&ev.kind) {
                                continue;
                            }
                            if ev.kind == "tool/result" && ev.raw.len() > RESULT_THRESHOLD {
                                tool_preview(&mut ev)?;
                            }
                        }
                        out.push_back(HttpEvent::try_from(ev)?);
                    }
                    let status: Option<String> = tx
                        .query_row(
                            "SELECT status FROM agent_tasks WHERE id=?1",
                            [read_id],
                            |row| row.get(0),
                        )
                        .optional()?;
                    Ok((out, scanned_tail, status))
                })
                .await;
                let (events, scanned_tail, status) = read.ok()?.ok()?;
                pending = events;
                if pending.is_empty() {
                    if let Some(tail) = scanned_tail
                        && tail > last_seq
                    {
                        // Advance past filtered internal debug events and continue reading.
                        last_seq = tail;
                        continue;
                    }
                    if !matches!(status.as_deref(), Some("running" | "cancelling")) {
                        return None;
                    }
                    tokio::select! {
                        _ = receiver.recv() => {}
                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    }
                }
            }
        },
    )
}

#[derive(serde::Deserialize)]
pub struct WorkspaceFileQuery {
    path: String,
}

#[derive(serde::Deserialize)]
pub struct SaveWorkspaceFileRequest {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub base_version: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[cfg(test)]
const MAX_WORKSPACE_FILE_SAVE_BYTES: usize = super::workspace_editor::MAX_WORKSPACE_DOC_SAVE_BYTES;

/// Legacy `PUT /workspace-file` entry point, converged onto the unified Thick-Kernel
/// `workspace_editor::patch_workspace_doc_under` security boundary (pre-lexical `\\?\`
/// stripping, per-segment symlink chain rejection, binary guard, CRLF preservation,
/// and optional SHA-256 optimistic concurrency locking).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn save_workspace_file_under(
    primary_root: &std::path::Path,
    fallback_root: Option<&std::path::Path>,
    raw_path: &str,
    content: &str,
) -> Result<(String, usize, bool), (StatusCode, String)> {
    let req = super::workspace_editor::PatchWorkspaceDocRequest {
        path: raw_path.to_owned(),
        base_version: None,
        edits: Vec::new(),
        content: Some(content.to_owned()),
        force: true,
    };
    let resp = super::workspace_editor::patch_workspace_doc_under(primary_root, fallback_root, &req)
        .map_err(|err| (err.status, err.message))?;
    Ok((resp.path, resp.bytes, resp.changed))
}

pub async fn save_workspace_file(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Json(request): Json<SaveWorkspaceFileRequest>,
) -> axum::response::Response {
    let store = state.workspace.root().to_path_buf();
    let result = tokio::task::spawn_blocking(move || -> Result<(String, usize, bool), (StatusCode, String)> {
        let db = open_db(&store)
            .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
        let (workspace, kind): (Option<String>, Option<String>) = db
            .query_row(
                "SELECT m.workspace, m.kind FROM agent_tasks t LEFT JOIN agent_session_meta m ON m.task_id=t.id WHERE t.id=?1",
                [&task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?
            .ok_or_else(|| (StatusCode::NOT_FOUND, "task not found".to_string()))?;
        if crate::server::plugin_sessions::owner(&store, &task_id)
            .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?
            .is_some()
        {
            return Err((
                StatusCode::FORBIDDEN,
                "plugin session cannot write workspace files".to_string(),
            ));
        }
        let is_chat = kind.as_deref() == Some("chat");
        let primary_root = if is_chat {
            crate::context::session_browser::task_workspace(&store, &task_id)
                .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?
        } else {
            workspace
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| store.clone())
        };
        let fallback_root = (is_chat && primary_root != store).then_some(store.as_path());
        let doc_req = super::workspace_editor::PatchWorkspaceDocRequest {
            path: request.path,
            base_version: request.base_version,
            edits: Vec::new(),
            content: Some(request.content),
            force: request.force,
        };
        let resp = super::workspace_editor::patch_workspace_doc_under(
            &primary_root,
            fallback_root,
            &doc_req,
        )
        .map_err(|err| (err.status, err.message))?;
        Ok((resp.path, resp.bytes, resp.changed))
    })
    .await;

    match result {
        Ok(Ok((path, bytes, changed))) => Json(json!({
            "ok": true,
            "path": path,
            "bytes": bytes,
            "changed": changed,
        }))
        .into_response(),
        Ok(Err((status, error))) => (status, Json(json!({ "error": error }))).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

pub async fn workspace_file(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Query(query): Query<WorkspaceFileQuery>,
    method: axum::http::Method,
    headers: HeaderMap,
) -> axum::response::Response {
    use crate::server::file_stream;
    let store = state.workspace.root().to_path_buf();
    let found = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let db = open_db(&store)?;
        let (workspace, kind): (Option<String>, Option<String>) = db.query_row(
            "SELECT m.workspace, m.kind FROM agent_tasks t LEFT JOIN agent_session_meta m ON m.task_id=t.id WHERE t.id=?1",
            [&task_id], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        anyhow::ensure!(crate::server::plugin_sessions::owner(&store, &task_id)?.is_none(), "plugin session");
        let is_chat = kind.as_deref() == Some("chat");
        let primary_root = if is_chat {
            crate::context::session_browser::task_workspace(&store, &task_id)?
        } else {
            workspace.map(std::path::PathBuf::from).unwrap_or_else(|| store.clone())
        };
        let open_under = |root: &std::path::Path| -> anyhow::Result<_> {
            let path = file_stream::workspace_relative(root, &query.path)
                .ok_or_else(|| anyhow::anyhow!("invalid workspace path"))?;
            let media = mime_guess::from_path(&path).first_or_octet_stream();
            Ok((file_stream::open_regular(root, &path)?, media))
        };
        match open_under(&primary_root) {
            Ok(found) => Ok(found),
            Err(err) if is_chat && primary_root != store => open_under(&store).or(Err(err)),
            Err(err) => Err(err),
        }
    }).await;
    if let Ok(Ok((file, media))) = found {
        let inline = media.type_() == "image";
        if let Ok(response) = file_stream::respond(file, media.as_ref(), inline, method, &headers).await {
            return response;
        }
    }
    (StatusCode::NOT_FOUND, Json(json!({"error":"workspace file not found"}))).into_response()
}

pub async fn get_task(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let result = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<Value>> {
        let conn = open_db(&root)?;
        Ok(conn.query_row("SELECT id,prompt,model,status,created_at,updated_at,parent_task_id,provider_name,reasoning_effort,fast_mode FROM agent_tasks WHERE id=?1", [&task_id], |r| Ok(json!({"task_id":r.get::<_,String>(0)?,"prompt":r.get::<_,String>(1)?,"model":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"created_at":r.get::<_,i64>(4)?,"updated_at":r.get::<_,i64>(5)?,"parent_task_id":r.get::<_,Option<String>>(6)?,"provider_name":r.get::<_,Option<String>>(7)?,"reasoning_effort":r.get::<_,Option<String>>(8)?,"fast_mode":r.get::<_,i64>(9)? != 0}))).optional()?)
    }).await;
    match result {
        Ok(Ok(Some(task))) => match open_db(state.workspace.root())
            .and_then(|conn| crate::context::session_browser::decorate(&conn, state.workspace.root(), task))
        {
            Ok(task) => Json(task).into_response(),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":"could not read sidebar state"})),
            )
                .into_response(),
        },
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"task not found"})),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"could not read task"})),
        )
            .into_response(),
    }
}

pub async fn update_task(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
    Json(request): Json<UpdateTaskRequest>,
) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let updated = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<Value>> {
        let conn = open_db(&root)?;
        let exists: Option<(String, String)> = conn.query_row(
            "SELECT status, model FROM agent_tasks WHERE id=?1",
            [&task_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?;
        let Some((status, _)) = exists else { return Ok(None); };
        // The level belongs to the chat, not to a turn: it is saved even while one
        // runs, so switching it mid-turn is remembered.
        if let Some(mode) = request.permission_mode {
            save_permission_mode(&conn, &task_id, mode)?;
        }
        if status == "running" || status == "cancelling" {
            let changes_generation = request.model.is_some()
                || request.provider.is_some()
                || request.reasoning_effort.is_some()
                || request.fast_mode.is_some();
            if changes_generation {
                anyhow::bail!("task is currently running");
            }
        }
        if let Some(ref model) = request.model {
            conn.execute("UPDATE agent_tasks SET model=?2, updated_at=?3 WHERE id=?1", params![&task_id, model, now()])?;
        }
        if let Some(ref provider) = request.provider {
            conn.execute("UPDATE agent_tasks SET provider_name=?2, updated_at=?3 WHERE id=?1", params![&task_id, provider, now()])?;
        }
        if let Some(ref effort) = request.reasoning_effort {
            conn.execute("UPDATE agent_tasks SET reasoning_effort=?2, updated_at=?3 WHERE id=?1", params![&task_id, effort, now()])?;
        }
        if let Some(fast) = request.fast_mode {
            conn.execute("UPDATE agent_tasks SET fast_mode=?2, updated_at=?3 WHERE id=?1", params![&task_id, if fast { 1 } else { 0 }, now()])?;
        }
        Ok(conn.query_row(
            "SELECT id,prompt,model,status,created_at,updated_at,parent_task_id,provider_name,reasoning_effort,fast_mode FROM agent_tasks WHERE id=?1",
            [&task_id],
            |r| Ok(json!({
                "task_id": r.get::<_,String>(0)?,
                "prompt": r.get::<_,String>(1)?,
                "model": r.get::<_,String>(2)?,
                "status": r.get::<_,String>(3)?,
                "created_at": r.get::<_,i64>(4)?,
                "updated_at": r.get::<_,i64>(5)?,
                "parent_task_id": r.get::<_,Option<String>>(6)?,
                "provider_name": r.get::<_,Option<String>>(7)?,
                "reasoning_effort": r.get::<_,Option<String>>(8)?,
                "fast_mode": r.get::<_,i64>(9)? != 0
            })),
        ).optional()?)
    }).await;
    match updated {
        Ok(Ok(Some(task))) => match open_db(state.workspace.root())
            .and_then(|conn| crate::context::session_browser::decorate(&conn, state.workspace.root(), task))
        {
            Ok(task) => Json(task).into_response(),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":"could not read sidebar state"})),
            )
                .into_response(),
        },
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"task not found"})),
        )
            .into_response(),
        Ok(Err(err)) => (
            StatusCode::CONFLICT,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"could not update task"})),
        )
            .into_response(),
    }
}

pub async fn list_tasks(
    State(state): State<AgentServiceState>,
    Query(query): Query<ListTasksQuery>,
) -> impl IntoResponse {
    match read_tasks(&state, query.limit).await {
        Ok(tasks) => Json(json!({"tasks":tasks})).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"could not list tasks"})),
        ).into_response(),
    }
}

fn read_tasks_sync(root: &std::path::Path, limit: i64) -> anyhow::Result<Vec<Value>> {
    let conn = open_db(root)?;
    let mut stmt = conn.prepare("SELECT t.id,t.prompt,t.model,t.status,t.created_at,t.updated_at,t.parent_task_id,t.provider_name,t.reasoning_effort,t.fast_mode,p.plugin_id FROM agent_tasks t LEFT JOIN plugin_sessions p ON p.task_id=t.id LEFT JOIN agent_session_meta m ON m.task_id=t.id WHERE trim(t.prompt)<>'' OR t.status IN ('running','cancelling') OR EXISTS(SELECT 1 FROM agent_task_events e WHERE e.task_id=t.id AND e.kind='user/message') ORDER BY COALESCE(m.pinned,0) DESC,t.updated_at DESC,t.id LIMIT ?1")?;
    let rows = stmt.query_map([limit], |r| Ok(json!({"task_id":r.get::<_,String>(0)?,"prompt":r.get::<_,String>(1)?,"model":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"created_at":r.get::<_,i64>(4)?,"updated_at":r.get::<_,i64>(5)?,"parent_task_id":r.get::<_,Option<String>>(6)?,"provider_name":r.get::<_,Option<String>>(7)?,"reasoning_effort":r.get::<_,Option<String>>(8)?,"fast_mode":r.get::<_,i64>(9)? != 0,"plugin_id":r.get::<_,Option<String>>(10)?})))?;
    let tasks: Vec<Value> = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    crate::context::session_browser::decorate_batch(&conn, root, tasks)
}

pub(crate) async fn read_tasks(state: &AgentServiceState, limit: Option<usize>) -> anyhow::Result<Vec<Value>> {
    let root = state.workspace.root().to_path_buf();
    let limit = limit.unwrap_or(50).clamp(1, 10000) as i64;
    tokio::task::spawn_blocking(move || read_tasks_sync(&root, limit)).await?
}

pub async fn cancel_task(
    State(state): State<AgentServiceState>,
    Path(task_id): Path<String>,
) -> impl IntoResponse {
    let root = state.workspace.root().to_path_buf();
    let tid = task_id.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crate::server::builtin_plugins::blueprint::observer_daemon::pause_goal_on_user_action(
            &root,
            &tid,
            "用户已手动停止主会话，自动代理已暂停。",
        )
    })
    .await;
    let (status, data) = cancel_message_task(state, task_id).await;
    (status, Json(data)).into_response()
}

pub(crate) async fn cancel_message_task(
    state: AgentServiceState,
    task_id: String,
) -> (StatusCode, Value) {
    if let Some(active) = state.cancellations.lock().await.get(&task_id).cloned() {
        active.token.cancel();
        let root = state.workspace.root().to_path_buf();
        let id = task_id.clone();
        let _ = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let conn = open_db(&root)?;
            conn.execute(
                "UPDATE agent_tasks SET status='cancelling', updated_at=?1 WHERE id=?2 AND status='running'",
                params![now(), id],
            )?;
            Ok(())
        })
        .await;
        return (StatusCode::OK, json!({"task_id":task_id,"status":"cancelling"}));
    }
    // Recover orphaned tasks stuck in `running`/`cancelling` in SQLite when no active runner exists.
    let root = state.workspace.root().to_path_buf();
    let id = task_id.clone();
    let orphan_turn = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<usize>> {
        let conn = open_db(&root)?;
        let status: Option<String> = conn
            .query_row(
                "SELECT status FROM agent_tasks WHERE id=?1",
                [&id],
                |r| r.get(0),
            )
            .optional()?;
        if !matches!(status.as_deref(), Some("running" | "cancelling")) {
            return Ok(None);
        }
        let turn: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(CAST(json_extract(data,'$.turn') AS INTEGER)), 1) FROM agent_task_events WHERE task_id=?1 AND kind='turn/start'",
                [&id],
                |r| r.get(0),
            )
            .unwrap_or(1);
        Ok(Some(turn.max(1) as usize))
    })
    .await
    .ok()
    .and_then(|res| res.ok())
    .flatten();
    if let Some(turn) = orphan_turn {
        let _ = emit(
            state.workspace.root(),
            &task_id,
            "turn/end",
            json!({"turn": turn, "reason": {"kind": "aborted"}}),
        )
        .await;
        let _ = finish(&state, &task_id, "cancelled").await;
        return (StatusCode::OK, json!({"task_id":task_id,"status":"cancelled"}));
    }
    (
        StatusCode::NOT_FOUND,
        json!({"error":"task is not running"}),
    )
}

/// Stop an in-flight (or orphaned) task so a runtime rewind can safely unwind
/// workspace changes and conversation state without racing the active runner.
pub(crate) async fn stop_task_for_rewind(
    state: &AgentServiceState,
    task_id: &str,
    timeout: Duration,
) -> anyhow::Result<bool> {
    let mut stopped_any = false;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let active = state.cancellations.lock().await.get(task_id).cloned();
        let Some(active) = active else {
            break;
        };
        stopped_any = true;
        active
            .skip_post_hooks
            .store(true, std::sync::atomic::Ordering::Release);
        active.token.cancel();
        let root = state.workspace.root().to_path_buf();
        let id = task_id.to_owned();
        let _ = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let conn = open_db(&root)?;
            conn.execute(
                "UPDATE agent_tasks SET status='cancelling', updated_at=?1 WHERE id=?2 AND status='running'",
                params![now(), id],
            )?;
            Ok(())
        })
        .await;
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero()
            || tokio::time::timeout(remaining, active.finished.cancelled())
                .await
                .is_err()
        {
            anyhow::bail!("conflict: 停止正在进行的任务超时，请稍后再试");
        }
    }
    let root = state.workspace.root().to_path_buf();
    let id = task_id.to_owned();
    let is_still_running = tokio::task::spawn_blocking(move || -> anyhow::Result<bool> {
        let conn = open_db(&root)?;
        let status: Option<String> = conn
            .query_row("SELECT status FROM agent_tasks WHERE id=?1", [&id], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(matches!(status.as_deref(), Some("running" | "cancelling")))
    })
    .await??;
    if is_still_running {
        let (code, _) = cancel_message_task(state.clone(), task_id.to_owned()).await;
        if code.is_success() {
            stopped_any = true;
        }
    }
    Ok(stopped_any)
}

pub(crate) async fn dispatch_internal_turn(
    state: AgentServiceState,
    task_id: String,
    request: ContinueTaskRequest,
) -> anyhow::Result<()> {
    let (status, detail) = send_message(state, task_id, request).await;
    anyhow::ensure!(status.is_success(), "internal turn dispatch failed ({status}): {detail}");
    Ok(())
}

fn insert_archivist_session_meta(
    tx: &rusqlite::Transaction<'_>,
    child_task: &str,
    project_workspace: &str,
    parent_task: &str,
) -> anyhow::Result<()> {
    let workspace = project_workspace.to_owned();
    tx.execute(
        "INSERT INTO agent_session_meta(task_id,title,archived,workspace,kind,watched_task_id) VALUES(?1,?2,1,?3,'archivist',?4)",
        params![child_task, "Blueprint Archivist", workspace, parent_task],
    )?;
    Ok(())
}

const AUTO_ARCHIVIST_PREFERRED_MODEL: &str = "gpt-6.1-terra";

fn find_model_in_provider_routes(
    state: &AgentServiceState,
    target_model: &str,
) -> Option<(String, String)> {
    let matches_route = |route: &crate::server::agent_service::AgentProviderRoute| -> Option<String> {
        route
            .models
            .iter()
            .find(|(alias, upstream)| {
                alias.eq_ignore_ascii_case(target_model)
                    || upstream.eq_ignore_ascii_case(target_model)
            })
            .map(|(alias, _)| alias.clone())
    };
    if !state.provider_name.is_empty()
        && let Some(route) = state.provider_routes.get(&state.provider_name)
        && let Some(model_key) = matches_route(route)
    {
        return Some((state.provider_name.clone(), model_key));
    }
    let mut provider_ids: Vec<&String> = state.provider_routes.keys().collect();
    provider_ids.sort();
    for provider_id in provider_ids {
        if provider_id == &state.provider_name {
            continue;
        }
        if let Some(route) = state.provider_routes.get(provider_id)
            && let Some(model_key) = matches_route(route)
        {
            return Some((provider_id.clone(), model_key));
        }
    }
    None
}

pub(crate) fn resolve_blueprint_archivist_state(
    base: &AgentServiceState,
) -> anyhow::Result<AgentServiceState> {
    let archivist = &base.blueprint_archivist_settings;
    let has_explicit_model = archivist.provider.is_some() || archivist.model.is_some();
    let mut child_state = if has_explicit_model {
        let mut resolved = archivist.resolve(base, &base.default_model)?;
        // Never leak the main conversation's heavy reasoning effort (e.g. `high`) into a
        // dedicated lightweight or local model unless the user explicitly selected one.
        resolved.reasoning_effort = archivist.reasoning_effort.clone();
        resolved
    } else if let Some((provider, model_key)) =
        find_model_in_provider_routes(base, AUTO_ARCHIVIST_PREFERRED_MODEL)
    {
        let auto_settings = crate::model::model_settings::ModelSettings {
            provider: Some(provider),
            model: Some(model_key),
            reasoning_effort: archivist
                .reasoning_effort
                .clone()
                .or_else(|| Some("medium".to_owned())),
            context_window: archivist.context_window,
        };
        auto_settings.resolve(base, &base.default_model)?
    } else if base.delegate_agent_settings.provider.is_some()
        || base.delegate_agent_settings.model.is_some()
    {
        let mut resolved = base
            .delegate_agent_settings
            .resolve(base, &base.default_model)?;
        if let Some(effort) = &archivist.reasoning_effort {
            resolved.reasoning_effort = Some(effort.clone());
        } else if base.delegate_agent_settings.reasoning_effort.is_none()
            && matches!(
                resolved.reasoning_effort.as_deref(),
                Some("high" | "xhigh" | "max")
            )
        {
            resolved.reasoning_effort = Some("low".to_owned());
        }
        resolved
    } else {
        let mut resolved = base.clone();
        if let Some(effort) = &archivist.reasoning_effort {
            resolved.reasoning_effort = Some(effort.clone());
        } else if resolved.reasoning_effort.is_some() {
            resolved.reasoning_effort = Some("low".to_owned());
        }
        resolved
    };
    // Background archivist jobs never require 2x priority fast mode.
    child_state.fast_mode = false;
    Ok(child_state)
}

pub(crate) async fn run_blueprint_archivist_child(
    state: AgentServiceState,
    parent_task: String,
    turn: usize,
    project_workspace: std::path::PathBuf,
    prompt: String,
) -> anyhow::Result<(String, String)> {
    let latest = state.with_latest_config().await;
    let mut child_state = resolve_blueprint_archivist_state(&latest)?;
    anyhow::ensure!(!child_state.provider_url.is_empty() && !child_state.default_model.is_empty(), "blueprint archivist model is not configured");
    child_state.permission_mode = PermissionMode::WorkspaceWrite;
    let root = child_state.workspace.root().to_path_buf();
    let child_task = format!("task_archivist_{}", uuid_like());
    let model = child_state.default_model.clone();
    let provider = child_state.provider_name.clone();
    let effort = child_state.reasoning_effort.clone();
    let fast = child_state.fast_mode;
    tokio::task::spawn_blocking({
        let child=child_task.clone(); let parent=parent_task.clone(); let prompt=prompt.clone(); let root=root.clone(); let db_model=model.clone();
        move || -> anyhow::Result<()> {
            let conn=open_db(&root)?;
            conn.execute_batch("CREATE TABLE IF NOT EXISTS blueprint_archivist_tasks(child_task_id TEXT PRIMARY KEY,parent_task_id TEXT NOT NULL,turn INTEGER NOT NULL,created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);")?;
            let project_workspace = crate::tools::file_edit::display_path(&project_workspace).replace('\\', "/");
            let tx = conn.unchecked_transaction()?;
            tx.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,parent_task_id,provider_name,reasoning_effort,fast_mode,permission_mode) VALUES(?1,?2,?3,'running',?4,?4,?5,?6,?7,?8,'workspace_write')", params![child,prompt,db_model,now(),parent,provider,effort,fast])?;
            insert_archivist_session_meta(&tx, &child, &project_workspace, &parent)?;
            tx.execute("INSERT INTO blueprint_archivist_tasks(child_task_id,parent_task_id,turn) VALUES(?1,?2,?3)",params![child,parent,turn as i64])?;
            tx.commit()?;
            Ok(())
        }
    }).await??;
    let cancel=child_state.plugin_cancel.child_token();
    let run_id=uuid_like();
    let active=ActiveTask::new(run_id,cancel.clone());
    child_state.cancellations.lock().await.insert(child_task.clone(),active.clone());
    spawn_supervised_task(child_state.clone(),child_task.clone(),active,model,prompt,1,true,None);
    for _ in 0..900 {
        if child_state.plugin_cancel.is_cancelled() { cancel.cancel(); anyhow::bail!("archivist cancelled"); }
        let root=root.clone(); let id=child_task.clone();
        let finished=tokio::task::spawn_blocking(move || -> anyhow::Result<Option<(String,String)>> {
            let conn=open_db(&root)?;
            let status:String=conn.query_row("SELECT status FROM agent_tasks WHERE id=?1",[&id],|row|row.get(0))?;
            if matches!(status.as_str(),"running"|"cancelling") { return Ok(None); }
            let answer:String=conn.query_row("SELECT COALESCE(json_extract(data,'$.message.content'),'') FROM agent_task_events WHERE task_id=?1 AND kind='assistant/message' ORDER BY seq DESC LIMIT 1",[&id],|row|row.get(0)).unwrap_or_default();
            Ok(Some((status,answer)))
        }).await??;
        if let Some((status,answer))=finished {
            anyhow::ensure!(status=="completed", "archivist child ended with {status}: {}", answer.chars().take(300).collect::<String>());
            return Ok((child_task, answer));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    cancel.cancel();
    anyhow::bail!("archivist child timed out")
}

struct FinishOnDrop(CancellationToken);
impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_supervised_task(
    state: AgentServiceState,
    task_id: String,
    active: ActiveTask,
    model: String,
    prompt: String,
    turn: usize,
    ban_run_command: bool,
    program_resource: Option<String>,
) {
    tokio::spawn(async move {
        let _finish_guard = FinishOnDrop(active.finished.clone());
        let cancel_check = active.token.clone();
        let worker = tokio::spawn(crate::runtime::single_agent::run_task_with_resource(
            state.clone(),
            task_id.clone(),
            model,
            prompt,
            // A turn runs until the AI answers or the user stops it.
            crate::runtime::single_agent::NO_ROUND_LIMIT,
            active.token.clone(),
            turn,
            ban_run_command,
            program_resource,
        ));
        let failure = match worker.await {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(format!("{error:#}")),
            Err(error) => Some(format!("task worker stopped unexpectedly: {error}")),
        };
        if let Some(message) = failure {
            let root = state.workspace.root();
            if cancel_check.is_cancelled() {
                tracing::info!(task_id = %task_id, "agent task cancelled by user");
                if let Err(error) = emit(
                    root,
                    &task_id,
                    "turn/end",
                    json!({"turn":turn,"reason":{"kind":"aborted"}}),
                )
                .await
                {
                    tracing::error!(task_id = %task_id, error = %error, "could not record task cancellation");
                }
                if let Err(error) = finish(&state, &task_id, "cancelled").await {
                    tracing::error!(task_id = %task_id, error = %error, "could not finish cancelled task");
                }
            } else {
                tracing::error!(task_id = %task_id, error = %message, "agent task failed");
                if let Err(error) = emit(
                    root,
                    &task_id,
                    "turn/end",
                    json!({
                        "turn": turn,
                        "error": message,
                        "reason": {
                            "kind": "error",
                            "error": { "message": message, "code": "WORKER_FAILED" }
                        }
                    }),
                )
                .await
                {
                    tracing::error!(task_id = %task_id, error = %error, "could not record task failure");
                }
                if let Err(error) = finish(&state, &task_id, "failed").await {
                    tracing::error!(task_id = %task_id, error = %error, "could not finish failed task");
                }
            }
        }
        if let Err(error) = cleanup_finished_task_data(state.workspace.root(), &task_id).await {
            tracing::warn!(task_id = %task_id, error = %error, "could not clean terminal task execution data");
        }
        clear_active_task(&state, &task_id, &active.run_id).await;
        if !active
            .skip_post_hooks
            .load(std::sync::atomic::Ordering::Acquire)
        {
            crate::server::builtin_plugins::blueprint::archivist::on_main_turn_finished(
                state.clone(),
                task_id.clone(),
            );
            crate::server::builtin_plugins::blueprint::observer_daemon::on_task_turn_finished(
                state.clone(),
                task_id.clone(),
            );
        }
    });
}

#[cfg(test)]
mod workspace_file_save_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn save_workspace_file_writes_atomically_and_accepts_windows_separators() {
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("src");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("main.ts");
        std::fs::write(&file, "const a = 1;\r\n").unwrap();

        let (rel, bytes, changed) =
            save_workspace_file_under(dir.path(), None, r"src\main.ts", "const a = 2;\r\n")
                .expect("save should succeed");
        assert_eq!(rel, "src/main.ts");
        assert_eq!(bytes, "const a = 2;\r\n".len());
        assert!(changed);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "const a = 2;\r\n");

        // Saving identical content reports changed = false.
        let (_, _, changed_again) =
            save_workspace_file_under(dir.path(), None, "src/main.ts", "const a = 2;\r\n")
                .expect("no-op save should succeed");
        assert!(!changed_again);
    }

    #[test]
    fn save_workspace_file_rejects_traversal_host_state_secrets_and_oversized() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".codex-workspace-mcp")).unwrap();
        std::fs::write(dir.path().join(".env"), "SECRET=1\n").unwrap();

        let traversal = save_workspace_file_under(dir.path(), None, "../escape.txt", "x");
        assert!(traversal.is_err());

        let state_db = save_workspace_file_under(
            dir.path(),
            None,
            ".codex-workspace-mcp/codex_state.db",
            "corrupt",
        );
        assert!(state_db.is_err());

        let env_write = save_workspace_file_under(dir.path(), None, ".env", "SECRET=2\n");
        assert_eq!(env_write.unwrap_err().0, StatusCode::FORBIDDEN);

        let huge = "a".repeat(MAX_WORKSPACE_FILE_SAVE_BYTES + 1);
        let oversized = save_workspace_file_under(dir.path(), None, "big.txt", &huge);
        assert_eq!(oversized.unwrap_err().0, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn save_workspace_file_uses_chat_fallback_root_when_file_lives_there() {
        let primary = TempDir::new().unwrap();
        let fallback = TempDir::new().unwrap();
        let target = fallback.path().join("notes.md");
        std::fs::write(&target, "# old\n").unwrap();

        let (rel, _, changed) =
            save_workspace_file_under(primary.path(), Some(fallback.path()), "notes.md", "# new\n")
                .expect("fallback save should succeed");
        assert_eq!(rel, "notes.md");
        assert!(changed);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "# new\n");
        assert!(!primary.path().join("notes.md").exists());
    }

    #[test]
    fn save_workspace_file_enforces_unified_binary_and_symlink_chain_guards() {
        let dir = TempDir::new().unwrap();
        let bin_file = dir.path().join("data.bin");
        std::fs::write(&bin_file, b"\x00\x01\x02PNG").unwrap();
        let err = save_workspace_file_under(dir.path(), None, "data.bin", "overwrite")
            .expect_err("binary file must not be overwritten via text editor");
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY);

        #[cfg(unix)]
        {
            let outside = TempDir::new().unwrap();
            std::fs::write(outside.path().join("secret.txt"), "top-secret").unwrap();
            std::os::unix::fs::symlink(outside.path(), dir.path().join("linked_dir")).unwrap();
            let sym_err =
                save_workspace_file_under(dir.path(), None, "linked_dir/secret.txt", "pwned")
                    .expect_err("intermediate directory symlink must be rejected");
            assert_eq!(sym_err.0, StatusCode::FORBIDDEN);
        }
    }
}
#[cfg(test)]
mod archivist_session_meta_tests {
    use super::*;

    #[test]
    fn child_metadata_binds_archived_task_to_separate_project_workspace() {
        let state_dir = tempfile::TempDir::new().unwrap();
        let project_dir = tempfile::TempDir::new().unwrap();
        let conn = open_db(state_dir.path()).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES('parent','p','m','completed',0,0)", []).unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        tx.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,parent_task_id) VALUES('child','p','m','running',0,0,'parent')", []).unwrap();
        let project_workspace = crate::tools::file_edit::display_path(project_dir.path()).replace('\\', "/");
        insert_archivist_session_meta(&tx, "child", &project_workspace, "parent").unwrap();
        tx.commit().unwrap();

        let metadata: (i64, String, String, String) = conn.query_row(
            "SELECT archived,workspace,kind,watched_task_id FROM agent_session_meta WHERE task_id='child'",
            [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        ).unwrap();
        let expected_workspace = crate::tools::file_edit::display_path(project_dir.path()).replace('\\', "/");
        assert_eq!(metadata, (1, expected_workspace, "archivist".into(), "parent".into()));
        assert!(!project_dir.path().join(".codex-workspace-mcp").exists());
    }

    #[test]
    fn read_tasks_prioritizes_pinned_older_sessions_ahead_of_limit() {
        let state_dir = tempfile::TempDir::new().unwrap();
        let conn = open_db(state_dir.path()).unwrap();
        conn.execute_batch(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES
                ('old_pinned','older pinned','m','completed',10,10),
                ('mid_unpinned','mid chat','m','completed',20,20),
                ('new_unpinned','newest chat','m','completed',30,30);
             INSERT INTO agent_session_meta(task_id,pinned,archived) VALUES ('old_pinned',1,0);",
        )
        .unwrap();
        drop(conn);

        let tasks = read_tasks_sync(state_dir.path(), 2).unwrap();
        let ids: Vec<&str> = tasks.iter().filter_map(|t| t["task_id"].as_str()).collect();
        assert_eq!(ids, vec!["old_pinned", "new_unpinned"]);
        assert_eq!(tasks[0]["pinned"], json!(true));
    }
}

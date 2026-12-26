use super::{
    impact::{self, ImpactQuery},
    js_modules,
    knowledge_graph,
    model::*,
    observer_blueprint::*,
    observer_daemon::{self, ObserverConfigPatch},
    package::{graph_view, playbook_view},
    store::Store,
    verify,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

pub(crate) fn router() -> Router {
    Router::new()
        .route("/api/blueprint/projects", post(project_statuses))
        .route("/api/blueprint/state", get(state))
        .route("/api/blueprint/graph", post(create_graph))
        .route(
            "/api/blueprint/graph/{id}",
            get(read_graph).put(update_graph).delete(delete_graph),
        )
        .route("/api/blueprint/graph/{id}/layout", put(save_layout))
        .route("/api/blueprint/playbook", post(create_playbook))
        .route(
            "/api/blueprint/playbook/{id}",
            get(read_playbook)
                .put(update_playbook)
                .delete(delete_playbook),
        )
        .route("/api/blueprint/entities", put(upsert_entities))
        .route(
            "/api/blueprint/entities/{id}",
            axum::routing::delete(delete_entity),
        )
        .route("/api/blueprint/impact", get(read_impact))
        .route("/api/blueprint/verify", get(read_verify))
        .route("/api/blueprint/source", get(read_source))
        .route("/api/blueprint/kg", get(read_knowledge_graph))
        .route("/api/blueprint/search", get(search_kg))
        .route("/api/blueprint/modules/class-metadata", axum::routing::patch(patch_class_metadata))
        .route(
            "/api/blueprint/modules",
            get(list_modules).put(upsert_module).delete(delete_module),
        )
        .route(
            "/api/blueprint/relations",
            get(read_relations).put(upsert_relations).delete(delete_relation),
        )
        .route("/api/blueprint/apply-observer-note", post(apply_observer_note))
        .route("/api/blueprint/inbox/apply-all", post(apply_all_inbox))
        .route("/api/blueprint/inbox/{id}/undo", post(undo_inbox))
        .route("/api/blueprint/inbox", post(submit_inbox))
        .route(
            "/api/blueprint/inbox/{id}",
            put(update_inbox).delete(delete_inbox),
        )
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .route_layer(middleware::from_fn(local_browser))
}

// Same-origin browser only; this router is mounted outside permissive CORS
// and exclusively on a loopback listener.
async fn local_browser(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let local_host = host
        .and_then(|h| h.parse::<axum::http::uri::Authority>().ok())
        .is_some_and(|h| matches!(h.host(), "localhost" | "127.0.0.1" | "[::1]"));
    let origin_ok = headers
        .get(header::ORIGIN)
        .is_none_or(|v| v.to_str().ok().and_then(|v| v.strip_prefix("http://")) == host);
    if !local_host
        || !origin_ok
        || headers
            .get("sec-fetch-site")
            .is_none_or(|v| v != "same-origin")
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Blueprint requires a same-origin local browser"})),
        )
            .into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

#[derive(Deserialize)]
struct Root {
    workspace_root: PathBuf,
}
#[derive(Deserialize)]
struct TurnEvidenceQuery {
    #[serde(default)]
    workspace_root: Option<PathBuf>,
    task_id: String,
    turn: usize,
}
#[derive(Deserialize)]
struct TaskTurnsQuery { #[serde(default)] workspace_root: Option<PathBuf>, task_id: String }

#[derive(Deserialize)]
struct SourceQuery {
    workspace_root: PathBuf,
    file_path: String,
    line_start: usize,
    line_end: Option<usize>,
    context_lines: Option<usize>,
}
#[derive(Deserialize)]
struct Impact {
    workspace_root: PathBuf,
    #[serde(flatten)]
    args: ImpactQuery,
}
#[derive(Deserialize)]
struct Layout {
    nodes: Vec<GraphNode>,
}
#[derive(Deserialize)]
struct ProjectsQuery {
    workspaces: Vec<PathBuf>,
}

async fn project_statuses(Json(args): Json<ProjectsQuery>) -> Response {
    match tokio::task::spawn_blocking(move || scan_project_statuses(args.workspaces)).await {
        Ok(value) => Json(value).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"blueprint project scan failed"})),
        )
            .into_response(),
    }
}

pub(super) fn scan_project_statuses(workspaces: Vec<PathBuf>) -> Value {
    let mut seen = std::collections::BTreeSet::new();
    let mut items = Vec::new();
    for root in workspaces.into_iter().take(64) {
        if !root.is_absolute() {
            continue;
        }
        let key = crate::tools::file_edit::strip_verbatim_prefix(&root)
            .to_string_lossy()
            .into_owned();
        let dedup_key = if cfg!(windows) {
            key.replace('\\', "/").to_ascii_lowercase()
        } else {
            key.clone()
        };
        if !seen.insert(dedup_key) {
            continue;
        }
        let summary = (|| -> Result<Value> {
            let store = Store::open(&root)?;
            let pending_inbox = store
                .inbox()
                .unwrap_or_default()
                .into_iter()
                .filter(|item| item.status == ObserverSubmissionStatus::Pending)
                .count();
            let manifest = store.manifest()?;
            let Some(m) = manifest else {
                return Ok(json!({
                    "workspace_root": key,
                    "exists": false,
                    "status": "unbuilt",
                    "project_kind": null,
                    "graph_count": 0,
                    "playbook_count": 0,
                    "pending_inbox": pending_inbox,
                    "entity_count": 0,
                    "updated_at": null,
                    "last_synced_commit": null,
                    "head_commit": null,
                    "drifted_ports": 0,
                    "missing_ports": 0,
                    "drifted_playbooks": 0,
                    "missing_playbooks": 0,
                    "changed_files": 0,
                    "stale": false
                }));
            };
            let (entities, graphs, playbooks) = contents(&store, Some(&m))?;
            let verify = verify::verify(&store, Some(&m), &entities, &graphs, &playbooks);
            let status = if verify.stale { "stale" } else { "synced" };
            Ok(json!({
                "workspace_root": key,
                "exists": true,
                "status": status,
                "project_kind": m.project_kind,
                "graph_count": m.graphs.len(),
                "playbook_count": m.playbooks.len(),
                "pending_inbox": pending_inbox,
                "entity_count": entities.len(),
                "updated_at": if m.updated_at.is_empty() { Value::Null } else { json!(m.updated_at) },
                "last_synced_commit": m.last_synced_commit,
                "head_commit": verify.head_commit,
                "drifted_ports": verify.drifted_ports,
                "missing_ports": verify.missing_ports,
                "drifted_playbooks": verify.drifted_playbooks,
                "missing_playbooks": verify.missing_playbooks,
                "changed_files": verify.changed_files.len(),
                "stale": verify.stale
            }))
        })()
        .unwrap_or_else(|err| {
            json!({
                "workspace_root": key,
                "exists": false,
                "status": "unbuilt",
                "error": err.to_string(),
                "project_kind": null,
                "graph_count": 0,
                "playbook_count": 0,
                "entity_count": 0,
                "updated_at": null,
                "last_synced_commit": null,
                "head_commit": null,
                "drifted_ports": 0,
                "missing_ports": 0,
                "drifted_playbooks": 0,
                "missing_playbooks": 0,
                "changed_files": 0,
                "stale": false
            })
        });
        items.push(summary);
    }
    json!({ "projects": items })
}

async fn run(root: PathBuf, op: impl FnOnce(&Store) -> Result<Value> + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(move || {
        ensure!(
            root.is_absolute(),
            "workspace_root must be an absolute directory"
        );
        op(&Store::open(&root)?)
    })
    .await
    {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":err.to_string()})),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"blueprint operation failed"})),
        )
            .into_response(),
    }
}
async fn state(Query(Root { workspace_root }): Query<Root>) -> Response {
    run(workspace_root, |store| {
        let manifest = store.manifest()?;
        let (entities, graphs, playbooks) = contents(store, manifest.as_ref())?;
        let verify = verify::verify(store, manifest.as_ref(), &entities, &graphs, &playbooks);
        let mut references = std::collections::BTreeMap::<&str, Vec<&str>>::new();
        for graph in &graphs {
            for node in &graph.nodes {
                references.entry(&node.entity_id).or_default().push(&graph.meta.id);
            }
        }
        let inbox = store.inbox()?;
        Ok(json!({
            "exists": manifest.is_some(),
            "graphs": manifest.as_ref().map(|m| m.graphs.as_slice()).unwrap_or_default(),
            "playbooks": manifest.as_ref().map(|m| m.playbooks.as_slice()).unwrap_or_default(),
            "inbox": inbox,
            "manifest": manifest,
            "entities": entities,
            "verify": verify,
            "references": references
        }))
    }).await
}
fn contents(
    store: &Store,
    manifest: Option<&Manifest>,
) -> Result<(Vec<Entity>, Vec<BlueprintGraph>, Vec<Playbook>)> {
    match manifest {
        Some(m) => Ok((
            store.entities()?.entities,
            store.all_graphs(m)?,
            store.all_playbooks(m)?,
        )),
        None => Ok((Vec::new(), Vec::new(), Vec::new())),
    }
}
async fn read_graph(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| {
        graph_view(store, &id, true)
    })
    .await
}
async fn create_graph(Query(root): Query<Root>, Json(args): Json<GraphUpdate>) -> Response {
    run(root.workspace_root, move |store| {
        let id = args.id.clone().context("id is required")?;
        Ok(serde_json::to_value(store.upsert_graph(&id, args)?)?)
    })
    .await
}
async fn update_graph(
    Query(root): Query<Root>,
    Path(id): Path<String>,
    Json(args): Json<GraphUpdate>,
) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(store.upsert_graph(&id, args)?)?)
    })
    .await
}
async fn delete_graph(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| {
        store.delete_graph(&id)?;
        Ok(json!({"ok":true}))
    })
    .await
}
async fn save_layout(
    Query(root): Query<Root>,
    Path(id): Path<String>,
    Json(args): Json<Layout>,
) -> Response {
    run(root.workspace_root, move |store| {
        store.save_layout(&id, args.nodes)?;
        Ok(json!({"ok":true}))
    })
    .await
}
async fn read_playbook(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| playbook_view(store, &id)).await
}
async fn create_playbook(Query(root): Query<Root>, Json(args): Json<PlaybookUpdate>) -> Response {
    run(root.workspace_root, move |store| {
        let id = args.id.clone().context("id is required")?;
        Ok(serde_json::to_value(store.upsert_playbook(&id, args)?)?)
    })
    .await
}
async fn update_playbook(
    Query(root): Query<Root>,
    Path(id): Path<String>,
    Json(args): Json<PlaybookUpdate>,
) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(store.upsert_playbook(&id, args)?)?)
    })
    .await
}
async fn delete_playbook(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| {
        store.delete_playbook(&id)?;
        Ok(json!({"ok":true}))
    })
    .await
}
async fn upsert_entities(Query(root): Query<Root>, Json(args): Json<EntityUpdate>) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(store.upsert_entities(args)?)?)
    })
    .await
}
async fn delete_entity(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| {
        if store.manifest()?.is_some() {
            store.upsert_entities(EntityUpdate {
                remove_entity_ids: vec![id],
                ..Default::default()
            })?;
        }
        Ok(json!({"ok":true}))
    })
    .await
}
async fn read_impact(Query(q): Query<Impact>) -> Response {
    run(q.workspace_root, move |store| {
        Ok(serde_json::to_value(impact::impact(store, q.args)?)?)
    })
    .await
}
async fn read_verify(Query(root): Query<Root>) -> Response {
    run(root.workspace_root, |store| {
        let manifest = store.manifest()?;
        let (entities, graphs, playbooks) = contents(store, manifest.as_ref())?;
        Ok(serde_json::to_value(verify::verify(
            store,
            manifest.as_ref(),
            &entities,
            &graphs,
            &playbooks,
        ))?)
    })
    .await
}
async fn read_source(Query(q): Query<SourceQuery>) -> Response {
    run(q.workspace_root, move |store| {
        Ok(serde_json::to_value(verify::read_source_snippet(
            store,
            &q.file_path,
            q.line_start,
            q.line_end.unwrap_or(q.line_start),
            q.context_lines.unwrap_or(4),
        )?)?)
    })
    .await
}
async fn submit_inbox(
    Query(root): Query<Root>,
    Json(args): Json<ObserverSubmissionCreate>,
) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(store.submit_observer_note(args)?)?)
    })
    .await
}
async fn update_inbox(
    Query(root): Query<Root>,
    Path(id): Path<String>,
    Json(args): Json<ObserverSubmissionPatch>,
) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(
            store.update_observer_note_status(&id, args)?,
        )?)
    })
    .await
}
async fn delete_inbox(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| {
        store.delete_observer_note(&id)?;
        Ok(json!({"ok":true}))
    })
    .await
}

#[derive(Deserialize)]
struct SearchKgQuery {
    workspace_root: PathBuf,
    query: Option<String>,
    namespace: Option<String>,
    file_path: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct ModuleQuery {
    workspace_root: PathBuf,
    namespace: Option<String>,
}

#[derive(Deserialize)]
struct ModuleUpsertBody {
    namespace: String,
    code: String,
}

#[derive(Deserialize)]
struct RelationsUpsertBody {
    relations: Vec<SemanticRelation>,
    #[serde(default)]
    replace_all: bool,
}

#[derive(Deserialize)]
struct DeleteRelationQuery {
    workspace_root: PathBuf,
    id: String,
}

async fn turn_evidence(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Query(query): Query<TurnEvidenceQuery>,
) -> Response {
    let state_root = state.workspace.root().to_path_buf();
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        let conn = crate::server::agent_service::open_db(&state_root)?;
        let workspace = crate::context::session_browser::task_workspace(&state_root, &query.task_id)
            .or_else(|_| query.workspace_root.clone().filter(|path| path.is_absolute())
                .ok_or_else(|| anyhow::anyhow!("task workspace is not registered")))?;
        let card = super::turn_evidence::read_or_extract(&conn, &workspace, &query.task_id, query.turn)?;
        Ok(serde_json::to_value(card)?)
    }).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(error)) => (StatusCode::BAD_REQUEST, Json(json!({"error":error.to_string()}))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error":"turn evidence lookup failed"}))).into_response(),
    }
}

async fn task_turns(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Query(query): Query<TaskTurnsQuery>,
) -> Response {
    let state_root = state.workspace.root().to_path_buf();
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        let _workspace = crate::context::session_browser::task_workspace(&state_root, &query.task_id)
            .or_else(|_| query.workspace_root.clone().filter(|path| path.is_absolute())
                .ok_or_else(|| anyhow::anyhow!("task workspace is not registered")))?;
        let conn = crate::server::agent_service::open_db(&state_root)?;
        super::turn_evidence::task_turns(&conn, &query.task_id)
    }).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(error)) => (StatusCode::BAD_REQUEST, Json(json!({"error":error.to_string()}))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error":"task turn lookup failed"}))).into_response(),
    }
}

async fn read_knowledge_graph(Query(root): Query<Root>) -> Response {
    run(root.workspace_root, |store| {
        let kg = knowledge_graph::build_knowledge_graph(store)?;
        let (modules, module_errors) = knowledge_graph::load_parsed_modules(store);
        Ok(json!({
            "kg": kg,
            "modules": modules,
            "module_errors": module_errors
        }))
    })
    .await
}

async fn search_kg(Query(q): Query<SearchKgQuery>) -> Response {
    run(q.workspace_root, move |store| {
        knowledge_graph::search_knowledge_graph(
            store,
            q.query.as_deref(),
            q.namespace.as_deref(),
            q.file_path.as_deref(),
            q.limit.unwrap_or(20),
        )
    })
    .await
}

async fn list_modules(Query(q): Query<ModuleQuery>) -> Response {
    run(q.workspace_root, move |store| {
        if let Some(ns) = q.namespace.as_deref().filter(|s| !s.trim().is_empty()) {
            let module = store.read_js_module(ns)?.context("module not found")?;
            let parsed = js_modules::parse_js_module(&module.namespace, &module.code)?;
            return super::ast_patch::module_value(parsed);
        }
        let (modules, errors) = knowledge_graph::load_parsed_modules(store);
        Ok(json!({ "modules": modules, "errors": errors }))
    })
    .await
}

async fn patch_class_metadata(
    Query(root): Query<Root>,
    Json(body): Json<super::ast_patch::MetadataPatch>,
) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(store.patch_class_metadata(body)?)?)
    }).await
}

async fn upsert_module(
    Query(root): Query<Root>,
    Json(body): Json<ModuleUpsertBody>,
) -> Response {
    run(root.workspace_root, move |store| {
        let parsed = store.upsert_js_module(&body.namespace, &body.code)?;
        Ok(serde_json::to_value(parsed)?)
    })
    .await
}

async fn delete_module(Query(q): Query<ModuleQuery>) -> Response {
    run(q.workspace_root, move |store| {
        let ns = q.namespace.as_deref().context("namespace is required")?;
        store.delete_js_module(ns)?;
        Ok(json!({ "ok": true }))
    })
    .await
}

async fn read_relations(Query(root): Query<Root>) -> Response {
    run(root.workspace_root, |store| {
        Ok(serde_json::to_value(store.relations()?)?)
    })
    .await
}

async fn upsert_relations(
    Query(root): Query<Root>,
    Json(body): Json<RelationsUpsertBody>,
) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(
            store.upsert_relations(body.relations, body.replace_all)?,
        )?)
    })
    .await
}

async fn delete_relation(Query(q): Query<DeleteRelationQuery>) -> Response {
    run(q.workspace_root, move |store| {
        Ok(serde_json::to_value(store.delete_relation(&q.id)?)?)
    })
    .await
}

async fn apply_observer_note(
    Query(root): Query<Root>,
    Json(args): Json<ObserverSubmissionCreate>,
) -> Response {
    run(root.workspace_root, move |store| {
        store.apply_observer_note(args)
    })
    .await
}

async fn undo_inbox(Query(root): Query<Root>, Path(id): Path<String>) -> Response {
    run(root.workspace_root, move |store| {
        Ok(serde_json::to_value(store.undo_observer_note(&id)?)?)
    })
    .await
}

async fn apply_all_inbox(Query(root): Query<Root>) -> Response {
    run(root.workspace_root, |store| store.apply_all_pending_inbox()).await
}

// ============================================================================
// Kernel Observer Daemon Control API (loopback + same-origin, zero localStorage)
// ============================================================================

pub(crate) fn observer_router(state: crate::server::agent_service::AgentServiceState) -> Router {
    Router::new()
        .route(
            "/api/blueprint/observer/config",
            get(get_observer_config).put(put_observer_config),
        )
        .route("/api/blueprint/observer/state", get(get_observer_state))
        .route("/api/blueprint/observer/inspect", post(post_observer_inspect))
        .route("/api/blueprint/observer/chat", post(post_observer_chat))
        .route("/api/blueprint/observer/dismiss", post(post_observer_dismiss))
        .route("/api/blueprint/observer/goal", post(post_observer_goal))
        .route("/api/blueprint/observer/reset", post(post_observer_reset))
        .route("/agent/blueprint/turn-evidence", get(turn_evidence))
        .route("/agent/blueprint/task-turns", get(task_turns))
        .with_state(state)
        .layer(DefaultBodyLimit::max(512 * 1024))
        .route_layer(middleware::from_fn(local_browser))
}

#[derive(Deserialize)]
struct ObserverStateQuery {
    watched_task_id: String,
}

#[derive(Deserialize)]
struct ObserverInspectBody {
    watched_task_id: String,
    #[serde(default)]
    trigger_kind: Option<String>,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Deserialize)]
struct ObserverChatBody {
    watched_task_id: String,
    message: String,
}

#[derive(Deserialize)]
struct ObserverDismissBody {
    watched_task_id: String,
    suggestion_id: String,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Deserialize)]
struct ObserverResetBody {
    watched_task_id: String,
}

async fn get_observer_config(
    State(state): State<crate::server::agent_service::AgentServiceState>,
) -> Response {
    let root = state.workspace.root().to_path_buf();
    match tokio::task::spawn_blocking(move || observer_daemon::load_config(&root)).await {
        Ok(Ok(cfg)) => Json(json!({ "config": cfg })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "observer config read failed" }))).into_response(),
    }
}

async fn put_observer_config(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Json(patch): Json<ObserverConfigPatch>,
) -> Response {
    let root = state.workspace.root().to_path_buf();
    match tokio::task::spawn_blocking(move || observer_daemon::update_config(&root, patch)).await {
        Ok(Ok(cfg)) => Json(json!({ "config": cfg })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "observer config update failed" }))).into_response(),
    }
}

async fn get_observer_state(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Query(q): Query<ObserverStateQuery>,
) -> Response {
    let root = state.workspace.root().to_path_buf();
    let watched = q.watched_task_id;
    match tokio::task::spawn_blocking(move || -> Result<Value> {
        let config = observer_daemon::load_config(&root)?;
        let link = observer_daemon::load_link(&root, &watched)?;
        let observer_status: String = link
            .observer_task_id
            .as_deref()
            .and_then(|obs_id| {
                let conn = crate::server::agent_service::open_db(&root).ok()?;
                conn.query_row(
                    "SELECT status FROM agent_tasks WHERE id = ?1",
                    [obs_id],
                    |r| r.get::<_, String>(0),
                )
                .ok()
            })
            .unwrap_or_default();
        Ok(json!({ "config": config, "link": link, "observer_status": observer_status }))
    })
    .await
    {
        Ok(Ok(val)) => Json(val).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "observer state read failed" }))).into_response(),
    }
}

async fn post_observer_inspect(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Json(body): Json<ObserverInspectBody>,
) -> Response {
    let kind = body
        .trigger_kind
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "manual".to_owned());
    match observer_daemon::trigger_inspect(state, body.watched_task_id, kind, body.detail).await {
        Ok(observer_task_id) => Json(json!({ "observer_task_id": observer_task_id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn post_observer_chat(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Json(body): Json<ObserverChatBody>,
) -> Response {
    match observer_daemon::dispatch_observer_prompt(
        state,
        body.watched_task_id,
        body.message,
        None,
        false,
    )
    .await
    {
        Ok(observer_task_id) => Json(json!({ "observer_task_id": observer_task_id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

#[derive(Deserialize)]
struct ObserverGoalBody {
    watched_task_id: String,
    op: String,
    #[serde(default)]
    goal: Option<String>,
    #[serde(default)]
    max_auto_turns: Option<i64>,
}

async fn post_observer_goal(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Json(body): Json<ObserverGoalBody>,
) -> Response {
    let root = state.workspace.root().to_path_buf();
    let watched = body.watched_task_id.clone();
    let op = body.op.clone();
    let goal = body.goal.clone();
    let max_turns = body.max_auto_turns;
    let res = tokio::task::spawn_blocking(move || {
        observer_daemon::apply_goal_action(&root, &watched, &op, goal.as_deref(), max_turns)
    })
    .await;
    match res {
        Ok(Ok(link)) => Json(json!({ "link": link })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "observer goal update failed" }))).into_response(),
    }
}

async fn post_observer_dismiss(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Json(body): Json<ObserverDismissBody>,
) -> Response {
    let root = state.workspace.root().to_path_buf();
    match tokio::task::spawn_blocking(move || {
        observer_daemon::dismiss_suggestion(
            &root,
            &body.watched_task_id,
            &body.suggestion_id,
            body.title.as_deref(),
        )
    })
    .await
    {
        Ok(Ok(link)) => Json(json!({ "link": link })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "observer dismiss failed" }))).into_response(),
    }
}

async fn post_observer_reset(
    State(state): State<crate::server::agent_service::AgentServiceState>,
    Json(body): Json<ObserverResetBody>,
) -> Response {
    let root = state.workspace.root().to_path_buf();
    match tokio::task::spawn_blocking(move || observer_daemon::reset_link(&root, &body.watched_task_id)).await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "observer reset failed" }))).into_response(),
    }
}

#[cfg(test)]
mod turn_evidence_route_tests {
    use super::*;

    #[tokio::test]
    async fn missing_daily_report_route_does_not_inherit_blueprint_guard() {
        let state_dir = tempfile::TempDir::new().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = crate::server::agent_service::tests::test_state(state_dir.path(), address);
        let app = Router::new().merge(router()).merge(observer_router(state));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::new();
        let response = client.post(format!("http://{address}/api/daily-report/login"))
            .send().await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let response = client.get(format!("http://{address}/api/blueprint/state"))
            .send().await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        server.abort();
    }

    #[tokio::test]
    async fn evidence_endpoints_use_host_state_db_and_enforce_same_origin() {
        let state_dir = tempfile::TempDir::new().unwrap();
        let project_dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(project_dir.path().join("src")).unwrap();
        std::fs::write(project_dir.path().join("src/lib.rs"), "pub struct ProjectCode;\n").unwrap();
        {
            let conn = crate::server::agent_service::open_db(state_dir.path()).unwrap();
            conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES('route-task','p','m','completed',0,0)", []).unwrap();
            conn.execute("INSERT INTO agent_session_meta(task_id,workspace,kind) VALUES('route-task',?1,'code')", [project_dir.path().to_string_lossy().as_ref()]).unwrap();
            conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data,node_id) VALUES('route-task',1,1,'user/message',?1,'request')", [json!({"turn":1,"message":{"content":"inspect project source"}}).to_string()]).unwrap();
            conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data,node_id) VALUES('route-task',2,2,'tool/call',?1,'request')", [json!({"turn":1,"name":"io.read","arguments":{"path":"src/lib.rs"}}).to_string()]).unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = crate::server::agent_service::tests::test_state(state_dir.path(), address);
        let server = tokio::spawn(async move { axum::serve(listener, observer_router(state)).await.unwrap(); });
        let client = reqwest::Client::new();
        let base = format!("http://{address}/agent/blueprint");
        for endpoint in [
            format!("{base}/turn-evidence?task_id=route-task&turn=1"),
            format!("{base}/task-turns?task_id=route-task"),
        ] {
            let denied = client.get(&endpoint).send().await.unwrap();
            assert_eq!(denied.status(), reqwest::StatusCode::FORBIDDEN);
            let allowed = client.get(endpoint)
                .header("origin", format!("http://{address}"))
                .header("sec-fetch-site", "same-origin")
                .send().await.unwrap();
            assert_eq!(allowed.status(), reqwest::StatusCode::OK);
            let body: Value = allowed.json().await.unwrap();
            assert!(body.get("turns").is_some() || body["read_files"].as_array().unwrap().iter().any(|path| path == "src/lib.rs"));
        }
        assert!(!project_dir.path().join(".codex-workspace-mcp").exists());
        server.abort();
    }
}

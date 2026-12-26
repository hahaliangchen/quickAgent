//! Native in-process built-in plugin embedding QuickAgent's pure-CPU HermitCrab
//! Incremental Geometric Memory & Self-Asking Retrieval Engine (`qa-hermitcrab`).
//!
//! Architecture (Windows / Linux / macOS / Kylin ARM64):
//!   - **Zero child processes, zero external `.exe`, zero Python, zero local TCP ports**:
//!     runs directly in-process inside QuickAgent via `qa_hermitcrab::WorkspaceEnginePool`
//!     backed by per-workspace SQLite WAL (`<brain_dir>/ws_<hash>.sqlite`).
//!   - **Hot path (`< 1-2 ms`, 0 LLM tokens)**: `recall` / `check_conflict` / `ingest` /
//!     `invalidate` run purely on CPU via `tokio::task::spawn_blocking`.
//!   - **Self-asking Teacher loop (HTTP + HTTPS via QuickAgent `reqwest`)**:
//!     whenever `recall` detects uncertainty (OOV blind spot, low sparse `ReLU²` score,
//!     or ambiguous tie) and the user configured a Teacher LLM in `设置 → 专用模型`
//!     (e.g. local `http://10.10.10.201:12891/v1` `qwen4-35b-a3b` or HTTPS DeepSeek),
//!     the engine queues the question asynchronously, asks the Teacher without holding
//!     the SQLite lock, and only commits lessons that pass strict original-blueprint
//!     self-verification (with `0-bit` rollback on rejection).

use crate::server::{
    ai_proxy::HermitCrabTeacherRoute,
    builtin_plugins::ToolHandler,
    plugin_protocol::{NativeContributions, NativeTool, ToolPermission},
    skill_packages::Package,
};
use anyhow::{Context, Result, anyhow, bail};
use qa_hermitcrab::{
    InvalidateRequest, MemoryRecordInput, RecallRequest, TrajectoryInput, WorkspaceEnginePool,
    build_teacher_prompt_messages, norm_ws_key, parse_teacher_lesson_response,
    sync_workspace_sources,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::Duration,
};

static INPROCESS_POOL: LazyLock<Mutex<WorkspaceEnginePool>> =
    LazyLock::new(|| Mutex::new(WorkspaceEnginePool::new()));
static TEACHER_INFLIGHT: LazyLock<Mutex<HashSet<(PathBuf, String)>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static TEACHER_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

#[derive(Debug, Clone, Default, Deserialize)]
struct SmartSearchConfig {
    brain_dir: Option<String>,
}

fn load_config(workspace_root: &Path) -> SmartSearchConfig {
    let cfg_path = workspace_root.join(".quickagent/smart-search.json");
    let mut cfg = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<SmartSearchConfig>(&s).ok())
        .unwrap_or_default();
    if let Ok(bd) = std::env::var("SMART_SEARCH_BRAIN_DIR")
        && !bd.trim().is_empty()
    {
        cfg.brain_dir = Some(bd.trim().to_owned());
    }
    cfg
}

pub(crate) fn default_user_brain_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA")
            && !appdata.trim().is_empty()
        {
            return crate::tools::file_edit::strip_verbatim_prefix(Path::new(&appdata))
                .join("QuickAgent")
                .join("smart_search_brain");
        }
        if let Ok(profile) = std::env::var("USERPROFILE")
            && !profile.trim().is_empty()
        {
            return crate::tools::file_edit::strip_verbatim_prefix(Path::new(&profile))
                .join(".quickagent")
                .join("smart_search_brain");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("QuickAgent")
                .join("smart_search_brain");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg)
                .join("quickagent")
                .join("smart_search_brain");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("quickagent")
                .join("smart_search_brain");
        }
    }
    std::env::temp_dir().join("quickagent_smart_search_brain")
}

fn resolve_config_path(raw: &str, workspace_root: &Path) -> PathBuf {
    let trimmed = raw.trim();
    let stripped = crate::tools::file_edit::strip_verbatim_prefix(Path::new(trimmed));
    if stripped.is_absolute() {
        stripped
    } else {
        crate::tools::file_edit::strip_verbatim_prefix(&workspace_root.join(stripped))
    }
}

fn resolve_brain_dir(cfg: &SmartSearchConfig, workspace_root: &Path) -> PathBuf {
    cfg.brain_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| resolve_config_path(s, workspace_root))
        .unwrap_or_else(default_user_brain_dir)
}

fn normalize_workspace_root(
    workspace: &crate::tools::Workspace,
    override_root: Option<&str>,
) -> Result<PathBuf> {
    let raw = match override_root.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => PathBuf::from(s),
        None => workspace.root().to_path_buf(),
    };
    let canon = raw.canonicalize().unwrap_or(raw);
    Ok(crate::tools::file_edit::strip_verbatim_prefix(&canon))
}

fn normalize_rel_posix(raw: &str) -> String {
    raw.trim().replace('\\', "/").trim_start_matches("./").to_owned()
}

fn teacher_http_client() -> &'static reqwest::Client {
    TEACHER_HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(45))
            .build()
            .expect("hermitcrab teacher reqwest client")
    })
}

fn teacher_chat_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_owned()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

pub(crate) fn shutdown_inprocess_pool() {
    if let Ok(mut guard) = INPROCESS_POOL.lock() {
        guard.clear();
    }
}

/// Drain pending `teacher_questions` for `(brain_dir, workspace_root)` asynchronously using
/// QuickAgent's native `reqwest` client (supports both local HTTP & remote HTTPS teachers)
/// without holding `INPROCESS_POOL`'s mutex across network I/O.
async fn drain_teacher_queue_for_workspace(
    brain_dir: PathBuf,
    workspace_root: String,
    route: HermitCrabTeacherRoute,
    max_items: usize,
) -> Result<Value> {
    let ws_key = norm_ws_key(&workspace_root);
    let inflight_key = (brain_dir.clone(), ws_key.clone());
    {
        let mut inflight = TEACHER_INFLIGHT
            .lock()
            .map_err(|_| anyhow!("teacher inflight lock poisoned"))?;
        if !inflight.insert(inflight_key.clone()) {
            return Ok(json!({ "ok": true, "processed": 0, "skipped": "already_running" }));
        }
    }
    struct InflightGuard((PathBuf, String));
    impl Drop for InflightGuard {
        fn drop(&mut self) {
            if let Ok(mut set) = TEACHER_INFLIGHT.lock() {
                set.remove(&self.0);
            }
        }
    }
    let _guard = InflightGuard(inflight_key);

    let bd_snap = brain_dir.clone();
    let ws_snap = workspace_root.clone();
    let (pending, catalog) = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut pool = INPROCESS_POOL
            .lock()
            .map_err(|_| anyhow!("hermitcrab pool lock poisoned"))?;
        let eng = pool
            .get_or_open(&bd_snap, &ws_snap)
            .map_err(|e| anyhow!(e))?;
        let pending = eng.list_teacher_questions(true).map_err(|e| anyhow!(e))?;
        let catalog = eng.blueprint_catalog_lines(140);
        Ok((pending, catalog))
    })
    .await??;

    if pending.is_empty() {
        return Ok(json!({ "ok": true, "processed": 0, "accepted": 0, "rejected": 0 }));
    }

    let endpoint = teacher_chat_endpoint(&route.url);
    let client = teacher_http_client();
    let mut processed = 0usize;
    let mut accepted = 0usize;
    let mut rejected = 0usize;
    let mut failed = 0usize;

    for pq in pending.into_iter().take(max_items.max(1)) {
        processed += 1;
        let body = build_teacher_prompt_messages(&route.model, &pq, &catalog);
        let mut req = client.post(&endpoint).json(&body);
        if let Some(key) = route.api_key.as_deref()
            && !key.is_empty()
        {
            req = req.bearer_auth(key);
        }
        let resp = match req.send().await {
            Ok(r) if r.status().is_success() => match r.json::<Value>().await {
                Ok(v) => v,
                Err(err) => {
                    tracing::warn!(question_id = %pq.question_id, error = %err, "hermitcrab teacher JSON decode failed");
                    failed += 1;
                    continue;
                }
            },
            Ok(r) => {
                tracing::warn!(question_id = %pq.question_id, status = %r.status(), "hermitcrab teacher HTTP error");
                failed += 1;
                continue;
            }
            Err(err) => {
                tracing::warn!(question_id = %pq.question_id, error = %err, "hermitcrab teacher request failed");
                failed += 1;
                continue;
            }
        };
        let Some(content) = resp["choices"][0]["message"]["content"].as_str() else {
            failed += 1;
            continue;
        };
        let (target_ref, lesson) = match parse_teacher_lesson_response(&pq, content) {
            Ok(pair) => pair,
            Err(err) => {
                tracing::warn!(question_id = %pq.question_id, error = %err, "hermitcrab teacher response parse failed");
                failed += 1;
                continue;
            }
        };

        let bd_commit = brain_dir.clone();
        let ws_commit = workspace_root.clone();
        let qid = pq.question_id.clone();
        let query = pq.query.clone();
        let commit_res = tokio::task::spawn_blocking(move || -> Result<bool> {
            let mut pool = INPROCESS_POOL
                .lock()
                .map_err(|_| anyhow!("hermitcrab pool lock poisoned"))?;
            let eng = pool
                .get_or_open(&bd_commit, &ws_commit)
                .map_err(|e| anyhow!(e))?;
            let rep = eng
                .verify_and_commit_teacher_lesson(&qid, lesson, &query, &target_ref, &[])
                .map_err(|e| anyhow!(e))?;
            Ok(rep.accepted)
        })
        .await?;

        match commit_res {
            Ok(true) => accepted += 1,
            Ok(false) => rejected += 1,
            Err(err) => {
                tracing::warn!(question_id = %pq.question_id, error = %err, "hermitcrab teacher lesson commit failed");
                failed += 1;
            }
        }
    }

    Ok(json!({
        "ok": true,
        "processed": processed,
        "accepted": accepted,
        "rejected": rejected,
        "failed": failed
    }))
}

fn dispatch_sync_action(
    brain_dir: &Path,
    workspace_root: &str,
    method: &str,
    args: &Value,
    teacher_route: Option<&HermitCrabTeacherRoute>,
) -> Result<(Value, bool)> {
    let mut pool = INPROCESS_POOL
        .lock()
        .map_err(|_| anyhow!("hermitcrab pool lock poisoned"))?;
    let eng = pool
        .get_or_open(brain_dir, workspace_root)
        .map_err(|e| anyhow!(e))?;

    let mut trigger_teacher_drain = false;
    let out = match method {
        "recall" | "locate" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("missing required field: query"))?;
            let top_k = args.get("top_k").and_then(Value::as_u64).unwrap_or(6) as usize;
            let scope = args.get("scope").and_then(Value::as_str).map(str::to_string);
            let source_kind = args
                .get("source_kind")
                .and_then(Value::as_str)
                .map(str::to_string);
            let include_stale = args
                .get("include_stale")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let auto_refresh = args
                .get("auto_refresh")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if auto_refresh {
                // O(1) watermark check (~0.1 ms when unchanged); keeps bottom-layer code symbol
                // vectors & live line numbers + Blueprint CodeKG bindings always synchronized!
                eng.sync_code_vectors(Path::new(workspace_root));
            }
            let resp = eng.recall(&RecallRequest {
                query: query.to_string(),
                scope,
                source_kind,
                include_stale,
                top_k,
            });
            let mut queued_qid: Option<String> = None;
            if teacher_route.is_some()
                && !resp.confident
                && let Ok(Some(qid)) = eng.queue_teacher_question_if_uncertain(&resp)
            {
                queued_qid = Some(qid);
                trigger_teacher_drain = true;
            }
            let mut val = serde_json::to_value(resp)?;
            if let Some(qid) = queued_qid
                && let Some(obj) = val.as_object_mut()
            {
                obj.insert("teacher_question_queued".into(), Value::String(qid));
            }
            val
        }
        "ingest" => {
            let input: MemoryRecordInput =
                serde_json::from_value(args.clone()).context("invalid ingest arguments")?;
            let rep = eng.ingest(input).map_err(|e| anyhow!(e))?;
            serde_json::to_value(rep)?
        }
        "learn" => {
            let topic = args
                .get("topic")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let lesson = args
                .get("lesson")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("missing required field: lesson"))?
                .to_owned();
            let mut anchors = Vec::new();
            if let Some(hf) = args
                .get("hit_file")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                if let Some(hs) = args
                    .get("hit_symbol")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    anchors.push(format!("{hf}#{hs}"));
                } else {
                    anchors.push(hf.to_owned());
                }
            }
            let trajs: Vec<TrajectoryInput> = args
                .get("trajectories")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let rep = eng
                .ingest(MemoryRecordInput {
                    record_id: String::new(),
                    scope: args
                        .get("scope")
                        .and_then(Value::as_str)
                        .unwrap_or("project")
                        .into(),
                    source_kind: "decision".into(),
                    source_ref: format!("lesson:{topic}"),
                    title: topic,
                    content: lesson,
                    anchors,
                    tags: vec![],
                    code_hash: None,
                    timestamp_unix: None,
                    trajectories: trajs,
                })
                .map_err(|e| anyhow!(e))?;
            serde_json::to_value(rep)?
        }
        "feedback" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let lesson = args
                .get("lesson")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let hit_file = args.get("hit_file").and_then(Value::as_str).unwrap_or("");
            let hit_symbol = args.get("hit_symbol").and_then(Value::as_str).unwrap_or("");
            let mut anchors = Vec::new();
            if !hit_file.is_empty() {
                if !hit_symbol.is_empty() {
                    anchors.push(format!("{hit_file}#{hit_symbol}"));
                } else {
                    anchors.push(hit_file.to_owned());
                }
            }
            let content = if lesson.is_empty() {
                format!("{query} -> {}", anchors.join(", "))
            } else {
                format!("{query}\n{lesson}")
            };
            let rep = eng
                .ingest(MemoryRecordInput {
                    record_id: String::new(),
                    scope: "project".into(),
                    source_kind: "work_memory".into(),
                    source_ref: anchors
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "feedback".into()),
                    title: query,
                    content,
                    anchors,
                    tags: if hit_symbol.is_empty() {
                        vec![]
                    } else {
                        vec![hit_symbol.to_owned()]
                    },
                    code_hash: None,
                    timestamp_unix: None,
                    trajectories: vec![],
                })
                .map_err(|e| anyhow!(e))?;
            serde_json::to_value(rep)?
        }
        "check_conflict" => {
            let input: MemoryRecordInput =
                serde_json::from_value(args.clone()).context("invalid check_conflict arguments")?;
            let conflicts = eng.check_conflict(&input);
            json!({
                "has_conflict": !conflicts.is_empty(),
                "conflicts": conflicts
            })
        }
        "invalidate" => {
            let req: InvalidateRequest =
                serde_json::from_value(args.clone()).context("invalid invalidate arguments")?;
            let rep = eng.invalidate(&req).map_err(|e| anyhow!(e))?;
            serde_json::to_value(rep)?
        }
        "sync_blueprint" | "train_from_blueprint" | "index" => {
            let ws_path = Path::new(workspace_root);
            let bp_override = args
                .get("blueprint_dir")
                .and_then(Value::as_str)
                .map(Path::new);
            sync_workspace_sources(eng, ws_path, bp_override).map_err(|e| anyhow!(e))?
        }
        "status" => {
            eng.sync_code_vectors(Path::new(workspace_root));
            let st = eng.status();
            let pending_questions = eng
                .list_teacher_questions(true)
                .map(|q| q.len())
                .unwrap_or(0);
            json!({
                "ok": true,
                "engine": "hermitcrab-rust-inprocess",
                "status": st,
                "teacher": {
                    "enabled": teacher_route.is_some(),
                    "mode": teacher_route.map(|r| r.mode.as_str()).unwrap_or("off"),
                    "model": teacher_route.map(|r| r.model.as_str()).unwrap_or(""),
                    "pending_questions": pending_questions
                }
            })
        }
        other => bail!("unsupported smart_search method `{other}`"),
    };
    Ok((out, trigger_teacher_drain))
}

async fn dispatch_to_engine(
    cfg: &SmartSearchConfig,
    workspace_root: &Path,
    method: &str,
    payload: &Value,
) -> Result<(Value, &'static str)> {
    let brain_dir = resolve_brain_dir(cfg, workspace_root);
    let ws_display = payload
        .get("workspace_root")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| crate::tools::file_edit::display_path(workspace_root));
    let teacher_route = crate::server::ai_proxy::current_hermitcrab_teacher_route();

    if method == "process_teacher_queue" {
        let Some(route) = teacher_route else {
            return Ok((
                json!({ "ok": true, "processed": 0, "skipped": "teacher_off" }),
                "in-process",
            ));
        };
        let max_items = payload
            .get("max_items")
            .and_then(Value::as_u64)
            .unwrap_or(4) as usize;
        let res = drain_teacher_queue_for_workspace(brain_dir, ws_display, route, max_items).await?;
        return Ok((res, "in-process"));
    }

    let method_owned = method.to_owned();
    let payload_owned = payload.clone();
    let bd_run = brain_dir.clone();
    let ws_run = ws_display.clone();
    let route_run = teacher_route.clone();
    let (res, trigger_drain) = tokio::task::spawn_blocking(move || {
        dispatch_sync_action(&bd_run, &ws_run, &method_owned, &payload_owned, route_run.as_ref())
    })
    .await??;

    if trigger_drain && let Some(route) = teacher_route {
        tokio::spawn(async move {
            let _ = drain_teacher_queue_for_workspace(brain_dir, ws_display, route, 4).await;
        });
    }

    Ok((res, "in-process"))
}

async fn execute(
    workspace: Arc<crate::tools::Workspace>,
    method: String,
    mut args: Value,
) -> Result<Value> {
    let root = normalize_workspace_root(&workspace, args["workspace_root"].as_str())?;
    let root_display = crate::tools::file_edit::display_path(&root);
    let cfg = load_config(&root);

    let obj = args
        .as_object_mut()
        .context("smart_search arguments must be a JSON object")?;
    obj.insert("workspace_root".to_owned(), Value::String(root_display));
    if let Some(hf) = obj
        .get("hit_file")
        .and_then(Value::as_str)
        .map(normalize_rel_posix)
    {
        obj.insert("hit_file".to_owned(), Value::String(hf));
    }

    let (mut res, transport) = dispatch_to_engine(&cfg, &root, &method, &args).await?;
    if let Some(map) = res.as_object_mut() {
        map.insert("transport".to_owned(), Value::String(transport.to_owned()));
    }
    Ok(res)
}

/// Fire-and-forget background hook invoked when `.quickagent/blueprint/` is updated so
/// newly archived blueprint classes/rules automatically refresh the in-process HermitCrab brain.
#[cfg(not(test))]
pub(crate) fn spawn_background_blueprint_train(workspace_root: PathBuf) {
    tokio::spawn(async move {
        let canon = workspace_root.canonicalize().unwrap_or(workspace_root);
        let root = crate::tools::file_edit::strip_verbatim_prefix(&canon);
        let cfg = load_config(&root);
        let payload = json!({
            "workspace_root": crate::tools::file_edit::display_path(&root)
        });
        let _ = dispatch_to_engine(&cfg, &root, "train_from_blueprint", &payload).await;
    });
}

/// Fire-and-forget background flywheel hook invoked when a high-value turn finishes archiving:
/// ingests `(user_intent <-> assistant_summary + touched_blueprint + anchors)` into the workspace
/// HermitCrab incremental SQLite store, and optionally refreshes Blueprint modules/relations.
#[cfg(not(test))]
pub(crate) fn spawn_background_turn_ingest(
    workspace_root: PathBuf,
    mut record_payload: Value,
    also_sync_blueprint: bool,
) {
    tokio::spawn(async move {
        let canon = workspace_root.canonicalize().unwrap_or(workspace_root);
        let root = crate::tools::file_edit::strip_verbatim_prefix(&canon);
        let cfg = load_config(&root);
        let ws_display = crate::tools::file_edit::display_path(&root);
        if let Some(obj) = record_payload.as_object_mut() {
            obj.insert("workspace_root".to_owned(), Value::String(ws_display.clone()));
        }
        let _ = dispatch_to_engine(&cfg, &root, "ingest", &record_payload).await;
        if also_sync_blueprint {
            let sync_payload = json!({ "workspace_root": ws_display });
            let _ = dispatch_to_engine(&cfg, &root, "sync_blueprint", &sync_payload).await;
        }
    });
}

/// Fire-and-forget background drift-invalidation hook invoked after `blueprint__prune_stale`
/// drops dead entities/relations so HermitCrab immediately marks vanished facts stale.
#[cfg(not(test))]
pub(crate) fn spawn_background_invalidate(
    workspace_root: PathBuf,
    record_ids: Vec<String>,
    anchor_paths: Vec<String>,
) {
    if record_ids.is_empty() && anchor_paths.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let canon = workspace_root.canonicalize().unwrap_or(workspace_root);
        let root = crate::tools::file_edit::strip_verbatim_prefix(&canon);
        let cfg = load_config(&root);
        let ws_display = crate::tools::file_edit::display_path(&root);
        for rec_id in record_ids {
            let payload = json!({
                "workspace_root": ws_display,
                "record_id": rec_id,
            });
            let _ = dispatch_to_engine(&cfg, &root, "invalidate", &payload).await;
        }
        for anchor in anchor_paths {
            let payload = json!({
                "workspace_root": ws_display,
                "anchor_path": anchor,
            });
            let _ = dispatch_to_engine(&cfg, &root, "invalidate", &payload).await;
        }
    });
}

pub fn package() -> Result<Package> {
    let definitions: Vec<Value> = serde_json::from_str(include_str!("tools.json"))?;
    let mut tools = BTreeMap::new();
    for definition in definitions {
        let name = definition["name"]
            .as_str()
            .context("tool name missing")?
            .to_owned();
        let handler: ToolHandler = Arc::new(|workspace, name, args| {
            Box::pin(async move {
                let method = name
                    .strip_prefix("smart_search__")
                    .context("invalid smart_search method")?
                    .to_owned();
                execute(workspace, method, args).await
            })
        });
        // ReadOnly permission: never modifies project source files (updates only local brain SQLite).
        tools.insert(
            name,
            NativeTool {
                definition,
                handler,
                permission: ToolPermission::ReadOnly,
            },
        );
    }
    let root = crate::resources::root();
    crate::server::skill_packages::load_builtin(
        &root.join("src/server/builtin_plugins/smart_search"),
        Arc::new(NativeContributions {
            tools,
            frontend_entries: vec![],
            on_unmount: Some(Arc::new(shutdown_inprocess_pool)),
        }),
    )
}

#[cfg(test)]
mod tests;

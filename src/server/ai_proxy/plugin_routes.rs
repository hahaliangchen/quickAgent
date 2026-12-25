//! Skill packages, remote package sessions, local API proxy, native UI launch, and studio action bus.

use super::config::*;
use super::settings_api::{shell_response, trusted_settings_request};
use crate::server::{builtin_plugins, external_models, local_api_proxy, plugin_runtime};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tracing::info;

#[derive(Clone)]
pub(super) struct AiProxyState {
    pub(super) config: Arc<RwLock<AiProxyConfig>>,
    pub(super) config_path: std::path::PathBuf,
    pub(super) settings_write: Arc<Mutex<()>>,
    pub(super) client: Client,
    pub(super) local_api_client: Client,
    pub(super) runtime: Arc<plugin_runtime::PluginRuntime>,
    pub(super) listen_addr: Option<std::net::SocketAddr>,
    pub(super) studio_contexts: Arc<RwLock<HashMap<String, Value>>>,
}

pub(super) async fn plugin_tree(State(state): State<AiProxyState>) -> Json<Value> {
    let events = state
        .runtime
        .service::<builtin_plugins::LifecycleLog>(plugin_runtime::ROOT, "plugin-events")
        .map(|log| log.snapshot())
        .unwrap_or_default();
    let mcp_servers = state.runtime.service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .map(|catalog| catalog.packages.mcp_status()).unwrap_or_else(|_| json!([]));
    Json(json!({"plugins":state.runtime.snapshot(),"events":events,"mcp_servers":mcp_servers}))
}

pub(super) async fn skill_packages(State(state): State<AiProxyState>) -> Json<Value> {
    let registry = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    Json(json!({"packages":registry.packages.catalog()}))
}
#[derive(Deserialize)]
pub(super) struct PackageEnable {
    enabled: bool,
}
pub(super) async fn enable_skill_package(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(input): Json<PackageEnable>,
) -> Response {
    let registry = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    if registry.packages.is_mcp(&id) {
        return package_response(crate::server::skill_packages::mcp_packages::set_enabled(
            &state.runtime, &registry.packages, &id, input.enabled, true,
        ).await);
    }
    if input.enabled && registry.packages.is_remote(&id) {
        if let Err(error) =
            crate::server::skill_packages::remote::reconnect(&state.runtime, &registry.packages, &id).await
        {
            return package_response(Err(error));
        }
    }
    let result = crate::server::skill_packages::set_enabled(
        &state.runtime,
        &registry.packages,
        &id,
        input.enabled,
        true,
    );
    match result {
        Ok(packages) => Json(json!({"packages":packages})).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":format!("{error:#}")})),
        )
            .into_response(),
    }
}
#[derive(Deserialize)]
pub(super) struct PackageInstall {
    path: std::path::PathBuf,
}
pub(super) async fn install_skill_package(
    State(state): State<AiProxyState>,
    Json(input): Json<PackageInstall>,
) -> Response {
    let catalog = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    package_response(crate::server::skill_packages::install(
        &state.runtime,
        &catalog.packages,
        &input.path,
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConnectRemoteRequest {
    url: String,
    token: String,
    model_provider: Option<external_models::ExternalModelProvider>,
}

pub(super) async fn connect_remote_package(
    State(state): State<AiProxyState>,
    headers: HeaderMap,
    Json(input): Json<ConnectRemoteRequest>,
) -> Response {
    if input.model_provider.is_some() && !trusted_settings_request(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let catalog = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    let remote = crate::server::skill_packages::remote::Config { url: input.url, token: input.token };
    package_response(crate::server::skill_packages::remote::install(
        &state.runtime, &catalog.packages, remote, true, input.model_provider,
    ).await)
}

pub(super) async fn put_remote_model_provider(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
    Json(provider): Json<external_models::ExternalModelProvider>,
) -> Response {
    change_remote_model_provider(&state, &id, &headers, Some(provider))
}

pub(super) async fn delete_remote_model_provider(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Response {
    change_remote_model_provider(&state, &id, &headers, None)
}

pub(super) fn change_remote_model_provider(
    state: &AiProxyState,
    id: &str,
    headers: &HeaderMap,
    provider: Option<external_models::ExternalModelProvider>,
) -> Response {
    if !trusted_settings_request(headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let catalog = state.runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools");
    shell_response(catalog.and_then(|catalog| {
        crate::server::skill_packages::remote::update_model_provider(&catalog.packages, id, provider)
    }))
}

pub(super) fn remote_package_routes() -> Router<AiProxyState> {
    Router::new()
        .route("/agent/skill-packages/remote", post(connect_remote_package))
        .route("/agent/skill-packages/remote/{id}/model-provider",
            axum::routing::put(put_remote_model_provider).delete(delete_remote_model_provider))
        .route("/agent/skill-packages/{id}", axum::routing::delete(remove_skill_package))
}
#[derive(Deserialize)]
pub(super) struct PluginUploadQuery {
    #[serde(default)]
    task_id: String,
    name: Option<String>,
    connection_handle: Option<String>,
}

pub(super) fn agent_service_state(
    state: &AiProxyState,
) -> Result<crate::server::agent_service::AgentServiceState, Response> {
    let scope = state
        .runtime
        .snapshot()
        .into_iter()
        .find(|p| p.id == "agent-tasks")
        .map(|p| p.scope)
        .unwrap_or(plugin_runtime::ROOT);
    state
        .runtime
        .service::<crate::server::agent_service::AgentServiceState>(scope, "agent-tasks")
        .map(|agent| (*agent).clone())
        .map_err(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error":"Agent service unavailable"})),
            )
                .into_response()
        })
}

pub(super) async fn remote_page_upload(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let agent = match agent_service_state(&state) {
        Ok(agent) => agent,
        Err(resp) => return resp,
    };
    let is_binary = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|m| {
            m.split(';')
                .next()
                .map(str::trim)
                .is_some_and(|ct| ct.eq_ignore_ascii_case("application/octet-stream"))
        });
    if is_binary {
        let query = match axum::extract::Query::<PluginUploadQuery>::try_from_uri(&uri) {
            Ok(axum::extract::Query(q)) => q,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": err.to_string()})),
                )
                    .into_response();
            }
        };
        let handle = headers
            .get("x-plugin-connection-handle")
            .and_then(|v| v.to_str().ok())
            .filter(|v| !v.is_empty())
            .or(query.connection_handle.as_deref())
            .unwrap_or("")
            .to_owned();
        return crate::server::remote_sessions::upload_binary(
            agent,
            &id,
            headers,
            &query.task_id,
            query.name.as_deref(),
            &handle,
            body,
        )
        .await;
    }
    let bytes = match axum::body::to_bytes(body, crate::media::attachments::MAX_BYTES * 4 / 3 + 65536).await {
        Ok(b) => b,
        Err(err) => {
            let status = if err.to_string().contains("length limit") {
                StatusCode::PAYLOAD_TOO_LARGE
            } else {
                StatusCode::BAD_REQUEST
            };
            return (status, Json(json!({"error": err.to_string()}))).into_response();
        }
    };
    let args: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": err.to_string()})),
            )
                .into_response();
        }
    };
    crate::server::remote_sessions::request(&state.runtime, agent, &id, "upload", headers, args).await
}

pub(super) async fn remote_page_request(
    State(state): State<AiProxyState>,
    axum::extract::Path((id, method)): axum::extract::Path<(String, String)>,
    headers: HeaderMap,
    Json(args): Json<Value>,
) -> Response {
    let agent = match agent_service_state(&state) {
        Ok(agent) => agent,
        Err(resp) => return resp,
    };
    crate::server::remote_sessions::request(&state.runtime, agent, &id, &method, headers, args).await
}
pub(super) async fn reload_skill_package(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let catalog = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    if catalog.packages.is_mcp(&id) {
        return package_response(crate::server::skill_packages::mcp_packages::reconnect(
            &state.runtime, &catalog.packages, &id,
        ).await);
    }
    if catalog.packages.is_remote(&id) {
        return package_response(
            crate::server::skill_packages::remote::reconnect(&state.runtime, &catalog.packages, &id).await,
        );
    }
    package_response(crate::server::skill_packages::reload(
        &state.runtime,
        &catalog.packages,
        &id,
    ))
}
pub(super) async fn remove_skill_package(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let catalog = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    if catalog.packages.is_mcp(&id) {
        return package_response(Err(anyhow::anyhow!("Remove the server from mcp-servers.json instead")));
    }
    package_response(crate::server::skill_packages::remove(
        &state.runtime,
        &catalog.packages,
        &id,
    ))
}
pub(super) fn package_response(result: anyhow::Result<Value>) -> Response {
    match result {
        Ok(packages) => Json(json!({"packages":packages})).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":format!("{error:#}")})),
        )
            .into_response(),
    }
}
pub(super) async fn skill_page_asset(
    State(state): State<AiProxyState>,
    axum::extract::Path((id, page, resource)): axum::extract::Path<(String, String, String)>,
) -> Response {
    let registry = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    if let Ok(Some((connection, entry))) = registry.packages.remote_page(&id, &page) {
        if resource != "index" {
            return StatusCode::NOT_FOUND.into_response();
        }
        return match connection.asset(&entry, &[]).await {
            Ok((mime, bytes)) => {
                let mut response = (
                    [
                        (axum::http::header::CONTENT_TYPE, mime),
                        (axum::http::header::CACHE_CONTROL, "no-store".to_owned()),
                        (
                            axum::http::header::X_CONTENT_TYPE_OPTIONS,
                            "nosniff".to_owned(),
                        ),
                    ],
                    bytes,
                )
                    .into_response();
                if entry == "page" {
                    response.headers_mut().insert(axum::http::header::CONTENT_SECURITY_POLICY, axum::http::HeaderValue::from_static("default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'"));
                }
                response
            }
            Err(_) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error":"remote page unavailable; check plugin connection"})),
            )
                .into_response(),
        };
    }
    let result = registry.packages.page(
        &id,
        &page,
        if resource == "index" {
            None
        } else {
            Some(&resource)
        },
    );
    match result {
        Ok(path) => match tokio::fs::read(&path).await {
            Ok(bytes) => {
                let content_type = match path.extension().and_then(|extension| extension.to_str()) {
                    Some("html") => "text/html; charset=utf-8",
                    Some("js" | "mjs") => "text/javascript; charset=utf-8",
                    Some("css") => "text/css; charset=utf-8",
                    Some("wasm") => "application/wasm",
                    Some("json" | "map") => "application/json",
                    Some("png") => "image/png",
                    Some("jpg" | "jpeg") => "image/jpeg",
                    Some("webp") => "image/webp",
                    Some("gif") => "image/gif",
                    Some("ico") => "image/x-icon",
                    Some("svg") => "image/svg+xml",
                    Some("woff2") => "font/woff2",
                    Some("woff") => "font/woff",
                    Some("ttf") => "font/ttf",
                    Some("otf") => "font/otf",
                    Some("ttc" | "otc") => "font/collection",
                    _ => "application/octet-stream",
                };
                ([(axum::http::header::CONTENT_TYPE, content_type)], bytes).into_response()
            }
            Err(error) => (
                StatusCode::NOT_FOUND,
                Json(json!({"error":error.to_string()})),
            )
                .into_response(),
        },
        Err(error) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error":error.to_string()})),
        )
            .into_response(),
    }
}

pub(super) fn skill_local_api_route() -> axum::routing::MethodRouter<AiProxyState> {
    axum::routing::any(skill_local_api_proxy).layer(axum::extract::DefaultBodyLimit::disable())
}

pub(super) async fn skill_local_api_proxy(
    State(state): State<AiProxyState>,
    axum::extract::Path((id, _)): axum::extract::Path<(String, String)>,
    request: axum::extract::Request,
) -> Response {
    let registry = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    let port = match registry.packages.local_service_port(&id) {
        Ok(port) => port,
        Err(error) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    local_api_proxy::forward(&state.local_api_client, port, request).await
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct OpenNativeUiRequest {
    page: Option<String>,
    workspace: Option<String>,
    file: Option<String>,
    theme: Option<String>,
}

pub(super) fn kernel_base_url_for_native_ui(
    listen_addr: Option<std::net::SocketAddr>,
    headers: &HeaderMap,
) -> Option<String> {
    if let Some(addr) = listen_addr {
        let port = addr.port();
        let host = if addr.ip().is_unspecified() {
            if addr.is_ipv6() {
                "[::1]".to_owned()
            } else {
                "127.0.0.1".to_owned()
            }
        } else if addr.is_ipv6() {
            format!("[{}]", addr.ip())
        } else {
            addr.ip().to_string()
        };
        return Some(format!("http://{host}:{port}"));
    }
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(|h| format!("http://{h}"))
}

pub(super) async fn open_skill_native_ui(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
    payload: Option<Json<OpenNativeUiRequest>>,
) -> Response {
    let input = payload.map(|Json(v)| v).unwrap_or_default();
    let registry = state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
        .unwrap();
    let (package_root, program) = match registry
        .packages
        .native_ui_program(&id, input.page.as_deref().filter(|s| !s.trim().is_empty()))
    {
        Ok(found) => found,
        Err(error) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": format!("{error:#}")})),
            )
                .into_response();
        }
    };
    let Some(kernel_url) = kernel_base_url_for_native_ui(state.listen_addr, &headers) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "kernel listen address unavailable"})),
        )
            .into_response();
    };

    let mut command = std::process::Command::new(&program);
    command
        .current_dir(&package_root)
        .arg("--kernel-url")
        .arg(&kernel_url)
        .arg("--plugin-id")
        .arg(&id)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    if let Some(ws) = input.workspace.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if ws.contains('\0') {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "invalid workspace path"})),
            )
                .into_response();
        }
        let clean = crate::tools::file_edit::strip_verbatim_prefix(Path::new(ws));
        command.arg("--workspace").arg(clean);
    }
    if let Some(file) = input.file.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if file.contains('\0') {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "invalid file path"})),
            )
                .into_response();
        }
        let clean = crate::tools::file_edit::strip_verbatim_prefix(Path::new(file));
        command.arg("--file").arg(clean);
    }
    if let Some(theme_raw) = input.theme.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let normalized = match theme_raw.to_ascii_lowercase().as_str() {
            "dark" => "dark",
            "warm_paper" | "warm-paper" | "warm_cotton" | "warm-cotton" | "warm" => "warm_paper",
            _ => "pure_white",
        };
        command.arg("--theme").arg(normalized);
    }
    crate::platform::configure_bg_command(&mut command);
    #[cfg(windows)]
    if std::env::var_os("HOME").is_none_or(|v| v.is_empty())
        && let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty())
    {
        command.env("HOME", profile);
    }

    match command.spawn() {
        Ok(child) => {
            let pid = child.id();
            info!(
                plugin = %id,
                pid,
                program = %crate::tools::file_edit::display_path(&program),
                "launched external native Iced plugin UI"
            );
            Json(json!({
                "ok": true,
                "plugin_id": id,
                "pid": pid,
                "program": crate::tools::file_edit::display_path(&program),
                "kernel_url": kernel_url,
            }))
            .into_response()
        }
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "error": format!(
                    "failed to launch native UI {}: {error}",
                    crate::tools::file_edit::display_path(&program)
                )
            })),
        )
            .into_response(),
    }
}

pub(super) async fn post_studio_context(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(mut payload): Json<Value>,
) -> Response {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("plugin_id".to_owned(), json!(id));
        obj.insert("updated_at_ms".to_owned(), json!(now_ms));
    } else {
        payload = json!({
            "plugin_id": id,
            "updated_at_ms": now_ms,
            "payload": payload,
        });
    }
    state
        .studio_contexts
        .write()
        .await
        .insert(id.clone(), payload.clone());
    Json(json!({
        "ok": true,
        "plugin_id": id,
        "updated_at_ms": now_ms,
    }))
    .into_response()
}

const STUDIO_CONTEXT_TTL_MS: u64 = 5 * 60 * 1000;
const STUDIO_ACTION_RING_CAPACITY: usize = 256;

pub(super) async fn list_studio_contexts(State(state): State<AiProxyState>) -> Json<Value> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut guard = state.studio_contexts.write().await;
    if now_ms > STUDIO_CONTEXT_TTL_MS {
        let cutoff = now_ms - STUDIO_CONTEXT_TTL_MS;
        guard.retain(|_, v| v["updated_at_ms"].as_u64().unwrap_or(now_ms) >= cutoff);
    }
    Json(json!({ "contexts": *guard }))
}

pub(super) async fn delete_studio_context(
    State(state): State<AiProxyState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Json<Value> {
    let removed = state.studio_contexts.write().await.remove(&id).is_some();
    Json(json!({ "ok": true, "plugin_id": id, "removed": removed }))
}

#[derive(Default)]
pub(super) struct StudioActionBus {
    next_seq: u64,
    queues: HashMap<String, std::collections::VecDeque<Value>>,
}

pub(super) fn studio_action_bus() -> &'static std::sync::RwLock<StudioActionBus> {
    static BUS: std::sync::OnceLock<std::sync::RwLock<StudioActionBus>> =
        std::sync::OnceLock::new();
    BUS.get_or_init(|| std::sync::RwLock::new(StudioActionBus::default()))
}

/// Push a UI-driving command onto the per-plugin ring buffer so external native Iced
/// studios can react just like a human clicking the UI (focus column/row/cell/page/block).
pub(crate) fn push_studio_action(plugin_id: &str, action: &str, params: Value) -> u64 {
    let mut bus = studio_action_bus().write().unwrap_or_else(|e| e.into_inner());
    bus.next_seq = bus.next_seq.saturating_add(1);
    let seq = bus.next_seq;
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let entry = json!({
        "seq": seq,
        "action": action,
        "params": params,
        "created_at_ms": created_at_ms,
    });
    let queue = bus.queues.entry(plugin_id.to_owned()).or_default();
    queue.push_back(entry);
    while queue.len() > STUDIO_ACTION_RING_CAPACITY {
        queue.pop_front();
    }
    seq
}

pub(crate) fn poll_studio_actions_with_meta(
    plugin_id: &str,
    after_seq: u64,
) -> (u64, Vec<Value>, bool) {
    let bus = studio_action_bus().read().unwrap_or_else(|e| e.into_inner());
    let Some(queue) = bus.queues.get(plugin_id) else {
        return (bus.next_seq, Vec::new(), false);
    };
    let latest = queue
        .back()
        .and_then(|v| v["seq"].as_u64())
        .unwrap_or(bus.next_seq);
    let earliest = queue.front().and_then(|v| v["seq"].as_u64()).unwrap_or(latest);
    let truncated = after_seq > 0 && queue.len() >= STUDIO_ACTION_RING_CAPACITY && earliest > after_seq + 1;
    let actions = queue
        .iter()
        .filter(|v| v["seq"].as_u64().unwrap_or(0) > after_seq)
        .cloned()
        .collect();
    (latest, actions, truncated)
}

pub(crate) fn poll_studio_actions(plugin_id: &str, after_seq: u64) -> (u64, Vec<Value>) {
    let (latest, actions, _) = poll_studio_actions_with_meta(plugin_id, after_seq);
    (latest, actions)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct StudioActionPushRequest {
    action: String,
    params: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct StudioActionPollQuery {
    after_seq: Option<u64>,
}

pub(super) async fn post_studio_action(
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(input): Json<StudioActionPushRequest>,
) -> Response {
    let action = input.action.trim();
    if action.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "action must be non-empty" })),
        )
            .into_response();
    }
    let seq = push_studio_action(&id, action, input.params);
    Json(json!({
        "ok": true,
        "plugin_id": id,
        "seq": seq,
    }))
    .into_response()
}

pub(super) async fn get_studio_actions(
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(query): axum::extract::Query<StudioActionPollQuery>,
) -> Json<Value> {
    let after_seq = query.after_seq.unwrap_or(0);
    let (latest_seq, actions, truncated) = poll_studio_actions_with_meta(&id, after_seq);
    Json(json!({
        "plugin_id": id,
        "latest_seq": latest_seq,
        "truncated": truncated,
        "actions": actions,
    }))
}

/// Built-in studio plugins exposed over the loopback-only direct MCP passthrough API.
/// Strictly limited to local document/canvas studio plugins (no shell/desktop/ssh/network execution).
pub(super) const DIRECT_STUDIO_PLUGINS: &[&str] = &["design", "studio3d", "word", "excel", "pdf", "ppt"];

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct StudioToolsListQuery {
    pub(super) plugin: Option<String>,
    pub(super) tool: Option<String>,
    pub(super) compact: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct StudioToolCallRequest {
    pub(super) tool: String,
    #[serde(default)]
    pub(super) arguments: Value,
    pub(super) workspace: Option<String>,
}

fn is_direct_studio_plugin(plugin_id: &str) -> bool {
    DIRECT_STUDIO_PLUGINS.contains(&plugin_id)
}

fn resolve_studio_workspace(
    state: &AiProxyState,
    requested: Option<&str>,
) -> Result<Arc<crate::tools::Workspace>, String> {
    if let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.contains('\0') {
            return Err("invalid workspace path".to_owned());
        }
        let clean = crate::tools::file_edit::strip_verbatim_prefix(Path::new(raw));
        return crate::tools::Workspace::new(clean)
            .map(Arc::new)
            .map_err(|e| format!("failed to open workspace: {e}"));
    }
    let host_ws = state
        .runtime
        .service::<crate::tools::Workspace>(plugin_runtime::ROOT, "workspace")
        .map_err(|e| format!("workspace service unavailable: {e}"))?;
    let chat_dir = crate::context::session_browser::chat_assets_dir(host_ws.root())
        .map_err(|e| format!("failed to prepare chat-assets workspace: {e}"))?;
    crate::tools::Workspace::new(chat_dir)
        .map(Arc::new)
        .map_err(|e| format!("failed to open chat-assets workspace: {e}"))
}

pub(super) async fn list_direct_studio_tools(
    State(state): State<AiProxyState>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<StudioToolsListQuery>,
) -> Response {
    if !trusted_settings_request(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let catalog = match state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
    {
        Ok(c) => c,
        Err(err) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": format!("tool catalog unavailable: {err}") })),
            )
                .into_response();
        }
    };

    let selected_plugins: std::collections::BTreeSet<String> = match query
        .plugin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => {
            if !is_direct_studio_plugin(p) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "error": format!(
                            "unsupported studio plugin '{p}'; allowed: {}",
                            DIRECT_STUDIO_PLUGINS.join(", ")
                        )
                    })),
                )
                    .into_response();
            }
            std::collections::BTreeSet::from([p.to_owned()])
        }
        None => DIRECT_STUDIO_PLUGINS.iter().map(|s| (*s).to_owned()).collect(),
    };

    let tool_filter = query
        .tool
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let compact = query.compact.unwrap_or(false);
    let default_ws = resolve_studio_workspace(&state, None)
        .ok()
        .map(|ws| crate::tools::file_edit::display_path(ws.root()));

    let mut tools_out = Vec::new();
    for entry in catalog.packages.tools(&selected_plugins) {
        let Some(func) = entry.get("function") else {
            continue;
        };
        let Some(name) = func.get("name").and_then(Value::as_str) else {
            continue;
        };
        if let Some(filter) = tool_filter
            && !name.contains(filter)
        {
            continue;
        }
        let plugin = catalog
            .packages
            .tool_owner(name)
            .unwrap_or_else(|| name.split("__").next().unwrap_or("studio").to_owned());
        if compact {
            tools_out.push(json!({
                "name": name,
                "plugin": plugin,
                "description": func.get("description").cloned().unwrap_or(Value::Null),
            }));
        } else {
            tools_out.push(json!({
                "name": name,
                "plugin": plugin,
                "description": func.get("description").cloned().unwrap_or(Value::Null),
                "inputSchema": func.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}})),
            }));
        }
    }

    Json(json!({
        "plugins": selected_plugins.into_iter().collect::<Vec<_>>(),
        "default_workspace": default_ws,
        "count": tools_out.len(),
        "tools": tools_out,
    }))
    .into_response()
}

pub(super) async fn call_direct_studio_tool(
    State(state): State<AiProxyState>,
    headers: HeaderMap,
    Json(input): Json<StudioToolCallRequest>,
) -> Response {
    if !trusted_settings_request(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let tool_name = input.tool.trim();
    if tool_name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "tool name must be non-empty" })),
        )
            .into_response();
    }
    let catalog = match state
        .runtime
        .service::<builtin_plugins::ToolCatalog>(plugin_runtime::ROOT, "tools")
    {
        Ok(c) => c,
        Err(err) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": format!("tool catalog unavailable: {err}") })),
            )
                .into_response();
        }
    };

    let Some(owner) = catalog.packages.tool_owner(tool_name) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("studio tool '{tool_name}' is not registered or plugin is disabled") })),
        )
            .into_response();
    };
    if !is_direct_studio_plugin(&owner) || catalog.packages.is_mcp(&owner) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": format!(
                    "tool '{tool_name}' belongs to plugin '{owner}', which is not in the direct studio allowlist ({})",
                    DIRECT_STUDIO_PLUGINS.join(", ")
                )
            })),
        )
            .into_response();
    }

    let workspace = match resolve_studio_workspace(&state, input.workspace.as_deref()) {
        Ok(ws) => ws,
        Err(err) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response();
        }
    };
    let ws_display = crate::tools::file_edit::display_path(workspace.root());
    let args = match input.arguments {
        Value::Null => json!({}),
        Value::Object(map) => Value::Object(map),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "arguments must be a JSON object" })),
            )
                .into_response();
        }
    };

    let exec_result = if owner == "studio3d" {
        let ws_root = workspace.root().to_path_buf();
        builtin_plugins::studio3d::scope_direct(
            ws_root,
            catalog.execute(workspace, tool_name, args),
        )
        .await
    } else {
        catalog.execute(workspace, tool_name, args).await
    };
    match exec_result {
        Ok(result) => Json(json!({
            "ok": true,
            "tool": tool_name,
            "plugin": owner,
            "workspace": ws_display,
            "result": result,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "tool": tool_name,
                "plugin": owner,
                "workspace": ws_display,
                "error": format!("{error:#}"),
            })),
        )
            .into_response(),
    }
}

pub(super) fn direct_studio_routes(state: AiProxyState) -> Router {
    Router::new()
        .route("/api/studio/tools", axum::routing::get(list_direct_studio_tools))
        .route("/api/studio/tools/call", post(call_direct_studio_tool))
        .layer(axum::extract::DefaultBodyLimit::max(30 * 1024 * 1024))
        .with_state(state)
}

//! HTTP server assembly, runtime lifecycle, and re-exports for QuickAgent host services.

pub(super) mod bundled_provider;
mod config;
mod plugin_routes;
mod settings_api;

#[allow(unused_imports)]
pub(crate) use config::{
    AiProxyConfig, HermitCrabTeacherRoute, apply_agent_config, catalog_view, config_dir,
    config_path, current_hermitcrab_teacher_route, default_blueprint_archivist_mode,
    default_hermitcrab_teacher_mode, effective_blueprint_archivist_mode,
    effective_hermitcrab_teacher_mode, import_dsh_config, ModelReferenceUpdate,
    list_provider_pricing, load_config, plugin_catalog_view, restricted_config,
    scoped_catalog_view, secret_files, update_provider_pricing, web_search_credentials,
};
pub(super) use config::{agent_api, default_api_type};
#[allow(unused_imports)]
pub(crate) use plugin_routes::{poll_studio_actions, push_studio_action};
pub(crate) use settings_api::probe_default_image_input;

use axum::{
    Router,
    routing::{get, post},
};
#[cfg(test)]
#[allow(unused_imports)]
use axum::{
    Json,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
#[cfg(test)]
#[allow(unused_imports)]
use config::*;
use plugin_routes::*;
use reqwest::Client;
use serde_json::Value;
#[cfg(test)]
#[allow(unused_imports)]
use serde_json::json;
use settings_api::*;
pub(crate) use settings_api::guard_settings_origin;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::{
    net::TcpListener,
    sync::{Mutex, RwLock},
};
use tower_http::cors::CorsLayer;
use tracing::info;

use crate::server::{builtin_plugins, external_models, local_api_proxy, plugin_runtime};

pub async fn run(
    listener: TcpListener,
    config_path: &Path,
    workspace: Arc<crate::tools::Workspace>,
) -> anyhow::Result<()> {
    run_with_shutdown(listener, config_path, workspace, std::future::pending::<()>()).await
}

pub(crate) async fn run_with_shutdown<F>(
    listener: TcpListener,
    config_path: &Path,
    workspace: Arc<crate::tools::Workspace>,
    extra_shutdown: F,
) -> anyhow::Result<()>
where
    F: std::future::Future<Output = ()> + Send,
{
    let services = AgentServices::start(config_path, workspace, true).await?;
    let maintenance = tokio_util::sync::CancellationToken::new();
    let _stop_maintenance = maintenance.clone().drop_guard();
    services.start_maintenance(&maintenance);
    let desktop_origin_only = std::env::args().any(|arg| arg == "--desktop-agent");
    let shutdown = async {
        tokio::select! {
            () = shutdown_signal() => {},
            () = extra_shutdown => {},
        }
    };
    services.serve(listener, desktop_origin_only, shutdown).await
}

pub(crate) struct AgentServices {
    pub(crate) agent: crate::server::agent_service::AgentServiceState,
    proxy: AiProxyState,
    service_lock: Option<Arc<crate::server::agent_service::ServiceLock>>,
}

impl AgentServices {
    pub(crate) async fn start(
        config_path: &Path,
        workspace: Arc<crate::tools::Workspace>,
        restore_external_plugins: bool,
    ) -> anyhow::Result<Self> {
        let config = load_config(config_path)?;
        let _ = external_models::registry();

        let _service_lock =
            crate::server::agent_service::acquire_service_lock_and_recover(workspace.root()).await?;
        if _service_lock.is_none() {
            tracing::warn!(
                workspace = %workspace.root().display(),
                "another live agent instance already holds service.lock; skipping orphan task recovery"
            );
        }

        let total_maps: usize = config.providers.values().map(|p| p.model_map.len()).sum();

        let config = Arc::new(RwLock::new(config));
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()?;

        let log_dir = workspace.root().join("logs");
        crate::model::proxy_log::init(log_dir)?;

        info!("========== Agent service started ==========");
        info!("config: {} total model mappings", total_maps);

        let runtime = Arc::new(plugin_runtime::PluginRuntime::new());
        runtime.mount(plugin_runtime::ROOT, builtin_plugins::DiagnosticsPlugin)?;
        runtime.mount(
            plugin_runtime::ROOT,
            builtin_plugins::WorkspacePlugin(workspace.clone()),
        )?;
        runtime.mount(
            plugin_runtime::ROOT,
            builtin_plugins::ModelSettingsPlugin(Arc::new(builtin_plugins::ModelSettings {
                path: config_path.to_path_buf(),
                config: config.clone(),
            })),
        )?;
        runtime.mount(
            plugin_runtime::ROOT,
            crate::model::model_catalog::ModelCatalogPlugin,
        )?;
        let tools_scope = runtime.mount(plugin_runtime::ROOT, builtin_plugins::ToolCatalogPlugin)?;
        let agent_state = (*runtime
            .service::<crate::server::agent_service::AgentServiceState>(tools_scope, "agent-tasks")?)
        .clone();
        if restore_external_plugins {
            crate::server::skill_packages::bind_root(agent_state.tool_catalog.as_ref().unwrap());
            let mcp_runtime = runtime.clone();
            let mcp_registry = agent_state.tool_catalog.as_ref().unwrap().packages.clone();
            let mcp_path = crate::server::skill_packages::mcp_packages::config_path(
                config_path.parent().unwrap_or_else(|| Path::new(".")),
            );
            tokio::spawn(async move {
                if let Err(error) = crate::server::skill_packages::mcp_packages::reload_from_disk(&mcp_runtime, &mcp_registry, &mcp_path).await {
                    tracing::warn!(%error, "MCP configuration could not be restored");
                }
            });
            let remote_runtime = runtime.clone();
            let remote_registry = agent_state.tool_catalog.as_ref().unwrap().packages.clone();
            tokio::spawn(async move {
                if let Err(_) =
                    crate::server::skill_packages::remote::restore(&remote_runtime, &remote_registry).await
                {
                    tracing::warn!("remote plugin configuration could not be restored");
                }
            });
        }
        Ok(Self {
            agent: agent_state,
            proxy: AiProxyState {
                config,
                config_path: config_path.to_path_buf(),
                settings_write: Arc::new(Mutex::new(())),
                client,
                local_api_client: local_api_proxy::client(local_api_proxy::READ_TIMEOUT)?,
                runtime,
                listen_addr: None,
                studio_contexts: Arc::new(RwLock::new(HashMap::new())),
            },
            service_lock: _service_lock.map(Arc::new),
        })
    }

    pub(crate) fn start_maintenance(&self, stop: &tokio_util::sync::CancellationToken) {
        if let Some(lock) = &self.service_lock {
            crate::server::builtin_plugins::blueprint::archivist::recovery::resume(self.agent.clone());
            crate::server::agent_service::schedule_terminal_maintenance(
                self.agent.workspace.root().to_path_buf(), lock.clone(), stop.clone(),
            );
        }
    }

    pub(crate) async fn settings(&self) -> anyhow::Result<Value> {
        agent_settings_data(&self.proxy).await
    }

    pub(crate) fn shutdown(&self) {
        let _ = self.proxy.runtime.shutdown();
    }

    pub(crate) async fn serve(
        &self,
        listener: TcpListener,
        desktop_origin_only: bool,
        extra_shutdown: impl std::future::Future<Output = ()> + Send,
    ) -> anyhow::Result<()> {
        let addr = listener.local_addr()?;
        crate::tools::sys_info::set_listen_addr(addr);
        let agent_state = self.agent.clone();
        let mut state = self.proxy.clone();
        state.listen_addr = Some(addr);
        let runtime = state.runtime.clone();

        let agent_routes = Router::new()
            .route("/agent", get(crate::server::agent_web::page))
            .route("/agent/", get(crate::server::agent_web::page))
            .nest_service(
                "/agent/assets",
                tower_http::services::ServeDir::new(crate::server::agent_web::web_dir().join("assets")),
            )
            .route("/agent/star.png", get(crate::server::agent_web::star_png))
            .route("/agent/logo.png", get(crate::server::agent_web::star_png))
            .route("/agent/favicon.png", get(crate::server::agent_web::favicon_png))
            .route("/agent/favicon.ico", get(crate::server::agent_web::favicon_png))
            .route("/agent/settings", get(crate::server::agent_web::settings_page))
            .route("/agent/info", get(crate::server::agent_web::info))
            .route(
                "/agent/clipboard-image",
                get(crate::server::agent_web::clipboard_image),
            )
            .route(
                "/agent/clipboard-files",
                get(crate::server::agent_web::clipboard_files),
            )
            .route(
                "/agent/workspace/files",
                get(crate::server::agent_service::workspace_files),
            )
            .route("/agent/commands", get(crate::server::agent_service::slash_commands))
            .route(
                "/agent/notes",
                get(crate::context::project_notes::get)
                    .put(crate::context::project_notes::put)
                    .post(crate::context::project_notes::post),
            )
            .route(
                "/agent/skill-packages/{id}/tools/{name}",
                post(crate::server::skill_packages::call_tool),
            )
            .route(
                "/agent/skill-packages/{id}/session",
                post(crate::server::plugin_sessions::request)
                    .layer(axum::extract::DefaultBodyLimit::max(30 * 1024 * 1024)),
            )
            .route(
                "/agent/skill-packages/{id}/service",
                post(crate::server::skill_packages::remote::service),
            )
            .route(
                "/agent/tasks",
                get(crate::server::agent_service::list_tasks).post(crate::server::agent_service::create_task),
            )
            .route(
                "/agent/sessions",
                post(crate::server::agent_service::create_draft_task),
            )
            .route(
                "/agent/external/sessions",
                post(crate::server::agent_service::create_external_session),
            )
            .route(
                "/agent/external/sessions/{task_id}/contracts",
                get(crate::server::agent_service::external_contracts),
            )
            .route(
                "/agent/external/sessions/{task_id}/run_js",
                post(crate::server::agent_service::external_run_js)
                    .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
            )
            .route(
                "/agent/external/sessions/{task_id}/finish_turn",
                post(crate::server::agent_service::external_finish_turn)
                    .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
            )
            .route(
                "/agent/external/sessions/{task_id}/inbox",
                get(crate::server::agent_service::external_poll_inbox),
            )
            .route(
                "/agent/workspaces",
                get(crate::context::session_browser::projects)
                    .post(crate::context::session_browser::add_project)
                    .patch(crate::context::session_browser::rename_project)
                    .delete(crate::context::session_browser::remove_project),
            )
            .route(
                "/agent/sessions/search",
                get(crate::context::session_browser::search),
            )
            // The WeChat-style history dialog: messages, their pictures and files,
            // and the calendar of days that hold any. Read-only, instance-scoped.
            .route(
                "/agent/history/messages",
                get(crate::context::session_browser::history_messages),
            )
            .route(
                "/agent/history/media",
                get(crate::context::session_browser::history_media),
            )
            .route(
                "/agent/history/dates",
                get(crate::context::session_browser::history_dates),
            )
            .route("/agent/memories", get(crate::context::memory_panel::get))
            .route(
                "/agent/memories/{kind}/{id}",
                axum::routing::patch(crate::context::memory_panel::patch).delete(crate::context::memory_panel::delete),
            )
            .route(
                "/agent/sessions/{task_id}",
                axum::routing::delete(crate::context::session_browser::delete_session)
                    .patch(crate::context::session_browser::update_session),
            )
            .route(
                "/agent/tasks/{task_id}",
                get(crate::server::agent_service::get_task)
                    .patch(crate::server::agent_service::update_task)
                    .delete(crate::server::agent_service::cancel_task),
            )
            .route(
                "/agent/tasks/{task_id}/workspace-file",
                get(crate::server::agent_service::workspace_file)
                    .put(crate::server::agent_service::save_workspace_file)
                    .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024)),
            )
            .route(
                "/agent/tasks/{task_id}/workspace-doc",
                get(crate::server::agent_service::read_workspace_doc)
                    .patch(crate::server::agent_service::patch_workspace_doc)
                    .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024)),
            )
            .route("/agent/office/local-file", get(crate::server::agent_service::office_local_file))
            .route("/agent/office/reveal-folder", post(crate::server::agent_service::office_reveal_folder))
            .route("/agent/office/recent-docs", get(crate::server::agent_service::office_recent_docs))
            .route(
                "/agent/tasks/{task_id}/events",
                get(crate::server::agent_service::get_events),
            )
                .route("/agent/tasks/{task_id}/event-tree", get(crate::context::session_history::tree::route::get))
            .route("/agent/tasks/{task_id}/events/{seq}", get(crate::server::agent_service::get_event))
            .route(
                "/agent/tasks/{task_id}/changes/{turn}",
                get(crate::tools::workspace_changes::get_summary),
            )
            .route(
                "/agent/tasks/{task_id}/changes/{turn}/files/{index}",
                get(crate::tools::workspace_changes::get_diff),
            )
            .route(
                "/agent/tasks/{task_id}/changes/{turn}/undo",
                post(crate::tools::workspace_changes::undo_turn),
            )
            .route(
                "/agent/tasks/{task_id}/context-debug",
                get(crate::context::request_context::setting).put(crate::context::request_context::set_setting),
            )
            .route(
                "/agent/tasks/{task_id}/request-contexts",
                get(crate::context::request_context::list),
            )
            .route(
                "/agent/tasks/{task_id}/request-contexts/{id}",
                get(crate::context::request_context::get),
            )
            .route(
                "/agent/tasks/{task_id}/visual-artifacts/{id}/image",
                get(crate::media::visual_artifacts::image_route),
            )
            .route("/agent/tasks/{task_id}/rewind", post(crate::context::rewind::post))
            .route(
                "/agent/tasks/{task_id}/interjections",
                post(crate::context::interjections::post),
            )
            .route(
                "/agent/tasks/{task_id}/approvals",
                post(crate::tools::tool_approvals::decide),
            )
            .route(
                "/agent/tasks/{task_id}/skill-draft",
                post(crate::runtime::flow_skills::draft),
            )
            .route("/agent/tasks/{task_id}/programs", get(crate::server::workflow_drafts::programs))
            .route("/agent/tasks/{task_id}/workflow-drafts", post(crate::server::workflow_drafts::create))
            .route("/agent/workflow-drafts", get(crate::server::workflow_drafts::list))
            .route("/agent/workflow-drafts/{id}", get(crate::server::workflow_drafts::read))
            .route("/agent/workflow-drafts/{id}/chat", post(crate::server::workflow_drafts::chat))
            .route("/agent/workflow-drafts/{id}/publish", post(crate::server::workflow_drafts::publish))
            .route("/agent/tasks/{task_id}/flow-library", post(crate::server::workflow_drafts::publish_task))
            .route(
                "/agent/tasks/{task_id}/skills",
                post(crate::runtime::flow_skills::save_route),
            )
            .route(
                "/agent/tasks/{task_id}/frames",
                get(crate::runtime::frame_view::list),
            )
            .route(
                "/agent/tasks/{task_id}/frames/{node_id}",
                get(crate::runtime::frame_view::get),
            )
            .route(
                "/agent/tasks/{task_id}/messages",
                post(crate::server::agent_service::continue_task)
                    .layer(axum::extract::DefaultBodyLimit::max(280 * 1024 * 1024)),
            )
            .route(
                "/agent/tasks/{task_id}/stream",
                get(crate::server::agent_service::stream_events),
            )
            .route(
                "/api/session/uploadFileBinary",
                post(crate::media::attachments::upload).layer(axum::extract::DefaultBodyLimit::disable()),
            )
            .route(
                "/agent/tasks/{task_id}/attachments/{receipt}",
                get(crate::media::attachments::download),
            )
            .with_state(agent_state.clone());

        let memory_monitor = crate::server::memory_monitor::MemoryMonitor::default();
        memory_monitor
            .clone()
            .spawn_background_sampler(agent_state.clone());
        let diagnostics_routes = Router::new()
            .route(
                "/api/diagnostics/memory",
                get(crate::server::memory_monitor::memory_diagnostics_handler),
            )
            .with_state((memory_monitor, agent_state.clone()))
            .merge(
                Router::new()
                    .route(
                        "/agent/settings/usage",
                        get(crate::server::usage_stats::usage_stats_handler),
                    )
                    .with_state(agent_state.clone()),
            );

        let direct_studio_state = state.clone();
        let app = Router::new()
            .route("/star.png", get(crate::server::agent_web::star_png))
            .route("/logo.png", get(crate::server::agent_web::star_png))
            .route("/favicon.png", get(crate::server::agent_web::favicon_png))
            .route("/favicon.ico", get(crate::server::agent_web::favicon_png))
            .route(
                "/agent/settings/data",
                get(get_agent_settings).put(put_agent_settings),
            )
            .route("/agent/models", get(get_model_catalog))
            .route("/agent/settings/shell", get(get_shell_environment))
            .route("/agent/settings/shell/detect", post(detect_shell_environment))
            .route("/agent/settings/shell/install", get(get_shell_install).post(start_shell_install).delete(cancel_shell_install))
            .route("/agent/settings/shell/store", post(open_shell_store))
            .route("/agent/settings/discover", post(discover_agent_models))
            .route("/agent/settings/probe-image", post(probe_agent_image_input))
            .route("/agent/plugins", get(plugin_tree))
            .route(
                "/agent/skill-page-sdk.js",
                get(|| async {
                    (
                        [(
                            axum::http::header::CONTENT_TYPE,
                            "text/javascript; charset=utf-8",
                        )],
                        include_str!("../../../web/skill-page-sdk.js"),
                    )
                }),
            )
            .route(
                "/agent/skill-packages",
                get(skill_packages).post(install_skill_package),
            )
            .route(
                "/agent/skills",
                get(crate::server::skill_market::get_skills_inventory),
            )
            .route(
                "/agent/skills/toggle",
                post(crate::server::skill_market::post_toggle_skill),
            )
            .route(
                "/agent/skills/delete",
                post(crate::server::skill_market::post_delete_skill),
            )
            .route(
                "/agent/skills/import-local",
                post(crate::server::skill_market::post_import_local_skill),
            )
            .route(
                "/agent/skills/market",
                get(crate::server::skill_market::get_market_catalog),
            )
            .route(
                "/agent/skills/market/sources",
                post(crate::server::skill_market::post_add_market_source),
            )
            .route(
                "/agent/skills/market/sources/{id}",
                axum::routing::delete(crate::server::skill_market::delete_market_source_route),
            )
            .route(
                "/agent/skills/market/install",
                post(crate::server::skill_market::post_install_market_skill),
            )
            .merge(remote_package_routes())
            .route(
                "/agent/plugins/{id}/upload",
                post(remote_page_upload).layer(axum::extract::DefaultBodyLimit::disable()),
            )
            .route(
                "/agent/plugins/{id}/{method}",
                post(remote_page_request).layer(axum::extract::DefaultBodyLimit::max(30 * 1024 * 1024)),
            )
            .route(
                "/agent/skill-packages/{id}/reload",
                post(reload_skill_package),
            )
            .route(
                "/agent/skill-packages/{id}/enabled",
                post(enable_skill_package),
            )
            .route(
                "/agent/skill-packages/{id}/pages/{page}/{*resource}",
                get(skill_page_asset),
            )
            .route(
                "/agent/skill-packages/{id}/open-native-ui",
                post(open_skill_native_ui),
            )
            .route(
                "/agent/skill-packages/{id}/studio-context",
                post(post_studio_context).delete(delete_studio_context),
            )
            .route(
                "/agent/skill-packages/studio-contexts",
                get(list_studio_contexts),
            )
            .route(
                "/agent/skill-packages/{id}/studio-actions",
                get(get_studio_actions).post(post_studio_action),
            )
            .route(local_api_proxy::ROUTE, skill_local_api_route())
            .merge(agent_routes)
            .with_state(state)
            .merge(diagnostics_routes)
            .layer(CorsLayer::permissive());

        let import_routes = crate::server::external_import::router(
            self.proxy.runtime.clone(),
            agent_state.workspace.clone(),
            self.proxy.config_path.clone(),
        );
        #[allow(unused_mut)]
        let mut app = if addr.ip().is_loopback() {
            app.merge(crate::server::builtin_plugins::ssh::routes::router())
                .merge(crate::server::builtin_plugins::medical::routes::router())
                .merge(crate::server::builtin_plugins::nes::routes::router())
                .merge(crate::server::builtin_plugins::soulsmod::routes::router())
                .merge(crate::server::builtin_plugins::blueprint::routes::router())
                .merge(crate::server::builtin_plugins::blueprint::routes::observer_router(
                    agent_state.clone(),
                ))
                .merge(direct_studio_routes(direct_studio_state))
                .merge(import_routes)
        } else {
            app
        };
        // The internal daily report is loopback-only and only in builds that opt
        // into its feature, so a customer binary answers 404 for its routes.
        #[cfg(feature = "internal-daily-report")]
        if addr.ip().is_loopback() {
            app = app.merge(crate::server::builtin_plugins::daily_report::routes::router());
        }
        crate::tools::process_sandbox::register_control_port(addr.port());
        let app = if desktop_origin_only {
            app.layer(axum::middleware::from_fn_with_state(
                addr.to_string(),
                desktop_origin_guard,
            ))
        } else {
            app
        };
        let app = app.layer(axum::middleware::from_fn_with_state(
            addr,
            crate::tools::process_sandbox::local_http_guard,
        ));
        info!(%addr, "Agent service starting");

        let served = serve_with_bounded_shutdown(
            listener,
            app,
            extra_shutdown,
            std::time::Duration::from_secs(3),
            || {
                info!("Shutdown signal received; stopping plugin runtime and draining Agent HTTP connections");
                let _ = runtime.shutdown();
            },
        )
        .await;
        let _ = runtime.shutdown();
        served?;
        Ok(())
    }
}

/// Serve an Axum router with graceful shutdown that runs `on_shutdown` immediately
/// when `signal` fires (before waiting for active sockets) and caps connection drain
/// at `drain_timeout` so long-lived SSE / WebSocket / keep-alive connections never
/// stall process termination (e.g. systemd's 90s SIGTERM timeout).
pub(crate) async fn serve_with_bounded_shutdown(
    listener: tokio::net::TcpListener,
    app: axum::Router,
    signal: impl std::future::Future<Output = ()>,
    drain_timeout: std::time::Duration,
    on_shutdown: impl FnOnce(),
) -> std::io::Result<()> {
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve_fut = std::future::IntoFuture::into_future(
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        }),
    );
    tokio::pin!(serve_fut);

    tokio::select! {
        res = &mut serve_fut => res,
        () = signal => {
            let _ = shutdown_tx.send(());
            on_shutdown();
            match tokio::time::timeout(drain_timeout, &mut serve_fut).await {
                Ok(res) => res,
                Err(_) => {
                    tracing::warn!(
                        timeout_ms = drain_timeout.as_millis() as u64,
                        "Graceful HTTP drain timed out; closing server without waiting for idle/SSE sockets"
                    );
                    Ok(())
                }
            }
        }
    }
}

pub(crate) async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let ctrl_c = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        let terminate = async {
            if let Ok(mut sig) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            {
                sig.recv().await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = ctrl_c => {},
            () = terminate => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}


#[cfg(test)]
#[path = "../parts/local_api_proxy_tests.rs"]
mod local_api_proxy_tests;

#[cfg(test)]
#[path = "../parts/external_models_tests.rs"]
mod external_models_tests;

#[cfg(test)]
mod tests;

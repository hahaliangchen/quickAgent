//! In-process host for the Agent service. Operation methods do not use the HTTP listener.

use crate::context::session_browser;
use crate::server::{agent_service, agent_web, ai_proxy};
use crate::tools::Workspace;
use anyhow::Context as _;
use serde_json::Value;
use std::{net::SocketAddr, path::PathBuf, pin::Pin, sync::Arc};
use tokio::{net::TcpListener, sync::OnceCell};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
#[path = "embedded_tests.rs"]
mod tests;

pub type TaskEventStream = Pin<Box<dyn futures::Stream<Item = agent_service::HttpEvent> + Send>>;

pub struct EmbeddedKernelOptions {
    pub workspace_root: PathBuf,
    pub config_path: Option<PathBuf>,
    /// Set false for isolated hosts that must not reconnect configured external plugins.
    pub restore_external_plugins: bool,
}

impl EmbeddedKernelOptions {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self { workspace_root, config_path: None, restore_external_plugins: true }
    }
}

#[derive(Clone)]
pub struct EmbeddedKernel(Arc<Inner>);

struct Inner {
    services: Arc<ai_proxy::AgentServices>,
    cancel: CancellationToken,
    loopback: OnceCell<SocketAddr>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.services.shutdown();
    }
}

impl EmbeddedKernel {
    /// Start on the host's Tokio runtime, without altering process environment
    /// variables, installing signal handlers, or opening a listening socket.
    pub async fn start(options: EmbeddedKernelOptions) -> anyhow::Result<Self> {
        let restore_external_plugins = options.restore_external_plugins;
        let (workspace, config_path) = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&options.workspace_root)?;
            let workspace = Arc::new(Workspace::new(options.workspace_root)?);
            let config_path = options.config_path.unwrap_or_else(|| {
                let dir = ai_proxy::config_dir();
                if let Err(error) = ai_proxy::import_dsh_config(&dir) {
                    tracing::warn!(%error, "could not import the DSH configuration");
                }
                dir.join("providers.yml")
            });
            Ok::<_, anyhow::Error>((workspace, std::path::absolute(config_path)?))
        }).await??;
        let services = Arc::new(ai_proxy::AgentServices::start(&config_path, workspace, restore_external_plugins).await?);
        let cancel = CancellationToken::new();
        services.start_maintenance(&cancel);
        Ok(Self(Arc::new(Inner { services, cancel, loopback: OnceCell::new() })))
    }

    /// Start the full Agent router once, when a consumer needs a URL (e.g.
    /// Office Studio). Binding reserves the port before the server task runs.
    pub async fn http_addr(&self) -> anyhow::Result<SocketAddr> {
        self.0.loopback.get_or_try_init(|| async {
            let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
            let addr = listener.local_addr()?;
            let services = self.0.services.clone();
            let cancel = self.0.cancel.clone();
            tokio::spawn(async move {
                if let Err(error) = services.serve(listener, true, cancel.cancelled_owned()).await {
                    tracing::error!(%error, "embedded Agent HTTP server exited");
                }
            });
            Ok(addr)
        }).await.copied()
    }

    pub async fn get_server_info(&self) -> Value {
        agent_web::server_info(self.0.services.agent.clone()).await
    }

    pub async fn get_settings(&self) -> anyhow::Result<Value> {
        self.0.services.settings().await
    }

    pub async fn list_projects(&self) -> anyhow::Result<Vec<Value>> {
        session_browser::read_projects(&self.0.services.agent).await
    }

    pub async fn list_tasks(&self, limit: usize) -> anyhow::Result<Vec<Value>> {
        agent_service::read_tasks(&self.0.services.agent, Some(limit)).await
    }

    pub async fn get_task_events(
        &self,
        task_id: &str,
        after_seq: Option<i64>,
    ) -> anyhow::Result<agent_service::TaskEventsPage> {
        self.get_task_events_page(task_id, after_seq, None, None).await
    }

    /// One page of the event tree, without binding a loopback listener.
    pub async fn get_task_event_tree(
        &self,
        task_id: &str,
        tree_id: Option<&str>,
        snapshot_seq: Option<i64>,
        after_seq: Option<i64>,
        limit: Option<usize>,
    ) -> anyhow::Result<Value> {
        crate::context::session_history::read(
            self.0.services.agent.workspace.root(),
            task_id,
            &serde_json::json!({"view":"tree","tree_id":tree_id,"snapshot_seq":snapshot_seq,
                "after_seq":after_seq,"limit":limit}),
        ).await
    }

    pub async fn get_task_events_page(
        &self,
        task_id: &str,
        after_seq: Option<i64>,
        before_seq: Option<i64>,
        limit: Option<usize>,
    ) -> anyhow::Result<agent_service::TaskEventsPage> {
        agent_service::read_task_events_page(
            &self.0.services.agent,
            task_id.to_owned(),
            after_seq.filter(|seq| *seq >= 0),
            before_seq.filter(|seq| *seq >= 0),
            limit,
            false,
        )
        .await
    }

    pub async fn create_session(
        &self,
        workspace: Option<String>,
        kind: String,
    ) -> anyhow::Result<String> {
        let input = agent_service::DraftSessionInput {
            workspace: workspace.filter(|s| !s.trim().is_empty()),
            kind: Some(kind),
            watched_task_id: None,
            initial_app: None,
        };
        let (status, value) = agent_service::create_draft_session(
            self.0.services.agent.clone(),
            input,
        )
        .await;
        anyhow::ensure!(
            status.is_success(),
            "{status}::{}",
            value["error"].as_str().unwrap_or("could not create session")
        );
        value["task_id"]
            .as_str()
            .map(str::to_owned)
            .context("missing task_id")
    }

    pub async fn send_message(&self, task_id: &str, payload: Value) -> anyhow::Result<Value> {
        let request = serde_json::from_value(payload).context("invalid message request")?;
        let (status, value) = agent_service::send_message(
            self.0.services.agent.clone(), task_id.to_owned(), request,
        ).await;
        anyhow::ensure!(status.is_success(), "{status}::{}", value["error"].as_str().unwrap_or("message rejected"));
        Ok(value)
    }

    pub async fn cancel_task(&self, task_id: &str) -> anyhow::Result<()> {
        let (status, _) = agent_service::cancel_message_task(self.0.services.agent.clone(), task_id.to_owned()).await;
        // Stop is idempotent; a task may finish while the UI dispatches cancel.
        anyhow::ensure!(status.is_success() || status == axum::http::StatusCode::NOT_FOUND, "{status}");
        Ok(())
    }

    pub fn subscribe_task_events(&self, task_id: &str, since: i64) -> TaskEventStream {
        Box::pin(agent_service::task_event_stream(self.0.services.agent.clone(), task_id.to_owned(), since, true))
    }
}

//! Generic session transport hooks. Business plugins register their own wire
//! adapters; execution, context and vision never select a business workflow.
use crate::{server::agent_service::AgentServiceState, tools::Workspace};
use anyhow::{Context, Result, ensure};
use futures::future::BoxFuture;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock, RwLock},
};

pub trait SessionIo: Send + Sync {
    /// A plugin may require its fixed main program for a particular workflow
    /// phase. Module implementations remain governed by their normal scope.
    fn authorize_program<'a>(&'a self, _state: &'a AgentServiceState, _task: &'a str,
        _resource: Option<&'a str>, _module: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Read an executable skill resource from this session's own plugin.
    /// The host interprets only the generic program manifest, never business rules.
    fn program_resource<'a>(&'a self, _state: &'a AgentServiceState, _task: &'a str,
        _path: &'a str) -> BoxFuture<'a, Result<Vec<u8>>> {
        Box::pin(async { anyhow::bail!("plugin program resources unavailable") })
    }
    /// Ask the plugin whether a page-owned operation may run in this session.
    fn authorize_page_tool<'a>(
        &'a self, _state: &'a AgentServiceState, _task: &'a str, _tool: &'a str, _args: &'a Value,
    ) -> BoxFuture<'a, Result<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
    fn execute<'a>(
        &'a self,
        state: &'a AgentServiceState,
        task: &'a str,
        workspace: Arc<Workspace>,
        name: &'a str,
        args: Value,
    ) -> BoxFuture<'a, Result<Value>>;
    #[cfg(test)]
    fn sync_attachments<'a>(
        &'a self,
        _state: &'a AgentServiceState,
        _task: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    #[cfg(test)]
    fn read_asset<'a>(
        &'a self,
        _state: &'a AgentServiceState,
        _task: &'a str,
        _reference: &'a Value,
        _args: &'a Value,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async { anyhow::bail!("remote resource transport unavailable") })
    }
    fn import_picture<'a>(
        &'a self,
        _state: &'a AgentServiceState,
        _task: &'a str,
        _name: &'a str,
        _media: &'a str,
        _bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
    /// Review instructions the plugin attaches to the images its page tool `tool`
    /// produced (`images`: each image's own meta, in order):
    /// `{instructions, subjects: [one per image]}`, or None when it attaches none.
    fn review_brief<'a>(
        &'a self,
        _state: &'a AgentServiceState,
        _task: &'a str,
        _tool: &'a str,
        _args: &'a Value,
        _document: &'a Value,
        _images: &'a Value,
    ) -> BoxFuture<'a, Result<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
}
pub async fn authorize_page_tool(state: &AgentServiceState, task: &str, tool: &str, args: &Value) -> Result<Option<Value>> {
    match adapter(state, task)? {
        Some(adapter) => adapter.authorize_page_tool(state, task, tool, args).await,
        None => Ok(None),
    }
}
fn adapters() -> &'static RwLock<BTreeMap<String, Arc<dyn SessionIo>>> {
    static ADAPTERS: OnceLock<RwLock<BTreeMap<String, Arc<dyn SessionIo>>>> = OnceLock::new();
    ADAPTERS.get_or_init(Default::default)
}
pub fn register(plugin: &str, adapter: Arc<dyn SessionIo>) {
    adapters()
        .write()
        .unwrap()
        .entry(plugin.to_owned())
        .or_insert(adapter);
}
fn adapter(state: &AgentServiceState, task: &str) -> Result<Option<Arc<dyn SessionIo>>> {
    Ok(crate::server::plugin_sessions::owner(state.workspace.root(), task)?
        .and_then(|owner| adapters().read().unwrap().get(&owner).cloned()))
}
pub async fn execute(
    state: &AgentServiceState,
    task: &str,
    workspace: Arc<Workspace>,
    name: &str,
    args: Value,
) -> Result<Value> {
    if let Some(adapter) = adapter(state, task)? {
        return adapter.execute(state, task, workspace, name, args).await;
    }
    let mut cmd_ctx = crate::server::skill_packages::command::current_command_context()
        .unwrap_or_default();
    let host_state_db = state
        .workspace
        .root()
        .join(".codex-workspace-mcp")
        .join("codex_state.db");
    if !cmd_ctx.readonly_sqlite_files.contains(&host_state_db) {
        cmd_ctx.readonly_sqlite_files.push(host_state_db);
    }
    for root in crate::tools::process_sandbox::current_extra_writable_roots() {
        if !cmd_ctx.extra_roots.contains(&root) {
            cmd_ctx.extra_roots.push(root);
        }
    }
    if state.permission_mode == crate::server::agent_service::PermissionMode::FullAccess {
        cmd_ctx.allow_outside_workspace = true;
    }
    let catalog = state
        .tool_catalog
        .as_ref()
        .context("tool registry unavailable")?;
    crate::server::skill_packages::command::scope_command_context(
        cmd_ctx,
        catalog.execute(workspace, name, args),
    )
    .await
}
pub async fn program_resource(state: &AgentServiceState, task: &str, path: &str) -> Result<Vec<u8>> {
    ensure!(
        path.starts_with("skill:") && path.len() <= 4096,
        "program resources must be plugin skill paths"
    );
    let bytes = adapter(state, task)?
        .context("plugin program requires an owned plugin session")?
        .program_resource(state, task, path)
        .await?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= 256 * 1024,
        "plugin program resource is empty or too large"
    );
    Ok(bytes)
}
pub async fn authorize_program(state: &AgentServiceState, task: &str, resource: Option<&str>, module: bool) -> Result<()> {
    if let Some(adapter) = adapter(state, task)? {
        adapter.authorize_program(state, task, resource, module).await?;
    }
    Ok(())
}
#[cfg(test)]
pub async fn sync_attachments(state: &AgentServiceState, task: &str) -> Result<()> {
    if let Some(adapter) = adapter(state, task)? {
        adapter.sync_attachments(state, task).await?
    }
    Ok(())
}
#[cfg(test)]
pub async fn read_asset(
    state: &AgentServiceState,
    task: &str,
    reference: &Value,
    args: &Value,
) -> Result<Value> {
    let owner = crate::server::plugin_sessions::owner(state.workspace.root(), task)?;
    ensure!(
        owner.as_deref() == reference["plugin"].as_str(),
        "REMOTE_ASSET_SCOPE_DENIED"
    );
    adapter(state, task)?
        .context("remote resource transport unavailable")?
        .read_asset(state, task, reference, args)
        .await
}
pub async fn import_picture(
    state: &AgentServiceState,
    task: &str,
    name: &str,
    media: &str,
    bytes: &[u8],
) -> Result<Option<Value>> {
    match adapter(state, task)? {
        Some(adapter) => {
            adapter
                .import_picture(state, task, name, media, bytes)
                .await
        }
        None => Ok(None),
    }
}
pub async fn review_brief(
    state: &AgentServiceState,
    task: &str,
    tool: &str,
    args: &Value,
    document: &Value,
    images: &Value,
) -> Result<Option<Value>> {
    match adapter(state, task)? {
        Some(adapter) => {
            adapter
                .review_brief(state, task, tool, args, document, images)
                .await
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn execution_and_context_modules_do_not_import_presentation_business_rules() {
        for (name, source) in [
            ("turn runner", include_str!("../runtime/single_agent.rs")),
            ("context engine", include_str!("../runtime/single_agent/context_engine.rs")),
            ("model gateway", include_str!("../runtime/single_agent/model_gateway.rs")),
            ("JS step runner", include_str!("../runtime/single_agent/step_runner.rs")),
            ("tool executor", include_str!("../runtime/single_agent/tool_executor.rs")),
            ("plugin dispatch", include_str!("plugin_io.rs")),
            ("browser", include_str!("../tools/browser_control.rs")),
            ("attachments", include_str!("../media/attachments.rs")),
            ("task frames", include_str!("../runtime/single_agent/task_frames.rs")),
            ("function frames", include_str!("../runtime/function_frames.rs")),
            ("context assets", include_str!("../context/context_assets.rs")),
            ("vision", include_str!("../media/image_analysis.rs")),
            ("vision jobs", include_str!("../media/visual_jobs.rs")),
            ("agent service", include_str!("agent_service.rs")),
            ("database", include_str!("agent_service/db.rs")),
            ("routes", include_str!("agent_service/routes.rs")),
            ("streaming", include_str!("agent_service/streaming.rs")),
            ("local tools", include_str!("agent_service/tools.rs")),
            ("prompt", include_str!("../../prompts/single_agent.md")),
        ] {
            let production = if name == "turn runner" {
                source
            } else {
                source.split("#[cfg(test)]").next().unwrap()
            };
            for dependency in [
                "ppt_sessions",
                "ppt_plan",
                "ppt_task_state",
                "ppt_master__",
                "ppt-master",
                "native_ppt",
                "remote_ppt",
            ] {
                assert!(
                    !production.contains(dependency),
                    "{name} imports business-specific dependency {dependency}"
                );
            }
        }
    }
    struct ExampleTransport;
    impl super::SessionIo for ExampleTransport {
        fn execute<'a>(
            &'a self,
            _state: &'a crate::server::agent_service::AgentServiceState,
            _task: &'a str,
            _workspace: std::sync::Arc<crate::tools::Workspace>,
            name: &'a str,
            args: serde_json::Value,
        ) -> futures::future::BoxFuture<'a, anyhow::Result<serde_json::Value>> {
            Box::pin(async move { Ok(serde_json::json!({"tool":name,"arguments":args})) })
        }
    }
    #[tokio::test]
    async fn registered_transport_is_selected_by_session_owner_without_business_names() {
        let root = std::env::temp_dir().join(format!(
            "plugin-transport-{}",
            crate::server::agent_service::uuid_like()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let state = crate::server::agent_service::tests::test_state(&root, "127.0.0.1:9".parse().unwrap());
        let conn = crate::server::agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('task','','fake','running',0,0)",[]).unwrap();
        let owner = format!("example-{}", crate::server::agent_service::uuid_like());
        conn.execute("INSERT INTO plugin_sessions VALUES ('task',?1)", [&owner])
            .unwrap();
        super::register(&owner, std::sync::Arc::new(ExampleTransport));
        let result = super::execute(
            &state,
            "task",
            state.workspace.clone(),
            "example__run",
            serde_json::json!({"input":42}),
        )
        .await
        .unwrap();
        assert_eq!(
            result,
            serde_json::json!({"tool":"example__run","arguments":{"input":42}})
        );
        assert!(
            super::read_asset(
                &state,
                "task",
                &serde_json::json!({"plugin":"other"}),
                &serde_json::json!({})
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("SCOPE_DENIED")
        );
        super::sync_attachments(&state, "task").await.unwrap();
        assert_eq!(
            super::import_picture(&state, "task", "image", "image/png", &[])
                .await
                .unwrap(),
            None
        );
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }
}

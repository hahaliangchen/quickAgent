//! Package-owned JSON-RPC subprocess tools. Static argv; no shell or interpolation.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    future::Future,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Default)]
pub struct CommandExecutionContext {
    pub readonly_sqlite_files: Vec<PathBuf>,
    pub extra_roots: Vec<PathBuf>,
    pub allow_outside_workspace: bool,
}

tokio::task_local! {
    static COMMAND_EXECUTION_CONTEXT: CommandExecutionContext;
}

pub async fn scope_command_context<F, T>(ctx: CommandExecutionContext, future: F) -> T
where
    F: Future<Output = T>,
{
    COMMAND_EXECUTION_CONTEXT.scope(ctx, future).await
}

pub fn current_command_context() -> Option<CommandExecutionContext> {
    COMMAND_EXECUTION_CONTEXT.try_with(Clone::clone).ok()
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
}
fn timeout() -> u64 {
    60
}
impl CommandTool {
    pub fn validate(&self, root: &Path) -> Result<()> {
        ensure!(
            !self.name.is_empty()
                && self.name.len() <= 128
                && self
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "invalid command tool name"
        );
        ensure!(
            !self.description.trim().is_empty() && self.input_schema["type"] == "object",
            "command requires a description and object input schema"
        );
        ensure!(
            !self.program.is_empty()
                && !self.program.contains('\0')
                && self.args.len() <= 64
                && self.args.iter().all(|arg| !arg.contains('\0'))
                && self.args.iter().map(String::len).sum::<usize>() <= 32000,
            "invalid command argv"
        );
        ensure!(
            (1..=600).contains(&self.timeout_seconds),
            "command timeout must be 1..600 seconds"
        );
        if self.program.contains('/') || self.program.contains('\\') {
            ensure!(
                super::resolve_package_executable(root, &self.program)?.is_file(),
                "package executable missing"
            );
        }
        Ok(())
    }
    pub fn definition(&self) -> Value {
        json!({"name":self.name,"description":self.description,"inputSchema":self.input_schema,"outputSchema":self.output_schema})
    }
}
async fn bounded(mut pipe: impl AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    (&mut pipe).take(262145).read_to_end(&mut data).await?;
    ensure!(data.len() <= 262144, "package tool output exceeds 256 KiB");
    Ok(data)
}
pub async fn execute(
    root: &Path,
    workspace: &Path,
    tool: &CommandTool,
    args: Value,
    cancel: &CancellationToken,
) -> Result<Value> {
    ensure!(args.is_object(), "tool arguments must be an object");
    let program = super::resolve_package_executable(root, &tool.program)?;
    use crate::tools::process_sandbox::{self, ExecutionBoundary};
    let mut command = process_sandbox::command(program, root, root, ExecutionBoundary::Host)?;
    command
        .args(&tool.args)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    if std::env::var_os("HOME").is_none_or(|v| v.is_empty())
        && let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty())
    {
        command.env("HOME", profile);
    }
    crate::tools::project_process::prepare_process_group(&mut command);
    let mut child = command.spawn().context("starting package tool")?;
    let group = crate::tools::project_process::ProcessGroup::attach(&child)?;
    let mut stdin = child.stdin.take().context("tool stdin missing")?;
    let stdout = child.stdout.take().context("tool stdout missing")?;
    let stderr = child.stderr.take().context("tool stderr missing")?;
    let clean_workspace = crate::tools::file_edit::display_path(workspace);
    let mut params = json!({
        "name": tool.name,
        "arguments": args,
        "workspace_root": clean_workspace,
    });
    if tool.name.starts_with("db__") {
        let ctx = current_command_context().unwrap_or_else(|| {
            let sandbox = crate::tools::process_sandbox::current_tool_sandbox();
            CommandExecutionContext {
                readonly_sqlite_files: Vec::new(),
                extra_roots: sandbox
                    .as_ref()
                    .map(|s| s.extra_writable_roots.clone())
                    .unwrap_or_default(),
                allow_outside_workspace: sandbox
                    .as_ref()
                    .is_some_and(|s| s.boundary == ExecutionBoundary::Host),
            }
        });
        let readonly_files: Vec<String> = ctx
            .readonly_sqlite_files
            .iter()
            .map(|p| crate::tools::file_edit::display_path(p))
            .collect();
        let extra_roots: Vec<String> = ctx
            .extra_roots
            .iter()
            .map(|p| crate::tools::file_edit::display_path(p))
            .collect();
        params["sqlite_access"] = json!({
            "readonly_files": readonly_files,
            "extra_roots": extra_roots,
            "allow_outside_workspace": ctx.allow_outside_workspace,
        });
    }
    let request = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": params,
    }))?;
    ensure!(request.len() <= 1048576, "package tool input exceeds 1 MiB");
    let io = async {
        tokio::try_join!(
            async {
                stdin.write_all(&request).await?;
                stdin.write_all(b"\n").await?;
                stdin.shutdown().await?;
                drop(stdin);
                Ok::<_, anyhow::Error>(())
            },
            bounded(stdout),
            bounded(stderr),
            async { Ok::<_, anyhow::Error>(child.wait().await?) }
        )
    };
    let result = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(tool.timeout_seconds), io) => result.context("package tool timed out")?,
        _ = cancel.cancelled() => Err(anyhow::anyhow!("skill package stopped during tool execution")),
    };
    // Also stop descendants when a child exits but keeps an output pipe open.
    let _ = group.terminate();
    let ((), stdout, stderr, status) = result?;
    ensure!(
        status.success(),
        "package tool exited {status}: {}",
        String::from_utf8_lossy(&stderr)
    );
    let response: Value = serde_json::from_slice(&stdout)
        .context("package tool must return one JSON-RPC response on stdout")?;
    ensure!(
        response["jsonrpc"] == "2.0" && response["id"] == 1,
        "invalid package JSON-RPC response"
    );
    if let Some(error) = response.get("error") {
        anyhow::bail!("package tool error: {error}");
    }
    response
        .get("result")
        .cloned()
        .context("package tool result missing")
}

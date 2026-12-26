//! Host-side tool execution backend (permissions, approvals, entry rules, managed
//! file baselines, workspace change tracking, and plugin/page tool dispatch).
//!
//! Kept strictly decoupled from the agent driver loop so the Context-as-Code v2
//! driver can invoke any host capability cleanly without legacy ReAct baggage.

use super::{Session, managed_files};
use crate::runtime::agent_program;
use crate::server::agent_service::{self, AgentServiceState};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

pub(super) mod edit_targets;
#[cfg(test)]
mod edit_tests;

const SHELL_MODULE_ONLY_MESSAGE: &str = "SHELL_MODULE_ONLY: Shell execution is disabled in this session or restricted plugin context (allow_shell=false).";

/// Which host capabilities a plugin-owned session may reach. `register_image`
/// is deliberately missing: it reads local files, and a plugin page owns none
/// outside its own workspace.
fn sys_probe_page_allows(plugin_owned: bool) -> bool { !plugin_owned }

pub(super) fn page_allows(s: &Session<'_>, name: &str) -> bool {
    if crate::tools::sys_info::is_tool(name) { return sys_probe_page_allows(s.plugin.is_some()); }
    let Some(owner) = &s.plugin else {
        return true;
    };
    matches!(
        name,
        "read_tool_contracts"
            | "read_program_guide"
            | "read_attachment"
            | "analyze_images"
            | "generate_image"
            | "image_analysis_results"
            | "view_image"
            | "list_skills"
            | "read_skill"
            | "unload_skill"
            | "read_session_history"
            | "list_sessions"
            | "read_asset"
            | "snapshot"
            | "session_diagnostics"
            | "pricing_list"
            | "list_context_assets"
            | "find_library_methods"
            | "ask_user"
    ) || crate::runtime::function_frames::is_tool(name)
        || s.state
            .tool_catalog
            .as_ref()
            .is_some_and(|c| c.packages.owns_tool(owner, name) || c.packages.builtin_tool(name))
}

pub(super) fn visual_context(
    s: &Session<'_>,
    node: &str,
) -> Result<crate::media::visual_artifacts::VisualContext> {
    Ok(crate::media::visual_artifacts::VisualContext {
        turn: Some(s.turn),
        identity: json!({
            "task_id": s.task,
            "request_id": s.turn,
            "node_id": node,
            "runtime": "single_agent",
            "agent_id": s.delegate_id(),
            "task_node_id": s.task_node_id.as_ref()
        }),
        allowed_artifact_ids: crate::media::visual_artifacts::task_artifact_ids(
            s.state.workspace.root(),
            s.task,
        )?,
        ..Default::default()
    })
}

async fn page_tool_result(
    s: &Session<'_>,
    node: &str,
    call_id: &str,
    name: &str,
    args: &Value,
    answer: Value,
) -> Result<Value> {
    use base64::Engine;
    let source = json!({
        "source": "plugin_page",
        "tool": name,
        "arguments": args,
        "document": answer["document"],
        "project_id": answer["document"]["project_id"],
        "source_revision": answer["document"]["revision"]
    });
    let parts = answer["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let metas = parts
        .iter()
        .filter(|part| part["type"] == "image")
        .map(|part| part["meta"].clone())
        .collect::<Vec<_>>();
    let mut review = None;
    let mut review_unavailable = None;
    if !metas.is_empty() {
        match crate::server::plugin_io::review_brief(
            s.state,
            s.task,
            name,
            args,
            &answer["document"],
            &json!(metas),
        )
        .await
        {
            Ok(brief) => review = brief,
            Err(error) => review_unavailable = Some(format!("{error:#}")),
        }
    }
    let mut data = Vec::new();
    let mut images = Vec::new();
    for part in parts {
        match part["type"].as_str() {
            Some("text") => {
                let text = part["text"].as_str().unwrap_or_default();
                data.push(serde_json::from_str(text).unwrap_or_else(|_| json!(text)));
            }
            Some("image") => {
                let mime = part["mimeType"].as_str().unwrap_or("image/png");
                ensure!(
                    matches!(mime, "image/png" | "image/jpeg" | "image/webp"),
                    "unsupported page image type"
                );
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(part["data"].as_str().unwrap_or_default())
                    .context("page image is not base64")?;
                ensure!(bytes.len() <= 16 * 1024 * 1024, "page image too large");
                let mut visual = visual_context(s, node)?;
                visual.source_tool_call_id = call_id.to_owned();
                let mut metadata = source.clone();
                metadata["image_meta"] = part["meta"].clone();
                if let Some(review) = &review {
                    metadata["review"] = json!({
                        "instructions": review["instructions"],
                        "subject": review["subjects"][images.len()]
                    });
                }
                let image = crate::media::visual_artifacts::save(
                    s.state.workspace.root(),
                    &visual,
                    metadata,
                    &bytes,
                )?;
                let mut entry = json!({"artifact_id": image["artifact_id"], "mime_type": mime});
                if !part["meta"].is_null() {
                    entry["meta"] = part["meta"].clone();
                }
                images.push(entry);
            }
            _ => {}
        }
    }
    let ok = answer["ok"].as_bool().unwrap_or(false);
    let mut result = json!({
        "status": if ok { "succeeded" } else { "failed" },
        "data": if data.len() == 1 { data.pop().unwrap() } else { json!(data) },
    });
    if let Some(document) = answer.get("document") {
        result["document"] = document.clone();
    }
    if let Some(first) = images.first() {
        result["artifact_id"] = first["artifact_id"].clone();
        result["images"] = json!(images);
    }
    if let Some(error) = review_unavailable {
        result["review_instructions_unavailable"] = json!(error);
    }
    Ok(result)
}

#[allow(dead_code)]
pub(super) async fn business_tool(
    s: &Session<'_>,
    node: &str,
    name: &str,
    args: Value,
    call_id: &str,
) -> Result<Value> {
    business_tool_inner(s, node, name, args, call_id, false, false).await
}

/// Execute one host capability call with full permission, approval, entry rules,
/// file-baseline, and plugin routing enforcement.
#[allow(dead_code)]
pub(super) async fn business_tool_inner(
    s: &Session<'_>,
    node: &str,
    name: &str,
    args: Value,
    call_id: &str,
    allow_shell: bool,
    program_read: bool,
) -> Result<Value> {
    let process_tool = crate::tools::project_process::is_execution(name) || name == "get_project_process";
    ensure!(!process_tool || (allow_shell && s.plugin.is_none()), SHELL_MODULE_ONLY_MESSAGE);
    ensure!(
        !process_tool || (!s.ban_execution && s.state.permission_mode != agent_service::PermissionMode::ReadOnly),
        "permission_denied: {name}"
    );
    ensure!(page_allows(s, name), "PLUGIN_SCOPE_DENIED: {name}");
    if name == "http_request" && s.state.permission_mode == agent_service::PermissionMode::ReadOnly {
        ensure!(matches!(args["method"].as_str().unwrap_or("GET").to_ascii_uppercase().as_str(), "GET" | "HEAD"), "permission_denied: HTTP write method in read-only mode");
    }
    if name == "read_session_history" {
        let mut args = args;
        if s.delegate_id().is_some() || s.plugin.is_some() {
            ensure!(
                args["task_id"].as_str().is_none_or(|task| task == s.task),
                "this session may only read this conversation"
            );
            ensure!(
                args["scope"]
                    .as_str()
                    .is_none_or(|scope| scope == "conversation"),
                "this session cannot search other tasks"
            );
            args["task_id"] = json!(s.task);
        }
        return crate::context::session_history::read_for_call(
            s.state.workspace.root(),
            s.task,
            &args,
            Some(call_id),
        )
        .await;
    }
    if let Some(permission) = crate::server::builtin_plugins::desktop::permission(name) {
        let catalog = s.state.tool_catalog.as_ref().context("tool catalog unavailable")?;
        let handler = catalog.handler(name)?;
        let mode = s.state.permission_mode;
        ensure!(permission.allows(mode, s.ban_execution), "permission_denied: {name}");
        if crate::server::builtin_plugins::desktop::requires_confirmation(name)
            && matches!(mode, agent_service::PermissionMode::Ask | agent_service::PermissionMode::AutoReview)
        {
            crate::tools::tool_approvals::wait(s.state, s.task, s.model, s.delegate_id(), call_id, name, &args, s.cancel).await?;
        }
        let mut visual = visual_context(s, node)?;
        visual.source_tool_call_id = call_id.to_owned();
        visual.source_event_id = format!("{}:tool:{call_id}", s.task);
        return crate::server::builtin_plugins::desktop::scoped(visual, s.cancel.clone(),
            handler(s.state.workspace.clone(), name.to_owned(), args)).await;
    }
    if agent_program::libraries::mcp_tool_name(name) {
        // Hold the same contribution from permission check through execution. Reconnect
        // cancels the old connection instead of swapping in a handler after approval.
        let tool = s.state.tool_catalog.as_ref().context("tool catalog unavailable")?.packages.mcp_tool(name)?;
        let mode = s.state.permission_mode;
        ensure!(tool.permission.allows(mode, s.ban_execution), "permission_denied: {name}");
        if matches!(mode, agent_service::PermissionMode::Ask | agent_service::PermissionMode::AutoReview)
            && !tool.permission.allows(agent_service::PermissionMode::WorkspaceWrite, s.ban_execution)
        {
            crate::tools::tool_approvals::wait(s.state, s.task, s.model, s.delegate_id(), call_id, name, &args, s.cancel).await?;
        }
        let mut args = args;
        if crate::server::builtin_plugins::blueprint::archivist::is_archivist_session(s.state.workspace.root(), &s.scope, s.task) {
            crate::server::builtin_plugins::blueprint::archivist::enforce_write_provenance(s.state.workspace.root(), s.task, name, &mut args)?;
        }
        return tokio::select! {
            biased;
            _ = s.cancel.cancelled() => anyhow::bail!("MCP tool call cancelled"),
            result = (tool.handler)(s.state.workspace.clone(), name.to_owned(), args) => result,
        };
    }
    ensure!(
        s.state.permission_mode.allows(name)
            && s.state
                .tool_catalog
                .as_ref()
                .is_none_or(|catalog| catalog.packages.allows(
                    name,
                    s.state.permission_mode,
                    s.ban_execution
                )),
        "permission_denied: {name}"
    );
    // The background reader must not follow live paths (or read another turn's data).
    if name == "read_file_lines" && s.task.starts_with("task_archivist_") {
        let conn = agent_service::open_db(s.state.workspace.root())?;
        return crate::server::builtin_plugins::blueprint::turn_evidence::changes::read_snapshot(&conn, s.task, &args);
    }
    if crate::tools::plan_tools::is_tool(name) {
        let work = s.state.workspace.clone();
        return crate::tools::plan_tools::scoped(work.root().to_path_buf(), s.task.to_owned(), s.turn, async {
            if let Some(catalog) = s.state.tool_catalog.as_deref() {
                catalog.execute(work.clone(), name, args).await
            } else {
                crate::tools::plan_tools::execute(name,args).await
            }
        }).await;
    }

    let plugin_owner = if name == "view_image" {
        None
    } else {
        crate::server::plugin_sessions::owner(s.state.workspace.root(), s.task)?
    };
    let tool_workspace = if name == "view_image" {
        s.state.workspace.clone()
    } else {
        let path = if let Some(ref plugin) = plugin_owner {
            crate::server::plugin_sessions::workspace_dir(s.state.workspace.root(), plugin)?
        } else {
            crate::context::session_browser::task_workspace(s.state.workspace.root(), s.task)?
        };
        std::sync::Arc::new(crate::tools::Workspace::new(path)?)
    };
    let mut args = args;
    if name.starts_with("blueprint__") && s.task.starts_with("task_archivist_") {
        crate::server::builtin_plugins::blueprint::archivist::prepare_write(
            s.state.workspace.root(), tool_workspace.root(), s.task, name, &mut args,
        )?;
    }
    let edit = edit_targets::resolve_edits(tool_workspace.root(), name, &mut args)?;
    let external_edit = edit.as_ref().filter(|edit| !edit.outside.is_empty());
    if let Some(edit) = &edit
        && (s.plugin.is_some() || plugin_owner.is_some())
    {
        ensure!(edit.outside.is_empty() && !edit.external_source(tool_workspace.root()),
            "PLUGIN_SCOPE_DENIED: {name}");
    }
    if external_edit.is_some() {
        ensure!(s.state.permission_mode != agent_service::PermissionMode::ReadOnly && !s.ban_execution,
            "OUTSIDE_WORKSPACE_EDIT: {name} cannot edit outside the project in read-only mode");
    }
    let mut extra_roots =
        crate::tools::tool_approvals::approved_writable_roots(s.state.workspace.root(), s.task)?;
    // Copy reads and writes are distinct permissions. Only the resolved source
    // is read; the destination workspace must never become a read grant.
    let mut outside = if name == "copy_path" {
        outside_read_paths(tool_workspace.root(), &extra_roots, name, &json!({"from":args["from"]}))
    } else {
        outside_read_paths(tool_workspace.root(), &extra_roots, name, &args)
    };
    if matches!(name, "db__query" | "db__inspect_schema" | "db__explain") {
        let host_state_db = resolve_existing_prefix(
            s.state
                .workspace
                .root()
                .join(".codex-workspace-mcp")
                .join("codex_state.db"),
        );
        outside.retain(|raw| {
            let clean = crate::tools::file_edit::strip_verbatim_prefix(std::path::Path::new(raw));
            let resolved = resolve_existing_prefix(clean);
            resolved != host_state_db
        });
    }
    if !outside.is_empty()
        && !matches!(
            s.state.permission_mode,
            crate::server::agent_service::PermissionMode::FullAccess
        )
    {
        let read_id = if external_edit.is_some() {
            format!("{call_id}:source")
        } else {
            call_id.to_owned()
        };
        crate::tools::tool_approvals::wait_outside_read(
            s.state,
            s.task,
            s.model,
            s.delegate_id(),
            &read_id,
            name,
            &args,
            &outside,
            s.cancel,
        )
        .await?;
    }
    let outside_exec = outside_exec_or_index_paths(tool_workspace.root(), name, &args);
    // A directory approval covers the same command with its explicit external target.
    // Never reuse a general shell approval as an outside-write decision.
    let directory_approval = external_edit.is_some()
        || ((process_tool || matches!(name, "git_commit" | "git_restore")) && !outside_exec.is_empty());
    let ssh_protected = crate::server::builtin_plugins::ssh::requires_approval(name, &args);
    // A report submission leaves the machine, so it is time-boxed to one card.
    let http_external = if name == "http_request" {
        let method = args["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
        let host = reqwest::Url::parse(args["url"].as_str().unwrap_or("" )).ok().and_then(|url| url.host_str().map(str::to_owned));
        !matches!(method.as_str(), "GET" | "HEAD") || !host.as_deref().is_some_and(|host| host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()))
    } else { false };
    let guarded = ssh_protected
        || crate::server::builtin_plugins::daily_report_requires_approval(name, &args)
        || (http_external && s.state.permission_mode != agent_service::PermissionMode::FullAccess);
    if guarded
        || (!directory_approval
            && !(name == "write_stdin" && args["chars"].as_str().is_none_or(str::is_empty))
            && crate::tools::tool_approvals::needs_approval(
                s.state.permission_mode,
                name,
                s.state.tool_catalog.as_deref(),
                s.ban_execution,
            ))
    {
        crate::tools::tool_approvals::wait(
            s.state,
            s.task,
            s.model,
            s.delegate_id(),
            call_id,
            name,
            &args,
            s.cancel,
        )
        .await?;
    }
    if !outside_exec.is_empty() {
        ensure!(
            !matches!(
                s.state.permission_mode,
                crate::server::agent_service::PermissionMode::ReadOnly
            ) && !s.ban_execution,
            "OUTSIDE_WORKSPACE_DENIED: {name} cannot target paths outside the workspace ({}) in read-only mode",
            outside_exec.join(", ")
        );
        if !matches!(
            s.state.permission_mode,
            crate::server::agent_service::PermissionMode::FullAccess
        ) {
            crate::tools::tool_approvals::wait_outside_write(
                s.state,
                s.task,
                s.model,
                s.delegate_id(),
                call_id,
                name,
                &args,
                &outside_exec,
                s.cancel,
            )
            .await?;
            extra_roots =
                crate::tools::tool_approvals::approved_writable_roots(s.state.workspace.root(), s.task)?;
            for raw in &outside_exec {
                if let Ok(canon) = std::path::Path::new(raw).canonicalize()
                    && crate::tools::process_sandbox::is_allowed_extra_root(&canon)
                    && !extra_roots.contains(&canon)
                {
                    extra_roots.push(canon);
                }
            }
        }
    }
    let (tool_workspace, args, is_outside_edit) = if let Some(target) = external_edit {
        // The source approval of a copy may itself have taken time.
        if !outside.is_empty() {
            target.verify(&target.root, &args)?;
        }
        if s.state.permission_mode != agent_service::PermissionMode::FullAccess {
            crate::tools::tool_approvals::wait_outside_write(
                s.state, s.task, s.model, s.delegate_id(), call_id, name,
                &args, &target.outside, s.cancel,
            ).await?;
        }
        target.verify(&target.root, &args)?;
        let workspace = crate::tools::Workspace::new(&target.root)?;
        (std::sync::Arc::new(workspace), args, true)
    } else if matches!(name, "verify_check" | "verify_test")
        && let Some(ext_dir) = outside_exec
            .first()
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir())
    {
        let mut normalized = args.clone();
        normalized["path"] = json!(".");
        (
            std::sync::Arc::new(crate::tools::Workspace::new(&ext_dir)?),
            normalized,
            true,
        )
    } else {
        (tool_workspace, args, false)
    };
    let sandbox_boundary = crate::tools::process_sandbox::ExecutionBoundary::for_mode(s.state.permission_mode);
    if crate::tools::shell_process::is_tool(name) {
        return Box::pin(execute_shell_with_context(
            sandbox_boundary,
            extra_roots,
            s.state,
            &tool_workspace,
            s.task,
            s.turn,
            s.task_node_id.as_deref(),
            name,
            &args,
            s.cancel,
            s.ban_execution,
        ))
        .await;
    }
    let allow_outside_ssh_upload = s.plugin.is_none()
        && name == "ssh__upload"
        && (s.state.permission_mode == agent_service::PermissionMode::FullAccess
            || !outside.is_empty()
            || !extra_roots.is_empty());
    crate::tools::process_sandbox::scope_tool_sandbox(sandbox_boundary, extra_roots, async {
        let destructive = name == "git_restore";
        if destructive {
            crate::tools::shell_process::wait_for_own_writers(tool_workspace.root(), s.state.workspace.root(), s.task).await?;
        }
        if s.delegate_id().is_some()
            && tool_workspace.root() != s.state.workspace.root()
            && crate::tools::workspace_changes::is_mutation(name)
            && args["background"] == true
        {
            anyhow::bail!(
                "GIT_DELEGATE_BACKGROUND_WRITE_DENIED: finish foreground processes before the branch is snapshotted"
            );
        }
        let _mutation_guard = if destructive || (crate::tools::workspace_changes::is_mutation(name)
            && outside_exec.is_empty()
            && s.delegate_id().is_none()
            && s.plugin.is_none())
        {
            Some(
                crate::tools::workspace_changes::mutation_guard(
                    tool_workspace.root(),
                    name,
                    &args,
                    s.cancel,
                )
                .await?,
            )
        } else {
            None
        };
        if destructive {
            crate::tools::workspace_changes::ensure_no_shell(s.state.workspace.root(), tool_workspace.root())?;
        }
        if let Some(edit) = &edit {
            edit.verify(tool_workspace.root(), &args)?;
        }
        let _claims = if outside_exec.is_empty() {
            crate::tools::workspace_changes::resource_keys(tool_workspace.root(), name, &args)?
                .into_iter().map(|resource| crate::tools::workspace_changes::claim_resource(
                    s.state.workspace.root(), s.task, call_id, resource,
                )).collect::<Result<Vec<_>>>()?
        } else { Vec::new() };
        let parallel_owner = s.task_node_id.as_deref().and_then(|id| {
            let conn = agent_service::open_db(s.state.workspace.root()).ok()?;
            let node = crate::runtime::function_frames::get(&conn, s.task, id).ok()?;
            node.metadata["parallel_owner"].as_str().map(str::to_owned)
        });
        let managed = if matches!(name, "write_file" | "edit_file" | "replace_range") {
            let prepared = managed_files::prepare(
                s.state.workspace.root(),
                s.task,
                tool_workspace.root(),
                name,
                args.clone(),
            )?;
            if prepared.conflict()? {
                return prepared.preserve(s.state.workspace.root(), s.task);
            }
            if name == "write_file"
                && let Some(owner) = &parallel_owner
            {
                let conn = agent_service::open_db(s.state.workspace.root())?;
                let frame = crate::runtime::function_frames::get(&conn, s.task, owner)?;
                let started = frame.metadata["file_write_clock"].as_i64().unwrap_or(0);
                if let Some(conflict) = prepared.parallel_conflict_result(
                    s.state.workspace.root(),
                    s.task,
                    owner,
                    started,
                )? {
                    return Ok(conflict);
                }
            }
            Some(prepared)
        } else {
            None
        };
        let untouched = if (crate::tools::project_process::may_change_files(name) || crate::tools::git_tools::mutates(name) || name == crate::tools::batch_edits::NAME) && outside_exec.is_empty() {
            Some(managed_files::untouched(
                s.state.workspace.root(),
                s.task,
                tool_workspace.root(),
            )?)
        } else {
            None
        };
        let mut args = managed.as_ref().map(|p| p.args.clone()).unwrap_or(args);
        if name == crate::tools::batch_edits::NAME {
            crate::tools::batch_edits::paths(tool_workspace.root(), &args)?;
            managed_files::guard_batch(s.state.workspace.root(),s.task,tool_workspace.root(),&mut args)?;
        }
        if name == "copy_path" {
            managed_files::guard_copy(s.state.workspace.root(),s.task,tool_workspace.root(),args["to"].as_str().context("missing copy destination")?)?;
        }
        let targets_external_project = is_outside_edit || !outside_exec.is_empty();
        let result = if crate::tools::workspace_changes::is_mutation(name)
            && s.delegate_id().is_none()
            && s.plugin.is_none()
            && !targets_external_project
        {
            crate::tools::workspace_changes::execute_tracked(
                s.state.clone(),
                tool_workspace.clone(),
                s.task.to_owned(),
                s.turn,
                name.to_owned(),
                args.clone(),
                s.cancel.clone(),
            )
            .await
        } else if crate::tools::workspace_changes::is_mutation(name) {
            let boundary = sandbox_boundary;
            if crate::tools::project_process::is_tool(name) {
                crate::tools::project_process::execute_with_boundary(
                    &tool_workspace,
                    name,
                    args.clone(),
                    s.cancel,
                    boundary,
                )
                .await
            } else if crate::tools::git_tools::is_tool(name) {
                crate::tools::git_tools::execute(&tool_workspace,name,&args,boundary,s.cancel).await
            } else if crate::tools::verify_tools::is_tool(name) {
                crate::tools::verify_tools::execute(&tool_workspace, name, &args, s.cancel, boundary).await
            } else if crate::tools::program_execution::is_tool(name) {
                crate::tools::program_execution::execute_with_boundary(
                    &tool_workspace,
                    &args,
                    s.cancel,
                    boundary,
                )
                .await
            } else {
                agent_service::execute_tool(
                    tool_workspace.clone(),
                    s.state.tool_catalog.as_deref(),
                    name,
                    args.clone(),
                )
                .await
            }
        } else if crate::tools::git_tools::is_tool(name) {
            crate::tools::git_tools::execute(&tool_workspace, name, &args, sandbox_boundary, s.cancel).await
        } else if crate::tools::browser_control::is_tool(name) {
            let mut visual = visual_context(s, node)?;
            visual.source_tool_call_id = call_id.to_owned();
            visual.source_event_id = format!("{}:tool:{call_id}", s.task);
            crate::tools::browser_control::execute_scoped_with_project(
                &s.state.workspace,
                tool_workspace.root(),
                &visual,
                name,
                &args,
            )
            .await
        } else {
            if let Some(catalog) = &s.state.tool_catalog
                && let Some(page_name) = catalog.packages.page_tool(name)
            {
                if let Some(decision) =
                    crate::server::plugin_io::authorize_page_tool(s.state, s.task, name, &args).await?
                    && decision["allowed"] == false
                {
                    return Ok(json!({
                        "host_denied": true,
                        "code": decision["code"],
                        "message": decision["message"],
                        "question": decision["question"]
                    }));
                }
                let supplied = args.clone();
                let answer = match crate::tools::page_tools::call(s.task, &page_name, args, s.cancel).await
                {
                    Ok(answer) => answer,
                    Err(error) => {
                        if error
                            .to_string()
                            .starts_with(crate::tools::page_tools::PAGE_CLOSED)
                        {
                            s.cancel.cancel();
                        }
                        return Err(error);
                    }
                };
                return page_tool_result(s, node, call_id, name, &supplied, answer).await;
            }
            if let Some(catalog) = &s.state.tool_catalog
                && catalog.packages.declares_tool(name)
            {
                let queried = args["task_id"].as_str().map(str::to_owned);
                let mut output = tokio::select! {
                    result = async {
                        if crate::server::builtin_plugins::ssh::is_tool(name) {
                            crate::server::builtin_plugins::ssh::scoped_with_policy(
                                s.task.to_owned(),
                                ssh_protected,
                                allow_outside_ssh_upload,
                                crate::server::plugin_io::execute(
                                    s.state,
                                    s.task,
                                    tool_workspace.clone(),
                                    name,
                                    args.clone(),
                                ),
                            )
                            .await
                        } else if crate::server::builtin_plugins::headless_ui::is_tool(name) {
                            let mut visual = visual_context(s, node)?;
                            visual.source_tool_call_id = call_id.to_owned();
                            visual.source_event_id = format!("{}:tool:{call_id}", s.task);
                            crate::server::builtin_plugins::headless_ui::scoped(
                                s.state.workspace.root().to_path_buf(),
                                visual,
                                s.cancel.clone(),
                                crate::server::plugin_io::execute(
                                    s.state,
                                    s.task,
                                    tool_workspace.clone(),
                                    name,
                                    args.clone(),
                                ),
                            )
                            .await
                        } else if crate::server::builtin_plugins::medical::is_tool(name) {
                            let mut visual = visual_context(s, node)?;
                            visual.source_tool_call_id = call_id.to_owned();
                            visual.source_event_id = format!("{}:tool:{call_id}", s.task);
                            crate::server::builtin_plugins::medical::scoped(
                                s.state.workspace.root().to_path_buf(),
                                visual,
                                crate::server::plugin_io::execute(
                                    s.state,
                                    s.task,
                                    tool_workspace.clone(),
                                    name,
                                    args.clone(),
                                ),
                            )
                            .await
                        } else if crate::plugin_host::is_design_tool(name) {
                            let mut visual = visual_context(s, node)?;
                            visual.source_tool_call_id = call_id.to_owned();
                            visual.source_event_id = format!("{}:tool:{call_id}", s.task);
                            crate::plugin_host::scoped_design_visual(
                                s.state.workspace.root().to_path_buf(),
                                visual,
                                crate::server::builtin_plugins::scoped_plugin(
                                    s.task.to_owned(),
                                    guarded,
                                    crate::server::plugin_io::execute(
                                        s.state,
                                        s.task,
                                        tool_workspace.clone(),
                                        name,
                                        args.clone(),
                                    ),
                                ),
                            )
                            .await
                        } else {
                            // Plugins that need the calling task inside their handler
                            // scope; every other tool simply runs.
                            let approved_db_reads: Vec<std::path::PathBuf> = if matches!(
                                name,
                                "db__query" | "db__inspect_schema" | "db__explain"
                            ) {
                                outside
                                    .iter()
                                    .map(|raw| {
                                        crate::tools::file_edit::strip_verbatim_prefix(
                                            std::path::Path::new(raw),
                                        )
                                    })
                                    .collect()
                            } else {
                                Vec::new()
                            };
                            let run_plugin = crate::server::builtin_plugins::scoped_plugin(
                                s.task.to_owned(),
                                guarded,
                                crate::server::plugin_io::execute(
                                    s.state,
                                    s.task,
                                    tool_workspace.clone(),
                                    name,
                                    args.clone(),
                                ),
                            );
                            if crate::server::builtin_plugins::studio3d::needs_visual_context(name) {
                                scope_studio3d_visual_if_needed(s, node, call_id, name, run_plugin).await
                            } else if approved_db_reads.is_empty() {
                                run_plugin.await
                            } else {
                                crate::server::skill_packages::command::scope_command_context(
                                    crate::server::skill_packages::command::CommandExecutionContext {
                                        readonly_sqlite_files: approved_db_reads,
                                        extra_roots: Vec::new(),
                                        allow_outside_workspace: false,
                                    },
                                    run_plugin,
                                )
                                .await
                            }
                        }
                    } => result?,
                    _ = s.cancel.cancelled() => anyhow::bail!("task cancelled during skill tool execution"),
                };
                let root = s.state.workspace.root();
                if output["status"] == "accepted"
                    && let Some(job) = output["task_id"].as_str()
                    && crate::server::plugin_jobs::poll_tool(name).is_some()
                {
                    crate::server::plugin_jobs::record(
                        root,
                        s.task,
                        name,
                        job,
                        call_id,
                        s.task_node_id.as_deref(),
                    )?;
                    output["host"] = json!(
                        "Accepted as a background task. The host delivers its result when it finishes."
                    );
                }
                if let Some(job) = queried
                    && name.ends_with("__task")
                    && output["status"]
                        .as_str()
                        .is_some_and(crate::server::plugin_jobs::finished)
                {
                    crate::server::plugin_jobs::complete(root, s.task, &job, "delivered")?;
                }
                return Ok(output);
            }
            let mut args = args.clone();
            if program_read {
                crate::index::source_read::mark_program_read(name, &mut args);
            }
            let allow_env_read = s.state.permission_mode
                == agent_service::PermissionMode::FullAccess
                && matches!(
                    name,
                    "read_file"
                        | "read_file_lines"
                        | "read_file_chunk"
                        | "stat_paths"
                        | "search_text"
                        | "list_dir"
                );
            crate::context::database::with_allow_project_env_read(
                allow_env_read,
                agent_service::execute_tool(
                    tool_workspace.clone(),
                    s.state.tool_catalog.as_deref(),
                    name,
                    args,
                ),
            )
            .await
        };
        if name == "copy_path" && result.is_ok() {
            managed_files::adopt_copy(
                s.state.workspace.root(),s.task,tool_workspace.root(),
                args["to"].as_str().context("missing copy destination")?,
                parallel_owner.as_deref().unwrap_or("@main"),s.turn,
            )?;
        }
        if let Some(untouched) = untouched
            && !result.as_ref().is_ok_and(|value| value["running"] == true)
        {
            untouched.adopt(
                s.state.workspace.root(),
                s.task,
                parallel_owner.as_deref(),
                s.turn,
            )?;
        }
        // A deleted or moved path keeps no baseline: the next write must compare
        // against what is on disk then, not against bytes that are gone.
        if result.is_ok()
            && matches!(name, "delete_path" | "rename_path")
        {
            for raw in [args["path"].as_str(), args["to"].as_str()].into_iter().flatten() {
                managed_files::forget(s.state.workspace.root(), s.task, tool_workspace.root(), raw)?;
            }
        }
        if let Some(prepared) = managed {
            return match result {
                Ok(value) => {
                    if prepared.committed(s.state.workspace.root(), s.task)? {
                        if value["changed"] != false {
                            prepared.record_writer(
                                s.state.workspace.root(),
                                s.task,
                                parallel_owner.as_deref().unwrap_or("@main"),
                                s.turn,
                            )?;
                        }
                        Ok(value)
                    } else {
                        prepared.preserve(s.state.workspace.root(), s.task)
                    }
                }
                Err(error)
                    if format!("{error:#}").contains("write_conflict:")
                        || prepared.conflict()? =>
                {
                    prepared.preserve(s.state.workspace.root(), s.task)
                }
                Err(error) => Err(error),
            };
        }
        if matches!(name, "read_file" | "read_file_lines")
            && let Ok(value) = &result
            && let Some(conflict) = managed_files::observe(
                s.state.workspace.root(),
                s.task,
                tool_workspace.root(),
                &args,
                value,
            )?
        {
            return Ok(conflict);
        }
        result
    })
    .await
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
async fn execute_shell_with_context(
    sandbox_boundary: crate::tools::process_sandbox::ExecutionBoundary,
    extra_roots: Vec<std::path::PathBuf>,
    state: &AgentServiceState,
    workspace: &crate::tools::Workspace,
    task: &str,
    turn: usize,
    owner: Option<&str>,
    name: &str,
    args: &Value,
    cancel: &CancellationToken,
    ban_execution: bool,
) -> Result<Value> {
    crate::tools::process_sandbox::scope_tool_sandbox(
        sandbox_boundary,
        extra_roots,
        crate::tools::shell_process::execute_program(
            state,
            workspace,
            task,
            turn,
            owner,
            name,
            args,
            cancel,
            ban_execution,
        ),
    )
    .await
}


pub(super) fn outside_exec_or_index_paths(
    workspace: &std::path::Path,
    name: &str,
    args: &Value,
) -> Vec<String> {
    let root = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let mut raw_candidates = Vec::new();
    match name {
        "exec_command" => {
            if let Some(w) = args["workdir"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                raw_candidates.push(w);
            }
        }
        "run_program" | "run_project_script" | "install_dependencies" => {
            if let Some(p) = args["project_path"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                raw_candidates.push(p);
            }
        }
        "verify_check" | "verify_test" => {
            if let Some(p) = args["path"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                raw_candidates.push(p);
            }
        }

        "git_commit" | "git_restore" => {
            if let Some(w) = args["repo"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                raw_candidates.push(w);
            }
            if let Some(w) = args["workspace_root"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                raw_candidates.push(w);
            }
            if let Some(paths) = args["paths"].as_array() {
                for item in paths {
                    if let Some(p) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        raw_candidates.push(p);
                    }
                }
            }
        }
        "sync_git"
        | "code_index__index"
        | "index_rust_workspace"
        | "index_ts_workspace"
        | "index_go_workspace"
        | "index_python_workspace" => {
            if let Some(w) = args["workspace_root"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                raw_candidates.push(w);
            }
        }
        _ => {}
    }
    let mut found = Vec::new();
    for raw in raw_candidates {
        let p = std::path::Path::new(raw);
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        let resolved = full.canonicalize().unwrap_or(full);
        if !resolved.starts_with(&root) {
            let s = resolved.to_string_lossy().into_owned();
            if !found.contains(&s) {
                found.push(s);
            }
        }
    }
    found
}

fn resolve_existing_prefix(path: std::path::PathBuf) -> std::path::PathBuf {
    let mut probe=path.as_path();
    let mut suffix=Vec::new();
    while !probe.exists() && std::fs::symlink_metadata(probe).is_err() {
        let Some(name)=probe.file_name() else { return path; };
        suffix.push(name.to_os_string());
        let Some(parent)=probe.parent() else { return path; };
        probe=parent;
    }
    let mut resolved=probe.canonicalize().unwrap_or_else(|_|probe.to_path_buf());
    for name in suffix.iter().rev() { resolved.push(name); }
    resolved
}

pub(super) fn outside_read_paths(
    workspace: &std::path::Path,
    extra_roots: &[std::path::PathBuf],
    name: &str,
    args: &Value,
) -> Vec<String> {
    let is_read = matches!(
        name,
        "list_dir"
            | "search_text"
            | "stat_paths"
            | "copy_path"
            | "ssh__upload"
            | "db__query"
            | "db__inspect_schema"
            | "db__explain"
            | "read_git"
            | "blueprint__overview"
            | "blueprint__open"
            | "blueprint__search"
            | "blueprint__graph_path"
            | "blueprint__read_module"
            | "blueprint__read_graph"
            | "blueprint__read_playbook"
            | "blueprint__list_inbox"
            | "blueprint__impact"
            | "blueprint__verify_sync"
            | "workspace_info"
            | "git_status"
            | "git_diff"
            | "git_log"
            | "git_blame"
            | "code_index__status"
            | "code_index__list"
            | "code_index__search"
            | "code_index__read"
            | "rust_index_status"
            | "ts_index_status"
            | "go_index_status"
            | "python_index_status"
            | "list_rust_symbols"
            | "list_ts_symbols"
            | "list_go_symbols"
            | "list_python_symbols"
            | "search_rust_symbols"
            | "search_ts_symbols"
            | "search_go_symbols"
            | "search_python_symbols"
    ) || crate::index::source_read::is_source_read(name);
    if !is_read {
        return Vec::new();
    }
    let root = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let is_git_read = matches!(name, "git_status" | "git_diff" | "git_log");
    let resolve_base = |raw: &str| {
        let path = crate::tools::file_edit::strip_verbatim_prefix(std::path::Path::new(raw.trim()));
        if (name.starts_with("blueprint__") || is_git_read) && path.is_relative() {
            root.join(path)
        } else {
            path
        }
    };
    let explicit_repo = is_git_read
        .then(|| args["repo"].as_str().filter(|raw| !raw.trim().is_empty()))
        .flatten()
        .map(resolve_base);
    let explicit_ws = args["workspace_root"]
        .as_str()
        .filter(|raw| !raw.trim().is_empty())
        .map(resolve_base);
    let base = explicit_repo.clone().or_else(|| explicit_ws.clone());
    let outside = |path: std::path::PathBuf| {
        let resolved = resolve_existing_prefix(path);
        !resolved.starts_with(&root)
            && !extra_roots.iter().any(|extra| resolved.starts_with(extra))
    };
    let mut found = Vec::new();
    for candidate in explicit_repo.iter().chain(explicit_ws.iter()) {
        if outside(candidate.clone()) {
            let label = candidate.to_string_lossy().into_owned();
            if !found.contains(&label) {
                found.push(label);
            }
        }
    }
    if name != "read_git" {
        for raw in args["path"]
            .as_str()
            .into_iter()
            .chain(args["from"].as_str())
            .chain((name != "copy_path").then(|| args["to"].as_str()).flatten())
            .chain(
                (name == "blueprint__impact")
                    .then(|| args["file_path"].as_str())
                    .flatten(),
            )
            .chain(
                (name == "ssh__upload")
                    .then(|| args["local_path"].as_str())
                    .flatten(),
            )
            .chain(
                matches!(name, "db__query" | "db__inspect_schema" | "db__explain")
                    .then(|| args["sqlite_path"].as_str())
                    .flatten(),
            )
            .chain(
                args["paths"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
        {
            let clean = crate::tools::file_edit::strip_verbatim_prefix(std::path::Path::new(raw));
            let full = if clean.is_absolute() {
                clean
            } else {
                base.clone().unwrap_or_else(|| root.clone()).join(clean)
            };
            if outside(full) && !found.iter().any(|known| known == raw) {
                found.push(raw.to_owned());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::SHELL_MODULE_ONLY_MESSAGE;

    #[test]
    fn shell_denial_message_describes_the_allow_shell_boundary() {
        assert!(SHELL_MODULE_ONLY_MESSAGE.contains("allow_shell=false"));
        assert!(!SHELL_MODULE_ONLY_MESSAGE.contains("@virtual helpers cannot run shell"));
    }

    #[test]
    fn sys_probes_are_not_available_to_plugin_owned_pages() {
        assert!(super::sys_probe_page_allows(false));
        assert!(!super::sys_probe_page_allows(true));
    }

    #[test]
    fn external_stat_and_copy_sources_require_read_scoping() {
        use serde_json::json;
        let root=std::env::temp_dir().join(format!("host-tools-read-scope-{}",crate::server::agent_service::uuid_like()));
        let outside=root.with_extension("external");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let workspace=crate::tools::Workspace::new(&root).unwrap();
        let file=outside.join("source.txt");
        std::fs::write(&file,"source").unwrap();
        let stat=super::outside_read_paths(&root,&[],"stat_paths",&json!({"paths":[file]}));
        assert_eq!(stat.len(),1);
        let source=outside.join("source.txt");
        let copy=super::outside_read_paths(&root,&[],"copy_path",&json!({"from":source,"to":"copy.txt"}));
        assert_eq!(copy.len(),1);
        let target=outside.join("new-copy.txt");
        let mut args = json!({"from":"source.txt","to":target});
        let edit = super::edit_targets::resolve_edits(workspace.root(), "copy_path", &mut args).unwrap().unwrap();
        assert_eq!(edit.outside.len(), 1);
        assert!(edit.outside[0].ends_with("new-copy.txt"));
        let _=std::fs::remove_dir_all(root);
        let _=std::fs::remove_dir_all(outside);
    }

    #[test]
    fn external_git_repo_alias_requires_read_scoping() {
        use serde_json::json;
        let root = std::env::temp_dir().join(format!(
            "host-tools-git-repo-{}",
            crate::server::agent_service::uuid_like()
        ));
        let outside = root.with_extension("external");
        let inside = root.join("sub");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let ext_status = super::outside_read_paths(&root, &[], "git_status", &json!({"repo": outside}));
        assert_eq!(ext_status.len(), 1);
        let ext_log = super::outside_read_paths(
            &root,
            &[],
            "git_log",
            &json!({"workspace_root": root, "repo": outside}),
        );
        assert_eq!(ext_log.len(), 1);
        let rel_escape = super::outside_read_paths(
            &root,
            &[],
            "git_diff",
            &json!({"repo": format!("../{}", outside.file_name().unwrap().to_string_lossy())}),
        );
        assert_eq!(rel_escape.len(), 1);
        let inside_ok = super::outside_read_paths(&root, &[], "git_status", &json!({"repo": "sub"}));
        assert!(inside_ok.is_empty());
        let approved_ok = super::outside_read_paths(&root, &[outside.clone()], "git_status", &json!({"repo": outside}));
        assert!(approved_ok.is_empty());

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[test]
    fn external_ssh_upload_local_path_requires_read_scoping() {
        use serde_json::json;
        let root = std::env::temp_dir().join(format!(
            "host-tools-ssh-upload-{}",
            crate::server::agent_service::uuid_like()
        ));
        let outside = root.with_extension("external");
        let inside_file = root.join("dist").join("app.bin");
        let outside_file = outside.join("part_00");
        std::fs::create_dir_all(inside_file.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(&inside_file, b"in").unwrap();
        std::fs::write(&outside_file, b"out").unwrap();

        let ext = super::outside_read_paths(
            &root,
            &[],
            "ssh__upload",
            &json!({"server_id": "s1", "local_path": outside_file, "remote_path": "/tmp/part_00"}),
        );
        assert_eq!(ext.len(), 1);

        let inside_rel = super::outside_read_paths(
            &root,
            &[],
            "ssh__upload",
            &json!({"server_id": "s1", "local_path": "dist/app.bin", "remote_path": "/tmp/app.bin"}),
        );
        assert!(inside_rel.is_empty());

        let approved_ext = super::outside_read_paths(
            &root,
            &[outside.clone()],
            "ssh__upload",
            &json!({"server_id": "s1", "local_path": outside_file, "remote_path": "/tmp/part_00"}),
        );
        assert!(approved_ext.is_empty());

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[tokio::test]
    async fn studio3d_visual_scope_injected_for_capture_offline_and_sequence() {
        use crate::server::agent_service::{AgentServiceState, PermissionMode};
        use crate::server::builtin_plugins::studio3d::{
            CAPTURE, RENDER_OFFLINE, RENDER_SEQUENCE, VISUAL,
        };
        use crate::tools::Workspace;
        use std::collections::HashMap;
        use std::sync::Arc;
        use tokio_util::sync::CancellationToken;

        let dir = tempfile::tempdir().unwrap();
        let state = AgentServiceState {
            workspace: Arc::new(Workspace::new(dir.path().to_path_buf()).unwrap()),
            model_client: reqwest::Client::new(),
            model_request_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            provider_url: String::new(),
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
        };
        let cancel = CancellationToken::new();
        let session = crate::runtime::single_agent::Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "task_visual_test",
            model: "test-model",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 64_000,
        };

        for tool in [CAPTURE, RENDER_OFFLINE, RENDER_SEQUENCE] {
            let call_id = format!("call_{tool}");
            let observed = super::scope_studio3d_visual_if_needed(
                &session,
                "step_1_1",
                &call_id,
                tool,
                async {
                    let (root, ctx) = VISUAL
                        .try_with(Clone::clone)
                        .expect("VISUAL task-local must be injected");
                    Ok((
                        root,
                        ctx.task_id().to_owned(),
                        ctx.source_tool_call_id.clone(),
                        ctx.source_event_id.clone(),
                    ))
                },
            )
            .await
            .unwrap();
            assert_eq!(observed.0, state.workspace.root());
            assert_eq!(observed.1, "task_visual_test");
            assert_eq!(observed.2, call_id);
            assert_eq!(observed.3, format!("task_visual_test:tool:{call_id}"));
        }

        let non_visual_present = super::scope_studio3d_visual_if_needed(
            &session,
            "step_1_1",
            "call_edit",
            "studio3d__edit",
            async { Ok(VISUAL.try_with(|_| ()).is_ok()) },
        )
        .await
        .unwrap();
        assert!(!non_visual_present, "non-visual tools must not receive VISUAL scope");
    }

}

async fn scope_studio3d_visual_if_needed<F, T>(
    s: &Session<'_>,
    node: &str,
    call_id: &str,
    name: &str,
    action: F,
) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    if crate::server::builtin_plugins::studio3d::needs_visual_context(name) {
        let mut visual = visual_context(s, node)?;
        visual.source_tool_call_id = call_id.to_owned();
        visual.source_event_id = format!("{}:tool:{call_id}", s.task);
        let scope = (s.state.workspace.root().to_path_buf(), visual);
        crate::server::builtin_plugins::studio3d::VISUAL
            .scope(scope, action)
            .await
    } else {
        action.await
    }
}

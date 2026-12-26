//! Rust host-tool proxy for Context-as-Code v2:
//! dispatches JS host-library traps (`io.*`, `git.*`, `process.*`, `host.*`, `session.*`, ...)
//! into Rust `host_tools` and built-in handlers, records durable `tool/call` & `tool/result`
//! events, and automatically archives `> 24KB` material results into content-addressed assets.

use super::{Session, append_event, context_doc, host_tools, tool_executor::ToolExecutor};
use crate::runtime::agent_program;
use crate::server::builtin_plugins::blueprint::portrait_pack;
use anyhow::{Result, ensure};
use serde_json::{Value, json};

#[allow(clippy::too_many_arguments)]
pub(super) async fn proxy_rust_tool(
    s: &Session<'_>,
    libs: &agent_program::libraries::Libraries,
    node: &str,
    step: usize,
    call_id: &str,
    tool_name: &str,
    mut args: Value,
    allow_shell: bool,
) -> Result<(Value, bool)> {
    if tool_name == "edit_file" {
        normalize_edit_file_args(&mut args);
    }
    let call_seq = append_event(
        s,
        "tool/call",
        json!({
            "actor": "agent",
            "turn": s.turn,
            "step": step,
            "flowNodeId": node,
            "callId": call_id,
            "name": tool_name,
            "arguments": args.to_string(),
        }),
        false,
    )
    .await?;

    let args_snapshot = args.clone();
    let (mut result, is_error) = match tool_name {
        "ask_user" => handle_ask_user(&args),
        "read_asset" => match crate::context::context_assets::read(
            s.state.workspace.root(),
            s.task,
            &args,
            None,
        ) {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "snapshot" => match crate::context::context_assets::snapshot(
            s.state.workspace.root(),
            s.task,
            &args,
        ) {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "read_attachment" => {
            let wants_save = args["save_to"]
                .as_str()
                .is_some_and(|p| !p.trim().is_empty());
            if wants_save && s.plugin.is_some() {
                (
                    json!({"error": "PLUGIN_SCOPE_DENIED: read_attachment(save_to=...) is not allowed in plugin-owned sessions"}),
                    true,
                )
            } else if wants_save
                && s.state.permission_mode == crate::server::agent_service::PermissionMode::ReadOnly
            {
                (
                    json!({"error": "PERMISSION_DENIED: read_attachment(save_to=...) is not allowed in read-only mode"}),
                    true,
                )
            } else {
                match crate::media::attachments::read(s.state, s.task, &args).await {
                    Ok(val) => (val, false),
                    Err(err) => (json!({"error": format!("{err:#}")}), true),
                }
            }
        }
        "generate_image" => {
            let context = host_tools::visual_context(s, node)?;
            match crate::media::image_generation::execute(s.state, &context, &s.state.workspace, &args, s.cancel).await {
                Ok(value) => (value, false),
                Err(error) => (json!({"error": format!("{error:#}")}), true),
            }
        }
        "register_image" => {
            // Deliberately absent from host_tools::page_allows: a plugin page
            // may not reach local files that the main conversation owns.
            ensure!(
                host_tools::page_allows(s, "register_image"),
                "PLUGIN_SCOPE_DENIED: register_image"
            );
            let context = host_tools::visual_context(s, node)?;
            match crate::media::register_image::execute(s.state, &context, &args).await {
                Ok(value) => (value, false),
                Err(error) => (json!({"error": format!("{error:#}")}), true),
            }
        }
        "analyze_images" => {
            let context = host_tools::visual_context(s, node)?;
            let result = if args["background"] == true {
                crate::media::visual_jobs::submit(s.state, &context, &args, call_id, s.model, s.cancel)
            } else {
                crate::media::image_analysis::execute(s.state, &context, &args, call_id, s.model, s.cancel).await
            };
            match result {
                Ok(val) => (val, false),
                Err(err) => (json!({"error": format!("{err:#}")}), true),
            }
        }
        "image_analysis_results" => match crate::media::visual_jobs::results(
            s.state.workspace.root(), s.task, &args, s.cancel,
        ).await {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "read_session_history" => match crate::context::session_history::read(
            s.state.workspace.root(),
            s.task,
            &args,
        )
        .await
        {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "list_sessions" => match crate::context::session_browser::list_sessions(
            s.state.workspace.root(),
            &args,
        ) {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "session_diagnostics" => match super::session_diagnostics::collect(s, &args) {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "pricing_list" => match super::model_pricing_tool::list(s, &args).await {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "pricing_update" => match super::model_pricing_tool::update(s, &args).await {
            Ok(val) => (val, false),
            Err(err) => (json!({"error": format!("{err:#}")}), true),
        },
        "blueprint__recall_turn" => {
            let mut recall_args = args.clone();
            if recall_args["task_id"].as_str().map(str::trim).filter(|value| !value.is_empty()).is_none()
                && let Some(object) = recall_args.as_object_mut() { object.insert("task_id".into(), json!(s.task)); }
            let state_root = s.state.workspace.root().to_path_buf();
            match tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
                let task_id = recall_args["task_id"].as_str().ok_or_else(|| anyhow::anyhow!("task_id is required"))?;
                let turn = recall_args["turn"].as_u64().ok_or_else(|| anyhow::anyhow!("turn is required"))? as usize;
                let project_workspace = crate::context::session_browser::task_workspace(&state_root, task_id)?;
                let conn = crate::server::agent_service::open_db(&state_root)?;
                Ok(serde_json::to_value(crate::server::builtin_plugins::blueprint::turn_evidence::read_or_extract(
                    &conn, &project_workspace, task_id, turn)? )?)
            }).await {
                Ok(Ok(value)) => (value, false),
                Ok(Err(error)) => (json!({"error":format!("{error:#}")}), true),
                Err(error) => (json!({"error":format!("recall_turn task failed: {error}")}), true),
            }
        }
        "blueprint__inspect_session" => {
            let mut inspect_args = args.clone();
            if inspect_args["task_id"]
                .as_str()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .is_none()
                && let Some(obj) = inspect_args.as_object_mut()
            {
                obj.insert("task_id".into(), json!(s.task));
            }
            let state_root = s.state.workspace.root().to_path_buf();
            match tokio::task::spawn_blocking(move || {
                crate::server::builtin_plugins::blueprint::session_dossier::inspect_session(
                    &state_root,
                    &inspect_args,
                )
            })
            .await
            {
                Ok(Ok(val)) => (val, false),
                Ok(Err(err)) => (json!({"error": format!("{err:#}")}), true),
                Err(err) => (json!({"error": format!("inspect_session task failed: {err}")}), true),
            }
        }
        "design__generative_fill" => {
            if s.state.permission_mode == crate::server::agent_service::PermissionMode::ReadOnly {
                (
                    json!({"error": "PERMISSION_DENIED: design__generative_fill is not allowed in read-only mode"}),
                    true,
                )
            } else {
                match crate::plugin_host::run_design_generative_fill(
                    s.state,
                    &s.state.workspace,
                    &args,
                    s.cancel,
                )
                .await
                {
                    Ok(val) => {
                        crate::server::builtin_plugins::forward_tool_ui_action(
                            "design__generative_fill",
                            &args,
                            &val,
                        );
                        (val, false)
                    }
                    Err(err) => (json!({"error": format!("{err:#}")}), true),
                }
            }
        }
        "list_skills" => handle_list_skills(s, libs.contains_key("design")),
        "read_skill" => handle_read_skill(s, &args, libs.contains_key("design")),
        "read_tool_contracts" => read_tool_contracts_for_session(s, libs, &args),
        "read_program_guide" => (
            json!({
                "guide": agent_program::CAPABILITIES,
                "builtin_contracts": agent_program::BUILTIN_CONTRACTS,
            }),
            false,
        ),
        "find_library_methods" => handle_find_library_methods(s, libs, &args),
        _ => match ToolExecutor::new(s).dispatch_host_call(
            node,
            tool_name,
            args,
            call_id,
            allow_shell,
            true,
        )
        .await
        {
            Ok(value) if value["host_denied"] == true => {
                let is_waiting = value["code"] == "WAITING_FOR_USER"
                    || value["code"] == agent_program::runtime::NEEDS_USER
                    || value["question"]
                        .as_str()
                        .is_some_and(|q| !q.trim().is_empty());
                if is_waiting {
                    (
                        json!({
                            "code": agent_program::runtime::NEEDS_USER,
                            "question": value["question"],
                            "message": value["message"],
                        }),
                        true,
                    )
                } else {
                    (
                        json!({
                            "error": value["message"]
                                .as_str()
                                .filter(|m| !m.trim().is_empty())
                                .unwrap_or("Host denied operation"),
                            "code": value["code"],
                            "host_denied": true,
                        }),
                        true,
                    )
                }
            }
            Ok(val) => (val, false),
            Err(err) => {
                if let Some(cap) = err.downcast_ref::<crate::tools::shell_process::OutputCapacityError>() {
                    (cap.0.clone(), true)
                } else {
                    let mut value = json!({"error": format!("{err:#}")});
                    if let Some(failure) = err.downcast_ref::<crate::tools::batch_edits::PreflightFailure>() {
                        value["failed_files"] = json!(failure.failed_files);
                    }
                    (value, true)
                }
            },
        },
    };

    if !is_error
        && let Some(slot) = crate::context::session_browser::slot_id_for_tool(tool_name)
    {
        let _ = crate::context::session_browser::record_auto_app_tag(
            s.state.workspace.root(),
            s.task,
            slot,
            &format!("tool:{tool_name}"),
        );
    }

    if crate::tools::verify_tools::is_tool(tool_name)
        && let Some(raw) = result.as_object_mut().and_then(|o| o.remove("__verify_raw"))
    {
        match crate::context::context_assets::register(s.state.workspace.root(), s.task, call_seq, tool_name, &args_snapshot, &raw) {
            Ok(reference) => result["asset_id"] = reference["asset_id"].clone(),
            Err(error) => result["asset_error"] = json!(format!("could not archive verification output: {error:#}")),
        }
    }

    let result_seq = append_event(
        s,
        "tool/result",
        json!({
            "actor": "agent",
            "turn": s.turn,
            "step": step,
            "flowNodeId": node,
            "message": {
                "role": "tool",
                "toolCallId": call_id,
                "isError": is_error,
                "content": [{"type": "text", "text": result.to_string()}],
            },
            "meta": {"result": result},
        }),
        false,
    )
    .await?;

    // Automatically archive large (> 24KB) material results into durable content-addressed
    // context assets so future turns (after VM destruction) can inspect any slice via
    // `session.read_asset({ asset_id, char_offset, max_chars })`.
    if !is_error
        && crate::context::context_assets::is_material_tool(tool_name)
        && result.to_string().chars().count() > context_doc::PEEK_FULL_LIMIT_CHARS
        && let Ok(reference) = crate::context::context_assets::register(
            s.state.workspace.root(),
            s.task,
            result_seq,
            tool_name,
            &args_snapshot,
            &result,
        )
        && let Some(asset_id) = reference["asset_id"].as_str()
        && let Some(obj) = result.as_object_mut()
    {
        obj.insert("__asset_id".into(), Value::String(asset_id.to_owned()));
    }

    Ok((result, is_error))
}

fn handle_ask_user(args: &Value) -> (Value, bool) {
    match ask_user_payload(args) {
        Ok(payload) => (payload, true),
        Err(error) => (json!({"error":error.to_string()}), true),
    }
}

fn ask_user_payload(args: &Value) -> Result<Value> {
    let question = args["question"].as_str().map(str::trim).filter(|q| !q.is_empty())
        .ok_or_else(|| anyhow::anyhow!("ask_user requires a non-empty question"))?;
    let mut payload = json!({"code":agent_program::runtime::NEEDS_USER,"question":question,"message":question});
    let Some(options) = args.get("options") else { return Ok(payload); };
    let options = options.as_array().filter(|items| (2..=5).contains(&items.len()))
        .ok_or_else(|| anyhow::anyhow!("ask_user options must contain 2 to 5 choices"))?;
    let mut labels = std::collections::HashSet::new();
    let mut normalized = Vec::new();
    let mut recommended = false;
    for option in options {
        let label = option["label"].as_str().unwrap_or_default()
            .split_whitespace().collect::<Vec<_>>().join(" ");
        ensure!(!label.is_empty() && label.chars().count() <= 100, "each option needs a label of 1 to 100 characters");
        ensure!(labels.insert(label.clone()), "option labels must be distinct");
        let description = match option.get("description") {
            Some(value) => value.as_str().ok_or_else(|| anyhow::anyhow!("option description must be text"))?
                .split_whitespace().collect::<Vec<_>>().join(" "),
            None => String::new(),
        };
        ensure!(description.chars().count() <= 300, "option description may not exceed 300 characters");
        let recommend = match option.get("recommended") {
            Some(value) => value.as_bool().ok_or_else(|| anyhow::anyhow!("recommended must be a boolean"))?,
            None => false,
        };
        ensure!(!recommend || !recommended, "only one option may be recommended");
        recommended |= recommend;
        normalized.push(json!({"label":label,"description":description,"recommended":recommend}));
    }
    payload["options"] = json!(normalized);
    Ok(payload)
}

fn handle_list_skills(s: &Session<'_>, design: bool) -> (Value, bool) {
    let project = crate::context::project_notes::task_project(s.state.workspace.root(), s.task)
        .ok()
        .flatten()
        .unwrap_or_else(|| s.state.workspace.root().to_path_buf());
    let mut items: Vec<Value> = crate::runtime::flow_skills::list(&project)
        .into_iter()
        .map(|sk| json!({"name": sk.name, "description": sk.description}))
        .collect();
    if s.plugin.is_none() {
        if let Some(global) = crate::runtime::flow_skills::user_global_root() {
            for skill in crate::runtime::flow_skills::list(&global) {
                if !items.iter().any(|item| item["name"] == skill.name) {
                    items.push(json!({"name": skill.name, "description": skill.description}));
                }
            }
        }
        if let Some(root) = crate::runtime::flow_skills::imported_root(s.state.config_path.as_deref()) {
            for skill in crate::runtime::flow_skills::list(&root) {
                if !items.iter().any(|item| item["name"] == skill.name) {
                    items.push(json!({"name": skill.name, "description": skill.description}));
                }
            }
        }
    }
    for (name, desc) in crate::runtime::flow_libraries::list_libraries(s) {
        if !items.iter().any(|it| it["name"] == name) {
            items.push(json!({"name": name, "description": desc, "library": true}));
        }
    }
    if design && !items.iter().any(|item| item["name"] == portrait_pack::NAME) {
        items.push(json!({"name": portrait_pack::NAME, "description": portrait_pack::description()}));
    }
    (Value::Array(items), false)
}

fn handle_read_skill(s: &Session<'_>, args: &Value, design: bool) -> (Value, bool) {
    let name = args["name"].as_str().unwrap_or("");
    let project = crate::context::project_notes::task_project(s.state.workspace.root(), s.task)
        .ok()
        .flatten()
        .unwrap_or_else(|| s.state.workspace.root().to_path_buf());
    let skill = crate::runtime::flow_skills::read(&project, name)
        .or_else(|| {
            if s.plugin.is_some() {
                return None;
            }
            let global = crate::runtime::flow_skills::user_global_root()?;
            crate::runtime::flow_skills::read(&global, name)
        })
        .or_else(|| {
            if s.plugin.is_some() {
                return None;
            }
            let root = crate::runtime::flow_skills::imported_root(s.state.config_path.as_deref())?;
            crate::runtime::flow_skills::read(&root, name)
        })
        .or_else(|| {
            if design { portrait_pack::read(name).map(Ok) } else { None }
        });
    match skill {
        Some(Ok(val)) => (val, false),
        Some(Err(err)) => (json!({"error": format!("{err:#}")}), true),
        None => (json!({"error": format!("skill '{name}' not found")}), true),
    }
}

pub(super) fn read_tool_contracts_for_session(
    s: &Session<'_>,
    libs: &agent_program::libraries::Libraries,
    args: &Value,
) -> (Value, bool) {
    handle_read_tool_contracts_with_defs(libs, args, || {
        let mut definitions = crate::server::agent_service::local_tools(
            &s.state.workspace,
            s.state.tool_catalog.as_deref(),
            s.ban_execution,
        );
        if let Some(catalog) = &s.state.tool_catalog {
            let active = catalog
                .packages
                .catalog()
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["enabled"] == true)
                .filter_map(|p| p["id"].as_str().map(str::to_owned))
                .collect();
            definitions.extend(catalog.packages.tools(&active));
        }
        definitions
    })
}

#[cfg(test)]
fn handle_read_tool_contracts(libs: &agent_program::libraries::Libraries, args: &Value) -> (Value, bool) {
    handle_read_tool_contracts_with_defs(libs, args, Vec::new)
}

fn handle_read_tool_contracts_with_defs(
    libs: &agent_program::libraries::Libraries,
    args: &Value,
    definitions: impl FnOnce() -> Vec<Value>,
) -> (Value, bool) {
    let mut selection = args.clone();
    if let Some(library) = selection
        .get("library")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
    {
        selection.as_object_mut().unwrap().remove("library");
        let has_methods = selection
            .get("methods")
            .and_then(Value::as_array)
            .is_some_and(|v| !v.is_empty());
        if has_methods {
            if let Some(methods) = selection.get_mut("methods").and_then(Value::as_array_mut) {
                for item in methods.iter_mut() {
                    if let Some(name) = item.as_str() {
                        let trimmed = name.trim();
                        if !trimmed.is_empty() && !trimmed.contains('.') {
                            *item = Value::String(format!("{library}.{trimmed}"));
                        }
                    }
                }
            }
        } else {
            let mut libraries = selection
                .get("libraries")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            libraries.push(Value::String(library));
            selection["libraries"] = Value::Array(libraries);
        }
    }
    let has_selection = selection.get("libraries").and_then(Value::as_array).is_some_and(|v| !v.is_empty())
        || selection.get("methods").and_then(Value::as_array).is_some_and(|v| !v.is_empty());
    let selected = if has_selection {
        match agent_program::declarations::selected(libs, &selection) {
            Ok(value) => value,
            Err(error) => return (json!({"code":"INVALID_CONTRACT_SELECTION","message":format!("{error:#}")}), true),
        }
    } else {
        libs.iter().filter(|(name, _)| !name.starts_with("mcp_")).map(|(name, methods)| (name.clone(), methods.clone())).collect()
    };
    if selection.get("overview").and_then(Value::as_bool).unwrap_or(false) {
        return (json!({"overview": agent_program::declarations::overview(&selected, &definitions())}), false);
    }
    let lazy = selected.iter().filter(|(name, _)| agent_program::declarations::lazy_contract_library(name))
        .map(|(name, methods)| (name.clone(), methods.clone())).collect::<agent_program::libraries::Libraries>();
    if lazy.is_empty() {
        return (json!({"declarations": agent_program::declarations::static_library_header(&selected)}), false);
    }
    let regular = selected.into_iter().filter(|(name, _)| !agent_program::declarations::lazy_contract_library(name)).collect();
    let mut header = if agent_program::libraries::Libraries::is_empty(&regular) { String::new() }
        else { agent_program::declarations::static_library_header(&regular) };
    let defs = definitions();
    header.push_str(&agent_program::declarations::headers(&lazy, &defs));
    let methods = lazy.values().flat_map(|methods| methods.values()).collect::<std::collections::BTreeSet<_>>();
    let schemas = defs.iter().filter_map(|definition| {
        let function = &definition["function"];
        let name = function["name"].as_str()?;
        methods.iter().any(|target| target.as_str() == name).then(|| json!({
            "tool":name,"inputSchema":function["parameters"],"structuredContentSchema":function["mcpOutputSchema"],
        }))
    }).collect::<Vec<_>>();
    (json!({"declarations":header,"schemas":schemas}), false)
}

fn handle_find_library_methods(
    s: &Session<'_>,
    libs: &agent_program::libraries::Libraries,
    args: &Value,
) -> (Value, bool) {
    let query = args["query"].as_str().unwrap_or("").to_ascii_lowercase();
    let library = args["library"].as_str();
    let mut matched = Vec::new();
    for (lib, methods) in libs {
        if library.is_some_and(|name| name != lib) { continue; }
        for (method, target) in methods {
            if query.is_empty()
                || lib.contains(&query)
                || method.to_ascii_lowercase().contains(&query)
                || target.to_ascii_lowercase().contains(&query)
            {
                matched.push(json!({"library": lib, "method": method, "tool": target}));
            }
        }
    }
    for (lib, desc) in crate::runtime::flow_libraries::list_libraries(s) {
        if library.is_some_and(|name| name != lib) { continue; }
        for m in crate::runtime::flow_libraries::public_method_names(s, &lib).unwrap_or_default() {
            if query.is_empty()
                || lib.to_ascii_lowercase().contains(&query)
                || m.to_ascii_lowercase().contains(&query)
                || desc.to_ascii_lowercase().contains(&query)
            {
                matched.push(json!({
                    "library": lib,
                    "method": m,
                    "orchestration": true,
                    "description": desc,
                }));
            }
        }
    }
    (json!({"methods": matched}), false)
}

/// Accept ergonomic single-edit shorthand `{ path, old_text, new_text }` or
/// `{ path, start_line, end_line, new_text | replacement }` in addition to
/// `{ path, edits: [...] }` for `io.edit`.
fn normalize_edit_file_args(args: &mut Value) {
    let Some(obj) = args.as_object_mut() else {
        return;
    };
    let needs_edits = match obj.get("edits") {
        None | Some(Value::Null) => true,
        Some(_) => false,
    };
    if !needs_edits {
        return;
    }
    let has_new_text = obj.get("new_text").is_some_and(Value::is_string)
        || obj.get("replacement").is_some_and(Value::is_string);
    let is_anchor_shorthand = obj.get("old_text").is_some_and(Value::is_string) && has_new_text;
    let is_line_range_shorthand =
        obj.get("start_line").is_some() && obj.get("end_line").is_some() && has_new_text;
    let is_symbol_shorthand = obj.get("symbol").is_some_and(Value::is_string) && has_new_text;
    let is_hash_anchor_shorthand =
        obj.get("start_anchor").is_some_and(Value::is_string) && has_new_text;
    if is_anchor_shorthand
        || is_line_range_shorthand
        || is_symbol_shorthand
        || is_hash_anchor_shorthand
    {
        let mut edit = serde_json::Map::new();
        if let Some(old_text) = obj.remove("old_text") {
            edit.insert("old_text".into(), old_text);
        }
        if let Some(new_text) = obj.remove("new_text").or_else(|| obj.remove("replacement")) {
            edit.insert("new_text".into(), new_text);
        }
        if let Some(start_line) = obj.remove("start_line") {
            edit.insert("start_line".into(), start_line);
        }
        if let Some(end_line) = obj.remove("end_line") {
            edit.insert("end_line".into(), end_line);
        }
        if let Some(start_anchor) = obj.remove("start_anchor") {
            edit.insert("start_anchor".into(), start_anchor);
        }
        if let Some(end_anchor) = obj.remove("end_anchor") {
            edit.insert("end_anchor".into(), end_anchor);
        }
        if let Some(symbol) = obj.remove("symbol") {
            edit.insert("symbol".into(), symbol);
        }
        if let Some(symbol_mode) = obj.remove("symbol_mode") {
            edit.insert("symbol_mode".into(), symbol_mode);
        }
        if let Some(hint) = obj.remove("line_hint") {
            edit.insert("line_hint".into(), hint);
        }
        if let Some(replace_all) = obj.get("replace_all").cloned() {
            edit.insert("replace_all".into(), replace_all);
        }
        obj.insert("edits".into(), Value::Array(vec![Value::Object(edit)]));
    }
}

#[cfg(test)]
mod tests {
    use super::{handle_read_tool_contracts, normalize_edit_file_args};
    use crate::runtime::agent_program::libraries;
    use serde_json::json;

    #[test]
    fn ask_user_accepts_text_and_one_recommendation_but_rejects_ambiguous_choices() {
        use super::ask_user_payload;
        let text = ask_user_payload(&json!({"question":"  What next?  "})).unwrap();
        assert_eq!(text["question"], "What next?");
        assert!(text.get("options").is_none());
        let allowed = json!({"question":"What next?","options":[
            {"label":" A ","description":"Safe default","recommended":true},{"label":"B"},
        ]});
        let result = ask_user_payload(&allowed).unwrap();
        assert_eq!(result["options"][0], json!({"label":"A","description":"Safe default","recommended":true}));
        assert_eq!(result["options"][1]["recommended"], false);
        let mut bad = allowed.clone();
        bad["options"][1]["recommended"] = json!(true);
        assert!(ask_user_payload(&bad).unwrap_err().to_string().contains("only one"));
        bad["options"][1] = json!({"label":" A"});
        assert!(ask_user_payload(&bad).unwrap_err().to_string().contains("distinct"));
    }

    #[test]
    fn read_tool_contracts_filters_libraries_methods_and_legacy_library() {
        let libs = libraries::builtin();
        let (io_only, failed) = handle_read_tool_contracts(&libs, &json!({"libraries":["io"]}));
        assert!(!failed);
        assert!(io_only["declarations"].as_str().unwrap().contains("declare namespace io"));
        assert!(!io_only["declarations"].as_str().unwrap().contains("declare namespace git"));
        let (one, failed) = handle_read_tool_contracts(&libs, &json!({"library":"git","overview":false}));
        assert!(!failed);
        let text = one["declarations"].as_str().unwrap();
        assert!(text.contains("function status"));
        let (method_only, failed) = handle_read_tool_contracts(&libs, &json!({"methods":["git.status"]}));
        assert!(!failed);
        let method_text = method_only["declarations"].as_str().unwrap();
        assert!(method_text.contains("function status"));
        assert!(!method_text.contains("function diff"));
        let (overview, failed) = handle_read_tool_contracts(&libs, &json!({"libraries":["io"],"overview":true}));
        assert!(!failed);
        assert!(overview["overview"].as_str().unwrap().contains("io"));
    }

    #[test]
    fn portrait_pack_host_discovery_respects_scope_and_project_override() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::server::agent_service::tests::test_state(dir.path(), "127.0.0.1:1".parse().unwrap());
        let cancel = tokio_util::sync::CancellationToken::new();
        let session = super::Session {
            state: &state, task: "portrait", model: "m", turn: 1, cancel: &cancel,
            scope: "main".into(), parent: None, agent_id: None, task_node_id: None,
            plugin: None, ban_execution: false, input_budget: 100_000,
        };
        let name = super::portrait_pack::NAME;
        let args = serde_json::json!({"name": name});
        let count = |enabled| super::handle_list_skills(&session, enabled).0.as_array().unwrap()
            .iter().filter(|s| s["name"] == name).count();
        assert_eq!(count(false), 0);
        assert!(super::handle_read_skill(&session, &args, false).1);
        assert_eq!(count(true), 1);
        assert_eq!(super::handle_read_skill(&session, &args, true).0["scope"], "bundled");
        let project_skill = dir.path().join(crate::runtime::flow_skills::DIR).join(name);
        std::fs::create_dir_all(&project_skill).unwrap();
        let local = format!("---\nname: {name}\ndescription: local\n---\nUse local instructions.");
        std::fs::write(project_skill.join("SKILL.md"), &local).unwrap();
        assert_eq!(count(true), 1);
        assert_eq!(super::handle_read_skill(&session, &args, true).0["content"], local);
    }

    #[test]
    fn read_tool_contracts_returns_full_schema_for_plugin_libraries_like_ssh() {
        let mut libs = libraries::builtin();
        libs.insert(
            "ssh".into(),
            std::collections::BTreeMap::from([
                ("add_server".into(), "ssh__add_server".into()),
                ("exec".into(), "ssh__exec".into()),
            ]),
        );
        let defs = vec![json!({
            "type": "function",
            "function": {
                "name": "ssh__add_server",
                "description": "Register a new SSH server profile.",
                "parameters": {
                    "type": "object",
                    "required": ["name", "host", "username"],
                    "properties": {
                        "name": { "type": "string" },
                        "host": { "type": "string" },
                        "port": { "type": "integer" },
                        "username": { "type": "string" },
                        "credential": { "type": "string" }
                    }
                }
            }
        })];
        let (result, failed) = super::handle_read_tool_contracts_with_defs(
            &libs,
            &json!({"methods": ["ssh.add_server"]}),
            || defs,
        );
        assert!(!failed);
        let decl = result["declarations"].as_str().unwrap();
        assert!(decl.contains("declare namespace ssh"), "{decl}");
        assert!(decl.contains("function add_server(args:"), "{decl}");
        assert!(decl.contains("host: (string)"), "{decl}");
        assert!(decl.contains("credential?: (string)"), "{decl}");
        assert_eq!(result["schemas"][0]["tool"], "ssh__add_server");
    }

    #[test]
    fn blueprint_read_tool_contracts_includes_all_registered_schemas() {
        let (runtime, tools) = crate::server::skill_packages::test_runtime();
        let defs = tools.packages.tools(&tools.packages.enabled());
        let libs = libraries::catalog(&defs, &tools.packages.catalog());
        assert!(crate::runtime::agent_program::declarations::lazy_contract_library("blueprint"));
        let (result, failed) = super::handle_read_tool_contracts_with_defs(
            &libs, &json!({"libraries":["blueprint"]}), || defs,
        );
        assert!(!failed, "{result}");
        let text = result["declarations"].as_str().unwrap();
        let schemas = result["schemas"].as_array().unwrap();
        let methods = [
            "overview",
            "open",
            "search",
            "graph_path",
            "read_module",
            "read_graph",
            "read_playbook",
            "inspect_session",
            "recall_turn",
            "list_inbox",
            "resolve_inbox",
            "impact",
            "verify_sync",
            "prune_stale",
            "upsert_entities",
            "upsert_graph",
            "upsert_playbook",
            "upsert_module",
            "patch_class_metadata",
            "upsert_class_method",
            "set_class_relation",
            "upsert_relations",
        ];
        assert_eq!(schemas.len(), methods.len());
        for method in methods {
            assert!(text.contains(&format!("function {method}(args:")), "{text}");
            let schema = schemas.iter().find(|s| s["tool"] == format!("blueprint__{method}")).unwrap();
            assert!(schema["inputSchema"]["properties"].is_object(), "{schema}");
        }
        assert!(text.contains("source_port: (string)"), "{text}");
        runtime.shutdown().unwrap();
    }

    #[test]
    fn edit_file_shorthand_normalizes_to_edits_array() {
        let mut args = json!({
            "path": "src/a.ts",
            "old_text": "foo",
            "new_text": "bar",
            "replace_all": true,
        });
        normalize_edit_file_args(&mut args);
        assert_eq!(
            args,
            json!({
                "path": "src/a.ts",
                "replace_all": true,
                "edits": [{"old_text": "foo", "new_text": "bar", "replace_all": true}],
            })
        );

        let mut already = json!({
            "path": "src/a.ts",
            "edits": [{"old_text": "a", "new_text": "b"}],
        });
        let expected = already.clone();
        normalize_edit_file_args(&mut already);
        assert_eq!(already, expected);

        let mut line_shorthand = json!({
            "path": "src/a.ts",
            "start_line": 10,
            "end_line": 20,
            "replacement": "new block",
        });
        normalize_edit_file_args(&mut line_shorthand);
        assert_eq!(
            line_shorthand,
            json!({
                "path": "src/a.ts",
                "edits": [{"start_line": 10, "end_line": 20, "new_text": "new block"}],
            })
        );
    }

    #[test]
    fn read_tool_contracts_qualifies_bare_methods_with_library_param() {
        let libs = libraries::Libraries::from([(
            "ssh".into(),
            [
                ("upload".into(), "ssh__upload".into()),
                ("exec".into(), "ssh__exec".into()),
                ("add_server".into(), "ssh__add_server".into()),
            ]
            .into(),
        )]);
        let defs = vec![
            json!({"function": {"name": "ssh__upload", "parameters": {"type": "object", "properties": {"local_path": {"type": "string"}}}}}),
            json!({"function": {"name": "ssh__exec", "parameters": {"type": "object", "properties": {"command": {"type": "string"}}}}}),
            json!({"function": {"name": "ssh__add_server", "parameters": {"type": "object", "properties": {"host": {"type": "string"}}}}}),
        ];
        // Bare method names combined with `library` should auto-qualify and select ONLY those methods.
        let (result, failed) = super::handle_read_tool_contracts_with_defs(
            &libs,
            &json!({"library": "ssh", "methods": ["upload", "ssh.exec"]}),
            || defs.clone(),
        );
        assert!(!failed, "{result}");
        let decl = result["declarations"].as_str().unwrap();
        assert!(decl.contains("function upload("), "{decl}");
        assert!(decl.contains("function exec("), "{decl}");
        assert!(!decl.contains("function add_server("), "should not pull unselected library methods: {decl}");
        assert_eq!(result["schemas"].as_array().unwrap().len(), 2);

        // `library` alone still selects the whole library.
        let (whole, whole_failed) = super::handle_read_tool_contracts_with_defs(
            &libs,
            &json!({"library": "ssh"}),
            || defs,
        );
        assert!(!whole_failed, "{whole}");
        assert_eq!(whole["schemas"].as_array().unwrap().len(), 3);
    }
}

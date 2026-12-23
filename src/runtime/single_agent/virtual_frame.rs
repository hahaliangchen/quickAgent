//! Isolated, isomorphic `@virtual` function frame runner (Context-as-Code v2).
//!
//! Core properties:
//! - **Strict Stack-Frame Isolation**: Child frame sees ONLY its own function
//!   signature, `@virtual` contract, bound parameters, `@uses` captures, and
//!   the parent's regular host libraries and execution boundary. It NEVER
//!   inherits outer conversation history, `MAIN_PROMPT`, or `session.*`.
//! - **Isomorphic Engine**: Inside the isolated frame, the model writes raw JS
//!   with the exact same `.d.ts` + Rust proxy + `// =>` + `EPHEMERAL_PEEK` loop
//!   as the outer driver, finishing with native JS `return <json_value>;`.
//! - **Stack-Frame GC + Factual Receipt**: As soon as the child returns, its
//!   entire `Runtime` and `ContextDocument` are dropped, and a compact factual
//!   `VirtualCallReceipt` (steps, files read/edited, returned summary) is given
//!   to the parent trace so the outer AI always knows what the virtual call did.

use super::{
    Session,
    context_doc::{self, ContextDocument, INLINE_LIMIT_CHARS, SegmentContextHints},
    model_call,
    tool_executor::ToolExecutor,
};
use crate::runtime::agent_program::{Runtime, State, libraries::Libraries, runtime::ActionKind};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct DelegateModelOverride {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
}

impl DelegateModelOverride {
    pub(super) fn is_empty(&self) -> bool {
        self.provider.is_none() && self.model.is_none() && self.reasoning_effort.is_none()
    }
}

#[derive(Clone, Debug)]
pub(super) struct VirtualCallSpec {
    pub action_id: String,
    pub fn_name: String,
    pub signature: String,
    pub contract: String,
    pub params: Vec<(String, Value)>,
    pub captures: BTreeMap<String, Value>,
    pub partial_locals: Vec<(String, Value)>,
    /// Optional explicit tool allowlist propagated from `context.tools` / `tools`
    /// (e.g. `Some(vec![])` enforces a zero-tool pure-JSON generation leaf).
    pub allowed_tools: Option<Vec<String>>,
    /// Optional per-call model / provider / reasoning_effort chosen by the parent agent
    /// via `host.delegate({ ..., provider?, model?, reasoning_effort? })`.
    pub model_override: Option<DelegateModelOverride>,
}

#[derive(Clone, Debug)]
pub(super) struct VirtualCallReceipt {
    pub fn_name: String,
    pub args_preview: String,
    pub steps: usize,
    pub elapsed_ms: u64,
    pub files_read: Vec<String>,
    pub files_written: Vec<String>,
    pub returned_preview: String,
    pub failed: bool,
}

impl VirtualCallReceipt {
    pub(super) fn format_line(&self) -> String {
        let mut parts = vec![
            format!("{} step(s)", self.steps),
            super::runtime_nudges::format_duration_compact(self.elapsed_ms),
        ];
        if !self.files_read.is_empty() {
            parts.push(format!("read: {}", self.files_read.join(", ")));
        }
        if !self.files_written.is_empty() {
            parts.push(format!("edited: {}", self.files_written.join(", ")));
        }
        if self.failed {
            parts.push(format!("failed: {}", self.returned_preview));
        } else {
            parts.push(format!("returned: {}", self.returned_preview));
        }
        format!(
            "// => [virtual {}({}) | {}]",
            self.fn_name,
            self.args_preview,
            parts.join(" | ")
        )
    }
}

/// Child frames only receive non-process capabilities; session state and delegation stay in the parent.
pub(super) fn leaf_libraries(parent_libs: &Libraries) -> Libraries {
    let mut libs = parent_libs.clone();
    libs.remove("session");
    libs.remove("process");
    libs.remove("previous");
    libs
}

/// Apply an optional explicit tool allowlist (e.g. `tools: []` from plugin
/// `subContext`) on top of `leaf_libraries`.
pub(super) fn scoped_leaf_libraries(
    parent_libs: &Libraries,
    allowed_tools: Option<&[String]>,
) -> Libraries {
    let base = leaf_libraries(parent_libs);
    let Some(allowed) = allowed_tools else {
        return base;
    };
    if allowed.is_empty() {
        return Libraries::new();
    }
    let allowed_set: BTreeSet<&str> = allowed.iter().map(String::as_str).collect();
    let mut filtered = Libraries::new();
    for (lib, methods) in base {
        let lib_allowed = allowed_set.contains(lib.as_str());
        let kept: BTreeMap<String, String> = methods
            .into_iter()
            .filter(|(method, tool)| {
                lib_allowed
                    || allowed_set.contains(tool.as_str())
                    || allowed_set.contains(format!("{lib}.{method}").as_str())
            })
            .collect();
        if !kept.is_empty() {
            filtered.insert(lib, kept);
        }
    }
    filtered
}

fn extract_pure_json_value(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed)
        && (val.is_object() || val.is_array())
    {
        return Some(val);
    }
    // Strip a single optional markdown code fence (```json ... ``` or ``` ... ```).
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest
            .split_once('\n')
            .map(|(_, body)| body)
            .unwrap_or(rest);
        if let Some(inner) = after_lang.rsplit_once("```").map(|(body, _)| body.trim())
            && let Ok(val) = serde_json::from_str::<Value>(inner)
            && (val.is_object() || val.is_array())
        {
            return Some(val);
        }
    }
    // Fallback: extract outermost balanced JSON container, prioritizing whichever
    // delimiter (`[` vs `{`) appears earlier so top-level arrays are not clipped to their first object.
    let mut pairs = [('{' , '}'), ('[', ']')];
    pairs.sort_by_key(|(open, _)| trimmed.find(*open).unwrap_or(usize::MAX));
    for (open, close) in pairs {
        if let (Some(start), Some(end)) = (trimmed.find(open), trimmed.rfind(close))
            && end > start
            && let Ok(val) = serde_json::from_str::<Value>(&trimmed[start..=end])
            && (val.is_object() || val.is_array())
        {
            return Some(val);
        }
    }
    None
}

/// Execute one isolated `@virtual` function call to completion, emitting
/// frontend-compatible collapsible frame events (`create_task` + `task/node_*`)
/// and destroying its entire VM & context frame upon returning.
pub(super) async fn execute_virtual_call(
    parent_session: &Session<'_>,
    parent_libs: &Libraries,
    spec: VirtualCallSpec,
    parent_step: usize,
) -> Result<(Value, bool, VirtualCallReceipt)> {
    let call_id = spec.action_id.clone();
    let fn_name = spec.fn_name.clone();
    let contract = spec.contract.clone();
    let args_preview = format_args_preview(&spec.params);

    let target = resolve_delegate_target(parent_session, spec.model_override.as_ref());
    let resolved_provider = target
        .owned_state
        .as_ref()
        .map(|st| st.provider_name.as_str())
        .unwrap_or(parent_session.state.provider_name.as_str())
        .to_owned();
    let resolved_effort = target
        .owned_state
        .as_ref()
        .and_then(|st| st.reasoning_effort.clone())
        .or_else(|| parent_session.state.reasoning_effort.clone());

    // Emit frontend collapsible `@virtual` call card + running frame marker so
    // child `assistant/delta` and `tool/call` events nest cleanly inside it.
    let _ = super::append_event(
        parent_session,
        "tool/call",
        json!({
            "actor": "agent",
            "turn": parent_session.turn,
            "step": parent_step,
            "callId": call_id,
            "name": "create_task",
            "arguments": json!({
                "program_task": {
                    "name": format!("{fn_name}({args_preview})"),
                    "description": contract,
                    "module": false,
                    "provider": resolved_provider,
                    "model": target.model,
                    "reasoning_effort": resolved_effort,
                }
            }).to_string(),
        }),
        false,
    )
    .await;
    let _ = super::append_event(
        parent_session,
        "task/node_running",
        json!({
            "node_id": call_id,
            "task_node_id": call_id,
            "turn": parent_session.turn,
            "parent_id": parent_session.task_node_id,
            "status": "running",
            "metadata": {
                "role": "temp",
                "caller": {"call_id": call_id},
                "provider": resolved_provider,
                "model": target.model,
                "reasoning_effort": resolved_effort,
            },
        }),
        false,
    )
    .await;

    let outcome = run_virtual_loop(parent_session, parent_libs, spec, target, parent_step).await;

    match &outcome {
        Ok((val, failed, _)) => {
            let status = if *failed { "failed" } else { "done" };
            let kind = if *failed { "task/node_failed" } else { "task/node_done" };
            let text = val.to_string();
            let result_payload = if *failed {
                json!({"node_id": call_id, "error": text})
            } else {
                json!({"node_id": call_id, "result": text})
            };
            let _ = super::append_event(
                parent_session,
                kind,
                json!({
                    "node_id": call_id,
                    "task_node_id": call_id,
                    "turn": parent_session.turn,
                    "parent_id": parent_session.task_node_id,
                    "status": status,
                    "metadata": {"role": "temp", "caller": {"call_id": call_id}},
                    "result": result_payload,
                }),
                false,
            )
            .await;
            let _ = super::append_event(
                parent_session,
                "tool/result",
                json!({
                    "actor": "agent",
                    "turn": parent_session.turn,
                    "step": parent_step,
                    "message": {
                        "role": "tool",
                        "toolCallId": call_id,
                        "isError": failed,
                        "content": [{"type": "text", "text": result_payload.to_string()}],
                    },
                }),
                false,
            )
            .await;
        }
        Err(err) => {
            let msg = format!("{err:#}");
            let result_payload = json!({"node_id": call_id, "error": msg});
            let _ = super::append_event(
                parent_session,
                "task/node_failed",
                json!({
                    "node_id": call_id,
                    "task_node_id": call_id,
                    "turn": parent_session.turn,
                    "parent_id": parent_session.task_node_id,
                    "status": "failed",
                    "metadata": {"role": "temp", "caller": {"call_id": call_id}},
                    "result": result_payload,
                }),
                false,
            )
            .await;
            let _ = super::append_event(
                parent_session,
                "tool/result",
                json!({
                    "actor": "agent",
                    "turn": parent_session.turn,
                    "step": parent_step,
                    "message": {
                        "role": "tool",
                        "toolCallId": call_id,
                        "isError": true,
                        "content": [{"type": "text", "text": result_payload.to_string()}],
                    },
                }),
                false,
            )
            .await;
        }
    }

    outcome
}

struct ResolvedDelegateTarget {
    owned_state: Option<crate::server::agent_service::AgentServiceState>,
    model: String,
    input_budget: usize,
}

fn is_image_only_model(
    state: &crate::server::agent_service::AgentServiceState,
    model: &str,
) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    if lower.starts_with("gpt-image")
        || lower.starts_with("dall-e")
        || lower.starts_with("imagen")
        || lower.contains("image-generation")
    {
        return true;
    }
    state
        .image_generation_settings
        .model
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case(model))
}

fn find_provider_for_model(
    state: &crate::server::agent_service::AgentServiceState,
    model: &str,
) -> Option<String> {
    // Prefer current active provider first when it already offers `model`.
    if let Some(cur) = state.provider_routes.get(&state.provider_name)
        && (cur.models.contains_key(model) || cur.models.values().any(|v| v == model))
    {
        return Some(state.provider_name.clone());
    }
    let mut names: Vec<&String> = state.provider_routes.keys().collect();
    names.sort();
    for name in names {
        if let Some(route) = state.provider_routes.get(name)
            && (route.models.contains_key(model) || route.models.values().any(|v| v == model))
        {
            return Some(name.clone());
        }
    }
    None
}

fn resolve_delegate_target(
    parent_session: &Session<'_>,
    call_override: Option<&DelegateModelOverride>,
) -> ResolvedDelegateTarget {
    let delegate_cfg = &parent_session.state.delegate_agent_settings;

    // 1. Try per-call model/provider/effort override chosen by the parent agent (strictly whitelisted).
    if let Some(ov) = call_override.filter(|o| !o.is_empty()) {
        let model_rejected = ov
            .model
            .as_deref()
            .is_some_and(|m| is_image_only_model(parent_session.state, m));
        if model_rejected {
            tracing::warn!(
                requested_model = ?ov.model,
                "host.delegate rejected image-only model; falling back to default delegate route"
            );
        } else {
            let inferred_provider = ov.provider.clone().or_else(|| {
                ov.model
                    .as_deref()
                    .and_then(|m| find_provider_for_model(parent_session.state, m))
            });
            let candidate = crate::model::model_settings::ModelSettings {
                provider: inferred_provider.or_else(|| delegate_cfg.provider.clone()),
                model: ov.model.clone().or_else(|| {
                    if ov.provider.is_some() {
                        None
                    } else {
                        delegate_cfg.model.clone()
                    }
                }),
                reasoning_effort: ov
                    .reasoning_effort
                    .clone()
                    .or_else(|| delegate_cfg.reasoning_effort.clone()),
                context_window: if ov.model.is_some() || ov.provider.is_some() {
                    None
                } else {
                    delegate_cfg.context_window
                },
            };
            match candidate.resolve(parent_session.state, parent_session.model) {
                Ok(resolved) => {
                    let model = resolved.default_model.clone();
                    let input_budget = candidate.resolved_input_budget(&resolved, &model);
                    return ResolvedDelegateTarget {
                        owned_state: Some(resolved),
                        model,
                        input_budget,
                    };
                }
                Err(err) => {
                    tracing::warn!(
                        %err,
                        requested_provider = ?ov.provider,
                        requested_model = ?ov.model,
                        requested_effort = ?ov.reasoning_effort,
                        "host.delegate model override invalid or unavailable; falling back to default delegate route"
                    );
                }
            }
        }
    }

    // 2. Fall back to configured `delegate_agent_settings` (or parent session model).
    let needs_state_resolve = delegate_cfg.provider.is_some()
        || delegate_cfg.model.is_some()
        || delegate_cfg.reasoning_effort.is_some();

    if needs_state_resolve {
        match delegate_cfg.resolve(parent_session.state, parent_session.model) {
            Ok(resolved) => {
                let model = resolved.default_model.clone();
                let input_budget = delegate_cfg.resolved_input_budget(&resolved, &model);
                return ResolvedDelegateTarget {
                    owned_state: Some(resolved),
                    model,
                    input_budget,
                };
            }
            Err(err) => {
                tracing::warn!(
                    %err,
                    delegate_provider = ?delegate_cfg.provider,
                    delegate_model = ?delegate_cfg.model,
                    "failed to resolve delegate_agent_settings; falling back to parent session model"
                );
                return ResolvedDelegateTarget {
                    owned_state: None,
                    model: parent_session.model.to_owned(),
                    input_budget: parent_session.input_budget,
                };
            }
        }
    }

    let model = parent_session.model.to_owned();
    let input_budget = if delegate_cfg.context_window.is_some() {
        delegate_cfg.resolved_input_budget(parent_session.state, &model)
    } else {
        parent_session.input_budget
    };
    ResolvedDelegateTarget {
        owned_state: None,
        model,
        input_budget,
    }
}

async fn run_virtual_loop(
    parent_session: &Session<'_>,
    parent_libs: &Libraries,
    spec: VirtualCallSpec,
    target: ResolvedDelegateTarget,
    parent_step: usize,
) -> Result<(Value, bool, VirtualCallReceipt)> {
    let pure_json_mode = spec.allowed_tools.as_deref() == Some(&[]);
    let leaf_libs = scoped_leaf_libraries(parent_libs, spec.allowed_tools.as_deref());
    let args_preview = format_args_preview(&spec.params);

    let state_ref = target.owned_state.as_ref().unwrap_or(parent_session.state);

    let child_session = Session {
        agent_id: None,
        task_node_id: Some(spec.action_id.clone()),
        plugin: parent_session.plugin.clone(),
        state: state_ref,
        task: parent_session.task,
        model: &target.model,
        turn: parent_session.turn,
        cancel: parent_session.cancel,
        ban_execution: parent_session.ban_execution,
        scope: format!("virtual:{}:{}", spec.fn_name, spec.action_id),
        parent: Some(parent_session.scope.clone()),
        input_budget: target.input_budget,
    };

    // Pre-populate child VM scope with bound parameters, `@uses` captures,
    // and any local variables precomputed by a partial `@virtual` JS prefix.
    let mut initial_bindings: BTreeMap<String, Value> = spec.captures.clone();
    for (name, val) in &spec.params {
        initial_bindings.insert(name.clone(), val.clone());
    }
    for (name, val) in &spec.partial_locals {
        initial_bindings.insert(name.clone(), val.clone());
    }
    let mut runtime = Runtime::new_repl_with_scope(leaf_libs.clone(), initial_bindings)?;

    // Build a completely isolated single-turn ContextDocument for this frame ONLY.
    let mut doc = ContextDocument::default();
    doc.begin_virtual_frame(
        &spec.signature,
        &spec.contract,
        &spec.params,
        &spec.captures,
        &spec.partial_locals,
    );

    let mut files_read = BTreeSet::new();
    let mut files_written = BTreeSet::new();
    let mut next_ref_id = 1usize;
    let mut codex_turn_state: Option<String> = None;
    let started = std::time::Instant::now();

    for sub_step in 1usize.. {
        if child_session.cancel.is_cancelled() {
            bail!("cancelled");
        }
        maybe_fold_virtual_doc(&child_session, &mut doc, &leaf_libs, pure_json_mode);

        if pure_json_mode {
            let reply = model_call::call_virtual_json_model(
                &child_session,
                &doc,
                parent_step,
                sub_step,
                &spec.action_id,
                Some(&mut codex_turn_state),
            )
            .await?;
            if let Some(val) = extract_pure_json_value(&reply.content) {
                if let Some(task_err) = val.get("$task_error") {
                    let receipt = VirtualCallReceipt {
                        fn_name: spec.fn_name,
                        args_preview,
                        steps: sub_step,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        files_read: Vec::new(),
                        files_written: Vec::new(),
                        returned_preview: compact_value_preview(task_err, 220),
                        failed: true,
                    };
                    return Ok((task_err.clone(), true, receipt));
                }
                let receipt = VirtualCallReceipt {
                    fn_name: spec.fn_name,
                    args_preview,
                    steps: sub_step,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    files_read: Vec::new(),
                    files_written: Vec::new(),
                    returned_preview: compact_value_preview(&val, 260),
                    failed: false,
                };
                return Ok((val, false, receipt));
            }
            if sub_step >= 4 {
                let err_val = json!({
                    "code": "VIRTUAL_JSON_INVALID",
                    "message": format!("`@virtual {}` failed to return valid JSON after {sub_step} attempts", spec.fn_name),
                });
                let receipt = VirtualCallReceipt {
                    fn_name: spec.fn_name,
                    args_preview,
                    steps: sub_step,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    files_read: Vec::new(),
                    files_written: Vec::new(),
                    returned_preview: compact_value_preview(&err_val, 220),
                    failed: true,
                };
                return Ok((err_val, true, receipt));
            }
            let call_id = reply.primary_call_id();
            doc.record_pure_json_rejection(
                Some(reply.assistant_message),
                call_id,
                "VIRTUAL_JSON_REQUIRED",
                "Return ONLY one valid JSON object or array matching the contract (no Markdown fences, no extra prose, no tool calls).",
            );
            continue;
        }

        let reply = model_call::call_virtual_model(
            &child_session,
            &doc,
            &leaf_libs,
            parent_step,
            sub_step,
            &spec.action_id,
            Some(&mut codex_turn_state),
        )
        .await?;

        let submission = model_call::parse_virtual_submission(&reply);
        let buffers = model_call::extract_tool_buffers(&reply).unwrap_or_default();
        let assistant_msg = Some(reply.assistant_message.clone());
        let call_id = reply.primary_call_id();

        let source = match submission {
            crate::model::model_stream::RunSubmission::Reply { .. } => {
                doc.record_rejection(
                    assistant_msg,
                    call_id,
                    "VIRTUAL_TOOL_REQUIRED",
                    "Inside a `@virtual` function, call `run_js({ code })` and finish with native JS `return { ..., summary: \"...\" };`.",
                );
                continue;
            }
            crate::model::model_stream::RunSubmission::Rejected { code, mut message } => {
                model_call::retain_rejected_buffers(Some(&mut runtime), buffers, &mut message);
                doc.record_rejection(assistant_msg, call_id, code, &message);
                continue;
            }
            crate::model::model_stream::RunSubmission::Run { source } => source,
        };

        runtime.install_static_libraries(&leaf_libs)?;
        let buf_receipt = if buffers.is_empty() {
            None
        } else {
            match runtime.mount_buffers(buffers) {
                Ok(mounted) => model_call::format_mounted_buffers_receipt(&mounted),
                Err(buf_err) => {
                    let msg = format!("{buf_err:#}");
                    doc.record_rejection(assistant_msg, call_id, "VM_BUFFER_LIMIT_EXCEEDED", &msg);
                    continue;
                }
            }
        };
        let pre_fps = runtime.user_binding_fingerprints();
        let log_start = runtime.logs_len();

        // `is_virtual_leaf = true` strictly enforces VIRTUAL_LAYER_LIMIT (no nested @virtual!).
        if let Err(compile_err) = runtime.prepare_segment(&source, leaf_libs.clone(), true) {
            let mut msg = format!("{compile_err:#}");
            let code = if msg.contains("VIRTUAL_LAYER_LIMIT") {
                "VIRTUAL_LAYER_LIMIT"
            } else {
                "COMPILE_ERROR"
            };
            if let Some(receipt) = &buf_receipt {
                msg.push('\n');
                msg.push_str(receipt);
            }
            doc.record_rejection(assistant_msg, call_id, code, &msg);
            continue;
        }

        let leaf_hints = SegmentContextHints {
            buf_receipt,
            ..SegmentContextHints::default()
        };

        let node = format!("v_{}_{}_{}", spec.fn_name, parent_step, sub_step);
        let (state, _ext_calls) = drive_leaf_vm(
            &child_session,
            &mut runtime,
            &leaf_libs,
            &node,
            sub_step,
            &mut next_ref_id,
            &mut files_read,
            &mut files_written,
        )
        .await?;
        let logs = runtime.logs_since(log_start);

        match state {
            State::Returned(val) => {
                if runtime.segment_returned_explicitly() {
                    if let Some(task_err) = val.get("$task_error") {
                        let receipt = VirtualCallReceipt {
                            fn_name: spec.fn_name,
                            args_preview,
                            steps: sub_step,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            files_read: files_read.into_iter().collect(),
                            files_written: files_written.into_iter().collect(),
                            returned_preview: compact_value_preview(task_err, 220),
                            failed: true,
                        };
                        return Ok((task_err.clone(), true, receipt));
                    }
                    let receipt = VirtualCallReceipt {
                        fn_name: spec.fn_name,
                        args_preview,
                        steps: sub_step,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        files_read: files_read.into_iter().collect(),
                        files_written: files_written.into_iter().collect(),
                        returned_preview: compact_value_preview(&val, 260),
                        failed: false,
                    };
                    // `runtime` and `doc` drop right here -> instant Stack-Frame GC!
                    return Ok((val, false, receipt));
                }
                doc.record_completed_segment(
                    source,
                    &runtime,
                    &pre_fps,
                    &logs,
                    None,
                    &leaf_hints,
                    assistant_msg,
                    call_id,
                );
            }
            State::Failed(err) => {
                // Explicit `throw new Error(...)` or unhandled error in child frame
                // can either be recovered in the next sub-step or propagated if fatal.
                doc.record_failed_segment(
                    source,
                    &runtime,
                    &pre_fps,
                    &logs,
                    &leaf_hints,
                    &err,
                    assistant_msg,
                    call_id,
                );
            }
            State::Action(_) | State::Waiting => {
                doc.record_rejection(
                    assistant_msg,
                    call_id,
                    "VIRTUAL_UNSUPPORTED_SUSPENSION",
                    "Nested async virtual calls are forbidden inside `@virtual` frames.",
                );
            }
        }
    }
    unreachable!("unbounded worker loop exits only via return or cancellation")
}

async fn drive_leaf_vm(
    s: &Session<'_>,
    runtime: &mut Runtime,
    leaf_libs: &Libraries,
    node: &str,
    step: usize,
    next_ref_id: &mut usize,
    files_read: &mut BTreeSet<String>,
    files_written: &mut BTreeSet<String>,
) -> Result<(State, usize)> {
    let mut external_calls = 0usize;
    loop {
        if s.cancel.is_cancelled() {
            bail!("cancelled");
        }
        match runtime.next() {
            State::Action(action) => match action.kind {
                ActionKind::Tool { name, args } => {
                    external_calls += 1;
                    record_file_touch(&name, &args, files_read, files_written);
                    let (mut result, is_error) = if name == "ask_user" {
                        (
                            json!({
                                "code": "VIRTUAL_ASK_USER_FORBIDDEN",
                                "error": "`host.ask_user` is forbidden inside `@virtual` frames; return `{ \"$task_error\": \"...\" }` to the caller instead."
                            }),
                            true,
                        )
                    } else {
                        ToolExecutor::new(s).proxy_vm_tool(
                            leaf_libs,
                            node,
                            step,
                            &action.id,
                            &name,
                            args,
                            false,
                        )
                        .await?
                    };
                    if !is_error {
                        context_doc::tag_resource_handle(&mut result, next_ref_id);
                    }
                    runtime.resume(result, is_error)?;
                }
                ActionKind::ParallelReads { operations } => {
                    external_calls += operations.len();
                    for (name, args) in &operations {
                        record_file_touch(name, args, files_read, files_written);
                    }
                    let base_id = action.id.clone();
                    let futs = operations.into_iter().enumerate().map(|(idx, (name, args))| {
                        let call_id = format!("{base_id}-p{idx}");
                        async move {
                            ToolExecutor::new(s).proxy_vm_tool(
                                leaf_libs,
                                node,
                                step,
                                &call_id,
                                &name,
                                args,
                                false,
                            )
                            .await
                        }
                    });
                    let results = futures::future::try_join_all(futs).await?;
                    let mut items = Vec::with_capacity(results.len());
                    for (mut res, is_err) in results {
                        if !is_err {
                            context_doc::tag_resource_handle(&mut res, next_ref_id);
                        }
                        items.push(json!({"failed": is_err, "value": res}));
                    }
                    runtime.resume(Value::Array(items), false)?;
                }
                ActionKind::Require { library } => {
                    let base = library.strip_suffix("/promises").unwrap_or(&library);
                    if let Some(methods) = leaf_libs.get(base) {
                        runtime.resume(json!({ "methods": methods }), false)?;
                    } else {
                        runtime.resume(
                            json!({
                                "code": "VIRTUAL_LIBRARY_FORBIDDEN",
                                "error": format!("Library `{library}` is unavailable inside `@virtual` frames."),
                            }),
                            true,
                        )?;
                    }
                }
                ActionKind::LibraryCall { library, method, .. }
                    if library == "host" && method == "delegate" =>
                {
                    runtime.resume(
                        json!({
                            "code": "NESTED_DELEGATE_FORBIDDEN",
                            "error": "host.delegate is only available in the parent frame; nested delegation is forbidden inside a virtual worker."
                        }),
                        true,
                    )?;
                }
                ActionKind::Call { name, .. } | ActionKind::Task { name, .. } => {
                    runtime.resume(
                        json!({
                            "code": "VIRTUAL_LAYER_LIMIT",
                            "error": format!("Cannot invoke nested @virtual function `{name}` from inside a @virtual frame.")
                        }),
                        true,
                    )?;
                }
                other => {
                    runtime.resume(
                        json!({
                            "code": "VIRTUAL_UNSUPPORTED_ACTION",
                            "error": format!("Unsupported action inside @virtual frame: {:?}", other),
                        }),
                        true,
                    )?;
                }
            },
            terminal => return Ok((terminal, external_calls)),
        }
    }
}

fn record_file_touch(
    tool_name: &str,
    args: &Value,
    files_read: &mut BTreeSet<String>,
    files_written: &mut BTreeSet<String>,
) {
    let Some(path) = args["path"].as_str().filter(|p| !p.is_empty()) else {
        return;
    };
    match tool_name {
        "read_file" | "read_file_lines" | "read_file_chunk" => {
            files_read.insert(path.to_owned());
        }
        name if crate::tools::tool_registry::ToolRegistry::records_written_path(name) => {
            files_written.insert(path.to_owned());
        }
        _ => {}
    }
}

fn format_args_preview(params: &[(String, Value)]) -> String {
    params
        .iter()
        .map(|(_, v)| format_single_arg_preview(v))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_single_arg_preview(value: &Value) -> String {
    if let Some(obj) = value.as_object() {
        // First-class Lazy Resource Handle (`{ __ref, path, ... }` or `{ __ref, exit_code, ... }`)
        if let Some(ref_id) = obj.get("__ref").and_then(Value::as_str) {
            if let Some(path) = obj.get("path").and_then(Value::as_str) {
                return format!("{ref_id}({path:?})");
            }
            if let Some(code) = obj.get("exit_code") {
                return format!("{ref_id}(exit={code})");
            }
            return ref_id.to_owned();
        }
        // Ad-hoc `{ file/path, content }` object with large content -> never leak raw file text into receipt!
        if let Some(content) = obj.get("content").and_then(Value::as_str)
            && content.chars().count() > 80
            && let Some(path) = obj
                .get("path")
                .or_else(|| obj.get("file"))
                .and_then(Value::as_str)
        {
            return format!("{{ file: {path:?}, content: <{}c> }}", content.chars().count());
        }
    }
    compact_value_preview(value, 48)
}

/// Keep multi-step `@virtual` / `host.delegate` subframes within the model's
/// `hard_limit` by shrinking inline step budget and folding old prefix segments
/// whenever the subframe approaches the context ceiling.
fn maybe_fold_virtual_doc(
    child_session: &Session<'_>,
    doc: &mut ContextDocument,
    leaf_libs: &Libraries,
    pure_json_mode: bool,
) {
    let hard = crate::context::context_window::hard_limit(
        child_session.model,
        child_session.input_budget,
        crate::model::model_settings::long_context_threshold(
            child_session.state,
            child_session.model,
        ),
    );
    let estimate_doc = |d: &ContextDocument| -> usize {
        if pure_json_mode {
            crate::context::context_window::estimate(&json!(d.render_conversation_messages()))
        } else {
            let body = model_call::build_request_body_for_doc(
                child_session,
                d,
                super::prompts::VIRTUAL_LEAF_SYSTEM_PROMPT,
                leaf_libs,
            );
            crate::context::context_window::estimate(&body)
        }
    };
    let mut estimated = estimate_doc(doc);
    let remaining_chars = child_session
        .input_budget
        .saturating_sub(estimated)
        .saturating_mul(4);
    doc.set_inline_budget_chars(remaining_chars);
    if estimated < hard {
        return;
    }
    let Some(turn) = doc.active_turn() else {
        return;
    };
    let existing_cutoff = turn.folded_prefix.as_ref().map_or(0, |f| f.cutoff);
    let meaningful: Vec<usize> = turn
        .segments
        .iter()
        .enumerate()
        .filter_map(|(idx, seg)| {
            (!seg.is_rejection && !seg.source.trim().is_empty()).then_some(idx)
        })
        .collect();
    // Fold older subframe steps while keeping at least the latest meaningful segment.
    let target_cutoff = meaningful
        .iter()
        .copied()
        .skip(1)
        .rfind(|&idx| idx > existing_cutoff)
        .unwrap_or(0);
    if target_cutoff == 0 {
        return;
    }
    let manifest = json!({
        "kind": "frozen_virtual_prefix",
        "scope": child_session.scope,
        "folded_steps": target_cutoff,
        "live_vm": true,
    })
    .to_string();
    if doc.fold_active_prefix(1, target_cutoff, manifest, None) {
        estimated = estimate_doc(doc);
        let remaining_chars = child_session
            .input_budget
            .saturating_sub(estimated)
            .saturating_mul(4);
        doc.set_inline_budget_chars(remaining_chars);
    }
}

fn compact_value_preview(value: &Value, max_chars: usize) -> String {
    // Prefer a concise `summary` field if present on returned object!
    if let Some(obj) = value.as_object()
        && let Some(summary) = obj.get("summary").and_then(Value::as_str)
        && value.to_string().chars().count() > max_chars
    {
        let flat = summary.replace(['\r', '\n'], " ");
        let trimmed: String = flat.chars().take(max_chars).collect();
        return format!("{{ summary: {trimmed:?}, ... }}");
    }
    let raw = match value {
        Value::String(s) => format!("{s:?}"),
        other => other.to_string(),
    };
    let flat = raw.replace(['\r', '\n'], " ");
    let cap = max_chars.min(INLINE_LIMIT_CHARS);
    if flat.chars().count() <= cap {
        flat
    } else {
        let mut s: String = flat.chars().take(cap).collect();
        s.push_str("...");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::model_settings::ModelSettings;
    use crate::server::agent_service::{self, AgentProviderRoute};
    use tokio_util::sync::CancellationToken;

    fn make_session<'a>(
        state: &'a agent_service::AgentServiceState,
        model: &'a str,
        cancel: &'a CancellationToken,
        input_budget: usize,
    ) -> Session<'a> {
        Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state,
            task: "t-delegate-test",
            model,
            turn: 1,
            cancel,
            ban_execution: false,
            scope: "main".to_owned(),
            parent: None,
            input_budget,
        }
    }

    #[test]
    fn delegate_reasoning_effort_only_resolves_without_provider_or_model() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        std::fs::create_dir_all(&root).unwrap();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.reasoning_effort = Some("high".into());
        state.delegate_agent_settings = ModelSettings {
            reasoning_effort: Some("low".into()),
            ..Default::default()
        };
        let cancel = CancellationToken::new();
        let parent = make_session(&state, "gpt-6.2-sol", &cancel, 200_000);

        let target = resolve_delegate_target(&parent, None);
        let child_state = target
            .owned_state
            .as_ref()
            .expect("reasoning_effort-only override must resolve child state");
        assert_eq!(child_state.reasoning_effort.as_deref(), Some("low"));
        assert_eq!(child_state.provider_name, state.provider_name);
        assert_eq!(target.model, "gpt-6.2-sol");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delegate_context_window_only_overrides_child_input_budget() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        std::fs::create_dir_all(&root).unwrap();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.delegate_agent_settings = ModelSettings {
            context_window: Some(65_536),
            ..Default::default()
        };
        let cancel = CancellationToken::new();
        let parent = make_session(&state, "gpt-6.2-sol", &cancel, 231_424);

        let target = resolve_delegate_target(&parent, None);
        assert!(target.owned_state.is_none());
        assert_eq!(target.model, "gpt-6.2-sol");
        // 65_536 - min(24_576, 65_536 / 4) = 65_536 - 16_384 = 49_152
        assert_eq!(target.input_budget, 49_152);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delegate_provider_model_effort_and_context_window_all_apply_and_invalid_falls_back() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        std::fs::create_dir_all(&root).unwrap();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.provider_name = "main".into();
        state.reasoning_effort = Some("high".into());
        state.provider_routes.insert(
            "main".into(),
            AgentProviderRoute {
                responses: false,
                messages: false,
                gemini: false,
                messages_capabilities: Default::default(),
                url: "http://main.example/v1".into(),
                api_key: "main-key".into(),
                models: [("gpt-main".into(), "gpt-main".into())].into_iter().collect(),
                max_output_tokens: Default::default(),
                context_windows: [("gpt-main".into(), 256_000)].into_iter().collect(),
                long_context_thresholds: Default::default(),
                model_costs: Default::default(),
            },
        );
        state.provider_routes.insert(
            "fast".into(),
            AgentProviderRoute {
                responses: false,
                messages: false,
                gemini: false,
                messages_capabilities: Default::default(),
                url: "http://fast.example/v1".into(),
                api_key: "fast-key".into(),
                models: [("ds-fast".into(), "ds-fast".into())].into_iter().collect(),
                max_output_tokens: Default::default(),
                context_windows: [("ds-fast".into(), 131_072)].into_iter().collect(),
                long_context_thresholds: Default::default(),
                model_costs: Default::default(),
            },
        );
        state.delegate_agent_settings = ModelSettings {
            provider: Some("fast".into()),
            model: Some("ds-fast".into()),
            reasoning_effort: Some("none".into()),
            context_window: Some(65_536),
        };
        let cancel = CancellationToken::new();
        let parent = make_session(&state, "gpt-main", &cancel, 231_424);

        let target = resolve_delegate_target(&parent, None);
        let child_state = target.owned_state.as_ref().expect("resolved delegate state");
        assert_eq!(child_state.provider_name, "fast");
        assert_eq!(target.model, "ds-fast");
        assert_eq!(child_state.reasoning_effort.as_deref(), Some("none"));
        assert_eq!(target.input_budget, 49_152);

        // Invalid delegate model falls back cleanly to parent session
        state.delegate_agent_settings = ModelSettings {
            provider: Some("fast".into()),
            model: Some("nonexistent".into()),
            ..Default::default()
        };
        let parent_fallback = make_session(&state, "gpt-main", &cancel, 231_424);
        let fallback = resolve_delegate_target(&parent_fallback, None);
        assert!(fallback.owned_state.is_none());
        assert_eq!(fallback.model, "gpt-main");
        assert_eq!(fallback.input_budget, 231_424);

        // Parent agent dynamically picks a faster model on another provider + lower effort
        state.delegate_agent_settings = Default::default();
        let parent_dynamic = make_session(&state, "gpt-main", &cancel, 231_424);
        let picked = resolve_delegate_target(
            &parent_dynamic,
            Some(&DelegateModelOverride {
                provider: None,
                model: Some("ds-fast".into()),
                reasoning_effort: Some("low".into()),
            }),
        );
        let picked_state = picked.owned_state.as_ref().expect("dynamic override resolved");
        assert_eq!(picked_state.provider_name, "fast");
        assert_eq!(picked.model, "ds-fast");
        assert_eq!(picked_state.reasoning_effort.as_deref(), Some("low"));

        // Invalid dynamic override falls back gracefully to parent without error
        let bad_pick = resolve_delegate_target(
            &parent_dynamic,
            Some(&DelegateModelOverride {
                provider: None,
                model: Some("no-such-model".into()),
                reasoning_effort: Some("low".into()),
            }),
        );
        assert!(bad_pick.owned_state.is_none());
        assert_eq!(bad_pick.model, "gpt-main");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pure_json_extractor_preserves_outer_array_and_retry_omits_run_js_hint() {
        let extracted = extract_pure_json_value(
            "Here is the result:\n[{\"page\": 1, \"ok\": true}, {\"page\": 2, \"ok\": true}]\nDone.",
        )
        .expect("array extracted");
        assert!(extracted.is_array(), "expected array, got: {extracted}");
        assert_eq!(extracted.as_array().unwrap().len(), 2);

        let mut doc = ContextDocument::default();
        doc.begin_virtual_frame("generateSVGContent(request, context)", "Return JSON.", &[], &BTreeMap::new(), &[]);
        doc.record_pure_json_rejection(
            Some(json!({"role": "assistant", "content": "not json"})),
            None,
            "VIRTUAL_JSON_REQUIRED",
            "Return ONLY valid JSON.",
        );
        let rendered = serde_json::to_string(&doc.render_conversation_messages()).unwrap();
        assert!(
            !rendered.contains("run_js"),
            "pure-JSON retry must never instruct model to call run_js: {rendered}"
        );
        assert!(rendered.contains("valid JSON"));
    }
}

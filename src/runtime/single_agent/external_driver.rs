//! Step-by-step driver for externally hosted brains (e.g. Antigravity over MCP)
//! that execute incremental `run_js` steps inside QuickAgent's persistent per-turn
//! Rust JS VM without invoking QuickAgent's own LLM provider.

use super::{
    Session,
    context_engine::{ContextEngine, Window},
    library_compile_scope,
    step_runner::{JsStepRunner, StepFlow},
    tool_executor::ToolExecutor,
    tool_proxy,
};
use crate::server::agent_service::{self, AgentServiceState};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ExternalTurnStart {
    pub turn: usize,
    pub libraries: Vec<String>,
    pub turn_context: String,
    pub declarations_overview: Value,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ExternalJsOutcome {
    pub turn: usize,
    pub step: usize,
    pub output: String,
    pub is_error: bool,
    pub turn_finished: bool,
    pub visual_previews: Vec<Value>,
    pub interjections: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ExternalFinishOutcome {
    pub turn: usize,
    pub status: String,
    pub pending_interjections: Vec<String>,
}

fn make_session<'a>(
    state: &'a AgentServiceState,
    task: &'a str,
    model: &'a str,
    turn: usize,
    cancel: &'a CancellationToken,
) -> Session<'a> {
    Session {
        agent_id: None,
        task_node_id: None,
        plugin: None,
        state,
        task,
        model,
        turn,
        cancel,
        ban_execution: false,
        scope: "main".into(),
        parent: None,
        input_budget: crate::model::model_settings::input_budget(state, model),
    }
}

/// Begin a new turn for an external-brain session: emits `turn/start` and
/// `user/message`, creates a fresh per-turn JS VM preloaded with `BP.*`
/// blueprints, and persists the durable `Window` for subsequent `run_js` steps.
pub(crate) async fn begin_turn(
    state: &AgentServiceState,
    task_id: &str,
    model: &str,
    prompt: String,
    turn: usize,
    cancel: &CancellationToken,
) -> Result<ExternalTurnStart> {
    let session = make_session(state, task_id, model, turn, cancel);
    let context = ContextEngine::new(&session);
    let (w, libs) = context.begin_turn(prompt).await?;
    let mut libraries: Vec<String> = libs.keys().cloned().collect();
    libraries.sort();
    let turn_context = w
        .context_doc
        .active_turn()
        .map(|t| t.user_text.clone())
        .unwrap_or_default();
    let (overview, _) =
        tool_proxy::read_tool_contracts_for_session(&session, &libs, &json!({"overview": true}));
    Ok(ExternalTurnStart {
        turn,
        libraries,
        turn_context,
        declarations_overview: overview,
    })
}

/// Inspect QuickAgent host-library `.d.ts` declarations and method contracts
/// for an external session using the exact same contract surface as native turns.
pub(crate) async fn read_contracts(
    state: &AgentServiceState,
    task_id: &str,
    model: &str,
    turn: usize,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<(Value, bool)> {
    let session = make_session(state, task_id, model, turn, cancel);
    let context = ContextEngine::new(&session);
    let w = context.load_saved_window_only().await?.unwrap_or_default();
    let libs = library_compile_scope(&session, &w);
    Ok(tool_proxy::read_tool_contracts_for_session(
        &session, &libs, args,
    ))
}

fn collect_recent_interjections(w: &Window, before_count: usize) -> Vec<String> {
    let Some(turn) = w.context_doc.active_turn() else {
        return Vec::new();
    };
    turn.segments
        .iter()
        .skip(before_count)
        .filter_map(|seg| seg.interjection.clone())
        .collect()
}

/// Execute one incremental JavaScript segment inside the active turn's persistent
/// QuickAgent Rust JS VM, recording native `program/start`, `tool/call`, and
/// `tool/result` events in `agent_task_events`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_js(
    state: &AgentServiceState,
    task_id: &str,
    model: &str,
    turn: usize,
    code: String,
    buffers: BTreeMap<String, String>,
    progress_note: Option<String>,
    cancel: &CancellationToken,
) -> Result<ExternalJsOutcome> {
    ensure!(!code.trim().is_empty(), "code must not be empty");
    let session = make_session(state, task_id, model, turn, cancel);
    let context = ContextEngine::new(&session);
    let tools = ToolExecutor::new(&session);
    let runner = JsStepRunner::new(&session);

    let mut w = context
        .load_saved_window_only()
        .await?
        .context("external turn VM is not initialized; start or accept a turn first")?;
    ensure!(
        w.program.is_some(),
        "current turn has already finished; wait for or start the next turn before calling run_js"
    );

    let pre_seg_count = w
        .context_doc
        .active_turn()
        .map_or(0, |active| active.segments.len());
    let _ = context
        .deliver_interjections(&mut w, progress_note.as_deref())
        .await?;
    let interjections = collect_recent_interjections(&w, pre_seg_count);

    let libs = library_compile_scope(&session, &w);
    let step = w
        .context_doc
        .active_turn()
        .map_or(1, |active| active.segments.len() + 1);
    let call_id = format!("ext_js_{}_{}", turn, agent_service::uuid_like());
    let mut call_args = json!({ "code": code });
    if !buffers.is_empty() {
        call_args["buffers"] = json!(buffers);
    }
    let assistant_msg = Some(json!({
        "role": "assistant",
        "content": progress_note.unwrap_or_default(),
        "tool_calls": [{
            "id": call_id,
            "type": "function",
            "function": {
                "name": "run_js",
                "arguments": call_args.to_string(),
            }
        }]
    }));

    let started = std::time::Instant::now();
    let flow = runner
        .execute_js_step(
            &context,
            &tools,
            &mut w,
            &libs,
            step,
            true,
            0,
            started,
            code,
            buffers,
            assistant_msg,
            Some(call_id),
        )
        .await?;

    let (output, is_rejection) = w
        .context_doc
        .last_segment_output()
        .unwrap_or_else(|| ("(ok)".to_owned(), false));
    let is_error = is_rejection
        || w.context_doc
            .turns
            .last()
            .and_then(|t| t.segments.last())
            .is_some_and(|s| s.error_note.is_some());
    let visual_previews = w
        .pending_visual_previews
        .iter()
        .map(|p| {
            json!({
                "artifact_id": p.artifact_id,
                "caption": p.caption,
                "explicit_view": p.explicit_view,
                "image_url": format!("/agent/tasks/{task_id}/visual-artifacts/{}/image", p.artifact_id),
            })
        })
        .collect();

    Ok(ExternalJsOutcome {
        turn,
        step,
        output,
        is_error,
        turn_finished: flow == StepFlow::Stop,
        visual_previews,
        interjections,
    })
}

/// Seal the active turn with the final Markdown assistant reply, destroying the
/// per-turn VM and emitting `assistant/message` + `turn/end`.
pub(crate) async fn finish_turn(
    state: &AgentServiceState,
    task_id: &str,
    model: &str,
    turn: usize,
    reply: String,
    force: bool,
    cancel: &CancellationToken,
) -> Result<ExternalFinishOutcome> {
    ensure!(!reply.trim().is_empty(), "reply must not be empty");
    let session = make_session(state, task_id, model, turn, cancel);
    let context = ContextEngine::new(&session);

    let mut w = context
        .load_saved_window_only()
        .await?
        .context("external turn window not found")?;

    if !force {
        let pre_seg_count = w
            .context_doc
            .active_turn()
            .map_or(0, |active| active.segments.len());
        let delivered = context
            .deliver_interjections(&mut w, Some(reply.as_str()))
            .await?;
        if delivered > 0 {
            let pending_interjections = collect_recent_interjections(&w, pre_seg_count);
            return Ok(ExternalFinishOutcome {
                turn,
                status: "interjected".to_owned(),
                pending_interjections,
            });
        }
    }

    let step = w
        .context_doc
        .active_turn()
        .map_or(1, |active| active.segments.len() + 1);
    context.finish_turn_with_reply(&mut w, step, reply).await?;

    Ok(ExternalFinishOutcome {
        turn,
        status: "completed".to_owned(),
        pending_interjections: Vec::new(),
    })
}

//! Single-shell `run_js` HTTP model caller for Context-as-Code v2.
//!
//! Sends:
//! - Stable `system` prompt (incremental JS execution via the single `run_js({ code })`
//!   tool + `.d.ts` host library declarations from `declarations::static_library_header`).
//! - Paired `(user #1, assistant #1, ..., user #N)` messages from `ContextDocument`.
//! - ZERO business-tool JSON Schemas — ONLY the single fixed 1-parameter `run_js`
//!   shell tool so reasoning models get a deterministic native `tool_calls` stop
//!   signal and separate commentary text cleanly from executable JS.

mod recovery;

use super::{Session, Window};
use crate::runtime::agent_program::{declarations, libraries::Libraries};
use crate::server::agent_service;
use crate::model::model_stream::{RunSubmission, ToolCall};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) const RUN_JS_TOOL_NAME: &str = "run_js";

#[cfg(test)]
static TEST_TIMEOUT_OVERRIDE_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn call_model_timeout_policy() -> crate::model::model_transport::TimeoutPolicy {
    #[cfg(test)]
    {
        let ms = TEST_TIMEOUT_OVERRIDE_MS.load(std::sync::atomic::Ordering::Relaxed);
        if ms > 0 {
            let d = Duration::from_millis(ms);
            return crate::model::model_transport::TimeoutPolicy {
                headers: d,
                first_output: d,
                idle: d,
            };
        }
    }
    crate::model::model_transport::TimeoutPolicy::default()
}

fn non_retryable_client_http_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<crate::media::visual_probe::HttpModelFailure>()
            .is_some_and(|failure| {
                (400..500).contains(&failure.status) && !matches!(failure.status, 408 | 429)
            })
    })
}

fn retryable_stream_transport_error(error: &anyhow::Error) -> bool {
    crate::model::model_transport::is_retryable_stream_transport_error(error)
}

fn run_js_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": RUN_JS_TOOL_NAME,
            "description": "Execute the next JavaScript statement(s) inside the persistent per-turn `executeTask()` JS VM. All host libraries (`io`, `git`, `process`, `host`, `session`, `buf`, etc.) declared in the `.d.ts` system prompt are pre-bound in scope.",
            "parameters": {
                "type": "object",
                "properties": {
                    "code": {
                        "type": "string",
                        "description": "Readable multi-line JavaScript statements to append and execute in the live VM (no markdown code fences, no fabricated `// =>` comments). Put one statement per line with real newlines; NEVER minify long calls (>120 chars) or chained `.replace()` calls onto one line. For large multi-line text/code payloads, prefer passing raw strings in `buffers` and reading them via `buf.read(\"id\")` (or bind `\"\"\"...\"\"\"` / `r\"\"\"...\"\"\"` to flat variables before passing short names into object literals)."
                    },
                    "buffers": {
                        "type": "object",
                        "description": "Optional named raw text buffers (`{ [id]: rawText }`) mounted into the turn-scoped in-memory `buf.*` store BEFORE `code` executes. Use this for large multi-line code blocks, file contents, or edit replacements so you never have to escape quotes/backticks/backslashes inside JS `code`; buffers stay live across retries in the same turn and are read synchronously via `buf.read(\"id\")`.",
                        "additionalProperties": { "type": "string" }
                    }
                },
                "required": ["code"],
                "additionalProperties": false
            }
        }
    })
}

use super::prompts::{
    SLIM_SYSTEM_PROMPT, V2_SYSTEM_PROMPT, VIRTUAL_LEAF_SYSTEM_PROMPT,
    VIRTUAL_PURE_JSON_SYSTEM_PROMPT,
};

pub(super) struct ModelReply {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    /// Native assistant wire message (`role: "assistant"`, `content`, `tool_calls`,
    /// `reasoning_content`, `_reasoning_items`, `_thinking_blocks`) preserved verbatim
    /// for multi-turn KV-cache prefix stability and encrypted reasoning replay.
    pub assistant_message: Value,
}

impl ModelReply {
    pub(super) fn primary_call_id(&self) -> Option<String> {
        self.tool_calls
            .first()
            .map(|c| c.call_id.clone())
            .filter(|id| !id.is_empty())
            .or_else(|| {
                self.assistant_message["tool_calls"]
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(|c| c["id"].as_str())
                    .map(str::to_owned)
            })
    }
}

fn clean_run_js_code(raw: &str) -> String {
    let trimmed = raw.trim();
    // Gracefully unwrap a single outer ```js ... ``` fence if a model placed fences inside `code`.
    let unwrapped = if trimmed.starts_with("```") {
        if let Some(first_nl) = trimmed.find('\n') {
            let lang = trimmed[3..first_nl].trim().to_ascii_lowercase();
            let body = &trimmed[first_nl + 1..];
            if matches!(lang.as_str(), "" | "js" | "javascript" | "ts" | "typescript")
                && let Some(stripped) = body.strip_suffix("```")
                && !stripped.contains("\n```")
            {
                stripped
                    .strip_suffix("\r\n")
                    .or_else(|| stripped.strip_suffix('\n'))
                    .unwrap_or(stripped)
            } else {
                trimmed
            }
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let mut s = unwrapped.trim().to_owned();
    for stray in ["</parameter>", "</invoke>", "</tool_call>", "</function>"] {
        if let Some(stripped) = s.strip_suffix(stray) {
            s = stripped.trim_end().to_owned();
        }
    }
    s
}

pub(super) fn extract_tool_buffers(
    reply: &ModelReply,
) -> std::result::Result<BTreeMap<String, String>, (&'static str, String)> {
    let Some(call) = reply.tool_calls.first() else {
        return Ok(BTreeMap::new());
    };
    if call.name != RUN_JS_TOOL_NAME {
        return Ok(BTreeMap::new());
    }
    let parsed: Value = match serde_json::from_str(&call.arguments) {
        Ok(val) => val,
        Err(_) => return Ok(BTreeMap::new()),
    };
    let Some(raw_buffers) = parsed.get("buffers") else {
        return Ok(BTreeMap::new());
    };
    if raw_buffers.is_null() {
        return Ok(BTreeMap::new());
    }
    let Some(obj) = raw_buffers.as_object() else {
        return Err((
            "INVALID_BUFFERS",
            "`run_js` `buffers` must be a JSON object mapping non-empty string ids to string contents: `{\"id\": \"...\"}`.".into(),
        ));
    };
    let mut out = BTreeMap::new();
    for (key, value) in obj {
        if key.trim().is_empty() || key.len() > 128 {
            return Err((
                "INVALID_BUFFERS",
                format!(
                    "`run_js` `buffers` key {:?} must be non-empty and at most 128 bytes.",
                    key
                ),
            ));
        }
        let Some(text) = value.as_str() else {
            return Err((
                "INVALID_BUFFERS",
                format!(
                    "`run_js` `buffers[{:?}]` must be a JSON string (got {}).",
                    key,
                    match value {
                        Value::Null => "null",
                        Value::Bool(_) => "boolean",
                        Value::Number(_) => "number",
                        Value::Array(_) => "array",
                        Value::Object(_) => "object",
                        Value::String(_) => "string",
                    }
                ),
            ));
        };
        out.insert(key.clone(), text.to_owned());
    }
    Ok(out)
}

pub(super) fn format_mounted_buffers_receipt(mounted: &[(String, usize, usize)]) -> Option<String> {
    if mounted.is_empty() {
        return None;
    }
    let summary = mounted
        .iter()
        .map(|(id, lines, bytes)| format!("{id} ({lines} lines, {bytes} B)"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "// [buf mounted: {summary} — persisted in buf.* for this turn]"
    ))
}

pub(super) fn retain_rejected_buffers(
    runtime: Option<&mut crate::runtime::agent_program::Runtime>,
    buffers: BTreeMap<String, String>,
    message: &mut String,
) {
    if let Some(runtime) = runtime.filter(|_| !buffers.is_empty()) {
        match runtime.mount_buffers(buffers) {
            Ok(mounted) => {
                if let Some(receipt) = format_mounted_buffers_receipt(&mounted) {
                    message.push_str("\n\n");
                    message.push_str(&receipt);
                    message.push_str("\nUse buf.read(...) in the next run_js call; do not resend these buffers.");
                }
            }
            Err(err) => {
                message.push_str("\n\n");
                message.push_str(&format!("{err:#}"));
            }
        }
    }
}

fn extract_tool_js(reply: &ModelReply) -> RunSubmission {
    if reply.finish_reason.as_deref() == Some("length") {
        return RunSubmission::Rejected {
            code: "OUTPUT_TRUNCATED",
            message: "The `run_js` tool call hit the output token limit. Resubmit a shorter JS step."
                .into(),
        };
    }
    let Some(call) = reply.tool_calls.first() else {
        return RunSubmission::Rejected {
            code: "EMPTY_TOOL_CALL",
            message: "Expected a `run_js({ code })` tool call.".into(),
        };
    };
    if call.name != RUN_JS_TOOL_NAME {
        return RunSubmission::Rejected {
            code: "UNKNOWN_TOOL",
            message: format!(
                "Unknown tool `{}`. The ONLY tool is `run_js({{ code }})` — invoke host libraries (`io.*`, `git.*`, `process.*`, `host.*`, `session.*`) as JS inside `run_js`.",
                call.name
            ),
        };
    }
    let parsed: Value = match serde_json::from_str(&call.arguments) {
        Ok(val) => val,
        Err(err) => {
            return RunSubmission::Rejected {
                code: "INVALID_TOOL_ARGS",
                message: format!(
                    "`run_js` arguments were not valid JSON ({err}). Pass `{{\"code\": \"...\"}}`."
                ),
            };
        }
    };
    if let Err((code, message)) = extract_tool_buffers(reply) {
        return RunSubmission::Rejected { code, message };
    }
    let Some(raw_code) = parsed.get("code").and_then(Value::as_str) else {
        return RunSubmission::Rejected {
            code: "MISSING_CODE_FIELD",
            message: "`run_js` requires a string `code` field: `{\"code\": \"...\"}`.".into(),
        };
    };
    let source = clean_run_js_code(raw_code);
    if source.is_empty() {
        return RunSubmission::Rejected {
            code: "EMPTY_CODE",
            message: "`run_js` `code` was empty. Pass JavaScript statements to execute, or reply directly in Markdown without calling `run_js`.".into(),
        };
    }
    RunSubmission::Run { source }
}

/// Parse a completed main-turn model response under the single-shell `run_js` protocol.
/// - Tool call `run_js({ code })` -> `RunSubmission::Run { source }` (isolating any commentary in `reply.content`).
/// - Plain assistant text without `run_js` -> `RunSubmission::Reply { markdown }`.
pub(super) fn parse_main_submission(reply: &ModelReply) -> RunSubmission {
    if !reply.tool_calls.is_empty() {
        return extract_tool_js(reply);
    }
    if reply.finish_reason.as_deref() == Some("length") {
        return RunSubmission::Rejected {
            code: "REPLY_TRUNCATED",
            message: "The final reply hit the output token limit. Please provide a concise final Markdown reply.".into(),
        };
    }
    let trimmed = reply.content.trim();
    if trimmed.is_empty() {
        return RunSubmission::Rejected {
            code: "EMPTY_RESPONSE",
            message: "Empty response. Call `run_js({ code })` to execute JavaScript statements, or reply directly in Markdown to finish the turn.".into(),
        };
    }
    RunSubmission::Reply {
        markdown: trimmed.to_owned(),
    }
}

/// Parse a completed `@virtual` leaf model response under the single-shell `run_js` protocol.
pub(super) fn parse_virtual_submission(reply: &ModelReply) -> RunSubmission {
    if !reply.tool_calls.is_empty() {
        return extract_tool_js(reply);
    }
    RunSubmission::Rejected {
        code: "VIRTUAL_TOOL_REQUIRED",
        message: "Inside a `@virtual` function, call `run_js({ code })` with JavaScript statements and finish with native JS `return { ..., summary: \"...\" };`. Do not reply with plain text outside `run_js`.".into(),
    }
}

enum SessionRole<'a> {
    Virtual,
    SlimPlugin(&'a str),
    Observer(String),
    Blueprint,
    Standard,
}

fn session_role<'a>(s: &'a Session<'_>) -> SessionRole<'a> {
    if let Some(plugin_id) = s.plugin.as_deref()
        && s.prompt_profile() == crate::server::plugin_protocol::PromptProfile::Slim
    {
        return SessionRole::SlimPlugin(plugin_id);
    }
    if s.scope.starts_with("virtual:") {
        return SessionRole::Virtual;
    }
    let root = s.state.workspace.root();
    if let Some(target_task_id) =
        crate::server::builtin_plugins::blueprint::observer::watched_task(root, s.task)
    {
        return SessionRole::Observer(target_task_id);
    }
    if crate::context::session_browser::is_blueprint_session(root, s.task).unwrap_or(false) {
        return SessionRole::Blueprint;
    }
    SessionRole::Standard
}

fn select_inline_visuals<'a>(
    s: &Session<'_>,
    w: &Window,
    previews: &'a [super::context_doc::InlineVisualPreview],
) -> Vec<super::context_doc::InlineVisualPreview> {
    if w.disable_inline_visuals || previews.is_empty() {
        return Vec::new();
    }
    // On OpenAI Responses routes, automatic ephemeral paint previews are skipped
    // to keep `input[]` KV-cache append-only; explicit visual inspections
    // (`vision.view_image` / screenshots) are always delivered directly.
    let is_responses = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.responses);
    if !is_responses {
        return previews.to_vec();
    }
    previews
        .iter()
        .filter(|p| p.explicit_view)
        .cloned()
        .collect()
}

/// Build the provider wire body: static system prompt + `.d.ts` declarations +
/// conversation turns + ONLY the single fixed `run_js({ code })` shell tool.
pub(super) fn build_request_body(
    s: &Session<'_>,
    w: &Window,
    libs: &Libraries,
) -> Value {
    let previews = select_inline_visuals(s, w, w.pending_visual_previews.as_slice());
    build_request_body_with_visuals(s, w, libs, previews.as_slice())
}

fn build_request_body_with_visuals(
    s: &Session<'_>,
    w: &Window,
    libs: &Libraries,
    inline_visuals: &[super::context_doc::InlineVisualPreview],
) -> Value {
    let base = w.pinned_system_prompt.as_deref().unwrap_or(V2_SYSTEM_PROMPT);
    let role = session_role(s);
    let is_responses = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.responses);
    let ephemeral_tail = match role {
        SessionRole::Virtual | SessionRole::SlimPlugin(_) | SessionRole::Observer(_) => None,
        SessionRole::Blueprint | SessionRole::Standard => {
            // On OpenAI Responses routes, deleting and re-inserting a trailing
            // `developer` block every step branches the server KV-cache radix tree
            // right at the tail and causes multi-step cache stalls (4-5 steps frozen).
            // `plan.set`/`plan.update` already stay in immutable tool outputs, and
            // `workspace_blueprint_hint` is already injected once on turn 1; keep
            // Responses history strictly append-only on clean steps and attach only
            // rare advisory `runtime_nudges` when triggered.
            let live_plan = if is_responses {
                None
            } else {
                crate::tools::plan_tools::format_turn_plan_for_context(
                    s.state.workspace.root(),
                    s.task,
                    s.turn,
                )
            };
            let blueprint_tail = if !is_responses && matches!(role, SessionRole::Standard) {
                workspace_blueprint_tail(s, libs)
            } else {
                None
            };
            let mut parts: Vec<&str> = Vec::with_capacity(3);
            if let Some(bp) = blueprint_tail.as_deref() {
                parts.push(bp);
            }
            if let Some(plan) = live_plan.as_deref() {
                parts.push(plan);
            }
            if !is_responses
                && let Some(nudge) = w.nudges.pending_tail()
            {
                parts.push(nudge);
            }
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n\n"))
            }
        }
    };
    build_request_body_for_doc_with_plan_and_visuals(
        s,
        &w.context_doc,
        base,
        libs,
        ephemeral_tail.as_deref(),
        inline_visuals,
    )
}

pub(super) fn pinned_system_prompt(s: &Session<'_>, libs: &Libraries) -> String {
    match session_role(s) {
        SessionRole::SlimPlugin(plugin_id) => {
            let mut text = String::from(SLIM_SYSTEM_PROMPT);
            if let Some(skill_body) = s
                .state
                .tool_catalog
                .as_ref()
                .and_then(|catalog| catalog.packages.inline_skill_body(plugin_id))
            {
                text.push_str("\n\n=== PLUGIN INSTRUCTIONS (SKILL.md) ===\n");
                text.push_str(&skill_body);
                text.push('\n');
            }
            text.push_str("\n/* === RUNTIME HOST SDK (.d.ts) === */\n");
            text.push_str(&declarations::static_library_header(libs));
            text
        }
        SessionRole::Observer(target_task_id) => {
            crate::server::builtin_plugins::blueprint::observer::build_system_prompt(
                &target_task_id,
                libs,
            )
        }
        role @ (SessionRole::Virtual | SessionRole::Blueprint | SessionRole::Standard) => {
            let is_blueprint = matches!(role, SessionRole::Blueprint);
            let mut text = String::from(V2_SYSTEM_PROMPT);
            if matches!(role, SessionRole::Standard)
                && let Some(rules) = crate::context::project_notes::imported_global_rules(s.state.config_path.as_deref())
            {
                text.push_str("\n\n=== USER-IMPORTED INSTRUCTIONS ===");
                text.push_str(&rules);
            }
            if is_blueprint {
                if let Some(skill_body) = s
                    .state
                    .tool_catalog
                    .as_ref()
                    .and_then(|catalog| catalog.packages.inline_skill_body("blueprint"))
                {
                    text.push_str("\n\n=== BLUEPRINT AGENT ROLE (SKILL.md) ===\n");
                    text.push_str(&skill_body);
                    text.push('\n');
                }
            }
            text.push_str("\n/* === RUNTIME HOST SDK (.d.ts) === */\n");
            if is_blueprint {
                text.push_str(&declarations::static_library_header(libs));
            } else {
                text.push_str(&model_library_header(libs));
            }
            if !matches!(role, SessionRole::Virtual) {
                if let Some(catalog_hint) = format_delegate_model_catalog(s) {
                    text.push_str(&catalog_hint);
                }
                let orch = crate::runtime::flow_libraries::list_libraries(s);
                if !orch.is_empty() {
                    text.push_str("\n// Reusable JS orchestration libraries via `require(\"<name>\")`:\n");
                    for (name, desc) in orch {
                        let methods =
                            crate::runtime::flow_libraries::public_method_names(s, &name)
                                .unwrap_or_default();
                        text.push_str(&format!(
                            "// - require({name:?}) -> {{ {} }}: {desc}\n",
                            methods.join(", ")
                        ));
                    }
                }
            }
            if matches!(role, SessionRole::Standard | SessionRole::Virtual)
                && let Ok(Some(hint)) = crate::context::session_browser::workspace_switch::prompt(s.state.workspace.root(), s.task)
            {
                text.push_str(&hint);
            }
            text
        }
    }
}

// Keep the pinned header stable and give only opted-in workspaces a blueprint hint.
fn model_library_header(libs: &Libraries) -> String {
    if !libs.contains_key("blueprint") { return declarations::static_library_header(libs); }
    let mut listed = libs.clone();
    listed.remove("blueprint");
    declarations::static_library_header(&listed)
}

/// Deterministic, cache-stable summary of configured chat models for `host.delegate` self-routing.
/// Sorted strictly by `(provider, model)` so prompt prefixes remain byte-identical across steps/turns.
fn format_delegate_model_catalog(s: &Session<'_>) -> Option<String> {
    if s.state.provider_routes.is_empty() {
        return None;
    }
    let img_model = s.state.image_generation_settings.model.as_deref();
    let mut providers: Vec<&String> = s.state.provider_routes.keys().collect();
    providers.sort();
    let mut entries = Vec::new();
    for provider in providers {
        let route = &s.state.provider_routes[provider];
        let mut names: Vec<&String> = route.models.keys().collect();
        names.sort();
        for local in names {
            let upstream = &route.models[local];
            let lower = local.to_ascii_lowercase();
            if lower.starts_with("gpt-image")
                || lower.starts_with("dall-e")
                || lower.starts_with("imagen")
                || lower.contains("image-generation")
                || img_model.is_some_and(|im| im.eq_ignore_ascii_case(local) || im.eq_ignore_ascii_case(upstream))
            {
                continue;
            }
            let mut meta = Vec::new();
            if let Some(&ctx) = route
                .context_windows
                .get(upstream)
                .or_else(|| route.context_windows.get(local))
            {
                meta.push(format!("ctx {}k", ctx / 1000));
            }
            if let Some(cost) = route
                .model_costs
                .get(upstream)
                .or_else(|| route.model_costs.get(local))
            {
                let sym = match cost.currency {
                    crate::model::model_settings::CostCurrency::Usd => "$",
                    crate::model::model_settings::CostCurrency::Cny => "¥",
                };
                meta.push(format!("{sym}{}/{sym}{} per 1M", cost.input, cost.output));
            }
            let suffix = if meta.is_empty() {
                String::new()
            } else {
                format!(" ({})", meta.join(", "))
            };
            entries.push(format!("// - {provider} / {local}{suffix}\n"));
        }
    }
    if entries.is_empty() {
        return None;
    }
    let mut out = String::from(
        "\n// Configured models available for `host.delegate({ name, task, context, provider?, model?, reasoning_effort? })`:\n",
    );
    let cur_effort = s.state.reasoning_effort.as_deref().unwrap_or("default");
    out.push_str(&format!(
        "// Active parent: {} / {} (effort: {cur_effort})\n",
        s.state.provider_name, s.model
    ));
    for line in entries {
        out.push_str(&line);
    }
    Some(out)
}

pub(super) fn task_blueprint_root(s: &Session<'_>, libs: &Libraries) -> Option<std::path::PathBuf> {
    if !libs.contains_key("blueprint") {
        return None;
    }
    let base = s.state.workspace.root();
    match crate::server::plugin_sessions::owner(base, s.task).ok()? {
        Some(plugin) => crate::server::plugin_sessions::workspace_dir(base, &plugin).ok(),
        None => crate::context::session_browser::task_workspace(base, s.task).ok(),
    }
}

pub(super) fn workspace_blueprint_hint(s: &Session<'_>, libs: &Libraries) -> Option<String> {
    // Inject only on turn 1 of normal work sessions so later turns never accumulate duplicate banners.
    if s.turn != 1 || !matches!(session_role(s), SessionRole::Standard) {
        return None;
    }
    let root = task_blueprint_root(s, libs)?;
    crate::server::builtin_plugins::blueprint::workspace_blueprint_hint(&root)
}

pub(super) fn workspace_blueprint_tail(s: &Session<'_>, libs: &Libraries) -> Option<String> {
    if !matches!(session_role(s), SessionRole::Standard) {
        return None;
    }
    let root = task_blueprint_root(s, libs)?;
    crate::server::builtin_plugins::blueprint::workspace_blueprint_tail(&root)
}

pub(super) fn chat_assets_hint(s: &Session<'_>) -> Option<String> {
    if s.turn != 1 {
        return None;
    }
    let base = s.state.workspace.root();
    if crate::server::plugin_sessions::owner(base, s.task).ok()?.is_some() {
        return None;
    }
    if !crate::context::session_browser::is_general_chat(base, s.task).ok()? {
        return None;
    }
    let dir = crate::context::session_browser::task_workspace(base, s.task).ok()?;
    Some(format!(
        "[General Chat Assets Directory: {} — save generated documents, reports, spreadsheets, and Markdown files as relative paths under this folder unless the user explicitly specifies another directory.]",
        dir.display()
    ))
}

const RUNTIME_IDENTITY_MARKER: &str = "/* === RUNTIME IDENTITY === */";
const RUNTIME_MODEL_PREFIX: &str = "Current runtime model: ";
const REPORT_MODEL_PREFIX: &str = "When asked which model you are, report this exact runtime model identifier";

fn without_runtime_identity(base: &str) -> String {
    let mut lines = base.split_inclusive('\n').peekable();
    let mut text = String::with_capacity(base.len());
    while let Some(line) = lines.next() {
        if line.trim_end() == RUNTIME_IDENTITY_MARKER
            && lines.peek().is_some_and(|next| next.starts_with(RUNTIME_MODEL_PREFIX))
        {
            lines.next();
            if lines.peek().is_some_and(|next| next.starts_with(REPORT_MODEL_PREFIX)) {
                lines.next();
            }
        } else {
            text.push_str(line);
        }
    }
    text
}

pub(super) fn build_request_body_for_doc(
    s: &Session<'_>,
    doc: &super::context_doc::ContextDocument,
    base_prompt: &str,
    libs: &Libraries,
) -> Value {
    build_request_body_for_doc_with_plan(s, doc, base_prompt, libs, None)
}

fn append_ephemeral_plan_tail(
    messages: &mut Vec<Value>,
    plan_block: &str,
    is_responses: bool,
    is_messages: bool,
) {
    if is_responses {
        // Non-first `system` messages translate to trailing `developer` input in
        // `responses_request`, keeping the entire history prefix 100% cacheable.
        messages.push(json!({"role": "system", "content": plan_block}));
    } else if is_messages {
        // Anthropic Messages merges a trailing `user` message into the preceding
        // `tool_result` user turn as a trailing text block, preserving prefix cache.
        messages.push(json!({"role": "user", "content": plan_block}));
    } else if let Some(last) = messages.last_mut()
        && matches!(last["role"].as_str(), Some("tool" | "user"))
        && let Some(content) = last["content"].as_str()
    {
        // OpenAI-compatible Chat Completions: append cleanly to the tail tool/user
        // content without introducing a non-standard `system` after `tool` or a
        // synthetic `user` turn mid-tool-chain.
        last["content"] = json!(format!("{content}\n\n{plan_block}"));
    } else {
        messages.push(json!({"role": "user", "content": plan_block}));
    }
}

fn build_request_body_for_doc_with_plan(
    s: &Session<'_>,
    doc: &super::context_doc::ContextDocument,
    base_prompt: &str,
    libs: &Libraries,
    live_plan: Option<&str>,
) -> Value {
    build_request_body_for_doc_with_plan_and_visuals(s, doc, base_prompt, libs, live_plan, &[])
}

/// Compress large opaque PNG screenshots into JPEG (quality 82) at the exact
/// same pixel dimensions before embedding in an ephemeral model request.
/// Keeps ruler text and pixel coordinates 1:1 sharp while cutting typical
/// 500–600 KB desktop captures down to ~80–130 KB (4–6x smaller upload & faster
/// vision encoding). Small images and images with transparency stay untouched.
fn encode_inline_visual_for_model<'a>(
    mime: &str,
    bytes: &'a [u8],
) -> (String, std::borrow::Cow<'a, [u8]>) {
    const REENCODE_MIN_BYTES: usize = 160 * 1024;
    if !mime.eq_ignore_ascii_case("image/png") || bytes.len() <= REENCODE_MIN_BYTES {
        return (mime.to_owned(), std::borrow::Cow::Borrowed(bytes));
    }
    let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png) else {
        return (mime.to_owned(), std::borrow::Cow::Borrowed(bytes));
    };
    if img.color().has_alpha() {
        // Keep alpha-channel images (e.g. transparent design exports) as lossless PNG
        // unless every pixel is fully opaque.
        let rgba = img.to_rgba8();
        if rgba.pixels().any(|p| p.0[3] < 255) {
            return (mime.to_owned(), std::borrow::Cow::Borrowed(bytes));
        }
    }
    let rgb = img.to_rgb8();
    let mut out = Vec::with_capacity(bytes.len() / 4);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    if enc.encode_image(&rgb).is_ok() && out.len() < bytes.len() {
        return ("image/jpeg".to_owned(), std::borrow::Cow::Owned(out));
    }
    (mime.to_owned(), std::borrow::Cow::Borrowed(bytes))
}

fn append_ephemeral_visual_tail(
    s: &Session<'_>,
    messages: &mut Vec<Value>,
    inline_visuals: &[super::context_doc::InlineVisualPreview],
) {
    use base64::Engine as _;

    if inline_visuals.is_empty() {
        return;
    }
    let mut parts = Vec::with_capacity(inline_visuals.len() * 2);
    for preview in inline_visuals {
        match crate::media::visual_artifacts::read(
            s.state.workspace.root(),
            s.task,
            &preview.artifact_id,
        ) {
            Ok((meta, bytes)) if bytes.len() <= crate::media::visual_artifacts::MAX_INPUT_BYTES => {
                let raw_mime = meta["mime_type"]
                    .as_str()
                    .or_else(|| meta["mime"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("image/png");
                let (wire_mime, wire_bytes) = encode_inline_visual_for_model(raw_mime, &bytes);
                let b64 = base64::engine::general_purpose::STANDARD.encode(wire_bytes.as_ref());
                parts.push(json!({"type": "text", "text": preview.caption}));
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:{wire_mime};base64,{b64}"),
                        "detail": "auto"
                    }
                }));
            }
            Ok(_) => {
                tracing::debug!(
                    artifact_id = %preview.artifact_id,
                    "skipping oversized ephemeral inline visual preview"
                );
            }
            Err(err) => {
                tracing::debug!(
                    artifact_id = %preview.artifact_id,
                    error = %err,
                    "skipping unreadable ephemeral inline visual preview"
                );
            }
        }
    }
    if !parts.is_empty() {
        messages.push(json!({
            "role": "user",
            "content": parts,
        }));
    }
}

fn build_request_body_for_doc_with_plan_and_visuals(
    s: &Session<'_>,
    doc: &super::context_doc::ContextDocument,
    base_prompt: &str,
    libs: &Libraries,
    live_plan: Option<&str>,
    inline_visuals: &[super::context_doc::InlineVisualPreview],
) -> Value {
    let mut system_text = without_runtime_identity(base_prompt);
    let has_pinned_sdk = system_text.contains("/* === RUNTIME HOST SDK (.d.ts) === */");
    if !has_pinned_sdk {
        system_text.push_str("\n/* === RUNTIME HOST SDK (.d.ts) === */\n");
        system_text.push_str(&model_library_header(libs));
    }
    if !has_pinned_sdk && !s.scope.starts_with("virtual:") {
        let orch = crate::runtime::flow_libraries::list_libraries(s);
        if !orch.is_empty() {
            system_text.push_str("\n// Reusable JS orchestration libraries via `require(\"<name>\")`:\n");
            for (name, desc) in orch {
                let methods = crate::runtime::flow_libraries::public_method_names(s, &name).unwrap_or_default();
                system_text.push_str(&format!(
                    "// - require({name:?}) -> {{ {} }}: {desc}\n",
                    methods.join(", ")
                ));
            }
        }
    }

    system_text.truncate(system_text.trim_end().len());
    let model = s.model;
    let provider = &s.state.provider_name;
    system_text.push_str(&format!(
        "\n\n{RUNTIME_IDENTITY_MARKER}\n{RUNTIME_MODEL_PREFIX}{model} (provider: {provider})\n\
         {REPORT_MODEL_PREFIX} (`{model}`) accurately; never guess from pretraining data or echo an earlier turn's different model."
    ));

    let is_responses = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.responses);
    let is_messages = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.messages);

    let mut messages = vec![json!({"role": "system", "content": system_text})];
    messages.extend(doc.render_conversation_messages());
    if let Some(plan_block) = live_plan {
        append_ephemeral_plan_tail(&mut messages, plan_block, is_responses, is_messages);
    }
    if !is_responses {
        append_ephemeral_visual_tail(s, &mut messages, inline_visuals);
    }

    let mut body = json!({
        "model": s.model,
        "messages": messages,
        "tools": [run_js_tool_definition()],
        "tool_choice": "auto",
        "parallel_tool_calls": false,
        "stream": true,
    });
    let estimated_input = crate::context::context_window::estimate(&body);
    body["max_tokens"] = json!(crate::model::model_settings::output_tokens(
        s.state,
        s.model,
        s.input_budget,
        estimated_input
    ));
    if let Some(effort) = &s.state.reasoning_effort {
        let mapped = match effort.as_str() {
            "minimal" => "low",
            "off" => "none",
            other => other,
        };
        body["reasoning_effort"] = json!(mapped);
    }

    let is_gemini = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.gemini);
    if !is_messages && !is_gemini {
        body["prompt_cache_key"] = json!(crate::model::model_transport::affinity(s.task, &s.scope));
    }
    let thinking_active = thinking_mode_active(s.state.reasoning_effort.as_deref());
    if is_responses {
        body = crate::model::model_stream::responses_request(&body);
    } else if is_messages || is_gemini {
        body = crate::model::anthropic_messages::wire_body(s.state, s.model, &body);
    } else {
        strip_non_completions_reasoning_fields(&mut body, thinking_active);
    }
    body
}

fn thinking_mode_active(reasoning_effort: Option<&str>) -> bool {
    reasoning_effort.is_some_and(|effort| !matches!(effort.trim(), "" | "none" | "off"))
}

/// Strip internal Responses/Anthropic reasoning metadata from plain OpenAI
/// Chat Completions requests, while retaining `reasoning_content` on
/// current-turn assistant tool calls whenever thinking mode is active so
/// DeepSeek/Qwen thinking-mode endpoints do not reject HTTP 400.
fn strip_non_completions_reasoning_fields(body: &mut Value, preserve_current_turn_reasoning: bool) {
    let Some(msgs) = body["messages"].as_array_mut() else {
        return;
    };
    let last_user_idx = msgs.iter().rposition(|msg| msg["role"] == "user");
    for (idx, msg) in msgs.iter_mut().enumerate() {
        let Some(obj) = msg.as_object_mut() else {
            continue;
        };
        obj.remove(crate::model::model_stream::REASONING_ITEMS);
        obj.remove(crate::model::model_stream::THINKING_BLOCKS);
        let in_current_turn = last_user_idx.is_some_and(|u| idx > u);
        if !(preserve_current_turn_reasoning && in_current_turn) {
            obj.remove("reasoning_content");
        }
    }
}

fn is_multimodal_rejection(err: &anyhow::Error) -> bool {
    let lower = format!("{err:#}").to_ascii_lowercase();
    let is_client_err = lower.contains("400")
        || lower.contains("422")
        || lower.contains("invalid_request")
        || lower.contains("unsupported");
    let mentions_media = lower.contains("image")
        || lower.contains("vision")
        || lower.contains("multimodal")
        || lower.contains("input_image")
        || lower.contains("image_url")
        || lower.contains("content block");
    is_client_err && mentions_media
}

pub(super) async fn call_model(
    s: &Session<'_>,
    w: &mut Window,
    libs: &Libraries,
    step: usize,
) -> Result<ModelReply> {
    let pending_visuals = std::mem::take(&mut w.pending_visual_previews);
    let active_visuals = select_inline_visuals(s, w, pending_visuals.as_slice());
    let body = build_request_body_with_visuals(s, w, libs, active_visuals.as_slice());
    let node = format!("step_{}_{}", s.turn, step);
    match send_model_request(
        s,
        w.task_node_id.as_deref(),
        body,
        &node,
        step,
        "agent",
        Some(&mut w.token_calibration),
        Some(&mut w.codex_turn_state),
    )
    .await
    {
        Ok(reply) => Ok(reply),
        Err(err) if !active_visuals.is_empty() && is_multimodal_rejection(&err) => {
            tracing::warn!(
                error = %err,
                model = %s.model,
                provider = %s.state.provider_name,
                "provider rejected ephemeral inline visual preview; retrying text-only"
            );
            w.disable_inline_visuals = true;
            let fallback_body = build_request_body_with_visuals(s, w, libs, &[]);
            send_model_request(
                s,
                w.task_node_id.as_deref(),
                fallback_body,
                &node,
                step,
                "agent",
                Some(&mut w.token_calibration),
                Some(&mut w.codex_turn_state),
            )
            .await
        }
        Err(err) => Err(err),
    }
}

pub(super) async fn call_virtual_model(
    s: &Session<'_>,
    doc: &super::context_doc::ContextDocument,
    leaf_libs: &Libraries,
    parent_step: usize,
    sub_step: usize,
    action_id: &str,
    turn_state: Option<&mut Option<String>>,
) -> Result<ModelReply> {
    let body = build_request_body_for_doc(s, doc, VIRTUAL_LEAF_SYSTEM_PROMPT, leaf_libs);
    let node = format!("virtual_{action_id}_{parent_step}_{sub_step}");
    send_model_request(
        s,
        s.task_node_id.as_deref(),
        body,
        &node,
        sub_step,
        "virtual",
        None,
        turn_state,
    )
    .await
}

/// Model call for a tool-free (`tools: []`) `@virtual` leaf that returns raw JSON
/// directly without exposing `run_js` or any host library schemas.
pub(super) async fn call_virtual_json_model(
    s: &Session<'_>,
    doc: &super::context_doc::ContextDocument,
    parent_step: usize,
    sub_step: usize,
    action_id: &str,
    turn_state: Option<&mut Option<String>>,
) -> Result<ModelReply> {
    let body = build_pure_json_virtual_request_body(s, doc);
    let node = format!("virtual_{action_id}_{parent_step}_{sub_step}");
    send_model_request(
        s,
        s.task_node_id.as_deref(),
        body,
        &node,
        sub_step,
        "virtual",
        None,
        turn_state,
    )
    .await
}

fn build_pure_json_virtual_request_body(
    s: &Session<'_>,
    doc: &super::context_doc::ContextDocument,
) -> Value {
    let is_responses = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.responses);
    let is_messages = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.messages);

    let mut messages = vec![json!({"role": "system", "content": VIRTUAL_PURE_JSON_SYSTEM_PROMPT})];
    messages.extend(doc.render_conversation_messages());

    let mut body = json!({
        "model": s.model,
        "messages": messages,
        "stream": true,
    });
    let estimated_input = crate::context::context_window::estimate(&body);
    body["max_tokens"] = json!(crate::model::model_settings::output_tokens(
        s.state,
        s.model,
        s.input_budget,
        estimated_input
    ));
    if let Some(effort) = &s.state.reasoning_effort {
        let mapped = match effort.as_str() {
            "minimal" => "low",
            "off" => "none",
            other => other,
        };
        body["reasoning_effort"] = json!(mapped);
    }
    let is_gemini = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .is_some_and(|route| route.gemini);
    if !is_messages && !is_gemini {
        body["prompt_cache_key"] = json!(crate::model::model_transport::affinity(s.task, &s.scope));
    }
    let thinking_active = thinking_mode_active(s.state.reasoning_effort.as_deref());
    if is_responses {
        body = crate::model::model_stream::responses_request(&body);
    } else if is_messages || is_gemini {
        body = crate::model::anthropic_messages::wire_body(s.state, s.model, &body);
    } else {
        strip_non_completions_reasoning_fields(&mut body, thinking_active);
    }
    body
}

/// Hard pre-flight token ceiling to prevent runaway / unfoldable single requests
/// (e.g. 700k+ token bombs) or accidental >2x pricing-cliff overruns from ever
/// reaching upstream billing endpoints.
pub(super) fn preflight_request_token_ceiling(s: &Session<'_>) -> usize {
    let configured_cliff =
        crate::model::model_settings::long_context_threshold(s.state, s.model);
    let budget_ceiling = s.input_budget.max(4_096);
    match crate::context::context_window::configured_pricing_cliff(s.model, configured_cliff) {
        Some(cliff) => (cliff.saturating_mul(95) / 100).min(budget_ceiling),
        None => budget_ceiling,
    }
}

fn largest_request_item_summary(body: &Value) -> String {
    let items = body
        .get("input")
        .and_then(Value::as_array)
        .or_else(|| body.get("messages").and_then(Value::as_array));
    let Some(items) = items else {
        return "unknown payload".to_owned();
    };
    items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let role = item
                .get("role")
                .or_else(|| item.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("item");
            (idx, role, crate::context::context_window::estimate(item))
        })
        .max_by_key(|(_, _, tok)| *tok)
        .map(|(idx, role, tok)| format!("item[{idx}] ({role}, ~{tok} tok)"))
        .unwrap_or_else(|| "empty items".to_owned())
}

#[allow(clippy::too_many_arguments)]
async fn send_model_request(
    s: &Session<'_>,
    frame: Option<&str>,
    body: Value,
    node: &str,
    step: usize,
    actor: &str,
    mut calibration: Option<&mut crate::context::context_window::TokenCalibration>,
    mut turn_state: Option<&mut Option<String>>,
) -> Result<ModelReply> {
    let mut body = body;
    let record_input = async |body: &Value, attempt: u32, calibration: Option<&crate::context::context_window::TokenCalibration>| {
        let route_key = format!("{}/{}", s.state.provider_name, s.model);
        let estimated_preflight = calibration
            .map(|cal| cal.estimate(body, &route_key))
            .unwrap_or_else(|| crate::context::context_window::estimate(body));
        let ceiling = preflight_request_token_ceiling(s);
        if estimated_preflight > ceiling {
            let largest = largest_request_item_summary(body);
            tracing::warn!(
                task = s.task,
                scope = %s.scope,
                model = %s.model,
                estimated_preflight,
                ceiling,
                largest = %largest,
                "blocked oversized outbound model request before HTTP send"
            );
            anyhow::bail!(
                "PREFLIGHT_CONTEXT_LENGTH_EXCEEDED: estimated request context length (~{estimated_preflight} tokens, largest {largest}) exceeds local safety ceiling ({ceiling} tokens) for model `{}`; request was blocked locally before billing.",
                s.model
            );
        }

        let trace = crate::context::request_context::record(
            s.state.workspace.root(),
            s.task,
            json!({
                "actor": actor,
                "stage": "execution",
                "turn": s.turn,
                "step": step,
                "attempt": attempt,
                "nodeId": node,
                "request_id": s.turn,
                "context_scope": s.scope,
            }),
            body,
        )
        .await
        .context("Cannot persist model input; request was not sent")?;

        if actor == "agent" {
            let estimated_input = crate::context::context_window::estimate(body);
            let _ = super::append_event(
                s,
                "context/usage",
                json!({
                    "actor": actor,
                    "turn": s.turn,
                    "step": step,
                    "estimated_input_tokens": estimated_input,
                    "input_budget": s.input_budget,
                }),
                false,
            )
            .await;
        }
        Ok::<_, anyhow::Error>(trace)
    };
    let mut trace = record_input(&body, 1, calibration.as_deref()).await?;

    let mut attempt = 1u32;
    loop {
        let diagnostics = crate::model::model_transport::ModelRequestLog::for_agent(
            s.state,
            json!({
                "request_id": node,
                "context_id": trace.id(),
                "task_id": s.task,
                "turn": s.turn,
                "step": step,
                "actor": actor,
                "provider": s.state.provider_name,
                "model": s.model,
                "attempt": attempt,
            }),
            &body,
        ).await;
        let _permit = tokio::select! {
            _ = s.cancel.cancelled() => anyhow::bail!("model request cancelled while waiting for slot"),
            permit = s.state.model_request_slots.acquire() => permit.context("model request queue closed")?,
        };
        diagnostics.sending();
        let is_responses = s
            .state
            .provider_routes
            .get(&s.state.provider_name)
            .is_some_and(|route| route.responses);
        let outgoing_turn_state = if is_responses {
            turn_state
                .as_deref()
                .and_then(|slot| slot.as_deref())
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        } else {
            None
        };
        let pending = async {
            let mut request = crate::model::anthropic_messages::send_for_model(s.state, s.model, s.task, &s.scope, &body)
                .header("x-client-request-id", node)
                .header(
                    "x-agent-affinity",
                    crate::model::model_transport::affinity(s.task, &s.scope),
                );
            if let Some(ts) = outgoing_turn_state.as_deref() {
                request = request.header("x-codex-turn-state", ts);
            }
            let response = request.send().await?;
            diagnostics.headers(&response);
            let received_turn_state = if is_responses {
                response
                    .headers()
                    .get("x-codex-turn-state")
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            } else {
                None
            };
            let response = crate::media::visual_probe::successful_response(response).await?;
            let (message, stats) = agent_service::consume_model_stream_observed(
                response,
                s.state.workspace.root(),
                s.task,
                s.turn,
                step,
                frame,
                s.cancel,
                Some(&diagnostics),
            )
            .await?;
            diagnostics.phase("response_validation");
            ensure!(
                stats["terminated"] == true,
                "model stream ended without completion"
            );
            ensure!(
                stats["finish_reason"] != "content_filter",
                "model response was filtered; no code was executed"
            );
            Ok::<(Value, Value, Option<String>), anyhow::Error>((message, stats, received_turn_state))
        };
        let attempt_res = diagnostics
            .watch(pending, s.cancel, call_model_timeout_policy())
            .await;

        drop(_permit);
        match attempt_res {
            Ok((message, stats, received_turn_state)) => {
                if let (Some(slot), Some(next_ts)) = (turn_state.as_deref_mut(), received_turn_state) {
                    *slot = Some(next_ts);
                }
                let usage = &stats["usage"];
                let counts = crate::model::model_transport::extract_usage_counts(usage);
                let cost = usage.as_object().filter(|fields| !fields.is_empty()).and_then(|_| {
                    crate::model::model_settings::request_cost(s.state, &s.model, counts, chrono::Utc::now())
                });
                let mut telemetry = counts.telemetry(cost);
                telemetry["provider"] = json!(s.state.provider_name);
                telemetry["model"] = json!(s.model);
                diagnostics.completed(telemetry.clone());
                if counts.total_input > 0 {
                    let estimated = crate::context::context_window::estimate(&body);
                    let route = format!("{}/{}", s.state.provider_name, s.model);
                    if let Some(calibration) = calibration.as_deref_mut() {
                        calibration.observe(&route, estimated, counts.total_input as usize);
                    }
                }
                if usage.as_object().is_some_and(|fields| !fields.is_empty()) {
                    telemetry["actor"] = json!(actor);
                    telemetry["turn"] = json!(s.turn);
                    telemetry["step"] = json!(step);
                    telemetry["input_budget"] = json!(s.input_budget);
                    telemetry["source"] = json!("provider_usage");
                    let _ = super::append_event(s, "context/usage", telemetry, false).await;
                }
                let content = message["content"].as_str().unwrap_or("").to_owned();
                let tool_calls = crate::model::model_stream::tool_calls(&message);
                let finish_reason = stats["finish_reason"].as_str().map(str::to_owned);
                return Ok(ModelReply {
                    content,
                    tool_calls,
                    finish_reason,
                    assistant_message: message,
                });
            }
            Err(error) => {
                let repeating = crate::model::model_stream::stream_error_code(&error) == Some("REPETITION_LOOP");
                let reset = repeating || (diagnostics.output_started() && retryable_stream_transport_error(&error));
                let cancelled = s.cancel.is_cancelled();
                let retry = attempt < 3 && !cancelled && !non_retryable_client_http_error(&error)
                    && (reset || !diagnostics.output_started());
                let status = if cancelled { "cancelled" } else if retry { "retrying" } else { "failed" };
                diagnostics.finish(status, Some(&error));
                if reset && !cancelled {
                    super::append_event(
                        s,
                        "assistant/delta",
                        json!({
                            "turn": s.turn, "step": step, "task_node_id": frame,
                            "text": "", "reasoning": "", "tool_progress": [], "reset": true,
                            "retry_attempt": retry.then_some(attempt + 1),
                            "reason": repeating.then_some("REPETITION_LOOP"),
                        }),
                        false,
                    ).await?;
                }
                if !retry {
                    if repeating && !cancelled {
                        return Err(error.context("REPETITION_LOOP：当前步骤已达 3 次请求上限，异常输出未执行。请切换模型或发送“继续”，先核对已完成的操作。"));
                    }
                    return Err(error);
                }
                if repeating {
                    let trimmed = recovery::prepare(&mut body, attempt == 2);
                    trace = record_input(&body, attempt + 1, calibration.as_deref()).await?;
                    let _ = super::append_event(s, "model/retry", json!({
                        "turn":s.turn, "step":step, "task_node_id":frame, "actor":actor,
                        "reason":"REPETITION_LOOP", "attempt":attempt+1, "trimmed_results":trimmed,
                    }), false).await;
                }
                let delay = diagnostics
                    .retry_after()
                    .unwrap_or_else(|| crate::model::model_transport::backoff(attempt));
                attempt += 1;
                tokio::select! {
                    _ = tokio::time::sleep(delay.min(Duration::from_secs(10))) => {}
                    _ = s.cancel.cancelled() => anyhow::bail!("cancelled"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_identity_tracks_model_switch_without_changing_same_model_system_bytes() {
        let root = std::env::temp_dir().join(format!("runtime-identity-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.provider_name = "deepseek".into();
        let mut new_state = state.clone();
        new_state.provider_name = "openai".into();
        let cancel = tokio_util::sync::CancellationToken::new();
        let old = Session {
            state: &state, task: "task", model: "deepseek-flash", turn: 1, cancel: &cancel,
            scope: "main".into(), parent: None, agent_id: None, task_node_id: None,
            plugin: None, ban_execution: false, input_budget: 100_000,
        };
        let libs = crate::runtime::agent_program::libraries::builtin();
        let pinned = pinned_system_prompt(&old, &libs);
        assert!(!pinned.contains(RUNTIME_IDENTITY_MARKER));
        let mut w = Window { pinned_system_prompt: Some(pinned.clone()), ..Default::default() };
        let old_body = build_request_body(&old, &w, &libs);
        let old_system = old_body["messages"][0]["content"].as_str().unwrap();
        assert!(old_system.contains("Current runtime model: deepseek-flash (provider: deepseek)"));

        let new = Session { state: &new_state, model: "gpt-6.2-sol", turn: 2, ..old };
        let switched = build_request_body(&new, &w, &libs);
        let system = switched["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("Current runtime model: gpt-6.2-sol (provider: openai)"));
        assert!(!system.contains("deepseek-flash"));
        assert_eq!(system.matches(RUNTIME_IDENTITY_MARKER).count(), 1);

        // Simulate restoring a legacy window that pinned the full old system message.
        w.pinned_system_prompt = Some(old_system.into());
        let reused = build_request_body(&new, &w, &libs);
        assert_eq!(system.as_bytes(), reused["messages"][0]["content"].as_str().unwrap().as_bytes());
        let repeated = build_request_body(&new, &w, &libs);
        assert_eq!(system.as_bytes(), repeated["messages"][0]["content"].as_str().unwrap().as_bytes());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ui_self_review_is_bounded_and_local_images_register_directly() {
        assert!(V2_SYSTEM_PROMPT.contains("stop after two review rounds"));
        assert!(V2_SYSTEM_PROMPT.contains("vision.register_image({ path })"));
        assert!(V2_SYSTEM_PROMPT.contains("io.delete"));
        assert!(V2_SYSTEM_PROMPT.contains("Reserve `process.exec_command` for project builds, tests, and CLI diagnostics"));
        assert!(V2_SYSTEM_PROMPT.contains("do not keep polishing details in a long loop"));
    }

    #[test]
    fn batch_reads_must_confirm_paths_before_parallel_reads() {
        assert!(V2_SYSTEM_PROMPT.contains("Never guess paths"));
        assert!(V2_SYSTEM_PROMPT.contains("const entries = io.list(...).entries"));
        assert!(V2_SYSTEM_PROMPT.contains(
            "Promise.all(confirmed.map(path => io.promises.read({ path })))"
        ));
        assert!(!V2_SYSTEM_PROMPT.contains("wrap uncertain paths in"));
    }

    #[test]
    fn final_reply_layout_is_sectioned_and_forbids_wide_tables() {
        assert!(V2_SYSTEM_PROMPT.contains("FINAL REPLY LAYOUT"));
        assert!(V2_SYSTEM_PROMPT.contains("### 已完成"));
        assert!(V2_SYSTEM_PROMPT.contains("### 主要文件"));
        assert!(V2_SYSTEM_PROMPT.contains("### 验证结果"));
        assert!(V2_SYSTEM_PROMPT.contains("[CodeBlock.tsx](frontend/src/components/CodeBlock.tsx)"));
        assert!(V2_SYSTEM_PROMPT.contains("ToolRow.tsx#L203-L214"));
        assert!(V2_SYSTEM_PROMPT.contains("Default to NO Markdown table"));
        assert!(V2_SYSTEM_PROMPT.contains("explicitly asked for a comparison matrix"));
        assert!(V2_SYSTEM_PROMPT.contains("gray backtick inline-code token"));
    }

    #[test]
    fn delegation_prompt_stays_advisory_and_task_neutral() {
        assert!(!V2_SYSTEM_PROMPT.contains("STRICT RULE — single lightweight task only"));
        assert!(!V2_SYSTEM_PROMPT.contains("NEVER delegate complex or heavyweight tasks"));
        assert!(V2_SYSTEM_PROMPT.contains("full specs/guides"));
        assert!(!VIRTUAL_LEAF_SYSTEM_PROMPT.contains("return concise, high-signal findings with exact `file:line`"));
        assert!(VIRTUAL_LEAF_SYSTEM_PROMPT.contains("Follow the assigned task and any specs, guides, or context"));
    }

    #[test]
    fn runtime_nudge_attaches_to_ephemeral_tail_without_mutating_system_prefix() {
        let root = std::env::temp_dir().join(format!("nudge-wire-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        let cancel = tokio_util::sync::CancellationToken::new();
        let libs = crate::runtime::agent_program::libraries::builtin();
        let s = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-nudge-wire",
            model: "gpt-test",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 100_000,
        };

        let mut w = Window::default();
        w.context_doc.begin_turn(1, "inspect repo");
        let base_body = build_request_body(&s, &w, &libs);
        let base_system = base_body["messages"][0]["content"].as_str().unwrap().to_owned();
        assert!(!base_body.to_string().contains("[Runtime Self-Check — Advisory]"));

        // Trigger a shell bypass nudge on step 1
        let mut obs = super::super::runtime_nudges::StepObservation::new(1);
        obs.record_tool_call("exec_command", &json!({"cmd": "rg foo src/"}), false);
        w.nudges.observe_step(&obs, &libs);

        let nudged_body = build_request_body(&s, &w, &libs);
        // System prompt must stay byte-identical (KV-cache prefix preserved)
        assert_eq!(
            nudged_body["messages"][0]["content"].as_str().unwrap(),
            base_system
        );
        let tail_text = nudged_body["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(tail_text.contains("[Runtime Self-Check — Advisory]"));
        assert!(tail_text.contains("`rg`"));

        // Next clean step clears the ephemeral nudge automatically
        let clean = super::super::runtime_nudges::StepObservation::new(2);
        w.nudges.observe_step(&clean, &libs);
        let cleared_body = build_request_body(&s, &w, &libs);
        assert!(!cleared_body.to_string().contains("[Runtime Self-Check — Advisory]"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ephemeral_plan_tail_preserves_prefix_across_all_wire_formats() {
        let base = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "hi"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "run_js", "arguments": "{\"code\":\"1\"}"}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "1"}),
        ];
        let plan = "[Current Task Plan — Turn 1 (1/2 done)]\n- [done] a: A\n- [in_progress] b: B";

        // 1. Responses API: trailing system -> developer message, history prefix untouched
        let mut resp_msgs = base.clone();
        append_ephemeral_plan_tail(&mut resp_msgs, plan, true, false);
        assert_eq!(resp_msgs[..4], base[..4]);
        let resp_wire = crate::model::model_stream::responses_request(&json!({
            "model": "gpt-test",
            "messages": resp_msgs,
            "tools": [],
        }));
        let last_input = resp_wire["input"].as_array().unwrap().last().unwrap();
        assert_eq!(last_input["role"], "developer");
        assert!(last_input["content"][0]["text"].as_str().unwrap().contains("[Current Task Plan"));

        // 2. Anthropic Messages API: trailing user merges after tool_result, system untouched
        let mut msg_msgs = base.clone();
        append_ephemeral_plan_tail(&mut msg_msgs, plan, false, true);
        assert_eq!(msg_msgs[..4], base[..4]);
        assert_eq!(msg_msgs[4]["role"], "user");
        assert_eq!(msg_msgs[4]["content"], plan);

        // 3. Chat Completions: appends into trailing tool content cleanly
        let mut chat_msgs = base.clone();
        append_ephemeral_plan_tail(&mut chat_msgs, plan, false, false);
        assert_eq!(chat_msgs.len(), 4);
        assert_eq!(chat_msgs[..3], base[..3]);
        assert_eq!(chat_msgs[3]["role"], "tool");
        assert!(chat_msgs[3]["content"].as_str().unwrap().ends_with(plan));
    }

    #[test]
    fn responses_route_omits_recurring_ephemeral_plan_tail_for_strict_append_only_prefix() {
        let root = std::env::temp_dir().join(format!("resp-no-plan-tail-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        let conn = agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t-resp-append-only','','gpt-6.2-sol','running',1,1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_task_plans(task_id,turn,steps_json,updated_at) VALUES ('t-resp-append-only',1,?1,1)",
            [json!([{ "id": "s1", "title": "Inspect", "status": "in_progress" }]).to_string()],
        )
        .unwrap();
        drop(conn);

        let cancel = tokio_util::sync::CancellationToken::new();
        let libs = crate::runtime::agent_program::libraries::builtin();
        let mut w = Window::default();
        w.context_doc.begin_turn(1, "verify strict append-only prefix");

        // Non-responses route keeps the live plan tail.
        let s_chat = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-resp-append-only",
            model: "gpt-6.2-sol",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 100_000,
        };
        assert!(
            build_request_body(&s_chat, &w, &libs)
                .to_string()
                .contains("[Current Task Plan")
        );

        // Responses route omits the recurring ephemeral plan tail so consecutive steps stay strictly append-only.
        state.provider_routes.insert(
            state.provider_name.clone(),
            crate::server::agent_service::AgentProviderRoute {
                responses: true,
                messages: false,
                gemini: false,
                messages_capabilities: Default::default(),
                url: state.provider_url.clone(),
                api_key: String::new(),
                models: Default::default(),
                max_output_tokens: Default::default(),
                context_windows: Default::default(),
                long_context_thresholds: Default::default(),
                model_costs: Default::default(),
            },
        );
        let s = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-resp-append-only",
            model: "gpt-6.2-sol",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 100_000,
        };
        let step1 = build_request_body(&s, &w, &libs);
        let step1_input = step1["input"].as_array().unwrap();
        assert!(
            !step1.to_string().contains("[Current Task Plan"),
            "Responses route must not inject a mutable ephemeral plan tail"
        );
        assert_eq!(step1_input.last().unwrap()["role"], "user");

        // Next step appends an assistant tool call + tool output; step1's entire input must remain an exact prefix.
        w.context_doc.record_rejection(
            Some(json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "run_js", "arguments": "{\"code\":\"1\"}"}
                }]
            })),
            Some("call_1".into()),
            "TEST_STEP",
            "simulated step output",
        );
        let step2 = build_request_body(&s, &w, &libs);
        let step2_input = step2["input"].as_array().unwrap();
        assert!(step2_input.len() > step1_input.len());
        assert_eq!(&step2_input[..step1_input.len()], step1_input.as_slice());
        assert!(!step2.to_string().contains("[Current Task Plan"));

        // Even if a runtime self-check nudge fires, Responses route never appends an ephemeral
        // trailing `developer` block; appending it onto the immutable segment output keeps the
        // wire prefix strictly append-only across subsequent steps.
        let mut obs = super::super::runtime_nudges::StepObservation::new(2);
        obs.record_tool_call("exec_command", &json!({"cmd": "rg foo src/"}), false);
        w.nudges.observe_step(&obs, &libs);
        if let Some(nudge) = w.nudges.take_pending_tail() {
            w.context_doc.append_note_to_last_segment(nudge);
        }
        let step3 = build_request_body(&s, &w, &libs);
        let step3_input = step3["input"].as_array().unwrap();
        assert!(step3.to_string().contains("[Runtime Self-Check — Advisory]"));
        assert_eq!(
            step3_input.iter().filter(|m| m["role"] == "developer").count(),
            1,
            "Responses route must keep only the single pinned system developer prompt, never a transient tail"
        );
        assert_ne!(step3_input.last().unwrap()["role"], "developer");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn slim_plugin_profile_uses_compact_prompt_minimal_libs_and_inlines_skill() {
        let root =
            std::env::temp_dir().join(format!("slim-profile-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let (runtime, catalog) = crate::server::skill_packages::test_runtime();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.tool_catalog = Some(catalog);

        // Seed two plugin-owned tasks in SQLite: one `"slim"`, one `"full"`.
        let conn = agent_service::open_db(&root).unwrap();
        for (task_id, profile) in [("task-slim", "slim"), ("task-full", "full")] {
            conn.execute(
                "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES (?1,'','m','draft',1,1)",
                [task_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO plugin_sessions(task_id,plugin_id) VALUES (?1,'blueprint')",
                [task_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO plugin_session_profiles(task_id,prompt_profile) VALUES (?1,?2)",
                [task_id, profile],
            )
            .unwrap();
        }
        drop(conn);

        let cancel = tokio_util::sync::CancellationToken::new();
        let window = Window::default();

        let slim_session = Session {
            state: &state,
            task: "task-slim",
            model: "m",
            turn: 1,
            cancel: &cancel,
            scope: "main".into(),
            parent: None,
            agent_id: None,
            task_node_id: None,
            plugin: Some("blueprint".into()),
            ban_execution: false,
            input_budget: 100_000,
        };
        let full_session = Session {
            task: "task-full",
            ..slim_session.clone()
        };

        let slim_libs = super::super::tool_executor::library_compile_scope(&slim_session, &window);
        let full_libs = super::super::tool_executor::library_compile_scope(&full_session, &window);

        // Slim exposes only minimal `host`, `session`, and the plugin's own library (`blueprint`).
        assert!(slim_libs.contains_key("host"));
        assert!(slim_libs.contains_key("session"));
        assert!(slim_libs.contains_key("blueprint"));
        for excluded in ["io", "git", "process", "vision", "attachments", "browser", "plan", "sys", "http"] {
            assert!(
                !slim_libs.contains_key(excluded),
                "slim profile should exclude `{excluded}`"
            );
        }
        // Full plugin session preserves vision / attachments as before.
        assert!(full_libs.contains_key("vision"));
        assert!(full_libs.contains_key("attachments"));

        let slim_prompt = pinned_system_prompt(&slim_session, &slim_libs);
        let full_prompt = pinned_system_prompt(&full_session, &full_libs);
        assert!(slim_prompt.starts_with(SLIM_SYSTEM_PROMPT));
        assert!(slim_prompt.contains("=== PLUGIN INSTRUCTIONS (SKILL.md) ==="));
        assert!(!slim_prompt.contains("io.apply_edits"));
        assert!(!slim_prompt.contains("calling io.workspace_info()"));
        assert!(
            slim_prompt.len() < full_prompt.len(),
            "slim prompt ({}) should be shorter than full prompt ({})",
            slim_prompt.len(),
            full_prompt.len()
        );
        assert!(full_prompt.starts_with(V2_SYSTEM_PROMPT));
        assert!(full_prompt.contains("`io.apply_edits` defaults to `atomic: false`"));
        assert!(full_prompt.contains("retry the entire draft because nothing was written"));

        // Prompt prefix bytes stay identical across turns for KV cache hit stability.
        let w = Window {
            pinned_system_prompt: Some(slim_prompt),
            ..Default::default()
        };
        let b1 = build_request_body(&slim_session, &w, &slim_libs);
        let slim_turn2 = Session { turn: 2, ..slim_session };
        let b2 = build_request_body(&slim_turn2, &w, &slim_libs);
        assert_eq!(
            b1["messages"][0]["content"].as_str().unwrap().as_bytes(),
            b2["messages"][0]["content"].as_str().unwrap().as_bytes()
        );

        runtime.shutdown().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn blueprint_kind_session_pins_skill_md_and_exposes_blueprint_library() {
        let root =
            std::env::temp_dir().join(format!("blueprint-kind-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let (runtime, catalog) = crate::server::skill_packages::test_runtime();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.tool_catalog = Some(catalog);

        let conn = agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('bp-task','','m','draft',1,1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_session_meta(task_id,archived,workspace,kind) VALUES ('bp-task',1,'/repo','blueprint')",
            [],
        )
        .unwrap();
        drop(conn);

        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            state: &state,
            task: "bp-task",
            model: "m",
            turn: 1,
            cancel: &cancel,
            scope: "main".into(),
            parent: None,
            agent_id: None,
            task_node_id: None,
            plugin: None,
            ban_execution: false,
            input_budget: 100_000,
        };
        let libs = super::super::tool_executor::library_compile_scope(&session, &Window::default());
        let prompt = pinned_system_prompt(&session, &libs);
        assert!(prompt.contains("=== BLUEPRINT AGENT ROLE (SKILL.md) ==="));
        assert!(prompt.contains("blueprint.patch_class_metadata"));
        assert!(prompt.contains("blueprint.list_inbox"));
        let sdk_section = prompt.split("/* === RUNTIME HOST SDK (.d.ts) === */").nth(1).unwrap();
        assert!(sdk_section.contains("blueprint"), "{sdk_section}");
        assert!(!model_library_header(&libs).contains("blueprint"));

        runtime.shutdown().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn observer_session_uses_pure_read_only_prompt_and_filtered_libs() {
        let root =
            std::env::temp_dir().join(format!("observer-role-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let (runtime, catalog) = crate::server::skill_packages::test_runtime();
        let mut state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.tool_catalog = Some(catalog);

        let conn = agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('obs-task','','m','draft',1,1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_session_meta(task_id,archived,workspace,kind,watched_task_id) VALUES ('obs-task',1,'/repo','observer','main-task-99')",
            [],
        )
        .unwrap();
        drop(conn);

        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            state: &state,
            task: "obs-task",
            model: "m",
            turn: 1,
            cancel: &cancel,
            scope: "main".into(),
            parent: None,
            agent_id: None,
            task_node_id: None,
            plugin: None,
            ban_execution: false,
            input_budget: 100_000,
        };
        let libs = super::super::tool_executor::library_compile_scope(&session, &Window::default());
        assert!(libs.contains_key("blueprint"));
        assert!(libs["blueprint"].contains_key("inspect_session"));
        assert!(!libs["blueprint"].contains_key("upsert_entities"));
        assert!(libs.contains_key("io"));
        assert!(libs["io"].contains_key("read"));
        assert!(!libs["io"].contains_key("edit"));
        assert!(!libs.contains_key("process"));
        assert!(!libs.contains_key("plan"));

        let prompt = pinned_system_prompt(&session, &libs);
        assert!(prompt.contains("=== OBSERVER AGENT ROLE ==="));
        assert!(prompt.contains("main-task-99"));
        assert!(!prompt.starts_with(V2_SYSTEM_PROMPT));
        assert!(!prompt.contains("EDITING AND BUILDING"));
        assert!(!prompt.contains("FINAL REPLY LAYOUT"));
        assert!(workspace_blueprint_hint(&session, &libs).is_none());
        assert!(workspace_blueprint_tail(&session, &libs).is_none());

        // Prefix remains byte-identical across turns for KV cache reuse.
        let w = Window {
            pinned_system_prompt: Some(prompt),
            ..Default::default()
        };
        let b1 = build_request_body(&session, &w, &libs);
        let turn2 = Session { turn: 2, ..session };
        let b2 = build_request_body(&turn2, &w, &libs);
        assert_eq!(
            b1["messages"][0]["content"].as_str().unwrap().as_bytes(),
            b2["messages"][0]["content"].as_str().unwrap().as_bytes()
        );

        runtime.shutdown().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn named_buffers_survive_rejected_run_js_and_are_readable_on_retry() {
        use crate::runtime::agent_program::{Runtime, State};

        let libs = Libraries::new();
        let mut runtime = Runtime::new_repl(libs.clone()).unwrap();
        let body = "fn main() {\n    println!(\"你好\");\n}\n".repeat(400);
        for (arguments, expected) in [
            (json!({"buffers": {"a": &body}}), "MISSING_CODE_FIELD"),
            (json!({"code": "  ", "buffers": {"a": &body}}), "EMPTY_CODE"),
            (json!({"buffers": {"a": &body, "bad": 42}}), "INVALID_BUFFERS"),
        ] {
            let reply = ModelReply {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    call_id: "rejected".into(),
                    name: RUN_JS_TOOL_NAME.into(),
                    arguments: arguments.to_string(),
                }],
                finish_reason: Some("tool_calls".into()),
                assistant_message: json!({}),
            };
            let RunSubmission::Rejected { code, mut message } = parse_main_submission(&reply)
            else {
                panic!("expected rejection");
            };
            assert_eq!(code, expected);
            assert!(matches!(parse_virtual_submission(&reply), RunSubmission::Rejected { code, .. } if code == expected));
            let buffers = extract_tool_buffers(&reply);
            if expected == "INVALID_BUFFERS" {
                assert!(buffers.is_err());
                retain_rejected_buffers(Some(&mut runtime), buffers.unwrap_or_default(), &mut message);
                assert!(!message.contains("buf mounted"));
                continue;
            }
            assert_eq!(buffers.as_ref().unwrap().get("a"), Some(&body));
            retain_rejected_buffers(Some(&mut runtime), buffers.unwrap(), &mut message);
            assert!(message.contains("buf mounted: a"));
            assert!(message.contains("do not resend these buffers"));
        }
        runtime = serde_json::from_value(serde_json::to_value(runtime).unwrap()).unwrap();
        runtime.install_static_libraries(&libs).unwrap();
        runtime.prepare_segment(r#"return buf.read("a");"#, libs, false).unwrap();
        assert!(matches!(runtime.next(), State::Returned(value) if value == json!(body)));
    }

    #[test]
    fn run_js_tool_schema_exposes_optional_buffers_and_validates_entries() {
        let def = run_js_tool_definition();
        let params = &def["function"]["parameters"];
        assert_eq!(params["required"], json!(["code"]));
        assert_eq!(params["properties"]["buffers"]["type"], json!("object"));
        assert_eq!(
            params["properties"]["buffers"]["additionalProperties"]["type"],
            json!("string")
        );

        let valid_reply = ModelReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                call_id: "c1".into(),
                name: RUN_JS_TOOL_NAME.into(),
                arguments: json!({
                    "code": "io.write({ path: 'a.rs', content: buf.read('body') });",
                    "buffers": {
                        "body": "fn f() { let s = `hello ${x} \"\\n`; }\n"
                    }
                })
                .to_string(),
            }],
            finish_reason: Some("tool_calls".into()),
            assistant_message: json!({}),
        };
        assert!(matches!(
            parse_main_submission(&valid_reply),
            RunSubmission::Run { .. }
        ));
        let extracted = extract_tool_buffers(&valid_reply).unwrap();
        assert_eq!(
            extracted.get("body").map(String::as_str),
            Some("fn f() { let s = `hello ${x} \"\\n`; }\n")
        );
        let receipt = format_mounted_buffers_receipt(&[("body".into(), 1, 39)]).unwrap();
        assert!(receipt.contains("buf mounted: body (1 lines, 39 B)"));

        let bad_val_reply = ModelReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                call_id: "c2".into(),
                name: RUN_JS_TOOL_NAME.into(),
                arguments: json!({
                    "code": "buf.list()",
                    "buffers": { "bad": 123 }
                })
                .to_string(),
            }],
            finish_reason: Some("tool_calls".into()),
            assistant_message: json!({}),
        };
        match parse_main_submission(&bad_val_reply) {
            RunSubmission::Rejected { code, message } => {
                assert_eq!(code, "INVALID_BUFFERS");
                assert!(message.contains("must be a JSON string"), "{message}");
            }
            other => panic!("expected INVALID_BUFFERS rejection, got {other:?}"),
        }
    }

    #[test]
    fn strip_non_completions_preserves_current_turn_reasoning_when_thinking_active() {
        let mut body = json!({
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "turn 1"},
                {"role": "assistant", "content": null, "reasoning_content": "old", "_reasoning_items": [1], "_thinking_blocks": [2], "tool_calls": []},
                {"role": "tool", "tool_call_id": "t1", "content": "ok"},
                {"role": "assistant", "content": "turn 1 done"},
                {"role": "user", "content": "turn 2"},
                {"role": "assistant", "content": null, "reasoning_content": "keep-me", "_reasoning_items": [3], "_thinking_blocks": [4], "tool_calls": []},
                {"role": "tool", "tool_call_id": "t2", "content": "ok"}
            ]
        });
        let mut off = body.clone();
        super::strip_non_completions_reasoning_fields(&mut off, false);
        assert!(off["messages"][2].get("reasoning_content").is_none());
        assert!(off["messages"][6].get("reasoning_content").is_none());
        assert!(off["messages"][6].get("_reasoning_items").is_none());
        assert!(off["messages"][6].get("_thinking_blocks").is_none());

        super::strip_non_completions_reasoning_fields(&mut body, true);
        assert!(body["messages"][2].get("reasoning_content").is_none(), "prior turn reasoning should strip");
        assert_eq!(body["messages"][6]["reasoning_content"], json!("keep-me"));
        assert!(body["messages"][6].get("_reasoning_items").is_none());
        assert!(body["messages"][6].get("_thinking_blocks").is_none());
    }

    #[test]
    fn pinned_prompt_lists_configured_delegate_models_and_omits_image_only() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        std::fs::create_dir_all(&root).unwrap();
        let mut state =
            crate::server::agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        state.provider_name = "subapi".into();
        state.reasoning_effort = Some("high".into());
        state.provider_routes.insert(
            "subapi".into(),
            crate::server::agent_service::AgentProviderRoute {
                responses: true,
                messages: false,
                gemini: false,
                messages_capabilities: Default::default(),
                url: "http://subapi.example/v1".into(),
                api_key: "k".into(),
                models: [
                    ("gpt-6.3-astra".into(), "gpt-6.3-astra".into()),
                    ("deepseek-flash".into(), "deepseek-flash".into()),
                    ("gpt-image-2".into(), "gpt-image-2".into()),
                ]
                .into_iter()
                .collect(),
                max_output_tokens: Default::default(),
                context_windows: [
                    ("gpt-6.3-astra".into(), 256_000),
                    ("deepseek-flash".into(), 128_000),
                ]
                .into_iter()
                .collect(),
                long_context_thresholds: Default::default(),
                model_costs: Default::default(),
            },
        );
        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-models",
            model: "gpt-6.3-astra",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 200_000,
        };
        let prompt = super::pinned_system_prompt(&session, &Libraries::new());
        assert!(prompt.contains("Configured models available for `host.delegate"));
        assert!(prompt.contains("// - subapi / deepseek-flash (ctx 128k)"));
        assert!(prompt.contains("// - subapi / gpt-6.3-astra (ctx 256k)"));
        assert!(!prompt.contains("gpt-image-2"), "image-only models must not appear as delegate chat models");

        // Virtual leaf frames must NOT receive the parent's delegate model catalog.
        let leaf = Session {
            scope: "virtual:audit:a1".into(),
            parent: Some("main".into()),
            ..session
        };
        let leaf_prompt = super::pinned_system_prompt(&leaf, &Libraries::new());
        assert!(!leaf_prompt.contains("Configured models available for `host.delegate"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ephemeral_inline_visual_preview_materializes_on_responses_messages_and_chat_without_mutating_history() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        std::fs::create_dir_all(&root).unwrap();
        let mut state =
            crate::server::agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        let visual = crate::media::visual_artifacts::VisualContext {
            identity: json!({"task_id": "t-vis", "request_id": 1, "runtime": "single_agent"}),
            turn: Some(1),
            ..Default::default()
        };
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(16, 12)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let saved = crate::media::visual_artifacts::save(
            &root,
            &visual,
            json!({"source": "design__paint_stroke.preview"}),
            &png,
        )
        .unwrap();
        let artifact_id = saved["artifact_id"].as_str().unwrap().to_owned();

        let mut w = Window::default();
        w.context_doc.begin_turn(1, "画一个炭笔石膏球体");
        w.pending_visual_previews.push(super::super::context_doc::InlineVisualPreview {
            artifact_id: artifact_id.clone(),
            caption: "[Live Canvas Preview] BEFORE | AFTER".into(),
            explicit_view: false,
        });

        // 1. OpenAI Responses API -> MUST omit ephemeral trailing `user` image block so
        //    consecutive preview steps stay strictly append-only and never branch the
        //    server KV-cache radix tree.
        state.provider_name = "subapi".into();
        state.provider_routes.insert(
            "subapi".into(),
            crate::server::agent_service::AgentProviderRoute {
                responses: true,
                messages: false,
                gemini: false,
                messages_capabilities: Default::default(),
                url: "http://subapi.example/v1".into(),
                api_key: "k".into(),
                models: Default::default(),
                max_output_tokens: Default::default(),
                context_windows: Default::default(),
                long_context_thresholds: Default::default(),
                model_costs: Default::default(),
            },
        );
        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-vis",
            model: "gpt-6.3-astra",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 200_000,
        };
        let resp_body = super::build_request_body(&session, &w, &Libraries::new());
        let resp_inputs = resp_body["input"].as_array().unwrap();
        assert!(
            !resp_body.to_string().contains("data:image/png;base64,"),
            "Responses API wire body must NOT attach ephemeral inline images (causes KV-cache stall): {resp_inputs:?}"
        );
        // History itself stays strictly text-only (zero base64 persisted).
        assert_eq!(w.context_doc.render_conversation_messages().len(), 1);

        // 2. Anthropic Messages API -> trailing user message with base64 `image` block.
        drop(session);
        state.provider_routes.get_mut("subapi").unwrap().responses = false;
        state.provider_routes.get_mut("subapi").unwrap().messages = true;
        let session_msg = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-vis",
            model: "gpt-6.3-astra",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 200_000,
        };
        let msg_body = super::build_request_body(&session_msg, &w, &Libraries::new());
        let last_msg = msg_body["messages"].as_array().unwrap().last().unwrap();
        assert!(
            last_msg["content"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["type"] == "image" && p["source"]["type"] == "base64"),
            "Anthropic Messages wire body must carry base64 image block: {last_msg}"
        );

        // 3. When `disable_inline_visuals` is set (text-only fallback), no image block is sent.
        w.disable_inline_visuals = true;
        let fallback_body = super::build_request_body(&session_msg, &w, &Libraries::new());
        assert!(
            !fallback_body.to_string().contains("data:image/png;base64,"),
            "fallback must omit inline images"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn client_http_error_retry_filter_distinguishes_permanent_4xx_from_408_429_5xx() {
        use crate::media::visual_probe::HttpModelFailure;
        for status in [400, 401, 403, 404, 422] {
            let err = anyhow::Error::new(HttpModelFailure {
                status,
                body: "client error".into(),
            });
            assert!(non_retryable_client_http_error(&err), "status {status} should not retry");
        }
        for status in [408, 429, 500, 502, 503, 504] {
            let err = anyhow::Error::new(HttpModelFailure {
                status,
                body: "transient error".into(),
            });
            assert!(!non_retryable_client_http_error(&err), "status {status} should retry");
        }
    }

    #[tokio::test]
    async fn hanging_upstream_headers_times_out_and_retries_to_success() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            // Attempt 1: accept TCP connection, read request, then hang without sending headers.
            let (mut s1, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = s1.read(&mut buf).await;
            let _hold_first = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                drop(s1);
            });

            // Attempt 2: respond promptly with a valid SSE completion.
            let (mut s2, _) = listener.accept().await.unwrap();
            let _ = s2.read(&mut buf).await;
            let sse = concat!(
                "data: {\"id\":\"chatcmpl-1\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"recovered\"},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"chatcmpl-1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            s2.write_all(resp.as_bytes()).await.unwrap();
            let _ = s2.shutdown().await;
        });

        let root = std::env::temp_dir().join(format!("hang-retry-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let conn = crate::server::agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t-hang','hello','test-model','running',0,0)",
            [],
        )
        .unwrap();
        drop(conn);
        let state = agent_service::tests::test_state(&root, addr);
        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            state: &state,
            task: "t-hang",
            model: "test-model",
            turn: 1,
            cancel: &cancel,
            scope: "main".into(),
            parent: None,
            agent_id: None,
            task_node_id: None,
            plugin: None,
            ban_execution: false,
            input_budget: 100_000,
        };
        let libs = Libraries::new();
        let mut window = Window {
            pinned_system_prompt: Some(pinned_system_prompt(&session, &libs)),
            ..Default::default()
        };
        window.context_doc.begin_turn(1, "hello");

        TEST_TIMEOUT_OVERRIDE_MS.store(180, std::sync::atomic::Ordering::Relaxed);
        let reply = call_model(&session, &mut window, &libs, 1).await;
        TEST_TIMEOUT_OVERRIDE_MS.store(0, std::sync::atomic::Ordering::Relaxed);
        server.abort();

        let reply = reply.expect("call_model must recover on attempt 2 after header timeout");
        assert_eq!(reply.content, "recovered");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn encode_inline_visual_compresses_large_opaque_png_to_jpeg_and_keeps_small_or_alpha_png() {
        // 1. Small PNG stays PNG untouched.
        let mut small_png = Vec::new();
        image::DynamicImage::new_rgb8(16, 12)
            .write_to(&mut std::io::Cursor::new(&mut small_png), image::ImageFormat::Png)
            .unwrap();
        let (mime, bytes) = encode_inline_visual_for_model("image/png", &small_png);
        assert_eq!(mime, "image/png");
        assert_eq!(bytes.as_ref(), small_png.as_slice());

        // 2. Large noisy opaque PNG compresses cleanly into smaller JPEG at 1:1 dimensions.
        let mut large_img = image::RgbImage::new(640, 480);
        for (x, y, px) in large_img.enumerate_pixels_mut() {
            let v = ((x.wrapping_mul(37) ^ y.wrapping_mul(73)) & 0xff) as u8;
            *px = image::Rgb([v, v.wrapping_add(41), v.wrapping_mul(3)]);
        }
        let mut large_png = Vec::new();
        image::DynamicImage::ImageRgb8(large_img)
            .write_to(&mut std::io::Cursor::new(&mut large_png), image::ImageFormat::Png)
            .unwrap();
        assert!(large_png.len() > 160 * 1024, "fixture must exceed threshold: {}", large_png.len());
        let (mime, jpg_bytes) = encode_inline_visual_for_model("image/png", &large_png);
        assert_eq!(mime, "image/jpeg");
        assert!(
            jpg_bytes.len() < large_png.len(),
            "JPEG ({}) should be smaller than PNG ({})",
            jpg_bytes.len(),
            large_png.len()
        );
    }

    #[tokio::test]
    async fn preflight_gate_blocks_oversized_request_locally_without_http_call() {
        use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let app = axum::Router::new().route(
            "/v1/responses",
            axum::routing::post(move || {
                let hits = hits_clone.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    "data: [DONE]\n\n"
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let ws = std::env::temp_dir().join(format!(
            "qa-preflight-gate-{}",
            crate::server::agent_service::uuid_like()
        ));
        std::fs::create_dir_all(&ws).unwrap();
        let mut state = crate::server::agent_service::tests::test_state(&ws, addr);
        state.provider_name = "subapi".into();
        state.provider_url = format!("http://{addr}/v1");
        state.provider_routes.insert(
            "subapi".into(),
            crate::server::agent_service::AgentProviderRoute {
                responses: true,
                messages: false,
                gemini: false,
                messages_capabilities: Default::default(),
                url: format!("http://{addr}/v1"),
                api_key: "k".into(),
                models: std::collections::HashMap::from([(
                    "gpt-6.3-astra".into(),
                    "gpt-6.3-astra".into(),
                )]),
                max_output_tokens: Default::default(),
                context_windows: Default::default(),
                long_context_thresholds: Default::default(),
                model_costs: Default::default(),
            },
        );
        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "preflight-bomb",
            model: "gpt-6.3-astra",
            turn: 1,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 272_000,
        };
        assert_eq!(
            preflight_request_token_ceiling(&session),
            258_400,
            "gpt-6.3-astra ceiling must stay strictly below 272k 2x pricing cliff"
        );
        let libs = Libraries::new();
        let mut window = Window {
            pinned_system_prompt: Some(pinned_system_prompt(&session, &libs)),
            ..Default::default()
        };
        // Simulate a 700k+ token bomb (~2.1M ASCII chars) that bypassed earlier layers.
        window.context_doc.begin_turn(1, "A".repeat(2_100_000));

        let err = match call_model(&session, &mut window, &libs, 1).await {
            Err(err) => err,
            Ok(_) => panic!("700k+ token bomb must be blocked locally before HTTP send"),
        };
        let msg = format!("{err:#}");
        assert!(msg.contains("PREFLIGHT_CONTEXT_LENGTH_EXCEEDED"), "{msg}");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "upstream HTTP endpoint must receive ZERO requests when preflight gate trips"
        );
        server.abort();
        let _ = std::fs::remove_dir_all(&ws);
    }
}
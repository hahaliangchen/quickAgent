//! Incremental assembly of an OpenAI Chat Completions or Responses response,
//! and the Responses form of a Chat Completions request.
//!
//! The accumulator is transport-only: it never emits events or applies tool
//! calls. Worker and Organizer each consume its deltas through their own
//! output channels and act only on the completed message.
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value, json};

/// Where an assistant message keeps the reasoning items a Responses provider
/// returned with it, so the next request can hand them back.
pub const REASONING_ITEMS: &str = "_reasoning_items";

/// Thinking text with the provider signature a Messages route replays. It is
/// transport replay data, never part of the conversation the model reads.
pub const THINKING_BLOCKS: &str = "_thinking_blocks";

/// Raw Gemini `model` parts (including `thoughtSignature`) replayed verbatim on
/// the next native `google-gemini` request so multi-turn tool calls keep valid signatures.
pub const GEMINI_PARTS: &str = "_gemini_parts";

/// Parsed response submission under the single-shell `run_js` protocol.
///
/// - `Run`: executable JavaScript statements extracted from a `run_js({ code })` tool call.
/// - `Reply`: plain assistant Markdown reply emitted without calling `run_js`.
/// - `Rejected`: protocol or truncation error fed back to the model for retry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunSubmission {
    Run { source: String },
    Reply { markdown: String },
    Rejected { code: &'static str, message: String },
}

/// The event kinds of an Anthropic Messages stream that carry the answer.
const MESSAGES_EVENTS: [&str; 6] = [
    "message_start",
    "content_block_start",
    "content_block_delta",
    "content_block_stop",
    "message_delta",
    "message_stop",
];

/// The text of a Chat Completions content value: a string, the text parts of
/// an array, or the JSON of anything else.
fn plain(content: &Value) -> String {
    match content {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
        other => other.to_string(),
    }
}

/// The same request on the Responses API, the way Codex talks to its models.
/// Responses caches the stable developer prefix on Codex routes. Keep the
/// required top-level instructions short; legacy gateways can opt out without
/// changing model IDs, history, or the cache key.
/// Assistant reasoning items precede the calls that they produced.
pub fn responses_request(chat: &Value) -> Value {
    let legacy = std::env::var("QUICKAGENT_RESPONSES_LEGACY_INSTRUCTIONS").as_deref() == Ok("1");
    responses_body(chat, legacy)
}

fn responses_body(chat: &Value, legacy: bool) -> Value {
    let named = |message: &Value, text: String| match message["name"].as_str().filter(|name| !name.is_empty()) {
        Some(name) => format!("[{name}]\n{text}"),
        None => text,
    };
    let mut instructions = None;
    let mut input = Vec::new();
    for message in chat["messages"].as_array().into_iter().flatten() {
        match message["role"].as_str().unwrap_or("") {
            "system" | "developer" => {
                let text = named(message, plain(&message["content"]));
                if legacy && instructions.is_none() && input.is_empty() {
                    instructions = Some(text);
                } else {
                    input.push(json!({"type":"message","role":"developer","content":[{"type":"input_text","text":text}]}));
                }
            }
            "user" => {
                let parts = match &message["content"] {
                    Value::Array(items) => {
                        let mut parts = message["name"].as_str().filter(|name| !name.is_empty())
                            .map(|name| json!({"type":"input_text","text":format!("[{name}]")})).into_iter().collect::<Vec<_>>();
                        for part in items {
                            parts.push(match part["type"].as_str() {
                                Some("text") => json!({"type":"input_text","text":part["text"]}),
                                Some("image_url") => {
                                    let image = &part["image_url"];
                                    let mut input_image = json!({"type":"input_image","image_url":image.get("url").unwrap_or(image)});
                                    if let Some(detail) = image.get("detail") {
                                        input_image["detail"] = detail.clone();
                                    }
                                    input_image
                                }
                                _ => json!({"type":"input_text","text":part.to_string()}),
                            });
                        }
                        parts
                    }
                    other => vec![json!({"type":"input_text","text":named(message, plain(other))})],
                };
                input.push(json!({"type":"message","role":"user","content":parts}));
            }
            "assistant" => {
                input.extend(message[REASONING_ITEMS].as_array().into_iter().flatten().cloned());
                let text = plain(&message["content"]);
                if !text.is_empty() {
                    input.push(json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}));
                }
                for call in message["tool_calls"].as_array().into_iter().flatten() {
                    input.push(json!({"type":"function_call","call_id":call["id"],"name":call["function"]["name"],"arguments":call["function"]["arguments"]}));
                }
            }
            "tool" => input.push(json!({"type":"function_call_output","call_id":message["tool_call_id"],"output":plain(&message["content"])})),
            _ => {}
        }
    }
    let tools = chat["tools"].as_array().into_iter().flatten().map(|tool| {
        let function = &tool["function"];
        json!({"type":"function","name":function["name"],"description":function["description"],"parameters":function["parameters"],"strict":false})
    }).collect::<Vec<_>>();
    let mut body = json!({"model":chat["model"],"input":input,"stream":true,"store":false,
        "include":["reasoning.encrypted_content"]});
    if chat.get("tools").is_some() || chat.get("parallel_tool_calls").is_some() {
        body["parallel_tool_calls"] = chat.get("parallel_tool_calls").cloned().unwrap_or(json!(false));
    }
    if !legacy && body["input"][0]["role"] == "developer" {
        body["instructions"] = json!("Follow the developer instructions.");
    } else if let Some(text) = instructions {
        body["instructions"] = json!(text);
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        body["tool_choice"] = json!("auto");
    }
    let mut reasoning = json!({"summary":"auto"});
    if let Some(effort) = chat.get("reasoning_effort").filter(|effort| !effort.is_null()) {
        reasoning["effort"] = effort.clone();
    }
    body["reasoning"] = reasoning;
    if let Some(key) = chat.get("prompt_cache_key").filter(|key| !key.is_null()) {
        body["prompt_cache_key"] = key.clone();
    }
    if let Some(tier) = chat.get("service_tier").filter(|tier| !tier.is_null()) {
        body["service_tier"] = tier.clone();
    }
    body
}

/// Some Chat Completions templates accept system instructions only in the prefix.
/// This changes the wire projection, never the durable conversation order.
#[cfg(test)]
pub fn prefix_system_messages(messages: Vec<Value>) -> Vec<Value> {
    let mut system = Vec::new();
    let mut conversation = Vec::new();
    for message in messages {
        if message["role"] == "system" {
            system.push(message["content"].clone());
        } else {
            conversation.push(message);
        }
    }
    if system.is_empty() {
        return conversation;
    }
    let content = if system.iter().all(Value::is_string) {
        json!(
            system
                .iter()
                .map(|c| c.as_str().unwrap())
                .collect::<Vec<_>>()
                .join("\n\n")
        )
    } else {
        json!(system.into_iter().flat_map(|c|match c {Value::Array(a)=>a,other=>vec![json!({"type":"text","text":other.as_str().map(str::to_owned).unwrap_or_else(||other.to_string())})]}).collect::<Vec<_>>())
    };
    conversation.insert(0, json!({"role":"system","content":content}));
    conversation
}

/// The Chat Completions finish reason a Messages stop reason corresponds to.
fn messages_finish(reason: &str) -> &'static str {
    match reason {
        "tool_use" => "tool_calls",
        "max_tokens" => "length",
        _ => "stop",
    }
}

#[derive(Debug)]
pub struct StreamError {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for StreamError {}

fn fail<T>(code: &'static str, message: impl Into<String>) -> anyhow::Result<T> {
    Err(anyhow::Error::new(StreamError {
        code,
        message: message.into(),
    }))
}

pub fn stream_error_code(error: &anyhow::Error) -> Option<&'static str> {
    error.downcast_ref::<StreamError>().map(|error| error.code)
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Bytes received for one response, SSE framing included.
    pub max_total_bytes: usize,
    /// One unterminated SSE line, or the whole body of a plain JSON response.
    pub max_line_bytes: usize,
    /// Accumulated arguments of one tool call.
    pub max_tool_argument_bytes: usize,
    /// Reasoning text is counted either way; only the Worker transcript keeps it.
    pub retain_reasoning: bool,
}

impl Limits {
    pub const WORKER: Limits = Limits {
        max_total_bytes: 64 * 1024 * 1024,
        max_line_bytes: 16 * 1024 * 1024,
        max_tool_argument_bytes: 512 * 1024,
        retain_reasoning: true,
    };
}

/// Detect runaway autoregressive repetition loops in streaming model output
/// (e.g. `"啊啊啊啊..."` in text or repeated code lines in `run_js` arguments).
/// Returns `Some((period_bytes, repeat_count))` only when the trailing window
/// contains at least 2,560 contiguous bytes AND >= 10 verbatim back-to-back
/// copies of the same 1..=512 byte pattern — zero false positives on real code.
fn detect_repetition_loop(buf: &str) -> Option<(usize, usize)> {
    const MIN_LEN: usize = 4096;
    const WINDOW: usize = 4096;
    const MIN_COVER: usize = 2560;
    const MIN_REPEATS: usize = 10;
    const MAX_PERIOD: usize = 512;

    let bytes = buf.as_bytes();
    if bytes.len() < MIN_LEN {
        return None;
    }
    let tail = &bytes[bytes.len() - WINDOW..];
    let w = tail.len();
    for period in 1..=MAX_PERIOD {
        if period * MIN_REPEATS > w {
            break;
        }
        let mut matched = 0usize;
        while matched + period < w && tail[w - 1 - matched] == tail[w - 1 - matched - period] {
            matched += 1;
        }
        let cover = matched + period;
        let repeats = cover / period;
        if cover >= MIN_COVER && repeats >= MIN_REPEATS {
            return Some((period, repeats));
        }
    }
    None
}

fn check_tool_arguments(entry: &mut PartialTool, limit: usize) -> anyhow::Result<()> {
    if entry.arguments.len() > limit {
        return fail(
            "ARGUMENTS_TOO_LARGE",
            format!("tool call arguments exceeded {limit} bytes"),
        );
    }
    if entry.arguments.len() >= entry.last_loop_check + 1024 {
        entry.last_loop_check = entry.arguments.len();
        if let Some((period, repeats)) = detect_repetition_loop(&entry.arguments) {
            return fail(
                "REPETITION_LOOP",
                format!(
                    "model entered a runaway repetition loop in `{}` arguments (period={period} bytes, repeated {repeats}x at {} bytes)",
                    if entry.name.is_empty() { "tool" } else { &entry.name },
                    entry.arguments.len()
                ),
            );
        }
    }
    Ok(())
}

/// Text produced by one `push`, in arrival order per channel.
#[derive(Debug, Default)]
pub struct Delta {
    pub text: String,
    pub reasoning: String,
    pub tool_call: bool,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.reasoning.is_empty() && !self.tool_call
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Unknown,
    Sse,
    Json,
}

#[derive(Default)]
struct PartialTool {
    id: String,
    name: String,
    arguments: String,
    last_loop_check: usize,
}

/// What one block of a Messages stream carries, so a delta knows its kind.
#[derive(Clone, Copy, PartialEq)]
enum BlockKind {
    Text,
    Thinking,
    ToolUse,
    Other,
}

/// Cumulative Messages usage; the provider reports cached input apart from the
/// prompt it read, so both are kept.
#[derive(Clone, Copy, Default)]
struct CacheUsage {
    input: u64,
    output: u64,
    read: u64,
    written: u64,
}

impl CacheUsage {
    /// The same usage in Chat Completions shape. A prompt is what the provider
    /// read: the uncached input plus what it took from or wrote to its cache.
    fn value(&self) -> Value {
        json!({
            "input_tokens": self.input,
            "output_tokens": self.output,
            "cache_read_input_tokens": self.read,
            "cache_creation_input_tokens": self.written,
            "prompt_tokens": self.input + self.read + self.written,
            "completion_tokens": self.output,
            "total_tokens": self.input + self.output + self.read + self.written,
            "prompt_tokens_details": {"cached_tokens": self.read},
        })
    }
}

pub struct Completed {
    pub message: Value,
    pub stats: Value,
    /// The provider signalled the end of the response (`[DONE]`, a
    /// `finish_reason`, or a complete JSON body). A bare EOF is not a terminal.
    pub terminated: bool,
}

pub struct ChatStream {
    limits: Limits,
    started: Instant,
    format: Format,
    pending: Vec<u8>,
    body: Vec<u8>,
    data: Option<String>,
    event_name: String,
    text: String,
    text_loop_check: usize,
    reasoning: String,
    reasoning_chars: usize,
    tools: BTreeMap<usize, PartialTool>,
    /// Reasoning items of a Responses stream, handed back on the next request.
    items: Vec<Value>,
    /// Text of completed Responses message items, used when no delta carried it.
    item_text: String,
    /// Kind of each Messages content block, by block index.
    blocks: BTreeMap<usize, BlockKind>,
    /// Thinking text and signature per Messages block, replayed on the next request.
    thinking: BTreeMap<usize, (String, String)>,
    /// Raw native Gemini parts (with `thoughtSignature`), replayed on the next request.
    gemini_parts: Vec<Value>,
    /// Tool blocks whose input arrives as `input_json_delta` fragments.
    streamed_input: BTreeSet<usize>,
    /// Cumulative Messages usage, including the cached input it reports.
    cache: CacheUsage,
    usage: Value,
    finish_reason: Value,
    received_done: bool,
    received_bytes: usize,
    chunks: usize,
    data_events: usize,
    keepalives: usize,
    first_chunk_ms: Option<u64>,
    first_delta_ms: Option<u64>,
    first_tool_delta_ms: Option<u64>,
}

impl ChatStream {
    /// `started` is the request start, so every recorded time shares one origin.
    pub fn new(limits: Limits, started: Instant) -> Self {
        Self {
            limits,
            started,
            format: Format::Unknown,
            pending: Vec::new(),
            body: Vec::new(),
            data: None,
            event_name: String::new(),
            text: String::new(),
            text_loop_check: 0,
            reasoning: String::new(),
            reasoning_chars: 0,
            tools: BTreeMap::new(),
            items: Vec::new(),
            item_text: String::new(),
            blocks: BTreeMap::new(),
            thinking: BTreeMap::new(),
            gemini_parts: Vec::new(),
            streamed_input: BTreeSet::new(),
            cache: CacheUsage::default(),
            usage: Value::Null,
            finish_reason: Value::Null,
            received_done: false,
            received_bytes: 0,
            chunks: 0,
            data_events: 0,
            keepalives: 0,
            first_chunk_ms: None,
            first_delta_ms: None,
            first_tool_delta_ms: None,
        }
    }

    fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    pub fn received_done(&self) -> bool {
        self.received_done
    }

    pub fn push(&mut self, chunk: &[u8]) -> anyhow::Result<Delta> {
        let mut delta = Delta::default();
        if chunk.is_empty() {
            return Ok(delta);
        }
        self.chunks += 1;
        if self.first_chunk_ms.is_none() {
            self.first_chunk_ms = Some(self.elapsed_ms());
        }
        self.received_bytes += chunk.len();
        if self.received_bytes > self.limits.max_total_bytes {
            return fail(
                "RESPONSE_TOO_LARGE",
                format!(
                    "model response exceeded {} bytes",
                    self.limits.max_total_bytes
                ),
            );
        }
        if self.format == Format::Unknown {
            match chunk.iter().find(|byte| !byte.is_ascii_whitespace()) {
                Some(b'{') => self.format = Format::Json,
                Some(_) => self.format = Format::Sse,
                None => {}
            }
        }
        if self.format == Format::Json {
            self.body.extend_from_slice(chunk);
            if self.body.len() > self.limits.max_line_bytes {
                return fail(
                    "RESPONSE_TOO_LARGE",
                    format!(
                        "JSON model response exceeded {} bytes",
                        self.limits.max_line_bytes
                    ),
                );
            }
            return Ok(delta);
        }
        self.pending.extend_from_slice(chunk);
        let mut consumed = 0;
        while let Some(offset) = self.pending[consumed..]
            .iter()
            .position(|byte| *byte == b'\n')
        {
            let end = consumed + offset;
            let line = self.pending[consumed..end].to_vec();
            consumed = end + 1;
            self.line(&line, &mut delta)?;
        }
        self.pending.drain(..consumed);
        if self.pending.len() > self.limits.max_line_bytes {
            return fail(
                "LINE_TOO_LARGE",
                format!("an SSE line exceeded {} bytes", self.limits.max_line_bytes),
            );
        }
        Ok(delta)
    }

    fn line(&mut self, line: &[u8], delta: &mut Delta) -> anyhow::Result<()> {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        // A complete line never splits a UTF-8 sequence, so decoding is exact.
        let Ok(line) = std::str::from_utf8(line) else {
            return fail("INVALID_UTF8", "model stream contained invalid UTF-8");
        };
        if line.is_empty() {
            return self.dispatch(delta);
        }
        if line.starts_with(':') {
            self.keepalives += 1;
            return Ok(());
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => {
                // Some providers omit the blank separator between events.
                let previous_complete = self.data.as_deref().is_some_and(|data| {
                    data == "[DONE]" || serde_json::from_str::<serde::de::IgnoredAny>(data).is_ok()
                });
                if previous_complete {
                    self.dispatch(delta)?;
                }
                match self.data.as_mut() {
                    Some(data) => {
                        data.push('\n');
                        data.push_str(value);
                    }
                    None => self.data = Some(value.to_owned()),
                }
            }
            "event" => self.event_name = value.to_owned(),
            _ => {}
        }
        Ok(())
    }

    fn dispatch(&mut self, delta: &mut Delta) -> anyhow::Result<()> {
        let event_name = std::mem::take(&mut self.event_name);
        let Some(data) = self.data.take() else {
            return Ok(());
        };
        if data.trim().is_empty() {
            return Ok(());
        }
        self.data_events += 1;
        if data.trim() == "[DONE]" {
            self.received_done = true;
            return Ok(());
        }
        if self.received_done {
            return Ok(());
        }
        let event: Value = match serde_json::from_str(&data) {
            Ok(event) => event,
            Err(error) => {
                return fail(
                    "MALFORMED_EVENT",
                    format!("model stream event is not JSON: {error}"),
                );
            }
        };
        if let Some(error) = event.get("error").filter(|error| !error.is_null()) {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| error.to_string());
            return fail("UPSTREAM_ERROR", message);
        }
        if event_name == "error" {
            return fail("UPSTREAM_ERROR", data);
        }
        // A Responses stream names each event's kind in its data.
        if let Some(kind) = event.get("type").and_then(Value::as_str) {
            if kind == "error" {
                let message = event["message"].as_str().map(str::to_owned).unwrap_or_else(|| event.to_string());
                return fail("UPSTREAM_ERROR", message);
            }
            if MESSAGES_EVENTS.contains(&kind) {
                return self.messages_event(kind, &event, delta);
            }
            if kind.starts_with("response.") {
                return self.response_event(kind, &event, delta);
            }
        }
        // Native Google Gemini `streamGenerateContent?alt=sse` chunks carry `candidates`
        // and/or `usageMetadata` without OpenAI `choices`.
        if event.get("choices").is_none()
            && (event.get("candidates").is_some() || event.get("usageMetadata").is_some())
        {
            return self.gemini_event(&event, delta);
        }
        if let Some(usage) = event.get("usage").filter(|usage| !usage.is_null()) {
            self.usage = usage.clone();
        }
        if let Some(reason) = event
            .pointer("/choices/0/finish_reason")
            .filter(|reason| !reason.is_null())
        {
            self.finish_reason = reason.clone();
        }
        let Some(choice_delta) = event.pointer("/choices/0/delta") else {
            return Ok(());
        };
        let mut model_delta = false;
        if let Some(piece) = choice_delta
            .get("content")
            .and_then(Value::as_str)
            .filter(|piece| !piece.is_empty())
        {
            self.push_text(piece, delta)?;
            model_delta = true;
        }
        let reasoning = choice_delta
            .get("reasoning_content")
            .and_then(Value::as_str)
            .or_else(|| choice_delta.get("reasoning").and_then(Value::as_str))
            .filter(|piece| !piece.is_empty());
        if let Some(piece) = reasoning {
            self.reasoning_chars += piece.chars().count();
            if self.limits.retain_reasoning {
                self.reasoning.push_str(piece);
            }
            delta.reasoning.push_str(piece);
            model_delta = true;
        }
        for call in choice_delta
            .get("tool_calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let entry = self.tools.entry(index).or_default();
            let mut grew = false;
            if let Some(id) = call
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
            {
                if entry.id != id {
                    entry.id = id.to_owned();
                    grew = true;
                }
            }
            if let Some(function) = call.get("function") {
                if let Some(name) = function
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                {
                    // Some providers repeat the full name on every fragment.
                    if entry.name != name {
                        entry.name.push_str(name);
                        grew = true;
                    }
                }
                if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                    entry.arguments.push_str(arguments);
                    grew |= !arguments.is_empty();
                    check_tool_arguments(entry, self.limits.max_tool_argument_bytes)?;
                }
            }
            delta.tool_call |= grew;
            model_delta |= grew;
            if grew && self.first_tool_delta_ms.is_none() {
                self.first_tool_delta_ms = Some(self.elapsed_ms());
            }
        }
        if model_delta && self.first_delta_ms.is_none() {
            self.first_delta_ms = Some(self.elapsed_ms());
        }
        Ok(())
    }

    fn response_event(&mut self, kind: &str, event: &Value, delta: &mut Delta) -> anyhow::Result<()> {
        let index = event["output_index"].as_u64().unwrap_or(0) as usize;
        let piece = event["delta"].as_str().filter(|piece| !piece.is_empty());
        let mut model_delta = false;
        match kind {
            "response.output_text.delta" => if let Some(piece) = piece {
                self.push_text(piece, delta)?;
                model_delta = true;
            },
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => if let Some(piece) = piece {
                self.reasoning_chars += piece.chars().count();
                if self.limits.retain_reasoning {
                    self.reasoning.push_str(piece);
                }
                delta.reasoning.push_str(piece);
                model_delta = true;
            },
            // Parts of a summary are paragraphs, in the stream as in the final message.
            "response.reasoning_summary_part.added" if self.reasoning_chars > 0 => {
                if self.limits.retain_reasoning {
                    self.reasoning.push_str("\n\n");
                }
                delta.reasoning.push_str("\n\n");
            }
            "response.function_call_arguments.delta" => if let Some(piece) = piece {
                let limit = self.limits.max_tool_argument_bytes;
                let entry = self.tools.entry(index).or_default();
                entry.arguments.push_str(piece);
                check_tool_arguments(entry, limit)?;
                self.tool_delta(delta);
                model_delta = true;
            },
            "response.output_item.added" | "response.output_item.done" => {
                model_delta |= self.output_item(index, &event["item"], kind == "response.output_item.done", delta)?;
            }
            "response.completed" | "response.incomplete" | "response.failed" => {
                let response = &event["response"];
                if let Some(usage) = response.get("usage").filter(|usage| !usage.is_null()) {
                    self.usage = usage.clone();
                }
                if kind == "response.failed" {
                    let error = &response["error"];
                    return fail("UPSTREAM_ERROR", error["message"].as_str().map(str::to_owned).unwrap_or_else(|| error.to_string()));
                }
                // A response that streamed no items still lists them.
                if self.text.is_empty() && self.item_text.is_empty() && self.tools.is_empty() && self.items.is_empty() {
                    for (index, item) in response["output"].as_array().into_iter().flatten().enumerate() {
                        self.output_item(index, item, true, delta)?;
                    }
                }
                self.finish_reason = json!(self.response_finish(response));
                self.received_done = true;
            }
            _ => {}
        }
        if model_delta && self.first_delta_ms.is_none() {
            self.first_delta_ms = Some(self.elapsed_ms());
        }
        Ok(())
    }

    /// One output item of a Responses stream: a function call, a reasoning
    /// item kept for the next request, or a message whose text may also have
    /// arrived in deltas. True when it is generation progress.
    fn output_item(&mut self, index: usize, item: &Value, done: bool, delta: &mut Delta) -> anyhow::Result<bool> {
        match item["type"].as_str() {
            Some("function_call") => {
                let limit = self.limits.max_tool_argument_bytes;
                let entry = self.tools.entry(index).or_default();
                if let Some(id) = item["call_id"].as_str().filter(|id| !id.is_empty()) {
                    entry.id = id.to_owned();
                }
                if let Some(name) = item["name"].as_str().filter(|name| !name.is_empty()) {
                    entry.name = name.to_owned();
                }
                if let Some(arguments) = item["arguments"].as_str().filter(|_| done) {
                    entry.arguments = arguments.to_owned();
                }
                check_tool_arguments(entry, limit)?;
                self.tool_delta(delta);
                Ok(true)
            }
            Some("reasoning") if done => {
                self.items.push(item.clone());
                Ok(false)
            }
            Some("message") if done => {
                for part in item["content"].as_array().into_iter().flatten() {
                    if let Some(text) = part["text"].as_str() {
                        self.item_text.push_str(text);
                    }
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    fn tool_delta(&mut self, delta: &mut Delta) {
        delta.tool_call = true;
        if self.first_tool_delta_ms.is_none() {
            self.first_tool_delta_ms = Some(self.elapsed_ms());
        }
    }

    /// The Chat Completions finish reason a Responses result corresponds to.
    fn response_finish(&self, response: &Value) -> &'static str {
        match response["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => "length",
            Some("content_filter") => "content_filter",
            _ if self.tools.is_empty() => "stop",
            _ => "tool_calls",
        }
    }

    /// One event of an Anthropic Messages stream. The answer arrives as content
    /// blocks: text, thinking with the signature that replays it, and tool input
    /// fragments, with usage reported at the start and as it grows.
    fn messages_event(&mut self, kind: &str, event: &Value, delta: &mut Delta) -> anyhow::Result<()> {
        let block = event["index"].as_u64().unwrap_or(0) as usize;
        let mut model_delta = false;
        match kind {
            "message_start" => {
                if let Some(usage) = event["message"].get("usage").filter(|usage| !usage.is_null()) {
                    self.absorb_usage(usage)?;
                }
            }
            "content_block_start" => {
                let native = &event["content_block"];
                let kind = match native["type"].as_str() {
                    Some("text") => BlockKind::Text,
                    Some("thinking" | "redacted_thinking") => BlockKind::Thinking,
                    Some("tool_use") => BlockKind::ToolUse,
                    _ => BlockKind::Other,
                };
                self.blocks.insert(block, kind);
                match kind {
                    BlockKind::Text => {
                        if let Some(piece) = native["text"].as_str().filter(|piece| !piece.is_empty()) {
                            self.push_text(piece, delta)?;
                            model_delta = true;
                        }
                    }
                    BlockKind::Thinking => {
                        if let Some(signature) = native["signature"].as_str().filter(|signature| !signature.is_empty()) {
                            self.thinking.entry(block).or_default().1.push_str(signature);
                        }
                    }
                    BlockKind::ToolUse => {
                        let limit = self.limits.max_tool_argument_bytes;
                        let tool = self.tools.entry(block).or_default();
                        tool.id = native["id"].as_str().unwrap_or_default().to_owned();
                        tool.name = native["name"].as_str().unwrap_or_default().to_owned();
                        // A non-streaming provider sends the whole input here.
                        if let Some(input) = native.get("input").filter(|input| input.as_object().is_some_and(|object| !object.is_empty())) {
                            tool.arguments = input.to_string();
                            if tool.arguments.len() > limit {
                                return fail("ARGUMENTS_TOO_LARGE", format!("tool call arguments exceeded {limit} bytes"));
                            }
                        }
                        self.tool_delta(delta);
                        model_delta = true;
                    }
                    BlockKind::Other => {}
                }
            }
            "content_block_delta" => {
                let piece = &event["delta"];
                match piece["type"].as_str() {
                    Some("text_delta") => {
                        if let Some(text) = piece["text"].as_str().filter(|text| !text.is_empty()) {
                            self.push_text(text, delta)?;
                            model_delta = true;
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(text) = piece["thinking"].as_str().filter(|text| !text.is_empty()) {
                            self.reasoning_chars += text.chars().count();
                            if self.limits.retain_reasoning {
                                self.reasoning.push_str(text);
                                self.thinking.entry(block).or_default().0.push_str(text);
                            }
                            delta.reasoning.push_str(text);
                            model_delta = true;
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(signature) = piece["signature"].as_str().filter(|signature| !signature.is_empty()) {
                            self.thinking.entry(block).or_default().1.push_str(signature);
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(fragment) = piece["partial_json"].as_str().filter(|fragment| !fragment.is_empty()) {
                            let limit = self.limits.max_tool_argument_bytes;
                            if self.streamed_input.insert(block) {
                                // Fragments are the whole input, not a continuation of a start block.
                                self.tools.entry(block).or_default().arguments.clear();
                            }
                            let tool = self.tools.entry(block).or_default();
                            tool.arguments.push_str(fragment);
                            check_tool_arguments(tool, limit)?;
                            self.tool_delta(delta);
                            model_delta = true;
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.finish_reason = json!(messages_finish(reason));
                }
                if let Some(usage) = event.get("usage").filter(|usage| !usage.is_null()) {
                    self.absorb_usage(usage)?;
                }
            }
            "message_stop" => self.received_done = true,
            _ => {}
        }
        if model_delta && self.first_delta_ms.is_none() {
            self.first_delta_ms = Some(self.elapsed_ms());
        }
        Ok(())
    }

    /// Messages reports cumulative usage: the prompt and its cache reads at the
    /// start, output tokens as the answer grows. Both stay cumulative here.
    fn absorb_usage(&mut self, usage: &Value) -> anyhow::Result<()> {
        for (key, slot) in [
            ("input_tokens", &mut self.cache.input),
            ("output_tokens", &mut self.cache.output),
            ("cache_read_input_tokens", &mut self.cache.read),
            ("cache_creation_input_tokens", &mut self.cache.written),
        ] {
            match usage.get(key) {
                None | Some(Value::Null) => {}
                Some(value) => match value.as_u64() {
                    Some(value) => *slot = value,
                    None => return fail("MESSAGES_USAGE", format!("Messages usage has an invalid {key}")),
                },
            }
        }
        self.usage = self.cache.value();
        Ok(())
    }

    /// One chunk of a native Google Gemini `streamGenerateContent` stream (or full JSON body).
    fn gemini_event(&mut self, event: &Value, delta: &mut Delta) -> anyhow::Result<()> {
        let mut model_delta = false;
        if let Some(meta) = event.get("usageMetadata").filter(|v| !v.is_null()) {
            let prompt = meta.get("promptTokenCount").and_then(Value::as_u64).unwrap_or(0);
            let candidates = meta.get("candidatesTokenCount").and_then(Value::as_u64).unwrap_or(0);
            let thoughts = meta.get("thoughtsTokenCount").and_then(Value::as_u64).unwrap_or(0);
            let cached = meta
                .get("cachedContentTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let completion = candidates.saturating_add(thoughts);
            let total = meta
                .get("totalTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| prompt.saturating_add(completion));
            self.usage = json!({
                "prompt_tokens": prompt,
                "completion_tokens": completion,
                "total_tokens": total,
                "prompt_tokens_details": {"cached_tokens": cached},
                "completion_tokens_details": {"reasoning_tokens": thoughts},
            });
        }
        if let Some(candidate) = event.pointer("/candidates/0") {
            for part in candidate
                .pointer("/content/parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let is_thought = part.get("thought").and_then(Value::as_bool).unwrap_or(false);
                let has_sig = part.get("thoughtSignature").is_some()
                    || part.get("thought_signature").is_some();
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    // Merge adjacent plain text/thought chunks without signatures to keep
                    // `_gemini_parts` compact while preserving every signature verbatim.
                    let merged = if !has_sig
                        && part.get("functionCall").is_none()
                        && let Some(last) = self.gemini_parts.last_mut()
                        && last.get("thought").and_then(Value::as_bool).unwrap_or(false) == is_thought
                        && last.get("thoughtSignature").is_none()
                        && last.get("thought_signature").is_none()
                        && last.get("functionCall").is_none()
                        && let Some(prev) = last.get("text").and_then(Value::as_str)
                    {
                        let mut combined = String::with_capacity(prev.len() + text.len());
                        combined.push_str(prev);
                        combined.push_str(text);
                        last["text"] = json!(combined);
                        true
                    } else {
                        false
                    };
                    if !merged {
                        self.gemini_parts.push(part.clone());
                    }
                    if !text.is_empty() {
                        if is_thought {
                            self.reasoning_chars += text.chars().count();
                            if self.limits.retain_reasoning {
                                self.reasoning.push_str(text);
                            }
                            delta.reasoning.push_str(text);
                        } else {
                            self.push_text(text, delta)?;
                        }
                        model_delta = true;
                    }
                } else if let Some(fc) = part.get("functionCall") {
                    self.gemini_parts.push(part.clone());
                    let next_idx = self.tools.len();
                    let limit = self.limits.max_tool_argument_bytes;
                    let entry = self.tools.entry(next_idx).or_default();
                    entry.id = fc
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("gemini_call_{next_idx}"));
                    entry.name = fc
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    entry.arguments = fc
                        .get("args")
                        .map(|a| a.to_string())
                        .unwrap_or_else(|| "{}".to_owned());
                    check_tool_arguments(entry, limit)?;
                    self.tool_delta(delta);
                    model_delta = true;
                } else if has_sig {
                    self.gemini_parts.push(part.clone());
                }
            }
            if let Some(reason) = candidate
                .get("finishReason")
                .and_then(Value::as_str)
                .filter(|r| !r.is_empty())
            {
                let mapped = match reason {
                    "MAX_TOKENS" => "length",
                    "SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII" => {
                        "content_filter"
                    }
                    _ if !self.tools.is_empty() => "tool_calls",
                    _ => "stop",
                };
                self.finish_reason = json!(mapped);
                self.received_done = true;
            }
        }
        if model_delta && self.first_delta_ms.is_none() {
            self.first_delta_ms = Some(self.elapsed_ms());
        }
        Ok(())
    }

    /// The assistant message assembled so far, in Chat Completions form; a
    /// Responses provider's reasoning items ride along under REASONING_ITEMS.
    fn message(&self) -> Value {
        let mut tool_calls = Vec::new();
        for (index, tool) in &self.tools {
            if tool.name.is_empty() {
                continue;
            }
            let id = if tool.id.is_empty() {
                format!("call_{}_{index}", crate::server::agent_service::uuid_like())
            } else {
                tool.id.clone()
            };
            let arguments = if tool.arguments.is_empty() {
                "{}".to_owned()
            } else {
                tool.arguments.clone()
            };
            tool_calls.push(json!({"id":id,"type":"function","function":{"name":tool.name,"arguments":arguments}}));
        }
        let text = if self.text.is_empty() { &self.item_text } else { &self.text };
        let mut message = json!({"role":"assistant","content":if text.is_empty() {Value::Null} else {json!(text)}});
        let summary = || {
            self.items.iter().flat_map(|item| item["summary"].as_array().into_iter().flatten())
                .filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n\n")
        };
        let reasoning = if !self.reasoning.is_empty() {
            self.reasoning.clone()
        } else if self.limits.retain_reasoning {
            summary()
        } else {
            String::new()
        };
        if !reasoning.is_empty() {
            message["reasoning_content"] = json!(reasoning);
        }
        if !tool_calls.is_empty() {
            message["tool_calls"] = Value::Array(tool_calls);
        }
        if !self.items.is_empty() {
            message[REASONING_ITEMS] = json!(self.items);
        }
        // Thinking with its signature goes back on the next request, in order.
        let thinking = self
            .thinking
            .values()
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, signature)| {
                let mut block = json!({"thinking":text});
                if !signature.is_empty() {
                    block["signature"] = json!(signature);
                }
                block
            })
            .collect::<Vec<_>>();
        if !thinking.is_empty() {
            message[THINKING_BLOCKS] = json!(thinking);
        }
        if !self.gemini_parts.is_empty() {
            message[GEMINI_PARTS] = json!(self.gemini_parts);
        }
        message
    }

    fn format_name(&self) -> &'static str {
        match self.format {
            Format::Json => "json",
            Format::Sse => "sse",
            Format::Unknown => "empty",
        }
    }

    fn push_text(&mut self, piece: &str, delta: &mut Delta) -> anyhow::Result<()> {
        self.text.push_str(piece);
        delta.text.push_str(piece);
        if self.text.len() >= self.text_loop_check + 1024 {
            self.text_loop_check = self.text.len();
            if let Some((period, repeats)) = detect_repetition_loop(&self.text) {
                return fail(
                    "REPETITION_LOOP",
                    format!(
                        "model entered a runaway repetition loop in text output (period={period} bytes, repeated {repeats}x at {} bytes)",
                        self.text.len()
                    ),
                );
            }
        }
        Ok(())
    }

    pub fn tool_argument_bytes(&self) -> usize {
        self.tools.values().map(|tool| tool.arguments.len()).sum()
    }

    /// Progress metadata only: partial arguments may contain private source or secrets.
    pub fn tool_progress(&self) -> Value {
        self.tools.values().map(|tool| json!({
            "name": tool.name,
            "argument_bytes": tool.arguments.len()
        })).collect()
    }

    /// Statistics so far; also saved for a cancelled or timed-out request.
    pub fn stats(&self) -> Value {
        json!({"response_format":self.format_name(),"finish_reason":self.finish_reason,"received_done":self.received_done,
            "usage":self.usage,"received_bytes":self.received_bytes,"chunks":self.chunks,"data_events":self.data_events,
            "keepalives":self.keepalives,"first_chunk_ms":self.first_chunk_ms,"first_delta_ms":self.first_delta_ms,
            "first_tool_delta_ms":self.first_tool_delta_ms,"text_chars":self.text.chars().count(),
            "reasoning_chars":self.reasoning_chars,"tool_calls":self.tools.len(),"tool_argument_bytes":self.tool_argument_bytes()})
    }

    pub fn finish(mut self) -> anyhow::Result<Completed> {
        let complete_ms = self.elapsed_ms();
        match self.format {
            Format::Unknown => fail("INCOMPLETE_STREAM", "model response ended without any data"),
            Format::Json => {
                let body = std::mem::take(&mut self.body);
                let value: Value = match serde_json::from_slice(&body) {
                    Ok(value) => value,
                    Err(error) => {
                        return fail(
                            "INVALID_JSON_RESPONSE",
                            format!("model response is neither SSE nor complete JSON: {error}"),
                        );
                    }
                };
                if let Some(error) = value.get("error").filter(|error| !error.is_null()) {
                    let message = error
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| error.to_string());
                    return fail("UPSTREAM_ERROR", message);
                }
                // A complete Responses body lists its output items.
                if value["object"] == "response" || value["output"].is_array() {
                    let mut delta = Delta::default();
                    for (index, item) in value["output"].as_array().into_iter().flatten().enumerate() {
                        self.output_item(index, item, true, &mut delta)?;
                    }
                    self.usage = value.get("usage").cloned().unwrap_or(Value::Null);
                    self.finish_reason = json!(self.response_finish(&value));
                    let mut stats = self.stats();
                    stats["first_delta_ms"] = Value::Null;
                    stats["first_tool_delta_ms"] = Value::Null;
                    stats["response_complete_ms"] = json!(complete_ms);
                    return Ok(Completed { message: self.message(), stats, terminated: true });
                }
                // A complete Gemini generateContent JSON body carries `candidates`.
                if value.get("choices").is_none()
                    && (value.get("candidates").is_some() || value.get("usageMetadata").is_some())
                {
                    let mut delta = Delta::default();
                    self.gemini_event(&value, &mut delta)?;
                    let mut stats = self.stats();
                    stats["first_delta_ms"] = Value::Null;
                    stats["first_tool_delta_ms"] = Value::Null;
                    stats["response_complete_ms"] = json!(complete_ms);
                    return Ok(Completed {
                        message: self.message(),
                        stats,
                        terminated: true,
                    });
                }
                let Some(message) = value.pointer("/choices/0/message").cloned() else {
                    return fail("NO_MESSAGE", "model response has no choices[0].message");
                };
                self.usage = value.get("usage").cloned().unwrap_or(Value::Null);
                self.finish_reason = value
                    .pointer("/choices/0/finish_reason")
                    .cloned()
                    .unwrap_or(Value::Null);
                let mut stats = self.stats();
                stats["first_delta_ms"] = Value::Null;
                stats["first_tool_delta_ms"] = Value::Null;
                stats["tool_calls"] = json!(message["tool_calls"].as_array().map_or(0, Vec::len));
                stats["response_complete_ms"] = json!(complete_ms);
                Ok(Completed {
                    message,
                    stats,
                    terminated: true,
                })
            }
            Format::Sse => {
                let mut delta = Delta::default();
                if !self.pending.is_empty() {
                    let line = std::mem::take(&mut self.pending);
                    self.line(&line, &mut delta)?;
                }
                self.dispatch(&mut delta)?;
                let message = self.message();
                let terminated = self.received_done || !self.finish_reason.is_null();
                let mut stats = self.stats();
                stats["response_complete_ms"] = json!(complete_ms);
                Ok(Completed {
                    message,
                    stats,
                    terminated,
                })
            }
        }
    }
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    include!("parts/model_stream_tests.inc.rs");
}

pub struct ToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
}

pub fn tool_calls(assistant_message: &Value) -> Vec<ToolCall> {
    assistant_message
        .get("tool_calls")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let function = item.get("function")?;
            let name = function.get("name").and_then(|v| v.as_str())?.to_string();
            Some(ToolCall {
                call_id: item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                name,
                arguments: function
                    .get("arguments")
                    .and_then(|v| v.as_str())
                    .unwrap_or("{}")
                    .to_string(),
            })
        })
        .collect()
}

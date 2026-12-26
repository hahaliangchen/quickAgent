//! Core kernel DTOs, session grouping, blueprint KG parser, studio catalog, and plugins inventory.

use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

// ============================================================================
// Wire DTOs
// ============================================================================

#[derive(Deserialize)]
pub(super) struct TasksEnvelope {
    #[serde(default)]
    pub(super) tasks: Vec<TaskItem>,
}

#[derive(Deserialize)]
pub(super) struct ProjectsEnvelope {
    #[serde(default)]
    pub(super) projects: Vec<ProjectItem>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct EventsPage {
    #[serde(default)]
    pub metrics: Option<HistoryMetrics>,
    #[serde(default)]
    pub events: Vec<AgentEventItem>,
    #[serde(default)]
    pub reset: bool,
    #[serde(default)]
    pub high_water: Option<i64>,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub oldest_seq: Option<i64>,
}

#[derive(Deserialize)]
pub(super) struct EventsEnvelope {
    #[serde(default)]
    pub(super) events: Vec<AgentEventItem>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ServerInfo {
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub default_model: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ModelOption {
    pub provider_id: String,
    pub provider_name: String,
    pub model_id: String,
    pub reasoning_efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub fast_mode: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatGeneration {
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub fast: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SettingsSummary {
    pub orchestrator_provider: String,
    pub orchestrator_model: String,
    pub reasoning_effort: String,
    pub fast_mode: bool,
    pub models: Vec<ModelOption>,
}

impl SettingsSummary {
    pub fn find_model(&self, provider_id: &str, model_id: &str) -> Option<&ModelOption> {
        if model_id.is_empty() {
            return None;
        }
        self.models
            .iter()
            .find(|m| m.provider_id == provider_id && m.model_id == model_id)
            .or_else(|| self.models.iter().find(|m| m.model_id == model_id))
    }

    pub fn active_model(&self) -> Option<&ModelOption> {
        self.find_model(&self.orchestrator_provider, &self.orchestrator_model)
    }
}

#[derive(Clone, Debug, Deserialize, serde::Serialize)]
pub struct ProjectItem {
    pub path: String,
    pub title: String,
}

pub fn prompt_payload(
    prompt: &str, permission_mode: Option<&str>, content: Vec<Value>,
    generation: Option<&ChatGeneration>, request_id: &str,
) -> Value {
    let mut payload = json!({"prompt":prompt,"requestId":request_id});
    if let Some(generation) = generation {
        if !generation.model.is_empty() {
            payload["model"] = json!(generation.model);
            if !generation.provider.is_empty() {
                payload["provider"] = json!(generation.provider);
            }
            payload["reasoning_effort"] = json!(generation.effort);
        } else if !generation.effort.is_empty() {
            payload["reasoning_effort"] = json!(generation.effort);
        }
        payload["fast_mode"] = json!(generation.fast);
    }
    if let Some(mode) = permission_mode {
        payload["permission_mode"] = json!(mode);
    }
    if !content.is_empty() {
        payload["content"] = Value::Array(content);
    }
    payload
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize)]
pub struct TaskItem {
    pub task_id: String,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub prompt: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub model: String,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub fast_mode: bool,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub plugin_id: Option<String>,
    #[serde(default)]
    pub parent_task_id: Option<String>,
    #[serde(default)]
    pub awaiting_approval: bool,
    #[serde(default)]
    pub apps: Vec<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

pub fn workspace_basename(raw: &str) -> String {
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let normalized = stripped.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    trimmed
        .rsplit('/')
        .next()
        .filter(|seg| !seg.is_empty())
        .unwrap_or(raw)
        .to_owned()
}

/// 1:1 port of `compactRelativeTime` from `frontend/src/sidebarModel.ts`.
pub fn compact_relative_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let ms = if ts < 1_000_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let diff_sec = ((now_ms - ms) / 1000).max(0);
    if diff_sec < 60 {
        return "刚刚".to_owned();
    }
    let mins = diff_sec / 60;
    if mins < 60 {
        return format!("{mins}m");
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    let days = hours / 24;
    if days == 1 {
        return "昨天".to_owned();
    }
    if days < 7 {
        return format!("{days}d");
    }
    format!("{days}d")
}

impl TaskItem {
    pub fn display_title(&self) -> String {
        if let Some(t) = self.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return t.to_owned();
        }
        let first_line = self.prompt.lines().next().unwrap_or("").trim();
        if !first_line.is_empty() {
            return first_line.chars().take(60).collect();
        }
        "新会话".to_owned()
    }

    pub fn is_chat(&self) -> bool {
        self.plugin_id.as_deref().is_some_and(|s| !s.is_empty())
            || self.kind.as_deref() == Some("chat")
    }

    pub fn is_running(&self) -> bool {
        matches!(self.status.as_str(), "running" | "cancelling")
    }

    pub fn short_model(&self) -> String {
        let m = self.model.trim();
        if m.is_empty() {
            return String::new();
        }
        m.rsplit('/').next().unwrap_or(m).to_owned()
    }

    pub fn sub_status(&self) -> &'static str {
        if self.awaiting_approval {
            return "待确认";
        }
        match self.status.as_str() {
            "running" | "cancelling" => "进行中",
            "completed" => "已完成",
            "failed" => "失败",
            "interrupted" => "已中断",
            "cancelled" => "已取消",
            "max_steps" => "达步数上限",
            "draft" => "草稿",
            _ => "已完成",
        }
    }

    pub fn relative_time(&self) -> String {
        let ts = if self.updated_at > 0 {
            self.updated_at
        } else {
            self.created_at
        };
        compact_relative_time(ts)
    }

    #[allow(dead_code)]
    pub fn workspace_name(&self) -> String {
        self.workspace
            .as_deref()
            .map(workspace_basename)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "通用对话".to_owned())
    }
}

#[derive(Clone, Debug)]
pub struct ProjectGroup {
    pub path: String,
    pub title: String,
    pub tasks: Vec<TaskItem>,
}

/// 1:1 port of `visibleTasks` + `projectGroups` from `frontend/src/sidebarModel.ts`.
pub fn filter_and_sort_tasks(tasks: &[TaskItem], query: &str, archived: bool) -> Vec<TaskItem> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<TaskItem> = tasks
        .iter()
        .filter(|t| {
            t.archived == archived
                && t.parent_task_id.is_none()
                && !t.display_title().starts_with("[观察者]")
                && (!t.prompt.trim().is_empty() || t.is_running())
                && (q.is_empty() || t.display_title().to_lowercase().contains(&q))
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.task_id.cmp(&b.task_id))
    });
    out
}

pub fn group_projects(
    projects: &[ProjectItem],
    tasks: &[TaskItem],
    default_workspace: &str,
) -> (Vec<ProjectGroup>, Vec<TaskItem>) {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut unique: Vec<(&ProjectItem, String)> = Vec::new();
    for p in projects {
        let key = normalize_workspace_key(&p.path);
        if seen.insert(key.clone()) {
            unique.push((p, key));
        }
    }
    let groups: Vec<ProjectGroup> = unique
        .iter()
        .map(|(p, key)| {
            let group_tasks = tasks
                .iter()
                .filter(|t| {
                    !t.is_chat()
                        && normalize_workspace_key(
                            t.workspace.as_deref().unwrap_or(default_workspace),
                        ) == *key
                })
                .cloned()
                .collect();
            ProjectGroup {
                path: p.path.clone(),
                title: p.title.clone(),
                tasks: group_tasks,
            }
        })
        .collect();
    let ungrouped: Vec<TaskItem> = tasks
        .iter()
        .filter(|t| {
            !t.is_chat()
                && !seen.contains(&normalize_workspace_key(
                    t.workspace.as_deref().unwrap_or(default_workspace),
                ))
        })
        .cloned()
        .collect();
    (groups, ungrouped)
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct FileChangeEntry {
    pub path: String,
    pub added: usize,
    pub deleted: usize,
    pub reverted: bool,
}

#[derive(Clone, Debug)]
pub struct TurnChangeSummary {
    pub turn: usize,
    pub files: Vec<FileChangeEntry>,
    pub undo_available: bool,
}

pub fn show_finished_task_changes(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "cancelled" | "interrupted" | "max_steps")
}

pub fn recorded_change_is_visible(path: &str) -> bool {
    // Historical events predate server-side filtering of generated paths.
    !path.is_empty() && !path.split(['/', '\\']).any(|part| {
        matches!(part, ".git" | ".codex-workspace-mcp" | "node_modules" | "target" | "dist" | "build" | ".venv" | "__pycache__")
    })
}

/// Extract per-turn file change summaries from task events.
pub fn extract_turn_changes(events: &[AgentEventItem]) -> Vec<TurnChangeSummary> {
    let mut turns = std::collections::BTreeMap::new();
    let mut current_turn = 1usize;
    for ev in events {
        if ev.event_type == "turn/start" || ev.event_type == "user/message" {
            if let Some(t) = ev.data["turn"].as_u64() {
                current_turn = (t as usize).max(1);
            }
        }
        if matches!(ev.event_type.as_str(), "workspace/changes" | "changes/updated" | "turn/changes") {
            let turn = ev.data["turn"].as_u64().map(|v| (v as usize).max(1)).unwrap_or(current_turn);
            if let Some(arr) = ev.data["files"].as_array() {
                let files: Vec<_> = arr.iter().filter_map(|file| {
                    let path = file["path"].as_str()?;
                    recorded_change_is_visible(path).then(|| FileChangeEntry {
                        path: path.to_owned(),
                        added: file["added"].as_u64().unwrap_or(0) as usize,
                        deleted: file["deleted"].as_u64().unwrap_or(0) as usize,
                        reverted: file["reverted"].as_bool().unwrap_or(false),
                    })
                }).collect();
                if files.is_empty() {
                    turns.remove(&turn);
                } else {
                    let undo_available = ev.data["undo_available"].as_bool().unwrap_or(false);
                    turns.insert(turn, TurnChangeSummary { turn, files, undo_available });
                }
            }
        }
    }
    turns.into_values().collect()
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TaskFrameItem {
    pub id: String,
    pub parent_id: Option<String>,
    pub caller_id: Option<String>,
    pub kind: String,
    pub turn: Option<usize>,
    pub title: String,
    pub function: Option<String>,
    pub description: Option<String>,
    pub status: String,
    pub concurrent: bool,
    pub error: Option<String>,
    pub tool_calls: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Hash)]
pub struct AgentEventItem {
    pub seq: i64,
    #[serde(rename = "type")]
    pub event_type: String,
    #[serde(default)]
    pub time: i64,
    #[serde(default)]
    pub data: Value,
}

/// Format duration in ms matching `formatDuration` in `frontend/src/model.ts`.
pub fn format_duration_ms(ms: i64) -> String {
    let sec = (ms.max(0) / 1000) as u64;
    if sec < 60 {
        return format!("{sec}s");
    }
    let m = sec / 60;
    let s = sec % 60;
    if m < 60 {
        return format!("{m}m {s}s");
    }
    let h = m / 60;
    let rem_m = m % 60;
    format!("{h}h {rem_m}m")
}

/// Compute latest turn duration (ms) from events, mirroring `useTaskDuration.ts`.
pub fn latest_turn_duration_ms(events: &[AgentEventItem], running: bool) -> Option<i64> {
    let start_ts = events
        .iter()
        .rev()
        .find(|e| e.event_type == "turn/start" || e.event_type == "user/message")
        .map(|e| e.time)
        .filter(|&t| t > 0)?;
    let end_ts = if running {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64
    } else {
        events
            .iter()
            .rev()
            .find(|e| e.time >= start_ts)
            .map(|e| e.time)
            .unwrap_or(start_ts)
    };
    let normalize = |ts: i64| if ts < 1_000_000_000_000 { ts * 1000 } else { ts };
    Some((normalize(end_ts) - normalize(start_ts)).max(0))
}

/// Normalize ``[`label`](url)`` -> `[label](url)` so markdown link renderers
/// do not emit overlapping inline-code and link spans on the same node.
#[allow(dead_code)]
pub fn sanitize_markdown_links(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' && i + 1 < bytes.len() && bytes[i + 1] == b'`' {
            if let Some(rel_end) = raw[i + 2..].find("`](") {
                let label = &raw[i + 2..i + 2 + rel_end];
                if !label.contains('\n') && !label.contains('`') {
                    out.push('[');
                    out.push_str(label);
                    out.push_str("](");
                    i += 2 + rel_end + 3;
                    continue;
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

impl AgentEventItem {
    pub fn message_text(&self) -> String {
        if let Some(content) = self.data.get("message").and_then(|m| m.get("content")) {
            if let Some(s) = content.as_str() {
                return s.to_owned();
            }
            if let Some(arr) = content.as_array() {
                return arr
                    .iter()
                    .filter(|p| !matches!(p["type"].as_str(), Some("reasoning" | "thinking")))
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("");
            }
        }
        self.data["text"].as_str().unwrap_or("").to_owned()
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
pub struct WorkspaceDoc {
    pub path: String,
    pub version: String,
    pub bytes: usize,
    pub line_ending: String,
    pub truncated: bool,
    pub binary: bool,
    pub editable: bool,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PatchDocResponse {
    pub version: String,
    pub bytes: usize,
    pub line_ending: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BlueprintKgResponse {
    #[serde(default)]
    pub kg: KgGraph,
    #[serde(default)]
    pub modules: Vec<BlueprintModule>,
    #[serde(default)]
    pub module_errors: Vec<String>,
    #[serde(default)]
    pub primary_graph_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SimilarClassHint {
    #[serde(default)]
    pub a: String,
    #[serde(default)]
    pub b: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub shared_anchors: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct KgGraph {
    #[serde(default)]
    pub namespaces: Vec<String>,
    #[serde(default)]
    pub nodes: Vec<KgNode>,
    #[serde(default)]
    pub edges: Vec<KgEdge>,
    #[serde(default)]
    pub similar_pairs: Vec<SimilarClassHint>,
    #[serde(default)]
    pub module_count: usize,
    #[serde(default)]
    pub playbook_count: usize,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct KgProperty {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub class_ref: Option<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct KgPort {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub line_start: usize,
    #[serde(default)]
    pub line_end: usize,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BlueprintTurnStatus {
    pub turn: usize,
    pub status: String,
    pub worth_archiving: bool,
    pub touched_nodes: Vec<String>,
    pub touched_edges: Vec<String>,
    pub undo_id: Option<String>,
    pub summary: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BlueprintProvenance {
    pub task_id: String,
    pub turn: usize,
    pub seq: Option<i64>,
    pub note: String,
    pub updated_at: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct KgNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub namespace: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub entity_kind: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub module_file: Option<String>,
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub properties: Vec<KgProperty>,
    #[serde(default)]
    pub ports: Vec<KgPort>,
    pub provenance: Vec<BlueprintProvenance>,
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
}

pub fn kg_kind_label(kind: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "concept" => "概念",
        "document" => "文档",
        "dataset" => "数据",
        "person" => "人物",
        "organization" => "组织",
        "process" => "流程",
        "policy" | "rule" => "规则",
        "decision" => "决策",
        "asset" => "资源",
        "host" | "incident" => "运维",
        "service" | "module" | "store" | "trigger_api" | "trigger_ui" | "trigger_job" => "代码服务",
        _ => "知识实体",
    }
}

pub fn kg_relation_label(relation: &str) -> &'static str {
    match relation.to_ascii_lowercase().as_str() {
        "calls" => "调用",
        "reads" => "读取",
        "writes" => "写入",
        "composes" | "part_of" => "组成",
        "extends" | "depends_on" => "依赖",
        "guards" | "must_sync" => "约束",
        "triggers" => "触发",
        "http" => "请求",
        "relates_to" => "相关",
        "belongs_to" => "属于",
        "defines" => "定义",
        "references" => "引用",
        "owns" => "负责",
        "produces" => "产出",
        "consumes" => "消费",
        "causes" => "导致",
        "mitigates" => "缓解",
        "supersedes" => "取代",
        "derived_from" => "派生",
        "emits" => "发布",
        _ => "关联",
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct KgEdge {
    #[serde(default)]
    pub id: String,
    pub source_entity: String,
    #[serde(default)]
    pub source_port: String,
    pub target_entity: String,
    #[serde(default)]
    pub target_port: String,
    #[serde(default)]
    pub relation: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub invariant: Option<String>,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub provenance: Vec<BlueprintProvenance>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BlueprintModule {
    #[serde(default)]
    pub namespace: String,
    #[serde(default)]
    pub rel_file: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub class_names: Vec<String>,
}

pub fn parse_blueprint_module(raw: &Value) -> BlueprintModule {
    let namespace = raw["namespace"].as_str().unwrap_or("").to_owned();
    let rel_file = raw["rel_file"]
        .as_str()
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("{}.js", namespace.replace('.', "/")));
    let code = raw["code"].as_str().unwrap_or("").to_owned();
    let class_names = raw["classes"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|c| c["name"].as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();
    BlueprintModule {
        namespace,
        rel_file,
        code,
        class_names,
    }
}

pub fn parse_blueprint_kg_response(
    raw: &Value,
    persisted_coords: &std::collections::HashMap<String, (f32, f32)>,
    primary_graph_id: Option<String>,
) -> BlueprintKgResponse {
    let kg_val = &raw["kg"];
    let str_vec = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(ToOwned::to_owned)).collect())
            .unwrap_or_default()
    };

    let namespaces = str_vec(&kg_val["namespaces"]);
    let mut nodes: Vec<KgNode> = kg_val["nodes"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|n| {
                    let id = n["id"].as_str().filter(|s| !s.is_empty())?.to_owned();
                    let name = n["name"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&id)
                        .to_owned();
                    let properties = n["properties"]
                        .as_array()
                        .map(|pa| {
                            pa.iter()
                                .map(|p| KgProperty {
                                    name: p["name"].as_str().unwrap_or("").to_owned(),
                                    kind: p["kind"].as_str().unwrap_or("value").to_owned(),
                                    value: p["value"].as_str().unwrap_or("").to_owned(),
                                    class_ref: p["class_ref"]
                                        .as_str()
                                        .filter(|s| !s.is_empty())
                                        .map(ToOwned::to_owned),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let ports = n["ports"]
                        .as_array()
                        .map(|pa| {
                            pa.iter()
                                .map(|pt| KgPort {
                                    id: pt["id"].as_str().unwrap_or("").to_owned(),
                                    name: pt["name"].as_str().unwrap_or("").to_owned(),
                                    direction: pt["direction"].as_str().unwrap_or("both").to_owned(),
                                    signature: pt["signature"].as_str().unwrap_or("").to_owned(),
                                    summary: pt["summary"].as_str().unwrap_or("").to_owned(),
                                    line_start: pt["line_start"].as_u64().unwrap_or(0) as usize,
                                    line_end: pt["line_end"].as_u64().unwrap_or(0) as usize,
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let coord = persisted_coords.get(&id).copied();
                    Some(KgNode {
                        id,
                        name,
                        namespace: n["namespace"].as_str().unwrap_or("").to_owned(),
                        kind: n["kind"].as_str().unwrap_or("service").to_owned(),
                        entity_kind: n["entity_kind"].as_str().map(ToOwned::to_owned),
                        tags: str_vec(&n["tags"]),
                        domain: n["domain"].as_str().unwrap_or("").to_owned(),
                        source_kind: n["source_kind"].as_str().unwrap_or("entity").to_owned(),
                        module_file: n["module_file"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned),
                        extends: n["extends"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned),
                        summary: n["summary"].as_str().unwrap_or("").to_owned(),
                        anchors: str_vec(&n["anchors"]),
                        rules: str_vec(&n["rules"]),
                        properties,
                        ports,
                        provenance: serde_json::from_value(n["provenance"].clone()).unwrap_or_default(),
                        x: coord.map(|(x, _)| x),
                        y: coord.map(|(_, y)| y),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let edges: Vec<KgEdge> = kg_val["edges"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let src = e["source_entity"].as_str().filter(|s| !s.is_empty())?.to_owned();
                    let dst = e["target_entity"].as_str().filter(|s| !s.is_empty())?.to_owned();
                    Some(KgEdge {
                        id: e["id"].as_str().unwrap_or("").to_owned(),
                        source_entity: src,
                        source_port: e["source_port"].as_str().unwrap_or("").to_owned(),
                        target_entity: dst,
                        target_port: e["target_port"].as_str().unwrap_or("").to_owned(),
                        relation: e["relation"].as_str().unwrap_or("calls").to_owned(),
                        label: e["label"].as_str().unwrap_or("").to_owned(),
                        invariant: e["invariant"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned),
                        severity: e["severity"].as_str().unwrap_or("info").to_owned(),
                        origin: e["origin"].as_str().unwrap_or("graph").to_owned(),
                        provenance: serde_json::from_value(e["provenance"].clone()).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    // Auto-layout any nodes missing persisted coordinates (including all JS class nodes).
    if nodes.iter().any(|n| n.x.is_none() || n.y.is_none()) {
        let layout = auto_layout_blueprint_nodes(&nodes, &edges);
        for n in &mut nodes {
            if n.x.is_none() || n.y.is_none() {
                if let Some(&(x, y)) = layout.get(&n.id) {
                    n.x = Some(x);
                    n.y = Some(y);
                }
            }
        }
    }

    let similar_pairs: Vec<SimilarClassHint> = kg_val["similar_pairs"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|sp| SimilarClassHint {
                    a: sp["a"].as_str().unwrap_or("").to_owned(),
                    b: sp["b"].as_str().unwrap_or("").to_owned(),
                    reason: sp["reason"].as_str().unwrap_or("").to_owned(),
                    shared_anchors: str_vec(&sp["shared_anchors"]),
                })
                .collect()
        })
        .unwrap_or_default();

    let modules: Vec<BlueprintModule> = raw["modules"]
        .as_array()
        .map(|arr| arr.iter().map(parse_blueprint_module).collect())
        .unwrap_or_default();
    let module_errors = str_vec(&raw["module_errors"]);

    let module_count = kg_val["module_count"]
        .as_u64()
        .map(|v| v as usize)
        .unwrap_or(modules.len());
    let playbook_count = kg_val["playbook_count"].as_u64().unwrap_or(0) as usize;

    BlueprintKgResponse {
        kg: KgGraph {
            namespaces,
            nodes,
            edges,
            similar_pairs,
            module_count,
            playbook_count,
        },
        modules,
        module_errors,
        primary_graph_id,
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ObserverConfig {
    pub enabled: bool,
    pub auto_inspect: bool,
    pub auto_apply_blueprint: bool,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub fast_mode: bool,
}

#[derive(Deserialize)]
pub(super) struct ObserverConfigWrap {
    pub(super) config: ObserverConfig,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ObserverSuggestion {
    pub id: String,
    pub should_interject: bool,
    pub severity: String,
    #[serde(default)]
    pub action: String,
    pub title: String,
    pub reason: String,
    pub interject: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
pub struct ObserverGoalState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_observer_goal_status")]
    pub status: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default = "default_observer_max_auto_turns")]
    pub max_auto_turns: i64,
    #[serde(default)]
    pub auto_turns_used: i64,
    #[serde(default)]
    pub stagnant_count: i64,
}

fn default_observer_goal_status() -> String {
    "idle".to_owned()
}

fn default_observer_max_auto_turns() -> i64 {
    8
}

impl Default for ObserverGoalState {
    fn default() -> Self {
        Self {
            enabled: false,
            text: String::new(),
            status: default_observer_goal_status(),
            reason: String::new(),
            max_auto_turns: default_observer_max_auto_turns(),
            auto_turns_used: 0,
            stagnant_count: 0,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ObserverLink {
    #[serde(default)]
    pub watched_task_id: String,
    pub observer_task_id: Option<String>,
    pub last_apply_notice: Option<String>,
    pub latest_suggestion: Option<ObserverSuggestion>,
    #[serde(default, rename = "dismissed_ids", alias = "dismissed_suggestion_ids")]
    pub dismissed_suggestion_ids: Vec<String>,
    #[serde(default)]
    pub dismissed_titles: Vec<String>,
    #[serde(default)]
    pub goal: ObserverGoalState,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct FileDiff {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub path: String,
    #[serde(default, rename = "oldText", deserialize_with = "deserialize_null_default")]
    pub old_text: String,
    #[serde(default, rename = "newText")]
    pub new_text: Option<String>,
    #[serde(default)]
    pub binary: bool,
    #[serde(default)]
    pub unavailable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PluginSummary {
    pub name: String,
    pub status: String,
    pub description: String,
    pub dependencies: Vec<String>,
    pub provides: Vec<String>,
    pub slots: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct McpSummary {
    pub id: String,
    pub name: String,
    pub library: String,
    pub enabled: bool,
    pub status: String,
    pub transport: String,
    pub tool_count: usize,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalStudioContext {
    pub plugin_id: String,
    pub badge: String,
    pub detail: String,
    pub prompt_text: String,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct SkillPageInfo {
    pub id: String,
    pub title: String,
    pub renderer: String,
    pub available: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct SkillPackageSummary {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub origin: String,
    pub scope: Option<u64>,
    pub remote: bool,
    pub mcp: bool,
    pub tools: Vec<String>,
    pub pages: Vec<SkillPageInfo>,
}

/// 1:1 port of `StudioModuleCard` & `buildStudioCatalog` from `frontend/src/officeStudio.ts`.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct StudioModuleCard {
    pub key: String,
    pub slot_id: String,
    pub owner: Option<String>,
    pub page: Option<String>,
    pub native_page: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub formats: Vec<&'static str>,
    pub accent: &'static str,
    pub ready: bool,
    pub tool_count: usize,
}

pub fn build_studio_catalog(packages: &[SkillPackageSummary]) -> Vec<StudioModuleCard> {
    struct SlotTpl {
        slot_id: &'static str,
        match_ids: &'static [&'static str],
        title: &'static str,
        subtitle: &'static str,
        formats: &'static [&'static str],
        accent: &'static str,
    }
    const SLOTS: &[SlotTpl] = &[
        SlotTpl {
            slot_id: "ppt",
            match_ids: &["ppt", "ppt-editor", "pptx", "ppt-master"],
            title: "PPT 演示文稿",
            subtitle: "Rust WASM 高精度幻灯片渲染、可视化编辑与 .pptx 导出工作台。",
            formats: &[".pptx"],
            accent: "ppt",
        },
        SlotTpl {
            slot_id: "word",
            match_ids: &["word", "word-editor", "docx", "docx-editor"],
            title: "Word 文档",
            subtitle: "OOXML 无损读写、A4 纸张流式编辑、大纲导航与结构化文档排版。",
            formats: &[".docx"],
            accent: "word",
        },
        SlotTpl {
            slot_id: "markdown",
            match_ids: &["markdown", "md", "md-editor", "markdown-editor"],
            title: "Markdown 编辑器",
            subtitle: "基于通用编辑器内核的轻量双栏写作台，支持实时预览、公式与流程图。",
            formats: &[".md"],
            accent: "markdown",
        },
        SlotTpl {
            slot_id: "excel",
            match_ids: &["excel", "sheet", "sheets", "xlsx", "excel-editor"],
            title: "Excel 表格",
            subtitle: "多工作表电子表格浏览、公式计算、选区分析与 .xlsx 导出。",
            formats: &[".xlsx"],
            accent: "excel",
        },
        SlotTpl {
            slot_id: "pdf",
            match_ids: &["pdf", "pdf-viewer", "pdf-editor", "pdf-reader"],
            title: "PDF 阅读与批注",
            subtitle: "高精度 PDF 预览、大纲跳转、高亮批注、页面合并拆分与文本/表格提取。",
            formats: &[".pdf"],
            accent: "pdf",
        },
    ];

    let candidates: Vec<&SkillPackageSummary> = packages
        .iter()
        .filter(|pkg| pkg.enabled && pkg.origin == "external" && !pkg.mcp && !pkg.pages.is_empty())
        .collect();
    let mut claimed = std::collections::HashSet::<String>::new();
    let mut cards = Vec::new();

    for slot in SLOTS {
        let matched = candidates.iter().copied().find(|pkg| {
            if claimed.contains(&pkg.id) {
                return false;
            }
            let id = pkg.id.to_lowercase();
            slot.match_ids.contains(&id.as_str()) || id.starts_with(&format!("{}-", slot.slot_id))
        });
        if let Some(pkg) = matched {
            claimed.insert(pkg.id.clone());
            let web_page = pkg.pages.iter().find(|p| p.renderer != "iced");
            let native_page = pkg
                .pages
                .iter()
                .find(|p| p.renderer == "iced" && p.available);
            let primary = web_page.unwrap_or(&pkg.pages[0]);
            cards.push(StudioModuleCard {
                key: format!("{}:{}", pkg.id, primary.id),
                slot_id: slot.slot_id.to_owned(),
                owner: Some(pkg.id.clone()),
                page: web_page.map(|p| p.id.clone()),
                native_page: native_page.map(|p| p.id.clone()),
                title: if !primary.title.is_empty() {
                    primary.title.clone()
                } else if !pkg.title.is_empty() {
                    pkg.title.clone()
                } else {
                    slot.title.to_owned()
                },
                subtitle: if !pkg.description.is_empty() {
                    pkg.description.clone()
                } else {
                    slot.subtitle.to_owned()
                },
                formats: slot.formats.to_vec(),
                accent: slot.accent,
                ready: true,
                tool_count: pkg.tools.len(),
            });
        } else {
            cards.push(StudioModuleCard {
                key: format!("slot:{}", slot.slot_id),
                slot_id: slot.slot_id.to_owned(),
                owner: None,
                page: None,
                native_page: None,
                title: slot.title.to_owned(),
                subtitle: slot.subtitle.to_owned(),
                formats: slot.formats.to_vec(),
                accent: slot.accent,
                ready: false,
                tool_count: 0,
            });
        }
    }

    for pkg in candidates {
        if claimed.contains(&pkg.id) {
            continue;
        }
        let web_page = pkg.pages.iter().find(|p| p.renderer != "iced");
        let native_page = pkg
            .pages
            .iter()
            .find(|p| p.renderer == "iced" && p.available);
        let primary = web_page.unwrap_or(&pkg.pages[0]);
        let lower = pkg.id.to_lowercase();
        let accent = if lower.contains("db") || lower.contains("sql") || lower.contains("database")
        {
            "database"
        } else {
            "default"
        };
        cards.push(StudioModuleCard {
            key: format!("{}:{}", pkg.id, primary.id),
            slot_id: pkg.id.clone(),
            owner: Some(pkg.id.clone()),
            page: web_page.map(|p| p.id.clone()),
            native_page: native_page.map(|p| p.id.clone()),
            title: if !primary.title.is_empty() {
                primary.title.clone()
            } else {
                pkg.title.clone()
            },
            subtitle: if !pkg.description.is_empty() {
                pkg.description.clone()
            } else {
                "已装配的独立扩展工作台模块。".to_owned()
            },
            formats: Vec::new(),
            accent,
            ready: true,
            tool_count: pkg.tools.len(),
        });
    }

    cards
}

/// Demo plugin catalog used by headless `--state office` verification when no live kernel is attached.
pub fn demo_office_studio_packages() -> Vec<SkillPackageSummary> {
    let mk = |id: &str, title: &str, desc: &str, native: bool| SkillPackageSummary {
        id: id.into(),
        name: id.into(),
        title: title.into(),
        description: desc.into(),
        enabled: true,
        origin: "external".into(),
        scope: Some(1),
        remote: false,
        mcp: false,
        tools: vec![format!("{id}__tool")],
        pages: if native {
            vec![
                SkillPageInfo {
                    id: "studio".into(),
                    title: title.into(),
                    renderer: "html".into(),
                    available: true,
                },
                SkillPageInfo {
                    id: "studio-iced".into(),
                    title: format!("{title}（原生）"),
                    renderer: "iced".into(),
                    available: true,
                },
            ]
        } else {
            vec![SkillPageInfo {
                id: "studio".into(),
                title: title.into(),
                renderer: "html".into(),
                available: true,
            }]
        },
    };
    vec![
        mk("ppt", "PPT 演示文稿", "原生 16:9 幻灯片画布、大纲与 .pptx 编辑导出。", true),
        mk("word", "Word 文档", "OOXML 无损结构化读写、A4 纸张流式排版与大纲。", true),
        mk("markdown", "Markdown 编辑器", "原生大纲、行号源码与双栏实时预览。", true),
        mk("excel", "Excel 表格", "多工作表虚拟网格、公式栏与 .xlsx 导出。", true),
        mk("pdf", "PDF 阅读与批注", "高清分页渲染、缩放旋转与批注工作台。", true),
        mk("db", "数据库", "多库连接、SQL 编辑、分页表格与 Explain。", true),
    ]
}

/// 1:1 port of `studioUrl` from `frontend/src/filePreview.ts`.
pub fn build_studio_url(
    base_url: &str,
    owner: &str,
    page: &str,
    mode: Option<&str>,
    file: Option<&str>,
    name: Option<&str>,
    theme: Option<&str>,
) -> String {
    let base = format!(
        "{}/agent/skill-packages/{}/pages/{}/index",
        base_url.trim_end_matches('/'),
        urlencoding::encode(owner),
        urlencoding::encode(page),
    );
    let mut query = Vec::new();
    if let Some(m) = mode {
        query.push(format!("mode={}", urlencoding::encode(m)));
    }
    if let Some(f) = file {
        query.push(format!("file={}", urlencoding::encode(f)));
    }
    if let Some(n) = name {
        query.push(format!("name={}", urlencoding::encode(n)));
    }
    if let Some(t) = theme {
        query.push(format!("theme={}", urlencoding::encode(t)));
    }
    if query.is_empty() {
        base
    } else {
        format!("{base}?{}", query.join("&"))
    }
}

/// 1:1 port of `previewModule` from `frontend/src/filePreview.ts`:
/// returns `(owner, page)` if a file (`.md`/`.pptx`/`.docx`/`.xlsx`/`.pdf`) has an enabled local HTML studio plugin.
pub fn find_preview_module(
    path: &str,
    packages: &[SkillPackageSummary],
) -> Option<(String, String)> {
    let ext = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())?;
    let slot = match ext.as_str() {
        "md" | "markdown" | "mdx" => "markdown",
        "pptx" => "ppt",
        "docx" => "word",
        "xlsx" => "excel",
        "pdf" => "pdf",
        _ => return None,
    };
    let catalog = build_studio_catalog(packages);
    let card = catalog.into_iter().find(|c| c.slot_id == slot && c.ready)?;
    let owner = card.owner?;
    let page = card.page?;
    let pkg = packages.iter().find(|p| p.id == owner)?;
    if pkg.remote
        || !pkg
            .pages
            .iter()
            .any(|pg| pg.id == page && (pg.renderer == "html" || pg.renderer == "react"))
    {
        return None;
    }
    Some((owner, page))
}

#[derive(Clone, Debug, Default)]
pub struct PluginsInventory {
    pub plugins: Vec<PluginSummary>,
    pub mcp_servers: Vec<McpSummary>,
    pub packages: Vec<SkillPackageSummary>,
    pub daily_report_available: bool,
}

#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
pub struct InstalledSkillEntry {
    pub name: String,
    pub title: String,
    pub description: String,
    pub scope: String,
    pub source_label: String,
    pub path: String,
    pub skill_dir: String,
    pub enabled: bool,
    pub removable: bool,
    #[serde(default)]
    pub repo_source: Option<String>,
    #[serde(default)]
    pub preview: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
pub struct SkillMarketSource {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
pub struct MarketSkillItem {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub source_id: String,
    pub source_name: String,
    pub repo_dir: String,
    pub skill_md_path: String,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installed_scope: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
pub struct SkillsInventoryResponse {
    #[serde(default)]
    pub installed: Vec<InstalledSkillEntry>,
    #[serde(default)]
    pub sources: Vec<SkillMarketSource>,
    #[serde(default)]
    pub global_root: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
pub struct MarketCatalogResponse {
    pub source: SkillMarketSource,
    #[serde(default)]
    pub items: Vec<MarketSkillItem>,
}

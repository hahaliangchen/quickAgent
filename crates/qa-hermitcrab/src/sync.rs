//! Workspace Blueprint & SQLite source synchronization, per-workspace SQLite engine pool,
//! and OpenAI-compatible Teacher LLM prompt/response codecs for `qa-hermitcrab`.

use crate::memory_engine::{
    HermitCrabMemoryEngine, MemoryRecordInput, TeacherQuestion, TrajectoryInput,
};
use rusqlite::Connection;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn fnv1a_short(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:012x}", h & 0xffff_ffff_ffff)
}

pub fn norm_ws_key(ws: &str) -> String {
    ws.trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

pub fn db_path_for_workspace(brain_dir: &Path, workspace_root: &str) -> PathBuf {
    let key = norm_ws_key(workspace_root);
    let slug = if key.is_empty() {
        "global".to_string()
    } else {
        format!("ws_{}", fnv1a_short(&key))
    };
    brain_dir.join(format!("{slug}.sqlite"))
}

/// In-process pool of per-`(brain_dir, workspace_root)` SQLite HermitCrab memory engines.
#[derive(Default)]
pub struct WorkspaceEnginePool {
    engines: FxHashMap<(PathBuf, String), HermitCrabMemoryEngine>,
}

impl WorkspaceEnginePool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_open(
        &mut self,
        brain_dir: &Path,
        workspace_root: &str,
    ) -> Result<&mut HermitCrabMemoryEngine, String> {
        let key = (brain_dir.to_path_buf(), norm_ws_key(workspace_root));
        if !self.engines.contains_key(&key) {
            let _ = fs::create_dir_all(brain_dir);
            let path = db_path_for_workspace(brain_dir, workspace_root);
            let eng = HermitCrabMemoryEngine::open(path)?;
            self.engines.insert(key.clone(), eng);
        }
        Ok(self.engines.get_mut(&key).unwrap())
    }

    pub fn clear(&mut self) {
        self.engines.clear();
    }
}

fn extract_js_string_array(code: &str, field: &str) -> Vec<String> {
    let needle = format!("static {field}");
    let Some(pos) = code.find(&needle) else {
        return Vec::new();
    };
    let tail = &code[pos + needle.len()..];
    let Some(eq) = tail.find('=') else {
        return Vec::new();
    };
    let after = tail[eq + 1..].trim_start();
    if after.starts_with('[') {
        let mut depth = 0i32;
        let mut end_idx = after.len();
        for (i, ch) in after.char_indices() {
            if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth -= 1;
                if depth == 0 {
                    end_idx = i + 1;
                    break;
                }
            }
        }
        return extract_quoted_literals(&after[..end_idx]);
    }
    let line = after.lines().next().unwrap_or("");
    extract_quoted_literals(line)
}

fn extract_quoted_literals(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let q = chars[i];
        if q == '"' || q == '\'' || q == '`' {
            i += 1;
            let mut buf = String::new();
            while i < chars.len() && chars[i] != q {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                }
                buf.push(chars[i]);
                i += 1;
            }
            if !buf.trim().is_empty() {
                out.push(buf.trim().to_string());
            }
        }
        i += 1;
    }
    out
}

fn collect_js_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            collect_js_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("js") {
            out.push(p);
        }
    }
}

/// Sync `.quickagent/blueprint/` modules & relations AND `.codex-workspace-mcp/codex_state.db`
/// memories / turn evidence into the workspace's HermitCrab incremental SQLite memory store.
pub fn sync_workspace_sources(
    eng: &mut HermitCrabMemoryEngine,
    workspace_root: &Path,
    blueprint_dir_override: Option<&Path>,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let bp_dir = blueprint_dir_override
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root.join(".quickagent").join("blueprint"));

    let mut bp_modules_synced = 0usize;
    let mut bp_relations_synced = 0usize;
    let mut sqlite_memories_synced = 0usize;
    let mut arch_memories_synced = 0usize;
    let mut turn_cards_synced = 0usize;
    let mut chat_turns_synced = 0usize;
    let mut total_conflicts = 0usize;

    // 1. Ingest Blueprint JS modules
    let mod_dir = bp_dir.join("modules");
    if mod_dir.is_dir() {
        let mut files = Vec::new();
        collect_js_files(&mod_dir, &mut files);
        files.sort();
        for f in files {
            let Ok(code) = fs::read_to_string(&f) else {
                continue;
            };
            let rel_path = f
                .strip_prefix(&mod_dir)
                .unwrap_or(&f)
                .to_string_lossy()
                .replace('\\', "/");
            let ns = rel_path
                .trim_end_matches(".js")
                .replace('/', ".");

            let mut class_starts: Vec<(usize, String)> = Vec::new();
            for (line_idx, line) in code.lines().enumerate() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("class ")
                    .or_else(|| t.strip_prefix("export class "))
                {
                    let cname: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !cname.is_empty() {
                        class_starts.push((line_idx, cname));
                    }
                }
            }

            if class_starts.is_empty() {
                let anchors = extract_js_string_array(&code, "anchors");
                let summary = extract_js_string_array(&code, "summary").join("；");
                let rep = eng.ingest(MemoryRecordInput {
                    record_id: format!("bp:{ns}"),
                    scope: "project".into(),
                    source_kind: "blueprint_node".into(),
                    source_ref: format!("{ns} (.quickagent/blueprint/modules/{rel_path})"),
                    title: ns.clone(),
                    content: if summary.is_empty() {
                        code.chars().take(1200).collect()
                    } else {
                        summary
                    },
                    anchors,
                    tags: vec![ns],
                    code_hash: None,
                    timestamp_unix: None,
                    trajectories: vec![],
                })?;
                total_conflicts += rep.detected_conflicts.len();
                bp_modules_synced += 1;
            } else {
                let lines: Vec<&str> = code.lines().collect();
                for (ci, (start_ln, cname)) in class_starts.iter().enumerate() {
                    let end_ln = class_starts
                        .get(ci + 1)
                        .map(|(n, _)| *n)
                        .unwrap_or(lines.len());
                    let body = lines[*start_ln..end_ln].join("\n");
                    let summary = extract_js_string_array(&body, "summary").join("；");
                    let rules = extract_js_string_array(&body, "rules");
                    let anchors = extract_js_string_array(&body, "anchors");
                    let tags = extract_js_string_array(&body, "tags");
                    let mut content_parts = Vec::new();
                    if !summary.is_empty() {
                        content_parts.push(summary);
                    }
                    if !rules.is_empty() {
                        content_parts.push(format!("规则: {}", rules.join("；")));
                    }
                    if content_parts.is_empty() {
                        content_parts.push(body.chars().take(900).collect());
                    }
                    let fq = format!("{ns}.{cname}");
                    let rep = eng.ingest(MemoryRecordInput {
                        record_id: format!("bp:{fq}"),
                        scope: "project".into(),
                        source_kind: "blueprint_node".into(),
                        source_ref: format!("{fq} (.quickagent/blueprint/modules/{rel_path})"),
                        title: cname.clone(),
                        content: content_parts.join("\n"),
                        anchors,
                        tags,
                        code_hash: None,
                        timestamp_unix: None,
                        trajectories: vec![],
                    })?;
                    total_conflicts += rep.detected_conflicts.len();
                    bp_modules_synced += 1;
                }
            }
        }
    }

    // 2. Ingest Blueprint relations.json
    let rel_file = bp_dir.join("relations.json");
    if rel_file.is_file()
        && let Ok(txt) = fs::read_to_string(&rel_file)
        && let Ok(val) = serde_json::from_str::<Value>(&txt)
    {
        let arr = val
            .as_array()
            .cloned()
            .or_else(|| val.get("relations").and_then(Value::as_array).cloned())
            .unwrap_or_default();
        for (ri, item) in arr.iter().enumerate() {
            let src = item
                .get("source_entity")
                .or_else(|| item.get("source"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let dst = item
                .get("target_entity")
                .or_else(|| item.get("target"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let rel = item
                .get("relation")
                .and_then(Value::as_str)
                .unwrap_or("relates_to")
                .trim();
            let label = item
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if src.is_empty() || dst.is_empty() {
                continue;
            }
            let rid = item
                .get("id")
                .and_then(Value::as_str)
                .map(|s| format!("bprel:{s}"))
                .unwrap_or_else(|| format!("bprel:{ri}:{src}:{rel}:{dst}"));
            let mut anchors = vec![src.to_string(), dst.to_string()];
            anchors.sort();
            anchors.dedup();
            let rep = eng.ingest(MemoryRecordInput {
                record_id: rid,
                scope: "project".into(),
                source_kind: "blueprint_relation".into(),
                source_ref: format!("{src} --{rel}--> {dst}"),
                title: format!("{src} {rel} {dst}"),
                content: if label.is_empty() {
                    format!("{src} {rel} {dst}")
                } else {
                    format!("{src} {rel} {dst}：{label}")
                },
                anchors,
                tags: vec![rel.to_string()],
                code_hash: None,
                timestamp_unix: None,
                trajectories: vec![TrajectoryInput {
                    input: src.to_string(),
                    op_clause: vec![rel.to_string()],
                    outcome: dst.to_string(),
                }],
            })?;
            total_conflicts += rep.detected_conflicts.len();
            bp_relations_synced += 1;
        }
    }

    // 3. Read-only ingest of QuickAgent SQLite `codex_state.db`
    let state_db = workspace_root
        .join(".codex-workspace-mcp")
        .join("codex_state.db");
    if state_db.is_file()
        && let Ok(conn) = Connection::open_with_flags(
            &state_db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
    {
        // 3a. Work & observer memories (real `memories` schema in `src/context/database.rs`)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, time_unix, summary, implementation, tests, risks, files_changed, kind, applies_to, source_refs
             FROM memories ORDER BY time_unix DESC LIMIT 500",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1).unwrap_or(0).max(0) as u64,
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, String>(5).unwrap_or_default(),
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_else(|_| "work".into()),
                r.get::<_, String>(8).unwrap_or_default(),
                r.get::<_, String>(9).unwrap_or_default(),
            ))
        }) {
            for (id, ts, summary, impl_txt, tests_txt, risks_txt, files_raw, kind, applies_to, refs_raw) in
                rows.flatten()
            {
                let mut anchors: Vec<String> = serde_json::from_str::<Vec<String>>(&files_raw)
                    .unwrap_or_else(|_| {
                        files_raw
                            .split([',', ';', '\n'])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    });
                if let Ok(extra_refs) = serde_json::from_str::<Vec<String>>(&refs_raw) {
                    anchors.extend(extra_refs);
                }
                let anchors: Vec<String> = anchors
                    .into_iter()
                    .map(|s| s.trim().replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let mut body_parts = Vec::new();
                if !summary.trim().is_empty() {
                    body_parts.push(summary.trim().to_string());
                }
                if !impl_txt.trim().is_empty() {
                    body_parts.push(format!("实现: {}", impl_txt.trim()));
                }
                if !risks_txt.trim().is_empty() {
                    body_parts.push(format!("风险/坑: {}", risks_txt.trim()));
                }
                if !tests_txt.trim().is_empty() {
                    body_parts.push(format!("验证: {}", tests_txt.trim()));
                }
                if body_parts.is_empty() {
                    continue;
                }
                let tags: Vec<String> = applies_to
                    .split([',', ';', ' '])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                let _ = eng.ingest(MemoryRecordInput {
                    record_id: format!("mem:{id}"),
                    scope: if kind == "personal" {
                        "personal".into()
                    } else {
                        "project".into()
                    },
                    source_kind: if kind == "observer" {
                        "decision".into()
                    } else {
                        "work_memory".into()
                    },
                    source_ref: format!("memories#{id}"),
                    title: summary.chars().take(120).collect(),
                    content: body_parts.join("\n"),
                    anchors,
                    tags,
                    code_hash: None,
                    timestamp_unix: (ts > 0).then_some(ts),
                    trajectories: vec![],
                });
                sqlite_memories_synced += 1;
            }
        }

        // 3b. Architecture memories
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, area, summary, key_symbols, key_files, boundaries, common_tasks, risks, updated_at_unix
             FROM architecture_memories ORDER BY updated_at_unix DESC LIMIT 200",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, String>(5).unwrap_or_default(),
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_default(),
                r.get::<_, i64>(8).unwrap_or(0).max(0) as u64,
            ))
        }) {
            for (id, area, summary, syms, files, bounds, tasks, risks, ts) in rows.flatten() {
                let mut anchors: Vec<String> = serde_json::from_str::<Vec<String>>(&files)
                    .unwrap_or_else(|_| {
                        files
                            .split([',', ';', '\n'])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    });
                let tags: Vec<String> = serde_json::from_str::<Vec<String>>(&syms)
                    .unwrap_or_else(|_| {
                        syms.split([',', ';', ' '])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    });
                anchors.sort();
                anchors.dedup();
                let mut parts = Vec::new();
                if !summary.trim().is_empty() {
                    parts.push(summary.trim().to_string());
                }
                if !bounds.trim().is_empty() {
                    parts.push(format!("边界: {}", bounds.trim()));
                }
                if !tasks.trim().is_empty() {
                    parts.push(format!("常见任务: {}", tasks.trim()));
                }
                if !risks.trim().is_empty() {
                    parts.push(format!("风险: {}", risks.trim()));
                }
                if parts.is_empty() {
                    continue;
                }
                let _ = eng.ingest(MemoryRecordInput {
                    record_id: format!("archmem:{id}"),
                    scope: "project".into(),
                    source_kind: "decision".into(),
                    source_ref: format!("architecture_memories#{area}"),
                    title: area,
                    content: parts.join("\n"),
                    anchors,
                    tags,
                    code_hash: None,
                    timestamp_unix: (ts > 0).then_some(ts),
                    trajectories: vec![],
                });
                arch_memories_synced += 1;
            }
        }

        // 3c. Turn evidence & casual chat turns (both worth_archiving=1 and recent non-empty chat summaries)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT task_id, turn, user_intent, assistant_summary, edited_files_json, touched_blueprint_json, worth_archiving
             FROM blueprint_turn_evidence
             WHERE trim(assistant_summary) <> '' OR worth_archiving = 1
             ORDER BY updated_at DESC LIMIT 300",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, String>(5).unwrap_or_default(),
                r.get::<_, i64>(6).unwrap_or(0) != 0,
            ))
        }) {
            for (task_id, turn, intent, sum, files_j, bp_j, worth_archiving) in rows.flatten() {
                let mut anchors: Vec<String> =
                    serde_json::from_str(&files_j).unwrap_or_default();
                let bp_refs: Vec<String> = serde_json::from_str(&bp_j).unwrap_or_default();
                anchors.extend(bp_refs);
                let anchors: Vec<String> = anchors
                    .into_iter()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let _ = eng.ingest(MemoryRecordInput {
                    record_id: format!("turn:{task_id}:{turn}"),
                    scope: "project".into(),
                    source_kind: if worth_archiving {
                        "turn_evidence".into()
                    } else {
                        "chat_memory".into()
                    },
                    source_ref: format!("{task_id}#turn:{turn}"),
                    title: intent.chars().take(120).collect(),
                    content: format!("{intent}\n{sum}"),
                    anchors,
                    tags: vec![],
                    code_hash: None,
                    timestamp_unix: None,
                    trajectories: vec![],
                });
                if worth_archiving {
                    turn_cards_synced += 1;
                } else {
                    chat_turns_synced += 1;
                }
            }
        }
    }

    // 4. Sync bottom-layer HermitCrab Code Vector Base (`code_index` symbols + live line numbers)
    //    and bind top-layer Blueprint CodeKG nodes bidirectionally onto those code vectors!
    let code_vec_stats = eng.sync_code_vectors(workspace_root);

    Ok(json!({
        "ok": true,
        "engine": "hermitcrab-rust-inprocess",
        "bp_modules_synced": bp_modules_synced,
        "bp_relations_synced": bp_relations_synced,
        "sqlite_memories_synced": sqlite_memories_synced,
        "arch_memories_synced": arch_memories_synced,
        "turn_cards_synced": turn_cards_synced,
        "chat_turns_synced": chat_turns_synced,
        "code_vectors": code_vec_stats,
        "detected_conflicts": total_conflicts,
        "status": eng.status(),
        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0
    }))
}

fn strip_think_and_fences(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if let Some(end) = s.find("</think>") {
        s = s[end + "</think>".len()..].trim().to_string();
    }
    if let Some(pos) = s.find("```json") {
        let rest = &s[pos + 7..];
        if let Some(end) = rest.find("```") {
            return rest[..end].trim().to_string();
        }
    }
    if let Some(pos) = s.find("```") {
        let rest = &s[pos + 3..];
        if let Some(end) = rest.find("```") {
            return rest[..end].trim().to_string();
        }
    }
    if let (Some(a), Some(b)) = (s.find('{'), s.rfind('}'))
        && b > a
    {
        return s[a..=b].to_string();
    }
    s
}

/// Build the OpenAI `/v1/chat/completions` JSON request body for a single self-raised
/// `TeacherQuestion`, constrained strictly to the workspace's existing Blueprint catalog.
pub fn build_teacher_prompt_messages(
    model: &str,
    q: &TeacherQuestion,
    catalog_lines: &[String],
) -> Value {
    let catalog = catalog_lines.join("\n");
    let sys = "你是寄居蟹本地记忆引擎的架构老师。学生遇到生词盲区或低置信度查询时向你求助。\
你必须严格从下面提供的【项目蓝图目录】中找出最匹配的一个目标节点，仅输出严格 JSON（禁止任何解释、markdown 或思考过程），格式：\
{\"target_ref\":\"必须原样复制目录中括号前的精确节点名或ID\",\"bridge_summary\":\"用1-2句简洁中文解释用户生词与目标蓝图核心概念的对应常识关系，字符串内禁止使用英文双引号\",\"bridge_tags\":[\"用户生词或核心同义词\",\"目标蓝图原词\"],\"trajectories\":[{\"input\":\"主体词\",\"op_clause\":[\"动词或条件\"],\"outcome\":\"目标结果或节点\"}]}";
    let user = format!(
        "【学生遇到的问句】{}\n【学生自检原因】{}\n【学生不认识的生词】{:?}\n【当前候选】{:?}\n\n【项目蓝图目录】\n{}\n\n请只输出一行合法 JSON。",
        q.query, q.kind, q.oov_tokens, q.candidate_refs, catalog
    );
    json!({
        "model": model,
        "temperature": 0.0,
        "max_tokens": 512,
        "response_format": { "type": "json_object" },
        "chat_template_kwargs": { "enable_thinking": false },
        "messages": [
            { "role": "system", "content": sys },
            { "role": "user", "content": user }
        ]
    })
}

/// Parse the Teacher LLM's `choices[0].message.content` into `(target_ref, MemoryRecordInput)`
/// ready for `HermitCrabMemoryEngine::verify_and_commit_teacher_lesson`.
pub fn parse_teacher_lesson_response(
    q: &TeacherQuestion,
    content: &str,
) -> Result<(String, MemoryRecordInput), String> {
    let cleaned = strip_think_and_fences(content);
    let parsed: Value = serde_json::from_str(&cleaned)
        .map_err(|e| format!("teacher did not return valid JSON: {e} | text={cleaned}"))?;
    let target_ref = parsed["target_ref"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let bridge_summary = parsed["bridge_summary"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let mut tags: Vec<String> = parsed["bridge_tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if !target_ref.is_empty() && !tags.contains(&target_ref) {
        tags.push(target_ref.clone());
    }
    let trajs: Vec<TrajectoryInput> = parsed["trajectories"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| serde_json::from_value::<TrajectoryInput>(item.clone()).ok())
                .filter(|t| {
                    !t.input.trim().is_empty()
                        && !t.op_clause.is_empty()
                        && !t.outcome.trim().is_empty()
                })
                .take(2)
                .collect()
        })
        .unwrap_or_default();

    let lesson = MemoryRecordInput {
        record_id: format!("commonsense:{}", q.question_id),
        scope: "project".into(),
        source_kind: "commonsense".into(),
        source_ref: if target_ref.is_empty() {
            q.question_id.clone()
        } else {
            target_ref.clone()
        },
        title: format!(
            "补课桥接: {} -> {}",
            q.oov_tokens
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join("/"),
            target_ref
        ),
        content: bridge_summary,
        anchors: if target_ref.is_empty() {
            vec![]
        } else {
            vec![target_ref.clone()]
        },
        tags,
        code_hash: None,
        timestamp_unix: None,
        trajectories: trajs,
    };
    Ok((target_ref, lesson))
}

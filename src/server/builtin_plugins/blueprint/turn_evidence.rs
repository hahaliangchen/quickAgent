//! Deterministic, token-free extraction of compact evidence for a completed agent turn.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::{BTreeSet, HashMap}, path::Path};

pub(crate) mod changes;

const CARD_LIMIT: usize = 64 * 1024;
const SOURCE_EXTENSIONS: &[&str] = &["rs", "ts", "tsx", "js", "jsx", "py", "go", "java", "kt", "swift", "c", "h", "cpp", "hpp", "cs", "rb", "php", "vue", "svelte", "sh", "bash", "ps1", "mjs", "cjs"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct TurnEvidenceCard {
    pub task_id: String,
    pub turn: usize,
    pub workspace: String,
    pub start_seq: i64,
    pub end_seq: i64,
    pub user_intent: String,
    pub read_files: Vec<String>,
    // Full reads confirmed by successful results, only for this live extraction.
    #[serde(skip)]
    pub(super) full_reads: BTreeSet<String>,
    pub edited_files: Vec<String>,
    pub touched_symbols: Vec<String>,
    pub key_errors: Vec<String>,
    pub assistant_summary: String,
    #[serde(default)]
    pub verification: Vec<String>,
    #[serde(default)]
    pub change_summary: Vec<String>,
    #[serde(default)]
    pub touched_resources: Vec<String>,
    pub worth_archiving: bool,
    pub archivist_status: String,
    pub touched_blueprint: Vec<String>,
    pub undo_id: Option<String>,
}

#[derive(Default)]
struct EventEvidence {
    intent: String,
    reads: BTreeSet<String>,
    full_reads: BTreeSet<String>,
    edits: BTreeSet<String>,
    changes: HashMap<String, String>,
    excluded: BTreeSet<String>,
    complete: bool,
    hints: HashMap<String, Vec<String>>,
    checks: Vec<String>,
    commands: HashMap<String, &'static str>,
    errors: Vec<String>,
    resources: BTreeSet<String>,
    summary: String,
    end_seq: i64,
}

/// Create the durable ledger table. Safe to call on every extraction.
pub(crate) fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS blueprint_turn_evidence (
            task_id TEXT NOT NULL,
            turn INTEGER NOT NULL,
            workspace TEXT NOT NULL,
            start_seq INTEGER NOT NULL,
            end_seq INTEGER NOT NULL,
            user_intent TEXT NOT NULL DEFAULT '',
            read_files_json TEXT NOT NULL DEFAULT '[]',
            edited_files_json TEXT NOT NULL DEFAULT '[]',
            touched_symbols_json TEXT NOT NULL DEFAULT '[]',
            key_errors_json TEXT NOT NULL DEFAULT '[]',
            assistant_summary TEXT NOT NULL DEFAULT '',
            worth_archiving INTEGER NOT NULL DEFAULT 0,
            archivist_status TEXT NOT NULL DEFAULT 'pending',
            touched_blueprint_json TEXT NOT NULL DEFAULT '[]',
            touched_resources_json TEXT NOT NULL DEFAULT '[]',
            undo_id TEXT,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY(task_id, turn)
        );
        CREATE TABLE IF NOT EXISTS blueprint_archivist_tasks (
            child_task_id TEXT PRIMARY KEY, parent_task_id TEXT NOT NULL, turn INTEGER NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );"
    )?;
    for column in ["change_summary_json", "verification_json"] {
        crate::context::database::add_column(conn, "blueprint_turn_evidence", column, "TEXT NOT NULL DEFAULT '[]'")?;
    }
    let has_resources: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('blueprint_turn_evidence') WHERE name='touched_resources_json')",
        [], |row| row.get(0),
    )?;
    if !has_resources {
        conn.execute("ALTER TABLE blueprint_turn_evidence ADD COLUMN touched_resources_json TEXT NOT NULL DEFAULT '[]'", [])?;
    }
    Ok(())
}

/// Extract one root conversation turn using only its recorded host events, then cache it.
pub(crate) fn extract_turn_evidence(
    conn: &Connection,
    workspace: &Path,
    task_id: &str,
    turn: usize,
) -> Result<TurnEvidenceCard> {
    ensure_schema(conn)?;
    let (start_seq, next_start): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT
            MIN(CASE WHEN CAST(json_extract(data,'$.turn') AS INTEGER)=?2 THEN seq END),
            MIN(CASE WHEN CAST(json_extract(data,'$.turn') AS INTEGER)>?2 THEN seq END)
         FROM agent_task_events WHERE task_id=?1
           AND kind='user/message' AND COALESCE(json_extract(data,'$.task_node_id'),'n0') IN ('n0','request')",
        params![task_id, turn as i64],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let start_seq = start_seq.context("turn has no recorded user message")?;
    let mut stmt = conn.prepare(
        "SELECT seq,kind,data FROM agent_task_events WHERE task_id=?1 AND seq>=?2 AND (?3 IS NULL OR seq<?3)
         AND kind IN ('user/message','assistant/message','tool/call','tool/result','workspace/changes','program/error','turn/end') ORDER BY seq"
    )?;
    let rows = stmt.query_map(params![task_id, start_seq, next_start], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
    })?;
    let events = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut evidence = parse_events(&events, workspace, turn);
    evidence.end_seq = events.last().map(|row| row.0).unwrap_or(start_seq);
    let workspace_display = crate::tools::file_edit::display_path(workspace);
    let mut card = TurnEvidenceCard {
        task_id: task_id.to_owned(),
        turn,
        workspace: normalize_path(&workspace_display),
        start_seq,
        end_seq: evidence.end_seq,
        user_intent: clip(&evidence.intent, 900),
        full_reads: evidence.full_reads,
        read_files: evidence.reads.into_iter().take(40).collect(),
        edited_files: evidence.edits.into_iter().take(128).collect(),
        change_summary: Vec::new(),
        verification: evidence.checks.into_iter().rev().take(20).collect(),
        touched_symbols: Vec::new(),
        key_errors: dedupe(evidence.errors).into_iter().take(12).collect(),
        assistant_summary: ends(evidence.summary.trim(), 6000),
        touched_resources: evidence.resources.into_iter().take(40).collect(),
        worth_archiving: false,
        archivist_status: "pending".into(),
        touched_blueprint: Vec::new(),
        undo_id: None,
    };
    card.verification.reverse();
    changes::summarize(conn, &mut card, &evidence.changes, &evidence.hints)?;
    card.worth_archiving = is_worth_archiving(&card);
    if !card.worth_archiving {
        card.archivist_status = "skipped".into();
    }
    fit_card(&mut card);
    persist(conn, &card)?;
    Ok(card)
}

pub(crate) fn read_or_extract(conn: &Connection, workspace: &Path, task_id: &str, turn: usize) -> Result<TurnEvidenceCard> {
    ensure_schema(conn)?;
    let cached = conn.query_row(
        "SELECT workspace,start_seq,end_seq,user_intent,read_files_json,edited_files_json,touched_symbols_json,key_errors_json,assistant_summary,worth_archiving,archivist_status,touched_blueprint_json,undo_id,touched_resources_json,change_summary_json,verification_json FROM blueprint_turn_evidence WHERE task_id=?1 AND turn=?2",
        params![task_id, turn as i64],
        |row| Ok(TurnEvidenceCard {
            task_id: task_id.to_owned(), turn, workspace: row.get(0)?, start_seq: row.get(1)?, end_seq: row.get(2)?,
            full_reads: BTreeSet::new(),
            user_intent: row.get(3)?, read_files: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
            edited_files: serde_json::from_str(&row.get::<_, String>(5)?).unwrap_or_default(),
            touched_symbols: serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or_default(),
            key_errors: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(), assistant_summary: row.get(8)?,
            worth_archiving: row.get::<_, i64>(9)? != 0, archivist_status: row.get(10)?,
            touched_blueprint: touched_blueprint_values(&row.get::<_, String>(11)?), undo_id: row.get(12)?,
            verification: serde_json::from_str(&row.get::<_, String>(15)?).unwrap_or_default(),
            change_summary: serde_json::from_str(&row.get::<_, String>(14)?).unwrap_or_default(),
            touched_resources: serde_json::from_str(&row.get::<_, String>(13)?).unwrap_or_default(),
        })
    ).optional()?;
    match cached { Some(card) => Ok(card), None => extract_turn_evidence(conn, workspace, task_id, turn) }
}

pub(crate) fn task_turns(conn: &Connection, task_id: &str) -> Result<Value> {
    ensure_schema(conn)?;
    let mut stmt = conn.prepare("SELECT turn,archivist_status,worth_archiving,touched_blueprint_json,undo_id,assistant_summary FROM blueprint_turn_evidence WHERE task_id=?1 ORDER BY turn")?;
    let rows = stmt.query_map([task_id], |row| {
        let raw = row.get::<_, String>(3)?;
        let touched = touched_blueprint_json(&raw);
        let details = serde_json::from_str::<Value>(&raw).unwrap_or_default();
        Ok(json!({
            "turn":row.get::<_,i64>(0)?,
            "status":row.get::<_,String>(1)?,
            "worth_archiving":row.get::<_,bool>(2)?,
            "touched_nodes":touched["touched_nodes"].as_array().cloned().unwrap_or_default(),
            "touched_edges":touched["touched_edges"].as_array().cloned().unwrap_or_default(),
            "undo_id":row.get::<_,Option<String>>(4)?,
            "summary":details["summary"].as_str().map(str::to_owned).unwrap_or(row.get::<_,String>(5)?),
            "coverage":details["coverage"]
        }))
    })?;
    let mut turns = Vec::new();
    for row in rows { turns.push(row?); }
    Ok(json!({"task_id":task_id,"turns":turns}))
}

fn parse_events(events: &[(i64, String, String)], workspace: &Path, turn: usize) -> EventEvidence {
    let mut evidence = EventEvidence::default();
    let mut calls = HashMap::<String, (String, Value)>::new();
    for (_, kind, raw) in events {
        let Ok(data) = serde_json::from_str::<Value>(raw) else { continue };
        if data["turn"].as_u64().is_some_and(|n| n != turn as u64) { continue; }
        match kind.as_str() {
            "user/message" if evidence.intent.is_empty() => {
                evidence.intent = text_value(&data["message"]["content"]);
                for name in attachment_names(&data) { evidence.resources.insert(clip(&format!("attachment:{name}"), 180)); }
            }
            "assistant/message" => {
                let message = &data["message"];
                let content = text_value(&message["content"]);
                if !content.trim().is_empty() && message["tool_calls"].as_array().is_none_or(Vec::is_empty)
                    && message["toolCalls"].as_array().is_none_or(Vec::is_empty) {
                    evidence.summary = content;
                }
            }
            "workspace/changes" => {
                // Cumulative snapshot, not an append-only list. An undo can remove a previous edit.
                if let Some(files) = data["files"].as_array() {
                    evidence.changes.clear();
                    evidence.excluded.clear();
                    for file in files {
                        let Some(path) = file["path"].as_str() else { continue };
                        let path = workspace_path(workspace, path);
                        if file["reverted"] == true || file["conflicted"] == true || data["reverted"] == true {
                            evidence.excluded.insert(path);
                        } else if is_knowledge_path(&path) {
                            evidence.changes.insert(path, format!("+{} -{}{}", file["added"].as_u64().unwrap_or(0),
                                file["deleted"].as_u64().unwrap_or(0), if file["removed"] == true { " removed" } else { "" }));
                        }
                    }
                    evidence.complete = data["complete"] == true;
                }
            }
            "tool/call" => {
                let name = data["name"].as_str().unwrap_or_default();
                let args = parse_arguments(&data["arguments"]);
                record_paths(name, &args, workspace, &mut evidence);
                if let Some(id) = data["callId"].as_str().or_else(|| data["call_id"].as_str()) {
                    calls.insert(id.to_owned(), (name.to_owned(), args));
                }
            }
            "tool/result" => {
                let Some(id) = data["message"]["toolCallId"].as_str().or_else(|| data["callId"].as_str()) else { continue };
                let Some((name, args)) = calls.remove(id) else { continue };
                let payload = data.pointer("/meta/result").filter(|v| !v.is_null()).cloned()
                    .unwrap_or_else(|| parse_arguments(&Value::String(text_value(&data["message"]["content"]))));
                if data["message"]["isError"] == true {
                    let msg = if payload.is_null() { &data["message"]["content"] } else { &payload };
                    evidence.errors.push(clip(&text_value(msg), 260));
                    continue;
                }
                if matches!(name.as_str(), "io.read" | "read_file")
                    && let Some(path) = args["path"].as_str()
                {
                    evidence.full_reads.insert(workspace_path(workspace, path));
                }
                record_write(&name, &args, &payload, workspace, &mut evidence);
                record_check(&name, &args, &payload, &mut evidence);
            }
            "program/error" => {
                let summary = text_value(&data);
                if !summary.is_empty() { evidence.errors.push(clip(&summary, 260)); }
            }
            _ => {}
        }
    }
    evidence.edits.extend(evidence.changes.keys().cloned());
    evidence.edits.retain(|p| !evidence.excluded.contains(p)
        && (!evidence.complete || evidence.changes.contains_key(p)));
    evidence
}

fn record_write(name: &str, args: &Value, result: &Value, workspace: &Path, ev: &mut EventEvidence) {
    let mut record = |path: &str, input: &Value| {
        let path = workspace_path(workspace, path);
        if !is_knowledge_path(&path) { return; }
        ev.edits.insert(path.clone());
        if is_source_path(&path) {
            changes::collect_hints(input, ev.hints.entry(path).or_default());
        }
    };
    match name {
        "apply_edits" | "io.apply_edits" => {
            for file in result["files"].as_array().into_iter().flatten() {
                if file["changed"] != true || !file["error"].is_null() { continue; }
                let Some(path) = file["path"].as_str() else { continue };
                let input = args["files"].as_array().into_iter().flatten()
                    .find(|f| f["path"] == path).unwrap_or(&Value::Null);
                record(path, input);
            }
        }
        "edit_file" | "write_file" | "replace_range" | "delete_path" | "rename_path" | "copy_path"
        | "io.edit" | "io.write" | "io.replace" | "io.delete" | "io.rename" | "io.copy" | "apply_patch" => {
            if result.is_null() || result["ok"] == false || result["changed"] == false
                || result["deleted"] == false || !result["error"].is_null() { return; }
            for key in ["path", "to"] {
                if let Some(path) = args[key].as_str().or_else(|| result[key].as_str()) { record(path, args); }
            }
        }
        _ => {}
    }
}

fn record_check(name: &str, args: &Value, result: &Value, ev: &mut EventEvidence) {
    if matches!(name, "verify_check" | "verify_test" | "verify.check" | "verify.test") {
        let Some(ok) = result["ok"].as_bool() else { return };
        let mut line = format!("{name}: ok={ok}");
        for key in ["passed", "failed", "skipped", "error_count", "warning_count"] {
            if let Some(n) = result[key].as_u64() { line.push_str(&format!(" {key}={n}")); }
        }
        if !ok { ev.errors.push(line.clone()); }
        ev.checks.push(line);
        return;
    }
    if !matches!(name, "exec_command" | "write_stdin" | "process.exec_command" | "process.write_stdin" | "run_program")
        { return; }
    let cmd = args["cmd"].as_str().or_else(|| result["cmd"].as_str()).unwrap_or_default();
    let label = ["cargo test", "cargo check", "cargo build", "cargo clippy", "pytest", "go test", "node --test",
        "npm test", "npm run test", "npm run build", "npm run typecheck", "pnpm test", "tsc --noEmit"]
        .into_iter().find(|label| cmd.contains(label));
    let session = args["session_id"].as_str().or_else(|| result["session_id"].as_str());
    if let (Some(id), Some(label)) = (session, label) { ev.commands.insert(id.to_owned(), label); }
    if result["running"] == true { return; }
    let Some(code) = result["exit_code"].as_i64() else { return };
    let stderr = result["stderr"].as_str().unwrap_or_default();
    if code != 0 { ev.errors.push(format!("{name} exited with code {code}: {}", clip(stderr, 180))); }
    let label = label.or_else(|| session.and_then(|id| ev.commands.remove(id)));
    let counts = [result["stdout"].as_str().unwrap_or_default(), stderr, result["output"].as_str().unwrap_or_default()]
        .into_iter().flat_map(str::lines).map(str::trim)
        .filter(|line| line.starts_with("test result:") || line.starts_with("# pass ") || line.starts_with("# fail "))
        .take(6).map(|line| clip(line, 140)).collect::<Vec<_>>();
    if label.is_some() || !counts.is_empty() {
        ev.checks.push(format!("{} exit={code} {}", label.unwrap_or("test"), counts.join("; ")).trim_end().to_owned());
    }
}

fn touched_blueprint_json(raw: &str) -> Value {
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return json!({"touched_nodes":[],"touched_edges":[]}) };
    match value {
        Value::Object(object) => json!({
            "touched_nodes":object.get("touched_nodes").and_then(Value::as_array).cloned().unwrap_or_default(),
            "touched_edges":object.get("touched_edges").and_then(Value::as_array).cloned().unwrap_or_default()
        }),
        Value::Array(items) => json!({"touched_nodes":items,"touched_edges":[]}),
        _ => json!({"touched_nodes":[],"touched_edges":[]}),
    }
}

fn touched_blueprint_values(raw: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return Vec::new() };
    let mut values = BTreeSet::new();
    match value {
        Value::Array(items) => values.extend(items.into_iter().filter_map(|item| item.as_str().map(str::to_owned))),
        Value::Object(object) => for key in ["touched_nodes", "touched_edges"] {
            values.extend(object.get(key).and_then(Value::as_array).into_iter().flatten()
                .filter_map(|item| item.as_str().map(str::to_owned)));
        },
        _ => {}
    }
    values.into_iter().collect()
}

fn parse_arguments(value: &Value) -> Value {
    match value {
        Value::String(raw) => serde_json::from_str(raw).unwrap_or(Value::Null),
        other => other.clone(),
    }
}

fn record_paths(name: &str, args: &Value, workspace: &Path, evidence: &mut EventEvidence) {
    let mut paths = Vec::new();
    if let Some(path) = args.get("path").and_then(Value::as_str) { paths.push(path.to_owned()); }
    for key in ["files", "paths"] {
        if let Some(items) = args.get(key).and_then(Value::as_array) {
            paths.extend(items.iter().filter_map(|item| item.as_str()
                .or_else(|| item.get("path").and_then(Value::as_str)).map(str::to_owned)));
        }
    }
    let read = matches!(name, "io.read" | "io.read_lines" | "io.read_chunk" | "io.search" | "io.stat" | "read_file" | "read_file_lines" | "read_file_chunk" | "search_text");

    let category = name.split("__").next().unwrap_or(name);
    if matches!(category, "word" | "excel" | "pdf" | "ppt") {
        let target = paths.first().map(|path| workspace_path(workspace, path)).unwrap_or_else(|| name.to_owned());
        evidence.resources.insert(clip(&format!("doc:{target}"), 180));
    } else if category == "db" {
        let target = args.get("table").or_else(|| args.get("connection")).and_then(Value::as_str).unwrap_or(name);
        evidence.resources.insert(clip(&format!("db:{target}"), 180));
    } else if category == "ssh" {
        let target = args.get("host").and_then(Value::as_str).unwrap_or(name);
        evidence.resources.insert(clip(&format!("ssh:{target}"), 180));
    } else if name.starts_with("web_search") || name == "fetch" || name.starts_with("browser") {
        let target = args.get("query").or_else(|| args.get("url")).and_then(Value::as_str).unwrap_or(name);
        evidence.resources.insert(clip(&format!("web:{target}"), 180));
    }
    if !read { return; }
    for path in paths {
        let path = workspace_path(workspace, &path);
        if !is_knowledge_path(&path) { continue; }
        evidence.reads.insert(path);
    }
}

fn workspace_path(workspace: &Path, path: &str) -> String {
    let normalized = normalize_path(path);
    let workspace = normalize_path(&crate::tools::file_edit::display_path(workspace));
    let trimmed = normalized.trim_start_matches("./");
    let is_absolute = Path::new(&normalized).is_absolute() || has_windows_drive(&normalized);
    if is_absolute {
        let lower_path = normalized.to_ascii_lowercase();
        let lower_root = workspace.trim_end_matches('/').to_ascii_lowercase();
        if lower_path.starts_with(&format!("{lower_root}/")) {
            return normalized[workspace.trim_end_matches('/').len() + 1..].to_owned();
        }
    }
    trimmed.to_owned()
}

fn normalize_path(path: &str) -> String {
    let mut value = path.replace('\\', "/");
    if let Some(rest) = value.strip_prefix("//?/UNC/") {
        value = format!("//{rest}");
    } else if let Some(rest) = value.strip_prefix("//?/") {
        value = rest.to_owned();
    }
    let prefix = if value.starts_with("//") { "//" } else if value.starts_with('/') { "/" } else { "" };
    let components = value.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>();
    format!("{prefix}{}", components.join("/"))
}

fn has_windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\')
}

const KNOWLEDGE_FILE_EXTENSIONS: &[&str] = &["rs","ts","tsx","js","jsx","py","go","java","kt","swift","c","h","cpp","hpp","cs","rb","php","vue","svelte","md","txt","rst","docx","xlsx","xls","pptx","pdf","csv","tsv","sql","json","yaml","yml","toml","xml","html","ini","conf"];

fn is_knowledge_path(path: &str) -> bool {
    is_source_path(path) || Path::new(path).extension().and_then(|ext| ext.to_str()).is_some_and(|ext| KNOWLEDGE_FILE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

pub(super) fn is_source_path(path: &str) -> bool {
    Path::new(path).extension().and_then(|ext| ext.to_str()).is_some_and(|ext| SOURCE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}


pub(super) fn is_worth_archiving(card: &TurnEvidenceCard) -> bool {
    if !card.edited_files.is_empty() || card.read_files.len() >= 2 { return true; }
    if !card.touched_resources.is_empty() && card.assistant_summary.chars().count() >= 80 { return true; }
    let summary = card.assistant_summary.to_lowercase();
    summary.chars().count() >= 220 && ["结论","决定","确定","方案","规则","规范","流程","定义","边界","约束","口径","指标","根因","原因是","排障","对比","架构","数据流","协议","decision","policy","rule","workflow","spec","conclusion","root cause","definition","architecture"]
        .iter().any(|needle| summary.contains(&needle.to_lowercase()))
}

fn persist(conn: &Connection, card: &TurnEvidenceCard) -> Result<()> {
    let read = serde_json::to_string(&card.read_files)?;
    let edited = serde_json::to_string(&card.edited_files)?;
    let symbols = serde_json::to_string(&card.touched_symbols)?;
    let errors = serde_json::to_string(&card.key_errors)?;
    let touched = serde_json::to_string(&card.touched_blueprint)?;
    let resources = serde_json::to_string(&card.touched_resources)?;
    conn.execute(
        "INSERT INTO blueprint_turn_evidence(task_id,turn,workspace,start_seq,end_seq,user_intent,read_files_json,edited_files_json,touched_symbols_json,key_errors_json,assistant_summary,worth_archiving,archivist_status,touched_blueprint_json,undo_id,updated_at,touched_resources_json,verification_json,change_summary_json)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,CURRENT_TIMESTAMP,?16,?17,?18)
         ON CONFLICT(task_id,turn) DO UPDATE SET workspace=excluded.workspace,start_seq=excluded.start_seq,end_seq=excluded.end_seq,user_intent=excluded.user_intent,read_files_json=excluded.read_files_json,edited_files_json=excluded.edited_files_json,touched_symbols_json=excluded.touched_symbols_json,key_errors_json=excluded.key_errors_json,assistant_summary=excluded.assistant_summary,worth_archiving=excluded.worth_archiving,archivist_status=excluded.archivist_status,touched_resources_json=excluded.touched_resources_json,
           verification_json=excluded.verification_json,change_summary_json=excluded.change_summary_json,updated_at=CURRENT_TIMESTAMP",
        params![card.task_id, card.turn as i64, card.workspace, card.start_seq, card.end_seq, card.user_intent, read, edited, symbols, errors, card.assistant_summary, card.worth_archiving, card.archivist_status, touched, card.undo_id, resources, serde_json::to_string(&card.verification)?, serde_json::to_string(&card.change_summary)?],
    )?;
    Ok(())
}

fn attachment_names(data: &Value) -> Vec<String> {
    let mut names = BTreeSet::new();
    let raw = data.to_string();
    for ext in ["docx","xlsx","xls","pptx","pdf","md","txt","csv","png","jpg","jpeg"] {
        for token in raw.split_whitespace() {
            let token = token.trim_matches(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '.' | '_' | '-' | '/'));
            if token.to_ascii_lowercase().ends_with(&format!(".{ext}")) { names.insert(token.to_owned()); }
        }
    }
    names.into_iter().take(12).collect()
}

fn clip(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let mut value = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() { value.push('…'); }
    value
}

fn text_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(" "),
        Value::Object(map) => map.get("content").map(text_value).unwrap_or_else(|| serde_json::to_string(value).unwrap_or_default()),
        _ => String::new(),
    }
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values.into_iter().filter(|item| seen.insert(item.clone())).collect()
}

// Preserve the outcome (often the last paragraph) as well as the main conclusion.
fn ends(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max { return text.to_owned(); }
    let tail = max / 3;
    let head = max - tail;
    format!("{}\n…\n{}", text.chars().take(head).collect::<String>(), text.chars().skip(count-tail).collect::<String>())
}

fn fit_card(card: &mut TurnEvidenceCard) {
    let limit = if card.edited_files.is_empty() { CARD_LIMIT / 2 } else { CARD_LIMIT };
    let mut excess = serde_json::to_vec(card).unwrap_or_default().len().saturating_sub(limit);
    // Charge the serialized size (including escaping); do not serialize the entire card per pop.
    for group in [&mut card.read_files, &mut card.touched_resources, &mut card.key_errors,
        &mut card.change_summary, &mut card.touched_symbols, &mut card.verification, &mut card.edited_files] {
        while excess > 0 {
            let Some(item) = group.pop() else { break };
            let cost = serde_json::to_vec(&item).unwrap_or_default().len() + usize::from(!group.is_empty());
            excess = excess.saturating_sub(cost);
        }
    }
    while excess > 0 && card.assistant_summary.chars().count() > 16 {
        card.assistant_summary = ends(&card.assistant_summary, card.assistant_summary.chars().count() * 3 / 4);
        excess = serde_json::to_vec(card).unwrap_or_default().len().saturating_sub(limit);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::path::PathBuf;

    fn fixture() -> (Connection, PathBuf) {
        let root = std::env::temp_dir().join(format!("turn-evidence-{}", crate::server::agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let conn = crate::server::agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('task','test','fake','completed',0,0)", []).unwrap();
        (conn, root)
    }

    fn insert(conn: &Connection, seq: i64, kind: &str, value: Value) {
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data,node_id) VALUES('task',?1,?1,?2,?3,'request')",
            params![seq, kind, value.to_string()]).unwrap();
    }

    #[test]
    fn extracts_paths_errors_and_summary_and_normalizes_windows_paths() {
        let (conn, root) = fixture();
        insert(&conn, 1, "user/message", json!({"turn":1,"message":{"content":"Fix the parser"}}));
        insert(&conn, 2, "tool/call", json!({"turn":1,"name":"io.read","callId":"r","arguments":{"path":r"C:\\repo\\src\\parser.rs","start_line":12,"end_line":30}}));
        insert(&conn, 3, "tool/call", json!({"turn":1,"name":"io.apply_edits","callId":"w","arguments":{"files":[{"path":r"\\?\C:\\repo\\src\\parser.rs"}]}}));
        insert(&conn, 4, "tool/result", json!({"message":{"toolCallId":"w"},"meta":{"result":{"files":[{"path":r"\\?\C:\repo\src\parser.rs","changed":true}]}}}));
        insert(&conn, 5, "tool/call", json!({"turn":1,"name":"io.search","callId":"s","arguments":{"paths":["src/other.rs",{"path":"src/windows.rs"}]}}));
        insert(&conn, 6, "tool/call", json!({"turn":1,"name":"process.exec_command","callId":"p","arguments":{"cmd":"cargo test"}}));
        insert(&conn, 7, "tool/result", json!({"message":{"toolCallId":"p","isError":false},"meta":{"result":{"exit_code":101,"stderr":"parser test failed"}}}));
        insert(&conn, 8, "assistant/message", json!({"turn":1,"message":{"content":"Fixed the parser architecture and verified the failure."}}));
        let card = extract_turn_evidence(&conn, Path::new(r"C:\repo"), "task", 1).unwrap();
        assert_eq!(card.read_files, ["src/other.rs", "src/parser.rs", "src/windows.rs"]);
        assert_eq!(card.edited_files, ["src/parser.rs"]);
        assert_eq!(card.workspace, "C:/repo");
        assert!(card.key_errors.iter().any(|error| error.contains("101") && error.contains("parser test failed")));
        assert!(card.assistant_summary.contains("parser architecture"));
        assert!(card.worth_archiving);
        assert_eq!(serde_json::to_vec(&card).unwrap().len() <= CARD_LIMIT, true);
        let stored: i64 = conn.query_row("SELECT COUNT(*) FROM blueprint_turn_evidence WHERE task_id='task' AND turn=1", [], |r| r.get(0)).unwrap();
        assert_eq!(stored, 1);
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn batch_records_only_persisted_successes_and_recovers_async_checks() {
        let (conn, root) = fixture();
        insert(&conn, 1, "user/message", json!({"turn":1,"message":{"content":"修复预览"}}));
        let files = json!([{"path":"app.rs","edits":[{"new_text":"pub fn show_file() {}"}]},
            {"path":"failed.rs"},{"path":"unchanged.rs"}]);
        insert(&conn, 2, "tool/call", json!({"name":"apply_edits","callId":"e","arguments":json!({"files":files}).to_string()}));
        insert(&conn, 3, "tool/result", json!({"message":{"toolCallId":"e"},"meta":{"result":{"files":[
            {"path":"app.rs","changed":true},{"path":"failed.rs","error":"stale"},{"path":"unchanged.rs","changed":false}]}}}));
        insert(&conn, 4, "tool/call", json!({"name":"write_file","callId":"fail","arguments":{"path":"bad.rs"}}));
        insert(&conn, 5, "tool/result", json!({"message":{"toolCallId":"fail","isError":true,"content":"write failed"}}));
        insert(&conn, 6, "tool/call", json!({"name":"exec_command","callId":"test","arguments":{"cmd":"cargo test"}}));
        insert(&conn, 7, "tool/result", json!({"message":{"toolCallId":"test"},"meta":{"result":{"session_id":"job","running":true}}}));
        insert(&conn, 8, "tool/call", json!({"name":"write_stdin","callId":"wait","arguments":{"session_id":"job"}}));
        insert(&conn, 9, "tool/result", json!({"message":{"toolCallId":"wait"},"meta":{"result":{"exit_code":0,"stdout":"test result: ok. 4 passed; 0 failed"}}}));
        insert(&conn, 10, "tool/call", json!({"name":"verify_check","callId":"check"}));
        insert(&conn, 11, "tool/result", json!({"message":{"toolCallId":"check"},"meta":{"result":{"ok":false,"error_count":2}}}));
        insert(&conn, 12, "assistant/message", json!({"message":{"content":"处理中"}}));
        let answer = format!("开头{}结论：已验证", "测试".repeat(4000));
        insert(&conn, 13, "assistant/message", json!({"message":{"content":answer}}));
        let card = extract_turn_evidence(&conn, &root, "task", 1).unwrap();
        assert_eq!(card.edited_files, ["app.rs"]);
        assert_eq!(card.touched_symbols, ["app.rs::show_file"]);
        assert!(card.assistant_summary.starts_with("开头") && card.assistant_summary.ends_with("结论：已验证"));
        assert_eq!(card.verification.len(), 2);
        assert!(card.verification[0].contains("cargo test exit=0 test result: ok. 4 passed"));
        assert!(card.verification[1].contains("error_count=2"));
        let saved = read_or_extract(&conn, &root, "task", 1).unwrap();
        assert_eq!(saved.verification, card.verification);
        assert_eq!(saved.change_summary, card.change_summary);
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn snapshot_diff_ignores_line_shifts_and_restricts_archivist_reads() {
        let (conn, root) = fixture();
        let old = "fn unchanged() {}\nfn work() { let _ = 1; }\nfn gone() {}";
        let new = "fn added() {}\nfn unchanged() {}\nfn work() { let _ = 2; }";
        conn.execute("INSERT INTO agent_file_changes(task_id,turn,path,before_bytes,after_bytes,before_exists,after_exists,added,deleted,binary,coarse,unavailable) VALUES('task',1,'app.rs',?1,?2,1,1,2,2,0,0,0)", params![old.as_bytes(),new.as_bytes()]).unwrap();
        insert(&conn, 1, "user/message", json!({"turn":1,"message":{"content":"edit"}}));
        insert(&conn, 2, "workspace/changes", json!({"turn":1,"files":[{"path":"temporary.rs"}]}));
        insert(&conn, 3, "workspace/changes", json!({"turn":1,"complete":true,"files":[{"path":"app.rs","added":2,"deleted":2},{"path":"temporary.rs","reverted":true}]}));
        insert(&conn, 4, "workspace/changes", json!({"turn":2,"files":[{"path":"unrelated.rs"}]}));
        let card = extract_turn_evidence(&conn, &root, "task", 1).unwrap();
        assert_eq!(card.edited_files, ["app.rs"]);
        assert_eq!(card.touched_symbols, ["app.rs::added", "app.rs::work"]);
        assert!(card.change_summary[0].contains("+added:1 ~work:3 -gone:3"));
        conn.execute("INSERT INTO blueprint_archivist_tasks(child_task_id,parent_task_id,turn) VALUES('child','task',1)", []).unwrap();
        let read = |child, path, end| changes::read_snapshot(&conn, child, &json!({"path":path,"start_line":1,"end_line":end}));
        assert_eq!(read("child", "app.rs", 1).unwrap()["content"], "fn added() {}");
        assert!(read("other", "app.rs", 1).is_err());
        for path in ["other.rs", "../app.rs", r"C:\app.rs", r"\\?\C:\app.rs", r"..\app.rs"] {
            assert!(read("child", path, 1).is_err());
        }
        assert!(read("child", "app.rs", 61).is_err());
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn noisy_reads_are_discarded_before_summary_and_verification() {
        let mut card = TurnEvidenceCard {
            read_files: (0..100).map(|i| format!("{i}{}.rs", "长路径".repeat(140))).collect(),
            edited_files: vec!["app.rs".into()],
            assistant_summary: "最终结论".repeat(800),
            verification: vec!["cargo test exit=0".into()],
            ..Default::default()
        };
        fit_card(&mut card);
        assert!(serde_json::to_vec(&card).unwrap().len() <= CARD_LIMIT);
        assert_eq!(card.assistant_summary, "最终结论".repeat(800));
        assert_eq!(card.verification, ["cargo test exit=0"]);
        assert_eq!(card.edited_files, ["app.rs"]);
    }

    #[test]
    fn skips_small_talk_without_source_touches() {
        let (conn, root) = fixture();
        insert(&conn, 1, "user/message", json!({"turn":1,"message":{"content":"Hello"}}));
        insert(&conn, 2, "assistant/message", json!({"turn":1,"message":{"content":"Hi there!"}}));
        let card = extract_turn_evidence(&conn, &root, "task", 1).unwrap();
        assert!(!card.worth_archiving);
        assert_eq!(card.archivist_status, "skipped");
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }


    #[test]
    fn task_turns_reports_archive_state_and_touched_blueprint_items() {
        let (conn, root) = fixture();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO blueprint_turn_evidence(task_id,turn,workspace,start_seq,end_seq,user_intent,assistant_summary,worth_archiving,archivist_status,touched_blueprint_json) VALUES('task',2,'/work',1,9,'update graph','summary',1,'applied',?1)",
            [json!({"touched_nodes":["app.Auth"],"touched_edges":["auth->store"]}).to_string()],
        ).unwrap();
        let result = task_turns(&conn, "task").unwrap();
        assert_eq!(result["turns"][0]["status"], "applied");
        assert_eq!(result["turns"][0]["touched_nodes"][0], "app.Auth");
        assert_eq!(result["turns"][0]["touched_edges"][0], "auth->store");
        let card = read_or_extract(&conn, Path::new("/work"), "task", 2).unwrap();
        assert!(card.touched_blueprint.contains(&"app.Auth".to_owned()));
        assert!(card.touched_blueprint.contains(&"auth->store".to_owned()));
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn path_normalization_handles_verbatim_unc_and_relative_paths() {
        assert_eq!(normalize_path(r"\\?\C:\repo\src\main.rs"), "C:/repo/src/main.rs");
        assert_eq!(normalize_path(r"\\?\UNC\server\share\a.rs"), "//server/share/a.rs");
        assert_eq!(workspace_path(Path::new(r"C:\repo"), r"c:\REPO\src\lib.rs"), "src/lib.rs");
        assert_eq!(workspace_path(Path::new("/work/repo"), "./src/lib.rs"), "src/lib.rs");
    }

    #[test]
    fn fit_card_truncates_multibyte_chinese_summary_without_panicking() {
        let mut card = TurnEvidenceCard {
            task_id: "task".into(),
            turn: 1,
            workspace: "D:/repo".into(),
            start_seq: 1,
            end_seq: 10,
            user_intent: "梳理同步链路".into(),
            full_reads: BTreeSet::new(),
            read_files: (0..40).map(|i| format!("desktop-iced/src/app/file_{i}.rs")).collect(),
            edited_files: Vec::new(),
            verification: Vec::new(),
            change_summary: Vec::new(),
            touched_symbols: (0..40).map(|i| format!("sym_{i}")).collect(),
            touched_resources: Vec::new(),
            key_errors: Vec::new(),
            assistant_summary: "理清了两条链路：动作总线与界面热同步。".repeat(300),
            touched_blueprint: Vec::new(),
            worth_archiving: true,
            archivist_status: "pending".into(),
            undo_id: None,
        };
        fit_card(&mut card);
        assert!(serde_json::to_vec(&card).unwrap().len() <= CARD_LIMIT);
    }
}

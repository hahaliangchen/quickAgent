//! Read-only, secret-free self-diagnostics for the active QuickAgent session.
//!
//! Exposed to the agent as `session.diagnostics(args?)` so portable/installed
//! QuickAgent instances on Windows, Linux, and macOS can inspect their own
//! turn failures, model transport errors, runtime paths, and plugin health in
//! a single call without breaching workspace sandboxes or leaking secrets.

use super::Session;
use crate::server::agent_service;
use crate::tools::file_edit::display_path;
use anyhow::Result;
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: usize = 50;
/// Cap how many tail bytes we scan per transport JSONL log file so diagnostics
/// stay sub-10ms even on long-running days.
const TRANSPORT_LOG_TAIL_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ERROR_CHARS: usize = 1200;

fn truncate_chars(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}...(truncated)")
    } else {
        head
    }
}

fn extract_error_fields(data: &Value) -> (Option<String>, Option<String>) {
    let msg = data
        .pointer("/reason/error/message")
        .and_then(Value::as_str)
        .or_else(|| data.pointer("/reason/error").and_then(Value::as_str))
        .or_else(|| data.pointer("/reason/message").and_then(Value::as_str))
        .or_else(|| data.pointer("/error/message").and_then(Value::as_str))
        .or_else(|| data.get("error").and_then(Value::as_str))
        .or_else(|| data.get("message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, MAX_ERROR_CHARS));
    let code = data
        .pointer("/reason/error/code")
        .and_then(Value::as_str)
        .or_else(|| data.get("code").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    (msg, code)
}

fn proxy_env_names() -> Vec<&'static str> {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ]
    .into_iter()
    .filter(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
    .collect()
}

fn read_recent_task_failures(
    state_root: &Path,
    task_id: &str,
    limit: usize,
) -> (Option<String>, Vec<Value>) {
    let Ok(conn) = agent_service::open_db(state_root) else {
        return (None, Vec::new());
    };
    let task_status: Option<String> = conn
        .query_row(
            "SELECT status FROM agent_tasks WHERE id = ?1",
            [task_id],
            |row| row.get(0),
        )
        .ok();

    // Scan recent events for this task in reverse seq order so we find turn/end
    // failures, task/error events, and error tool/results quickly.
    let mut failures = Vec::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT seq, timestamp, kind, data
         FROM agent_task_events
         WHERE task_id = ?1
           AND kind IN ('turn/end', 'task/error', 'error', 'tool/result')
         ORDER BY seq DESC
         LIMIT 200",
    ) else {
        return (task_status, failures);
    };
    let Ok(rows) = stmt.query_map([task_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    }) else {
        return (task_status, failures);
    };

    for row in rows.flatten() {
        if failures.len() >= limit {
            break;
        }
        let (seq, time, kind, raw_data) = row;
        let Ok(data) = serde_json::from_str::<Value>(&raw_data) else {
            continue;
        };
        let reason_kind = data
            .get("reason")
            .and_then(|v| v.as_str().or_else(|| v.get("kind").and_then(Value::as_str)));
        let is_failure = match kind.as_str() {
            "turn/end" => {
                matches!(reason_kind, Some("error" | "failed" | "interrupted"))
                    || extract_error_fields(&data).0.is_some()
            }
            "task/error" | "error" => true,
            "tool/result" => {
                data.get("isError").and_then(Value::as_bool).unwrap_or(false)
                    || data.get("is_error").and_then(Value::as_bool).unwrap_or(false)
                    || data.get("error").is_some_and(|v| !v.is_null())
            }
            _ => false,
        };
        if !is_failure {
            continue;
        }
        let (msg, code) = extract_error_fields(&data);
        let fallback_err = msg.unwrap_or_else(|| match reason_kind {
            Some(rk) => format!("turn ended with reason={rk}"),
            None => format!("{kind} failure"),
        });
        failures.push(json!({
            "seq": seq,
            "time": time,
            "kind": kind,
            "turn": data.get("turn").and_then(Value::as_u64),
            "tool": data.get("name").or_else(|| data.get("tool")).and_then(Value::as_str),
            "reason_kind": reason_kind,
            "code": code,
            "error": fallback_err,
        }));
    }
    failures.reverse();
    (task_status, failures)
}

fn read_recent_failed_tasks(state_root: &Path, limit: usize) -> Vec<Value> {
    let Ok(conn) = agent_service::open_db(state_root) else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, status, model, updated_at
         FROM agent_tasks
         WHERE status IN ('failed', 'error', 'interrupted')
         ORDER BY updated_at DESC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([limit as i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
        ))
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (task_id, status, model, updated_at) in rows.flatten() {
        let last_error: Option<String> = conn
            .query_row(
                "SELECT data FROM agent_task_events
                 WHERE task_id = ?1 AND kind IN ('turn/end', 'task/error', 'error')
                 ORDER BY seq DESC LIMIT 1",
                [&task_id],
                |row| row.get::<_, String>(0),
            )
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| extract_error_fields(&v).0);
        out.push(json!({
            "task_id": task_id,
            "status": status,
            "model": model,
            "updated_at": updated_at,
            "last_error": last_error,
        }));
    }
    out
}

fn read_tail_lines(path: &Path, max_bytes: u64) -> Vec<String> {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = file.metadata() else {
        return Vec::new();
    };
    let len = meta.len();
    let skip_first_partial = len > max_bytes;
    if skip_first_partial && file.seek(SeekFrom::Start(len - max_bytes)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if skip_first_partial && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

/// Read recent sanitized model transport entries for `task_id` from
/// `<state_root>/logs/model-requests-YYYY-MM-DD.jsonl` (newest first, up to `limit`).
pub(crate) fn read_recent_transport_records(
    state_root: &Path,
    task_id: Option<&str>,
    limit: usize,
) -> (PathBuf, Vec<Value>) {
    let logs_dir = state_root.join("logs");
    let mut log_files: Vec<PathBuf> = std::fs::read_dir(&logs_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("model-requests-") && n.ends_with(".jsonl"))
        })
        .collect();
    // Lexicographical descending on `model-requests-YYYY-MM-DD.jsonl` gives newest day first.
    log_files.sort();
    log_files.reverse();

    let mut matched = Vec::new();
    for file in log_files.into_iter().take(3) {
        if matched.len() >= limit {
            break;
        }
        let lines = read_tail_lines(&file, TRANSPORT_LOG_TAIL_BYTES);
        for line in lines.into_iter().rev() {
            if matched.len() >= limit {
                break;
            }
            if let Some(tid) = task_id
                && !line.contains(tid)
            {
                continue;
            }
            let Ok(record) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(tid) = task_id
                && record.pointer("/identity/task_id").and_then(Value::as_str) != Some(tid)
            {
                continue;
            }
            // Keep high-signal lifecycle stages (skip noisy per-chunk/first_byte duplicates
            // when summarizing unless there are errors).
            let stage = record.get("stage").and_then(Value::as_str).unwrap_or("");
            if !matches!(
                stage,
                "finished" | "completed" | "response_headers" | "waiting" | "body_eof"
            ) {
                continue;
            }
            matched.push(json!({
                "time": record["time"],
                "stage": stage,
                "turn": record.pointer("/identity/turn"),
                "step": record.pointer("/identity/step"),
                "actor": record.pointer("/identity/actor"),
                "provider": record.pointer("/identity/provider"),
                "model": record.pointer("/identity/model"),
                "attempt": record.pointer("/identity/attempt"),
                "phase": record.pointer("/transport/phase"),
                "elapsed_ms": record.pointer("/transport/elapsed_ms"),
                "http": record.pointer("/transport/http"),
                "status": record.pointer("/detail/status"),
                "error_chain": record.pointer("/detail/error_chain"),
                "cache_hit_pct": record.pointer("/detail/cache_hit_pct"),
            }));
        }
    }
    matched.reverse();
    (logs_dir, matched)
}

fn collect_plugins_health(s: &Session<'_>) -> Vec<Value> {
    let Some(catalog) = &s.state.tool_catalog else {
        return Vec::new();
    };
    catalog
        .packages
        .catalog()
        .as_array()
        .into_iter()
        .flatten()
        .map(|pkg| {
            json!({
                "id": pkg["id"],
                "title": pkg["title"],
                "origin": pkg["origin"],
                "enabled": pkg["enabled"],
                "remote": pkg["remote"],
                "mcp": pkg["mcp"],
                "tool_count": pkg["tools"].as_array().map_or(0, Vec::len),
            })
        })
        .collect()
}

pub(super) fn collect(s: &Session<'_>, args: &Value) -> Result<Value> {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, MAX_LIMIT))
        .unwrap_or(DEFAULT_LIMIT);
    let include_transport = args
        .get("include_transport")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let include_plugins = args
        .get("include_plugins")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let include_all_tasks = args
        .get("include_all_tasks")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let target_task = args
        .get("task_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(s.task);

    let state_root = s.state.workspace.root();
    let state_db_exists = state_root
        .join(".codex-workspace-mcp")
        .join("codex_state.db")
        .is_file();
    let task_workspace = crate::context::session_browser::task_workspace(state_root, target_task)
        .ok()
        .map(|p| display_path(&p));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(display_path));
    let resources_dir = display_path(&crate::resources::root());
    let endpoint_mode = s
        .state
        .provider_routes
        .get(&s.state.provider_name)
        .map(|route| {
            if route.responses {
                "responses"
            } else if route.messages {
                "messages"
            } else {
                "chat/completions"
            }
        })
        .unwrap_or("chat/completions");

    let (task_status, recent_failures) = read_recent_task_failures(state_root, target_task, limit);
    let (logs_dir, recent_transport) = if include_transport {
        read_recent_transport_records(state_root, Some(target_task), limit)
    } else {
        (state_root.join("logs"), Vec::new())
    };
    let plugins = if include_plugins {
        collect_plugins_health(s)
    } else {
        Vec::new()
    };

    let identity = crate::tools::sys_info::runtime_identity();
    let mut result = json!({
        "app_name": identity.app_name,
        "app_version": env!("CARGO_PKG_VERSION"),
        "pid": identity.pid,
        "listen_addr": identity.listen_addr,
        "port": identity.port,
        "base_url": identity.base_url,
        "mcp_listen_addr": identity.mcp_listen_addr,
        "mcp_port": identity.mcp_port,
        "launch_mode": identity.launch_mode,
        "isolated": identity.isolated,
        "uptime_secs": identity.uptime_secs,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "task_id": target_task,
        "turn": s.turn,
        "provider": s.state.provider_name,
        "model": s.model,
        "endpoint_mode": endpoint_mode,
        "paths": {
            "exe_dir": exe_dir,
            "resources_dir": resources_dir,
            "state_root": display_path(state_root),
            "logs_dir": display_path(&logs_dir),
            "state_db_exists": state_db_exists,
            "task_workspace": task_workspace,
        },
        "proxy_env_names": proxy_env_names(),
        "task_status": task_status,
        "recent_failures": recent_failures,
        "recent_transport": recent_transport,
        "plugins": plugins,
    });
    if include_all_tasks {
        result["recent_failed_tasks"] = json!(read_recent_failed_tasks(state_root, limit));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::agent_service;

    #[test]
    fn diagnostics_reads_current_task_failures_and_transport_logs_without_leaking_other_tasks() {
        let root = std::env::temp_dir().join(format!("sess-diag-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let state = agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        let conn = agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t-self','secret prompt self','gpt-6.2-sol','failed',1,10)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t-other','TOP_SECRET_OTHER_PROMPT','gpt-6.2-sol','failed',1,20)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES ('t-self',1,100,'turn/end',?1)",
            [json!({
                "turn": 1,
                "reason": {
                    "kind": "error",
                    "error": { "message": "HTTP 404 Not Found: model `bad-model` does not exist", "code": "WORKER_FAILED" }
                }
            }).to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES ('t-other',1,101,'turn/end',?1)",
            [json!({
                "turn": 1,
                "reason": { "kind": "error", "error": { "message": "other task failure" } }
            }).to_string()],
        )
        .unwrap();
        drop(conn);

        // Write sanitized transport log entries for both tasks.
        let logs_dir = root.join("logs");
        std::fs::create_dir_all(&logs_dir).unwrap();
        let log_file = logs_dir.join("model-requests-2026-12-07.jsonl");
        let lines = [
            json!({
                "time": "2026-12-07T08:00:01Z",
                "event": "model_transport",
                "identity": {"task_id": "t-self", "turn": 1, "step": 1, "actor": "agent", "provider": "subapi", "model": "bad-model"},
                "stage": "finished",
                "transport": {"phase": "http_error_body", "elapsed_ms": 6120, "http": {"status": 404, "headers": {"x-request-id": "req-404"}}},
                "detail": {"status": "error", "error_chain": [{"kind": "http_status", "status": 404}]}
            }),
            json!({
                "time": "2026-12-07T08:00:02Z",
                "event": "model_transport",
                "identity": {"task_id": "t-other", "turn": 1, "step": 1, "actor": "agent", "provider": "subapi", "model": "other"},
                "stage": "finished",
                "transport": {"phase": "http_error_body", "elapsed_ms": 500, "http": {"status": 500}},
                "detail": {"status": "error", "error_chain": [{"kind": "http_status", "status": 500}]}
            }),
        ];
        std::fs::write(
            &log_file,
            format!("{}\n{}\n", lines[0], lines[1]),
        )
        .unwrap();

        let cancel = tokio_util::sync::CancellationToken::new();
        let session = Session {
            agent_id: None,
            task_node_id: None,
            plugin: None,
            state: &state,
            task: "t-self",
            model: "bad-model",
            turn: 2,
            cancel: &cancel,
            ban_execution: false,
            scope: "main".into(),
            parent: None,
            input_budget: 100_000,
        };

        let out = collect(&session, &json!({"limit": 5})).unwrap();
        let serialized = out.to_string();
        assert!(!serialized.contains("TOP_SECRET_OTHER_PROMPT"));
        assert!(!serialized.contains("other task failure"));
        assert_eq!(out["app_name"], "QuickAgent");
        assert_eq!(out["pid"], std::process::id());
        assert!(out["uptime_secs"].is_u64());
        assert_eq!(out["task_id"], "t-self");
        assert_eq!(out["task_status"], "failed");
        assert_eq!(out["paths"]["state_db_exists"], true);
        let failures = out["recent_failures"].as_array().unwrap();
        assert_eq!(failures.len(), 1);
        assert!(failures[0]["error"].as_str().unwrap().contains("HTTP 404"));
        let transport = out["recent_transport"].as_array().unwrap();
        assert_eq!(transport.len(), 1);
        assert_eq!(transport[0]["http"]["status"], 404);
        assert_eq!(transport[0]["http"]["headers"]["x-request-id"], "req-404");

        // Explicit `task_id` allows targeted cross-session self-diagnostics without leaking prompts.
        let other = collect(&session, &json!({"task_id": "t-other", "limit": 5})).unwrap();
        assert!(!other.to_string().contains("TOP_SECRET_OTHER_PROMPT"));
        assert_eq!(other["task_id"], "t-other");
        assert_eq!(other["recent_failures"].as_array().unwrap().len(), 1);
        assert!(
            other["recent_failures"][0]["error"]
                .as_str()
                .unwrap()
                .contains("other task failure")
        );
        assert_eq!(other["recent_transport"][0]["http"]["status"], 500);

        // With include_all_tasks: true, recent failed task summaries appear, STILL without prompts.
        let all = collect(&session, &json!({"include_all_tasks": true})).unwrap();
        assert!(!all.to_string().contains("TOP_SECRET_OTHER_PROMPT"));
        assert_eq!(all["recent_failed_tasks"].as_array().unwrap().len(), 2);

        std::fs::remove_dir_all(root).unwrap();
    }
}

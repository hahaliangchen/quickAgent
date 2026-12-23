//! A conversation is one root. The event log is authoritative, not the current
//! frame cache: a historical page must not observe later frame transitions.
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

mod projection;
pub(crate) mod route;
pub(crate) use projection::store;
#[cfg(test)]
mod cache_tests;
const LOG_SQL: &str = "SELECT seq,timestamp,kind,node_id,tree_meta,
                CASE WHEN tree_meta IS NULL OR kind IN ('context/usage','turn/end') THEN data END
         FROM agent_task_events WHERE task_id=?1 AND seq<=?2 AND seq>?3 ORDER BY seq";

fn decode(row: &rusqlite::Row<'_>, kind: &str) -> Result<(Value, Value)> {
    let payload = row
        .get_ref(5)?
        .as_str_or_null()?
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_default();
    let meta = match row.get_ref(4)?.as_str_or_null()? {
        Some(raw) => serde_json::from_str(raw)?,
        None => metadata(kind, &payload),
    };
    Ok((meta, payload))
}
#[cfg(test)]
mod tests;

/// Store only routing fields alongside the immutable event. In particular don't
/// duplicate tool arguments, message bodies, output, or model input. Legacy and
/// imported rows have NULL here and use the same projection on read.
pub(crate) fn metadata(kind: &str, data: &Value) -> Value {
    let mut meta = json!({});
    for key in ["turn", "step"] {
        if let Some(n) = data[key].as_u64() {
            meta[key] = json!(n);
        }
    }
    let mut copy = |key: &str, value: &Value| {
        if let Some(id) = value.as_str().filter(|id| !id.is_empty()) {
            meta[key] = json!(id);
        }
    };
    copy("frame", &data["task_node_id"]);
    match kind {
        "turn/end" => copy("status", &data["reason"]["kind"]),
        "tool/call" => {
            copy("call", &data["callId"]);
            copy("name", &data["name"]);
        }
        "tool/result" | "tool/async_result" => {
            copy("call", &data["message"]["toolCallId"]);
            copy("call", &data["meta"]["result"]["original_call_id"]);
            copy("call", &data["original_call_id"]);
            let result = &data["meta"]["result"];
            let status = if data["message"]["isError"] == true
                || result["ok"] == false
                || result["status"] == "failed"
            {
                "failed"
            } else if result["status"] == "pending" {
                "pending"
            } else {
                "returned"
            };
            meta["status"] = json!(status);
        }
        k if k.starts_with("task/node_") => {
            copy("frame", &data["node_id"]);
            copy("parent", &data["parent_id"]);
            copy("status", &data["status"]);
        }
        _ => {}
    }
    meta
}

pub(super) fn read(conn: &Connection, task: &str, args: &Value, snapshot: i64) -> Result<Value> {
    ensure!(
        args["scope"].as_str().is_none_or(|s| s == "conversation"),
        "tree requires conversation scope"
    );
    for key in [
        "event_seq",
        "before_seq",
        "query",
        "turn",
        "node_id",
        "role",
        "request_id",
        "programs",
    ] {
        ensure!(
            args[key].is_null(),
            "tree uses tree_id and after_seq, not {key}"
        );
    }
    let target = args["task_id"].as_str().unwrap_or(task);
    let selected = args["tree_id"].as_str().unwrap_or("session");
    let limit = args["limit"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
    let after = args["after_seq"].as_i64().unwrap_or(-1);
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_tasks WHERE id=?1)",
        [target],
        |r| r.get(0),
    )?;
    ensure!(exists, "Conversation not found in this workspace: {target}");
    if let Some(page) = store::page(&tx, target, selected, snapshot, after, limit)? {
        tx.commit()?;
        return Ok(page);
    }
    let mut tree = projection::Tree::new(selected, after, limit);
    // Stream narrow rows. A page retains branch summaries and at most limit+1
    // direct entries, not the transcript. No join to mutable agent_task_nodes.
    let mut stmt = tx.prepare(LOG_SQL)?;
    let mut rows = stmt.query(params![target, snapshot, -1])?;
    while let Some(row) = rows.next()? {
        let kind = row.get_ref(2)?.as_str()?;
        let (meta, payload) = decode(row, kind)?;
        tree.observe(
            row.get(0)?,
            row.get(1)?,
            kind,
            row.get_ref(3)?.as_str_or_null()?,
            &meta,
            &payload,
        );
    }
    tree.page(target, snapshot)
}

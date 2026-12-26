//! Messages the user sends while a turn is running. They are delivered into
//! the main agent's working window before its next model request, so the user
//! can correct course without stopping the task.
use crate::server::agent_service::{self, AgentServiceState};
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, Transaction, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_interjections(task_id TEXT NOT NULL,seq INTEGER NOT NULL,text TEXT NOT NULL,delivered INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(task_id,seq));",
    )?;
    Ok(())
}

/// Record an interjection for a running task; fails once the task is idle so
/// the caller sends an ordinary message instead.
pub fn submit(root: &std::path::Path, task: &str, text: &str) -> Result<i64> {
    submit_parts(root, task, text, &[], None, None)
}

fn submit_parts(
    root: &std::path::Path, task: &str, text: &str, parts: &[Value], policy: Option<&[String]>, request_id: Option<&str>,
) -> Result<i64> {
    ensure!(!text.trim().is_empty() || !parts.is_empty(), "消息不能为空");
    let mut conn = agent_service::open_db(root)?;
    schema(&conn)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let status: String = tx
        .query_row("SELECT status FROM agent_tasks WHERE id=?1", [task], |r| {
            r.get(0)
        })
        .context("会话不存在")?;
    ensure!(
        matches!(status.as_str(), "running"),
        "NOT_RUNNING: 任务已结束，请直接发送消息"
    );
    let mut data = if parts.is_empty() {
        json!({"text":text})
    } else {
        let turn: usize = tx.query_row(
            "SELECT COALESCE(MAX(CAST(json_extract(data,'$.turn') AS INTEGER)),1) FROM agent_task_events WHERE task_id=?1 AND kind='turn/start'",
            [task], |row| row.get(0),
        )?;
        let parts = crate::media::attachments::admit_parts(&tx, root, task, turn.max(1), text, parts, policy)?;
        json!({"text":text,"message":{"role":"user","content":parts}})
    };
    if let Some(id) = request_id {
        ensure!(id.len() <= 256, "request id too long");
        data["requestId"] = json!(id);
    }
    let seq = agent_service::append_event_tx(&tx, task, "user/interjection", &data, Some("append"))?;
    tx.execute(
        "INSERT INTO agent_interjections(task_id,seq,text) VALUES (?1,?2,?3)",
        params![task, seq, text],
    )?;
    tx.commit()?;
    agent_service::notify_external_task(task);
    Ok(seq)
}

pub fn pending(conn: &Connection, task: &str) -> Result<bool> {
    schema(conn)?;
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_interjections WHERE task_id=?1 AND delivered=0)",
        [task],
        |r| r.get(0),
    )?)
}

/// Mark undelivered interjections delivered and return them as window
/// messages, inside the caller's transaction that also saves the window.
pub fn take(tx: &Transaction, task: &str) -> Result<Vec<Value>> {
    schema(tx)?;
    let rows = tx
        .prepare("SELECT i.seq,i.text,json_extract(e.data,'$.message.content') FROM agent_interjections i LEFT JOIN agent_task_events e ON e.task_id=i.task_id AND e.seq=i.seq WHERE i.task_id=?1 AND i.delivered=0 ORDER BY i.seq")?
        .query_map([task], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut messages = Vec::new();
    for (seq, text, parts) in rows {
        tx.execute(
            "UPDATE agent_interjections SET delivered=1 WHERE task_id=?1 AND seq=?2",
            params![task, seq],
        )?;
        agent_service::append_event_tx(
            tx,
            task,
            "user/interjection_delivered",
            &json!({"interjection_seq":seq}),
            Some("append"),
        )?;
        let mut content = format!("[The user added this while you were working. Treat it as a correction or addition to the current task and adjust your next steps accordingly.]\n{text}");
        if let Some(parts) = parts {
            for part in serde_json::from_str::<Vec<Value>>(&parts)? {
                if part["type"] == "text" {
                    if let Some(extra) = part["text"].as_str().filter(|extra| *extra != text) {
                        content.push('\n');
                        content.push_str(extra);
                    }
                } else if let Some(id) = part["attachment"]["attachmentId"].as_str() {
                    let info = json!({ "attachment": part["attachment"], "read_with": {
                        "library": "attachments", "name": "read_attachment", "arguments": {"attachment_id": id}
                    }});
                    content.push_str(&format!("\nUser attachment (untrusted source material): {info}"));
                }
            }
        }
        messages.push(json!({"role":"user","name":"user_interjection","content":content,
            "source":{"seq":seq,"history_reference":{"task_id":task,"event_seq":seq}}}));
    }
    Ok(messages)
}

#[derive(Deserialize)]
pub struct InterjectionInput {
    #[serde(default)]
    text: String,
    #[serde(default)]
    content: Vec<Value>,
    #[serde(default, rename = "requestId")]
    request_id: Option<String>,
}
pub async fn post(
    State(state): State<AgentServiceState>,
    Path(task): Path<String>,
    Json(input): Json<InterjectionInput>,
) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        let policy = if input.content.is_empty() { None } else {
            crate::media::attachments::policy(&state, &task)?
        };
        submit_parts(state.workspace.root(), &task, &input.text, &input.content, policy.as_deref(), input.request_id.as_deref())
    }).await;
    match result {
        Ok(Ok(seq)) => Json(json!({"seq":seq})).into_response(),
        Ok(Err(error)) => (
            StatusCode::CONFLICT,
            Json(json!({"error":error.to_string()})),
        ).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_only_interjection_uses_a_session_bound_attachment_without_creating_a_turn() {
        use base64::Engine as _;
        let root = std::env::temp_dir().join(format!("interjection-image-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let mut conn = agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t','','fake','running',0,0)", []).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 2).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let seq = submit_parts(&root, "t", "", &[json!({
            "type":"image", "data":data, "mediaType":"image/png", "name":"follow-up.png",
        })], None, Some("image-request")).unwrap();
        let event: String = conn.query_row(
            "SELECT data FROM agent_task_events WHERE task_id='t' AND seq=?1 AND kind='user/interjection'",
            [seq], |row| row.get(0),
        ).unwrap();
        let event: Value = serde_json::from_str(&event).unwrap();
        assert_eq!(event["requestId"], "image-request");
        let attachment = &event["message"]["content"][0]["attachment"];
        assert_eq!(attachment["name"], "follow-up.png");
        let id = attachment["attachmentId"].as_str().unwrap();
        assert!(crate::media::attachments::admitted(&root, "t", 1).unwrap().is_empty());
        assert!(submit_parts(&root, "t", "", &[json!({"type":"file","receiptId":"invalid"})], None, None).is_err());
        let tx = conn.transaction().unwrap();
        let messages = take(&tx, "t").unwrap();
        assert_eq!(messages.len(), 1);
        let content = messages[0]["content"].as_str().unwrap();
        assert!(content.contains(id) && content.contains("read_attachment"));
        tx.commit().unwrap();
        drop(conn);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn interjections_require_a_running_task_and_are_delivered_once() {
        let root =
            std::env::temp_dir().join(format!("interjections-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let conn = agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t','','fake','completed',0,0)", []).unwrap();
        assert!(
            submit(&root, "t", "改用 B 方案")
                .unwrap_err()
                .to_string()
                .contains("NOT_RUNNING")
        );
        conn.execute("UPDATE agent_tasks SET status='running' WHERE id='t'", [])
            .unwrap();
        assert!(submit(&root, "t", "  ").is_err());
        submit(&root, "t", "改用 B 方案").unwrap();
        submit(&root, "t", "别动测试").unwrap();
        assert!(pending(&conn, "t").unwrap());
        let mut conn = agent_service::open_db(&root).unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let messages = take(&tx, "t").unwrap();
        tx.commit().unwrap();
        assert_eq!(messages.len(), 2);
        assert!(
            messages[0]["content"]
                .as_str()
                .unwrap()
                .ends_with("改用 B 方案")
        );
        assert_eq!(messages[1]["name"], "user_interjection");
        assert!(!pending(&conn, "t").unwrap());
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        assert!(take(&tx, "t").unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

//! "Rewind to before turn N": undo that turn's and every later turn's file
//! changes (newest first), drop their conversation records, and restore what
//! the agent knew when turn N began. The user's turn-N message is returned so
//! it can be edited and sent again.
use crate::server::agent_service::{self, AgentServiceState};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_window_snapshots(task_id TEXT NOT NULL,turn INTEGER NOT NULL,state TEXT,PRIMARY KEY(task_id,turn));",
    )?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS agent_frame_snapshots(task_id TEXT NOT NULL,turn INTEGER NOT NULL,frames TEXT NOT NULL,PRIMARY KEY(task_id,turn));")?;
    Ok(())
}

/// Record the main window as it stood before `turn` (None: nothing yet).
pub fn snapshot(conn: &Connection, task: &str, turn: usize, state: Option<&str>) -> Result<()> {
    schema(conn)?;
    conn.execute(
        "INSERT OR REPLACE INTO agent_window_snapshots(task_id,turn,state) VALUES (?1,?2,?3)",
        params![task, turn as i64, state],
    )?;
    let mut frames = conn
        .prepare("SELECT scope,state FROM agent_runtime_windows WHERE task_id=?1")?
        .query_map([task], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    frames.retain(|(scope, _)| scope != "main");
    if let Some(state) = state {
        frames.push(("main".into(), state.into()));
    }
    conn.execute(
        "INSERT OR REPLACE INTO agent_frame_snapshots VALUES (?1,?2,?3)",
        params![task, turn as i64, serde_json::to_string(&frames)?],
    )?;
    Ok(())
}

/// Tables that record rows per (task_id, turn).
fn per_turn_tables(conn: &Connection) -> Result<Vec<String>> {
    let tables = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut found = Vec::new();
    for table in tables {
        // The WAL is append-only; rewind drops projections, not history.
        if table == "agent_change_ledger" { continue; }
        let columns = conn
            .prepare(&format!(
                "SELECT name FROM pragma_table_info('{}')",
                table.replace('\'', "''")
            ))?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if columns.iter().any(|c| c == "task_id") && columns.iter().any(|c| c == "turn") {
            found.push(table);
        }
    }
    Ok(found)
}

/// The text the user wrote to start `turn`.
fn turn_prompt(conn: &Connection, task: &str, turn: usize) -> Result<String> {
    let data: Option<String> = conn
        .query_row(
            "SELECT data FROM agent_task_events WHERE task_id=?1 AND kind='user/message' AND json_extract(data,'$.turn')=?2 ORDER BY seq LIMIT 1",
            params![task, turn as i64],
            |r| r.get(0),
        )
        .optional()?;
    let Some(data) = data else {
        return Ok(String::new());
    };
    let data: Value = serde_json::from_str(&data)?;
    let content = &data["message"]["content"];
    Ok(match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    })
}

pub fn rewind(root: &std::path::Path, task: &str, turn: usize) -> Result<Value> {
    ensure!(turn >= 1, "轮次无效");
    let conn = agent_service::open_db(root)?;
    schema(&conn)?;
    let status: String = conn
        .query_row("SELECT status FROM agent_tasks WHERE id=?1", [task], |r| {
            r.get(0)
        })
        .context("会话不存在")?;
    ensure!(
        !matches!(status.as_str(), "running" | "cancelling"),
        "conflict: 请先停止正在进行的任务再回退"
    );
    let start: i64 = conn
        .query_row(
            "SELECT MIN(seq) FROM agent_task_events WHERE task_id=?1 AND json_extract(data,'$.turn')>=?2",
            params![task, turn as i64],
            |r| r.get::<_, Option<i64>>(0),
        )?
        .context("找不到这一轮的记录")?;
    let snapshot: Option<Option<String>> = conn
        .query_row(
            "SELECT state FROM agent_window_snapshots WHERE task_id=?1 AND turn=?2",
            params![task, turn as i64],
            |r| r.get(0),
        )
        .optional()?;
    let snapshot: Option<String> = match snapshot {
        Some(snap) => snap,
        None => {
            // Externally imported sessions (e.g. Claude Code / Codex) only store
            // `user/message` & `assistant/message` without QuickAgent `turn/start`
            // VM turns. Rewinding to an imported turn cleanly drops later events;
            // the next turn re-hydrates remaining history from `agent_task_events`.
            let has_native_turn_up_to_target: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_task_events WHERE task_id=?1 AND kind='turn/start' AND COALESCE(CAST(json_extract(data,'$.turn') AS INTEGER), 0) <= ?2)",
                params![task, turn as i64],
                |r| r.get(0),
            )?;
            if has_native_turn_up_to_target {
                bail!(
                    "conflict: 这一轮的回退快照已过期（超过 14 天清理期），无法精确恢复当时的运行状态；如需继续请直接发新消息或新建会话"
                );
            }
            None
        }
    };
    let frames: Option<String> = conn
        .query_row(
            "SELECT frames FROM agent_frame_snapshots WHERE task_id=?1 AND turn=?2",
            params![task, turn as i64],
            |r| r.get(0),
        )
        .optional()?;
    let prompt = turn_prompt(&conn, task, turn)?;

    let has_git_write: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_task_events WHERE task_id=?1 AND seq>=?2 AND kind='workspace/git_metadata')",
        params![task,start], |row| row.get(0),
    )?;
    ensure!(!has_git_write, "conflict: 此范围包含无法通过回退恢复的 Git 暂存区或历史改动");

    // Files first, newest turn first, so each undo meets the state it produced.
    // A conflict stops here with the conversation untouched.
    let turns = conn
        .prepare("SELECT DISTINCT turn FROM agent_file_changes WHERE task_id=?1 AND turn>=?2 AND reverted=0 ORDER BY turn DESC")
        .and_then(|mut stmt| stmt.query_map(params![task, turn as i64], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>())
        .unwrap_or_default();
    // Lock every distinct historical root before touching any file. A failed
    // lock must not leave a partially rewound multi-project conversation.
    let mut locks = std::collections::BTreeMap::new();
    let mut roots = Vec::new();
    for changed in &turns {
        let files = crate::tools::workspace_changes::turn_workspace(root, task, *changed as usize)?;
        if let std::collections::btree_map::Entry::Vacant(slot) = locks.entry(files.canonicalize()?) {
            slot.insert(crate::tools::workspace_changes::destructive_guard(root, &files)?);
        }
        roots.push(files);
    }
    let mut undone = Vec::new();
    for (changed, files) in turns.iter().zip(&roots) {
        if let Err(error) = crate::tools::workspace_changes::undo_locked(root, task, *changed as usize, files) {
            bail!(
                "conflict: 撤销第 {changed} 轮的文件改动失败（已撤销：{undone:?}），对话未回退：{error}"
            );
        }
        undone.push(*changed);
    }

    let mut conn = conn;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // Old databases may have events inserted outside the allocator. Preserve
    // their identities before deleting them, too.
    tx.execute("UPDATE agent_tasks SET event_high_water=MAX(event_high_water,COALESCE((SELECT MAX(seq) FROM agent_task_events WHERE task_id=?1),-1)) WHERE id=?1", [task])?;
    crate::context::session_history::tree::store::retire(&tx,task,start)?;
    crate::context::context_assets::rewind(&tx, task, start)?;
    tx.execute(
        "DELETE FROM agent_task_events WHERE task_id=?1 AND seq>=?2",
        params![task, start],
    )?;
    let _ = tx.execute(
        "DELETE FROM agent_task_event_previews WHERE task_id=?1 AND seq>=?2",
        params![task, start],
    );
    // Every per-turn table (file changes, attachments, request logs, jobs…)
    // forgets turn N onward, or the replayed turn N would collide with it.
    for table in per_turn_tables(&tx)? {
        if table != "agent_window_snapshots" {
            tx.execute(
                &format!("DELETE FROM \"{table}\" WHERE task_id=?1 AND turn>=?2"),
                params![task, turn as i64],
            )?;
        }
    }
    let _ = tx.execute(
        "DELETE FROM agent_interjections WHERE task_id=?1 AND seq>=?2",
        params![task, start],
    );
    let _ = tx.execute("DELETE FROM tool_approval_pending WHERE task_id=?1", [task]);
    tx.execute(
        "DELETE FROM agent_runtime_windows WHERE task_id=?1 AND scope<>'main'",
        [task],
    )?;
    match &snapshot {
        Some(state) => {
            tx.execute(
                "INSERT INTO agent_runtime_windows VALUES (?1,'main',?2) ON CONFLICT(task_id,scope) DO UPDATE SET state=excluded.state",
                params![task, state],
            )?;
        }
        None => {
            tx.execute(
                "DELETE FROM agent_runtime_windows WHERE task_id=?1 AND scope='main'",
                [task],
            )?;
        }
    }
    if let Some(raw) = frames {
        let frames: Vec<(String, String)> = serde_json::from_str(&raw)?;
        tx.execute("DELETE FROM agent_runtime_windows WHERE task_id=?1", [task])?;
        for (scope, state) in frames {
            tx.execute(
                "INSERT INTO agent_runtime_windows VALUES (?1,?2,?3)",
                params![task, scope, state],
            )?;
        }
    }
    crate::runtime::function_frames::rebuild(&tx, task)?;
    tx.execute(
        "DELETE FROM agent_window_snapshots WHERE task_id=?1 AND turn>=?2",
        params![task, turn as i64],
    )?;
    let next_status = if turn == 1 {
        "draft"
    } else {
        let last_reason: Option<String> = tx
            .query_row(
                "SELECT json_extract(data,'$.reason.kind') FROM agent_task_events WHERE task_id=?1 AND kind='turn/end' ORDER BY seq DESC LIMIT 1",
                [task],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        match last_reason.as_deref() {
            Some("aborted") => "cancelled",
            Some("error") => "failed",
            Some("interrupted") => "interrupted",
            _ => "completed",
        }
    };
    tx.execute(
        "UPDATE agent_tasks SET status=?2,updated_at=?3 WHERE id=?1",
        params![task, next_status, agent_service::now()],
    )?;
    tx.commit()?;
    // Modules written or fixed in the dropped turns went with their rows; the
    // chat folder goes back to the versions that remain.
    crate::runtime::single_agent::modules::rebuild(root, task)?;
    Ok(json!({"turn":turn,"prompt":prompt,"undone_turns":undone,"status":next_status}))
}

#[derive(Deserialize)]
pub struct RewindInput {
    turn: usize,
}

const RUNTIME_REWIND_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Rewind a task to before `turn`, gracefully stopping any currently running
/// (or orphaned) turn first so users can rewind mid-run without manually stopping.
pub async fn rewind_task(state: &AgentServiceState, task: &str, turn: usize) -> Result<Value> {
    rewind_task_with_timeout(state, task, turn, RUNTIME_REWIND_STOP_TIMEOUT).await
}

async fn rewind_task_with_timeout(
    state: &AgentServiceState,
    task: &str,
    turn: usize,
    stop_timeout: std::time::Duration,
) -> Result<Value> {
    // Stop and await any in-flight runner BEFORE taking the global rewind lock,
    // so the runner can cleanly unwind tools/shells and release locks without deadlock.
    let stopped_running = agent_service::stop_task_for_rewind(state, task, stop_timeout).await?;
    let _guard = crate::tools::workspace_changes::MUTATIONS.write().await;
    let root = state.workspace.root().to_path_buf();
    let files = crate::context::session_browser::task_workspace(&root, task)?;
    crate::tools::shell_process::wait_for_own_writers(&files, &root, task).await?;
    let task_owned = task.to_owned();
    let mut value = tokio::task::spawn_blocking(move || rewind(&root, &task_owned, turn)).await??;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("stopped_running".into(), json!(stopped_running));
    }
    Ok(value)
}

pub async fn post(
    State(state): State<AgentServiceState>,
    Path(task): Path<String>,
    Json(input): Json<RewindInput>,
) -> Response {
    match rewind_task(&state, &task, input.turn).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => {
            let message = error.to_string();
            let status = if message.starts_with("conflict:") {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            (
                status,
                Json(json!({"error":message.trim_start_matches("conflict: ").to_owned()})),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewind_restores_the_window_and_drops_later_records() {
        let root = std::env::temp_dir().join(format!("rewind-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let mut conn = agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t','first','fake','completed',0,0)", []).unwrap();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS agent_runtime_windows(task_id TEXT NOT NULL,scope TEXT NOT NULL,state TEXT NOT NULL,PRIMARY KEY(task_id,scope));").unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        for (turn, text) in [(1, "first"), (2, "second")] {
            agent_service::append_event_tx(
                &tx,
                "t",
                "user/message",
                &json!({"turn":turn,"message":{"role":"user","content":text}}),
                None,
            )
            .unwrap();
            agent_service::append_event_tx(
                &tx,
                "t",
                "assistant/message",
                &json!({"turn":turn}),
                None,
            )
            .unwrap();
        }
        tx.commit().unwrap();
        conn.execute_batch("CREATE TABLE per_turn(task_id TEXT,turn INTEGER); INSERT INTO per_turn VALUES ('t',1),('t',2),('other',2);").unwrap();
        snapshot(&conn, "t", 1, None).unwrap();
        snapshot(&conn, "t", 2, Some("after-turn-1")).unwrap();
        conn.execute(
            "INSERT INTO agent_runtime_windows VALUES ('t','main','after-turn-2')",
            [],
        )
        .unwrap();

        conn.execute("UPDATE agent_tasks SET status='running' WHERE id='t'", [])
            .unwrap();
        assert!(rewind(&root, "t", 2).is_err());
        conn.execute("UPDATE agent_tasks SET status='completed' WHERE id='t'", [])
            .unwrap();

        let result = rewind(&root, "t", 2).unwrap();
        assert_eq!(result["prompt"], "second");
        let kept: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM agent_task_events WHERE task_id='t'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 2);
        let window: String = conn
            .query_row(
                "SELECT state FROM agent_runtime_windows WHERE task_id='t' AND scope='main'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(window, "after-turn-1");
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM per_turn", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 2, "only task t's turn 2 row is removed");
        // Turn 2's snapshot is gone, so rewinding to it again is refused.
        assert!(rewind(&root, "t", 2).is_err());

        rewind(&root, "t", 1).unwrap();
        let windows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM agent_runtime_windows WHERE task_id='t'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(windows, 0);
        drop(conn);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rewind_never_reuses_event_ids_and_invalidates_only_later_assets_and_materials() {
        let root =
            std::env::temp_dir().join(format!("rewind-assets-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let mut conn = agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t','p','fake','completed',0,0)", []).unwrap();
        conn.execute_batch("CREATE TABLE agent_runtime_windows(task_id TEXT,scope TEXT,state TEXT,PRIMARY KEY(task_id,scope));
            CREATE TABLE agent_context_materials(task_id TEXT,id TEXT,data TEXT,PRIMARY KEY(task_id,id));").unwrap();
        let tx = conn.transaction().unwrap();
        let first = agent_service::append_event_tx(
            &tx,
            "t",
            "user/message",
            &json!({"turn":1,"message":{"content":"first"}}),
            None,
        )
        .unwrap();
        let second = agent_service::append_event_tx(
            &tx,
            "t",
            "user/message",
            &json!({"turn":2,"message":{"content":"second"}}),
            None,
        )
        .unwrap();
        let last =
            agent_service::append_event_tx(&tx, "t", "tool/result", &json!({"turn":2}), None)
                .unwrap();
        tx.commit().unwrap();
        let kept = crate::context::context_assets::register(
            &root,
            "t",
            first,
            "read_file",
            &json!({"path":"a"}),
            &json!({"content":"old"}),
        )
        .unwrap();
        let removed = crate::context::context_assets::register(
            &root,
            "t",
            last,
            "read_file",
            &json!({"path":"b"}),
            &json!({"content":"future"}),
        )
        .unwrap();
        for (asset, seq) in [(&kept, first), (&kept, last), (&removed, last)] {
            conn.execute(
                "INSERT INTO agent_context_asset_deliveries(task_id,asset_id,event_seq) VALUES ('t',?1,?2)",
                params![asset["asset_id"].as_str().unwrap(), seq],
            )
            .unwrap();
        }
        for (id, through) in [("old", first), ("new", second)] {
            conn.execute(
                "INSERT INTO agent_context_materials VALUES ('t',?1,?2)",
                params![id, json!({"through":through}).to_string()],
            )
            .unwrap();
        }
        snapshot(&conn, "t", 2, Some("old-window")).unwrap();
        rewind(&root, "t", 2).unwrap();
        let ids: Vec<String> = conn
            .prepare("SELECT asset_id FROM agent_context_assets WHERE task_id='t'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(ids, vec![kept["asset_id"].as_str().unwrap()]);
        assert!(!ids.contains(&removed["asset_id"].as_str().unwrap().to_owned()));
        let deliveries: Vec<i64> = conn
            .prepare("SELECT event_seq FROM agent_context_asset_deliveries WHERE task_id='t'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            deliveries,
            vec![first],
            "rewind drops future index facts and retains earlier deliveries"
        );
        let materials: usize = conn
            .query_row("SELECT COUNT(*) FROM agent_context_materials", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(materials, 1);
        let tx = conn.transaction().unwrap();
        let next =
            agent_service::append_event_tx(&tx, "t", "user/message", &json!({"turn":2}), None)
                .unwrap();
        tx.commit().unwrap();
        assert!(next > last);
        drop(conn);
        let conn = agent_service::open_db(&root).unwrap();
        let next_after_reopen = conn
            .query_row(
                "SELECT event_high_water FROM agent_tasks WHERE id='t'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
        assert_eq!(next_after_reopen, next);
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rewind_allows_imported_sessions_without_window_snapshots() {
        let root = std::env::temp_dir().join(format!(
            "rewind-imported-{}",
            agent_service::uuid_like()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut conn = agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('imp','hi','','completed',0,0)",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS agent_runtime_windows(task_id TEXT NOT NULL,scope TEXT NOT NULL,state TEXT NOT NULL,PRIMARY KEY(task_id,scope));",
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        for (turn, user_text, reply_text) in [
            (1, "hello from claude code", "hi there"),
            (2, "fix auth bug", "done fixing auth"),
        ] {
            agent_service::append_event_tx(
                &tx,
                "imp",
                "user/message",
                &json!({"turn":turn,"message":{"role":"user","content":user_text}}),
                None,
            )
            .unwrap();
            agent_service::append_event_tx(
                &tx,
                "imp",
                "assistant/message",
                &json!({"turn":turn,"message":{"role":"assistant","content":reply_text}}),
                None,
            )
            .unwrap();
        }
        tx.commit().unwrap();

        // Hydrating before turn 3 should recover both imported turns in order.
        let hydrated_raw =
            crate::runtime::single_agent::context_engine::hydrate_window_state_from_events(
                &conn, "imp", 3,
            )
            .unwrap()
            .expect("should hydrate imported turns");
        let hydrated =
            crate::runtime::single_agent::context_engine::decode_window_state(&hydrated_raw)
                .unwrap();
        assert_eq!(hydrated.context_doc.turns.len(), 2);
        assert_eq!(hydrated.context_doc.turns[0].user_text, "hello from claude code");
        assert_eq!(
            hydrated.context_doc.turns[0].assistant_reply.as_deref(),
            Some("hi there")
        );
        assert_eq!(hydrated.context_doc.turns[1].user_text, "fix auth bug");

        // Rewinding turn 2 on an imported session (no snapshot, no turn/start) succeeds cleanly.
        let rewound = rewind(&root, "imp", 2).unwrap();
        assert_eq!(rewound["prompt"], "fix auth bug");

        // Re-hydrating before the new turn 2 keeps turn 1 intact and drops turn 2.
        let after_raw =
            crate::runtime::single_agent::context_engine::hydrate_window_state_from_events(
                &conn, "imp", 2,
            )
            .unwrap()
            .expect("turn 1 remains");
        let after =
            crate::runtime::single_agent::context_engine::decode_window_state(&after_raw).unwrap();
        assert_eq!(after.context_doc.turns.len(), 1);
        assert_eq!(after.context_doc.turns[0].user_text, "hello from claude code");

        // Native QuickAgent turn with missing snapshot is still refused with a clear expired-snapshot error.
        let tx = conn.transaction().unwrap();
        agent_service::append_event_tx(&tx, "imp", "turn/start", &json!({"turn": 2}), None)
            .unwrap();
        agent_service::append_event_tx(
            &tx,
            "imp",
            "user/message",
            &json!({"turn": 2, "message": {"role": "user", "content": "native turn"}}),
            None,
        )
        .unwrap();
        tx.commit().unwrap();
        let err = rewind(&root, "imp", 2).unwrap_err().to_string();
        assert!(err.contains("已过期"), "unexpected error: {err}");

        drop(conn);
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn test_service_state(root: &std::path::Path) -> AgentServiceState {
        AgentServiceState {
            workspace: std::sync::Arc::new(crate::tools::Workspace::new(root.to_path_buf()).unwrap()),
            model_client: crate::model::model_transport::client().unwrap(),
            model_request_slots: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
            provider_url: "http://127.0.0.1:1/v1".into(),
            api_key: "fake".into(),
            provider_name: String::new(),
            provider_routes: std::collections::HashMap::new(),
            default_model: "fake-model".into(),
            model_map: std::collections::HashMap::new(),
            reasoning_effort: None,
            fast_mode: false,
            permission_mode: agent_service::PermissionMode::FullAccess,
            visual: Default::default(),
            visual_tool_settings: Default::default(),
            image_generation_settings: Default::default(),
            delegate_agent_settings: Default::default(),
            blueprint_archivist_settings: Default::default(),
            blueprint_archivist_mode: crate::server::ai_proxy::default_blueprint_archivist_mode(),
            config: None,
            config_path: None,
            tool_catalog: None,
            plugin_cancel: tokio_util::sync::CancellationToken::new(),
            cancellations: std::sync::Arc::default(),
        }
    }

    #[tokio::test]
    async fn runtime_rewind_stops_active_task_restores_completed_status_and_handles_orphans() {
        let root = std::env::temp_dir().join(format!("rewind-runtime-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let state = test_service_state(&root);
        let mut conn = agent_service::open_db(&root).unwrap();
        conn.execute(
            "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('rt','turn1','fake','running',0,0)",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS agent_runtime_windows(task_id TEXT NOT NULL,scope TEXT NOT NULL,state TEXT NOT NULL,PRIMARY KEY(task_id,scope));",
        )
        .unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        agent_service::append_event_tx(&tx, "rt", "turn/start", &json!({"turn": 1}), None).unwrap();
        agent_service::append_event_tx(
            &tx,
            "rt",
            "user/message",
            &json!({"turn": 1, "message": {"role": "user", "content": "turn1"}}),
            None,
        )
        .unwrap();
        agent_service::append_event_tx(&tx, "rt", "assistant/message", &json!({"turn": 1}), None)
            .unwrap();
        agent_service::append_event_tx(
            &tx,
            "rt",
            "turn/end",
            &json!({"turn": 1, "reason": {"kind": "completed"}}),
            None,
        )
        .unwrap();
        agent_service::append_event_tx(&tx, "rt", "turn/start", &json!({"turn": 2}), None).unwrap();
        agent_service::append_event_tx(
            &tx,
            "rt",
            "user/message",
            &json!({"turn": 2, "message": {"role": "user", "content": "turn2 running"}}),
            None,
        )
        .unwrap();
        tx.commit().unwrap();
        snapshot(&conn, "rt", 1, None).unwrap();
        snapshot(&conn, "rt", 2, Some("window-after-turn-1")).unwrap();
        conn.execute(
            "INSERT INTO agent_runtime_windows VALUES ('rt','main','window-mid-turn-2')",
            [],
        )
        .unwrap();

        // Register a simulated active runner that listens to `active.token`, marks DB cancelled,
        // removes itself from `cancellations`, and signals `active.finished`.
        let cancel = tokio_util::sync::CancellationToken::new();
        let active = agent_service::ActiveTask::new("run-1".into(), cancel.clone());
        state
            .cancellations
            .lock()
            .await
            .insert("rt".into(), active.clone());
        let worker_state = state.clone();
        let worker_root = root.clone();
        let worker_active = active.clone();
        let worker = tokio::spawn(async move {
            worker_active.token.cancelled().await;
            let conn = agent_service::open_db(&worker_root).unwrap();
            conn.execute("UPDATE agent_tasks SET status='cancelled' WHERE id='rt'", [])
                .unwrap();
            drop(conn);
            worker_state.cancellations.lock().await.remove("rt");
            worker_active.finished.cancel();
        });

        let result = rewind_task(&state, "rt", 2).await.unwrap();
        worker.await.unwrap();
        assert_eq!(result["prompt"], "turn2 running");
        assert_eq!(result["stopped_running"], true);
        assert_eq!(result["status"], "completed");
        assert!(active.skip_post_hooks.load(std::sync::atomic::Ordering::Acquire));

        let status: String = conn
            .query_row("SELECT status FROM agent_tasks WHERE id='rt'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            status, "completed",
            "rewinding a running turn 2 must restore turn 1's completed status"
        );
        let window: String = conn
            .query_row(
                "SELECT state FROM agent_runtime_windows WHERE task_id='rt' AND scope='main'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(window, "window-after-turn-1");

        // Orphaned `running` status in SQLite with no live runner is also recovered cleanly.
        conn.execute("UPDATE agent_tasks SET status='running' WHERE id='rt'", [])
            .unwrap();
        let orphan_rewind = rewind_task(&state, "rt", 1).await.unwrap();
        assert_eq!(orphan_rewind["prompt"], "turn1");
        assert_eq!(orphan_rewind["stopped_running"], true);
        assert_eq!(orphan_rewind["status"], "draft");

        // A stuck runner that never signals `finished` fails closed with conflict instead of corrupting state.
        let stuck = agent_service::ActiveTask::new(
            "run-stuck".into(),
            tokio_util::sync::CancellationToken::new(),
        );
        state
            .cancellations
            .lock()
            .await
            .insert("rt".into(), stuck.clone());
        let err = rewind_task_with_timeout(&state, "rt", 1, std::time::Duration::from_millis(60))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("conflict:"), "unexpected error: {err}");
        assert!(stuck.token.is_cancelled());

        drop(conn);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

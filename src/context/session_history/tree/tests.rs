use super::*;
use crate::context::session_history;
use crate::server::agent_service::{append_event_tx, open_db};

fn fixture() -> Result<(tempfile::TempDir, Connection)> {
    let dir = tempfile::tempdir()?;
    let conn = open_db(dir.path())?;
    conn.execute_batch(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at)
        VALUES ('a','one','','completed',0,0), ('b','two','','completed',0,0)",
    )?;
    Ok((dir, conn))
}

fn append(conn: &mut Connection, task: &str, rows: &[(&str, Value)]) -> Result<Vec<i64>> {
    let tx = conn.transaction()?;
    let mut ids = Vec::new();
    for (kind, data) in rows {
        ids.push(append_event_tx(&tx, task, kind, data, None)?);
    }
    tx.commit()?;
    Ok(ids)
}

fn child<'a>(page: &'a Value, kind: &str, label: Value) -> &'a Value {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == kind && e["label"] == label)
        .unwrap_or_else(|| panic!("missing {kind} {label}: {page}"))
}

#[tokio::test]
async fn parallel_frames_are_scoped_and_every_event_has_one_path() -> Result<()> {
    let (dir, mut conn) = fixture()?;
    let mut rows = vec![
        ("turn/start", json!({"turn":1})),
        (
            "user/message",
            json!({"turn":1,"message":{"content":"private message"}}),
        ),
        ("step/start", json!({"turn":1,"step":1})),
    ];
    for id in ["a1", "a2"] {
        rows.push((
            "tool/call",
            json!({"name":"create_task","turn":1,"step":1,"callId":id}),
        ));
        rows.push((
            "task/node_running",
            json!({"node_id":id,"status":"running"}),
        ));
        rows.push((
            "tool/call",
            json!({"turn":1,"step":1,"name":"io.read","callId":"same","task_node_id":id}),
        ));
    }
    for (id, cost) in [("a2", 2.5), ("a1", 1.5)] {
        rows.push((
            "context/usage",
            json!({"turn":1,"step":1,"task_node_id":id,"cost_usd":cost,
            "source":"provider_usage","input_tokens":100,"output_tokens":7}),
        ));
        rows.push((
            "tool/result",
            json!({"task_node_id":id,"message":{"toolCallId":"same","content":"private body"}}),
        ));
        rows.push(("task/node_done", json!({"node_id":id,"status":"done"})));
        rows.push((
            "tool/result",
            json!({"turn":1,"step":1,"message":{"toolCallId":id}}),
        ));
    }
    rows.push(("turn/end", json!({"turn":1,"reason":{"kind":"completed"}})));
    let ids = append(&mut conn, "a", &rows)?;
    append(
        &mut conn,
        "b",
        &[("context/usage", json!({"turn":1,"cost_usd":1000}))],
    )?;
    let root = session_history::read(dir.path(), "a", &json!({"view":"tree"})).await?;
    assert_eq!(root["node"]["usage"]["cost_usd"], 4.0);
    assert_eq!(root["node"]["usage"]["input_tokens"], 200);
    assert_eq!(root["node"]["events"], rows.len());
    assert_eq!(child(&root, "turn", json!(1))["status"], "completed");
    let mut stack = vec![root];
    let mut leaves = Vec::new();
    let mut frames = 0;
    while let Some(page) = stack.pop() {
        assert!(!page.to_string().contains("private"));
        for entry in page["entries"].as_array().unwrap() {
            match entry["kind"].as_str().unwrap() {
                "event" => {
                    leaves.push(entry["seq"].as_i64().unwrap());
                    continue;
                }
                "frame" => {
                    frames += 1;
                    assert_eq!(page["node"]["label"], "create_task");
                    assert_eq!(entry["status"], "done");
                    assert_eq!(
                        entry["usage"]["cost_usd"],
                        if entry["label"] == "a1" { 1.5 } else { 2.5 }
                    );
                }
                "tool" => {
                    assert_eq!(entry["status"], "returned");
                    assert_eq!(entry["direct_events"], 2);
                }
                _ => {}
            }
            let next = session_history::read(dir.path(), "a", &entry["expand"]).await?;
            assert_eq!(entry, &next["node"]);
            stack.push(next);
        }
    }
    leaves.sort_unstable();
    assert_eq!(leaves, ids);
    assert_eq!(frames, 2);
    Ok(())
}

#[test]
fn old_rows_snapshot_lifecycle_and_wall_clock_do_not_depend_on_current_state() -> Result<()> {
    let (_dir, conn) = fixture()?;
    for (seq, time, kind, data) in [
        (1, 5, "session/open", json!({})),
        (2, 100, "turn/start", json!({"turn":1})),
        (
            3,
            110,
            "task/node_planned",
            json!({"node_id":"p","parent_id":"n0","status":"planned"}),
        ),
        (
            4,
            112,
            "task/node_started",
            json!({"node_id":"c","parent_id":"p","status":"running"}),
        ),
        (
            5,
            140,
            "context/usage",
            json!({"task_node_id":"c","cost_currency":"CNY","cost_amount":2}),
        ),
        (
            6,
            210,
            "task/node_failed",
            json!({"node_id":"c","status":"failed"}),
        ),
        (
            7,
            270,
            "turn/end",
            json!({"turn":1,"reason":{"kind":"aborted"}}),
        ),
        (8, 9900, "blueprint/archivist_status", json!({"turn":1})),
    ] {
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES('a',?1,?2,?3,?4)",
            params![seq,time,kind,data.to_string()])?;
    }
    let page = |id: &str, seq| read(&conn, "a", &json!({"tree_id":id}), seq);
    let early = page("frame:3", 5)?;
    assert_eq!(child(&early, "frame", json!("c"))["status"], "running");
    assert_eq!(early["node"]["usage"]["cost_cny"], 2.0);
    assert!(page("frame:4", 3).is_err());
    let latest = page("frame:4", 8)?;
    assert_eq!(latest["node"]["status"], "failed");
    assert_eq!(latest["node"]["elapsed_ms"], 98);
    let turn = page("turn:2", 8)?;
    assert_eq!(turn["node"]["status"], "aborted");
    assert_eq!(turn["node"]["elapsed_ms"], 170);
    assert_eq!(page("session", 8)?["node"]["direct_events"], 1);
    Ok(())
}

#[tokio::test]
async fn pagination_pins_snapshot_and_rewind_does_not_reuse_node_ids() -> Result<()> {
    let (dir, mut conn) = fixture()?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS agent_runtime_windows(task_id TEXT NOT NULL,scope TEXT NOT NULL,state TEXT NOT NULL,PRIMARY KEY(task_id,scope))")?;
    let ids = append(
        &mut conn,
        "a",
        &[
            (
                "user/message",
                json!({"turn":1,"message":{"content":"one"}}),
            ),
            ("context/usage", json!({"turn":1,"cost_usd":1})),
            (
                "user/message",
                json!({"turn":2,"message":{"content":"two"}}),
            ),
            ("context/usage", json!({"turn":2,"cost_usd":2})),
        ],
    )?;
    let first = session_history::read(dir.path(), "a", &json!({"view":"tree","limit":1})).await?;
    assert_eq!(first["node"]["usage"]["cost_usd"], 3.0);
    assert_eq!(first["entries"][0]["seq"], ids[0]);
    assert_eq!(first["more"], true);
    append(
        &mut conn,
        "a",
        &[(
            "user/message",
            json!({"turn":3,"message":{"content":"three"}}),
        )],
    )?;
    let next = session_history::read(dir.path(), "a", &first["next_page"]).await?;
    assert_eq!(next["node"], first["node"]);
    assert_eq!(next["more"], false);
    let old = &next["entries"][0];
    assert_eq!(old["seq"], ids[2]);
    crate::context::rewind::rewind(dir.path(), "a", 2)?;
    let replacement = append(
        &mut conn,
        "a",
        &[(
            "user/message",
            json!({"turn":2,"message":{"content":"replacement"}}),
        )],
    )?;
    assert!(replacement[0] > ids[3]);
    assert!(
        session_history::read(dir.path(), "a", &old["expand"])
            .await
            .is_err()
    );
    let root = session_history::read(dir.path(), "a", &json!({"view":"tree"})).await?;
    assert_eq!(root["node"]["usage"]["cost_usd"], 1.0);
    assert_eq!(root["retired_usage"]["cost_usd"], 2.0);
    let usage=store::metrics(&conn,"a",replacement[0])?.unwrap().context.unwrap();
    assert_eq!(usage.formatted_session_cost().as_deref(),Some("$3.00"));
    assert_eq!(usage.formatted_branch_cost().as_deref(),Some("$1.00"));
    assert_ne!(child(&root, "turn", json!(2))["tree_id"], old["tree_id"]);
    Ok(())
}

#[test]
fn routing_does_not_copy_bodies_and_rollback_leaves_no_branch() -> Result<()> {
    let (_dir, mut conn) = fixture()?;
    let tx = conn.transaction()?;
    append_event_tx(
        &tx,
        "a",
        "tool/call",
        &json!({"name":"read_file","arguments":"x".repeat(20000),"callId":"c"}),
        None,
    )?;
    let raw: String = tx.query_row(
        "SELECT tree_meta FROM agent_task_events WHERE task_id='a'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(
        serde_json::from_str::<Value>(&raw)?,
        json!({"call":"c","name":"read_file"})
    );
    tx.rollback()?;
    let root = read(&conn, "a", &json!({}), 100)?;
    assert_eq!(root["node"]["events"], 0);
    assert!(read(&conn, "a", &json!({"scope":"project"}), 100).is_err());
    assert!(read(&conn, "z", &json!({}), 100).is_err());
    Ok(())
}

#[tokio::test]
async fn legacy_unmarked_users_and_large_pages_have_stable_event_references() -> Result<()> {
    let (dir, conn) = fixture()?;
    conn.execute_batch(
        "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES
        ('a',0,0,'turn/start','{}'),('a',1,1,'user/message','{}'),('a',2,2,'user/message','{}');
        WITH RECURSIVE series(x) AS (SELECT 3 UNION ALL SELECT x+1 FROM series WHERE x<602)
        INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data)
        SELECT 'a',x,x,'assistant/message','{\"message\":{\"content\":\"hello\"}}' FROM series;",
    )?;
    let root = read(&conn, "a", &json!({}), 602)?;
    let turns = root["entries"].as_array().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0]["events"], 2);
    assert_eq!(turns[1]["events"], 601);
    let mut args = turns[1]["expand"].clone();
    args["limit"] = json!(500);
    let mut seen = Vec::new();
    loop {
        let page = session_history::read(dir.path(), "a", &args).await?;
        let entries = page["entries"].as_array().unwrap();
        assert!(entries.len() <= 200);
        assert_eq!(page["node"]["events"], 601);
        seen.extend(entries.iter().map(|item| item["seq"].as_i64().unwrap()));
        if !page["more"].as_bool().unwrap() {
            let event =
                session_history::read(dir.path(), "a", &entries[0]["read_reference"]).await?;
            assert_eq!(event["records"][0]["seq"], 602);
            break;
        }
        args = page["next_page"].clone();
    }
    assert_eq!(seen, (2..=602).collect::<Vec<_>>());
    Ok(())
}

use super::*;
use crate::server::agent_service::{append_event_tx, open_db};

#[test]
fn projection_advances_across_reads_without_rewriting_siblings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut conn = open_db(dir.path())?;
    conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('a','one','','completed',0,0)",[])?;
    let mut emit = |kind: &str, data: Value| -> Result<Value> {
        let tx = conn.transaction()?;
        let seq = append_event_tx(&tx, "a", kind, &data, None)?;
        tx.commit()?;
        read(&conn, "a", &json!({}), seq)
    };
    emit("turn/start", json!({"turn":1}))?;
    emit("step/start", json!({"turn":1,"step":1}))?;
    emit(
        "tool/call",
        json!({"turn":1,"step":1,"name":"create_task","callId":"sub"}),
    )?;
    emit(
        "task/node_running",
        json!({"turn":1,"node_id":"sub","status":"running"}),
    )?;
    emit(
        "context/usage",
        json!({"turn":1,"task_node_id":"sub","step":1,"cost_usd":1.25}),
    )?;
    emit(
        "task/node_done",
        json!({"turn":1,"node_id":"sub","status":"done"}),
    )?;
    let root = emit(
        "tool/result",
        json!({"turn":1,"step":1,"message":{"toolCallId":"sub"}}),
    )?;
    assert_eq!(root["node"]["usage"]["cost_usd"], 1.25);
    conn.execute_batch("CREATE TRIGGER protect_done BEFORE INSERT ON agent_tree_nodes WHEN NEW.id='frame:3' BEGIN SELECT RAISE(ABORT,'unrelated rewrite'); END;")?;
    let tx = conn.transaction()?;
    let high = append_event_tx(
        &tx,
        "a",
        "context/usage",
        &json!({"turn":1,"step":2,"cost_usd":2.0}),
        None,
    )?;
    tx.commit()?;
    let result = store::metrics(&conn, "a", high)?.unwrap().context.unwrap();
    assert_eq!(result.cost_usd, 3.25);
    let page = read(&conn, "a", &json!({"tree_id":"tool:2"}), high)?;
    assert_eq!(page["node"]["events"], 5);
    assert_eq!(page["node"]["status"], "returned");
    assert_eq!(page["entries"][1]["status"], "done");
    assert_eq!(page["entries"][1]["usage"]["cost_usd"], 1.25);
    Ok(())
}

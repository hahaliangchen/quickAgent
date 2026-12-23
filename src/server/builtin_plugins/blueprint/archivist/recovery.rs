//! Run under the exclusive service lock, after normal orphan recovery.
use super::{Job, enqueue, normalize_project_workspace, should_run_archivist, turn_evidence};
use crate::server::agent_service::{AgentServiceState, append_event_tx, open_db};
use anyhow::Result;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::json;
use std::path::Path;

// Never replay an interrupted write. Even a call with no result may have committed.
pub(crate) fn reconcile(conn: &mut Connection) -> Result<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='blueprint_turn_evidence')",
        [], |row| row.get(0),
    )?;
    if !exists {
        return Ok(());
    }
    turn_evidence::ensure_schema(conn)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let rows = {
        let mut stmt = tx.prepare(
            "SELECT e.task_id,e.turn,a.child_task_id,c.status,
                    EXISTS (SELECT 1 FROM agent_task_events v WHERE v.task_id=a.child_task_id
                        AND v.kind='tool/call' AND (v.data LIKE '%blueprint__upsert_%'
                         OR v.data LIKE '%blueprint__patch_%' OR v.data LIKE '%blueprint__set_%'
                         OR v.data LIKE '%blueprint__prune_%')),
                    EXISTS (SELECT 1 FROM agent_task_events x WHERE x.task_id=e.task_id
                        AND x.kind='blueprint/archivist_status' AND json_valid(x.data)
                        AND json_extract(x.data,'$.turn')=e.turn AND json_extract(x.data,'$.details.recovered')=1)
             FROM blueprint_turn_evidence e JOIN agent_tasks p ON p.id=e.task_id
             LEFT JOIN blueprint_archivist_tasks a ON a.rowid=(SELECT MAX(b.rowid) FROM blueprint_archivist_tasks b
                 WHERE b.parent_task_id=e.task_id AND b.turn=e.turn)
             LEFT JOIN agent_tasks c ON c.id=a.child_task_id
             WHERE e.archivist_status='summarizing' AND coalesce(c.status,'') NOT IN ('running','cancelling')"
        )?;
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, bool>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (task, turn, child, status, attempted, retried) in rows {
        let retry =
            !attempted && !retried && matches!(status.as_deref(), None | Some("interrupted"));
        let summary = if retry {
            "归档中断，未尝试写入，可安全补跑一次"
        } else {
            "归档中断或结果未确认，请先核对现有蓝图；不自动重放写入"
        };
        let details = json!({"child_task_id":child,"child_status":status,"recovered":true,
            "summary":summary,"retry":retry,"write_attempted":attempted});
        tx.execute("UPDATE blueprint_turn_evidence SET archivist_status='interrupted',
                    touched_blueprint_json=?3,updated_at=CURRENT_TIMESTAMP WHERE task_id=?1 AND turn=?2",
                    params![task,turn,details.to_string()])?;
        append_event_tx(
            &tx,
            &task,
            "blueprint/archivist_status",
            &json!({"turn":turn,"status":"interrupted","details":details}),
            None,
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn retryable(state: &AgentServiceState) -> Result<Vec<Job>> {
    let root = state.workspace.root();
    let conn = open_db(root)?;
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='blueprint_turn_evidence')",
        [], |row| row.get(0),
    )?;
    if !exists {
        return Ok(vec![]);
    }
    let mut stmt = conn.prepare("SELECT e.task_id,e.turn,e.workspace FROM blueprint_turn_evidence e
        JOIN agent_tasks t ON t.id=e.task_id
        WHERE e.archivist_status='interrupted' AND e.worth_archiving=1
        AND t.parent_task_id IS NULL AND t.status='completed'
        AND json_valid(e.touched_blueprint_json) AND json_extract(e.touched_blueprint_json,'$.retry')=1
        AND NOT EXISTS (SELECT 1 FROM blueprint_turn_evidence n WHERE n.task_id=e.task_id AND n.turn>e.turn)
        ORDER BY e.updated_at DESC LIMIT 8")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, usize>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut jobs = Vec::new();
    for row in rows {
        let (task_id, turn, saved) = row?;
        let Ok(project) = crate::context::session_browser::task_workspace(root, &task_id) else {
            continue;
        };
        let project_workspace = normalize_project_workspace(&project);
        if !project_workspace.is_dir()
            || normalize_project_workspace(Path::new(&saved)) != project_workspace
            || !should_run_archivist(&state.blueprint_archivist_mode, &project_workspace)
        {
            continue;
        }
        jobs.push(Job {
            state: state.clone(),
            task_id,
            turn,
            project_workspace,
        });
    }
    Ok(jobs)
}

pub(crate) fn resume(state: AgentServiceState) {
    tokio::spawn(async move {
        let latest = state.with_latest_config().await;
        match tokio::task::spawn_blocking(move || retryable(&latest)).await {
            Ok(Ok(jobs)) => {
                for job in jobs {
                    enqueue(job);
                }
            }
            Ok(Err(err)) => tracing::warn!(%err, "could not resume blueprint archivist"),
            Err(err) => tracing::warn!(%err, "blueprint recovery worker stopped"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_reconciles_once_without_replaying_partial_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = open_db(dir.path()).unwrap();
        turn_evidence::ensure_schema(&conn).unwrap();
        for (id, status) in [
            ("parent", "completed"),
            ("a", "interrupted"),
            ("b", "interrupted"),
            ("live", "running"),
        ] {
            conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES(?1,'p','m',?2,0,0)",params![id,status]).unwrap();
        }
        for (turn, id) in [(1, "a"), (2, "b"), (3, "live")] {
            conn.execute("INSERT INTO blueprint_archivist_tasks(child_task_id,parent_task_id,turn) VALUES(?1,'parent',?2)",params![id,turn]).unwrap();
            conn.execute("INSERT INTO blueprint_turn_evidence(task_id,turn,workspace,start_seq,end_seq,archivist_status) VALUES('parent',?1,'/w',1,2,'summarizing')",[turn]).unwrap();
        }
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES('b',1,0,'tool/call',?1)",
            [json!({"name":"blueprint__patch_class_metadata"}).to_string()]).unwrap();
        reconcile(&mut conn).unwrap();
        reconcile(&mut conn).unwrap();
        let check = |conn: &Connection, turn: i64| {
            conn.query_row(
            "SELECT archivist_status,coalesce(json_extract(touched_blueprint_json,'$.retry'),0) FROM blueprint_turn_evidence WHERE turn=?1",
            [turn], |r| Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?))).unwrap()
        };
        assert_eq!(check(&conn, 1), ("interrupted".into(), true));
        assert_eq!(check(&conn, 2), ("interrupted".into(), false));
        assert_eq!(check(&conn, 3), ("summarizing".into(), false));
        assert_eq!(
            conn.query_row(
                "SELECT count(*) FROM agent_task_events WHERE task_id='parent'",
                [],
                |r| r.get::<_, usize>(0)
            )
            .unwrap(),
            2
        );
        conn.execute(
            "UPDATE blueprint_turn_evidence SET archivist_status='summarizing' WHERE turn=1",
            [],
        )
        .unwrap();
        reconcile(&mut conn).unwrap();
        assert_eq!(check(&conn, 1), ("interrupted".into(), false));
    }
}

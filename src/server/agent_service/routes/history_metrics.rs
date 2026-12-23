use crate::session_metrics::{HistoryMetrics, UsageAccumulator};
use rusqlite::{Connection, params};

/// The transcript limit applies to rendering, not accounting. Bound the scan by
/// the last delivered sequence so a racing live append is not charged twice.
pub(super) fn read(
    conn: &Connection,
    task_id: &str,
    through: i64,
) -> anyhow::Result<HistoryMetrics> {
    let mut stmt = conn.prepare(
        "SELECT timestamp,kind,CASE WHEN kind IN ('context/usage','turn/end') THEN data END
         FROM agent_task_events WHERE task_id=?1 AND seq<=?2
         AND kind IN ('user/message','turn/start','turn/end','context/usage') ORDER BY seq",
    )?;
    let mut rows = stmt.query(params![task_id, through])?;
    let mut metrics = HistoryMetrics::default();
    let mut usage = UsageAccumulator::default();
    while let Some(row) = rows.next()? {
        let time = row.get(0)?;
        let kind = row.get_ref(1)?.as_str()?;
        match kind {
            "turn/start" | "user/message" => {
                metrics.turn_start_time = Some(time);
                metrics.turn_end_time = None;
            }
            "turn/end" | "context/usage" => {
                if kind == "turn/end" {
                    metrics.turn_end_time = Some(time);
                }
                usage.observe(kind, &serde_json::from_str(row.get_ref(2)?.as_str()?)?);
            }
            _ => unreachable!(),
        }
    }
    metrics.context = usage.finish();
    Ok(metrics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::agent_service::routes::{TaskEventsPage, history_events};
    use serde_json::json;

    #[test]
    fn history_metrics_cover_the_session_not_just_the_last_240_events() -> anyhow::Result<()> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE agent_task_events(task_id TEXT, seq INTEGER, timestamp INTEGER, kind TEXT, data TEXT, surface_op TEXT, PRIMARY KEY(task_id,seq));
            CREATE TABLE agent_task_event_previews(task_id TEXT, seq INTEGER, preview_data TEXT, PRIMARY KEY(task_id,seq));")?;
        let emit = |seq: i64, time: i64, kind: &str, data: serde_json::Value| {
            db.execute(
                "INSERT INTO agent_task_events VALUES ('t',?1,?2,?3,?4,NULL)",
                params![seq, time, kind, data.to_string()],
            )
        };
        emit(1, 100, "context/usage", json!({"cost_usd":2.0}))?;
        emit(2, 200, "turn/end", json!({}))?;
        emit(
            3,
            1000,
            "user/message",
            json!({"text":"no user data in metrics"}),
        )?;
        emit(
            4,
            1100,
            "context/usage",
            json!({"source":"provider_usage","cost_amount":3.54,"cost_currency":"USD","input_tokens":100,"cached_tokens":50}),
        )?;
        for seq in 5..=250 {
            emit(seq, 760000 + seq, "step/start", json!({}))?;
        }
        emit(
            251,
            1210000,
            "context/usage",
            json!({"cost_amount":3.19,"cost_currency":"USD"}),
        )?;
        emit(252, 1290000, "turn/end", json!({}))?;
        emit(253, 1298000, "blueprint/archivist_status", json!({}))?;
        db.execute("INSERT INTO agent_task_events VALUES('other',1,5,'context/usage','{\"cost_usd\":91}',NULL)",[])?;
        let (events, high_water, has_more, oldest_seq) =
            history_events(&mut db, "t", None, Some(240), false)?;
        assert!(has_more);
        assert_eq!(events.len(), 240);
        assert!(events[0].seq > 4);
        let metrics = read(&db, "t", events.last().unwrap().seq)?;
        let page = TaskEventsPage {
            events,
            high_water,
            has_more,
            oldest_seq,
            reset: false,
            metrics: Some(metrics),
        };
        let wire = serde_json::to_string(&page)?;
        assert!(!wire.contains("no user data"));
        let roundtrip = serde_json::from_str::<TaskEventsPage>(&wire)?
            .metrics
            .unwrap();
        assert_eq!(roundtrip.turn_start_time, Some(1000));
        assert_eq!(roundtrip.turn_end_time, Some(1290000));
        let ctx = roundtrip.context.unwrap();
        assert_eq!(ctx.formatted_session_cost().as_deref(), Some("$8.73"));
        assert_eq!(ctx.formatted_latest_cost().as_deref(), Some("$3.19"));
        assert_eq!(ctx.cache_hit_rate, Some(50));
        let live = read(&db, "t", 250)?;
        assert_eq!(live.turn_end_time, None);
        assert_eq!(
            live.context.unwrap().formatted_session_cost().as_deref(),
            Some("$5.54")
        );
        Ok(())
    }
}

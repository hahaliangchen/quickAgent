//! Persistent projection. Advance in sequence order on demand, not on every
//! streamed token. The log, cursor and derived rows share SQLite transactions.
use super::*;
use crate::session_metrics::{ContextUsageSummary, HistoryMetrics};
use rusqlite::{OptionalExtension, TransactionBehavior};

pub(crate) fn schema(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS agent_tree_heads(
        task_id TEXT PRIMARY KEY REFERENCES agent_tasks(id) ON DELETE CASCADE,
        through_seq INTEGER NOT NULL, active TEXT, has_user INTEGER NOT NULL, latest TEXT);
        CREATE TABLE IF NOT EXISTS agent_tree_nodes(
        task_id TEXT REFERENCES agent_tasks(id) ON DELETE CASCADE, id TEXT, parent TEXT, state TEXT NOT NULL,
        PRIMARY KEY(task_id,id)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS agent_tree_routes(
        task_id TEXT REFERENCES agent_tasks(id) ON DELETE CASCADE, route TEXT, id TEXT NOT NULL,
        PRIMARY KEY(task_id,route)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS agent_tree_edges(
        task_id TEXT REFERENCES agent_tasks(id) ON DELETE CASCADE, parent TEXT, seq INTEGER, child TEXT,
        PRIMARY KEY(task_id,parent,seq)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS agent_retired_usage(
        task_id TEXT PRIMARY KEY REFERENCES agent_tasks(id) ON DELETE CASCADE, totals TEXT NOT NULL);
        CREATE TRIGGER IF NOT EXISTS agent_tree_removed AFTER DELETE ON agent_task_events BEGIN
            DELETE FROM agent_tree_heads WHERE task_id=OLD.task_id AND through_seq>=OLD.seq;
        END;
        CREATE TRIGGER IF NOT EXISTS agent_tree_replaced AFTER UPDATE ON agent_task_events BEGIN
            DELETE FROM agent_tree_heads WHERE task_id IN (OLD.task_id,NEW.task_id);
        END;
        CREATE TRIGGER IF NOT EXISTS agent_tree_backfill AFTER INSERT ON agent_task_events BEGIN
            DELETE FROM agent_tree_heads WHERE task_id=NEW.task_id AND through_seq>=NEW.seq;
        END;")?;
    Ok(())
}

#[derive(Default)]
struct Head {
    through: i64,
    active: Option<String>,
    has_user: bool,
    latest: Option<String>,
}

fn head(db: &Connection, task: &str) -> Result<Option<Head>> {
    Ok(db
        .query_row(
            "SELECT through_seq,active,has_user,latest FROM agent_tree_heads WHERE task_id=?1",
            [task],
            |r| {
                Ok(Head {
                    through: r.get(0)?,
                    active: r.get(1)?,
                    has_user: r.get(2)?,
                    latest: r.get(3)?,
                })
            },
        )
        .optional()?)
}

/// A local arena maps stable database IDs to the projection's short-lived indices.
/// Only nodes on touched paths and the visible page need to enter the arena.
struct Arena<'a> {
    db: &'a Connection,
    task: &'a str,
    ids: HashMap<String, usize>,
    tree: Tree<'a>,
}

impl<'a> Arena<'a> {
    fn new(db: &'a Connection, task: &'a str) -> Result<Self> {
        let mut tree = Tree::new("", -1, 0);
        if let Some(raw) = db
            .query_row(
                "SELECT state FROM agent_tree_nodes WHERE task_id=?1 AND id='session'",
                [task],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            tree.nodes[ROOT] = serde_json::from_str(&raw)?;
        }
        Ok(Self {
            db,
            task,
            tree,
            ids: HashMap::from([("session".to_owned(), ROOT)]),
        })
    }

    fn load(&mut self, id: &str) -> Result<usize> {
        let mut chain = Vec::new();
        let mut current = id.to_owned();
        while !self.ids.contains_key(&current) {
            ensure!(chain.len() < MAX_DEPTH + 6, "invalid cached tree depth");
            let (parent, raw): (String, String) = self
                .db
                .prepare_cached(
                    "SELECT parent,state FROM agent_tree_nodes WHERE task_id=?1 AND id=?2",
                )?
                .query_row(params![self.task, current], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|_| {
                    anyhow::anyhow!("Tree node not found in this history snapshot: {id}")
                })?;
            chain.push(serde_json::from_str::<Branch>(&raw)?);
            current = parent;
        }
        let mut parent = self.ids[&current];
        for mut node in chain.into_iter().rev() {
            node.parent = Some(parent);
            parent = self.tree.nodes.len();
            self.ids.insert(node.id.clone(), parent);
            self.tree.nodes.push(node);
        }
        Ok(parent)
    }

    fn lookup(&mut self, kind: &str, parent: usize, label: &Value) -> Result<Option<usize>> {
        let key = json!([kind, self.tree.nodes[parent].id, label]).to_string();
        let id: Option<String> = self
            .db
            .prepare_cached("SELECT id FROM agent_tree_routes WHERE task_id=?1 AND route=?2")?
            .query_row(params![self.task, key], |r| r.get(0))
            .optional()?;
        id.map(|id| self.load(&id)).transpose()
    }

    fn route(&self, kind: &str, parent: usize, label: &Value, i: usize) -> Result<()> {
        let key = json!([kind, self.tree.nodes[parent].id, label]).to_string();
        self.db
            .prepare_cached("INSERT OR REPLACE INTO agent_tree_routes VALUES(?1,?2,?3)")?
            .execute(params![self.task, key, self.tree.nodes[i].id])?;
        Ok(())
    }

    fn edge(&self, parent: usize, seq: i64, child: Option<&str>) -> Result<()> {
        self.db
            .prepare_cached("INSERT INTO agent_tree_edges VALUES(?1,?2,?3,?4)")?
            .execute(params![self.task, self.tree.nodes[parent].id, seq, child])?;
        Ok(())
    }

    fn advance(&mut self, head: &mut Head, through: i64) -> Result<()> {
        self.tree.active = head.active.as_deref().map(|id| self.load(id)).transpose()?;
        self.tree.has_user = head.has_user;
        let mut dirty = std::collections::HashSet::new();
        let mut stmt = self.db.prepare(super::super::LOG_SQL)?;
        let mut rows = stmt.query(params![self.task, through, head.through])?;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let time = row.get(1)?;
            let kind = row.get_ref(2)?.as_str()?;
            let frame = row.get_ref(3)?.as_str_or_null()?;
            let (meta, data) = super::super::decode(row, kind)?;
            let number = meta["turn"].as_u64().filter(|&n| n > 0);
            if let Some(n) = number
                && !self.tree.turns.contains_key(&n)
                && let Some(i) = self.lookup("turn", ROOT, &meta["turn"])?
            {
                self.tree.turns.insert(n, i);
            }
            let before = self.tree.nodes.len();
            let turn = self.tree.turn(seq, kind, number);
            if let Some(n) = number
                && self.tree.turns.get(&n) == Some(&turn)
                && (turn >= before || kind == "user/message")
            {
                self.route("turn", ROOT, &meta["turn"], turn)?;
            }
            if matches!(kind, "user/message" | "turn/start") {
                head.latest = Some(self.tree.nodes[turn].id.clone());
            }
            let hint = meta["frame"].as_str();
            let id = if kind.starts_with("task/node_") {
                hint.or(frame)
            } else {
                frame.or(hint)
            };
            for name in [id, meta["parent"].as_str()].into_iter().flatten() {
                let key = (turn, name.to_owned());
                if !self.tree.frames.contains_key(&key)
                    && let Some(i) = self.lookup("frame", turn, &json!(name))?
                {
                    self.tree.frames.insert(key.clone(), i);
                }
                if !self.tree.callers.contains_key(&key)
                    && let Some(i) = self.lookup("caller", turn, &json!(name))?
                {
                    self.tree.callers.insert(key, i);
                }
            }
            let scope = id
                .and_then(|s| self.tree.frames.get(&(turn, s.to_owned())).copied())
                .unwrap_or(turn);
            if let Some(step) = meta["step"].as_u64()
                && !self.tree.steps.contains_key(&(scope, step))
                && let Some(i) = self.lookup("step", scope, &meta["step"])?
            {
                self.tree.steps.insert((scope, step), i);
            }
            if matches!(kind, "tool/result" | "tool/async_result")
                && let Some(call) = meta["call"].as_str()
                && let Some(i) = self.lookup("call", scope, &meta["call"])?
            {
                self.tree.calls.insert((scope, call.to_owned()), i);
            }
            let owner = self
                .tree
                .observe_in_turn(turn, seq, time, kind, frame, &meta, &data);
            for i in before..self.tree.nodes.len() {
                let node = &self.tree.nodes[i];
                let parent = node.parent.unwrap();
                self.ids.insert(node.id.clone(), i);
                self.edge(parent, seq, Some(&node.id))?;
                match node.kind.as_str() {
                    "frame" => self.route("frame", turn, &node.label, i)?,
                    "step" => self.route("step", parent, &node.label, i)?,
                    "tool" if meta["call"].is_string() => {
                        let scope = if self.tree.nodes[parent].kind == "step" {
                            self.tree.nodes[parent].parent.unwrap()
                        } else {
                            parent
                        };
                        self.route("call", scope, &meta["call"], i)?;
                        if node.label == "create_task" {
                            self.route("caller", turn, &meta["call"], i)?;
                            self.db.execute(
                                "DELETE FROM agent_tree_routes WHERE task_id=?1 AND route=?2",
                                params![
                                    self.task,
                                    json!(["frame", self.tree.nodes[turn].id, meta["call"]])
                                        .to_string()
                                ],
                            )?;
                        }
                    }
                    _ => {}
                }
            }
            self.edge(owner, seq, None)?;
            let mut cursor = Some(owner);
            while let Some(i) = cursor {
                dirty.insert(i);
                cursor = self.tree.nodes[i].parent;
            }
            head.through = seq;
        }
        for i in dirty {
            let node = &self.tree.nodes[i];
            self.db
                .prepare_cached("INSERT OR REPLACE INTO agent_tree_nodes VALUES(?1,?2,?3,?4)")?
                .execute(params![
                    self.task,
                    node.id,
                    node.parent.map(|p| &self.tree.nodes[p].id),
                    serde_json::to_string(node)?
                ])?;
        }
        head.active = self.tree.active.map(|i| self.tree.nodes[i].id.clone());
        head.has_user = self.tree.has_user;
        self.db.execute(
            "INSERT OR REPLACE INTO agent_tree_heads VALUES(?1,?2,?3,?4,?5)",
            params![
                self.task,
                head.through,
                head.active,
                head.has_user,
                head.latest
            ],
        )?;
        Ok(())
    }
}

fn ready(db: &Connection, task: &str, snapshot: i64) -> Result<Option<Head>> {
    let latest: i64 = db.query_row(
        "SELECT COALESCE(MAX(seq),-1) FROM agent_task_events WHERE task_id=?1",
        [task],
        |r| r.get(0),
    )?;
    if snapshot < latest {
        return Ok(None);
    }
    let mut head = match head(db, task)? {
        Some(h) if h.through == latest => return Ok(Some(h)),
        Some(h) => h,
        None => {
            for table in ["agent_tree_nodes", "agent_tree_routes", "agent_tree_edges"] {
                db.execute(&format!("DELETE FROM {table} WHERE task_id=?1"), [task])?;
            }
            Head {
                through: -1,
                ..Default::default()
            }
        }
    };
    Arena::new(db, task)?.advance(&mut head, latest)?;
    Ok(Some(head))
}

pub(crate) fn page(
    db: &Connection,
    task: &str,
    selected: &str,
    snapshot: i64,
    after: i64,
    limit: usize,
) -> Result<Option<Value>> {
    if ready(db, task, snapshot)?.is_none() {
        return Ok(None);
    }
    let mut arena = Arena::new(db, task)?;
    arena.load(selected)?;
    arena.tree.selected = selected;
    arena.tree.limit = limit;
    let mut stmt = db.prepare(
        "SELECT x.seq,x.child,e.timestamp,e.kind FROM agent_tree_edges x
        LEFT JOIN agent_task_events e ON x.child IS NULL AND e.task_id=x.task_id AND e.seq=x.seq
        WHERE x.task_id=?1 AND x.parent=?2 AND x.seq>?3 ORDER BY x.seq LIMIT ?4",
    )?;
    let mut rows = stmt.query(params![task, selected, after, (limit + 1) as i64])?;
    while let Some(row) = rows.next()? {
        let item = if let Some(id) = row.get_ref(1)?.as_str_or_null()? {
            Entry::Child(arena.load(id)?)
        } else {
            Entry::Event(
                json!({"kind":"event","seq":row.get::<_,i64>(0)?,"timestamp":row.get::<_,i64>(2)?,"event_type":row.get::<_,String>(3)?}),
            )
        };
        arena.tree.entries.push(item);
    }
    let mut page = arena.tree.page(task, snapshot)?;
    let retired = retired(db, task)?;
    page["retired_usage"] = json!(retired);
    Ok(Some(page))
}

pub(crate) fn metrics(db: &Connection, task: &str, through: i64) -> Result<Option<HistoryMetrics>> {
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let Some(h) = ready(&tx, task, through)? else {
        return Ok(None);
    };
    let mut arena = Arena::new(&tx, task)?;
    let mut context = arena.tree.nodes[ROOT].usage.clone().finish();
    let archived = retired(&tx, task)?;
    if archived.cost_usd > 0.0 || archived.cost_cny > 0.0 {
        let summary = context.get_or_insert_with(Default::default);
        summary.retired_usd = archived.cost_usd;
        summary.retired_cny = archived.cost_cny;
    }
    let mut metrics = HistoryMetrics {
        context,
        ..Default::default()
    };
    if let Some(id) = h.latest {
        let i = arena.load(&id)?;
        metrics.turn_start_time = Some(arena.tree.nodes[i].start);
        metrics.turn_end_time = arena.tree.nodes[i].end;
    }
    tx.commit()?;
    Ok(Some(metrics))
}

fn retired(db: &Connection, task: &str) -> Result<ContextUsageSummary> {
    let raw: Option<String> = db
        .query_row(
            "SELECT totals FROM agent_retired_usage WHERE task_id=?1",
            [task],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default())
}

/// Save counters, not erased content. This runs inside the rewind transaction.
pub(crate) fn retire(db: &Connection, task: &str, start: i64) -> Result<()> {
    let mut totals = retired(db, task)?;
    let mut usage = UsageAccumulator::default();
    let mut stmt=db.prepare("SELECT kind,data FROM agent_task_events WHERE task_id=?1 AND seq>=?2 AND kind IN ('context/usage','turn/end') ORDER BY seq")?;
    let mut rows = stmt.query(params![task, start])?;
    while let Some(row) = rows.next()? {
        usage.observe(
            row.get_ref(0)?.as_str()?,
            &serde_json::from_str(row.get_ref(1)?.as_str()?)?,
        );
    }
    if let Some(delta) = usage.finish() {
        totals.cost_usd += delta.cost_usd;
        totals.cost_cny += delta.cost_cny;
        totals.input_tokens = totals.input_tokens.saturating_add(delta.input_tokens);
        totals.output_tokens = totals.output_tokens.saturating_add(delta.output_tokens);
        totals.cache_read_tokens = totals
            .cache_read_tokens
            .saturating_add(delta.cache_read_tokens);
        totals.cache_write_tokens = totals
            .cache_write_tokens
            .saturating_add(delta.cache_write_tokens);
        totals.turns_counted = totals.turns_counted.saturating_add(delta.turns_counted);
        db.execute(
            "INSERT OR REPLACE INTO agent_retired_usage VALUES(?1,?2)",
            params![task, serde_json::to_string(&totals)?],
        )?;
    }
    Ok(())
}

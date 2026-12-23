use super::*;
use crate::session_metrics::UsageAccumulator;
use std::collections::HashMap;

const ROOT: usize = 0;
const MAX_DEPTH: usize = crate::runtime::function_frames::MAX_DEPTH;

pub(crate) mod store;
#[derive(serde::Serialize, serde::Deserialize)]
struct Branch {
    id: String,
    #[serde(skip)]
    parent: Option<usize>,
    depth: usize,
    kind: String,
    label: Value,
    status: Option<String>,
    direct: usize,
    count: usize,
    first: Option<i64>,
    last: i64,
    start: i64,
    end: Option<i64>,
    usage: UsageAccumulator,
}

impl Branch {
    fn new(
        id: String,
        parent: Option<usize>,
        depth: usize,
        kind: &'static str,
        label: Value,
    ) -> Self {
        Self {
            id,
            parent,
            depth,
            kind: kind.into(),
            label,
            status: None,
            direct: 0,
            count: 0,
            first: None,
            last: 0,
            start: 0,
            end: None,
            usage: UsageAccumulator::default(),
        }
    }
}

enum Entry {
    Child(usize),
    Event(Value),
}

/// Branches are scoped by the parent occurrence, not a globally unique model
/// call id or step number. A frame resumed in a later turn has a new occurrence.
pub(super) struct Tree<'a> {
    nodes: Vec<Branch>,
    turns: HashMap<u64, usize>,
    active: Option<usize>,
    has_user: bool,
    frames: HashMap<(usize, String), usize>,
    callers: HashMap<(usize, String), usize>,
    steps: HashMap<(usize, u64), usize>,
    calls: HashMap<(usize, String), usize>,
    selected: &'a str,
    after: i64,
    limit: usize,
    entries: Vec<Entry>,
}

impl<'a> Tree<'a> {
    pub fn new(selected: &'a str, after: i64, limit: usize) -> Self {
        Self {
            nodes: vec![Branch::new(
                "session".into(),
                None,
                0,
                "session",
                Value::Null,
            )],
            turns: HashMap::new(),
            active: None,
            has_user: false,
            frames: HashMap::new(),
            steps: HashMap::new(),
            callers: HashMap::new(),
            calls: HashMap::new(),
            selected,
            after,
            limit,
            entries: Vec::new(),
        }
    }

    fn visible(&self, owner: usize, seq: i64) -> bool {
        self.nodes[owner].id == self.selected
            && seq > self.after
            && self.entries.len() <= self.limit
    }

    fn child(&mut self, parent: usize, kind: &'static str, seq: i64, label: Value) -> usize {
        let i = self.nodes.len();
        let depth = self.nodes[parent].depth + 1;
        self.nodes.push(Branch::new(
            format!("{kind}:{seq}"),
            Some(parent),
            depth,
            kind,
            label,
        ));
        if self.visible(parent, seq) {
            self.entries.push(Entry::Child(i));
        }
        i
    }

    fn turn(&mut self, seq: i64, kind: &str, number: Option<u64>) -> usize {
        let number = number.filter(|n| *n > 0);
        let boundary = matches!(kind, "turn/start" | "user/message");
        // A legacy turn may have a start with no number, a numbered user
        // message, or only successive user messages with no end markers.
        let pending = self.active.filter(|&i| {
            kind == "user/message"
                && !self.has_user
                && (number.is_none() || self.nodes[i].label.is_null())
        });
        let turn = if let Some(i) = number.and_then(|n| self.turns.get(&n).copied()) {
            i
        } else if let Some(i) = pending {
            if let Some(n) = number {
                self.nodes[i].label = json!(n);
                self.turns.insert(n, i);
            }
            i
        } else if boundary || number.is_some() {
            let i = self.child(ROOT, "turn", seq, json!(number));
            if let Some(n) = number {
                self.turns.insert(n, i);
            }
            i
        } else {
            self.active.unwrap_or(ROOT)
        };
        if boundary {
            self.active = Some(turn);
            self.has_user = kind == "user/message";
        }
        turn
    }

    fn owner(
        &mut self,
        turn: usize,
        seq: i64,
        time: i64,
        kind: &str,
        frame: Option<&str>,
        m: &Value,
    ) -> usize {
        if kind == "turn/end" && turn != ROOT {
            if self.active == Some(turn) {
                self.active = None;
            }
            self.nodes[turn].end = Some(time);
            self.nodes[turn].status = Some(m["status"].as_str().unwrap_or("ended").into());
            return turn;
        }
        if matches!(kind, "turn/start" | "user/message") {
            return turn;
        }
        let lifecycle = kind.starts_with("task/node_");
        let hint = m["frame"].as_str();
        let id = if lifecycle {
            hint.or(frame)
        } else {
            frame.or(hint)
        };
        let mut scope = turn;
        if let Some(id) =
            id.filter(|s| !s.is_empty() && *s != crate::runtime::function_frames::ROOT)
        {
            let key = (turn, id.to_owned());
            scope = if let Some(&i) = self.frames.get(&key) {
                i
            } else {
                // Resolve only already observed parents. Missing, cyclic and
                // excessively deep links cannot create cycles in the projection.
                let parent = self
                    .callers
                    .get(&key)
                    .copied()
                    .or_else(|| {
                        m["parent"]
                            .as_str()
                            .and_then(|p| self.frames.get(&(turn, p.to_owned())))
                            .copied()
                    })
                    .filter(|&i| self.nodes[i].depth < MAX_DEPTH)
                    .unwrap_or(turn);
                let i = self.child(parent, "frame", seq, json!(id));
                self.frames.insert(key, i);
                i
            };
            if lifecycle {
                let node = &mut self.nodes[scope];
                node.status = m["status"].as_str().map(str::to_owned);
                node.end = matches!(
                    kind,
                    "task/node_done" | "task/node_failed" | "task/node_returned"
                )
                .then_some(time);
                return scope;
            }
        }
        let call = m["call"].as_str();
        if matches!(kind, "tool/result" | "tool/async_result")
            && let Some(i) = call
                .and_then(|id| self.calls.get(&(scope, id.to_owned())))
                .copied()
        {
            let node = &mut self.nodes[i];
            node.status = m["status"].as_str().map(str::to_owned);
            node.end = (node.status.as_deref() != Some("pending")).then_some(time);
            return i;
        }
        let mut parent = scope;
        if let Some(n) = m["step"].as_u64() {
            let key = (scope, n);
            parent = if let Some(&i) = self.steps.get(&key) {
                i
            } else {
                let i = self.child(scope, "step", seq, json!(n));
                self.steps.insert(key, i);
                i
            };
            if kind == "step/end" {
                self.nodes[parent].end = Some(time);
            }
        }
        if kind == "tool/call" {
            let i = self.child(parent, "tool", seq, m["name"].clone());
            if let Some(id) = call {
                self.calls.insert((scope, id.to_owned()), i);
                // New virtual calls have a synthetic create_task call, not a
                // task/node_planned transition. Its result belongs to the caller.
                if m["name"] == "create_task" && self.nodes[i].depth < MAX_DEPTH {
                    let key = (turn, id.to_owned());
                    self.frames.remove(&key);
                    self.callers.insert(key, i);
                }
            }
            return i;
        }
        parent
    }

    pub fn observe(
        &mut self,
        seq: i64,
        time: i64,
        kind: &str,
        frame: Option<&str>,
        meta: &Value,
        data: &Value,
    ) {
        let turn = self.turn(seq, kind, meta["turn"].as_u64());
        self.observe_in_turn(turn, seq, time, kind, frame, meta, data);
    }

    fn observe_in_turn(
        &mut self,
        turn: usize,
        seq: i64,
        time: i64,
        kind: &str,
        frame: Option<&str>,
        meta: &Value,
        data: &Value,
    ) -> usize {
        let owner = self.owner(turn, seq, time, kind, frame, meta);
        if self.visible(owner, seq) {
            self.entries.push(Entry::Event(
                json!({"kind":"event", "seq":seq, "timestamp":time, "event_type":kind}),
            ));
        }
        self.nodes[owner].direct += 1;
        // Exactly one path per persisted event. Never sum elapsed times or
        // re-apply a child's aggregated charges to its ancestors.
        let mut next = Some(owner);
        while let Some(i) = next {
            let node = &mut self.nodes[i];
            if node.first.is_none() {
                node.first = Some(seq);
                node.start = time;
            }
            node.last = seq;
            node.count += 1;
            node.usage.observe(kind, data);
            next = node.parent;
        }
        owner
    }

    fn summary(&mut self, i: usize, target: &str, snapshot: i64) -> Value {
        let parent = self.nodes[i].parent.map(|p| self.nodes[p].id.clone());
        let n = &mut self.nodes[i];
        let usage = std::mem::take(&mut n.usage).finish();
        json!({"tree_id":n.id,"parent_id":parent,"kind":n.kind,"label":n.label,"status":n.status,
            "seq":n.first,"last_seq":n.first.map(|_| n.last),"direct_events":n.direct,"events":n.count,
            "first_timestamp":n.first.map(|_|n.start),"ended_at":n.end,
            "elapsed_ms":n.end.map(|t|t.saturating_sub(n.start).max(0)),"usage":usage,
            "expand":{"view":"tree","task_id":target,"snapshot_seq":snapshot,"tree_id":n.id}})
    }

    pub fn page(mut self, target: &str, snapshot: i64) -> Result<Value> {
        let selected = self
            .nodes
            .iter()
            .position(|n| n.id == self.selected)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Tree node not found in this history snapshot: {}",
                    self.selected
                )
            })?;
        let more = self.entries.len() > self.limit;
        let mut entries = Vec::new();
        for entry in std::mem::take(&mut self.entries)
            .into_iter()
            .take(self.limit)
        {
            entries.push(match entry {
                Entry::Child(i) => self.summary(i, target, snapshot),
                Entry::Event(mut event) => {
                    event["read_reference"] = json!({"task_id":target,"event_seq":event["seq"],
                        "snapshot_seq":snapshot,"include_event":true});
                    event
                }
            });
        }
        let node = self.summary(selected, target, snapshot);
        let next = more.then(|| json!({"view":"tree","task_id":target,"tree_id":self.selected,
            "snapshot_seq":snapshot,"limit":self.limit,"after_seq":entries.last().map(|e|&e["seq"])}));
        Ok(
            json!({"view":"tree","task_id":target,"snapshot_seq":snapshot,"node":node,
            "entries":entries,"more":more,"next_page":next}),
        )
    }
}

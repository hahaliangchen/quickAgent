//! Turn Flow Graph data model (`FlowView`):
//! - Automatic task-plan branching (`plan_set` / `plan_update` / `plan_add_substeps`)
//! - Dedicated sub-agent branch lanes (`TranscriptBlock::Subagent`)
//! - Specialized `final_reply` node vs muted intermediate `progress` narrations

use crate::state::{AppRuntime, TranscriptBlock};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(super) struct FlowCardNode {
    pub id: String,
    pub kind: &'static str,
    pub kind_label: &'static str,
    pub title: String,
    pub summary: String,
    pub status: &'static str,
    pub tools: Vec<(String, String, String)>,
    pub reasoning: String,
    pub full_detail: String,
    pub substeps: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub(super) struct FlowBranchLane {
    pub plan_id: String,
    pub index: usize,
    pub node: FlowCardNode,
    pub children: Vec<FlowCardNode>,
}

#[derive(Clone, Debug)]
pub(super) struct FlowTurnGroup {
    pub turn: usize,
    pub status: &'static str,
    pub steps_count: usize,
    pub tools_count: usize,
    pub request: Option<FlowCardNode>,
    pub pre_nodes: Vec<FlowCardNode>,
    pub plan_hub: Option<FlowCardNode>,
    pub branches: Vec<FlowBranchLane>,
    pub post_nodes: Vec<FlowCardNode>,
    pub final_reply: Option<FlowCardNode>,
    pub end_node: Option<FlowCardNode>,
}

impl FlowTurnGroup {
    pub fn find_node(&self, id: &str) -> Option<&FlowCardNode> {
        if let Some(n) = self.request.as_ref().filter(|n| n.id == id) {
            return Some(n);
        }
        if let Some(n) = self.pre_nodes.iter().find(|n| n.id == id) {
            return Some(n);
        }
        if let Some(n) = self.plan_hub.as_ref().filter(|n| n.id == id) {
            return Some(n);
        }
        for b in &self.branches {
            if b.node.id == id {
                return Some(&b.node);
            }
            if let Some(child) = b.children.iter().find(|c| c.id == id) {
                return Some(child);
            }
        }
        if let Some(n) = self.post_nodes.iter().find(|n| n.id == id) {
            return Some(n);
        }
        if let Some(n) = self.final_reply.as_ref().filter(|n| n.id == id) {
            return Some(n);
        }
        self.end_node.as_ref().filter(|n| n.id == id)
    }

    pub fn branch_for_node(&self, id: &str) -> Option<&FlowBranchLane> {
        self.branches.iter().find(|b| b.node.id == id)
    }
}

pub(super) fn plain_snippet(s: &str, max_chars: usize) -> String {
    let mut cleaned_lines = Vec::new();
    for raw in s.lines() {
        let trimmed = raw
            .trim()
            .trim_start_matches('#')
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim();
        if trimmed.is_empty() || trimmed.starts_with("```") {
            continue;
        }
        cleaned_lines.push(strip_markdown_links(trimmed));
    }
    let cleaned = cleaned_lines
        .join(" ")
        .replace('`', "")
        .replace("**", "")
        .replace("__", "");
    let cnt = cleaned.chars().count();
    if cnt > max_chars {
        format!("{}…", cleaned.chars().take(max_chars).collect::<String>())
    } else {
        cleaned
    }
}

fn strip_markdown_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find("](") {
            let label = &after_open[..close];
            let after_mid = &after_open[close + 2..];
            if let Some(end_paren) = after_mid.find(')') {
                out.push_str(label);
                rest = &after_mid[end_paren + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

fn normalize_status(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" | "success" => "done",
        "in_progress" | "running" | "queued" | "active" => "running",
        "blocked" | "failed" | "error" => "failed",
        "interrupted" | "cancelled" => "interrupted",
        _ => "pending",
    }
}

fn parse_plan_steps(args: &Value, result: &Value) -> Vec<(String, String, &'static str, String, Vec<(String, String)>)> {
    let arr = result
        .get("steps")
        .and_then(Value::as_array)
        .or_else(|| args.get("steps").and_then(Value::as_array));
    let Some(arr) = arr else {
        return Vec::new();
    };
    let mut top: Vec<(String, String, &'static str, String, Vec<(String, String)>)> = Vec::new();
    let mut children: Vec<(String, String, String)> = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        let Some(title) = item["title"]
            .as_str()
            .or_else(|| item["step"].as_str())
            .or_else(|| item["label"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let id = item["id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("step-{}", idx + 1));
        let status = normalize_status(item["status"].as_str().unwrap_or("pending"));
        let note = item["note"]
            .as_str()
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        if let Some(pid) = item["parent_id"]
            .as_str()
            .or_else(|| item["parentId"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            children.push((pid.to_owned(), title.to_owned(), status.to_owned()));
        } else {
            let substeps = item["substeps"]
                .as_array()
                .or_else(|| item["children"].as_array())
                .map(|subs| {
                    subs.iter()
                        .filter_map(|s| {
                            let stitle = s["title"].as_str()?.trim();
                            if stitle.is_empty() {
                                return None;
                            }
                            let st = normalize_status(s["status"].as_str().unwrap_or("pending"));
                            Some((stitle.to_owned(), st.to_owned()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            top.push((id, title.to_owned(), status, note, substeps));
        }
    }
    for (pid, stitle, st) in children {
        if let Some(parent) = top.iter_mut().find(|(id, ..)| id == &pid) {
            parent.4.push((stitle, st));
        }
    }
    top
}

struct TurnBuilder {
    turn: usize,
    status: &'static str,
    steps_count: usize,
    tools_count: usize,
    request: Option<FlowCardNode>,
    pre_nodes: Vec<FlowCardNode>,
    branches: Vec<FlowBranchLane>,
    active_branch_idx: Option<usize>,
    post_nodes: Vec<FlowCardNode>,
    pending_tools: Vec<(String, String, String)>,
}

impl TurnBuilder {
    fn new(turn: usize) -> Self {
        Self {
            turn,
            status: "done",
            steps_count: 0,
            tools_count: 0,
            request: None,
            pre_nodes: Vec::new(),
            branches: Vec::new(),
            active_branch_idx: None,
            post_nodes: Vec::new(),
            pending_tools: Vec::new(),
        }
    }

    fn push_node(&mut self, node: FlowCardNode) {
        if let Some(b_idx) = self.active_branch_idx
            && let Some(branch) = self.branches.get_mut(b_idx)
        {
            branch.children.push(node);
            return;
        }
        if self.branches.is_empty() {
            self.pre_nodes.push(node);
        } else {
            self.post_nodes.push(node);
        }
    }

    fn flush_tools_as_step(&mut self) {
        if self.pending_tools.is_empty() {
            return;
        }
        self.steps_count += 1;
        let count = self.pending_tools.len();
        let has_err = self.pending_tools.iter().any(|(_, _, st)| st == "error");
        let has_run = self.pending_tools.iter().any(|(_, _, st)| st == "running");
        let st = if has_run {
            "running"
        } else if has_err {
            "failed"
        } else {
            "done"
        };
        let first_title = self
            .pending_tools
            .first()
            .map(|(t, _, _)| t.clone())
            .unwrap_or_else(|| "工具调用".into());
        let title = if count == 1 {
            first_title
        } else {
            format!("{first_title} 等 {count} 项操作")
        };
        let summary = self
            .pending_tools
            .iter()
            .take(3)
            .map(|(t, s, _)| {
                if s.is_empty() {
                    t.clone()
                } else {
                    format!("{t} · {}", plain_snippet(s, 28))
                }
            })
            .collect::<Vec<_>>()
            .join(" / ");
        let detail = self
            .pending_tools
            .iter()
            .enumerate()
            .map(|(i, (t, s, st))| format!("{}. [{}] {} — {}", i + 1, st, t, s))
            .collect::<Vec<_>>()
            .join("\n");
        let tools_owned = std::mem::take(&mut self.pending_tools);
        let node = FlowCardNode {
            id: format!("t{}-step-{}", self.turn, self.steps_count),
            kind: "step",
            kind_label: "AI 步骤",
            title,
            summary,
            status: st,
            tools: tools_owned,
            reasoning: String::new(),
            full_detail: detail,
            substeps: Vec::new(),
        };
        self.push_node(node);
    }

    fn handle_plan_tool(&mut self, name: &str, args: &Value, result: &Value) {
        match name {
            "plan_set" | "update_plan" | "todo_write" => {
                let parsed = parse_plan_steps(args, result);
                if parsed.is_empty() {
                    return;
                }
                self.flush_tools_as_step();
                // Create or update plan branches while preserving existing children for matching ids.
                let mut next_active = None;
                for (i, (pid, title, status, note, substeps)) in parsed.into_iter().enumerate() {
                    if let Some(existing_idx) = self.branches.iter().position(|b| b.plan_id == pid)
                    {
                        let b = &mut self.branches[existing_idx];
                        b.node.title = title;
                        b.node.status = status;
                        if !note.is_empty() {
                            b.node.summary = plain_snippet(&note, 80);
                            b.node.full_detail = note;
                        }
                        if !substeps.is_empty() {
                            b.node.substeps = substeps;
                        }
                        if status == "running" {
                            next_active = Some(existing_idx);
                        }
                    } else {
                        let branch_idx = self.branches.len();
                        let display_num = branch_idx + 1;
                        let summary = if note.is_empty() {
                            String::new()
                        } else {
                            plain_snippet(&note, 80)
                        };
                        self.branches.push(FlowBranchLane {
                            plan_id: pid.clone(),
                            index: display_num,
                            node: FlowCardNode {
                                id: format!("t{}-branch-{}-{}", self.turn, display_num, pid),
                                kind: "branch",
                                kind_label: "任务分支",
                                title,
                                summary,
                                status,
                                tools: Vec::new(),
                                reasoning: String::new(),
                                full_detail: note,
                                substeps,
                            },
                            children: Vec::new(),
                        });
                        if status == "running" || (next_active.is_none() && i == 0) {
                            next_active = Some(branch_idx);
                        }
                    }
                }
                if next_active.is_some() {
                    self.active_branch_idx = next_active;
                }
            }
            "plan_update" => {
                let target_id = args["id"]
                    .as_str()
                    .or_else(|| args["step_id"].as_str())
                    .or_else(|| result["step"]["id"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let raw_status = args["status"]
                    .as_str()
                    .or_else(|| result["step"]["status"].as_str())
                    .unwrap_or("");
                let note = args["note"]
                    .as_str()
                    .or_else(|| result["step"]["note"].as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if let Some(tid) = target_id
                    && let Some(idx) = self.branches.iter().position(|b| b.plan_id == tid)
                {
                    let st = if raw_status.is_empty() {
                        self.branches[idx].node.status
                    } else {
                        normalize_status(raw_status)
                    };
                    if st == "running" && self.active_branch_idx != Some(idx) {
                        // Flush previous branch's tools before switching to the new branch.
                        self.flush_tools_as_step();
                        self.active_branch_idx = Some(idx);
                    }
                    let b = &mut self.branches[idx];
                    b.node.status = st;
                    if !note.is_empty() {
                        b.node.summary = plain_snippet(note, 80);
                        b.node.full_detail = note.to_owned();
                    }
                    if st == "done" {
                        // Flush completed branch tools into that branch, then advance if another is active.
                        self.flush_tools_as_step();
                        if let Some(next_run) =
                            self.branches.iter().position(|b| b.node.status == "running")
                        {
                            self.active_branch_idx = Some(next_run);
                        } else if self.branches.iter().all(|b| b.node.status == "done") {
                            self.active_branch_idx = None;
                        }
                    }
                }
            }
            "plan_add_substeps" => {
                let parent_id = args["parent_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(pid) = parent_id
                    && let Some(branch) = self.branches.iter_mut().find(|b| b.plan_id == pid)
                    && let Some(subs) = args["steps"].as_array()
                {
                    for s in subs {
                        if let Some(stitle) = s["title"].as_str().map(str::trim).filter(|v| !v.is_empty()) {
                            let st = normalize_status(s["status"].as_str().unwrap_or("pending"));
                            if !branch.node.substeps.iter().any(|(t, _)| t == stitle) {
                                branch.node.substeps.push((stitle.to_owned(), st.to_owned()));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn finish(mut self, force_running: bool) -> Option<FlowTurnGroup> {
        self.flush_tools_as_step();
        if force_running {
            self.status = "running";
        }
        if self.request.is_none()
            && self.pre_nodes.is_empty()
            && self.branches.is_empty()
            && self.post_nodes.is_empty()
        {
            return None;
        }

        // A running turn only has progress narration; promote a reply after the turn settles.
        let mut final_reply: Option<FlowCardNode> = None;
        if !force_running {
            // 1. Check post_nodes from the end for the final assistant reply.
            if let Some(pos) = self.post_nodes.iter().rposition(|n| n.kind == "reply") {
                let mut node = self.post_nodes.remove(pos);
                node.kind = "final_reply";
                node.kind_label = "最终回复";
                node.title = plain_snippet(&node.full_detail, 64);
                node.summary = plain_snippet(&node.full_detail, 170);
                final_reply = Some(node);
            } else {
                // 2. Otherwise check the last branch that has a trailing reply (after all tools).
                let last_branch_reply =
                    self.branches.iter().enumerate().rev().find_map(|(bi, b)| {
                        b.children.last().filter(|c| c.kind == "reply").map(|_| bi)
                    });
                if let Some(bi) = last_branch_reply {
                    if let Some(mut node) = self.branches[bi].children.pop() {
                        node.kind = "final_reply";
                        node.kind_label = "最终回复";
                        node.title = plain_snippet(&node.full_detail, 64);
                        node.summary = plain_snippet(&node.full_detail, 170);
                        final_reply = Some(node);
                    }
                } else if self.branches.is_empty()
                    && let Some(pos) = self.pre_nodes.iter().rposition(|n| n.kind == "reply")
                {
                    let mut node = self.pre_nodes.remove(pos);
                    node.kind = "final_reply";
                    node.kind_label = "最终回复";
                    node.title = plain_snippet(&node.full_detail, 64);
                    node.summary = plain_snippet(&node.full_detail, 170);
                    final_reply = Some(node);
                }
            }
        }

        // Demote all remaining intermediate assistant messages to quiet `阶段进展`
        let demote = |n: &mut FlowCardNode| {
            if n.kind == "reply" {
                n.kind = "progress";
                n.kind_label = "阶段进展";
            }
        };
        for n in &mut self.pre_nodes {
            demote(n);
        }
        for b in &mut self.branches {
            for c in &mut b.children {
                demote(c);
            }
        }
        for n in &mut self.post_nodes {
            demote(n);
        }

        // Populate branch tool summary counts so each branch card is informative in drawer too.
        for b in &mut self.branches {
            let child_tools: Vec<(String, String, String)> = b
                .children
                .iter()
                .flat_map(|c| c.tools.iter().cloned())
                .collect();
            if b.node.tools.is_empty() {
                b.node.tools = child_tools;
            }
        }

        // Only emit a `plan_hub` fan-out header when there are actual branches (>= 2 plan steps,
        // or at least 1 subagent branch). If there's only 1 trivial branch with no subagent,
        // keep it inline unless it came from an explicit plan with steps.
        let plan_hub = if !self.branches.is_empty() {
            let done_cnt = self
                .branches
                .iter()
                .filter(|b| b.node.status == "done")
                .count();
            let running_cnt = self
                .branches
                .iter()
                .filter(|b| b.node.status == "running")
                .count();
            let failed_cnt = self
                .branches
                .iter()
                .filter(|b| b.node.status == "failed")
                .count();
            let hub_status = if running_cnt > 0 {
                "running"
            } else if failed_cnt > 0 {
                "failed"
            } else if done_cnt == self.branches.len() {
                "done"
            } else {
                "pending"
            };
            let branch_titles = self
                .branches
                .iter()
                .enumerate()
                .map(|(i, b)| format!("{}. [{}] {}", i + 1, b.node.status, b.node.title))
                .collect::<Vec<_>>()
                .join("\n");
            Some(FlowCardNode {
                id: format!("t{}-plan-hub", self.turn),
                kind: "plan_hub",
                kind_label: "任务规划",
                title: format!("任务拆解 · {} 个分支", self.branches.len()),
                summary: format!("已完成 {done_cnt}/{} 个任务分支", self.branches.len()),
                status: hub_status,
                tools: Vec::new(),
                reasoning: String::new(),
                full_detail: branch_titles,
                substeps: self
                    .branches
                    .iter()
                    .map(|b| (b.node.title.clone(), b.node.status.to_owned()))
                    .collect(),
            })
        } else {
            None
        };

        let end_node = Some(FlowCardNode {
            id: format!("t{}-end", self.turn),
            kind: "end",
            kind_label: "结束",
            title: match self.status {
                "running" => "进行中".into(),
                "failed" => "执行失败".into(),
                "interrupted" => "已中断".into(),
                _ => "本轮完成".into(),
            },
            summary: format!("{} 步 · {} 次工具", self.steps_count, self.tools_count),
            status: self.status,
            tools: Vec::new(),
            reasoning: String::new(),
            full_detail: String::new(),
            substeps: Vec::new(),
        });

        Some(FlowTurnGroup {
            turn: self.turn,
            status: self.status,
            steps_count: self.steps_count,
            tools_count: self.tools_count,
            request: self.request,
            pre_nodes: self.pre_nodes,
            plan_hub,
            branches: self.branches,
            post_nodes: self.post_nodes,
            final_reply,
            end_node,
        })
    }
}

pub(super) fn build_flow_turns_from_blocks(
    blocks: &[TranscriptBlock],
    active_running: bool,
) -> Vec<FlowTurnGroup> {
    let mut turns: Vec<FlowTurnGroup> = Vec::new();
    let mut current: Option<TurnBuilder> = None;

    for blk in blocks {
        match blk {
            TranscriptBlock::User {
                turn,
                text,
                interjection: false,
                ..
            } => {
                if let Some(prev) = current.take()
                    && let Some(group) = prev.finish(false)
                {
                    turns.push(group);
                }
                let tnum = if *turn > 0 { *turn } else { turns.len() + 1 };
                let mut tb = TurnBuilder::new(tnum);
                tb.request = Some(FlowCardNode {
                    id: format!("t{tnum}-req"),
                    kind: "request",
                    kind_label: "用户请求",
                    title: plain_snippet(text, 54),
                    summary: plain_snippet(text, 100),
                    status: "done",
                    tools: Vec::new(),
                    reasoning: String::new(),
                    full_detail: text.clone(),
                    substeps: Vec::new(),
                });
                current = Some(tb);
            }
            TranscriptBlock::Tool {
                name,
                meta,
                status,
                full_args,
                full_result,
                ..
            } => {
                let tb = current.get_or_insert_with(|| TurnBuilder::new(turns.len() + 1));
                tb.tools_count += 1;
                if status == "running" {
                    tb.status = "running";
                }
                if matches!(
                    name.as_str(),
                    "plan_set" | "plan_update" | "plan_add_substeps" | "update_plan" | "todo_write"
                ) {
                    let args_val = full_args.value();
                    let res_val = full_result.value();
                    tb.handle_plan_tool(name, &args_val, &res_val);
                } else {
                    tb.pending_tools.push((
                        meta.title.clone(),
                        meta.summary.clone(),
                        status.clone(),
                    ));
                }
            }
            TranscriptBlock::Subagent {
                seq,
                task_id,
                title,
                status,
                summary,
                ..
            } => {
                let tb = current.get_or_insert_with(|| TurnBuilder::new(turns.len() + 1));
                tb.flush_tools_as_step();
                tb.tools_count += 1;
                tb.steps_count += 1;
                let st = normalize_status(status);
                if st == "running" {
                    tb.status = "running";
                }
                let idx = tb.branches.len() + 1;
                let pid = if task_id.is_empty() {
                    format!("subagent-{seq}")
                } else {
                    task_id.clone()
                };
                tb.branches.push(FlowBranchLane {
                    plan_id: pid.clone(),
                    index: idx,
                    node: FlowCardNode {
                        id: format!("t{}-subagent-{seq}", tb.turn),
                        kind: "subagent",
                        kind_label: "子代理",
                        title: title.clone(),
                        summary: plain_snippet(summary, 92),
                        status: st,
                        tools: Vec::new(),
                        reasoning: String::new(),
                        full_detail: summary.clone(),
                        substeps: Vec::new(),
                    },
                    children: Vec::new(),
                });
            }
            TranscriptBlock::Assistant {
                seq,
                text,
                reasoning,
                streaming,
                ..
            } => {
                let tb = current.get_or_insert_with(|| TurnBuilder::new(turns.len() + 1));
                tb.flush_tools_as_step();
                if *streaming {
                    tb.status = "running";
                }
                if !text.trim().is_empty() {
                    tb.steps_count += 1;
                    tb.push_node(FlowCardNode {
                        id: format!("t{}-reply-{seq}", tb.turn),
                        kind: "reply",
                        kind_label: "回复",
                        title: plain_snippet(text, 52),
                        summary: if !reasoning.trim().is_empty() {
                            format!("含思考过程 · {}", plain_snippet(text, 80))
                        } else {
                            plain_snippet(text, 96)
                        },
                        status: if *streaming { "running" } else { "done" },
                        tools: Vec::new(),
                        reasoning: reasoning.clone(),
                        full_detail: text.clone(),
                        substeps: Vec::new(),
                    });
                }
            }
            TranscriptBlock::TurnError {
                message,
                interrupted,
                ..
            } => {
                let tb = current.get_or_insert_with(|| TurnBuilder::new(turns.len() + 1));
                tb.status = if *interrupted { "interrupted" } else { "failed" };
                tb.flush_tools_as_step();
                tb.post_nodes.push(FlowCardNode {
                    id: format!("t{}-err", tb.turn),
                    kind: "error",
                    kind_label: if *interrupted { "已中断" } else { "错误" },
                    title: plain_snippet(message, 48),
                    summary: plain_snippet(message, 96),
                    status: tb.status,
                    tools: Vec::new(),
                    reasoning: String::new(),
                    full_detail: message.clone(),
                    substeps: Vec::new(),
                });
            }
            _ => {}
        }
    }

    if let Some(last) = current.take()
        && let Some(group) = last.finish(active_running)
    {
        turns.push(group);
    }

    turns
}

pub(super) fn build_flow_turns(app: &AppRuntime) -> Vec<FlowTurnGroup> {
    let mut turns = build_flow_turns_from_blocks(&app.transcript_blocks, app.is_active_running());
    // Fallback for compacted historical sessions where `plan/updated` populated `cached_plan`
    // even if raw `plan_set` tool arguments were trimmed.
    if !app.cached_plan.is_empty()
        && let Some(last) = turns.last_mut()
        && last.branches.is_empty()
    {
        let mut branches = Vec::with_capacity(app.cached_plan.len());
        for (i, step) in app.cached_plan.iter().enumerate() {
            let st = normalize_status(&step.status);
            let substeps: Vec<(String, String)> = step
                .substeps
                .iter()
                .map(|sub| (sub.title.clone(), normalize_status(&sub.status).to_string()))
                .collect();
            let note = step.note.clone().unwrap_or_default();
            let summary = if note.is_empty() {
                String::new()
            } else {
                plain_snippet(&note, 80)
            };
            let pid = format!("cached-{}", i + 1);
            branches.push(FlowBranchLane {
                plan_id: pid.clone(),
                index: i + 1,
                node: FlowCardNode {
                    id: format!("t{}-branch-{}-{}", last.turn, i + 1, pid),
                    kind: "branch",
                    kind_label: "任务分支",
                    title: step.title.clone(),
                    summary,
                    status: st,
                    tools: Vec::new(),
                    reasoning: String::new(),
                    full_detail: note,
                    substeps,
                },
                children: Vec::new(),
            });
        }
        if !branches.is_empty() {
            let done_cnt = branches.iter().filter(|b| b.node.status == "done").count();
            let running_cnt = branches.iter().filter(|b| b.node.status == "running").count();
            let failed_cnt = branches.iter().filter(|b| b.node.status == "failed").count();
            let hub_status = if running_cnt > 0 {
                "running"
            } else if failed_cnt > 0 {
                "failed"
            } else if done_cnt == branches.len() {
                "done"
            } else {
                "pending"
            };
            let hub_detail = branches
                .iter()
                .enumerate()
                .map(|(i, b)| format!("{}. [{}] {}", i + 1, b.node.status, b.node.title))
                .collect::<Vec<_>>()
                .join("\n");
            let hub_substeps = branches
                .iter()
                .map(|b| (b.node.title.clone(), b.node.status.to_string()))
                .collect();
            last.plan_hub = Some(FlowCardNode {
                id: format!("t{}-plan-hub", last.turn),
                kind: "plan_hub",
                kind_label: "任务规划",
                title: format!("任务规划 · {} 个并行分支", branches.len()),
                summary: format!("已完成 {done_cnt} / {}", branches.len()),
                status: hub_status,
                tools: Vec::new(),
                reasoning: String::new(),
                full_detail: hub_detail,
                substeps: hub_substeps,
            });
            last.branches = branches;
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::ToolIcon;
    use crate::state::CompactText;
    use crate::tool_format::ToolDisplayMeta;
    use serde_json::json;

    fn tool_block(seq: i64, name: &str, title: &str, summary: &str, args: Value) -> TranscriptBlock {
        TranscriptBlock::Tool {
            seq,
            call_id: format!("c{seq}"),
            name: name.into(),
            meta: ToolDisplayMeta {
                icon: ToolIcon::Context,
                title: title.into(),
                summary: summary.into(),
                shell_badge: None,
                diff_stats: None,
                duration_label: None,
            },
            status: "done".into(),
            full_args: CompactText::from(args.to_string()),
            full_result: CompactText::from("{}".to_string()),
            detail_seq: None,
            result_preview: String::new(),
        }
    }

    #[test]
    fn flow_turns_auto_branch_on_plan_set_and_specialize_final_reply() {
        let blocks = vec![
            TranscriptBlock::User {
                seq: 1,
                turn: 1,
                text: "请完成四年级训练并审计".into(),
                studio_badge: None,
                attachments: Vec::new(),
                interjection: false,
            },
            TranscriptBlock::Assistant {
                seq: 2,
                turn: 1,
                text: "我先读文档，再跑基线".into(),
                reasoning: String::new(),
                streaming: false,
                tool_progress: None,
                question: None,
            },
            tool_block(
                3,
                "plan_set",
                "设定了任务计划",
                "3 项步骤",
                json!({
                    "steps": [
                        {"id": "read", "title": "阅读交接文档", "status": "in_progress"},
                        {"id": "train", "title": "训练四年级模型", "status": "pending"},
                        {"id": "audit", "title": "零遗忘联合审计", "status": "pending"}
                    ]
                }),
            ),
            tool_block(4, "read_file", "读取了文件", "AGENTS.md", json!({})),
            tool_block(
                5,
                "plan_update",
                "更新了任务进度",
                "read 完成",
                json!({"id": "read", "status": "done", "note": "已阅读规范"}),
            ),
            tool_block(
                6,
                "plan_update",
                "更新了任务进度",
                "train 进行中",
                json!({"id": "train", "status": "in_progress"}),
            ),
            tool_block(7, "exec_command", "运行了命令", "cargo test", json!({})),
            tool_block(
                8,
                "plan_update",
                "更新了任务进度",
                "train 完成",
                json!({"id": "train", "status": "done"}),
            ),
            tool_block(
                9,
                "plan_update",
                "更新了任务进度",
                "audit 完成",
                json!({"id": "audit", "status": "done"}),
            ),
            TranscriptBlock::Assistant {
                seq: 10,
                turn: 1,
                text: "**已完成**\n- [school_grade4.rs](src/school_grade4.rs#L10)".into(),
                reasoning: "核对全部指标".into(),
                streaming: false,
                tool_progress: None,
                question: None,
            },
        ];

        let turns = build_flow_turns_from_blocks(&blocks, false);
        assert_eq!(turns.len(), 1);
        let t = &turns[0];
        assert!(t.plan_hub.is_some());
        assert_eq!(t.branches.len(), 3);
        assert_eq!(t.branches[0].plan_id, "read");
        assert_eq!(t.branches[0].children.len(), 1);
        assert_eq!(t.branches[1].plan_id, "train");
        assert_eq!(t.branches[1].children.len(), 1);
        assert_eq!(t.branches[2].plan_id, "audit");

        // Intermediate reply was demoted to progress
        assert_eq!(t.pre_nodes.len(), 1);
        assert_eq!(t.pre_nodes[0].kind, "progress");
        assert_eq!(t.pre_nodes[0].kind_label, "阶段进展");

        // Final reply is specialized and keeps full raw Markdown for synced rendering
        let final_node = t.final_reply.as_ref().expect("final_reply promoted");
        assert_eq!(final_node.kind, "final_reply");
        assert_eq!(final_node.kind_label, "最终回复");
        assert!(final_node.full_detail.contains("[school_grade4.rs](src/school_grade4.rs#L10)"));
        assert!(!final_node.title.contains("**"));
        assert!(!final_node.title.contains("src/school_grade4.rs"));
    }

    #[test]
    fn running_turn_does_not_promote_progress_to_final_reply() {
        let blocks = vec![
            TranscriptBlock::User {
                seq: 1,
                turn: 1,
                text: "继续执行检查".into(),
                studio_badge: None,
                attachments: Vec::new(),
                interjection: false,
            },
            TranscriptBlock::Assistant {
                seq: 2,
                turn: 1,
                text: "我正在继续检查，尚未完成".into(),
                reasoning: String::new(),
                streaming: false,
                tool_progress: None,
                question: None,
            },
            tool_block(3, "read_file", "读取了文件", "继续核对源码", json!({})),
        ];

        let turns = build_flow_turns_from_blocks(&blocks, true);
        assert_eq!(turns.len(), 1);
        let turn = &turns[0];
        assert_eq!(turn.status, "running");
        assert!(turn.final_reply.is_none());
        assert!(turn.pre_nodes.iter().any(|node| node.kind == "progress"));
        assert!(turn.pre_nodes.iter().all(|node| node.kind != "final_reply"));
    }
}

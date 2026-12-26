//! Event extractors (approvals, plans, visual evidence, notes, context usage) and domain DTOs.

use super::*;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct PendingApproval {
    pub seq: i64,
    pub call_id: String,
    pub tool: String,
    pub summary: String,
    pub allow_project: bool,
    pub once_only: bool,
    pub workdir: String,
    pub shell: String,
    pub unsandboxed: bool,
    pub outside_paths: Vec<String>,
    pub outside_write: bool,
    pub review_reason: String,
}

pub fn extract_pending_approvals(events: &[AgentEventItem]) -> Vec<PendingApproval> {
    // A tool can request a separate outside-path grant after an earlier decision.
    let decided: HashMap<&str, i64> = events
        .iter()
        .filter(|e| e.event_type == "approval/decision")
        .filter_map(|e| Some((e.data["call_id"].as_str()?, e.seq)))
        .collect();

    events
        .iter()
        .filter(|e| e.event_type == "approval/request")
        .filter_map(|e| {
            let call_id = e.data["call_id"].as_str()?.to_owned();
            if decided.get(call_id.as_str()).is_some_and(|seq| *seq >= e.seq) {
                return None;
            }
            let tool = e.data["tool"].as_str().unwrap_or("tool").to_owned();
            let raw_args = e.data["arguments"].as_str().unwrap_or("");
            let parsed_args = serde_json::from_str::<Value>(raw_args)
                .ok()
                .or_else(|| e.data["full_arguments"].is_object().then(|| e.data["full_arguments"].clone()))
                .unwrap_or(Value::Null);
            let summary = parsed_args["cmd"]
                .as_str()
                .or_else(|| parsed_args["command"].as_str())
                .or_else(|| parsed_args["program"].as_str())
                .or_else(|| parsed_args["path"].as_str())
                .or_else(|| parsed_args["url"].as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| raw_args.chars().take(240).collect());
            let workdir = parsed_args["workdir"]
                .as_str()
                .or_else(|| parsed_args["cwd"].as_str())
                .or_else(|| parsed_args["workspace_root"].as_str())
                .unwrap_or("")
                .to_owned();
            let outside_paths = e.data["outside_paths"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            Some(PendingApproval {
                seq: e.seq,
                call_id,
                tool,
                summary,
                allow_project: e.data["project"].is_string(),
                once_only: e.data["once_only"].as_bool().unwrap_or(false),
                workdir,
                shell: e.data["shell"].as_str().unwrap_or("").to_owned(),
                unsandboxed: e.data["unsandboxed"].as_bool().unwrap_or(false),
                outside_paths,
                outside_write: e.data["outside_write"].as_bool().unwrap_or(false),
                review_reason: e.data["review_reason"].as_str().unwrap_or("").to_owned(),
            })
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct PlanStepItem {
    pub title: String,
    pub status: String,
    pub note: Option<String>,
    pub substeps: Vec<PlanStepItem>,
}

fn parse_plan_steps_array(arr: &[Value]) -> Vec<PlanStepItem> {
    let mut top: Vec<(String, PlanStepItem)> = Vec::new();
    let mut children: Vec<(String, PlanStepItem)> = Vec::new();

    for (idx, s) in arr.iter().enumerate() {
        let Some(title) = s["title"]
            .as_str()
            .or_else(|| s["step"].as_str())
            .or_else(|| s["label"].as_str())
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let id = s["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("s{}", idx + 1));
        let status = s["status"].as_str().unwrap_or("pending").to_owned();
        let note = s["note"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned);
        let substeps = s["substeps"]
            .as_array()
            .or_else(|| s["children"].as_array())
            .or_else(|| s["items"].as_array())
            .map(|sub| parse_plan_steps_array(sub))
            .unwrap_or_default();
        let item = PlanStepItem {
            title: title.to_owned(),
            status,
            note,
            substeps,
        };
        if let Some(pid) = s["parent_id"]
            .as_str()
            .or_else(|| s["parentId"].as_str())
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            children.push((pid.to_owned(), item));
        } else {
            top.push((id, item));
        }
    }

    for (pid, child) in children {
        if let Some((_, parent)) = top.iter_mut().find(|(id, _)| id == &pid) {
            parent.substeps.push(child);
        } else {
            top.push((String::new(), child));
        }
    }

    top.into_iter().map(|(_, item)| item).collect()
}

pub fn extract_latest_plan(events: &[AgentEventItem]) -> Vec<PlanStepItem> {
    for ev in events.iter().rev() {
        if ev.event_type == "turn/start" {
            // A new turn has started without emitting its own plan yet;
            // do not resurface the previous turn's completed plan card.
            return Vec::new();
        }
        if ev.event_type == "plan/updated" || ev.event_type == "task/plan" {
            let steps_arr = ev.data["steps"]
                .as_array()
                .or_else(|| ev.data["plan"]["steps"].as_array());
            if let Some(arr) = steps_arr {
                let items = parse_plan_steps_array(arr);
                if !items.is_empty() {
                    return items;
                }
            }
        }
    }
    Vec::new()
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct UserAttachmentInfo {
    pub name: String,
    pub attachment_id: String,
    pub is_image: bool,
    pub local_path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct MemoryEntry {
    pub kind: String,
    pub id: i64,
    pub title: String,
    pub summary: String,
    pub details: String,
    pub time: i64,
}

pub fn parse_memories_value(raw: &Value) -> Vec<MemoryEntry> {
    let mut rows = Vec::new();
    if let Some(arr) = raw["work"].as_array() {
        for item in arr {
            let mut details = Vec::new();
            if let Some(ap) = item["applies_to"].as_str().filter(|s| !s.is_empty()) {
                details.push(format!("适用：{ap}"));
            }
            if let Some(rk) = item["risks"].as_str().filter(|s| !s.is_empty()) {
                details.push(format!("风险：{rk}"));
            }
            if let Some(files) = item["files"].as_array()
                && !files.is_empty()
            {
                let names: Vec<_> = files.iter().filter_map(|v| v.as_str()).collect();
                if !names.is_empty() {
                    details.push(format!("文件：{}", names.join("、")));
                }
            }
            rows.push(MemoryEntry {
                kind: "work".into(),
                id: item["id"].as_i64().unwrap_or(0),
                title: if item["kind"].as_str() == Some("observer") {
                    "复盘经验".into()
                } else {
                    "工作记录".into()
                },
                summary: item["summary"].as_str().unwrap_or("").to_owned(),
                details: details.join(" · "),
                time: item["time"].as_i64().unwrap_or(0),
            });
        }
    }
    if let Some(arr) = raw["architecture"].as_array() {
        for item in arr {
            let mut details = Vec::new();
            if let Some(bd) = item["boundaries"].as_str().filter(|s| !s.is_empty()) {
                details.push(format!("边界：{bd}"));
            }
            if let Some(rk) = item["risks"].as_str().filter(|s| !s.is_empty()) {
                details.push(format!("风险：{rk}"));
            }
            rows.push(MemoryEntry {
                kind: "architecture".into(),
                id: item["id"].as_i64().unwrap_or(0),
                title: format!("架构 · {}", item["area"].as_str().unwrap_or("")),
                summary: item["summary"].as_str().unwrap_or("").to_owned(),
                details: details.join(" · "),
                time: item["time"].as_i64().unwrap_or(0),
            });
        }
    }
    rows.sort_by(|a, b| b.time.cmp(&a.time));
    rows
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct HistoryMessageItem {
    pub task_id: String,
    pub task_title: String,
    pub role: String,
    pub seq: i64,
    pub text: String,
    pub time: i64,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryCalendarData {
    pub month: String,
    pub months: Vec<String>,
    pub days: Vec<(String, usize)>,
}

#[derive(Clone, Debug)]
pub struct CalendarCell {
    pub date: String,
    pub day: u32,
    pub count: usize,
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Sakamoto's algorithm: returns 0 = Monday .. 6 = Sunday (matching `ChatHistoryModal.tsx`).
fn monday_first_weekday(year: i32, month: u32, day: u32) -> usize {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let m = (month.clamp(1, 12) - 1) as usize;
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[m] + day as i32).rem_euclid(7) as usize;
    (sun0 + 6) % 7
}

pub fn shift_calendar_month(month_str: &str, delta: i32) -> String {
    let mut parts = month_str.split('-');
    let year = parts
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(2026);
    let month = parts
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(11);
    let total = year * 12 + (month - 1) + delta;
    let ny = total.div_euclid(12);
    let nm = total.rem_euclid(12) + 1;
    format!("{ny:04}-{nm:02}")
}

pub fn build_calendar_month_cells(
    month_str: &str,
    days: &[(String, usize)],
) -> Vec<CalendarCell> {
    let mut parts = month_str.split('-');
    let Some(year) = parts.next().and_then(|s| s.parse::<i32>().ok()) else {
        return Vec::new();
    };
    let Some(month) = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&m| (1..=12).contains(&m))
    else {
        return Vec::new();
    };
    let counts: std::collections::HashMap<&str, usize> =
        days.iter().map(|(d, c)| (d.as_str(), *c)).collect();
    let lead = monday_first_weekday(year, month, 1);
    let total = days_in_month(year, month);
    let mut cells = Vec::with_capacity(lead + total as usize);
    for _ in 0..lead {
        cells.push(CalendarCell {
            date: String::new(),
            day: 0,
            count: 0,
        });
    }
    for d in 1..=total {
        let date = format!("{year:04}-{month:02}-{d:02}");
        let count = counts.get(date.as_str()).copied().unwrap_or(0);
        cells.push(CalendarCell {
            date,
            day: d,
            count,
        });
    }
    cells
}

/// Case-insensitive UTF-8 safe byte ranges matching `needle` inside `haystack`.
pub fn find_highlight_ranges(haystack: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
    let terms: Vec<String> = needle
        .split_whitespace()
        .map(|s| s.to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if terms.is_empty() || haystack.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let lower_chars: Vec<char> = chars
        .iter()
        .map(|(_, c)| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for term in &terms {
        let t_chars: Vec<char> = term.chars().collect();
        if t_chars.is_empty() || t_chars.len() > lower_chars.len() {
            continue;
        }
        let mut i = 0;
        while i + t_chars.len() <= lower_chars.len() {
            if lower_chars[i..i + t_chars.len()] == t_chars[..] {
                let start = chars[i].0;
                let end = if i + t_chars.len() < chars.len() {
                    chars[i + t_chars.len()].0
                } else {
                    haystack.len()
                };
                ranges.push(start..end);
                i += t_chars.len();
            } else {
                i += 1;
            }
        }
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    // Merge overlapping/adjacent ranges so StyledText highlights stay strictly non-overlapping & sorted
    let mut merged: Vec<std::ops::Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        if let Some(last) = merged.last_mut()
            && r.start <= last.end
        {
            last.end = last.end.max(r.end);
        } else {
            merged.push(r);
        }
    }
    merged
}

#[derive(Clone, Debug, Default)]
pub struct OfficeRecentDoc {
    pub path: String,
    pub name: String,
    pub slot_id: String,
    pub file_url: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SshServerItem {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: String,
    pub env_tier: String,
    #[serde(default)]
    pub require_approval: bool,
    #[serde(default)]
    pub key_path: Option<String>,
    #[serde(default)]
    pub default_dir: Option<String>,
    #[serde(default)]
    pub host_key_fingerprint: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SshUsageItem {
    pub action: String,
    pub summary: String,
    pub remote_path: Option<String>,
    pub task_id: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Default)]
pub struct SshAiStreamItem {
    pub task_id: String,
    pub server_id: String,
    pub touched: u64,
    pub buffered_bytes: usize,
}

#[derive(Clone, Debug, Default)]
pub struct SshSftpEntry {
    pub name: String,
    pub kind: String,
    pub size: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct BlueprintPlaybookSummary {
    pub id: String,
    pub title: String,
    pub trigger: String,
    pub summary: String,
    pub anchor_count: usize,
    pub pinned: bool,
    pub steps_count: usize,
    pub steps: Vec<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct BlueprintInboxItem {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub trigger: String,
    pub status: String,
    pub summary: String,
    pub anchor_files: Vec<String>,
    pub source_task_id: Option<String>,
    pub source_task_title: String,
    pub created_at: String,
    pub merged_playbook_id: Option<String>,
    pub environment: Vec<String>,
    pub pitfalls: Vec<String>,
    pub verify_commands: Vec<String>,
    pub modules_count: usize,
    pub relations_count: usize,
}

#[derive(Clone, Debug, Default)]
pub struct BlueprintStateSummary {
    pub graphs: Vec<(String, String)>,
    pub drifted_playbooks: usize,
    pub drifted_ports: usize,
    pub playbooks: Vec<BlueprintPlaybookSummary>,
    pub inbox: Vec<BlueprintInboxItem>,
}

pub const BLUEPRINT_CARD_W: f32 = 264.0;
pub const BLUEPRINT_CARD_H: f32 = 128.0;

/// Returns true if any node lacks coordinates or any two blueprint cards overlap.
pub fn blueprint_nodes_need_layout(nodes: &[KgNode]) -> bool {
    if nodes.is_empty() {
        return false;
    }
    let mut rects: Vec<(f32, f32)> = Vec::with_capacity(nodes.len());
    for n in nodes {
        let (Some(x), Some(y)) = (n.x, n.y) else {
            return true;
        };
        rects.push((x, y));
    }
    for i in 0..rects.len() {
        let (x1, y1) = rects[i];
        for &(x2, y2) in &rects[i + 1..] {
            if (x1 - x2).abs() < BLUEPRINT_CARD_W + 10.0 && (y1 - y2).abs() < BLUEPRINT_CARD_H + 10.0
            {
                return true;
            }
        }
    }
    false
}

/// Zero-overlap Global Connected-Component Left-to-Right Layered Auto-Layout for Blueprint Knowledge Graph
/// (Unreal Blueprint / Sugiyama node-graph flow: Base/Hub on left -> derived & dependent columns on right).
pub fn auto_layout_blueprint_nodes(
    nodes: &[KgNode],
    edges: &[KgEdge],
) -> std::collections::HashMap<String, (f32, f32)> {
    use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

    if nodes.is_empty() {
        return HashMap::new();
    }

    let node_by_id: HashMap<&str, &KgNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut name_to_id: HashMap<String, String> = HashMap::new();
    for n in nodes {
        name_to_id.insert(n.id.clone(), n.id.clone());
        name_to_id.insert(format!("{}.{}", n.namespace, n.name), n.id.clone());
        name_to_id.insert(n.name.clone(), n.id.clone());
    }

    // Build directed flow edges (flip `extends` so base/hub class sits on the LEFT and children fan out RIGHT)
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    let mut parents: HashMap<String, Vec<String>> = HashMap::new();
    let mut undir: HashMap<String, Vec<String>> = HashMap::new();
    let mut indeg: HashMap<String, usize> = nodes.iter().map(|n| (n.id.clone(), 0)).collect();
    let mut outdeg: HashMap<String, usize> = nodes.iter().map(|n| (n.id.clone(), 0)).collect();
    let mut seen_edge: HashSet<(String, String)> = HashSet::new();

    for e in edges {
        let src_s = e.source_entity.rsplit('.').next().unwrap_or(&e.source_entity);
        let dst_s = e.target_entity.rsplit('.').next().unwrap_or(&e.target_entity);
        let src = name_to_id
            .get(&e.source_entity)
            .or_else(|| name_to_id.get(src_s))
            .cloned();
        let dst = name_to_id
            .get(&e.target_entity)
            .or_else(|| name_to_id.get(dst_s))
            .cloned();
        if let (Some(u_raw), Some(v_raw)) = (src, dst)
            && u_raw != v_raw
        {
            let (u, v) = if e.relation.eq_ignore_ascii_case("extends") {
                (v_raw, u_raw)
            } else {
                (u_raw, v_raw)
            };
            if seen_edge.insert((u.clone(), v.clone())) {
                adj.entry(u.clone()).or_default().push(v.clone());
                parents.entry(v.clone()).or_default().push(u.clone());
                undir.entry(u.clone()).or_default().push(v.clone());
                undir.entry(v.clone()).or_default().push(u.clone());
                *indeg.entry(v).or_insert(0) += 1;
                *outdeg.entry(u).or_insert(0) += 1;
            }
        }
    }

    // Partition into connected components (BFS over undirected adjacency)
    let mut visited: HashSet<&str> = HashSet::new();
    let mut multi_components: Vec<Vec<&KgNode>> = Vec::new();
    let mut singletons: Vec<&KgNode> = Vec::new();

    for n in nodes {
        if !visited.insert(n.id.as_str()) {
            continue;
        }
        let mut comp: Vec<&KgNode> = Vec::new();
        let mut q: VecDeque<&str> = VecDeque::new();
        q.push_back(n.id.as_str());
        while let Some(cur) = q.pop_front() {
            if let Some(node) = node_by_id.get(cur) {
                comp.push(*node);
            }
            if let Some(neighbors) = undir.get(cur) {
                for nxt in neighbors {
                    if visited.insert(nxt.as_str()) {
                        q.push_back(nxt.as_str());
                    }
                }
            }
        }
        if comp.len() <= 1 {
            singletons.extend(comp);
        } else {
            multi_components.push(comp);
        }
    }

    // Largest connected architecture graph first, then deterministic namespace/name tie-break
    multi_components.sort_by(|a, b| {
        b.len()
            .cmp(&a.len())
            .then_with(|| a[0].namespace.cmp(&b[0].namespace))
            .then_with(|| a[0].name.cmp(&b[0].name))
    });

    let col_gap = 104.0_f32;
    let row_gap = 24.0_f32;
    let col_stride = BLUEPRINT_CARD_W + col_gap;
    let row_stride = BLUEPRINT_CARD_H + row_gap;
    let component_gap = 64.0_f32;
    let max_per_col = 6usize;

    let mut out: HashMap<String, (f32, f32)> = HashMap::new();
    let mut cursor_y = 32.0_f32;

    for comp in multi_components {
        let mut local_indeg: HashMap<&str, usize> = comp
            .iter()
            .map(|n| (n.id.as_str(), indeg.get(&n.id).copied().unwrap_or(0)))
            .collect();
        let mut col_idx: HashMap<&str, usize> = HashMap::new();
        let mut q: VecDeque<&str> = VecDeque::new();

        for n in &comp {
            if local_indeg.get(n.id.as_str()).copied().unwrap_or(0) == 0 {
                col_idx.insert(n.id.as_str(), 0);
                q.push_back(n.id.as_str());
            }
        }
        // Fallback if component is a pure directed cycle: pick highest net fan-out node as root
        if q.is_empty()
            && let Some(root) = comp.iter().max_by_key(|n| {
                let o = outdeg.get(&n.id).copied().unwrap_or(0) as isize;
                let i = indeg.get(&n.id).copied().unwrap_or(0) as isize;
                (o - i, o)
            })
        {
            col_idx.insert(root.id.as_str(), 0);
            q.push_back(root.id.as_str());
        }

        let max_rank = comp.len().min(8);
        let mut processed: HashSet<&str> = HashSet::new();
        while let Some(u) = q.pop_front() {
            if !processed.insert(u) {
                continue;
            }
            let cu = col_idx.get(u).copied().unwrap_or(0);
            if let Some(nexts) = adj.get(u) {
                for v in nexts {
                    let v_str = v.as_str();
                    if !local_indeg.contains_key(v_str) {
                        continue;
                    }
                    let next_rank = (cu + 1).min(max_rank);
                    let entry = col_idx.entry(v_str).or_insert(0);
                    if next_rank > *entry {
                        *entry = next_rank;
                    }
                    if let Some(d) = local_indeg.get_mut(v_str) {
                        *d = d.saturating_sub(1);
                        if *d == 0 {
                            q.push_back(v_str);
                        }
                    }
                }
            }
        }
        // Any remaining cycle members not yet popped get placed beside their parents or col 0
        for n in &comp {
            col_idx.entry(n.id.as_str()).or_insert(0);
        }

        let mut cols: BTreeMap<usize, Vec<&KgNode>> = BTreeMap::new();
        for n in &comp {
            let c = col_idx.get(n.id.as_str()).copied().unwrap_or(0);
            cols.entry(c).or_default().push(*n);
        }

        // Order nodes per column using parent barycenter to minimize edge crossings,
        // and split any oversized column (> max_per_col) cleanly into adjacent right columns.
        let mut row_pos: HashMap<&str, f32> = HashMap::new();
        let mut final_cols: Vec<Vec<&KgNode>> = Vec::new();

        for (c, mut list) in cols {
            if c == 0 {
                list.sort_by(|a, b| {
                    a.namespace
                        .cmp(&b.namespace)
                        .then_with(|| {
                            outdeg
                                .get(&b.id)
                                .copied()
                                .unwrap_or(0)
                                .cmp(&outdeg.get(&a.id).copied().unwrap_or(0))
                        })
                        .then_with(|| a.name.cmp(&b.name))
                });
            } else {
                list.sort_by(|a, b| {
                    let bary = |node: &KgNode| -> f32 {
                        let Some(ps) = parents.get(&node.id) else {
                            return f32::MAX;
                        };
                        let mut sum = 0.0_f32;
                        let mut cnt = 0usize;
                        for p in ps {
                            if let Some(&r) = row_pos.get(p.as_str()) {
                                sum += r;
                                cnt += 1;
                            }
                        }
                        if cnt == 0 {
                            f32::MAX
                        } else {
                            sum / (cnt as f32)
                        }
                    };
                    let ba = bary(a);
                    let bb = bary(b);
                    ba.partial_cmp(&bb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.namespace.cmp(&b.namespace))
                        .then_with(|| a.name.cmp(&b.name))
                });
            }
            for (idx, n) in list.iter().enumerate() {
                row_pos.insert(n.id.as_str(), idx as f32);
            }
            for chunk in list.chunks(max_per_col) {
                final_cols.push(chunk.to_vec());
            }
        }

        let max_rows = final_cols.iter().map(Vec::len).max().unwrap_or(1);
        let lane_height = (max_rows as f32) * row_stride - row_gap;

        for (c_idx, col_nodes) in final_cols.iter().enumerate() {
            let col_h = (col_nodes.len() as f32) * row_stride - row_gap;
            // Vertically center sparser hub columns (like Unreal Blueprint!)
            let y_offset = cursor_y + ((lane_height - col_h) * 0.5).max(0.0);
            let x = 36.0 + (c_idx as f32) * col_stride;
            for (r_idx, node) in col_nodes.iter().enumerate() {
                let y = y_offset + (r_idx as f32) * row_stride;
                out.insert(node.id.clone(), (x, y));
            }
        }

        cursor_y += lane_height + component_gap;
    }

    // Place any isolated singleton entities in a clean 4-column grid below connected graphs
    if !singletons.is_empty() {
        singletons.sort_by(|a, b| a.namespace.cmp(&b.namespace).then_with(|| a.name.cmp(&b.name)));
        let grid_cols = 4usize;
        for (i, node) in singletons.iter().enumerate() {
            let c = i % grid_cols;
            let r = i / grid_cols;
            let x = 36.0 + (c as f32) * col_stride;
            let y = cursor_y + (r as f32) * row_stride;
            out.insert(node.id.clone(), (x, y));
        }
    }

    out
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct WorkflowDraftItem {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub source_task: String,
    pub chat_task: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct WorkflowDraftFile {
    pub path: String,
    pub status: String,
    pub original: Option<String>,
    pub current: String,
}

#[derive(Clone, Debug, Default)]
pub struct RequestContextMeta {
    pub id: i64,
    pub model: String,
    pub message_count: usize,
    pub estimated_tokens: u64,
}

#[derive(Clone, Debug, Default)]
pub struct ShellEnvStatus {
    pub available: bool,
    pub os: String,
    pub executable: String,
    pub version: String,
    pub error: String,
}

#[derive(Clone, Debug, Default)]
pub struct ShellInstallState {
    pub running: bool,
    pub status: String,
    pub progress: u8,
    pub message: String,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
}

pub fn parse_shell_install_state(raw: &Value) -> ShellInstallState {
    let status = raw["status"]
        .as_str()
        .or_else(|| raw["state"].as_str())
        .unwrap_or("idle")
        .to_owned();
    let running = raw["running"].as_bool().unwrap_or_else(|| {
        matches!(
            status.as_str(),
            "running" | "downloading" | "installing" | "pending" | "starting" | "cancelling"
        )
    });
    let command = raw["command"].as_str().unwrap_or("").to_owned();
    let stdout = raw["stdout"].as_str().unwrap_or("").to_owned();
    let stderr = raw["stderr"].as_str().unwrap_or("").to_owned();
    let exit_code = raw["exit_code"].as_i64().map(|v| v as i32);
    let error = raw["error"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    let progress = raw["progress"]
        .as_u64()
        .or_else(|| raw["percent"].as_u64())
        .unwrap_or(match status.as_str() {
            "done" | "completed" | "installed" | "succeeded" | "ok" => 100,
            "running" | "downloading" | "installing" | "starting" | "cancelling" => 50,
            _ => 0,
        })
        .min(100) as u8;
    let last_log_line = stderr
        .lines()
        .rev()
        .chain(stdout.lines().rev())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let message = raw["message"]
        .as_str()
        .or_else(|| raw["step"].as_str())
        .or(error.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(if !last_log_line.is_empty() {
            last_log_line
        } else {
            command.as_str()
        })
        .to_owned();
    ShellInstallState {
        running,
        status,
        progress,
        message,
        command,
        stdout,
        stderr,
        exit_code,
        error,
    }
}

pub fn parse_shell_status(raw: &Value) -> ShellEnvStatus {
    ShellEnvStatus {
        available: raw["available"].as_bool().unwrap_or(false),
        os: raw["platform"]["os"].as_str().unwrap_or("").to_owned(),
        executable: raw["executable"].as_str().unwrap_or("").to_owned(),
        version: raw["version"].as_str().unwrap_or("").to_owned(),
        error: raw["error"].as_str().unwrap_or("").to_owned(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct DailyReportProjectOption {
    pub id: Option<i64>,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct DailyReportHistoryRow {
    pub id: String,
    pub report_date: String,
    pub projects: Vec<(Option<i64>, String, String)>,
    pub problems: String,
    pub remark: String,
    pub overtime_hours: u32,
    pub leave_hours: u32,
    pub reimbursement: f64,
    pub reimbursement_reason: String,
    pub summary: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct DailyReportSnapshot {
    pub logged_in: bool,
    pub nick_name: String,
    pub base_url: String,
    pub draft_date: String,
    pub draft_project: String,
    pub draft_work: String,
    pub draft_problems: String,
    pub draft_remark: String,
    pub draft_reimbursement: f64,
    pub draft_reimbursement_reason: String,
    pub draft_action: String,
    pub draft_report_id: Option<String>,
    pub overtime_hours: u32,
    pub leave_hours: u32,
    pub sessions_count: usize,
    pub files_count: usize,
    pub commits_count: usize,
    pub today_items: Vec<String>,
    pub history_rows: Vec<(String, String)>,
    pub reports: Vec<DailyReportHistoryRow>,
    pub projects_catalog: Vec<DailyReportProjectOption>,
    pub guide_content: String,
    pub guide_path: String,
}

pub fn format_structured_work_item(task: &str, done: &str, progress_pct: u8) -> String {
    let pct = progress_pct.min(100);
    format!(
        "1. 具体任务或功能：{}\n2. 今日完成工作：{}\n3. 进度：{}%",
        task.trim(),
        done.trim(),
        pct
    )
}

/// Unified file-click classification matching React `filePreview.ts`:
/// - Images -> display inline image / lightbox (raster or SVG)
/// - Office / PDF / SQLite -> launch matching Studio plugin
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct HistoryMediaItem {
    pub task_id: String,
    pub seq: i64,
    pub name: String,
    pub url: String,
    pub thumb_url: String,
    pub path: Option<String>,
    pub source: String,
    pub added: Option<usize>,
    pub deleted: Option<usize>,
    pub bytes: u64,
    pub local_thumb_path: Option<PathBuf>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelCostEntry {
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub currency: String,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

impl ModelCostEntry {
    pub fn currency_symbol(&self) -> &'static str {
        if self.currency.eq_ignore_ascii_case("CNY") {
            "¥"
        } else {
            "$"
        }
    }

    pub fn compact_rate_summary(&self) -> String {
        let sym = self.currency_symbol();
        let fmt = |v: f64| -> String {
            if (v - v.round()).abs() < 1e-6 {
                format!("{sym}{:.0}", v)
            } else if (v * 100.0 - (v * 100.0).round()).abs() < 1e-4 {
                format!("{sym}{:.2}", v)
            } else {
                format!("{sym}{:.3}", v)
            }
        };
        let mut s = format!("入 {} / 出 {}", fmt(self.input), fmt(self.output));
        if let Some(cr) = self.cache_read {
            s.push_str(&format!(" / 缓 {}", fmt(cr)));
        }
        s.push_str(" (每1M)");
        if let Some(date) = self.updated_at.as_deref().filter(|d| !d.is_empty()) {
            s.push_str(&format!(" · {date}"));
        }
        s
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct ModelCapSummary {
    pub context_window: Option<usize>,
    pub max_output_tokens: Option<usize>,
    pub reasoning_efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub fast_mode: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct ModelPresetInfo {
    pub id: String,
    pub vendor_id: String,
    pub context_window: usize,
    pub max_output_tokens: usize,
    pub reasoning_efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub fast_mode: bool,
    pub cost: Option<ModelCostEntry>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct VendorPresetInfo {
    pub id: String,
    pub name: String,
    pub default_base_url: String,
    pub default_api_type: String,
    pub model_ids: Vec<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct ProviderEntry {
    pub id: String,
    pub display_name: String,
    pub url: String,
    pub api_type: String,
    pub models: Vec<String>,
    pub has_api_key: bool,
    pub model_costs: HashMap<String, ModelCostEntry>,
    pub preset_vendor: Option<String>,
    pub explicit_preset_vendor: Option<String>,
    pub official_base_url: Option<String>,
    pub is_relay: bool,
    pub cost_multiplier: f64,
    pub model_spec_sources: HashMap<String, String>,
    pub model_capabilities: HashMap<String, ModelCapSummary>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct BundledProviderInfo {
    pub id: String,
    pub display_name: String,
    pub model: String,
    pub preset_vendor: Option<String>,
    pub default_effort: Option<String>,
    pub reasoning_efforts: Vec<String>,
    pub context_window: usize,
    pub max_output_tokens: usize,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct FullSettingsData {
    pub revision: String,
    pub providers: Vec<ProviderEntry>,
    pub bundled_provider: Option<BundledProviderInfo>,
    pub vendor_presets: Vec<VendorPresetInfo>,
    pub model_presets: HashMap<String, ModelPresetInfo>,
    pub orchestrator_provider: String,
    pub orchestrator_model: String,
    pub reasoning_effort: String,
    pub fast_mode: bool,
    pub bash_path: String,
    pub pwsh_path: String,
    pub web_search_provider: String,
    pub visual_provider: String,
    pub visual_model: String,
    pub delegate_provider: String,
    pub delegate_model: String,
    pub blueprint_archivist_provider: String,
    pub blueprint_archivist_model: String,
    pub blueprint_archivist_effort: String,
    pub blueprint_archivist_mode: String,
    pub hermitcrab_teacher_provider: String,
    pub hermitcrab_teacher_model: String,
    pub hermitcrab_teacher_mode: String,
    pub raw: Value,
}

fn parse_cost_entry(c: &Value) -> Option<ModelCostEntry> {
    let input = c["input"].as_f64()?;
    let output = c["output"].as_f64()?;
    Some(ModelCostEntry {
        input,
        output,
        cache_read: c["cacheRead"]
            .as_f64()
            .or_else(|| c["cache_read"].as_f64()),
        cache_write: c["cacheWrite"]
            .as_f64()
            .or_else(|| c["cache_write"].as_f64()),
        currency: c["currency"].as_str().unwrap_or("USD").to_owned(),
        source: c["source"].as_str().map(str::to_owned),
        updated_at: c["updatedAt"]
            .as_str()
            .or_else(|| c["updated_at"].as_str())
            .map(str::to_owned),
    })
}

pub fn parse_full_settings(raw: Value) -> FullSettingsData {
    let providers = raw["providers"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|p| ProviderEntry {
                    id: p["id"].as_str().unwrap_or("").to_owned(),
                    display_name: p["display_name"]
                        .as_str()
                        .or_else(|| p["name"].as_str())
                        .or_else(|| p["id"].as_str())
                        .unwrap_or("")
                        .to_owned(),
                    url: p["url"].as_str().unwrap_or("").to_owned(),
                    api_type: p["api_type"].as_str().unwrap_or("openai_compatible").to_owned(),
                    models: p["models"]
                        .as_array()
                        .map(|ms| {
                            ms.iter()
                                .filter_map(|v| {
                                    v.as_str()
                                        .or_else(|| v["id"].as_str())
                                        .map(str::to_owned)
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    has_api_key: p["has_api_key"].as_bool().unwrap_or(false)
                        || p["api_key_set"].as_bool().unwrap_or(false),
                    model_costs: p["model_costs"]
                        .as_object()
                        .map(|map| {
                            map.iter()
                                .filter_map(|(mid, c)| Some((mid.clone(), parse_cost_entry(c)?)))
                                .collect()
                        })
                        .unwrap_or_default(),
                    preset_vendor: p["preset_vendor"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    explicit_preset_vendor: p["explicit_preset_vendor"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    official_base_url: p["official_base_url"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    is_relay: p["is_relay"].as_bool().unwrap_or(false),
                    cost_multiplier: p["cost_multiplier"]
                        .as_f64()
                        .filter(|m| m.is_finite() && *m > 0.0)
                        .unwrap_or(1.0),
                    model_spec_sources: p["model_spec_sources"]
                        .as_object()
                        .map(|map| {
                            map.iter()
                                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                                .collect()
                        })
                        .unwrap_or_default(),
                    model_capabilities: p["model_capabilities"]
                        .as_object()
                        .map(|map| {
                            map.iter()
                                .map(|(mid, cap)| {
                                    let efforts = cap["reasoning_efforts"]
                                        .as_array()
                                        .map(|arr| {
                                            arr.iter()
                                                .filter_map(|v| v.as_str().map(str::to_owned))
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    (
                                        mid.clone(),
                                        ModelCapSummary {
                                            context_window: cap["context_window"]
                                                .as_u64()
                                                .and_then(|n| usize::try_from(n).ok()),
                                            max_output_tokens: cap["max_output_tokens"]
                                                .as_u64()
                                                .and_then(|n| usize::try_from(n).ok()),
                                            reasoning_efforts: efforts,
                                            default_effort: cap["default_effort"]
                                                .as_str()
                                                .map(str::to_owned),
                                            fast_mode: cap["fast_mode"].as_bool().unwrap_or(false),
                                        },
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();

    let mut vendor_presets = Vec::new();
    let mut model_presets = HashMap::new();
    if let Some(vendors) = raw["model_presets"]["vendors"].as_array() {
        for v in vendors {
            let vid = v["id"].as_str().unwrap_or("").to_owned();
            if vid.is_empty() {
                continue;
            }
            let mut model_ids = Vec::new();
            if let Some(models) = v["models"].as_object() {
                for (mid, mp) in models {
                    model_ids.push(mid.clone());
                    let efforts = mp["reasoning_efforts"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|val| val.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default();
                    model_presets.insert(
                        mid.to_ascii_lowercase(),
                        ModelPresetInfo {
                            id: mid.clone(),
                            vendor_id: vid.clone(),
                            context_window: mp["context_window"]
                                .as_u64()
                                .and_then(|n| usize::try_from(n).ok())
                                .unwrap_or(0),
                            max_output_tokens: mp["max_output_tokens"]
                                .as_u64()
                                .and_then(|n| usize::try_from(n).ok())
                                .unwrap_or(0),
                            reasoning_efforts: efforts,
                            default_effort: mp["default_effort"].as_str().map(str::to_owned),
                            fast_mode: mp["fast_mode"].as_bool().unwrap_or(false),
                            cost: mp.get("cost").and_then(parse_cost_entry),
                        },
                    );
                }
            }
            // Sort newest version models first for easier selection in UI.
            model_ids.sort_by(|a, b| b.cmp(a));
            vendor_presets.push(VendorPresetInfo {
                id: vid,
                name: v["name"].as_str().unwrap_or("").to_owned(),
                default_base_url: v["default_base_url"].as_str().unwrap_or("").to_owned(),
                default_api_type: v["default_api_type"]
                    .as_str()
                    .unwrap_or("openai-completions")
                    .to_owned(),
                model_ids,
            });
        }
    }

    let bundled_provider = raw
        .get("bundled_provider")
        .and_then(|v| v.as_object())
        .and_then(|bp| {
            let id = bp
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?
                .to_owned();
            let model = bp
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?
                .to_owned();
            let display_name = bp
                .get("display_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&id)
                .to_owned();
            let reasoning_efforts = bp
                .get("reasoning_efforts")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            Some(BundledProviderInfo {
                id,
                display_name,
                model,
                preset_vendor: bp
                    .get("preset_vendor")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                default_effort: bp
                    .get("default_effort")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                reasoning_efforts,
                context_window: bp
                    .get("context_window")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(0),
                max_output_tokens: bp
                    .get("max_output_tokens")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(0),
            })
        });

    FullSettingsData {
        revision: raw["revision"].as_str().unwrap_or("").to_owned(),
        providers,
        bundled_provider,
        vendor_presets,
        model_presets,
        orchestrator_provider: raw["orchestrator_provider"].as_str().unwrap_or("").to_owned(),
        orchestrator_model: raw["orchestrator_model"].as_str().unwrap_or("").to_owned(),
        reasoning_effort: raw["reasoning_effort"].as_str().unwrap_or("").to_owned(),
        fast_mode: raw["fast_mode"].as_bool().unwrap_or(false),
        bash_path: raw["bash_path"].as_str().unwrap_or("").to_owned(),
        pwsh_path: raw["pwsh_path"].as_str().unwrap_or("").to_owned(),
        web_search_provider: raw["web_search_provider"].as_str().unwrap_or("").to_owned(),
        visual_provider: raw["visual_tool"]["provider"].as_str().unwrap_or("").to_owned(),
        visual_model: raw["visual_tool"]["model"].as_str().unwrap_or("").to_owned(),
        delegate_provider: raw["delegate_agent"]["provider"].as_str().unwrap_or("").to_owned(),
        delegate_model: raw["delegate_agent"]["model"].as_str().unwrap_or("").to_owned(),
        blueprint_archivist_provider: raw["blueprint_archivist"]["provider"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
        blueprint_archivist_model: raw["blueprint_archivist"]["model"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
        blueprint_archivist_effort: raw["blueprint_archivist"]["reasoning_effort"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
        blueprint_archivist_mode: match raw["blueprint_archivist_mode"]
            .as_str()
            .unwrap_or("existing_only")
            .trim()
        {
            "always" => "always".to_owned(),
            "off" => "off".to_owned(),
            _ => "existing_only".to_owned(),
        },
        hermitcrab_teacher_provider: raw["hermitcrab_teacher"]["provider"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
        hermitcrab_teacher_model: raw["hermitcrab_teacher"]["model"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
        hermitcrab_teacher_mode: match raw["hermitcrab_teacher_mode"]
            .as_str()
            .unwrap_or("ask_when_uncertain")
            .trim()
        {
            "off" => "off".to_owned(),
            _ => "ask_when_uncertain".to_owned(),
        },
        raw,
    }
}

#[derive(Clone, Debug)]
pub struct VisualEvidenceItem {
    pub task_id: String,
    pub artifact_id: String,
    pub tool: String,
    pub call_id: Option<String>,
}

/// 1:1 port of `visualEvidenceOf` from `frontend/src/visual.ts`.
pub fn extract_visual_evidence(events: &[AgentEventItem], default_task_id: &str) -> Vec<VisualEvidenceItem> {
    fn call_id(data: &Value) -> Option<&str> {
        let message = &data["message"];
        [&message["source"]["callId"], &message["source"]["call_id"],
         &message["toolCallId"], &message["tool_call_id"],
         &data["callId"], &data["call_id"], &data["id"]]
            .into_iter().find_map(nonblank)
    }

    fn nonblank(value: &Value) -> Option<&str> {
        value.as_str().map(str::trim).filter(|s| !s.is_empty())
    }

    fn with_payload(value: &Value, mut visit: impl FnMut(&Value)) {
        if let Some(text) = value.as_str() {
            if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                visit(&parsed);
            }
        } else if value.is_object() {
            visit(value);
        }
    }

    fn artifact(value: &Value, owner: Option<&str>, emit: &mut impl FnMut(&str, Option<&str>)) {
        if let Some(id) = nonblank(value).or_else(|| nonblank(&value["artifact_id"]))
            .or_else(|| nonblank(&value["id"]))
        {
            emit(id, nonblank(&value["task_id"]).or(owner));
        }
    }

    fn fields(payload: &Value, result: bool, emit: &mut impl FnMut(&str, Option<&str>)) {
        let owner = nonblank(&payload["task_id"]);
        if result {
            let visual = &payload["visual_artifact"];
            artifact(visual, owner, emit);
            let owner = nonblank(&visual["task_id"]).or(owner);
            artifact(&payload["image_artifact_id"], owner, emit);
            artifact(&payload["artifact_id"], owner, emit);
        } else {
            artifact(&payload["artifact_id"], owner, emit);
        }
        let arrays: &[_] = if result { &["artifact_ids", "images", "artifacts"] } else { &["artifact_ids"] };
        for key in arrays {
            if let Some(items) = payload[key].as_array() {
                for item in items {
                    if result {
                        artifact(&item["visual_artifact"], nonblank(&item["task_id"]).or(owner), emit);
                    }
                    artifact(item, nonblank(&item["visual_artifact"]["task_id"]).or(owner), emit);
                }
            }
        }
    }

    let is_call = |ev: &AgentEventItem| matches!(ev.event_type.as_str(), "tool/call" | "tool_call" | "call/start");
    let names_by_call: std::collections::HashMap<_, _> = events.iter().filter(|ev| is_call(ev))
        .filter_map(|ev| Some((call_id(&ev.data)?, nonblank(&ev.data["name"]).or_else(|| nonblank(&ev.data["tool"]))?)))
        .collect();
    let mut candidates = Vec::new();
    let mut owners = std::collections::HashMap::<String, std::collections::HashSet<String>>::new();
    for ev in events {
        let data = &ev.data;
        let cid = call_id(data);
        let tool = cid.and_then(|cid| names_by_call.get(cid).copied())
            .or_else(|| nonblank(&data["name"]).or_else(|| nonblank(&data["tool"])))
            .unwrap_or("visual");
        let mut emit = |id: &str, owner: Option<&str>| {
            if let Some(owner) = owner {
                owners.entry(id.into()).or_default().insert(owner.into());
            }
            candidates.push((cid, tool, id.to_owned(), owner.map(str::to_owned)));
        };
        if is_call(ev) {
            if !matches!(tool, "analyze_images" | "view_image" | "vision.analyze_images" | "vision.view_image" | "vision__analyze_images" | "vision__view_image") {
                continue;
            }
            for input in [&data["input"], &data["arguments"], &data["args"]] {
                with_payload(input, |payload| fields(payload, false, &mut emit));
            }
        } else if matches!(ev.event_type.as_str(), "tool/result" | "tool_result" | "call/end") {
            let mut read = |payload: &Value| {
                fields(payload, true, &mut emit);
                if let Some(results) = payload["results"].as_array() {
                    for item in results {
                        fields(item, true, &mut emit);
                        fields(&item["result"], true, &mut emit);
                    }
                }
            };
            read(data);
            let structured = &data["meta"]["result"];
            for result in [structured, &data["output"], &data["result"], &data["content"]] {
                with_payload(result, &mut read);
            }
            if !structured.is_object() {
                with_payload(&Value::String(ev.message_text()), read);
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    candidates.into_iter().filter_map(|(call_id, tool, artifact_id, explicit_owner)| {
        let task_id = explicit_owner.or_else(|| {
            let matches = owners.get(&artifact_id)?;
            (matches.len() == 1).then(|| matches.iter().next().unwrap().clone())
        }).unwrap_or_else(|| default_task_id.to_owned());
        if task_id.is_empty() || !seen.insert((call_id, task_id.clone(), artifact_id.clone())) {
            return None;
        }
        Some(VisualEvidenceItem { task_id, artifact_id, tool: tool.to_owned(), call_id: call_id.map(str::to_owned) })
    }).collect()
}

impl UserAttachmentInfo {
    pub fn download_url(&self, task: &str) -> Option<String> {
        let id = self.attachment_id.as_str();
        if task.is_empty() || id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'_')) {
            return None;
        }
        Some(format!("/agent/tasks/{}/attachments/{}", urlencoding::encode(task), urlencoding::encode(id)))
    }
}

/// Old desktop builds appended a final line of absolute `@` paths instead of uploading.
/// Keep ordinary @ mentions and unresolved references as text.
pub fn split_legacy_user_attachments(body: String) -> (String, Vec<UserAttachmentInfo>) {
    let (text, tail) = body.trim_end().rsplit_once('\n').unwrap_or(("", body.trim_end()));
    let Some(tail) = tail.strip_prefix('@') else { return (body, Vec::new()); };
    let mut attachments = Vec::new();
    for path in tail.split(" @") {
        let normalized = strip_verbatim_prefix(path);
        if !Path::new(&normalized).is_absolute() || !Path::new(&normalized).is_file() {
            return (body, Vec::new());
        }
        attachments.push(UserAttachmentInfo {
            name: workspace_basename(&normalized),
            is_image: is_image_path(&normalized),
            attachment_id: String::new(),
            local_path: Some(PathBuf::from(normalized)),
        });
    }
    (text.to_owned(), attachments)
}

pub fn extract_user_attachments(ev: &AgentEventItem) -> Vec<UserAttachmentInfo> {
    let mut out = Vec::new();
    let Some(parts) = ev.data["message"]["content"].as_array() else {
        return out;
    };
    for part in parts {
        let ptype = part["type"].as_str().unwrap_or("");
        if ptype == "image" || ptype == "file" {
            let att = &part["attachment"];
            let name = att["name"]
                .as_str()
                .or_else(|| part["name"].as_str())
                .unwrap_or("附件")
                .to_owned();
            let attachment_id = att["attachmentId"]
                .as_str()
                .or_else(|| att["attachment_id"].as_str())
                .unwrap_or("")
                .to_owned();
            out.push(UserAttachmentInfo {
                is_image: ptype == "image" || is_image_path(&name),
                name,
                attachment_id,
                local_path: None,
            });
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct NoteProposalItem {
    pub call_id: String,
    pub note: String,
    pub reason: String,
}

pub fn extract_note_proposals(events: &[AgentEventItem]) -> Vec<NoteProposalItem> {
    let mut out = Vec::new();
    for ev in events {
        if ev.event_type != "tool/call" {
            continue;
        }
        if ev.data["name"].as_str() != Some("propose_project_note") {
            continue;
        }
        let call_id = ev.data["callId"]
            .as_str()
            .or_else(|| ev.data["call_id"].as_str())
            .unwrap_or("")
            .to_owned();
        if call_id.is_empty() {
            continue;
        }
        let parsed = if let Some(s) = ev.data["arguments"].as_str() {
            serde_json::from_str::<Value>(s).ok()
        } else if ev.data["arguments"].is_object() {
            Some(ev.data["arguments"].clone())
        } else {
            None
        };
        if let Some(v) = parsed
            && let Some(note) = v["note"].as_str().map(str::trim).filter(|s| !s.is_empty())
        {
            out.push(NoteProposalItem {
                call_id,
                note: note.to_owned(),
                reason: v["reason"].as_str().unwrap_or("").to_owned(),
            });
        }
    }
    out
}

pub use quickagent_bridge::session_metrics::{
    ContextUsageSummary, HistoryMetrics, compute_cache_hit_rate, format_usage_cost,
};

pub fn extract_context_usage(events: &[AgentEventItem]) -> Option<ContextUsageSummary> {
    let mut usage = quickagent_bridge::session_metrics::UsageAccumulator::default();
    for event in events {
        usage.observe(&event.event_type, &event.data);
    }
    usage.finish()
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ObserverStateResponse {
    pub config: ObserverConfig,
    pub link: ObserverLink,
    #[serde(default)]
    pub observer_status: String,
}

#[cfg(test)]
mod blueprint_layout_tests {
    use super::*;

    fn mk_node(id: &str, ns: &str) -> KgNode {
        KgNode {
            id: id.into(),
            name: id.into(),
            namespace: ns.into(),
            ..Default::default()
        }
    }

    fn mk_edge(src: &str, dst: &str, rel: &str) -> KgEdge {
        KgEdge {
            id: format!("{src}->{dst}:{rel}"),
            source_entity: src.into(),
            target_entity: dst.into(),
            relation: rel.into(),
            ..Default::default()
        }
    }

    #[test]
    fn blueprint_nodes_need_layout_detects_missing_or_overlapping_cards() {
        let missing = vec![mk_node("a", "ns1")];
        assert!(blueprint_nodes_need_layout(&missing));

        let mut overlap = vec![mk_node("a", "ns1"), mk_node("b", "ns1")];
        overlap[0].x = Some(40.0);
        overlap[0].y = Some(40.0);
        overlap[1].x = Some(120.0);
        overlap[1].y = Some(80.0);
        assert!(blueprint_nodes_need_layout(&overlap));

        overlap[1].x = Some(40.0 + BLUEPRINT_CARD_W + 60.0);
        assert!(!blueprint_nodes_need_layout(&overlap));
    }

    #[test]
    fn auto_layout_blueprint_nodes_zero_overlap_and_left_to_right_flow() {
        let mut nodes = vec![
            mk_node("StudioModule", "feature.core"),
            mk_node("WordStudio", "feature.office"),
            mk_node("ExcelStudio", "feature.office"),
            mk_node("PdfStudio", "feature.office"),
            mk_node("PptStudio", "feature.office"),
            mk_node("DbStudio", "feature.db"),
            mk_node("WorkspaceTree", "feature.editor"),
            mk_node("PricingRule", "decision.pricing"),
            mk_node("Q4Decision", "decision.q4"),
            mk_node("CustomerContract", "docs.sales"),
            mk_node("CycleA", "feature.cycle"),
            mk_node("CycleB", "feature.cycle"),
        ];
        for i in 0..20 {
            nodes.push(mk_node(&format!("ExtraNode{i}"), &format!("ns.{}", i % 4)));
        }

        let mut edges = vec![
            mk_edge("WordStudio", "StudioModule", "extends"),
            mk_edge("ExcelStudio", "StudioModule", "extends"),
            mk_edge("PdfStudio", "StudioModule", "extends"),
            mk_edge("PptStudio", "StudioModule", "extends"),
            mk_edge("DbStudio", "StudioModule", "extends"),
            mk_edge("WordStudio", "WorkspaceTree", "calls"),
            mk_edge("PricingRule", "Q4Decision", "relates_to"),
            mk_edge("Q4Decision", "CustomerContract", "guards"),
            mk_edge("CycleA", "CycleB", "calls"),
            mk_edge("CycleB", "CycleA", "calls"),
        ];
        for i in 0..14 {
            edges.push(mk_edge(
                "DbStudio",
                &format!("ExtraNode{i}"),
                "calls",
            ));
        }

        let positions = auto_layout_blueprint_nodes(&nodes, &edges);
        assert_eq!(positions.len(), nodes.len());

        for n in &mut nodes {
            let &(x, y) = positions.get(&n.id).expect("every node placed");
            n.x = Some(x);
            n.y = Some(y);
        }
        assert!(
            !blueprint_nodes_need_layout(&nodes),
            "auto_layout_blueprint_nodes must produce strictly zero-overlap positions"
        );

        // Hub base class sits strictly LEFT of its derived subclasses (`extends` flipped)
        let (x_base, _) = positions["StudioModule"];
        for child in ["WordStudio", "ExcelStudio", "PdfStudio", "PptStudio", "DbStudio"] {
            let (x_child, _) = positions[child];
            assert!(
                x_base < x_child,
                "expected base StudioModule ({x_base}) left of {child} ({x_child})"
            );
        }

        // Cross-namespace chain flows strictly Left-to-Right
        assert!(positions["PricingRule"].0 < positions["Q4Decision"].0);
        assert!(positions["Q4Decision"].0 < positions["CustomerContract"].0);
    }
}



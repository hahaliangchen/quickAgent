//! Compute a structural diff from the turn ledger. Never compare against a later working tree.
use super::{TurnEvidenceCard, is_source_path};
use anyhow::{Result, ensure};
use qa_code_index::index::symbol_span::extract_file_symbol_spans;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::{BTreeMap, HashMap}, path::Path, sync::LazyLock};

// A successful historical edit may have arguments but no retained before/after blobs.
pub(super) fn collect_hints(input: &Value, hints: &mut Vec<String>) {
    static DECL: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(
        r"(?m)^\s*(?:(?:pub(?:\([^)]*\))?|async|export|const|unsafe|static)\s+)*(?:fn|function|class|struct|enum|def|trait|interface|func)\s+(\w+)"
    ).unwrap());
    for edit in std::iter::once(input).chain(input["edits"].as_array().into_iter().flatten()) {
        let text = ["new_text", "replacement", "content"].iter().find_map(|k| edit[*k].as_str()).unwrap_or_default();
        let old = edit["old_text"].as_str().unwrap_or_default();
        let names = DECL.captures_iter(text).filter(|m| !old.contains(m[0].trim())).map(|m| m[1].to_owned());
        for name in edit["symbol"].as_str().map(str::to_owned).into_iter().chain(names) {
            if hints.len() >= 16 { return; }
            if name.len() <= 160 && !hints.contains(&name) { hints.push(name); }
        }
    }
}

fn declarations<'a>(path: &str, source: &'a str) -> BTreeMap<(String, usize), (usize, &'a str)> {
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(n, _)| n + 1));
    let mut result = BTreeMap::new();
    let mut occurrences = HashMap::new();
    for span in extract_file_symbol_spans(Path::new(path), source) {
        let Some(&start) = starts.get(span.start_line.saturating_sub(1)) else { continue };
        let end = starts.get(span.end_line).copied().unwrap_or(source.len());
        let name = span.qualified_name;
        let ordinal = occurrences.entry(name.clone()).or_insert(0);
        *ordinal += 1;
        if let Some(body) = source.get(start..end) {
            result.insert((name, *ordinal), (span.start_line, body.trim()));
        }
    }
    result
}

fn symbol_diff(path: &str, before: &str, after: &str) -> Vec<(char, String, usize)> {
    let mut old = declarations(path, before);
    let mut delta = Vec::new();
    for (key, (line, body)) in declarations(path, after) {
        let marker = match old.remove(&key) {
            Some((_, previous)) if body == previous => continue,
            Some(_) => '~',
            None => '+',
        };
        delta.push((marker, key.0, line));
    }
    delta.extend(old.into_iter().map(|((name, _), (line, _))| ('-', name, line)));
    delta.sort_by_key(|(m, _, line)| (match m { '+' => 0, '~' => 1, _ => 2 }, *line));
    delta
}

pub(super) fn summarize(conn: &Connection, card: &mut TurnEvidenceCard, changes: &HashMap<String, String>, hints: &HashMap<String, Vec<String>>) -> Result<()> {
    // Some imported sessions predate the undo ledger. Only use paths confirmed by this turn.
    let has_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='agent_file_changes')",
        [], |row| row.get(0),
    )?;
    let mut budget = 4 * 1024 * 1024;
    for path in &card.edited_files {
        let mut summary = format!("{path} {}", changes.get(path).map(String::as_str).unwrap_or("changed"));
        let mut delta = Vec::new();
        if has_table && budget > 0 && is_source_path(path) {
            let snapshot = conn.query_row(
                "SELECT before_bytes, after_bytes FROM agent_file_changes WHERE task_id=?1 AND turn=?2 AND path=?3
                 AND binary=0 AND unavailable=0 AND conflicted=0 AND reverted=0
                 AND (before_exists=0 OR before_bytes IS NOT NULL) AND (after_exists=0 OR after_bytes IS NOT NULL)
                 AND coalesce(length(before_bytes),0)+coalesce(length(after_bytes),0)<=?4",
                params![card.task_id, card.turn, path, budget.min(1024 * 1024)],
                |r| Ok((r.get::<_, Option<Vec<u8>>>(0)?.unwrap_or_default(), r.get::<_, Option<Vec<u8>>>(1)?.unwrap_or_default())),
            ).optional()?;
            if let Some((old, new)) = snapshot {
                budget -= old.len() + new.len();
                if let (Ok(old), Ok(new)) = (std::str::from_utf8(&old), std::str::from_utf8(&new)) {
                    delta = symbol_diff(path, old, new);
                }
            }
        }
        if delta.is_empty() && let Some(names) = hints.get(path) {
            delta.extend(names.iter().map(|name| ('?', name.clone(), 0)));
        }
        for (marker, name, line) in delta.into_iter().take(16) {
            if name.len() > 160 { continue; }
            summary.push_str(&format!(" {marker}{name}"));
            if line > 0 { summary.push_str(&format!(":{line}")); }
            if marker != '-' && card.touched_symbols.len() < 128 {
                card.touched_symbols.push(format!("{path}::{name}"));
            }
        }
        card.change_summary.push(summary);
    }
    card.touched_symbols = super::dedupe(std::mem::take(&mut card.touched_symbols));
    Ok(())
}

/// No path on disk is opened: even a later edit or symlink cannot change what the archivist reads.
pub(crate) fn read_snapshot(conn: &Connection, child: &str, args: &Value) -> Result<Value> {
    let path = args["path"].as_str().unwrap_or_default();
    let start = args["start_line"].as_u64().unwrap_or(0);
    let end = args["end_line"].as_u64().unwrap_or(0);
    ensure!(start > 0 && end >= start && end - start < 60 && end <= 1_000_000, "expected 1–60 source lines");
    ensure!(is_source_path(path) && super::super::model::clean_anchor_path(path).as_deref() == Some(path), "invalid source path");
    let bytes: Vec<u8> = conn.query_row(
        "SELECT f.after_bytes FROM blueprint_archivist_tasks a
         JOIN blueprint_turn_evidence e ON e.task_id=a.parent_task_id AND e.turn=a.turn
         JOIN agent_file_changes f ON f.task_id=e.task_id AND f.turn=e.turn
         WHERE a.child_task_id=?1 AND f.path=?2 AND f.path IN (SELECT value FROM json_each(e.edited_files_json))
         AND f.after_exists=1 AND f.binary=0 AND f.unavailable=0 AND f.conflicted=0 AND f.reverted=0
         AND length(f.after_bytes)<=1048576", params![child, path], |r| r.get(0))?;
    let text = std::str::from_utf8(&bytes)?;
    let lines: Vec<_> = text.lines().skip(start as usize - 1).take((end-start+1) as usize).collect();
    ensure!(!lines.is_empty(), "source range outside snapshot");
    let content = lines.join("\n");
    ensure!(content.len() <= 6000, "request a smaller source range");
    Ok(json!({"path":path, "content":content, "start_line":start, "end_line":start+lines.len() as u64-1,
        "bytes":content.len(), "total_lines":text.lines().count(), "snapshot":true}))
}

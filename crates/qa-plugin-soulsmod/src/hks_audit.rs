//! Pure-Rust FromSoftware HKS / Lua Function Slicer, 3-Way Merger, and
//! Memory-Slot / Engine-Signal Conflict Auditor ("内存槽位与动作信号体检器").
//!
//! Designed specifically for 30,000–60,000+ line `c0000.hks` files, `_Deflection/*.lua`,
//! and `WeaponIDList.lua`:
//! - Indexes every top-level `function ... end` block with line numbers and SHA-256 hash.
//! - Extracts the complete Havok blackboard memory-slot ledger (`SetVariable` / `GetVariable`),
//!   `SpEffect` IDs (`AddSpEffect` / `ClearSpEffect` / `GetSpEffectID`), `Fire("...")` transitions,
//!   and Lua global assignments.
//! - Catches silent logic bugs that have ZERO Lua syntax errors (e.g. colliding `SetVariable`
//!   values, missing `SpEffectParam` rows, or shadowed `Ride`/`Dismount` `Fire()` transitions!).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use anyhow::{Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

static RE_FUNC_START: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:local\s+)?function\s+([A-Za-z0-9_.:]+)\s*\(").unwrap()
});
static RE_SET_VAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:hkb)?SetVariable\s*\(\s*"([^"]+)"\s*,\s*([^)]+)\)"#).unwrap()
});
static RE_GET_VAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:hkb)?GetVariable\s*\(\s*"([^"]+)"\s*\)"#).unwrap()
});
static RE_SPEFFECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:env|act)\s*\(\s*(GetSpEffectID|AddSpEffect|ClearSpEffect|HasSpEffect|1116|2002|2003)\s*,\s*(-?\d+)",
    )
    .unwrap()
});
static RE_FIRE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bFire\s*\(\s*"([^"]+)"\s*\)"#).unwrap());
static RE_GLOBAL_ASSIGN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([^=].*)$").unwrap()
});

#[derive(Clone, Debug)]
pub struct LuaFunctionSpan {
    pub name: String,
    pub start_line: usize, // 1-based inclusive
    pub end_line: usize,   // 1-based inclusive
    pub body: String,
    pub hash: String,
}

#[derive(Clone, Debug)]
pub struct ParsedHks {
    pub total_lines: usize,
    pub header_preamble: String,
    pub functions: BTreeMap<String, LuaFunctionSpan>,
    pub function_order: Vec<String>,
    pub footer_tail: String,
}

fn sha256_short(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let out = h.finalize();
    format!("{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}", out[0], out[1], out[2], out[3], out[4], out[5])
}

/// Strip Lua single-line `-- ...` comments (outside string literals) for safe keyword counting.
fn strip_lua_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && (in_single || in_double) {
            i += 2;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double && b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Count net Lua block depth delta on a single line (`function`/`if..then`/`for..do`/`while..do`/`repeat` vs `end`/`until`).
fn lua_block_delta(line: &str) -> i32 {
    let code = strip_lua_comment(line);
    let mut delta = 0i32;
    let mut in_s = false;
    let mut in_d = false;
    let mut word = String::new();
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && (in_s || in_d) {
            let _ = chars.next();
            continue;
        }
        if c == '\'' && !in_d {
            in_s = !in_s;
            continue;
        }
        if c == '"' && !in_s {
            in_d = !in_d;
            continue;
        }
        if in_s || in_d {
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
        } else if !word.is_empty() {
            match word.as_str() {
                "function" | "if" | "for" | "while" | "repeat" => delta += 1,
                "end" | "until" => delta -= 1,
                "elseif" => {} // `elseif ... then` does not open a new `end`
                _ => {}
            }
            word.clear();
        }
    }
    if !word.is_empty() {
        match word.as_str() {
            "function" | "if" | "for" | "while" | "repeat" => delta += 1,
            "end" | "until" => delta -= 1,
            _ => {}
        }
    }
    delta
}

/// Parse a FromSoftware `.hks` / `.lua` script into top-level function blocks while preserving order.
pub fn parse_hks(source: &str) -> ParsedHks {
    let lines: Vec<&str> = source.lines().collect();
    let total_lines = lines.len();
    let mut functions = BTreeMap::new();
    let mut function_order = Vec::new();
    let mut preamble_lines = Vec::new();
    let mut seen_first_func = false;
    let mut last_func_end = 0usize;

    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if let Some(cap) = RE_FUNC_START.captures(trimmed) {
            seen_first_func = true;
            let name = cap[1].to_owned();
            let start_idx = i;
            let mut depth = lua_block_delta(lines[i]);
            let mut j = i + 1;
            while j < lines.len() && depth > 0 {
                depth += lua_block_delta(lines[j]);
                j += 1;
            }
            let end_idx = (j.saturating_sub(1)).min(lines.len().saturating_sub(1));
            let body = lines[start_idx..=end_idx].join("\n");
            let hash = sha256_short(&body);
            let span = LuaFunctionSpan {
                name: name.clone(),
                start_line: start_idx + 1,
                end_line: end_idx + 1,
                body,
                hash,
            };
            if !functions.contains_key(&name) {
                function_order.push(name.clone());
            }
            functions.insert(name, span);
            last_func_end = end_idx + 1;
            i = end_idx + 1;
        } else {
            if !seen_first_func {
                preamble_lines.push(lines[i]);
            }
            i += 1;
        }
    }

    let footer_tail = if seen_first_func && last_func_end < lines.len() {
        lines[last_func_end..].join("\n")
    } else {
        String::new()
    };

    ParsedHks {
        total_lines,
        header_preamble: preamble_lines.join("\n"),
        functions,
        function_order,
        footer_tail,
    }
}

/// Lightweight structural syntax check (balanced Lua blocks & parentheses/braces).
pub fn validate_lua_balance(source: &str) -> Result<()> {
    let mut block_depth = 0i32;
    let mut paren = 0i32;
    let mut brace = 0i32;
    for (idx, line) in source.lines().enumerate() {
        block_depth += lua_block_delta(line);
        if block_depth < 0 {
            bail!("Lua unexpected `end`/`until` at line {}", idx + 1);
        }
        let code = strip_lua_comment(line);
        let mut in_s = false;
        let mut in_d = false;
        let mut chars = code.chars();
        while let Some(c) = chars.next() {
            if c == '\\' && (in_s || in_d) {
                let _ = chars.next();
                continue;
            }
            if c == '\'' && !in_d {
                in_s = !in_s;
                continue;
            }
            if c == '"' && !in_s {
                in_d = !in_d;
                continue;
            }
            if in_s || in_d {
                continue;
            }
            match c {
                '(' => paren += 1,
                ')' => paren -= 1,
                '{' => brace += 1,
                '}' => brace -= 1,
                _ => {}
            }
        }
    }
    if block_depth != 0 {
        bail!("Lua unbalanced block depth (remaining open blocks = {block_depth})");
    }
    if paren != 0 {
        bail!("Lua unbalanced parentheses (delta = {paren})");
    }
    if brace != 0 {
        bail!("Lua unbalanced curly braces (delta = {brace})");
    }
    Ok(())
}

// =========================================================================
// Memory-Slot & Engine-Signal Registry + Collision Auditor
// =========================================================================

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MemorySlotUsage {
    pub variable: String,
    pub written_values: BTreeSet<String>,
    pub writers: Vec<String>,
    pub readers: Vec<String>,
    pub write_count: usize,
    pub read_count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SpEffectRef {
    pub id: i64,
    pub actions: BTreeSet<String>,
    pub functions: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HksSignalRegistry {
    pub total_lines: usize,
    pub function_count: usize,
    pub set_variable_calls: usize,
    pub get_variable_calls: usize,
    pub speffect_calls: usize,
    pub fire_calls: usize,
    pub memory_slots: BTreeMap<String, MemorySlotUsage>,
    pub speffect_ids: BTreeMap<i64, SpEffectRef>,
    pub fire_events: BTreeMap<String, Vec<String>>,
    pub globals: BTreeMap<String, Vec<String>>,
}

/// Extract the full Havok memory-slot, `SpEffect`, `Fire(...)`, and Lua global signal registry.
pub fn extract_signal_registry(source: &str) -> HksSignalRegistry {
    let parsed = parse_hks(source);
    let mut reg = HksSignalRegistry {
        total_lines: parsed.total_lines,
        function_count: parsed.functions.len(),
        ..Default::default()
    };

    let mut current_fn = "<top_level>".to_owned();
    let mut fn_depth = 0i32;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let code = strip_lua_comment(raw_line);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(cap) = RE_FUNC_START.captures(trimmed) {
            current_fn = cap[1].to_owned();
            fn_depth = lua_block_delta(raw_line);
        } else if fn_depth > 0 {
            fn_depth += lua_block_delta(raw_line);
            if fn_depth <= 0 {
                current_fn = "<top_level>".to_owned();
                fn_depth = 0;
            }
        }

        for cap in RE_SET_VAR.captures_iter(code) {
            reg.set_variable_calls += 1;
            let var = cap[1].to_owned();
            let val = cap[2].trim().to_owned();
            let slot = reg.memory_slots.entry(var.clone()).or_insert_with(|| MemorySlotUsage {
                variable: var,
                ..Default::default()
            });
            slot.write_count += 1;
            if slot.written_values.len() < 24 {
                slot.written_values.insert(val);
            }
            if slot.writers.len() < 12 && !slot.writers.contains(&current_fn) {
                slot.writers.push(current_fn.clone());
            }
        }

        for cap in RE_GET_VAR.captures_iter(code) {
            reg.get_variable_calls += 1;
            let var = cap[1].to_owned();
            let slot = reg.memory_slots.entry(var.clone()).or_insert_with(|| MemorySlotUsage {
                variable: var,
                ..Default::default()
            });
            slot.read_count += 1;
            if slot.readers.len() < 12 && !slot.readers.contains(&current_fn) {
                slot.readers.push(current_fn.clone());
            }
        }

        for cap in RE_SPEFFECT.captures_iter(code) {
            reg.speffect_calls += 1;
            let op = cap[1].to_owned();
            if let Ok(id) = cap[2].parse::<i64>() {
                let entry = reg.speffect_ids.entry(id).or_insert_with(|| SpEffectRef {
                    id,
                    ..Default::default()
                });
                entry.actions.insert(op);
                if entry.functions.len() < 8 && !entry.functions.contains(&current_fn) {
                    entry.functions.push(current_fn.clone());
                }
            }
        }

        for cap in RE_FIRE.captures_iter(code) {
            reg.fire_calls += 1;
            let ev = cap[1].to_owned();
            let list = reg.fire_events.entry(ev).or_default();
            if list.len() < 8 && !list.contains(&current_fn) {
                list.push(current_fn.clone());
            }
        }

        if current_fn == "<top_level>" {
            if let Some(cap) = RE_GLOBAL_ASSIGN.captures(trimmed) {
                let gname = cap[1].to_owned();
                let rhs = cap[2].trim();
                // Skip pure immutable engine enum constant definitions like `ApplyRideBlend = 2004`
                let is_const_enum = rhs.parse::<i64>().is_ok()
                    && !gname.starts_with("g_")
                    && !gname.starts_with("is")
                    && !gname.starts_with("Current");
                if !is_const_enum
                    && !matches!(gname.as_str(), "local" | "if" | "for" | "while" | "return")
                {
                    let list = reg.globals.entry(gname).or_default();
                    if list.len() < 6 {
                        list.push(format!("L{line_no}={rhs}"));
                    }
                }
            }
        }
    }

    reg
}

// =========================================================================
// 3-Way Function Diff + Cross-Mod Memory-Slot / Ride-Guard Audit
// =========================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HksFunctionConflict {
    pub function_name: String,
    pub mod_a_lines: (usize, usize),
    pub mod_b_lines: (usize, usize),
    pub touches_memory_slots: Vec<String>,
    pub touches_speffects: Vec<i64>,
    pub is_critical_state: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemorySlotClash {
    pub variable: String,
    pub mod_a_values: Vec<String>,
    pub mod_b_values: Vec<String>,
    pub mod_a_writers: Vec<String>,
    pub mod_b_writers: Vec<String>,
    pub severity: String, // "critical" | "warning"
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RedlineWarning {
    pub severity: String, // "critical" | "warning"
    pub category: String, // "ride_dismount" | "speffect_missing" | "global_clash" | "memory_slot_clash"
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HksAuditReport {
    pub mod_a_lines: usize,
    pub mod_b_lines: usize,
    pub total_functions: usize,
    pub auto_merged_from_a: usize,
    pub auto_merged_from_b: usize,
    pub added_from_b: usize,
    pub conflicting_functions: Vec<HksFunctionConflict>,
    pub memory_slot_clashes: Vec<MemorySlotClash>,
    pub redline_warnings: Vec<RedlineWarning>,
    pub speffect_count_a: usize,
    pub speffect_count_b: usize,
    pub memory_slot_count_a: usize,
    pub memory_slot_count_b: usize,
}

fn is_critical_state_fn(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("ride")
        || lower.contains("dismount")
        || lower.contains("mount")
        || lower.contains("guard")
        || lower.contains("deflect")
        || lower.contains("death")
        || lower.contains("idle_onupdate")
}

/// Compare `Vanilla (optional)` + `Mod A` + `Mod B` HKS scripts:
/// - Produces a clean auto-merged HKS script (taking clean single-side changes automatically)
/// - Reports exact conflicting functions, Havok `SetVariable` memory-slot clashes,
///   `SpEffect` cross-check against `known_speffect_ids` (from `regulation.bin`), and
///   Ride/Dismount transition redline guards!
pub fn audit_and_merge_hks(
    vanilla_src: Option<&str>,
    mod_a_src: &str,
    mod_b_src: &str,
    prefer: &str,
    known_speffect_ids: Option<&BTreeSet<i64>>,
) -> (String, HksAuditReport) {
    let pv = vanilla_src.map(parse_hks);
    let pa = parse_hks(mod_a_src);
    let pb = parse_hks(mod_b_src);
    let reg_a = extract_signal_registry(mod_a_src);
    let reg_b = extract_signal_registry(mod_b_src);

    let mut all_names: Vec<String> = pa.function_order.clone();
    let mut seen: BTreeSet<String> = all_names.iter().cloned().collect();
    for name in &pb.function_order {
        if seen.insert(name.clone()) {
            all_names.push(name.clone());
        }
    }

    let mut merged_chunks = Vec::new();
    if !pa.header_preamble.trim().is_empty() {
        merged_chunks.push(pa.header_preamble.clone());
    }

    let mut auto_a = 0usize;
    let mut auto_b = 0usize;
    let mut added_b = 0usize;
    let mut conflicts = Vec::new();

    for name in &all_names {
        let fv = pv.as_ref().and_then(|v| v.functions.get(name));
        let fa = pa.functions.get(name);
        let fb = pb.functions.get(name);

        match (fv, fa, fb) {
            (_, Some(a), None) => {
                merged_chunks.push(a.body.clone());
            }
            (_, None, Some(b)) => {
                merged_chunks.push(b.body.clone());
                added_b += 1;
            }
            (Some(v), Some(a), Some(b)) => {
                if a.hash == b.hash {
                    merged_chunks.push(a.body.clone());
                } else if a.hash == v.hash && b.hash != v.hash {
                    merged_chunks.push(b.body.clone());
                    auto_b += 1;
                } else if b.hash == v.hash && a.hash != v.hash {
                    merged_chunks.push(a.body.clone());
                    auto_a += 1;
                } else {
                    conflicts.push(build_fn_conflict(name, a, b));
                    merged_chunks.push(if prefer.eq_ignore_ascii_case("b") {
                        b.body.clone()
                    } else {
                        a.body.clone()
                    });
                }
            }
            (None, Some(a), Some(b)) => {
                if a.hash == b.hash {
                    merged_chunks.push(a.body.clone());
                } else {
                    conflicts.push(build_fn_conflict(name, a, b));
                    merged_chunks.push(if prefer.eq_ignore_ascii_case("b") {
                        b.body.clone()
                    } else {
                        a.body.clone()
                    });
                }
            }
            _ => {}
        }
    }

    if !pa.footer_tail.trim().is_empty() {
        merged_chunks.push(pa.footer_tail.clone());
    }
    let merged_src = merged_chunks.join("\n\n");

    // 1. Havok Memory-Slot (`SetVariable`) cross-mod value clash detection
    let mut memory_slot_clashes = Vec::new();
    let mut redline_warnings = Vec::new();
    for (var, sa) in &reg_a.memory_slots {
        if sa.write_count == 0 {
            continue;
        }
        if let Some(sb) = reg_b.memory_slots.get(var) {
            if sb.write_count == 0 {
                continue;
            }
            let diff_a: Vec<String> = sa.written_values.difference(&sb.written_values).cloned().collect();
            let diff_b: Vec<String> = sb.written_values.difference(&sa.written_values).cloned().collect();
            if !diff_a.is_empty() || !diff_b.is_empty() {
                let lower = var.to_ascii_lowercase();
                let critical = lower.contains("ride")
                    || lower.contains("mount")
                    || lower.contains("guard")
                    || lower.contains("state")
                    || lower.contains("deflect");
                let reason = format!(
                    "Mod A writes {:?} while Mod B writes {:?} to the same Havok memory slot `{}`",
                    sa.written_values, sb.written_values, var
                );
                if critical {
                    redline_warnings.push(RedlineWarning {
                        severity: "critical".into(),
                        category: "memory_slot_clash".into(),
                        title: format!("Havok 内存槽位撞值: {var}"),
                        detail: reason.clone(),
                    });
                }
                memory_slot_clashes.push(MemorySlotClash {
                    variable: var.clone(),
                    mod_a_values: sa.written_values.iter().cloned().collect(),
                    mod_b_values: sb.written_values.iter().cloned().collect(),
                    mod_a_writers: sa.writers.clone(),
                    mod_b_writers: sb.writers.clone(),
                    severity: if critical { "critical".into() } else { "warning".into() },
                    reason,
                });
            }
        }
    }

    // 2. Ride / Dismount critical Fire(...) transition preservation check
    let reg_merged = extract_signal_registry(&merged_src);
    for ev in reg_a.fire_events.keys().chain(reg_b.fire_events.keys()) {
        let lower = ev.to_ascii_lowercase();
        if (lower.contains("ride") || lower.contains("dismount") || lower.contains("deflect"))
            && !reg_merged.fire_events.contains_key(ev)
        {
            redline_warnings.push(RedlineWarning {
                severity: "critical".into(),
                category: "ride_dismount".into(),
                title: format!("关键动作信号丢失: Fire(\"{ev}\")"),
                detail: format!(
                    "合并后脚本中丢失了 `Fire(\"{ev}\")`，进游戏极可能触发骑马下不了马或弹刀失效！"
                ),
            });
        }
    }

    // 3. Cross-check HKS SpEffect IDs against merged regulation.bin SpEffectParam rows
    if let Some(known) = known_speffect_ids {
        let mut missing = Vec::new();
        for &id in reg_merged.speffect_ids.keys() {
            if id > 0 && !known.contains(&id) {
                missing.push(id);
            }
        }
        if !missing.is_empty() {
            let sample: Vec<String> = missing.iter().take(12).map(|x| x.to_string()).collect();
            redline_warnings.push(RedlineWarning {
                severity: "critical".into(),
                category: "speffect_missing".into(),
                title: format!(
                    "HKS 引用的 {} 个 SpEffect ID 在 regulation.bin 中缺失",
                    missing.len()
                ),
                detail: format!(
                    "缺失示例 ID: [{}]。HKS 中调用 AddSpEffect/GetSpEffectID 将永远失效，需先合并 SpEffectParam。",
                    sample.join(", ")
                ),
            });
        }
    }

    // 4. Lua top-level global variable name collisions between Mod A and Mod B
    for gname in reg_a.globals.keys() {
        if reg_b.globals.contains_key(gname) {
            let va = pv.as_ref().map(|_| false).unwrap_or(false);
            let _ = va;
            if gname.to_ascii_lowercase().contains("deflect")
                || gname.to_ascii_lowercase().contains("state")
                || gname.to_ascii_lowercase().contains("ride")
            {
                redline_warnings.push(RedlineWarning {
                    severity: "warning".into(),
                    category: "global_clash".into(),
                    title: format!("Lua 全局状态变量重名: {gname}"),
                    detail: format!(
                        "Mod A ({:?}) 与 Mod B ({:?}) 同时在顶层定义了全局变量 `{gname}`，需核对是否互相覆盖。",
                        reg_a.globals.get(gname),
                        reg_b.globals.get(gname)
                    ),
                });
            }
        }
    }

    let report = HksAuditReport {
        mod_a_lines: pa.total_lines,
        mod_b_lines: pb.total_lines,
        total_functions: all_names.len(),
        auto_merged_from_a: auto_a,
        auto_merged_from_b: auto_b,
        added_from_b: added_b,
        conflicting_functions: conflicts,
        memory_slot_clashes,
        redline_warnings,
        speffect_count_a: reg_a.speffect_ids.len(),
        speffect_count_b: reg_b.speffect_ids.len(),
        memory_slot_count_a: reg_a.memory_slots.len(),
        memory_slot_count_b: reg_b.memory_slots.len(),
    };
    (merged_src, report)
}

fn build_fn_conflict(name: &str, a: &LuaFunctionSpan, b: &LuaFunctionSpan) -> HksFunctionConflict {
    let mut vars = BTreeSet::new();
    let mut effects = BTreeSet::new();
    for src in [&a.body, &b.body] {
        for cap in RE_SET_VAR.captures_iter(src) {
            vars.insert(cap[1].to_owned());
        }
        for cap in RE_SPEFFECT.captures_iter(src) {
            if let Ok(id) = cap[2].parse::<i64>() {
                effects.insert(id);
            }
        }
    }
    HksFunctionConflict {
        function_name: name.to_owned(),
        mod_a_lines: (a.start_line, a.end_line),
        mod_b_lines: (b.start_line, b.end_line),
        touches_memory_slots: vars.into_iter().collect(),
        touches_speffects: effects.into_iter().collect(),
        is_critical_state: is_critical_state_fn(name),
    }
}

/// Surgically replace a single Lua function inside `source` after validating syntax balance.
pub fn replace_hks_function(source: &str, function_name: &str, new_body: &str) -> Result<String> {
    validate_lua_balance(new_body)?;
    let parsed = parse_hks(source);
    let Some(span) = parsed.functions.get(function_name) else {
        bail!("Function `{function_name}` not found in HKS script");
    };
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::with_capacity(lines.len());
    out.extend_from_slice(&lines[..span.start_line - 1]);
    for nl in new_body.lines() {
        out.push(nl);
    }
    if span.end_line < lines.len() {
        out.extend_from_slice(&lines[span.end_line..]);
    }
    let result = out.join("\n");
    validate_lua_balance(&result)?;
    Ok(result)
}

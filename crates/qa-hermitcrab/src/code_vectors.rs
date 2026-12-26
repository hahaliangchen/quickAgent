//! Bottom-layer HermitCrab Code Symbol Vector Index & Bidirectional Blueprint CodeKG Bindings.
//!
//! Architecture (RAG CodeKG over HermitCrab Vector Store):
//!   - **Bottom layer (`CodeVectorIndex`)**: vectorizes 100% of workspace code symbols from
//!     `codex_state.db` (`rust_symbols`, `ts_symbols`, `python_symbols`, `go_symbols`, enriched
//!     with `symbol_business_contexts`) using HermitCrab's own live 64D embedding geometry
//!     (`OnlineTransformGeometry`), preserving exact `file_path:start_line-end_line` coordinates.
//!   - **Top layer (Blueprint CodeKG)**: binds Blueprint nodes' `anchors` (`path::Symbol` / `path`)
//!     bidirectionally onto these code symbol vectors:
//!       * **Top-down**: Blueprint hits hydrate `resolved_anchors` with live `start_line..end_line`.
//!       * **Bottom-up**: Direct code vector hits carry `bound_blueprints` up into CodeKG, and
//!         flag unbound code symbols as `blueprint_blind_spot` so Archivist can heal coverage gaps.
//!   - **Performance**: O(1) SQLite watermark check (~0.1 ms when unchanged); inverted posting-list
//!     candidate filtering + 64D sparse ReLU² scoring keeps recall in single-digit milliseconds
//!     even across 20,000+ symbols.

use crate::math64::{Vec64, cos64, smooth_unit64};
use crate::memory_engine::tokenize_mixed_open;
use rusqlite::{Connection, OptionalExtension};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// Live exact source location hydrated onto a Blueprint / Memory hit's `resolved_anchors`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedCodeAnchor {
    pub anchor: String,
    pub vector_id: String,
    pub language: String,
    pub file_path: String,
    pub symbol: String,
    pub kind: String,
    pub start_line: usize,
    pub end_line: usize,
    pub signature: String,
}

/// Reference pointing UP from a bottom-layer code symbol vector to a top-layer Blueprint CodeKG node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundBlueprintRef {
    pub record_id: String,
    pub title: String,
    pub source_ref: String,
}

/// Direct bottom-layer HermitCrab Code Vector recall hit (works even on Blueprint blind spots).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodeSymbolHit {
    pub vector_id: String,
    pub language: String,
    pub file_path: String,
    pub symbol: String,
    pub kind: String,
    pub start_line: usize,
    pub end_line: usize,
    pub signature: String,
    pub summary: String,
    pub score: f64,
    pub lexical_score: f64,
    pub semantic_score: f64,
    pub matched_tokens: Vec<String>,
    pub bound_blueprints: Vec<BoundBlueprintRef>,
    pub blueprint_blind_spot: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CodeVectorStats {
    pub total_symbols: usize,
    pub files_indexed: usize,
    pub bound_to_blueprint: usize,
    pub unbound_symbols: usize,
    pub sync_watermark: String,
}

#[derive(Clone, Debug)]
struct CodeSymbolEntry {
    vector_id: String,
    language: String,
    file_path: String,
    file_path_lower: String,
    symbol: String,
    symbol_lower: String,
    short_name_lower: String,
    kind: String,
    start_line: usize,
    end_line: usize,
    signature: String,
    summary: String,
    is_test: bool,
    tokens: Vec<String>,
    vec_64d: Vec64,
    bound_blueprints: Vec<BoundBlueprintRef>,
}

/// Blueprint CodeKG node descriptor passed in when building bidirectional bindings.
#[derive(Clone, Debug)]
pub(crate) struct BlueprintBindingSource {
    pub record_id: String,
    pub title: String,
    pub source_ref: String,
    pub anchors: Vec<String>,
}

/// In-memory HermitCrab Code Symbol Vector Store with inverted posting lists and
/// O(1) bidirectional CodeKG ↔ Vector lookup tables.
#[derive(Default)]
pub(crate) struct CodeVectorIndex {
    watermark: String,
    entries: Vec<CodeSymbolEntry>,
    /// `token -> sorted entry indices` for sub-millisecond candidate lookup across 20k+ symbols.
    postings: FxHashMap<String, Vec<usize>>,
    /// `token -> document frequency` across code symbols (for sharp code-symbol IDF).
    sym_df: FxHashMap<String, usize>,
    /// `posix_file_path_lower -> entry indices`
    by_file: FxHashMap<String, Vec<usize>>,
    /// `posix_file_path_lower::symbol_lower -> entry index`
    by_file_symbol: FxHashMap<String, usize>,
    /// `posix_file_path_lower::short_name_lower -> entry indices`
    by_file_short: FxHashMap<String, Vec<usize>>,
    /// `symbol_lower -> entry indices` (fallback for unqualified symbol anchors)
    by_symbol: FxHashMap<String, Vec<usize>>,
    files_indexed: usize,
    bound_count: usize,
}

fn norm_posix_path(raw: &str) -> String {
    let s = raw.trim();
    let stripped = s
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| s.strip_prefix(r"\\?\"))
        .unwrap_or(s);
    stripped
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string()
}

fn first_doc_snippet(doc: &str, max_chars: usize) -> String {
    let cleaned = doc
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches("///")
                .trim_start_matches("//!")
                .trim_start_matches("//")
                .trim_start_matches("/**")
                .trim_start_matches("*/")
                .trim_start_matches('*')
                .trim_start_matches('#')
                .trim()
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut out: String = cleaned.chars().take(max_chars).collect();
    if cleaned.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn read_db_watermark(conn: &Connection) -> String {
    let file_sig: (i64, i64, String) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0), COALESCE(MAX(modified_ns), '') FROM symbol_index_files",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap_or((0, 0, String::new()));
    let meta_ts: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(generated_at_unix), 0) FROM index_metadata",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let ctx_sig: (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(MAX(updated_at_unix), 0) FROM symbol_business_contexts",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or((0, 0));
    let rust_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM rust_symbols", [], |r| r.get(0))
        .unwrap_or(0);
    let ts_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM ts_symbols", [], |r| r.get(0))
        .unwrap_or(0);
    let py_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM python_symbols", [], |r| r.get(0))
        .unwrap_or(0);
    let go_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM go_symbols", [], |r| r.get(0))
        .unwrap_or(0);
    format!(
        "f:{}:{}:{}|m:{}|c:{}:{}|s:{}:{}:{}:{}",
        file_sig.0,
        file_sig.1,
        file_sig.2,
        meta_ts,
        ctx_sig.0,
        ctx_sig.1,
        rust_cnt,
        ts_cnt,
        py_cnt,
        go_cnt
    )
}

fn is_test_symbol(file_path_lower: &str, symbol_lower: &str) -> bool {
    file_path_lower.contains("/tests/")
        || file_path_lower.ends_with("/tests.rs")
        || file_path_lower.ends_with("_test.rs")
        || file_path_lower.ends_with("_test.go")
        || file_path_lower.ends_with(".test.ts")
        || file_path_lower.ends_with(".test.tsx")
        || file_path_lower.ends_with(".spec.ts")
        || symbol_lower.starts_with("tests::")
        || symbol_lower.contains("::tests::")
}

/// Split a Blueprint anchor string like `crates/qa-3d-core/src/assets.rs::AssetLibrary::save`
/// or `src/file.rs#func_name` into `(normalized_file_path_lower, optional_symbol_lower)`.
fn parse_code_anchor(raw: &str) -> Option<(String, Option<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("js:") {
        return None;
    }
    if let Some((path, sym)) = trimmed.split_once("::") {
        let p = norm_posix_path(path).to_ascii_lowercase();
        let s = sym.trim().to_ascii_lowercase();
        if p.is_empty() {
            return None;
        }
        return Some((p, (!s.is_empty()).then_some(s)));
    }
    if let Some((path, sym)) = trimmed.split_once('#') {
        let p = norm_posix_path(path).to_ascii_lowercase();
        let s = sym.trim().to_ascii_lowercase();
        if p.is_empty() {
            return None;
        }
        return Some((p, (!s.is_empty()).then_some(s)));
    }
    let p = norm_posix_path(trimmed).to_ascii_lowercase();
    if p.contains('.') || p.contains('/') {
        Some((p, None))
    } else {
        None
    }
}

impl CodeVectorIndex {
    pub fn stats(&self) -> CodeVectorStats {
        CodeVectorStats {
            total_symbols: self.entries.len(),
            files_indexed: self.files_indexed,
            bound_to_blueprint: self.bound_count,
            unbound_symbols: self.entries.len().saturating_sub(self.bound_count),
            sync_watermark: self.watermark.clone(),
        }
    }

    /// Incrementally refresh the bottom-layer code symbol vectors from
    /// `<workspace_root>/.codex-workspace-mcp/codex_state.db` and rebuild bidirectional
    /// Blueprint CodeKG ↔ Code Vector bindings whenever source index or geometry changed.
    /// Returns `true` if a reload occurred, `false` if watermark matched (0.1 ms fast path).
    pub fn sync_from_state_db<F>(
        &mut self,
        workspace_root: &Path,
        bp_sources: &[BlueprintBindingSource],
        known_vocab: &FxHashSet<String>,
        max_cjk_len: usize,
        geometry_stamp: usize,
        encode_vec64: F,
    ) -> bool
    where
        F: Fn(&[String]) -> Vec64,
    {
        let state_db = workspace_root
            .join(".codex-workspace-mcp")
            .join("codex_state.db");
        if !state_db.is_file() {
            return false;
        }
        let Ok(conn) = Connection::open_with_flags(
            &state_db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return false;
        };

        let db_wm = read_db_watermark(&conn);
        let full_wm = format!("{db_wm}|bp:{}|g:{geometry_stamp}", bp_sources.len());
        if self.watermark == full_wm && !self.entries.is_empty() {
            return false;
        }

        // 1. Load optional semantic business contexts keyed by `(file_path_lower, qualified_or_name_lower)`
        let mut biz_by_file_sym: FxHashMap<(String, String), String> = FxHashMap::default();
        let mut biz_by_file: FxHashMap<String, Vec<String>> = FxHashMap::default();
        let has_qual_col = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('symbol_business_contexts') WHERE name='qualified_name')",
                [],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0)
            != 0;
        if has_qual_col {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT file_path, symbol_name, qualified_name, belongs_to_area, business_role, keywords, scope
                 FROM symbol_business_contexts WHERE stale = 0",
            ) && let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_default(),
                ))
            }) {
                for (fp, sname, qname, area, role, kw_json, scope) in rows.flatten() {
                    let fpl = norm_posix_path(&fp).to_ascii_lowercase();
                    let kws: Vec<String> = serde_json::from_str(&kw_json).unwrap_or_default();
                    let text = format!("{area} {role} {}", kws.join(" ")).trim().to_string();
                    if text.is_empty() {
                        continue;
                    }
                    if scope == "file" {
                        biz_by_file.entry(fpl).or_default().push(text);
                    } else {
                        if !qname.trim().is_empty() {
                            biz_by_file_sym
                                .insert((fpl.clone(), qname.trim().to_ascii_lowercase()), text.clone());
                        }
                        if !sname.trim().is_empty() {
                            biz_by_file_sym
                                .entry((fpl, sname.trim().to_ascii_lowercase()))
                                .or_insert(text);
                        }
                    }
                }
            }
        }

        // 2. Load symbols from all 4 language tables
        let mut entries: Vec<CodeSymbolEntry> = Vec::new();
        let mut seen_keys: FxHashSet<(String, String, usize)> = FxHashSet::default();
        let mut file_set: FxHashSet<String> = FxHashSet::default();

        let mut push_raw = |lang: &str,
                            file_path_raw: String,
                            short_name: String,
                            qualified: String,
                            kind: String,
                            start_line: usize,
                            end_line: usize,
                            signature: String,
                            docstring: String| {
            let fp = norm_posix_path(&file_path_raw);
            if fp.is_empty() || short_name.trim().is_empty() || start_line == 0 {
                return;
            }
            let fpl = fp.to_ascii_lowercase();
            let sym = if qualified.trim().is_empty() {
                short_name.trim().to_string()
            } else {
                qualified.trim().to_string()
            };
            let syml = sym.to_ascii_lowercase();
            if !seen_keys.insert((fpl.clone(), syml.clone(), start_line)) {
                return;
            }
            file_set.insert(fpl.clone());
            let short_l = short_name.trim().to_ascii_lowercase();
            let biz = biz_by_file_sym
                .get(&(fpl.clone(), syml.clone()))
                .or_else(|| biz_by_file_sym.get(&(fpl.clone(), short_l.clone())))
                .cloned()
                .unwrap_or_default();
            let file_biz = biz_by_file
                .get(&fpl)
                .map(|v| v.join(" "))
                .unwrap_or_default();
            let doc_snip = first_doc_snippet(&docstring, 180);
            let summary = if !biz.is_empty() && !doc_snip.is_empty() {
                format!("{biz} | {doc_snip}")
            } else if !biz.is_empty() {
                biz.clone()
            } else {
                doc_snip
            };
            let sig_clean = first_doc_snippet(&signature, 160);
            let combined = format!("{fp} {sym} {kind} {sig_clean} {summary} {file_biz}");
            let tokens = tokenize_mixed_open(&combined, known_vocab, max_cjk_len);
            let vec_64d = encode_vec64(&tokens);
            let is_test = is_test_symbol(&fpl, &syml);
            let vector_id = format!("sym:{lang}:{fp}::{sym}");
            entries.push(CodeSymbolEntry {
                vector_id,
                language: lang.to_string(),
                file_path: fp,
                file_path_lower: fpl,
                symbol: sym,
                symbol_lower: syml,
                short_name_lower: short_l,
                kind,
                start_line,
                end_line: end_line.max(start_line),
                signature: sig_clean,
                summary,
                is_test,
                tokens,
                vec_64d,
                bound_blueprints: Vec::new(),
            });
        };

        // Rust symbols
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name, kind, file_path, module_path, start_line, end_line, signature, docstring, impl_type
             FROM rust_symbols",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0).unwrap_or_default(),
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, i64>(4).unwrap_or(0).max(0) as usize,
                r.get::<_, i64>(5).unwrap_or(0).max(0) as usize,
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_default(),
                r.get::<_, Option<String>>(8).unwrap_or(None),
            ))
        }) {
            for (name, kind, fp, mod_path, sl, el, sig, doc, impl_ty) in rows.flatten() {
                let qual = if let Some(ty) = impl_ty.filter(|s| !s.trim().is_empty()) {
                    format!("{ty}::{name}")
                } else if !mod_path.trim().is_empty() && mod_path != "crate" {
                    format!("{mod_path}::{name}")
                } else {
                    name.clone()
                };
                push_raw("rust", fp, name, qual, kind, sl, el, sig, doc);
            }
        }

        // TypeScript / JavaScript symbols
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name, kind, file_path, scope_path, start_line, end_line, signature, docstring
             FROM ts_symbols",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0).unwrap_or_default(),
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, i64>(4).unwrap_or(0).max(0) as usize,
                r.get::<_, i64>(5).unwrap_or(0).max(0) as usize,
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_default(),
            ))
        }) {
            for (name, kind, fp, scope, sl, el, sig, doc) in rows.flatten() {
                let qual = if !scope.trim().is_empty() && scope != name {
                    format!("{scope}.{name}")
                } else {
                    name.clone()
                };
                push_raw("ts", fp, name, qual, kind, sl, el, sig, doc);
            }
        }

        // Python symbols
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name, kind, file_path, class_name, start_line, end_line, signature, docstring
             FROM python_symbols",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0).unwrap_or_default(),
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, Option<String>>(3).unwrap_or(None),
                r.get::<_, i64>(4).unwrap_or(0).max(0) as usize,
                r.get::<_, i64>(5).unwrap_or(0).max(0) as usize,
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_default(),
            ))
        }) {
            for (name, kind, fp, cls, sl, el, sig, doc) in rows.flatten() {
                let qual = if let Some(c) = cls.filter(|s| !s.trim().is_empty()) {
                    format!("{c}.{name}")
                } else {
                    name.clone()
                };
                push_raw("python", fp, name, qual, kind, sl, el, sig, doc);
            }
        }

        // Go symbols
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name, kind, file_path, receiver_type, start_line, end_line, signature, docstring
             FROM go_symbols",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0).unwrap_or_default(),
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, Option<String>>(3).unwrap_or(None),
                r.get::<_, i64>(4).unwrap_or(0).max(0) as usize,
                r.get::<_, i64>(5).unwrap_or(0).max(0) as usize,
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_default(),
            ))
        }) {
            for (name, kind, fp, recv, sl, el, sig, doc) in rows.flatten() {
                let qual = if let Some(rt) = recv.filter(|s| !s.trim().is_empty()) {
                    format!("{rt}.{name}")
                } else {
                    name.clone()
                };
                push_raw("go", fp, name, qual, kind, sl, el, sig, doc);
            }
        }

        // 3. Build O(1) lookup tables + inverted posting list
        let mut postings: FxHashMap<String, Vec<usize>> = FxHashMap::default();
        let mut sym_df: FxHashMap<String, usize> = FxHashMap::default();
        let mut by_file: FxHashMap<String, Vec<usize>> = FxHashMap::default();
        let mut by_file_symbol: FxHashMap<String, usize> = FxHashMap::default();
        let mut by_file_short: FxHashMap<String, Vec<usize>> = FxHashMap::default();
        let mut by_symbol: FxHashMap<String, Vec<usize>> = FxHashMap::default();

        for (idx, e) in entries.iter().enumerate() {
            by_file.entry(e.file_path_lower.clone()).or_default().push(idx);
            by_file_symbol
                .entry(format!("{}::{}", e.file_path_lower, e.symbol_lower))
                .or_insert(idx);
            by_file_short
                .entry(format!("{}::{}", e.file_path_lower, e.short_name_lower))
                .or_default()
                .push(idx);
            by_symbol.entry(e.symbol_lower.clone()).or_default().push(idx);
            if e.short_name_lower != e.symbol_lower {
                by_symbol
                    .entry(e.short_name_lower.clone())
                    .or_default()
                    .push(idx);
            }
            for tok in &e.tokens {
                postings.entry(tok.clone()).or_default().push(idx);
                *sym_df.entry(tok.clone()).or_insert(0) += 1;
            }
        }

        self.entries = entries;
        self.postings = postings;
        self.sym_df = sym_df;
        self.by_file = by_file;
        self.by_file_symbol = by_file_symbol;
        self.by_file_short = by_file_short;
        self.by_symbol = by_symbol;
        self.files_indexed = file_set.len();
        self.watermark = full_wm;

        // 4. Bind top-layer Blueprint CodeKG nodes onto bottom-layer code symbol vectors
        self.rebind_blueprints(bp_sources);
        true
    }

    /// Rebuild bidirectional bindings between Blueprint CodeKG nodes and bottom-layer code vectors.
    pub fn rebind_blueprints(&mut self, bp_sources: &[BlueprintBindingSource]) {
        for e in &mut self.entries {
            e.bound_blueprints.clear();
        }
        let mut bound_indices: FxHashSet<usize> = FxHashSet::default();
        for bp in bp_sources {
            let bref = BoundBlueprintRef {
                record_id: bp.record_id.clone(),
                title: bp.title.clone(),
                source_ref: bp.source_ref.clone(),
            };
            let mut matched_entries: BTreeSet<usize> = BTreeSet::new();
            for anchor in &bp.anchors {
                for idx in self.resolve_anchor_indices(anchor) {
                    matched_entries.insert(idx);
                }
            }
            for idx in matched_entries {
                bound_indices.insert(idx);
                let slot = &mut self.entries[idx].bound_blueprints;
                if !slot.iter().any(|b| b.record_id == bref.record_id) {
                    slot.push(bref.clone());
                }
            }
        }
        self.bound_count = bound_indices.len();
    }

    fn resolve_anchor_indices(&self, anchor: &str) -> Vec<usize> {
        let Some((path_l, sym_opt)) = parse_code_anchor(anchor) else {
            return Vec::new();
        };
        if let Some(sym_l) = sym_opt {
            let exact_key = format!("{path_l}::{sym_l}");
            if let Some(&idx) = self.by_file_symbol.get(&exact_key) {
                return vec![idx];
            }
            if let Some(idxs) = self.by_file_short.get(&exact_key) {
                return idxs.clone();
            }
            // Handle Rust `Type::method` vs `mod::Type::method` or tail symbol match within the same file
            let tail = sym_l.rsplit("::").next().unwrap_or(&sym_l);
            let tail_key = format!("{path_l}::{tail}");
            if let Some(idxs) = self.by_file_short.get(&tail_key) {
                let narrowed: Vec<usize> = idxs
                    .iter()
                    .copied()
                    .filter(|&i| {
                        self.entries[i].symbol_lower.ends_with(&sym_l)
                            || sym_l.ends_with(&self.entries[i].symbol_lower)
                    })
                    .collect();
                if !narrowed.is_empty() {
                    return narrowed;
                }
                return idxs.clone();
            }
            return Vec::new();
        }
        // Whole-file anchor: bind all symbols in that file (or matching suffix if relative)
        if let Some(idxs) = self.by_file.get(&path_l) {
            return idxs.clone();
        }
        Vec::new()
    }

    /// Top-down anchor hydration: resolve a Blueprint/Memory hit's `anchors` into exact live
    /// `file_path:start_line-end_line` locations in O(1).
    pub fn hydrate_anchors(&self, anchors: &[String], limit: usize) -> Vec<ResolvedCodeAnchor> {
        if self.entries.is_empty() || anchors.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen_vecs: FxHashSet<&str> = FxHashSet::default();
        // Prioritize specific `path::Symbol` anchors first, then whole-file anchors (top-level entry)
        let mut specific = Vec::new();
        let mut file_only = Vec::new();
        for a in anchors {
            if let Some((_, Some(_))) = parse_code_anchor(a) {
                specific.push(a);
            } else if parse_code_anchor(a).is_some() {
                file_only.push(a);
            }
        }

        for a in specific.into_iter().chain(file_only) {
            let idxs = self.resolve_anchor_indices(a);
            let is_specific = parse_code_anchor(a).is_some_and(|(_, s)| s.is_some());
            // For file-only anchors, attach up to 2 primary non-test symbols so output stays crisp
            let cap = if is_specific { 2 } else { 1 };
            let mut added = 0usize;
            for idx in idxs {
                let e = &self.entries[idx];
                if !is_specific && e.is_test {
                    continue;
                }
                if seen_vecs.insert(e.vector_id.as_str()) {
                    out.push(ResolvedCodeAnchor {
                        anchor: a.clone(),
                        vector_id: e.vector_id.clone(),
                        language: e.language.clone(),
                        file_path: e.file_path.clone(),
                        symbol: e.symbol.clone(),
                        kind: e.kind.clone(),
                        start_line: e.start_line,
                        end_line: e.end_line,
                        signature: e.signature.clone(),
                    });
                    added += 1;
                    if added >= cap || out.len() >= limit {
                        break;
                    }
                }
            }
            if out.len() >= limit {
                break;
            }
        }
        out
    }

    fn code_idf(&self, tok: &str) -> f64 {
        let n = self.entries.len().max(1) as f64;
        let df = (*self.sym_df.get(tok).unwrap_or(&1)).max(1) as f64;
        ((n + 1.0) / (df + 0.5)).ln() + 1.0
    }

    /// Bottom-up search directly over the vectorized code symbol base, powered by:
    ///   - Original query tokens (`q_tokens`)
    ///   - HermitCrab semantic/teacher-learned bridge expansion tokens (`expanded_tokens`, weighted 0.65x)
    ///   - HermitCrab's 64D query vector (`q_sem`) against each symbol's 64D vector (`entry.vec_64d`)
    pub fn search(
        &self,
        raw_query: &str,
        q_tokens: &[String],
        expanded_tokens: &[String],
        q_sem: &Vec64,
        top_k: usize,
    ) -> Vec<CodeSymbolHit> {
        if self.entries.is_empty() || (q_tokens.is_empty() && expanded_tokens.is_empty()) {
            return Vec::new();
        }
        let query_lower = raw_query.to_ascii_lowercase();
        let wants_test = query_lower.contains("test") || raw_query.contains("单测") || raw_query.contains("测试");

        // Gather candidates from inverted posting lists (skipping ultra-common tokens > 45% of codebase)
        let max_df = (self.entries.len() * 45 / 100).max(200);
        let mut cand_hits: FxHashMap<usize, f64> = FxHashMap::default();

        for qt in q_tokens {
            if let Some(list) = self.postings.get(qt)
                && list.len() <= max_df
            {
                let idf = self.code_idf(qt);
                for &idx in list {
                    *cand_hits.entry(idx).or_insert(0.0) += idf;
                }
            }
        }
        for et in expanded_tokens {
            if q_tokens.contains(et) {
                continue;
            }
            if let Some(list) = self.postings.get(et)
                && list.len() <= max_df
            {
                let idf = self.code_idf(et) * 0.60;
                for &idx in list {
                    *cand_hits.entry(idx).or_insert(0.0) += idf;
                }
            }
        }

        // Also check direct symbol-name matches if query mentions an exact symbol or path fragment
        for tok in q_tokens {
            if let Some(idxs) = self.by_symbol.get(tok) {
                for &idx in idxs {
                    *cand_hits.entry(idx).or_insert(0.0) += 6.0;
                }
            }
        }

        if cand_hits.is_empty() {
            return Vec::new();
        }

        // Keep top 400 posting-list candidates for full 64D semantic + structural scoring
        let mut pre: Vec<(usize, f64)> = cand_hits.into_iter().collect();
        pre.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        pre.truncate(400);

        let q_sem_norm = smooth_unit64(q_sem).0;
        let mut scored: Vec<CodeSymbolHit> = Vec::with_capacity(pre.len().min(64));

        for (idx, _pre_score) in pre {
            let e = &self.entries[idx];
            let mut lex = 0.0f64;
            let mut matched = Vec::new();

            for qt in q_tokens {
                let mut hit = false;
                let idf = self.code_idf(qt);
                if e.short_name_lower == *qt || e.symbol_lower == *qt {
                    lex += idf * 2.6;
                    hit = true;
                } else if e.symbol_lower.contains(qt) {
                    lex += idf * 1.45;
                    hit = true;
                } else if e.file_path_lower.contains(qt) {
                    lex += idf * 1.15;
                    hit = true;
                } else if e.tokens.contains(qt) {
                    lex += idf * 0.90;
                    hit = true;
                }
                if hit {
                    matched.push(qt.clone());
                }
            }

            for et in expanded_tokens {
                if q_tokens.contains(et) {
                    continue;
                }
                if e.symbol_lower.contains(et) || e.file_path_lower.contains(et) || e.tokens.contains(et) {
                    lex += self.code_idf(et) * 0.55;
                    matched.push(et.clone());
                }
            }

            let sem_cos = cos64(&q_sem_norm, &e.vec_64d);
            let sem_score = (sem_cos - 0.22).max(0.0).powi(2) * 14.0;

            let mut total = lex + sem_score;
            // Distinct token coverage bonus
            if matched.len() >= 2 {
                total += (matched.len() as f64 - 1.0) * 1.2;
            }
            // Prefer production implementation definitions over unit-test helpers unless asked
            if e.is_test && !wants_test {
                total *= 0.68;
            }
            if total < 1.5 {
                continue;
            }

            let blind_spot = e.bound_blueprints.is_empty();
            scored.push(CodeSymbolHit {
                vector_id: e.vector_id.clone(),
                language: e.language.clone(),
                file_path: e.file_path.clone(),
                symbol: e.symbol.clone(),
                kind: e.kind.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
                signature: e.signature.clone(),
                summary: e.summary.clone(),
                score: total,
                lexical_score: lex,
                semantic_score: sem_score,
                matched_tokens: matched,
                bound_blueprints: e.bound_blueprints.clone(),
                blueprint_blind_spot: blind_spot,
            });
        }

        scored.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.file_path.cmp(&b.file_path))
                .then_with(|| a.start_line.cmp(&b.start_line))
        });
        scored.truncate(top_k.clamp(1, 20));
        scored
    }
}

//! Model-facing declarations, generated from the same schemas used by tools.
use super::{
    libraries::{self, Libraries},
    *,
};
use std::collections::BTreeSet;

fn text(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("*/", "* /")
}
fn key(value: &str) -> String {
    if libraries::identifier(value) {
        value.into()
    } else {
        json!(value).to_string()
    }
}
fn note(schema: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(description) = schema["description"].as_str() {
        parts.push(text(description));
    }
    if schema["type"] == "integer"
        || schema["type"]
            .as_array()
            .is_some_and(|types| types.iter().any(|ty| ty == "integer"))
    {
        parts.push("integer".into());
    }
    // Constraints that TS cannot express remain explicit annotations, never dropped.
    for (name, value) in schema.as_object().into_iter().flatten() {
        if !matches!(
            name.as_str(),
            "type"
                | "description"
                | "properties"
                | "required"
                | "items"
                | "prefixItems"
                | "additionalProperties"
                | "enum"
                | "const"
                | "anyOf"
                | "oneOf"
                | "allOf"
                | "$defs"
                | "definitions"
                | "$ref"
        ) {
            parts.push(text(&format!("{name}={value}")));
        }
    }
    if schema["additionalProperties"] == false {
        parts.push("no extra properties".into());
    }
    if schema.get("oneOf").is_some() {
        parts.push("exactly one schema must match".into());
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("/** {} */ ", parts.join("; "))
    }
}
fn ty(schema: &Value, root: &Value, seen: &mut BTreeSet<String>, depth: usize) -> String {
    if depth > 32 {
        return format!("{}unknown", note(&json!({"schema":schema})));
    }
    if schema == &Value::Bool(false) {
        return "never".into();
    }
    if schema == &Value::Bool(true) || schema.is_null() {
        return "unknown".into();
    }
    if let Some(reference) = schema["$ref"].as_str() {
        let value = reference
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer));
        if !seen.insert(reference.into()) || value.is_none() {
            return format!("/** $ref={} */ unknown", text(reference));
        }
        let resolved = ty(value.unwrap(), root, seen, depth + 1);
        seen.remove(reference);
        let mut siblings = schema.clone();
        siblings.as_object_mut().unwrap().remove("$ref");
        return if siblings.as_object().unwrap().is_empty() {
            resolved
        } else {
            format!("({resolved}) & ({})", ty(&siblings, root, seen, depth + 1))
        };
    }
    let mut shapes = Vec::new();
    if let Some(value) = schema.get("const") {
        shapes.push(value.to_string());
    }
    if let Some(values) = schema["enum"].as_array() {
        shapes.push(if values.is_empty() {
            "never".into()
        } else {
            values
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join(" | ")
        });
    }
    for (name, separator) in [("anyOf", " | "), ("oneOf", " | "), ("allOf", " & ")] {
        if let Some(items) = schema[name].as_array() {
            if items.is_empty() {
                shapes.push(if name == "allOf" {
                    "unknown".into()
                } else {
                    "never".into()
                });
                continue;
            }
            shapes.push(format!(
                "({})",
                items
                    .iter()
                    .map(|v| format!("({})", ty(v, root, seen, depth + 1)))
                    .collect::<Vec<_>>()
                    .join(separator)
            ));
        }
    }
    let type_names = schema["type"]
        .as_array()
        .map(|v| v.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_else(|| schema["type"].as_str().into_iter().collect());
    if !type_names.is_empty() || schema.get("properties").is_some() {
        let names = if type_names.is_empty() {
            vec!["object"]
        } else {
            type_names
        };
        let types = names
            .into_iter()
            .map(|name| match name {
                "null" => "null".into(),
                "boolean" => "boolean".into(),
                "number" | "integer" => "number".into(),
                "string" => "string".into(),
                "array" => {
                    if let Some(prefix) = schema["prefixItems"]
                        .as_array()
                        .or_else(|| schema["items"].as_array())
                    {
                        let mut types = prefix
                            .iter()
                            .map(|v| ty(v, root, seen, depth + 1))
                            .collect::<Vec<_>>();
                        let rest = if schema.get("prefixItems").is_some() {
                            &schema["items"]
                        } else {
                            &schema["additionalItems"]
                        };
                        if rest != &Value::Bool(false) {
                            types.push(format!("...({})[]", ty(rest, root, seen, depth + 1)));
                        }
                        // JSON Schema permits shorter tuples unless minItems requires them.
                        let minimum = schema["minItems"].as_u64().unwrap_or(0) as usize;
                        for (index, item) in types.iter_mut().take(prefix.len()).enumerate() {
                            if index >= minimum {
                                *item = format!("({item})?");
                            }
                        }
                        format!("[{}]", types.join(", "))
                    } else {
                        format!("({})[]", ty(&schema["items"], root, seen, depth + 1))
                    }
                }
                "object" => {
                    let mut fields = schema["properties"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(name, value)| {
                            let required = schema["required"]
                                .as_array()
                                .is_some_and(|list| list.iter().any(|v| v == name));
                            format!(
                                "{}{}: {}",
                                key(name),
                                if required { "" } else { "?" },
                                ty(value, root, seen, depth + 1)
                            )
                        })
                        .collect::<Vec<_>>();
                    match schema.get("additionalProperties") {
                        Some(Value::Bool(false)) => {}
                        Some(Value::Object(_)) => {
                            // Intersection keeps the additional-key constraint without
                            // incorrectly imposing it on named properties in TypeScript.
                            let extra = ty(&schema["additionalProperties"], root, seen, depth + 1);
                            fields.push(format!(
                                "/** additional keys: {} */ [key: string]: unknown",
                                text(&extra)
                            ));
                        }
                        _ => fields.push("[key: string]: unknown".into()),
                    }
                    if let Some(required) = schema["required"].as_array() {
                        for name in required.iter().filter_map(Value::as_str) {
                            if schema["properties"].get(name).is_none() {
                                fields.push(format!("{}: unknown", key(name)));
                            }
                        }
                    }
                    format!("{{ {} }}", fields.join("; "))
                }
                _ => "unknown".into(),
            })
            .collect::<Vec<String>>();
        shapes.push(types.join(" | "));
    }
    let shape = if shapes.is_empty() {
        "unknown".into()
    } else {
        shapes
            .into_iter()
            .map(|s| format!("({s})"))
            .collect::<Vec<_>>()
            .join(" & ")
    };
    format!("{}{shape}", note(schema))
}
pub fn schema_type(schema: &Value) -> String {
    ty(schema, schema, &mut BTreeSet::new(), 0)
}
pub fn headers(libraries: &Libraries, definitions: &[Value]) -> String {
    let definitions = definitions
        .iter()
        .filter_map(|d| {
            d["function"]["name"]
                .as_str()
                .map(|name| (name, &d["function"]))
        })
        .collect::<BTreeMap<_, _>>();
    let mut result = String::from(
        "// Declarations only: call these fixed names in plain JS flow source; do not copy TS types into source.\n",
    );
    for (library, methods) in libraries {
        let object = methods.keys().any(|name| libraries::reserved(name));
        result.push_str(&if object {
            format!("declare const {library}: {{\n")
        } else {
            format!("declare namespace {library} {{\n")
        });
        for (method, target) in methods {
            let Some(definition) = definitions.get(target.as_str()) else {
                continue;
            };
            // Planning and native execution must receive the complete same
            // tool contract, including requirements after its first sentence.
            // These declarations are for program code, where a source read
            // returns a whole file instead of an AI's page.
            let program_read = crate::index::source_read::is_source_read(target)
                && definition["parameters"]["properties"]["max_chars"].is_object();
            let mut parameters = definition["parameters"].clone();
            let mut description = definition["description"].as_str().unwrap_or("").to_owned();
            if program_read {
                description = description.replace(&crate::index::source_read::page_note(false), &crate::index::source_read::page_note(true));
                parameters["properties"]["max_chars"] = json!({"type":"integer","minimum":1000,"maximum":crate::index::source_read::PROGRAM_PAGE_CHARS});
            }
            let description = text(&description);
            let returns = definition
                .get("outputSchema")
                .filter(|v| !v.is_null())
                .map(schema_type)
                .unwrap_or_else(|| "unknown".into());
            let prefix = if object { "" } else { "function " };
            result.push_str(&format!(
                "  /** {description} */\n  {prefix}{method}(args: {}): {returns};\n",
                schema_type(&parameters)
            ));
        }
        if !methods.is_empty() && !methods.contains_key("promises") {
            let prefix = if object { "" } else { "const " };
            result.push_str(&format!(
                "  /** Async Promise-returning versions of `{library}.*` methods for `Promise.all` concurrency. */\n  {prefix}promises: Record<string, (args?: Record<string, unknown>) => Promise<any>>;\n"
            ));
        }
        result.push_str(if object { "};\n" } else { "}\n" });
    }
    result
}

/// Lightweight declaration prelude for the code-only transport. It carries
/// stable library names and typed method shapes without emitting JSON Schema
/// tool definitions on the wire.
pub(crate) fn lazy_contract_library(name: &str) -> bool {
    !matches!(
        name,
        "io" | "git" | "sys"
            | "process"
            | "verify"
            | "plan"
            | "http"
            | "browser"
            | "vision"
            | "host"
            | "attachments"
            | "session"
            | "pricing"
            | "previous"
    )
}

pub fn static_library_header(libraries: &Libraries) -> String {
    let mut out = String::from(
        "// Context-as-code library declarations (pre-injected in top-level scope; import/require also supported).\n",
    );
    if libraries.contains_key("io") || libraries.contains_key("git") || libraries.contains_key("process") {
        out.push_str(
            "// PATHS: every io.* / git.* path is relative to the workspace root unless you pass an absolute one — write \"src/...\", \"frontend/...\" directly; calling io.workspace_info() first just to build absolute paths wastes a step.\n\
             // IMPORTANT: Pre-bound library methods (`io.*`, `git.*`, `http.*`, `ssh.*`, `db.*`, `web.*`, etc.) are SYNCHRONOUS.\n\
             // For concurrent Promise.all / Promise.allSettled batches, use the async `.promises` sub-namespace (`io.promises.read`, `io.promises.stat`, `git.promises.status`, `http.promises.request`, `db.promises.query`, `web.promises.fetch`) or `require(\"<lib>/promises\")`.\n",
        );
        let has_edit_or_shell = libraries.contains_key("process")
            || libraries.get("io").is_some_and(|m| {
                m.contains_key("edit")
                    || m.contains_key("apply_edits")
                    || m.contains_key("replace")
                    || m.contains_key("write")
            });
        if has_edit_or_shell {
            out.push_str(
                "// MANDATORY exact-text edit rule: for multi-line old_text/new_text in io.edit/io.apply_edits/io.replace/io.write, or shell commands containing backticks/backslashes (`\\1`, `sed`, Go raw strings, Markdown, TS templates), use Python-style triple-double-quoted strings (`\"\"\"...\"\"\"` — unescaped backticks/`${...}`/`\"`, with standard `\\t`/`\\n`/`\\\\` escapes decoded) or raw `r\"\"\"...\"\"\"` (100% verbatim with ZERO escaping), or standard template literals (`...`) when interpolation is needed, instead of minifying into single-line `'...\\n...'` strings.\n",
            );
        }
    } else {
        out.push_str(
            "// Pre-bound library methods are SYNCHRONOUS; use `<lib>.promises.<method>(...)` with `Promise.all` for concurrent batches.\n",
        );
    }
    out.push_str(&directory(libraries));
    let mcp = libraries.iter().filter(|(name, _)| name.starts_with("mcp_")).collect::<Vec<_>>();
    if !mcp.is_empty() {
        out.push_str("\n// MCP libraries (use host.find_methods({ library }) and host.contracts for signatures): ");
        let mut used = 0;
        for (name, methods) in mcp {
            let item = format!("{name} ({} tools)", methods.len());
            if used + item.len() + 2 > 360 {
                out.push_str("; more via host.find_methods({})");
                break;
            }
            if used != 0 { out.push_str(", "); }
            out.push_str(&item);
            used += item.len() + 2;
        }
        out.push('\n');
    }
    out.push('\n');
    if libraries.contains_key("browser") {
        out.push_str(
            "interface BrowserConnection {\n\
               browser_session_id: string;\n\
               page_id: string;\n\
               websocket_url?: string;\n\
               display_mode?: 'visible_window' | 'headless';\n\
               page_epoch?: number;\n\
               capture_seq?: number;\n\
             }\n\n",
        );
    }
    if libraries.contains_key("io") || libraries.contains_key("process") {
        out.push_str(
            "interface ResourceHandle {\n\
               __ref?: string;\n\
               path: string;\n\
               content: string;\n\
               complete: boolean;\n\
               bytes: number;\n\
               total_lines: number;\n\
               /** 1-based inclusive line slice, e.g. f.slice(30, 55) or multi-range f.slice([[1, 10], [33, 45]]). */\n\
               slice(startLine: number | [number, number][], endLine?: number): string;\n\
               /** Fast in-memory search (case-insensitive string or RegExp) with contextLines (default 1). */\n\
               grep(pattern: string | RegExp, contextLines?: number): string;\n\
               /** Structural symbol/heading outline with 1-based line numbers. */\n\
               outline(): string;\n\
               head(lines?: number): string;\n\
               tail(lines?: number): string;\n\
             }\n\n",
        );
    }
    for (library, methods) in libraries {
        if lazy_contract_library(library) {
            continue;
        }
        out.push_str(&format!("declare namespace {library} {{\n"));
        for (method, target) in methods {
            let sig = match target.as_str() {
                "read_file" => "args: { path: string; max_chars?: number; max_bytes?: number }): ResourceHandle",
                "read_file_lines" => "args: { path: string; start_line: number; end_line?: number; max_chars?: number; start_column?: number; force_read?: boolean }): ResourceHandle & { next_start_line: number | null; next_column?: number | null; partial_line?: boolean; returned_chars?: number; source_format?: { byte_exact: boolean; fragment: boolean; column_unit: string } }",
                "read_file_chunk" => "args: { path: string; byte_offset?: number; start_line?: number; max_bytes?: number; max_lines?: number }): ResourceHandle & { eof: boolean; next_byte_offset: number | null }",
                "list_dir" => "args: { path?: string; recursive?: boolean; max_depth?: number; respect_gitignore?: boolean; glob?: string | string[]; exclude?: string | string[]; kind?: 'file' | 'directory' | 'symlink' | 'other'; modified_after?: string; modified_before?: string; sort_by?: 'path' | 'modified_desc' | 'modified_asc' | 'size_desc' | 'size_asc'; max_entries?: number }): { root: string; entries: Array<{ path: string; kind: string; size_bytes?: number; modified_at?: string; modified_ms?: number }>; unexpanded_dirs?: string[]; hints?: string[]; truncated: boolean }",
                "search_text" => "args: { query: string | RegExp; path?: string; paths?: string[]; regex?: boolean; case_sensitive?: boolean; respect_gitignore?: boolean; glob?: string | string[]; exclude?: string | string[]; context_lines?: number; max_matches?: number; max_matches_per_file?: number; output_mode?: 'content' | 'files' | 'count' }): { query: string; match_mode: string; output_mode: string; missing_paths?: string[]; matches: Array<{ path: string; line: number; column: number; text: string; line_chars?: number; before?: string[]; after?: string[] }>; files?: string[]; counts?: Array<{ path: string; count: number }>; total?: number; truncated: boolean }",
                "write_file" => "args: { path: string; content: string; create_parent_dirs?: boolean; expected_code_hash?: string }): { path: string; bytes_written: number; go_reindexed: boolean; changed: boolean; created: boolean; code_hash: string; index_refresh: unknown }",
                "edit_file" => "args: { path: string; edits: Array<{ old_text?: string; new_text?: string; replacement?: string; symbol?: string; symbol_mode?: 'replace' | 'insert_before' | 'insert_after' | 'edit_inside'; start_anchor?: string; end_anchor?: string; start_line?: number; end_line?: number; line_hint?: number; replace_all?: boolean }>; replace_all?: boolean; expected_code_hash?: string } | { path: string; old_text?: string; new_text?: string; replacement?: string; symbol?: string; symbol_mode?: 'replace' | 'insert_before' | 'insert_after' | 'edit_inside'; start_anchor?: string; end_anchor?: string; start_line?: number; end_line?: number; line_hint?: number; replace_all?: boolean; expected_code_hash?: string }): { path: string; bytes_written: number; go_reindexed: boolean; changed: boolean; created: boolean; code_hash: string; index_refresh: unknown; preview?: string }",
                "replace_range" => "args: { path: string; start_line?: number; end_line?: number; start_anchor?: string; end_anchor?: string; replacement: string; expected_old_text?: string; expected_code_hash?: string }): { path: string; start_line: number; end_line: number; bytes_written: number; go_reindexed: boolean; changed: boolean; created: boolean; code_hash: string; index_refresh: unknown; preview?: string }",
                "delete_path" => "args: { path: string; recursive?: boolean }): { path: string; deleted: boolean; kind: 'file' | 'directory' }",
                "rename_path" => "args: { path: string; to: string; overwrite?: boolean; create_parent_dirs?: boolean }): { path: string; to: string; overwritten: boolean; index_refresh: unknown }",
                "create_dir" => "args?: { path: string; recursive?: boolean }): { path: string; created: boolean }",
                "stat_paths" => "args: { path?: string; paths?: string[] }): { entries: Array<{ path: string; exists: boolean; kind?: 'file' | 'directory' | 'symlink' | 'other'; size_bytes?: number; modified_at?: string; modified_ms?: number; readonly?: boolean; executable?: boolean }> }",
                "copy_path" => "args: { from: string; to: string; recursive?: boolean; overwrite?: boolean; create_parent_dirs?: boolean }): { from: string; to: string; kind: 'file' | 'directory'; files_copied: number; bytes_copied: number; overwritten: boolean }",
                "sys_disk_space" => "args?: { path?: string }): { path: string; total_bytes: number; available_bytes: number; free_bytes: number; available_gb: number; used_percent: number }",
                "sys_which" => "args: { names: string[] }): { found: Record<string, string | null> }",
                "sys_listening_ports" => "args?: { port?: number; loopback_only?: boolean }): { ports: Array<{ protocol: 'tcp' | 'tcp6'; address: string; port: number; pid?: number; process?: string }>; supported: boolean }",
                "sys_processes" => "args?: { filter?: string; limit?: number }): { processes: Array<{ pid: number; ppid?: number; name: string; state?: string }>; truncated: boolean; supported: boolean }",
                "sys_host_status" => "args?: { path?: string; include_network?: boolean }): { self: { app_name: string; package_name: string; version: string; pid: number; ppid: number | null; exe_path: string | null; workspace_root: string | null; launch_mode: string | null; isolated: boolean; listen_addr: string | null; port: number | null; base_url: string | null; agent_url: string | null; mcp_listen_addr: string | null; mcp_port: number | null; started_at_ms: number; uptime_secs: number; rss_bytes: number | null; rss_mb: number | null; listening_ports: Array<{ protocol: 'tcp' | 'tcp6'; address: string; port: number }> }; host: { os: string; arch: string; family: string; hostname: string | null; cpu_cores: number | null; load_avg: { one: number; five: number; fifteen: number } | null; memory: { total_bytes?: number; available_bytes?: number | null; used_bytes?: number | null; used_percent?: number | null; supported: boolean }; disk: { path: string; total_bytes: number; available_bytes: number; free_bytes: number; available_gb: number; used_percent: number } | null; local_ips: string[]; proxy_env_names: string[] } }",
                "apply_edits" => "args: { files: Array<{ path: string; expected_code_hash?: string; replace_all?: boolean; edits: Array<{ old_text?: string; new_text?: string; replacement?: string; symbol?: string; symbol_mode?: 'replace' | 'insert_before' | 'insert_after' | 'edit_inside'; start_anchor?: string; end_anchor?: string; start_line?: number; end_line?: number; line_hint?: number; replace_all?: boolean }> }>; atomic?: boolean }): { atomic: boolean; changed: number; failed: number; files: Array<{ path: string; changed: boolean; bytes_written?: number; code_hash?: string; index_refresh?: Record<string, unknown>; error?: string; file_index?: number; edit_index?: number | null }>; failed_files: Array<{ file_index: number; path: string; edit_index: number | null; error: string }> }",
                "workspace_info" => "args?: { workspace_root?: string }): { workspace_root: string; platform: string; allowed_scope: string; default_ignored_dirs: string[] }",
                "read_tool_contracts" => "args?: { libraries?: string[]; library?: string; methods?: string[]; overview?: boolean }): { declarations?: string; overview?: string }",
                "find_library_methods" => "args?: { query?: string; library?: string }): { methods: Array<{ library: string; method: string; tool?: string; orchestration?: boolean; description?: string }> }",
                "read_program_guide" => "args?: { section?: string }): { guide: string; builtin_contracts: string }",
                "git_blame" => "args: { path: string; start_line: number; end_line: number }): Array<{ line: number; commit: string; author: string; date: string | null; summary: string }>",
                "git_commit" => "args: { repo?: string; paths: string[]; message: string }): { commit: string; files_count: number; summary: string; git_metadata_changed: boolean }",
                "git_restore" => "args: { repo?: string; paths: string[]; staged?: boolean }): { paths: string[]; files_count: number; staged: boolean; git_metadata_changed: boolean }",
                "git_status" => "args?: { repo?: string; paths?: string[]; include_untracked?: boolean; max_entries?: number }): { head: string | null; branch: string | null; clean: boolean; staged: string[]; modified: string[]; untracked: string[]; total_entries: number; truncated: boolean }",
                "git_diff" => "args?: { repo?: string; rev_range?: string; staged?: boolean; paths?: string[]; stat_only?: boolean; check?: boolean; unified?: number; max_lines?: number; max_chars?: number }): { diff: string; files: string[]; truncated: boolean; stat_only: boolean; check_ok?: boolean; check_issues?: Array<{ path?: string; line?: number; message: string }> }",
                "git_log" => "args?: { repo?: string; rev?: string; limit?: number; paths?: string[] }): { commits: unknown[]; truncated: boolean }",
                "list_skills" => "args?: {}): Array<{ name: string; description: string }>",
                "read_skill" => "args: { name: string }): { name: string; content: string }",
                "ask_user" => "args: { question: string; options?: Array<{ label: string; description?: string; recommended?: boolean }> }): { code: string; question: string; message: string }",
                "read_session_history" => "args?: { scope?: 'conversation' | 'project'; view?: 'records' | 'index' | 'tree'; tree_id?: string; task_id?: string; match_offset?: number; query?: string; role?: string; node_id?: string; turn?: number; include_descendants?: boolean; request_id?: number; before_seq?: number; after_seq?: number; event_seq?: number; snapshot_seq?: number; snapshot_id?: number; new_snapshot?: boolean; audit_history_reads?: boolean; limit?: number; char_offset?: number; max_chars?: number; include_event?: boolean; include_context?: boolean; programs?: boolean; directory?: string; program?: string; start_line?: number; end_line?: number; output?: boolean }): unknown",
                "list_sessions" => "args?: { query?: string; workspace?: string; date?: string; since?: string; until?: string; limit?: number }): { sessions: Array<{ task_id: string; title: string; workspace: string; status: string; kind: 'chat' | 'code'; created_at: number; updated_at: number; message_count: number; image_count: number; file_count: number }>; total: number }",
                "read_asset" => "args: { asset_id?: string; seq?: number; char_offset?: number; max_chars?: number }): unknown",
                "snapshot" => "args: { asset_id: string }): unknown",
                "session_diagnostics" => "args?: { limit?: number; include_transport?: boolean; include_plugins?: boolean; include_all_tasks?: boolean }): { app_name: string; app_version: string; pid: number; listen_addr: string | null; port: number | null; base_url: string | null; mcp_listen_addr: string | null; mcp_port: number | null; launch_mode: string | null; isolated: boolean; uptime_secs: number; os: string; arch: string; task_id: string; turn: number; provider: string; model: string; endpoint_mode: string; paths: { exe_dir: string | null; resources_dir: string; state_root: string; logs_dir: string; state_db_exists: boolean; task_workspace: string | null }; proxy_env_names: string[]; task_status: string | null; recent_failures: Array<{ seq: number; time: number; kind: string; turn: number | null; tool: string | null; reason_kind: string | null; code: string | null; error: string }>; recent_transport: unknown[]; plugins: Array<{ id: string; title: string; origin: string; enabled: boolean; remote: boolean; mcp: boolean; tool_count: number }>; recent_failed_tasks?: Array<{ task_id: string; status: string; model: string; updated_at: number; last_error: string | null }> }",
                "pricing_list" => "args?: { provider?: string }): { active_provider: string; active_model: string; orchestrator_provider: string | null; orchestrator_model: string | null; unit: string; providers: Array<{ id: string; display_name: string; url: string; api_type: string; configured_count: number; total_models: number; models: Array<{ id: string; configured: boolean; cost: { input: number; output: number; cacheRead?: number; cacheWrite?: number; currency: 'USD' | 'CNY'; longContextThreshold?: number; longContextInputMultiplier?: number; longContextOutputMultiplier?: number; timeOfUse?: string; offPeakMultiplier?: number; source?: string; updatedAt?: string } | null }> }> }",
                "pricing_update" => "args: { provider?: string; currency?: 'USD' | 'CNY'; source?: string; models: Array<{ model_id: string; input?: number; output?: number; cache_read?: number; cache_write?: number; currency?: 'USD' | 'CNY'; long_context_threshold?: number; long_context_input_multiplier?: number; long_context_output_multiplier?: number; time_of_use?: 'deepseek-cn'; off_peak_multiplier?: number; source?: string; updated_at?: string; remove?: boolean; reasoning_efforts?: Array<'none' | 'low' | 'medium' | 'high' | 'xhigh' | 'max'>; default_effort?: 'none' | 'low' | 'medium' | 'high' | 'xhigh' | 'max' | null; context_window?: number; max_output_tokens?: number }> }): { ok: boolean; provider: string; updated: Array<{ model_id: string; cost?: Record<string, unknown>; reasoning_efforts?: string[]; default_effort?: string | null; context_window?: number; max_output_tokens?: number }>; removed: string[]; applied_immediately: boolean }",
                "verify_check" => "args?: { path?: string; ecosystem?: 'auto' | 'rust' | 'typescript' | 'go' | 'python'; target?: string; include_tests?: boolean; max_diagnostics?: number }): { ecosystem: string; command: string[]; ok: boolean; duration_ms: number; outcome: string; truncated: boolean; asset_id?: string; execution_error?: string; asset_error?: string; error_count: number; warning_count: number; diagnostics: Array<{ file: string | null; line: number | null; col: number | null; severity: string; code: string | null; message: string }> }",
                "verify_test" => "args?: { path?: string; ecosystem?: 'auto' | 'rust' | 'node' | 'go' | 'python'; filter?: string; timeout_secs?: number; max_failures?: number }): { ecosystem: string; command: string[]; ok: boolean; duration_ms: number; outcome: string; truncated: boolean; asset_id?: string; execution_error?: string; asset_error?: string; passed: number; failed: number; skipped: number; failures: Array<{ name: string; file?: string; line?: number; message: string }> }",
                "plan_set" => "args: { steps: Array<{ id: string; title: string; status: 'pending' | 'in_progress' | 'done' | 'blocked'; note?: string; parent_id?: string }>; facts?: string[]; complete_children?: boolean }): { steps: Array<{ id: string; title: string; status: 'pending' | 'in_progress' | 'done' | 'blocked'; note?: string; parent_id?: string }>; pinned_facts?: string[]; completed: number; total: number }",
                "plan_update" => "args: { id: string; status: 'pending' | 'in_progress' | 'done' | 'blocked'; note?: string; pin_facts?: string[]; complete_children?: boolean }): { step: { id: string; title: string; status: 'pending' | 'in_progress' | 'done' | 'blocked'; note?: string; parent_id?: string }; pinned_facts?: string[]; completed: number; total: number }",
                "plan_add_substeps" => "args: { parent_id: string; steps: Array<{ id: string; title: string; status: 'pending' | 'in_progress' | 'done' | 'blocked'; note?: string; parent_id?: string }> }): { steps: Array<{ id: string; title: string; status: 'pending' | 'in_progress' | 'done' | 'blocked'; note?: string; parent_id?: string }>; added: number; completed: number; total: number }",
                "http_probe" => "args: { url: string; timeout_ms?: number; reason?: string }): { reachable: boolean; http_status: number | null; check_passed: boolean; elapsed_ms: number; reused?: boolean }",
                "http_request" => "args: { url: string; method?: 'GET' | 'HEAD' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'; headers?: Record<string, string>; body?: string | Record<string, unknown> | unknown[]; timeout_ms?: number; max_bytes?: number; follow_redirects?: boolean }): { url: string; method: string; status: number; ok: boolean; elapsed_ms: number; headers: Record<string, string>; content_type?: string; body: string; json?: unknown; truncated: boolean; bytes: number }",
                "exec_command" => "args: { cmd: string; workdir?: string; yield_time_ms?: number; max_output_tokens?: number; stdin?: boolean }): { exit_code: number | null; running: boolean; session_id?: string; stdout: string; stderr: string }",
                "write_stdin" => "args: { session_id: string; chars?: string; yield_time_ms?: number; max_output_tokens?: number; stream?: 'stdout' | 'stderr'; char_offset?: number }): { exit_code: number | null; running: boolean; session_id?: string; stdout: string; stderr: string; output?: string; next_char_offset?: number | null; total_chars?: number }",
                "kill_session" => "args: { session_id: string }): { exit_code: number | null; running: boolean; session_id?: string }",
                "run_program" => "args: { program: 'cargo' | 'git' | 'node' | 'python'; args: string[]; project_path?: string; timeout_seconds?: number; max_output_bytes?: number }): unknown",
                "install_dependencies" => "args?: { project_path?: string; mode?: 'auto' | 'install' | 'ci'; background?: boolean; timeout_seconds?: number; max_chars?: number }): unknown",
                "run_project_script" => "args: { project_path?: string; script: string; args?: string[]; background?: boolean; timeout_seconds?: number; ready_url?: string; ready_port?: number; wait_seconds?: number; max_chars?: number }): unknown",
                "get_project_process" => "args?: { process_id?: string; project_path?: string; script?: string; after_seq?: number; max_chars?: number; ready_url?: string; ready_port?: number; wait_seconds?: number; force_refresh?: boolean; observation_purpose?: string }): unknown",
                "stop_project_process" => "args: { process_id: string; max_chars?: number }): unknown",
                "browser_open" => "args: { url: string; visible?: boolean; profile?: 'ephemeral' | 'persistent'; profile_name?: string; attach?: boolean; browser_connection?: BrowserConnection }): unknown",
                "browser_read" => "args?: { expect_text?: string; max_elements?: number; browser_connection?: BrowserConnection }): unknown",
                "browser_wait" => "args?: { selector?: string; text?: string; state?: 'visible' | 'exists' | 'hidden'; font_status?: 'loading' | 'loaded'; timeout_ms?: number; browser_connection?: BrowserConnection }): unknown",
                "browser_diagnostics" => "args?: { url_contains?: string; category?: 'all' | 'fetch' | 'xhr' | 'font' | 'resource'; browser_connection?: BrowserConnection }): unknown",
                "browser_click" => "args?: { text?: string; selector?: string; ref?: string; times?: number; browser_connection?: BrowserConnection }): unknown",
                "browser_press_key" => "args: { key: string; browser_connection?: BrowserConnection }): unknown",
                "browser_upload" => "args: { path: string; selector?: string; browser_connection?: BrowserConnection }): unknown",
                "browser_fill" => "args: { selector?: string; ref?: string; value: string; clear?: boolean; submit?: boolean; browser_connection?: BrowserConnection }): { selector?: string; ref?: string; length: number; url: string; browser_connection: BrowserConnection }",
                "browser_set_viewport" => "args: { width: number; height: number; device_scale_factor?: number; color_scheme?: 'light' | 'dark' | 'no-preference'; browser_connection?: BrowserConnection }): { width: number; height: number; color_scheme: string; browser_connection: BrowserConnection }",
                "browser_scroll" => "args: { selector?: string; x?: number; y?: number; block?: 'start' | 'center' | 'end'; browser_connection?: BrowserConnection }): { scroll_x: number; scroll_y: number; max_x: number; max_y: number; browser_connection: BrowserConnection }",
                "browser_screenshot" => "args?: { full_page?: boolean; selector?: string; ref?: string; padding?: number; browser_connection?: BrowserConnection }): { artifact_id: string; visual_artifact: Record<string, unknown>; selector?: string; ref?: string; clip?: { x: number; y: number; width: number; height: number; scale: number }; browser_connection: BrowserConnection }",
                "browser_hover" => "args: { ref?: string; selector?: string; browser_connection?: BrowserConnection }): unknown",
                "browser_network" => "args?: { filter?: string; min_status?: number; include_body?: boolean; limit?: number; browser_connection?: BrowserConnection }): unknown",
                "browser_tabs" => "args?: { browser_connection?: BrowserConnection }): unknown",
                "browser_switch_tab" => "args: { target_id: string; browser_connection?: BrowserConnection }): unknown",
                "browser_close" => "args?: { browser_connection?: BrowserConnection }): unknown",
                "view_image" => "args: { artifact_id?: string; artifact_ids?: string[]; original?: boolean; checked_goal?: string }): unknown",
                "read_attachment" => "args: { attachment_id: string; mode?: 'read' | 'outline' | 'search' | 'pictures'; query?: string; range?: string; char_offset?: number; max_chars?: number; page_index?: number; slide?: number; picture?: string; save_to?: string }): unknown",
                "register_image" => "args: { path: string }): { artifact_id: string; visual_artifact: Record<string, unknown>; path: string; width: number; height: number; source_width: number; source_height: number; normalization: Record<string, unknown> }",
                "generate_image" => "args: { prompt: string; model?: string; reference_paths?: string[]; reference_artifact_ids?: string[]; size?: string; quality?: 'low' | 'medium' | 'high' | 'auto'; background?: 'opaque' | 'transparent' | 'auto'; output_path?: string }): { artifact_id: string; visual_artifact: Record<string, unknown>; model: string; mode: 'generate' | 'edit'; size: string; width: number; height: number; bytes: number; output_path?: string; revised_prompt?: string }",
                _ => "args?: Record<string, unknown>): unknown",
            };
            if matches!(target.as_str(), "write_file" | "edit_file" | "replace_range" | "apply_edits") {
                out.push_str("  /** index_refresh is post-write feedback: syntax_error reports a saved file; syntax_skipped means no check ran. */\n");
            }
            if target == "apply_edits" {
                out.push_str("  /** atomic defaults to false (per-file atomicity). Set true for all-or-nothing batches. failed_files indices refer to the original request. */\n");
            }
            out.push_str(&format!("  function {method}({sig};\n"));
        }
        if library == "host" {
            out.push_str("  function context(): { task: string; turn: number; scope: string; readonly model: string; readonly provider: string; tools: string[]; app: { name: string; package_name: string; version: string; pid: number; listen_addr: string | null; port: number | null; base_url: string | null; agent_url: string | null; mcp_listen_addr: string | null; mcp_port: number | null; launch_mode: string | null; isolated: boolean; os: string; arch: string; workspace_root: string } };\n");
            out.push_str("  function tools(): { libraries: string[]; orchestration_libraries: Array<{ name: string; description: string; methods: string[] }> };\n");
            if super::libraries::allows_delegation(libraries) {
                out.push_str("  /** Run an isolated AI worker frame for a self-contained sub-task (parallelizable via `Promise.all` / `Promise.allSettled`); `context` fields are exposed as safe variables and via `context.<key>`. Optionally pick a configured `model` (and `provider`) and `reasoning_effort` from the catalog below. */\n  function delegate(task: string): Promise<unknown>;\n  function delegate(args: { name?: string; task: string; context?: Record<string, unknown>; provider?: string; model?: string; reasoning_effort?: 'none' | 'low' | 'medium' | 'high' | 'xhigh' | 'max' }): Promise<unknown>;\n");
            }
        }
        if !methods.is_empty() && library != "previous" && !methods.contains_key("promises") {
            out.push_str(&format!(
                "  /** Async Promise-returning versions of `{library}.*` methods for `Promise.all` concurrency. */\n  const promises: Record<string, (args?: Record<string, unknown>) => Promise<any>>;\n"
            ));
        }
        out.push_str("}\n");
    }
    if !libraries.contains_key("buf") {
        out.push_str(
            "declare namespace buf {\n\
             \x20 /** Turn-scoped named raw text buffers mounted via `run_js({ code, buffers })` (survive retries until turn end). */\n\
             \x20 function read(id: string): string;\n\
             \x20 function has(id: string): boolean;\n\
             \x20 function list(): string[];\n\
             \x20 function info(id: string): { id: string; lines: number; bytes: number };\n\
             \x20 function slice(id: string, start_line?: number, end_line?: number): string;\n\
             \x20 function set(id: string, content: string): void;\n\
             \x20 function delete(id: string): boolean;\n\
             }\n",
        );
    }
    out
}

/// The default table of contents. List only libraries available in this frame.
pub fn directory(libraries: &Libraries) -> String {
    let process_purpose = if libraries
        .get("process")
        .is_some_and(|m| m.contains_key("exec_command"))
    {
        "Run project builds, tests, and CLI diagnostics under session permissions. For file, Git, database, and remote access use io.*, git.*, db.*, and ssh.*."
    } else {
        "Inspect Agent-managed project processes."
    };
    let sections: &[(&str, &[(&str, &str)])] = &[
        ("Read and navigate code", &[
            ("io", "List files, search text, read small files, tail line ranges, or stream large files chunk by chunk. Use for raw source and workspace paths."),
            #[cfg(feature = "experimental-smart-search")]
            ("smart_search", "Fast pure-CPU Chinese/English semantic code locator (`smart_search.locate`) with continual EWC post-training (`smart_search.feedback`, `smart_search.learn`, `smart_search.train_from_blueprint`, `smart_search.status`). Prefer `smart_search.locate` BEFORE blind text grep when locating features/bugs, and feed confirmed hits/lessons back via `smart_search.feedback` or `smart_search.train_from_blueprint`; discover full schemas on demand with `host.contracts({ libraries: [\"smart_search\"] })`."),
        ]),
        ("Inspect repository history", &[
            ("git", "Read bounded structured status, diffs, and commit history without shell parsing."),
            ("sys", "Read-only cross-platform disk, executable, TCP listener, and process probes, plus QuickAgent self-identity & host status (`sys.host_status`); process results never include command lines."),
        ]),
        ("Run and inspect applications", &[
            ("process", process_purpose),
            ("ssh", "Connect to saved remote servers, register new SSH profiles (`ssh.add_server`), run remote commands (`ssh.exec`), edit/transfer files via SFTP (`ssh.edit_file`, `ssh.read_file`, `ssh.write_file`, `ssh.upload`, `ssh.download`), and tail remote logs; discover full schemas on demand with `host.contracts({ libraries: [\"ssh\"] })`."),
            ("db", "Connect to saved or new SQLite/MySQL/PostgreSQL databases (`db.list_connections`, `db.save_connection`), inspect schemas/DDL (`db.inspect_schema`), run parameterized read-only queries (`db.query`), explain plans (`db.explain`), prefer structured Studio actions and human-reviewed drafts (`db.studio_action`) before SQL writes (`db.execute`), import/export `.xlsx`, highlight/select whole columns, rows, or cells in Database Studio (`db.focus_view`), and render interactive Blueprint-style schema-drift / dirty-data causal diagnosis graphs with human-checked draft patches (`db.present_diagnosis`); discover full schemas on demand with `host.contracts({ libraries: [\"db\"] })`."),
            ("http", "Probe HTTP endpoints."),
            ("browser", "Open, inspect, and interact with browser pages."),
            ("headless_ui", "Drive any desktop UI app implementing the `--headless-repl` JSONL protocol offscreen without spawning GUI windows (`headless_ui.open`, `headless_ui.act`, `headless_ui.screenshot`, `headless_ui.dump_tree`, `headless_ui.find_text`, `headless_ui.presets`, `headless_ui.close`); discover full schemas on demand with `host.contracts({ libraries: [\"headless_ui\"] })`."),
            ("desktop", "Inspect and operate the local desktop; discover contracts on demand."),
            ("web", "Search the web and fetch remote pages; discover contracts on demand."),
            ("blueprint", "Project architecture & relational memory (.quickagent/blueprint): open live class/property/method-chain handles (`const bp = blueprint.open({})`, `bp.find(keyword)`, `bp.chains()`), trace cross-layer impact/invariants, manage shortest-path playbooks, and verify sync against git diff; discover full schemas on demand with `host.contracts({ libraries: [\"blueprint\"] })`."),
            ("code_index", "Query indexed code symbols and call graphs; discover contracts on demand."),
            ("vision", "View and analyze images."),
        ]),
        ("Documents and office workflows", &[
            ("excel", "Inspect, read, edit, format, search, create `.xlsx` spreadsheets, and highlight/select whole columns, rows, cells, or ranges in Excel Studio (`excel.focus_view`); discover full schemas on demand with `host.contracts({ libraries: [\"excel\"] })`."),
            ("word", "Inspect outlines, read, edit, replace, and create `.docx` documents; discover full schemas on demand with `host.contracts({ libraries: [\"word\"] })`."),
            ("pdf", "Inspect, read, search, merge, split, annotate, and render PDF pages; discover full schemas on demand with `host.contracts({ libraries: [\"pdf\"] })`."),
            ("ppt", "Design slides using SVG (`ppt.compose_svg`, compiling 1280x720 SVG directly into native editable `.pptx` shapes/text + high-DPI vector graphics with live PPT Studio canvas sync) or surgically inspect/edit/table/theme/focus existing `.pptx` decks; discover full schemas on demand with `host.contracts({ libraries: [\"ppt\"] })`."),
            ("daily_report", "Read/update daily-report guides, inspect today's activity, list past reports, and prepare or submit drafts; discover full schemas on demand with `host.contracts({ libraries: [\"daily_report\"] })`."),
        ]),
        ("Conversation and saved material", &[
            ("host", "Inspect library/tool contracts, search methods, read language guide, load skills, or ask the user."),
            ("attachments", "Read user attachments."),
            ("session", "Read conversation history, saved flows, and saved tool results."),
            ("pricing", "Inspect configured provider models and persist verified per-1M-token API billing rates and model capabilities such as reasoning_efforts/context_window/max_output_tokens (`pricing.list`, `pricing.update`)."),
            ("previous", "Resume a previous program that was paused."),
        ]),
    ];
    let mut result = String::from(
        "Library documentation by task. Use read_tool_contracts with a library name and overview:true to browse its methods. Pass only qualified method names for exact signatures and return fields.\n",
    );
    let mut listed = BTreeSet::new();
    for (title, entries) in sections {
        let entries = entries.iter().filter(|(name, _)| libraries.contains_key(*name)).collect::<Vec<_>>();
        if entries.is_empty() {
            continue;
        }
        result.push_str(&format!("\n{title}\n"));
        for (name, purpose) in entries {
            listed.insert(*name);
            result.push_str(&format!("- {name} — {purpose}\n"));
        }
    }
    let extra_plugins = libraries
        .iter()
        .filter(|(name, methods)| {
            !methods.is_empty() && !name.starts_with("mcp_") && !listed.contains(name.as_str())
        })
        .collect::<Vec<_>>();
    if !extra_plugins.is_empty() {
        result.push_str("\nInstalled plugin libraries\n");
        for (name, methods) in extra_plugins {
            let sample = methods.keys().take(6).map(String::as_str).collect::<Vec<_>>();
            let suffix = if methods.len() > sample.len() { ", ..." } else { "" };
            result.push_str(&format!(
                "- {name} — Plugin library ({} methods: {}{suffix}); discover full schemas on demand with `host.contracts({{ libraries: [\"{name}\"] }})`.\n",
                methods.len(),
                sample.join(", ")
            ));
        }
    }
    result
}

/// Short signatures for common source operations and shell sessions.
#[cfg(test)]
pub fn core_methods(libraries: &Libraries, definitions: &[Value]) -> String {
    let definitions = definitions.iter().filter_map(|d| {
        let function = &d["function"];
        Some((function["name"].as_str()?, function))
    }).collect::<BTreeMap<_, _>>();
    let mut rows = String::new();
    for (library, methods) in libraries {
        for (method, target) in methods {
            let (inputs, outputs, purpose): (&[&str], &[&str], &str) = match target.as_str() {
                "list_dir" => (
                    &["path", "recursive", "max_depth", "glob", "exclude", "kind", "modified_after", "modified_before", "sort_by", "max_entries"],
                    &["entries", "truncated"],
                    "Find and sort files, inspect layout, or stat a single file path (glob/exclude support | pipes); entries include path, kind, size_bytes, modified_at, modified_ms.",
                ),
                "read_file" => (
                    &["path", "max_bytes", "max_chars"],
                    &["content", "complete", "bytes", "total_lines"],
                    "Read a UTF-8 file. max_bytes is a file-size admission limit (default 1 MiB, hard maximum 16 MiB): files larger than it are rejected, never prefix-truncated. To limit returned text, use max_chars and normally omit max_bytes; max_chars does not bypass the admission limit. For larger files, use read_lines or read_chunk.",
                ),
                "read_file_lines" => (
                    &["path", "start_line", "end_line", "max_chars"],
                    &["content", "lines", "complete", "total_lines", "next_start_line", "next_column"],
                    "Read inclusive lines (positive 1-based, or negative from EOF e.g. start_line:-80, end_line:-1 for tail; streams files >16 MiB).",
                ),
                "read_file_chunk" => (
                    &["path", "byte_offset", "start_line", "max_bytes", "max_lines"],
                    &["content", "lines", "eof", "bytes", "file_bytes", "next_byte_offset", "next_line"],
                    "Stream a large file in bounded chunks from byte_offset; iterate until eof, summarize per chunk, and discard raw chunk text.",
                ),
                "search_text" => (
                    &["query", "path", "regex", "output_mode", "glob", "exclude", "context_lines", "max_matches", "max_matches_per_file"],
                    &["matches", "files", "counts", "truncated"],
                    "Find text or patterns (glob/exclude support | pipes; output capped at ~48 KiB inline budget); list matching files or count them.",
                ),
                "git_status" => (
                    &["repo", "paths", "include_untracked", "max_entries"],
                    &["head", "branch", "clean", "staged", "modified", "untracked", "total_entries", "truncated"],
                    "Read bounded structured working-tree status; use paths to scope a large repository.",
                ),
                "git_diff" => (
                    &["repo", "rev_range", "staged", "paths", "stat_only", "check", "unified", "max_lines", "max_chars"],
                    &["diff", "files", "truncated", "stat_only"],
                    "Read a bounded diff; start with stat_only and request a limited patch preview when needed.",
                ),
                "git_log" => (
                    &["repo", "limit", "paths", "rev"],
                    &["commits", "truncated"],
                    "Read a bounded structured commit history.",
                ),
                "exec_command" => (&["cmd", "workdir", "yield_time_ms", "max_output_tokens", "stdin"],
                    &["session_id", "running", "exit_code", "stdout", "stderr", "duration_ms", "encoding", "truncated"],
                    "Program/module code: run a platform-shell command; output enters JS heap, not AI context."),
                "write_stdin" => (&["session_id", "chars", "yield_time_ms", "max_output_tokens", "stream", "char_offset"],
                    &["session_id", "running", "exit_code", "stdout", "stderr", "output", "next_char_offset"],
                    "Program/module code: poll with empty chars, page full saved output, or send chars to a command started with stdin:true."),
                "kill_session" => (&["session_id"], &["session_id", "running", "exit_code", "stdout", "stderr"],
                    "Program/module code: stop this process tree; settle change_interval after its last shell exits."),
                _ => continue,
            };
            let Some(definition) = definitions.get(target.as_str()) else { continue };
            let parameters = &definition["parameters"];
            let args = inputs.iter().filter(|name| parameters["properties"].get(**name).is_some())
                .map(|name| {
                    let required = parameters["required"].as_array()
                        .is_some_and(|keys| keys.iter().any(|key| key.as_str() == Some(*name)));
                    format!("{name}{}", if required { "" } else { "?" })
                }).collect::<Vec<_>>().join(", ");
            let returns = outputs.iter().copied().filter(|name| definition["outputSchema"]["properties"].get(*name).is_some())
                .collect::<Vec<_>>().join(", ");
            let returns = if returns.is_empty() { "unknown".to_owned() } else { format!("{{{returns}}}") };
            rows.push_str(&format!("- {library}.{method}({{{args}}}) → {returns}. {purpose}\n"));
        }
    }
    if rows.is_empty() {
        return rows;
    }
    format!("\nCommon source and shell methods\nKey fields only. Search for a name or literal in a focused path, then read the relevant lines. Get optional fields and exact types with read_tool_contracts.\n{rows}")
}

/// A selected library's method names and guidance. Exact signatures are fetched separately.
pub fn overview(libraries: &Libraries, definitions: &[Value]) -> String {
    let descriptions = definitions
        .iter()
        .filter_map(|d| {
            Some((
                d["function"]["name"].as_str()?,
                d["function"]["description"].as_str().unwrap_or(""),
            ))
        })
        .collect::<BTreeMap<_, _>>();
    let mut result = String::from(
        "Library methods by purpose. Use read_tool_contracts with only methods:[\"library.method\"] to get exact inputs and returns.\n",
    );
    for (library, methods) in libraries {
        result.push_str(&format!("\n{library}\n"));
        for (method, target) in methods {
            let description = descriptions.get(target.as_str()).copied().unwrap_or("");
            let summary = description.split(['.', '。', '\n']).next().unwrap_or("");
            let summary = text(&summary.chars().take(140).collect::<String>());
            result.push_str(&format!("- {library}.{method}"));
            if !summary.is_empty() {
                result.push_str(&format!(" — {summary}"));
            }
            result.push('\n');
        }
        if library == "io" && methods.contains_key("read_lines") {
            result.push_str("When a file and line range are known, start at that line with io.read_lines. A preceding full-file read is unnecessary.\n");
        }
    }
    result
}


pub fn selected(libraries: &Libraries, args: &Value) -> anyhow::Result<Libraries> {
    use anyhow::{Context, ensure};
    let mut result = Libraries::new();
    ensure!(
        args.as_object()
            .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "libraries" | "methods" | "overview"))),
        "expected libraries and/or methods, with optional overview"
    );
    ensure!(
        args.get("libraries").is_none_or(Value::is_array)
            && args.get("methods").is_none_or(Value::is_array),
        "libraries and methods must be arrays"
    );
    ensure!(args.get("overview").is_none_or(Value::is_boolean), "overview must be a boolean");
    let groups = args.get("libraries").and_then(Value::as_array);
    let methods = args.get("methods").and_then(Value::as_array);
    ensure!(
        groups.is_some_and(|x| !x.is_empty()) || methods.is_some_and(|x| !x.is_empty()),
        "select at least one library or qualified method"
    );
    for group in groups.into_iter().flatten() {
        let name = group.as_str().context("library name must be a string")?;
        let items = libraries
            .get(name)
            .with_context(|| format!("unknown or unavailable library {name}"))?;
        result
            .entry(name.into())
            .or_insert_with(BTreeMap::new)
            .extend(items.clone());
    }
    for method in methods.into_iter().flatten() {
        let name = method.as_str().context("method name must be a string")?;
        let (group, item) = name
            .split_once('.')
            .context("use a qualified method such as io.read")?;
        let target = libraries::target(libraries, name)
            .with_context(|| format!("unknown or unavailable method {name}"))?;
        result
            .entry(group.into())
            .or_insert_with(BTreeMap::new)
            .insert(item.into(), target.into());
    }
    Ok(result)
}


/// Retired transport name, still recognized in saved histories.
pub const CALL: &str = "invoke_library";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::agent_program::{Runtime, State, runtime::ActionKind};

    fn shell_example(receipt: Value) -> State {
        let source = include_str!("../../../skills/task-program/examples/shell-in-module-implementation.js");
        let program = crate::runtime::agent_program::compile_body(source, "inspectPackage").unwrap();
        let mut runtime = Runtime::task_program(program, "inspectPackage", vec![json!(".")]).unwrap();
        let State::Action(action) = runtime.next() else { panic!("expected shell command") };
        assert!(matches!(action.kind, ActionKind::Tool { ref name, ref args }
            if name == "exec_command" && args["workdir"] == "."));
        let running = receipt["running"] == true;
        runtime.resume(receipt, false).unwrap();
        if running {
            let State::Action(action) = runtime.next() else { panic!("expected own-session cleanup") };
            assert!(matches!(action.kind, ActionKind::Tool { ref name, ref args }
                if name == "kill_session" && args["session_id"] == "own-session"));
            runtime.resume(json!({"running":false}), false).unwrap();
        }
        runtime.next()
    }

    #[test]
    fn shell_in_module_example_main_declares_the_module_and_matches_the_skill() {
        let source = include_str!("../../../skills/task-program/examples/shell-in-module.js");
        let program = crate::runtime::agent_program::compile(source).unwrap();
        assert!(program.functions["inspectPackage"].virtual_task);
        let mut runtime = Runtime::new(program, crate::runtime::agent_program::ENTRY, vec![]).unwrap();
        let State::Action(action) = runtime.next() else { panic!("expected module invocation") };
        assert!(matches!(action.kind, ActionKind::Call { ref name, ref args, .. }
            if name == "inspectPackage" && args == &vec![json!(".")]));
        let skill = include_str!("../../../skills/task-program/SKILL.md").replace("\r\n", "\n");
        assert!(skill.contains(source.replace("\r\n", "\n").trim()));
    }

    #[test]
    fn shell_in_module_example_parses_complete_json_and_returns_a_small_value() {
        let scripts = (0..20).map(|i| (format!("script-{i}"), json!("not returned")))
            .collect::<serde_json::Map<_, _>>();
        let manifest = json!({"name":"actual-package","scripts":scripts,"large_field":"x".repeat(100_000)});
        let state = shell_example(json!({"running":false,"exit_code":0,"truncated":false,
            "stdout":manifest.to_string(),"stderr":""}));
        let State::Returned(summary) = state else { panic!("{state:?}") };
        assert_eq!(summary["name"], "actual-package");
        assert_eq!(summary["scriptCount"], 20);
        assert_eq!(summary["scriptNames"].as_array().unwrap().len(), 20);
        assert!(summary.to_string().len() < 1000);
    }

    #[test]
    #[cfg(not(feature="vm-measurements"))]
    fn shell_library_contracts_expose_fixed_returns_instead_of_unknown() {
        let declarations = static_library_header(&libraries::builtin());
        assert!(!declarations.contains("run_readonly"));
        assert!(!libraries::builtin()["process"].contains_key("run_readonly"));
        let root = std::env::temp_dir();
        let workspace = crate::tools::Workspace::new(root).unwrap();
        let definitions = crate::server::agent_service::local_tools(&workspace,None,false);
        let catalog = libraries::catalog(&definitions,&json!([]));
        for name in ["exec_command","write_stdin","kill_session"] {
            let selected = selected(&catalog,&json!({"methods":[format!("process.{name}")]})).unwrap();
            let text = headers(&selected,&definitions);
            assert!(text.contains("stdout:") && text.contains("stderr:") && text.contains("running:") && text.contains("exit_code:"),"{text}");
            let definition = definitions.iter().find(|tool| tool["function"]["name"] == name).unwrap();
            let returns = &definition["function"]["outputSchema"]["properties"];
            assert_eq!(returns["stdout"]["type"],"string");
            assert_eq!(returns["running"]["type"],"boolean");
            assert_eq!(returns["exit_code"]["type"],json!(["integer","null"]));
            let short = core_methods(&selected,&definitions);
            assert!(short.contains("stdout") && short.contains("exit_code") && !short.contains("→ unknown"),"{short}");
        }
    }

    #[test]
    fn shell_in_module_example_rejects_failure_before_json_parse() {
        for code in [1,9] {
            let state = shell_example(json!({"running":false,"exit_code":code,"truncated":false,
                "stdout":"not JSON","stderr":"actual diagnostic"}));
            let State::Failed(error) = state else { panic!("{state:?}") };
            assert!(error["message"].as_str().unwrap().contains("exit_code"), "{error}");
        }
        assert!(matches!(shell_example(json!({"running":false,"exit_code":0,"truncated":false,
            "stdout":"not JSON","stderr":""})), State::Failed(_)));
    }

    #[test]
    fn shell_in_module_example_stops_its_session_instead_of_parsing_unfinished_output() {
        let state = shell_example(json!({"running":true,"session_id":"own-session","exit_code":null,
            "truncated":false,"stdout":"not JSON","stderr":""}));
        let State::Failed(error) = state else { panic!("{state:?}") };
        assert!(error["message"].as_str().unwrap().contains("still running"));
    }

    fn parse(source: &str) {
        use swc_common::{FileName, SourceMap, sync::Lrc};
        use swc_ecma_parser::{Parser, StringInput, Syntax, TsSyntax, lexer::Lexer};
        let map: Lrc<SourceMap> = Default::default();
        let file = map.new_source_file(
            FileName::Custom("tools.d.ts".into()).into(),
            source.to_owned(),
        );
        let lexer = Lexer::new(
            Syntax::Typescript(TsSyntax {
                dts: true,
                ..Default::default()
            }),
            Default::default(),
            StringInput::from(&*file),
            None,
        );
        let mut parser = Parser::new_from(lexer);
        parser
            .parse_typescript_module()
            .unwrap_or_else(|e| panic!("invalid declaration {e:?}: {source}"));
        assert!(parser.take_errors().is_empty(), "{source}");
    }
    #[test]
    fn signatures_preserve_json_constraints_refs_and_actual_returns() {
        let definition = json!({"function":{"name":"read_file","description":"Read a file */ safely.\nReturn actual data.",
            "parameters":{"type":"object","required":["path"],"additionalProperties":false,"$defs":{"Mode":{"enum":["text","binary"]}},"properties":{
                "path":{"type":"string","minLength":1,"pattern":"^[a-z]"},"limit":{"type":"integer","minimum":1,"maximum":50},
                "mode":{"$ref":"#/$defs/Mode"},"value":{"anyOf":[{"type":"null"},{"type":"boolean"}]}}},
            "outputSchema":{"type":"object","required":["content"],"properties":{"content":{"type":"string"}}}}});
        let libs = libraries::catalog(&[definition.clone()], &json!([]));
        let declarations = headers(&libs, &[definition]);
        for expected in [
            "declare namespace io",
            "function read(args:",
            "path:",
            "limit?:",
            "integer",
            "minimum=1",
            "maximum=50",
            "minLength=1",
            "pattern=",
            "no extra properties",
            "\"text\" | \"binary\"",
            "content:",
            "* /",
            "Return actual data.",
        ] {
            assert!(
                declarations.contains(expected),
                "{expected}: {declarations}"
            );
        }
        assert!(!declarations.contains("read_file"));
        parse(&declarations);
    }
    #[test]
    fn missing_return_contract_is_unknown_and_headers_are_stable() {
        let defs = [
            json!({"function":{"name":"read_file","parameters":{"type":"object","properties":{"odd-key":{"type":["string","null"]}}}}}),
        ];
        let libs = libraries::catalog(&defs, &json!([]));
        let declarations = headers(&libs, &defs);
        assert!(declarations.contains("): unknown;"));
        assert!(declarations.contains("\"odd-key\"?:"));
        assert_eq!(declarations, headers(&libs, &defs));
        parse(&declarations);
    }
    #[test]
    fn recursive_unresolved_and_composite_schemas_remain_explicit() {
        let schema = json!({"type":"object","properties":{"next":{"$ref":"#"},"external":{"$ref":"https://example.invalid/schema"},"tuple":{"type":"array","prefixItems":[{"type":"integer"},{"type":"boolean"}],"minItems":1,"items":false},"dictionary":{"type":"object","additionalProperties":{"type":["integer","null"],"minimum":0}},"union":{"oneOf":[{"const":"x"},{"type":"number"}]}}});
        let value = schema_type(&schema);
        assert!(value.contains("$ref=#"));
        assert!(value.contains("$ref=https://example.invalid/schema"));
        assert!(value.contains("exactly one schema must match"));
        assert!(value.contains("additional keys"));
        parse(&format!(
            "declare namespace sample {{ function run(args:{value}):unknown; }}"
        ));
    }
    #[test]
    fn compact_index_and_selected_contracts_expose_only_available_tools() {
        let defs = [
            json!({"function":{"name":"read_file","description":"Read a file","parameters":{"type":"object","required":["path"],"properties":{"path":{"type":"string"}}}}}),
            json!({"function":{"name":"write_file","description":"Write a file","parameters":{"type":"object","required":["content"],"properties":{"content":{"type":"string"}}}}}),
        ];
        let libs = libraries::catalog(&defs, &json!([]));
        let directory = directory(&libs);
        assert!(directory.contains("Read and navigate code\n- io"));
        assert!(!directory.contains("- code_rust"));
        assert!(!directory.contains("io.read"));
        let listed = selected(&libs, &json!({"libraries":["io"],"overview":true})).unwrap();
        let page = overview(&listed, &defs);
        assert!(page.contains("io.read — Read a file"));
        assert!(page.contains("io.write — Write a file"));
        assert!(!page.contains("path:"));
        let readonly_defs = &defs[..1];
        let readonly = libraries::catalog(readonly_defs, &json!([]));
        assert!(!overview(&readonly, readonly_defs).contains("io.write"));
        let chosen = selected(&libs, &json!({"methods":["io.read"]})).unwrap();
        let signature = headers(&chosen, &defs);
        assert!(signature.contains("path:"));
        assert!(!signature.contains("function write("));
        assert!(selected(&libs, &json!({"methods":["io.missing"]})).is_err());
        assert!(selected(&libs, &json!({"libraries":["missing"]})).is_err());
        assert!(selected(&libs, &json!({"libraries":["io"],"overview":"yes"})).is_err());
        assert!(selected(&libs, &json!({})).is_err());
    }
    /// 2026-11-11: authors read "max 60000" in io.read's contract and wrote
    /// paging loops, though program code may read a whole file.
    #[test]
    fn program_declarations_state_the_whole_file_read() {
        let description = format!("Read a file. max_bytes is a file-size admission limit: oversized files are rejected, never prefix-truncated. To limit returned text, use max_chars and normally omit max_bytes. {} Reads are bounded.", crate::index::source_read::page_note(false));
        let defs = [json!({"function":{"name":"read_file","description":description,"parameters":{"type":"object","required":["path"],
            "properties":{"path":{"type":"string"},"max_chars":{"type":"integer","minimum":1000,"maximum":60000,"default":24000}}}}})];
        let libs = libraries::catalog(&defs, &json!([]));
        let chosen = selected(&libs, &json!({"methods":["io.read"]})).unwrap();
        let signature = headers(&chosen, &defs);
        assert!(signature.contains("whole file") && signature.contains("2000000"), "{signature}");
        assert!(!signature.contains("60000") && !signature.contains("24000"), "{signature}");
        assert!(signature.contains("file-size admission limit") && signature.contains("omit max_bytes"), "{signature}");
        assert!(signature.contains("Reads are bounded."), "the rest of the contract stays: {signature}");
    }
    #[test]
    fn original_contract_validator_preserves_local_references_and_constraints() {
        let schema = json!({"type":"object","$defs":{"Text":{"type":"string","minLength":1}},"properties":{"path":{"$ref":"#/$defs/Text"}},"required":["path"],"additionalProperties":false});
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert!(validator.is_valid(&json!({"path":"ok"})));
        assert!(!validator.is_valid(&json!({"path":""})));
        assert!(!validator.is_valid(&json!({"path":"ok","extra":1})));
        assert!(!validator.is_valid(&json!({})));
    }
    #[test]
    #[cfg(not(feature="vm-measurements"))]
    fn all_available_host_headers_are_valid_declarations_including_keyword_methods() {
        let root = crate::tools::Workspace::new(std::env::current_dir().unwrap()).unwrap();
        // Use the actual host definitions, not a hand-written signature sample.
        let definitions = crate::server::agent_service::local_tools(&root, None, false);
        let mut libs = libraries::catalog(&definitions, &json!([]));
        let mut definitions = definitions;
        definitions
            .push(json!({"function":{"name":"plugin__delete","parameters":{"type":"object"}}}));
        libs.insert(
            "plugin".into(),
            BTreeMap::from([("delete".into(), "plugin__delete".into())]),
        );
        let declarations = headers(&libs, &definitions);
        let compact = overview(&libs, &definitions);
        eprintln!(
            "host catalog sizes: full_declarations={} compact_index={} bytes",
            declarations.len(),
            compact.len()
        );
        assert!(compact.len() < declarations.len());
        parse(&declarations);
    }

    #[test]
    fn context_as_code_header_contains_host_without_json_schemas() {
        let libs = libraries::builtin();
        let header = static_library_header(&libs);
        assert!(header.contains("declare namespace host"));
        assert!(header.contains("function contracts"));
        assert!(header.contains("readonly model: string; readonly provider: string"));
        assert!(header.contains("function delegate(task: string): Promise<unknown>"));
        assert!(header.contains("context?: Record<string, unknown>"));
        assert!(header.contains("libraries?: string[]"));
        assert!(header.contains("library?: string"));
        assert!(header.contains("scope?: 'conversation' | 'project'"));
        assert!(header.contains("snapshot_seq?: number"));
        assert!(header.contains("stream?: 'stdout' | 'stderr'"));
        assert!(header.contains("MANDATORY exact-text edit rule"));
        assert!(header.contains("\"\"\"...\"\"\""));
        assert!(header.contains("query: string | RegExp"));
        assert!(header.contains("function generate_image"));
        assert!(header.contains("function register_image"));
        assert!(header.contains("function delete(args: { path: string; recursive?: boolean })"));
        assert!(header.contains("function rename(args: { path: string; to: string;"));
        assert!(header.contains("function mkdir(args?: { path: string; recursive?: boolean })"));
        assert!(header.contains("every io.* / git.* path is relative to the workspace root"));
        assert!(header.contains("reference_artifact_ids?: string[]"));
        let browser = static_library_header(&std::collections::BTreeMap::from([(
            "browser".to_owned(),
            std::collections::BTreeMap::from([("open".to_owned(), "browser_open".to_owned())]),
        )]));
        assert!(browser.contains("interface BrowserConnection"));
        assert!(browser.contains("browser_connection?: BrowserConnection"));
        assert!(!header.contains("read_file"));
        assert!(!header.contains("parameters"));
    }

    #[test]
    fn cross_platform_io_and_sys_libraries_have_static_contracts() {
        let libs=libraries::builtin();
        let header=static_library_header(&libs);
        assert!(header.contains("declare namespace io"));
        assert!(header.contains("function stat("));
        assert!(header.contains("function copy("));
        assert!(header.contains("declare namespace sys"));
        for method in ["disk_space","which","listening_ports","processes","host_status"] {
            assert!(header.contains(&format!("function {method}(")),"missing static sys.{method} signature");
        }
        assert!(header.contains("app: { name: string;"));
        let directory=directory(&libs);
        assert!(directory.contains("- sys — Read-only cross-platform disk, executable, TCP listener, and process probes"));
        assert!(directory.contains("sys.host_status"));
    }

    #[test]
    fn edit_declarations_advertise_line_preview() {
        let header = static_library_header(&libraries::builtin());
        assert!(header.contains("index_refresh: unknown; preview?: string"));
    }

    #[test]
    fn directory_exposes_bundled_and_custom_plugin_libraries() {
        let libs = BTreeMap::from([
            (
                "db".to_owned(),
                BTreeMap::from([
                    ("list_connections".to_owned(), "db__list_connections".to_owned()),
                    ("save_connection".to_owned(), "db__save_connection".to_owned()),
                    ("query".to_owned(), "db__query".to_owned()),
                ]),
            ),
            (
                "excel".to_owned(),
                BTreeMap::from([("inspect".to_owned(), "excel__inspect".to_owned())]),
            ),
            (
                "custom_crm".to_owned(),
                BTreeMap::from([
                    ("find_deal".to_owned(), "custom_crm__find_deal".to_owned()),
                    ("list_accounts".to_owned(), "custom_crm__list_accounts".to_owned()),
                ]),
            ),
        ]);
        let header = static_library_header(&libs);
        assert!(header.contains("- db — "), "db missing from header: {header}");
        assert!(header.contains("db.save_connection"), "db hint missing: {header}");
        assert!(header.contains("- excel — "), "excel missing from header: {header}");
        assert!(
            header.contains("- custom_crm — Plugin library (2 methods: find_deal, list_accounts)"),
            "dynamic plugin library missing from header: {header}"
        );
    }

    #[test]
    fn declarations_advertise_promises_for_builtin_and_lazy_libraries() {
        let header = static_library_header(&libraries::builtin());
        for ns in ["declare namespace io {", "declare namespace git {", "declare namespace http {", "declare namespace sys {"] {
            let start = header.find(ns).unwrap_or_else(|| panic!("missing {ns}"));
            let end = header[start..].find("\n}\n").unwrap() + start;
            assert!(
                header[start..end].contains("const promises:"),
                "{ns} should declare const promises:\n{}",
                &header[start..end]
            );
        }

        let lazy_libs = BTreeMap::from([(
            "ssh".to_owned(),
            BTreeMap::from([("read_file".to_owned(), "ssh__read_file".to_owned())]),
        )]);
        let defs = vec![json!({
            "function": {
                "name": "ssh__read_file",
                "description": "Read remote file.",
                "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}
            }
        })];
        let contract = headers(&lazy_libs, &defs);
        assert!(
            contract.contains("const promises: Record<string, (args?: Record<string, unknown>) => Promise<any>>;"),
            "lazy contract header should expose .promises:\n{contract}"
        );
    }
}

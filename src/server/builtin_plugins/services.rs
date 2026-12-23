//! Built-in plugins bridging the existing workspace capabilities into the
//! scoped runtime. The MCP implementations remain the single tool backend.

use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};

use anyhow::{Result, ensure};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    server::agent_service::AgentServiceState,
    server::ai_proxy::AiProxyConfig,
    server::plugin_runtime::{Plugin, PluginContext},
    tools::tool_registry::{CatalogKind, ToolRegistry},
    tools::Workspace,
};

#[derive(Default)]
pub struct LifecycleLog {
    entries: Mutex<VecDeque<Value>>,
}

impl LifecycleLog {
    fn push(&self, event: &str, data: &Value) {
        let mut entries = self.entries.lock().unwrap();
        entries.push_back(json!({"event":event,"data":data}));
        if entries.len() > 100 {
            entries.pop_front();
        }
    }
    pub fn snapshot(&self) -> Vec<Value> {
        self.entries.lock().unwrap().iter().cloned().collect()
    }
}

pub struct DiagnosticsPlugin;
impl Plugin for DiagnosticsPlugin {
    fn id(&self) -> &'static str {
        "diagnostics"
    }
    fn start(&self, context: &PluginContext<'_>) -> Result<()> {
        let log = Arc::new(LifecycleLog::default());
        context.provide("plugin-events", log.clone())?;
        let started = log.clone();
        context.on("plugin/started", move |data| {
            started.push("plugin/started", data)
        });
        context.on("plugin/stopped", move |data| {
            log.push("plugin/stopped", data)
        });
        Ok(())
    }
}

pub struct WorkspacePlugin(pub Arc<Workspace>);

impl Plugin for WorkspacePlugin {
    fn id(&self) -> &'static str {
        "workspace"
    }
    fn start(&self, context: &PluginContext<'_>) -> Result<()> {
        context.provide("workspace", self.0.clone())
    }
}

pub struct ModelSettings {
    pub path: PathBuf,
    pub config: Arc<tokio::sync::RwLock<AiProxyConfig>>,
}

pub struct ModelSettingsPlugin(pub Arc<ModelSettings>);

impl Plugin for ModelSettingsPlugin {
    fn id(&self) -> &'static str {
        "model-settings"
    }
    fn start(&self, context: &PluginContext<'_>) -> Result<()> {
        context.provide("model-settings", self.0.clone())
    }
}

pub type ToolHandler =
    Arc<dyn Fn(Arc<Workspace>, String, Value) -> BoxFuture<'static, Result<Value>> + Send + Sync>;

#[derive(Default)]
pub struct ToolCatalog {
    handlers: RwLock<BTreeMap<String, ToolHandler>>,
    pub packages: Arc<crate::server::skill_packages::Registry>,
}

impl ToolCatalog {
    pub fn register(&self, names: &[&str], handler: ToolHandler) -> Result<()> {
        let mut installed = self.handlers.write().unwrap();
        for name in names {
            ensure!(
                !installed.contains_key(*name),
                "tool {name} is already registered"
            );
        }
        installed.extend(
            names
                .iter()
                .map(|name| ((*name).to_owned(), handler.clone())),
        );
        Ok(())
    }

    pub fn unregister(&self, names: &[&str]) {
        let mut installed = self.handlers.write().unwrap();
        for name in names {
            installed.remove(*name);
        }
    }

    pub fn contains(&self, name: &str) -> bool {
        self.handlers.read().unwrap().contains_key(name)
    }

    pub async fn execute(
        &self,
        workspace: Arc<Workspace>,
        name: &str,
        args: Value,
    ) -> Result<Value> {
        let output = self.handler(name)?(workspace, name.to_owned(), args.clone()).await?;
        let owner = self.packages.tool_owner(name);
        forward_tool_ui_action_with_owner(owner.as_deref(), name, &args, &output);
        Ok(output)
    }

    pub(crate) fn handler(&self, name: &str) -> Result<ToolHandler> {
        self.handlers.read().unwrap().get(name).cloned()
            .ok_or_else(|| anyhow::anyhow!("tool {name} is not registered"))
    }
}

fn mcp_handler() -> ToolHandler {
    Arc::new(|workspace, name, mut args| {
        Box::pin(async move {
            crate::server::agent_service::inject_mcp_workspace_root(&workspace, &name, &mut args);
            let response =
                crate::server::mcp::call_tool(&workspace, json!({"name":name,"arguments":args})).await?;
            Ok(response
                .get("structuredContent")
                .cloned()
                .unwrap_or(response))
        })
    })
}

fn program_handler() -> ToolHandler {
    Arc::new(|workspace, _, args| {
        Box::pin(async move { crate::tools::program_execution::execute(&workspace, &args).await })
    })
}

/// Bridge UI-focus plugin tools (such as `db__focus_view`, `excel__focus_view`,
/// `word__focus_view`, `pdf__focus_view`, or `db__query` with `show_in_ui: true`)
/// onto the host's per-plugin `studio-actions` bus so external native Iced studios
/// react immediately just like a user clicking the interface.
pub(crate) fn forward_tool_ui_action(name: &str, args: &Value, output: &Value) {
    forward_tool_ui_action_with_owner(None, name, args, output);
}

pub(crate) fn forward_tool_ui_action_with_owner(
    owner_plugin_id: Option<&str>,
    name: &str,
    args: &Value,
    output: &Value,
) {
    if let Some(prefix) = name.strip_suffix("__focus_view")
        && !prefix.is_empty()
    {
        let plugin_id = owner_plugin_id
            .filter(|id| !id.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| prefix.replace('_', "-"));
        let mut params = args.clone();
        if let (Some(dst), Some(out_obj)) = (params.as_object_mut(), output.as_object()) {
            // Prefer canonical absolute paths resolved by the tool handler over raw relative
            // `args["path"]` (critical for `chat` sessions writing to `chat-assets/`).
            if let Some(resolved_path) = out_obj
                .get("abs_path")
                .or_else(|| out_obj.get("path"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                dst.insert("path".to_owned(), Value::String(resolved_path.to_owned()));
            }
            if dst
                .get("layer_id")
                .and_then(Value::as_str)
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
                && let Some(resolved_layer) = out_obj
                    .get("layer_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
            {
                dst.insert(
                    "layer_id".to_owned(),
                    Value::String(resolved_layer.to_owned()),
                );
            }
            for key in [
                "focus",
                "target",
                "resolved",
                "page",
                "row",
                "column",
                "range",
                "path",
                "sheet",
                "slide",
                "shape_index",
                "view_mode",
                "show_notes",
                "presenting",
                "block_id",
                "find_query",
                "search_query",
                "find_column",
                "find_value",
                "zoom_pct",
                "continuous_view",
                "show_text_drawer",
                "inspector_tab",
                "open_inspector",
                "layer_id",
                "tool",
                "zoom",
                "center",
                "focus_rect",
                "show_left_panel",
                "show_inspector",
                "message",
                "task_id",
            ] {
                if !dst.contains_key(key)
                    && let Some(v) = out_obj.get(key)
                {
                    dst.insert(key.to_owned(), v.clone());
                }
            }
        }
        crate::server::ai_proxy::push_studio_action(&plugin_id, "focus_view", params);
        return;
    }

    if let Some(word_op) = name.strip_prefix("word__")
        && matches!(
            word_op,
            "replace_block"
                | "insert_blocks"
                | "delete_blocks"
                | "update_table_cell"
                | "search_replace"
                | "create_docx"
                | "format_blocks"
                | "set_page_setup"
                | "modify_table"
                | "insert_image"
                | "apply_preset_style"
                | "manage_comments"
                | "insert_toc"
        )
    {
        if (word_op == "search_replace" && args["dry_run"].as_bool() == Some(true))
            || (word_op == "manage_comments" && args["action"].as_str() == Some("list"))
        {
            return;
        }
        let focus_block_id = output
            .get("block_id")
            .and_then(Value::as_str)
            .or_else(|| {
                output
                    .get("block_ids")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
            })
            .or_else(|| output.get("table_id").and_then(Value::as_str))
            .or_else(|| args.get("block_id").and_then(Value::as_str))
            .or_else(|| args.get("table_id").and_then(Value::as_str))
            .or_else(|| {
                args.get("block_ids")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
            });
        crate::server::ai_proxy::push_studio_action(
            "word",
            "document_updated",
            json!({
                "tool": name,
                "path": args.get("path").cloned().unwrap_or(Value::Null),
                "focus_block_id": focus_block_id,
                "created": word_op == "create_docx",
            }),
        );
        return;
    }

    if let Some(excel_op) = name.strip_prefix("excel__")
        && matches!(
            excel_op,
            "write_cells"
                | "format_range"
                | "manage_rows_cols"
                | "manage_sheets"
                | "create_xlsx"
                | "sort_range"
                | "search_replace"
                | "fill_down"
                | "auto_fit_columns"
        )
    {
        if excel_op == "search_replace" && args["dry_run"].as_bool() == Some(true) {
            return;
        }
        let first_cell_range = args
            .get("range")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                args.get("cells")
                    .and_then(Value::as_object)
                    .and_then(|map| {
                        let first = map.keys().next()?;
                        let last = map.keys().next_back()?;
                        if first == last {
                            Some(first.clone())
                        } else {
                            Some(format!("{first}:{last}"))
                        }
                    })
            });
        crate::server::ai_proxy::push_studio_action(
            "excel",
            "workbook_updated",
            json!({
                "tool": name,
                "path": args.get("path").cloned().unwrap_or(Value::Null),
                "sheet": args.get("sheet").cloned().unwrap_or(Value::Null),
                "range": first_cell_range,
                "created": excel_op == "create_xlsx",
            }),
        );
        return;
    }

    if let Some(pdf_op) = name.strip_prefix("pdf__")
        && matches!(
            pdf_op,
            "merge"
                | "split"
                | "modify_pages"
                | "add_annotations"
                | "watermark"
                | "add_page_numbers"
                | "edit_metadata"
        )
    {
        let out_path = output
            .get("output_path")
            .cloned()
            .or_else(|| args.get("output_path").cloned())
            .or_else(|| args.get("path").cloned())
            .unwrap_or(Value::Null);
        let created = matches!(pdf_op, "merge" | "split")
            || (args.get("output_path").and_then(Value::as_str).is_some()
                && args.get("output_path") != args.get("path"));
        crate::server::ai_proxy::push_studio_action(
            "pdf",
            "pdf_updated",
            json!({
                "tool": name,
                "path": args.get("path").cloned().unwrap_or(Value::Null),
                "output_path": out_path,
                "created": created,
            }),
        );
        return;
    }

    if let Some(ppt_op) = name.strip_prefix("ppt__")
        && matches!(
            ppt_op,
            "compose_svg"
                | "create_pptx"
                | "add_slide"
                | "manage_slides"
                | "add_shape"
                | "update_shape"
                | "insert_image"
                | "manage_table"
                | "apply_theme"
                | "search_replace"
        )
    {
        if ppt_op == "search_replace" && args["dry_run"].as_bool() == Some(true) {
            return;
        }
        let created = ppt_op == "create_pptx"
            || output.get("created").and_then(Value::as_bool) == Some(true);
        crate::server::ai_proxy::push_studio_action(
            "ppt",
            "deck_updated",
            json!({
                "tool": name,
                "path": args.get("path").cloned().unwrap_or(Value::Null),
                "slide": output.get("slide").cloned().or_else(|| args.get("slide").cloned()).unwrap_or(Value::Null),
                "shape_index": output.get("shape_index").cloned().or_else(|| args.get("shape_index").cloned()).unwrap_or(Value::Null),
                "created": created,
            }),
        );
        return;
    }

    if name == "design__coach_step" {
        let path_val = output
            .get("abs_path")
            .cloned()
            .or_else(|| output.get("path").cloned())
            .or_else(|| args.get("path").cloned())
            .unwrap_or(Value::Null);
        crate::server::ai_proxy::push_studio_action(
            "design",
            "coach_step",
            json!({
                "tool": name,
                "path": path_val,
                "task_id": output.get("task_id").cloned().unwrap_or(Value::Null),
                "action": output.get("action").cloned().or_else(|| args.get("action").cloned()).unwrap_or(Value::Null),
                "step_title": output.get("step_title").cloned().or_else(|| args.get("step_title").cloned()).unwrap_or(Value::Null),
                "instruction": output.get("instruction").cloned().or_else(|| args.get("instruction").cloned()).unwrap_or(Value::Null),
                "demo_layer_id": output.get("demo_layer_id").cloned().unwrap_or(Value::Null),
                "practice_layer_id": output.get("practice_layer_id").cloned().unwrap_or(Value::Null),
                "critique_layer_id": output.get("critique_layer_id").cloned().unwrap_or(Value::Null),
                "demo_layer_name": output.get("demo_layer_name").cloned().unwrap_or(Value::Null),
                "practice_layer_name": output.get("practice_layer_name").cloned().unwrap_or(Value::Null),
                "critique_layer_name": output.get("critique_layer_name").cloned().unwrap_or(Value::Null),
                "demo_opacity": output.get("demo_opacity").cloned().unwrap_or(Value::Null),
                "recommended_tool": output.get("recommended_tool").cloned().or_else(|| args.get("recommended_tool").cloned()).unwrap_or(Value::Null),
                "recommended_preset": output.get("recommended_preset").cloned().or_else(|| args.get("recommended_preset").cloned()).unwrap_or(Value::Null),
                "recommended_color": output.get("recommended_color").cloned().or_else(|| args.get("recommended_color").cloned()).unwrap_or(Value::Null),
                "recommended_radius": output.get("recommended_radius").cloned().or_else(|| args.get("recommended_radius").cloned()).unwrap_or(Value::Null),
            }),
        );
        return;
    }

    if let Some(design_op) = name.strip_prefix("design__")
        && matches!(
            design_op,
            "create_document"
                | "compose_svg"
                | "add_layer"
                | "update_layer"
                | "delete_layer"
                | "reorder_layer"
                | "align_layers"
                | "paint_stroke"
                | "paint_region"
                | "lift_tone"
                | "hatch_block"
                | "hatch_groups"
                | "sketch_guide"
                | "shadow_band"
                | "blend_tone"
                | "draw_structure"
                | "record_step"
                | "restore_checkpoint"
                | "render_3d_scene"
                | "model3d_init"
                | "model3d_add"
                | "model3d_modify"
                | "model3d_scene"
                | "import_image"
                | "crop_artboard"
                | "build_mask"
                | "extract_subject"
                | "inpaint_remove"
                | "clone_stamp"
                | "generative_fill"
                | "apply_lens_blur"
                | "adjust_photo"
                | "liquify"
                | "color_grade_pro"
                | "frequency_separation"
                | "perspective_warp"
                | "proto_add_screen"
                | "proto_link"
                | "proto_annotate"
                | "proto_theme_variant"
                | "attach_source_script"
                | "exec_batch"
        )
    {
        let created = design_op == "create_document"
            || output.get("created").and_then(Value::as_bool) == Some(true);
        let path_val = output
            .get("abs_path")
            .cloned()
            .or_else(|| output.get("path").cloned())
            .or_else(|| args.get("path").cloned())
            .unwrap_or(Value::Null);
        crate::server::ai_proxy::push_studio_action(
            "design",
            "doc_updated",
            json!({
                "tool": name,
                "path": path_val,
                "task_id": output.get("task_id").cloned().unwrap_or(Value::Null),
                "layer_id": output.get("layer_id").cloned().or_else(|| args.get("layer_id").cloned()).unwrap_or(Value::Null),
                "note": output.get("note").cloned().or_else(|| args.get("note").cloned()).unwrap_or(Value::Null),
                "created": created,
                "animated_strokes": output.get("animated_strokes").cloned().unwrap_or(Value::Null),
            }),
        );
        return;
    }

    if name == "db__studio_action" {
        if matches!(output["status"].as_str(), Some("navigation_requested" | "awaiting_confirmation")) {
            crate::server::ai_proxy::push_studio_action("db", "studio_action", json!({
                "connection_id":args["connection_id"], "sqlite_path":args["sqlite_path"],
                "schema":output["schema"], "table":output["table"], "intent":args["intent"],
                "workspace_root":output["workspace_root"], "review":output,
            }));
        }
        return;
    }
    if name == "db__present_diagnosis" {
        let mut params = args.clone();
        if let (Some(dst), Some(out_obj)) = (params.as_object_mut(), output.as_object()) {
            for key in [
                "connection_id",
                "sqlite_path",
                "title",
                "summary",
                "mode",
                "nodes",
                "edges",
                "proposals",
            ] {
                if !dst.contains_key(key)
                    && let Some(v) = out_obj.get(key)
                {
                    dst.insert(key.to_owned(), v.clone());
                }
            }
        }
        crate::server::ai_proxy::push_studio_action("db", "present_diagnosis", params);
        return;
    }

    if name == "db__query" && args["show_in_ui"].as_bool() == Some(true) {
        crate::server::ai_proxy::push_studio_action(
            "db",
            "show_query",
            json!({
                "connection_id": args.get("connection_id").cloned().unwrap_or(Value::Null),
                "sqlite_path": args.get("sqlite_path").cloned().unwrap_or(Value::Null),
                "sql": args.get("sql").cloned().unwrap_or(Value::Null),
                "result": output,
            }),
        );
    }
}

#[cfg(test)]
mod studio_action_bridge_tests {
    use super::*;

    #[test]
    fn focus_view_and_db_show_in_ui_forward_to_studio_action_bus() {
        let (base_db, _) = crate::server::ai_proxy::poll_studio_actions("db", 0);
        forward_tool_ui_action("db__studio_action", &json!({"table":"city", "connection_id":"demo", "intent":{"action":"structure"}}),
            &json!({"status":"navigation_requested","schema":"public","table":"city"}));
        let (base_db, studio) = crate::server::ai_proxy::poll_studio_actions("db", base_db);
        assert_eq!(studio[0]["action"], "studio_action");
        assert_eq!(studio[0]["params"]["schema"], "public");
        forward_tool_ui_action(
            "db__focus_view",
            &json!({ "table": "agent_tasks", "column": "status", "row": 3 }),
            &json!({ "ok": true }),
        );
        let (seq1, actions1) = crate::server::ai_proxy::poll_studio_actions("db", base_db);
        assert!(seq1 > base_db);
        assert_eq!(actions1.len(), 1);
        assert_eq!(actions1[0]["action"], "focus_view");
        assert_eq!(actions1[0]["params"]["table"], "agent_tasks");
        assert_eq!(actions1[0]["params"]["column"], "status");

        forward_tool_ui_action(
            "db__query",
            &json!({ "sql": "SELECT * FROM agent_tasks", "show_in_ui": true }),
            &json!({ "columns": ["id"], "rows": [["t1"]] }),
        );
        let (seq2, actions2) = crate::server::ai_proxy::poll_studio_actions("db", seq1);
        assert!(seq2 > seq1);
        assert_eq!(actions2.len(), 1);
        assert_eq!(actions2[0]["action"], "show_query");

        // Silent background queries (`show_in_ui` omitted/false) must NOT hijack the UI.
        forward_tool_ui_action(
            "db__query",
            &json!({ "sql": "SELECT COUNT(*) FROM agent_tasks" }),
            &json!({ "columns": ["cnt"], "rows": [[42]] }),
        );
        let (_, actions3) = crate::server::ai_proxy::poll_studio_actions("db", seq2);
        assert!(actions3.is_empty());

        forward_tool_ui_action(
            "db__present_diagnosis",
            &json!({
                "title": "sys_ppt_drafts 库-码体检",
                "mode": "hybrid",
                "nodes": [{"id": "drafts", "table": "sys_ppt_drafts", "health": "drifted"}]
            }),
            &json!({ "presented": true, "node_count": 1 }),
        );
        let (seq3, diag_actions) = crate::server::ai_proxy::poll_studio_actions("db", seq2);
        assert!(seq3 > seq2);
        assert_eq!(diag_actions.len(), 1);
        assert_eq!(diag_actions[0]["action"], "present_diagnosis");
        assert_eq!(diag_actions[0]["params"]["title"], "sys_ppt_drafts 库-码体检");

        let (base_xl, _) = crate::server::ai_proxy::poll_studio_actions("excel", 0);
        forward_tool_ui_action(
            "excel__focus_view",
            &json!({ "sheet": "Revenue", "range": "D4:H8" }),
            &json!({ "ok": true }),
        );
        let (_, xl_actions) = crate::server::ai_proxy::poll_studio_actions("excel", base_xl);
        assert_eq!(xl_actions.len(), 1);
        assert_eq!(xl_actions[0]["params"]["range"], "D4:H8");

        let (base_word, _) = crate::server::ai_proxy::poll_studio_actions("word", 0);
        forward_tool_ui_action(
            "word__format_blocks",
            &json!({ "path": "docs/spec.docx", "block_ids": ["p-2"], "line_spacing": 1.5 }),
            &json!({ "formatted": 1, "block_ids": ["p-2"] }),
        );
        let (wseq1, wacts1) = crate::server::ai_proxy::poll_studio_actions("word", base_word);
        assert!(wseq1 > base_word);
        assert_eq!(wacts1.len(), 1);
        assert_eq!(wacts1[0]["action"], "document_updated");
        assert_eq!(wacts1[0]["params"]["focus_block_id"], "p-2");

        // Dry-run search_replace must not trigger live reload
        forward_tool_ui_action(
            "word__search_replace",
            &json!({ "path": "docs/spec.docx", "query": "a", "replacement": "b", "dry_run": true }),
            &json!({ "matches": 2, "dry_run": true }),
        );
        let (_, wacts_dry) = crate::server::ai_proxy::poll_studio_actions("word", wseq1);
        assert!(wacts_dry.is_empty());

        forward_tool_ui_action(
            "word__focus_view",
            &json!({ "path": "docs/spec.docx", "block_id": "h-1", "find_query": "A4" }),
            &json!({ "ok": true }),
        );
        let (_, wacts2) = crate::server::ai_proxy::poll_studio_actions("word", wseq1);
        assert_eq!(wacts2.len(), 1);
        assert_eq!(wacts2[0]["action"], "focus_view");
        assert_eq!(wacts2[0]["params"]["block_id"], "h-1");

        let (base_xl2, _) = crate::server::ai_proxy::poll_studio_actions("excel", 0);
        forward_tool_ui_action(
            "excel__fill_down",
            &json!({ "path": "reports/q1.xlsx", "sheet": "Sales", "range": "D2:D8" }),
            &json!({ "filled": 6 }),
        );
        let (xseq1, xacts1) = crate::server::ai_proxy::poll_studio_actions("excel", base_xl2);
        assert_eq!(xacts1.len(), 1);
        assert_eq!(xacts1[0]["action"], "workbook_updated");
        assert_eq!(xacts1[0]["params"]["range"], "D2:D8");
        forward_tool_ui_action(
            "excel__search_replace",
            &json!({ "path": "reports/q1.xlsx", "query": "a", "replacement": "b", "dry_run": true }),
            &json!({ "matches": 2, "dry_run": true }),
        );
        let (_, xacts_dry) = crate::server::ai_proxy::poll_studio_actions("excel", xseq1);
        assert!(xacts_dry.is_empty());

        let (base_pdf, _) = crate::server::ai_proxy::poll_studio_actions("pdf", 0);
        forward_tool_ui_action(
            "pdf__watermark",
            &json!({ "path": "reports/audit.pdf", "text": "CONFIDENTIAL" }),
            &json!({ "output_path": "reports/audit.pdf", "pages_watermarked": 3 }),
        );
        let (pseq1, pacts1) = crate::server::ai_proxy::poll_studio_actions("pdf", base_pdf);
        assert_eq!(pacts1.len(), 1);
        assert_eq!(pacts1[0]["action"], "pdf_updated");
        assert_eq!(pacts1[0]["params"]["output_path"], "reports/audit.pdf");

        forward_tool_ui_action(
            "pdf__focus_view",
            &json!({ "path": "reports/audit.pdf", "page": 2, "search_query": "Security", "continuous_view": true }),
            &json!({ "ok": true, "inspector_tab": "search" }),
        );
        let (_, pacts2) = crate::server::ai_proxy::poll_studio_actions("pdf", pseq1);
        assert_eq!(pacts2.len(), 1);
        assert_eq!(pacts2[0]["action"], "focus_view");
        assert_eq!(pacts2[0]["params"]["page"], 2);
        assert_eq!(pacts2[0]["params"]["inspector_tab"], "search");

        let (base_ppt, _) = crate::server::ai_proxy::poll_studio_actions("ppt", 0);
        forward_tool_ui_action(
            "ppt__add_slide",
            &json!({ "path": "decks/roadmap.pptx", "layout": "two_column" }),
            &json!({ "path": "decks/roadmap.pptx", "slide": 5 }),
        );
        let (ppt_s1, ppt_a1) = crate::server::ai_proxy::poll_studio_actions("ppt", base_ppt);
        assert_eq!(ppt_a1.len(), 1);
        assert_eq!(ppt_a1[0]["action"], "deck_updated");
        assert_eq!(ppt_a1[0]["params"]["slide"], 5);

        forward_tool_ui_action(
            "ppt__search_replace",
            &json!({ "path": "decks/roadmap.pptx", "query": "Q3", "dry_run": true }),
            &json!({ "matches": 2, "dry_run": true }),
        );
        let (_, ppt_dry) = crate::server::ai_proxy::poll_studio_actions("ppt", ppt_s1);
        assert!(ppt_dry.is_empty());

        forward_tool_ui_action(
            "ppt__compose_svg",
            &json!({ "path": "decks/roadmap.pptx", "mode": "replace", "slide": 2 }),
            &json!({ "path": "decks/roadmap.pptx", "slide": 2, "created": false }),
        );
        let (ppt_s2, ppt_a_svg) = crate::server::ai_proxy::poll_studio_actions("ppt", ppt_s1);
        assert_eq!(ppt_a_svg.len(), 1);
        assert_eq!(ppt_a_svg[0]["action"], "deck_updated");
        assert_eq!(ppt_a_svg[0]["params"]["tool"], "ppt__compose_svg");
        assert_eq!(ppt_a_svg[0]["params"]["slide"], 2);

        forward_tool_ui_action(
            "ppt__focus_view",
            &json!({ "path": "decks/roadmap.pptx", "slide": 5, "shape_index": 2, "show_notes": true }),
            &json!({ "ok": true }),
        );
        let (_, ppt_a2) = crate::server::ai_proxy::poll_studio_actions("ppt", ppt_s2);
        assert_eq!(ppt_a2.len(), 1);
        assert_eq!(ppt_a2[0]["action"], "focus_view");
        assert_eq!(ppt_a2[0]["params"]["slide"], 5);
        assert_eq!(ppt_a2[0]["params"]["shape_index"], 2);
    }
}

pub struct ToolCatalogPlugin;

impl Plugin for ToolCatalogPlugin {
    fn id(&self) -> &'static str {
        "tools"
    }
    fn requires(&self) -> Vec<String> {
        ["workspace"].into_iter().map(str::to_owned).collect()
    }
    fn start(&self, context: &PluginContext<'_>) -> Result<()> {
        context.provide("tools", Arc::new(ToolCatalog::default()))?;
        context.mount(FileToolsPlugin)?;
        context.mount(crate::server::skill_packages::PackagesPlugin)?;
        context.mount(AgentTasksPlugin)?;
        Ok(())
    }
}

pub(crate) const FILE_TOOLS: &[&str] = &ToolRegistry::catalog_names::<
    { ToolRegistry::catalog_len(CatalogKind::File) },
>(CatalogKind::File);

fn register_tools(
    context: &PluginContext<'_>,
    names: &'static [&'static str],
    handler: ToolHandler,
) -> Result<()> {
    let catalog = context.require::<ToolCatalog>("tools")?;
    catalog.register(names, handler)?;
    context.effect(move || catalog.unregister(names));
    Ok(())
}

pub struct FileToolsPlugin;
impl Plugin for FileToolsPlugin {
    fn id(&self) -> &'static str {
        "file-tools"
    }
    fn requires(&self) -> Vec<String> {
        ["tools", "workspace"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
    fn start(&self, context: &PluginContext<'_>) -> Result<()> {
        register_tools(context, FILE_TOOLS, mcp_handler())?;
        register_tools(context, crate::tools::project_process::TOOLS, mcp_handler())?;
        register_tools(context, crate::tools::http_probe::TOOLS, mcp_handler())?;
        register_tools(context, crate::tools::program_execution::TOOLS, program_handler())?;
        register_tools(context, crate::tools::verify_tools::TOOLS, mcp_handler())?;
        register_tools(context, crate::tools::plan_tools::TOOLS, mcp_handler())?;
        register_tools(context, crate::tools::git_tools::TOOLS, mcp_handler())?;
        register_tools(context, &[crate::tools::batch_edits::NAME], mcp_handler())?;
        register_tools(context, crate::tools::browser_control::TOOLS, mcp_handler())?;
        register_tools(context, &["view_image"], mcp_handler())?;
        context.provide("file-tools", Arc::new(()))
    }
}

pub struct AgentTasksPlugin;

impl Plugin for AgentTasksPlugin {
    fn id(&self) -> &'static str {
        "agent-tasks"
    }
    fn requires(&self) -> Vec<String> {
        [
            "workspace",
            "model-settings",
            "tools",
            "file-tools",
            "skill-packages",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }
    fn start(&self, context: &PluginContext<'_>) -> Result<()> {
        let workspace = context.require::<Workspace>("workspace")?;
        let settings = context.require::<ModelSettings>("model-settings")?;
        let tools = context.require::<ToolCatalog>("tools")?;
        let plugin_cancel = CancellationToken::new();
        let dispose_cancel = plugin_cancel.clone();
        context.effect(move || dispose_cancel.cancel());
        let mut state = AgentServiceState {
            workspace,
            model_client: crate::model::model_transport::client()?,
            model_request_slots: crate::server::agent_service::model_request_slots(),
            provider_url: String::new(),
            api_key: String::new(),
            provider_name: String::new(),
            provider_routes: Default::default(),
            default_model: String::new(),
            model_map: Default::default(),
            reasoning_effort: None,
            fast_mode: false,
            permission_mode: crate::server::agent_service::PermissionMode::default(),
            visual: Default::default(),
            visual_tool_settings: Default::default(),
            image_generation_settings: Default::default(),
            delegate_agent_settings: Default::default(),
            blueprint_archivist_settings: Default::default(),
            blueprint_archivist_mode: crate::server::ai_proxy::default_blueprint_archivist_mode(),
            config: Some(settings.config.clone()),
            config_path: Some(settings.path.clone()),
            tool_catalog: Some(tools),
            plugin_cancel,
            cancellations: Arc::default(),
        };
        // Mounting captures a known-good model snapshot; each new task reloads it.
        if let Ok(config) = settings.config.try_read() {
            crate::server::ai_proxy::apply_agent_config(&mut state, &config);
        }
        context.provide("agent-tasks", Arc::new(state))
    }
}

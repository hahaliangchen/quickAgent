//! Built-in Medical Workbench (医学工作台) plugin.
//! Core DICOM parsing, 16-bit HU calibration, WL/WW rendering, measurements,
//! anonymization, and Axum routes live in `qa-plugin-medical`.

use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::{
    media::visual_artifacts::{self, VisualContext},
    server::{
        ai_proxy::push_studio_action,
        builtin_plugins::ToolHandler,
        plugin_protocol::{NativeContributions, NativeTool, ToolPermission},
        skill_packages::{self, Package},
    },
};

pub mod routes {
    pub fn router() -> axum::Router {
        qa_plugin_medical::routes::router()
    }
}

#[derive(Clone, Debug)]
struct MedicalTaskScope {
    state_root: PathBuf,
    visual: VisualContext,
}

tokio::task_local! {
    static MEDICAL_TASK_SCOPE: MedicalTaskScope;
}

pub(crate) async fn scoped<F: Future>(
    state_root: PathBuf,
    visual: VisualContext,
    f: F,
) -> F::Output {
    MEDICAL_TASK_SCOPE
        .scope(MedicalTaskScope { state_root, visual }, f)
        .await
}

fn current_scope() -> Option<MedicalTaskScope> {
    MEDICAL_TASK_SCOPE.try_with(Clone::clone).ok()
}

pub(crate) fn is_tool(name: &str) -> bool {
    name.starts_with("medical__")
}

fn is_mutating_tool(name: &str) -> bool {
    matches!(name, "medical__anonymize_export")
}

pub(super) fn package() -> Result<Package> {
    let handler: ToolHandler = Arc::new(|workspace, name, args| {
        Box::pin(async move {
            let root = workspace.root().to_path_buf();
            execute_tool(&root, &name, args).await
        })
    });
    let definitions: Vec<Value> = serde_json::from_str(include_str!("tools.json"))?;
    let tools = definitions
        .into_iter()
        .map(|definition| {
            let name = definition["name"]
                .as_str()
                .context("Medical tool has no name")?
                .to_owned();
            let permission = if is_mutating_tool(&name) {
                ToolPermission::WorkspaceWrite
            } else {
                ToolPermission::ReadOnly
            };
            Ok((
                name,
                NativeTool {
                    definition,
                    handler: handler.clone(),
                    permission,
                },
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let root = crate::resources::root();
    skill_packages::load_builtin(
        &root.join("src/server/builtin_plugins/medical"),
        Arc::new(NativeContributions {
            tools,
            frontend_entries: Vec::new(),
            on_unmount: None,
        }),
    )
}

fn resolve_path(workspace_root: &Path, raw: &str) -> String {
    let p = Path::new(raw);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        workspace_root.join(p)
    };
    qa_plugin_medical::dicom_io::clean_path_display(&abs)
}

fn notify_ui(action: &str, focus: bool, extra: Value) {
    let rev = qa_plugin_medical::global_workspace().snapshot().revision;
    let mut payload = match extra {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    payload.insert("revision".into(), json!(rev));
    payload.insert("focus".into(), json!(focus));
    push_studio_action("medical", action, Value::Object(payload));
}

pub(crate) async fn execute_tool(
    workspace_root: &Path,
    name: &str,
    mut args: Value,
) -> Result<Value> {
    let ws = qa_plugin_medical::global_workspace();
    let root_owned = workspace_root.to_path_buf();

    match name {
        "medical__get_state" => {
            let snap = tokio::task::spawn_blocking(|| ws.snapshot()).await?;
            Ok(serde_json::to_value(snap)?)
        }
        "medical__open_study" => {
            let demo = args["demo"].as_bool().unwrap_or(false);
            let payload = if demo {
                let cache_dir = crate::server::ai_proxy::config_dir().join("medical_demo");
                json!({
                    "action": "load_demo",
                    "cache_dir": qa_plugin_medical::dicom_io::clean_path_display(&cache_dir),
                })
            } else {
                let raw = args["path"]
                    .as_str()
                    .context("provide `path` or set `demo: true`")?;
                let resolved = resolve_path(&root_owned, raw);
                let append = args["append"].as_bool().unwrap_or(false);
                json!({
                    "action": "open_study",
                    "path": resolved,
                    "append": append,
                })
            };
            let res = tokio::task::spawn_blocking(move || ws.apply_action(payload)).await??;
            notify_ui("sync_state", true, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_layout" => {
            let res = tokio::task::spawn_blocking(move || -> Result<Value> {
                if let Some(layout) = args["layout"].as_str() {
                    ws.apply_action(json!({ "action": "set_layout", "layout": layout }))?;
                }
                if let Some(vp) = args["viewport"].as_u64() {
                    ws.apply_action(json!({ "action": "select_viewport", "viewport": vp }))?;
                }
                if args.get("sync_scroll").is_some()
                    || args.get("mask_identity").is_some()
                    || args.get("show_overlay").is_some()
                    || args.get("show_annotations").is_some()
                {
                    let mut opts = args.clone();
                    opts["action"] = json!("set_options");
                    ws.apply_action(opts)?;
                }
                Ok(serde_json::to_value(ws.snapshot())?)
            })
            .await??;
            notify_ui("sync_state", true, json!({ "source": name }));
            Ok(res)
        }
        "medical__load_series" => {
            args["action"] = json!("load_series");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", true, json!({ "source": name }));
            Ok(res)
        }
        "medical__goto_slice" => {
            args["action"] = json!("goto_slice");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_window" => {
            args["action"] = json!("set_window");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_lut" => {
            args["action"] = json!("set_lut");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_transform" => {
            args["action"] = json!("set_transform");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_mpr" => {
            args["action"] = json!("set_mpr");
            let focus = args["quad_mpr_3d"].as_bool().unwrap_or(false);
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", focus, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_slab" => {
            args["action"] = json!("set_slab");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__set_3d" => {
            args["action"] = json!("set_3d");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", true, json!({ "source": name }));
            Ok(res)
        }
        "medical__probe_hu" => {
            args["action"] = json!("probe_hu");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__measure" => {
            args["action"] = json!("measure");
            if args.get("created_by").is_none() {
                args["created_by"] = json!("ai");
            }
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", true, json!({ "source": name }));
            Ok(res)
        }
        "medical__remove_annotation" => {
            let action = if args["undo"].as_bool().unwrap_or(false) {
                "undo"
            } else if args["redo"].as_bool().unwrap_or(false) {
                "redo"
            } else {
                "remove_annotation"
            };
            args["action"] = json!(action);
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            notify_ui("sync_state", false, json!({ "source": name }));
            Ok(res)
        }
        "medical__inspect_tags" => {
            args["action"] = json!("inspect_tags");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            Ok(res)
        }
        "medical__anonymize_export" => {
            let raw_out = args["output_dir"]
                .as_str()
                .context("missing `output_dir`")?;
            args["output_dir"] = json!(resolve_path(&root_owned, raw_out));
            args["action"] = json!("anonymize_export");
            let res = tokio::task::spawn_blocking(move || ws.apply_action(args)).await??;
            Ok(res)
        }
        "medical__capture_viewport" => {
            let mode = args["mode"].as_str().unwrap_or("viewport").to_string();
            let vp = args["viewport"].as_u64().map(|v| v as usize);
            let slices: Option<Vec<usize>> = args["slices"].as_array().map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_u64().map(|n| n as usize))
                    .collect()
            });
            let tile_size = args["tile_size"].as_u64().unwrap_or(384) as u32;
            let scope = current_scope();
            let (png_bytes, w, h, summary) = tokio::task::spawn_blocking(move || {
                ws.render_ai_capture_png(&mode, vp, slices.as_deref(), tile_size)
            })
            .await??;

            let mut out = json!({
                "width": w,
                "height": h,
                "summary": summary,
            });
            if let Some(scope) = scope
                && !scope.visual.task_id().is_empty()
            {
                let meta = json!({
                    "source": "medical.capture_viewport",
                    "width": w,
                    "height": h,
                    "summary": summary,
                });
                let artifact = tokio::task::spawn_blocking(move || {
                    visual_artifacts::save(&scope.state_root, &scope.visual, meta, &png_bytes)
                })
                .await??;
                if let Some(id) = artifact["artifact_id"].as_str() {
                    out["artifact_id"] = json!(id);
                }
                out["visual_artifact"] = artifact;
            }
            Ok(out)
        }
        other => anyhow::bail!("unknown medical tool `{other}`"),
    }
}

//! Built-in Pure-Rust NES/Famicom Retro Console plugin (`nes__*`).

use std::{
    collections::BTreeMap,
    path::Path,
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::server::{
    builtin_plugins::ToolHandler,
    plugin_protocol::{NativeContributions, NativeTool, ToolPermission},
    skill_packages::{self, Package},
};

pub mod routes {
    pub fn router() -> axum::Router {
        qa_plugin_nes::routes::router()
    }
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
                .context("NES tool has no name")?
                .to_owned();
            Ok((
                name,
                NativeTool {
                    definition,
                    handler: handler.clone(),
                    permission: ToolPermission::ReadOnly,
                },
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let root = crate::resources::root();
    skill_packages::load_builtin(
        &root.join("src/server/builtin_plugins/nes"),
        Arc::new(NativeContributions {
            tools,
            frontend_entries: Vec::new(),
            on_unmount: None,
        }),
    )
}

async fn execute_tool(workspace_root: &Path, name: &str, args: Value) -> Result<Value> {
    let console = qa_plugin_nes::console::global_console().clone();
    let ws_root = workspace_root.to_path_buf();
    let tool_name = name.to_owned();
    tokio::task::spawn_blocking(move || match tool_name.as_str() {
        "nes__status" => console.apply_action(json!({ "action": "get_state" })),
        "nes__load_demo" => console.apply_action(json!({ "action": "load_demo" })),
        "nes__load_rom" => {
            let raw = args["path"]
                .as_str()
                .context("missing `path` argument")?;
            let p = Path::new(raw);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                ws_root.join(p)
            };
            console.apply_action(json!({
                "action": "load_rom",
                "path": abs.to_string_lossy()
            }))
        }
        "nes__press" => {
            let mut payload = args;
            payload["action"] = json!("press");
            console.apply_action(payload)
        }
        "nes__save_state" => {
            let op = args["op"].as_str().unwrap_or("save");
            let slot = args["slot"].as_u64().unwrap_or(0);
            let action = if op == "load" { "load_state" } else { "save_state" };
            console.apply_action(json!({ "action": action, "slot": slot }))
        }
        "nes__set_options" => {
            if args["reset"].as_bool().unwrap_or(false) {
                let _ = console.apply_action(json!({ "action": "reset" }))?;
            }
            if let Some(paused) = args["paused"].as_bool() {
                let _ = console.apply_action(json!({ "action": "pause", "paused": paused }))?;
            }
            let mut payload = args;
            payload["action"] = json!("set_options");
            console.apply_action(payload)
        }
        other => bail!("unknown NES tool `{other}`"),
    })
    .await
    .context("NES tool worker failed")?
}

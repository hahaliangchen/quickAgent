use crate::{
    diagnostics::{self, Category, Phase},
    service::{Output, Service},
    workspace::SqliteAccessPolicy,
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    path::PathBuf,
};
pub const MAX_OUT: usize = 200 * 1024;
const MAX_IN: u64 = 1024 * 1024;
pub const TOOLS: [&str; 11] = [
    "db__list_connections",
    "db__save_connection",
    "db__inspect_schema",
    "db__query",
    "db__studio_action",
    "db__explain",
    "db__execute",
    "db__export_xlsx",
    "db__import_xlsx",
    "db__focus_view",
    "db__present_diagnosis",
];
fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.chars().take(1024).collect::<String>()}})
}
fn encode(value: Value) -> Result<Vec<u8>> {
    diagnostics::phase(Phase::Encode);
    let mut bytes = serde_json::to_vec(&value)?;
    if bytes.len() + 1 > MAX_OUT {
        diagnostics::fail(Category::Encoding);
        diagnostics::counts(None, None);
        let id = value["id"]
            .as_str()
            .filter(|s| s.len() > 1024)
            .map_or_else(|| value["id"].clone(), |_| Value::Null);
        bytes = serde_json::to_vec(&error(
            id,
            -32602,
            "response exceeds 200 KiB; request a smaller page",
        ))?;
    }
    diagnostics::response_bytes(Some(bytes.len() as u64));
    Ok(bytes)
}

fn parse_sqlite_access_policy(params: &Value) -> SqliteAccessPolicy {
    let Some(access) = params.get("sqlite_access").and_then(Value::as_object) else {
        return SqliteAccessPolicy::default();
    };
    let paths = |key: &str| {
        access
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .collect::<Vec<_>>()
    };
    SqliteAccessPolicy {
        readonly_files: paths("readonly_files"),
        extra_roots: paths("extra_roots"),
        allow_outside_workspace: access
            .get("allow_outside_workspace")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

async fn request(service: &Service, v: Value, expected: Option<&str>) -> Result<Option<Vec<u8>>> {
    let id = v.get("id").cloned().unwrap_or(Value::Null);
    if v["jsonrpc"] != "2.0"
        || !matches!(id, Value::Null | Value::Number(_) | Value::String(_))
        || !v["method"].is_string()
    {
        return encode(error(Value::Null, -32600, "invalid JSON-RPC request")).map(Some);
    }
    let responds = v.get("id").is_some();
    let response = if v["method"] != "tools/call" {
        error(id, -32601, "method not found")
    } else {
        let p = &v["params"];
        let tool = p["name"].as_str().unwrap_or_default();
        if !TOOLS.contains(&tool) || expected.is_some_and(|e| e != tool) {
            error(id, -32602, "unknown or mismatched tool name")
        } else {
            let action = &tool[4..];
            return service.observe(action, None, async {
                let response = if let Some(root) = p["workspace_root"].as_str() {
                    let input = p.get("arguments").cloned().unwrap_or(json!({}));
                    let policy = parse_sqlite_access_policy(p);
                    match service
                        .call_inner_with_policy(action, Some(root), policy, input, true)
                        .await
                    {
                        Ok(Output::Json(result)) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                        Ok(Output::Xlsx(_)) => error(id, -32602, "output_path required"),
                        Err(e) => error(id, -32602, &format!("{e:#}")),
                    }
                } else {
                    diagnostics::fail(Category::InvalidRequest);
                    error(id, -32602, "workspace_root is required")
                };
                responds.then(|| encode(response)).transpose()
            }).await;
        }
    };
    responds.then(|| encode(response)).transpose()
}
pub async fn serve(expected: Option<&str>) -> Result<()> {
    ensure!(
        expected.is_none_or(|n| TOOLS.contains(&n)),
        "unknown tool name"
    );
    let service = Service::new()?;
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    loop {
        let mut line = Vec::new();
        let n = (&mut input).take(MAX_IN + 1).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let too_long = n as u64 > MAX_IN;
        let answer = if too_long {
            Some(encode(error(Value::Null, -32600, "request exceeds 1 MiB"))?)
        } else {
            match serde_json::from_slice(&line) {
                Ok(v) => request(&service, v, expected).await?,
                Err(_) => Some(encode(error(Value::Null, -32700, "parse error"))?),
            }
        };
        if let Some(bytes) = answer {
            out.write_all(&bytes)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
        if too_long {
            break;
        }
    }
    Ok(())
}

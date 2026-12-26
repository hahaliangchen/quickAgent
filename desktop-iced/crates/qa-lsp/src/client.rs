//! Async cross-platform stdio LSP client process + JSON-RPC dispatcher.

use crate::protocol::{
    LspCompletionItem, LspDiagnostic, LspEvent, LspHover, LspLocation, LspServerKind,
    LspServerStatus, LspSeverity, LspTextEdit, parse_completions, parse_hover_contents,
    parse_locations, parse_text_edits, read_lsp_message, write_lsp_message,
};
use crate::uri::{
    char_col_to_utf16, file_uri_to_path, normalize_slashes, path_to_file_uri,
    uri_to_relative_posix,
};
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

const MAX_STDERR_CAPTURE_BYTES: usize = 4096;

/// Build a spec-compliant JSON-RPC 2.0 response for server-initiated requests.
/// Notably `workspace/configuration` MUST return an array matching `params.items.len()`.
pub(crate) fn build_server_request_reply(msg: &Value) -> Value {
    let id = msg.get("id").cloned().unwrap_or(Value::Null);
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let result = if method == "workspace/configuration" {
        let count = msg
            .get("params")
            .and_then(|p| p.get("items"))
            .and_then(|i| i.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        Value::Array(vec![Value::Null; count])
    } else {
        Value::Null
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

/// Detect rustup proxy shim failure when `~/.cargo/bin/rust-analyzer(.exe)` exists
/// but the `rust-analyzer` component is not installed in the active toolchain.
pub(crate) fn is_rustup_missing_component_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    (lower.contains("unknown binary") && lower.contains("rust-analyzer"))
        || (lower.contains("rust-analyzer")
            && (lower.contains("is not installed")
                || lower.contains("not available in toolchain")
                || lower.contains("rustup component add")))
}

fn append_stderr_tail(buf: &mut String, chunk: &str) {
    buf.push_str(chunk);
    if buf.len() > MAX_STDERR_CAPTURE_BYTES {
        let mut cut = buf.len() - MAX_STDERR_CAPTURE_BYTES;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

/// Pure Rust cross-platform PATH binary lookup (no `which` / `where` shell dependency).
pub fn find_binary_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path_var) {
        for ext in exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    // Also check `~/.cargo/bin` for `rust-analyzer` when GUI launches without shell PATH.
    if name == "rust-analyzer" {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        if let Some(h) = home {
            for ext in exts {
                let candidate = PathBuf::from(&h)
                    .join(".cargo")
                    .join("bin")
                    .join(format!("{name}{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub struct LspClient {
    workspace: PathBuf,
    kind: LspServerKind,
    binary_label: String,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>,
    doc_versions: Arc<Mutex<HashMap<String, i32>>>,
    next_id: AtomicU64,
    alive: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    _child: Arc<Mutex<Child>>,
}

impl LspClient {
    pub async fn spawn(
        workspace: PathBuf,
        kind: LspServerKind,
        event_tx: mpsc::UnboundedSender<LspEvent>,
    ) -> Result<Arc<Self>> {
        let ws_str = normalize_slashes(&workspace.to_string_lossy());
        let (bin_path, args, bin_label) = kind
            .candidates()
            .iter()
            .find_map(|&(bin, args)| {
                find_binary_in_path(bin).map(|p| (p, args, bin.to_owned()))
            })
            .ok_or_else(|| {
                let _ = event_tx.send(LspEvent::Status {
                    workspace: ws_str.clone(),
                    kind,
                    status: LspServerStatus::Unavailable(kind.display_name().to_owned()),
                });
                anyhow!("未在 PATH 中找到 {}", kind.display_name())
            })?;

        let _ = event_tx.send(LspEvent::Status {
            workspace: ws_str.clone(),
            kind,
            status: LspServerStatus::Starting(bin_label.clone()),
        });

        let mut cmd = Command::new(&bin_path);
        cmd.args(args)
            .current_dir(&workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动 LSP 服务 `{bin_label}` 失败"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("LSP stdin 不可用"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("LSP stdout 不可用"))?;
        let stderr = child.stderr.take();

        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(mut err_pipe) = stderr {
            let stderr_buf = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut chunk = [0u8; 1024];
                loop {
                    match err_pipe.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let s = String::from_utf8_lossy(&chunk[..n]);
                            let mut guard = stderr_buf.lock().await;
                            append_stderr_tail(&mut guard, &s);
                        }
                    }
                }
            });
        }

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let stdin_arc = Arc::new(Mutex::new(stdin));
        let alive = Arc::new(AtomicBool::new(true));
        let initialized = Arc::new(AtomicBool::new(false));
        let shutting_down = Arc::new(AtomicBool::new(false));

        // Background stdout reader loop
        let pending_reader = Arc::clone(&pending);
        let stdin_reader = Arc::clone(&stdin_arc);
        let ws_for_reader = workspace.clone();
        let ws_str_reader = ws_str.clone();
        let event_tx_reader = event_tx.clone();
        let alive_reader = Arc::clone(&alive);
        let init_reader = Arc::clone(&initialized);
        let shutdown_reader = Arc::clone(&shutting_down);
        let stderr_reader = Arc::clone(&stderr_tail);
        let bin_label_reader = bin_label.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(msg)) = read_lsp_message(&mut reader).await {
                if let Some(id_val) = msg.get("id") {
                    if msg.get("method").is_some() {
                        // Server -> client request (e.g., workspace/configuration): reply per LSP 3.17.
                        let reply = build_server_request_reply(&msg);
                        let mut guard = stdin_reader.lock().await;
                        let _ = write_lsp_message(&mut *guard, &reply).await;
                        continue;
                    }
                    if let Some(id) = id_val.as_u64()
                        && let Some(tx) = pending_reader.lock().await.remove(&id)
                    {
                        if let Some(err) = msg.get("error") {
                            let message = err
                                .get("message")
                                .and_then(|m| m.as_str())
                                .unwrap_or("LSP error")
                                .to_owned();
                            let _ = tx.send(Err(anyhow!(message)));
                        } else {
                            let _ = tx.send(Ok(msg.get("result").cloned().unwrap_or(Value::Null)));
                        }
                    }
                } else if let Some(method) = msg.get("method").and_then(|m| m.as_str())
                    && method == "textDocument/publishDiagnostics"
                    && let Some(params) = msg.get("params")
                {
                    handle_publish_diagnostics(
                        params,
                        &ws_for_reader,
                        &ws_str_reader,
                        &event_tx_reader,
                    );
                }
            }
            alive_reader.store(false, Ordering::SeqCst);
            // Drain any remaining callers on EOF
            let mut guard = pending_reader.lock().await;
            for (_, tx) in guard.drain() {
                let _ = tx.send(Err(anyhow!("LSP 服务已断开")));
            }
            drop(guard);
            if init_reader.load(Ordering::SeqCst) && !shutdown_reader.load(Ordering::SeqCst) {
                let tail = stderr_reader.lock().await.trim().to_owned();
                let detail = if tail.is_empty() {
                    format!("`{bin_label_reader}` 进程已意外退出")
                } else {
                    format!("`{bin_label_reader}` 已退出：{tail}")
                };
                let _ = event_tx_reader.send(LspEvent::Status {
                    workspace: ws_str_reader,
                    kind,
                    status: LspServerStatus::Error(detail),
                });
            }
        });

        let client = Arc::new(Self {
            workspace: workspace.clone(),
            kind,
            binary_label: bin_label.clone(),
            stdin: stdin_arc,
            pending,
            doc_versions: Arc::new(Mutex::new(HashMap::new())),
            next_id: AtomicU64::new(1),
            alive,
            shutting_down,
            _child: Arc::new(Mutex::new(child)),
        });

        let root_uri = path_to_file_uri(&workspace);
        let init_params = json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "workspaceFolders": [{
                "uri": root_uri,
                "name": workspace.file_name().and_then(|s| s.to_str()).unwrap_or("workspace"),
            }],
            "capabilities": {
                "workspace": {
                    "configuration": true,
                    "workspaceFolders": true,
                },
                "textDocument": {
                    "synchronization": {
                        "didSave": true,
                        "willSave": false,
                    },
                    "hover": {
                        "contentFormat": ["markdown", "plaintext"],
                    },
                    "completion": {
                        "completionItem": {
                            "snippetSupport": false,
                            "documentationFormat": ["markdown", "plaintext"],
                        },
                    },
                    "definition": { "linkSupport": true },
                    "references": {},
                    "formatting": {},
                    "publishDiagnostics": {
                        "relatedInformation": false,
                    },
                },
            },
        });

        if let Err(err) = client
            .request("initialize", init_params, Duration::from_secs(20))
            .await
        {
            // Give stderr reader a brief moment to finish draining fast-exit diagnostics (e.g. rustup proxy).
            tokio::time::sleep(Duration::from_millis(80)).await;
            let tail = stderr_tail.lock().await.trim().to_owned();
            if kind == LspServerKind::RustAnalyzer && is_rustup_missing_component_stderr(&tail) {
                let msg = "rust-analyzer（未安装组件：请执行 rustup component add rust-analyzer）";
                let _ = event_tx.send(LspEvent::Status {
                    workspace: ws_str,
                    kind,
                    status: LspServerStatus::Unavailable(msg.to_owned()),
                });
                return Err(anyhow!("未安装组件：{msg}"));
            }
            if !tail.is_empty() {
                return Err(err.context(format!(
                    "LSP `{bin_label}` initialize 握手失败：{tail}"
                )));
            }
            return Err(err.context(format!("LSP `{bin_label}` initialize 握手失败")));
        }
        initialized.store(true, Ordering::SeqCst);
        client.notify("initialized", json!({})).await?;

        let _ = event_tx.send(LspEvent::Status {
            workspace: ws_str,
            kind,
            status: LspServerStatus::Ready(bin_label),
        });
        Ok(client)
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn kind(&self) -> LspServerKind {
        self.kind
    }

    pub fn binary_label(&self) -> &str {
        &self.binary_label
    }

    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        {
            let mut guard = self.stdin.lock().await;
            if let Err(err) = write_lsp_message(&mut *guard, &payload).await {
                self.pending.lock().await.remove(&id);
                return Err(err);
            }
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!("LSP 请求通道已关闭")),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(anyhow!("LSP `{method}` 请求超时"))
            }
        }
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let mut guard = self.stdin.lock().await;
        write_lsp_message(&mut *guard, &payload).await
    }

    fn doc_uri(&self, rel_or_abs: &str) -> String {
        let p = Path::new(rel_or_abs);
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.workspace.join(rel_or_abs)
        };
        path_to_file_uri(&full)
    }

    pub async fn sync_document(&self, path: &str, text: &str) -> Result<()> {
        let uri = self.doc_uri(path);
        let mut versions = self.doc_versions.lock().await;
        if let Some(ver) = versions.get_mut(&uri) {
            *ver += 1;
            let version = *ver;
            drop(versions);
            self.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": [{ "text": text }],
                }),
            )
            .await
        } else {
            versions.insert(uri.clone(), 1);
            drop(versions);
            self.notify(
                "textDocument/didOpen",
                json!({
                    "textDocument": {
                        "uri": uri,
                        "languageId": LspServerKind::language_id(path),
                        "version": 1,
                        "text": text,
                    }
                }),
            )
            .await
        }
    }

    pub async fn did_save(&self, path: &str, text: &str) -> Result<()> {
        let uri = self.doc_uri(path);
        self.notify(
            "textDocument/didSave",
            json!({
                "textDocument": { "uri": uri },
                "text": text,
            }),
        )
        .await
    }

    pub async fn hover(
        &self,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Option<LspHover>> {
        let line_str = text.lines().nth(line_0based).unwrap_or("");
        let utf16_col = char_col_to_utf16(line_str, char_col);
        let val = self
            .request(
                "textDocument/hover",
                json!({
                    "textDocument": { "uri": self.doc_uri(path) },
                    "position": { "line": line_0based, "character": utf16_col },
                }),
                Duration::from_secs(6),
            )
            .await?;
        Ok(parse_hover_contents(&val).map(|contents| LspHover {
            contents,
            line: line_0based + 1,
            col: char_col,
        }))
    }

    pub async fn goto_definition(
        &self,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Vec<LspLocation>> {
        let line_str = text.lines().nth(line_0based).unwrap_or("");
        let utf16_col = char_col_to_utf16(line_str, char_col);
        let val = self
            .request(
                "textDocument/definition",
                json!({
                    "textDocument": { "uri": self.doc_uri(path) },
                    "position": { "line": line_0based, "character": utf16_col },
                }),
                Duration::from_secs(8),
            )
            .await?;
        Ok(parse_locations(&val, &self.workspace))
    }

    pub async fn find_references(
        &self,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Vec<LspLocation>> {
        let line_str = text.lines().nth(line_0based).unwrap_or("");
        let utf16_col = char_col_to_utf16(line_str, char_col);
        let val = self
            .request(
                "textDocument/references",
                json!({
                    "textDocument": { "uri": self.doc_uri(path) },
                    "position": { "line": line_0based, "character": utf16_col },
                    "context": { "includeDeclaration": true },
                }),
                Duration::from_secs(10),
            )
            .await?;
        Ok(parse_locations(&val, &self.workspace))
    }

    pub async fn completion(
        &self,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Vec<LspCompletionItem>> {
        let line_str = text.lines().nth(line_0based).unwrap_or("");
        let utf16_col = char_col_to_utf16(line_str, char_col);
        let val = self
            .request(
                "textDocument/completion",
                json!({
                    "textDocument": { "uri": self.doc_uri(path) },
                    "position": { "line": line_0based, "character": utf16_col },
                }),
                Duration::from_secs(6),
            )
            .await?;
        Ok(parse_completions(&val, 40))
    }

    pub async fn formatting(&self, path: &str, tab_size: u32) -> Result<Vec<LspTextEdit>> {
        let val = self
            .request(
                "textDocument/formatting",
                json!({
                    "textDocument": { "uri": self.doc_uri(path) },
                    "options": {
                        "tabSize": tab_size,
                        "insertSpaces": true,
                        "trimTrailingWhitespace": true,
                        "insertFinalNewline": true,
                    },
                }),
                Duration::from_secs(8),
            )
            .await?;
        Ok(parse_text_edits(&val))
    }

    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
        let _ = self.request("shutdown", Value::Null, Duration::from_secs(2)).await;
        let _ = self.notify("exit", Value::Null).await;
    }
}

fn handle_publish_diagnostics(
    params: &Value,
    workspace: &Path,
    ws_str: &str,
    event_tx: &mpsc::UnboundedSender<LspEvent>,
) {
    let Some(uri) = params.get("uri").and_then(|v| v.as_str()) else {
        return;
    };
    let rel_path = uri_to_relative_posix(uri, workspace).unwrap_or_else(|| {
        file_uri_to_path(uri)
            .map(|p| normalize_slashes(&p.to_string_lossy()))
            .unwrap_or_else(|| uri.to_owned())
    });
    let mut items = Vec::new();
    if let Some(arr) = params.get("diagnostics").and_then(|v| v.as_array()) {
        for d in arr.iter().take(200) {
            let Some(msg) = d.get("message").and_then(|v| v.as_str()) else {
                continue;
            };
            let range = d.get("range");
            let start = range.and_then(|r| r.get("start"));
            let end = range.and_then(|r| r.get("end"));
            let line = start
                .and_then(|s| s.get("line"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize
                + 1;
            let col = start
                .and_then(|s| s.get("character"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let end_line = end
                .and_then(|s| s.get("line"))
                .and_then(|v| v.as_u64())
                .unwrap_or(line.saturating_sub(1) as u64) as usize
                + 1;
            let end_col = end
                .and_then(|s| s.get("character"))
                .and_then(|v| v.as_u64())
                .unwrap_or(col as u64) as usize;
            let severity = LspSeverity::from_lsp(d.get("severity").and_then(|v| v.as_u64()));
            let code = d.get("code").and_then(|c| {
                c.as_str()
                    .map(|s| s.to_owned())
                    .or_else(|| c.as_i64().map(|n| n.to_string()))
            });
            let source = d
                .get("source")
                .and_then(|v| v.as_str())
                .map(|s| s.to_owned());
            items.push(LspDiagnostic {
                path: rel_path.clone(),
                line,
                col,
                end_line,
                end_col,
                severity,
                code,
                source,
                message: msg.trim().to_owned(),
            });
        }
    }
    let _ = event_tx.send(LspEvent::Diagnostics {
        workspace: ws_str.to_owned(),
        path: rel_path,
        items,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_request_reply_returns_array_for_workspace_configuration() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "workspace/configuration",
            "params": {
                "items": [{ "section": "rust-analyzer" }, { "section": "files" }]
            }
        });
        let reply = build_server_request_reply(&req);
        assert_eq!(reply["id"], json!(7));
        assert_eq!(reply["result"], json!([null, null]));

        let reg = json!({
            "jsonrpc": "2.0",
            "id": "reg-1",
            "method": "client/registerCapability",
            "params": { "registrations": [] }
        });
        let reg_reply = build_server_request_reply(&reg);
        assert_eq!(reg_reply["id"], json!("reg-1"));
        assert_eq!(reg_reply["result"], Value::Null);
    }

    #[test]
    fn detects_rustup_missing_rust_analyzer_component_stderr() {
        assert!(is_rustup_missing_component_stderr(
            "error: Unknown binary 'rust-analyzer.exe' in official toolchain 'stable-x86_64-pc-windows-msvc'."
        ));
        assert!(is_rustup_missing_component_stderr(
            "error: component 'rust-analyzer' is not installed for toolchain 'stable'"
        ));
        assert!(!is_rustup_missing_component_stderr(
            "thread 'main' panicked at cargo metadata failed"
        ));
    }

    #[test]
    fn stderr_tail_truncates_utf8_cleanly() {
        let mut buf = String::new();
        let chunk = "错误日志-".repeat(600);
        append_stderr_tail(&mut buf, &chunk);
        assert!(buf.len() <= MAX_STDERR_CAPTURE_BYTES);
        assert!(buf.ends_with("错误日志-"));
    }
}

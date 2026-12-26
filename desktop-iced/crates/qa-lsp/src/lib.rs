//! Cross-platform LSP manager powering QuickAgent's native code editor.

pub mod client;
pub mod protocol;
pub mod uri;

use anyhow::{Result, anyhow};
use client::LspClient;
pub use protocol::{
    LspCompletionItem, LspDiagnostic, LspEvent, LspHover, LspLocation, LspServerKind,
    LspServerStatus, LspSeverity, LspTextEdit, apply_text_edits,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};
use uri::normalize_slashes;

/// Manages lazy per-(workspace, language) LSP servers and funnels diagnostics/status events.
pub struct LspManager {
    clients: Mutex<HashMap<(String, LspServerKind), Arc<LspClient>>>,
    unavailable: Mutex<HashSet<(String, LspServerKind)>>,
    event_tx: mpsc::UnboundedSender<LspEvent>,
    event_rx: Mutex<mpsc::UnboundedReceiver<LspEvent>>,
}

impl Default for LspManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LspManager {
    pub fn new() -> Self {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        Self {
            clients: Mutex::new(HashMap::new()),
            unavailable: Mutex::new(HashSet::new()),
            event_tx,
            event_rx: Mutex::new(event_rx),
        }
    }

    /// Non-blocking drain of pending diagnostics & server status events for the UI tick loop.
    pub fn drain_events(&self) -> Vec<LspEvent> {
        let mut out = Vec::new();
        if let Ok(mut rx) = self.event_rx.try_lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    async fn get_or_spawn(&self, workspace: &str, kind: LspServerKind) -> Result<Arc<LspClient>> {
        let ws_key = normalize_slashes(workspace).trim_end_matches('/').to_owned();
        if ws_key.is_empty() {
            return Err(anyhow!("当前无有效工作区路径"));
        }
        let key = (ws_key.clone(), kind);
        {
            let mut guard = self.clients.lock().await;
            if let Some(existing) = guard.get(&key).cloned() {
                if existing.is_alive() {
                    return Ok(existing);
                }
                guard.remove(&key);
            }
        }
        if self.unavailable.lock().await.contains(&key) {
            return Err(anyhow!("本机未安装 {}", kind.display_name()));
        }
        match LspClient::spawn(PathBuf::from(&ws_key), kind, self.event_tx.clone()).await {
            Ok(client) => {
                self.clients.lock().await.insert(key, Arc::clone(&client));
                Ok(client)
            }
            Err(err) => {
                let err_text = err.to_string();
                if err_text.contains("未在 PATH 中找到") || err_text.contains("未安装组件") {
                    self.unavailable.lock().await.insert(key);
                } else {
                    let _ = self.event_tx.send(LspEvent::Status {
                        workspace: ws_key,
                        kind,
                        status: LspServerStatus::Error(err_text),
                    });
                }
                Err(err)
            }
        }
    }

    /// Clear unavailable cache and restart the LSP client for `(workspace, kind)`.
    pub async fn restart(&self, workspace: &str, kind: LspServerKind) -> Result<String> {
        let ws_key = normalize_slashes(workspace).trim_end_matches('/').to_owned();
        let key = (ws_key.clone(), kind);
        self.unavailable.lock().await.remove(&key);
        if let Some(old) = self.clients.lock().await.remove(&key) {
            old.shutdown().await;
        }
        let client = self.get_or_spawn(&ws_key, kind).await?;
        Ok(client.binary_label().to_owned())
    }

    pub async fn sync_document(&self, workspace: &str, path: &str, text: &str) -> Result<()> {
        let Some(kind) = LspServerKind::from_path(path) else {
            return Ok(());
        };
        let client = self.get_or_spawn(workspace, kind).await?;
        client.sync_document(path, text).await
    }

    pub async fn did_save(&self, workspace: &str, path: &str, text: &str) -> Result<()> {
        let Some(kind) = LspServerKind::from_path(path) else {
            return Ok(());
        };
        let client = self.get_or_spawn(workspace, kind).await?;
        client.did_save(path, text).await
    }

    pub async fn hover(
        &self,
        workspace: &str,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Option<LspHover>> {
        let kind = LspServerKind::from_path(path)
            .ok_or_else(|| anyhow!("当前文件类型暂不支持 LSP 悬停"))?;
        let client = self.get_or_spawn(workspace, kind).await?;
        client.sync_document(path, text).await?;
        client.hover(path, text, line_0based, char_col).await
    }

    pub async fn goto_definition(
        &self,
        workspace: &str,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Vec<LspLocation>> {
        let kind = LspServerKind::from_path(path)
            .ok_or_else(|| anyhow!("当前文件类型暂不支持 LSP 跳转定义"))?;
        let client = self.get_or_spawn(workspace, kind).await?;
        client.sync_document(path, text).await?;
        client
            .goto_definition(path, text, line_0based, char_col)
            .await
    }

    pub async fn find_references(
        &self,
        workspace: &str,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Vec<LspLocation>> {
        let kind = LspServerKind::from_path(path)
            .ok_or_else(|| anyhow!("当前文件类型暂不支持 LSP 查找引用"))?;
        let client = self.get_or_spawn(workspace, kind).await?;
        client.sync_document(path, text).await?;
        client
            .find_references(path, text, line_0based, char_col)
            .await
    }

    pub async fn completion(
        &self,
        workspace: &str,
        path: &str,
        text: &str,
        line_0based: usize,
        char_col: usize,
    ) -> Result<Vec<LspCompletionItem>> {
        let kind = LspServerKind::from_path(path)
            .ok_or_else(|| anyhow!("当前文件类型暂不支持 LSP 代码补全"))?;
        let client = self.get_or_spawn(workspace, kind).await?;
        client.sync_document(path, text).await?;
        client.completion(path, text, line_0based, char_col).await
    }

    pub async fn formatting(
        &self,
        workspace: &str,
        path: &str,
        text: &str,
        tab_size: u32,
    ) -> Result<Vec<LspTextEdit>> {
        let kind = LspServerKind::from_path(path)
            .ok_or_else(|| anyhow!("当前文件类型暂不支持 LSP 格式化"))?;
        let client = self.get_or_spawn(workspace, kind).await?;
        client.sync_document(path, text).await?;
        client.formatting(path, tab_size).await
    }
}

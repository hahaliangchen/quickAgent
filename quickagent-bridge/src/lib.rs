//! Desktop transport selection and the shared Agent protocol. The blocking JSON
//! methods are intended for the desktop's existing blocking I/O workers.

use anyhow::{Result, anyhow, bail};
use codex_workspace_mcp::{EmbeddedKernel, EmbeddedKernelOptions};
use futures::{Stream, StreamExt, TryStreamExt, stream};
use reqwest::{Method, blocking::Client};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{path::PathBuf, pin::Pin, sync::{Arc, OnceLock}, time::Duration};
use tokio::{io::AsyncBufReadExt, runtime::Handle};
use tokio_util::io::StreamReader;

pub use codex_workspace_mcp::{TaskEvent, TaskEventsPage, memory_trim, platform, session_metrics, studio3d};
pub type EventStream = Pin<Box<dyn Stream<Item = Result<TaskEvent>> + Send>>;

#[derive(Clone)]
enum Driver {
    Embedded { kernel: EmbeddedKernel, runtime: Handle },
    RemoteHttp,
}

#[derive(Clone)]
pub struct Bridge {
    driver: Driver,
    pub base_url: String,
    http: Arc<OnceLock<Result<Client, reqwest::Error>>>,
}

impl Bridge {
    pub async fn connect(workspace: PathBuf, remote_url: Option<String>) -> Result<Self> {
        Self::connect_with_config(workspace, None, remote_url).await
    }

    pub async fn connect_with_config(
        workspace: PathBuf,
        config_path: Option<PathBuf>,
        remote_url: Option<String>,
    ) -> Result<Self> {
        if let Some(url) = remote_url {
            return tokio::task::spawn_blocking(move || Self::remote_http(&url)).await?;
        }
        let mut opts = EmbeddedKernelOptions::new(workspace);
        opts.config_path = config_path;
        Self::embedded(opts).await
    }

    pub async fn embedded(options: EmbeddedKernelOptions) -> Result<Self> {
        qa_plugin_design::register();
        studio3d::enable();
        let kernel = EmbeddedKernel::start(options).await?;
        // Reserve a URL for legacy interfaces, without waiting for a route or
        // making any HTTP request. Building/serving the router is a background task.
        let base_url = format!("http://{}", kernel.http_addr().await?);
        Ok(Self { driver: Driver::Embedded { kernel, runtime: Handle::current() }, base_url, http: Arc::default() })
    }

    /// Construct a blocking client only on the first HTTP path. All bridge
    /// clones share its connection pool and internal runtime.
    pub fn http(&self) -> Result<&Client> {
        self.http.get_or_init(|| Client::builder().timeout(Duration::from_secs(30)).no_proxy().build())
            .as_ref().map_err(|error| anyhow!("initialize kernel HTTP client: {error}"))
    }

    /// True when the desktop UI shares the same process with the embedded Agent kernel.
    pub fn is_embedded(&self) -> bool {
        matches!(self.driver, Driver::Embedded { .. })
    }

    /// Zero-HTTP direct NES joypad update when running embedded (returns `false` in remote HTTP mode).
    pub fn nes_set_input_direct(&self, player: u8, source: &str, mask: u16) -> bool {
        if !self.is_embedded() {
            return false;
        }
        qa_plugin_nes::console::global_console().set_pad_source(player, source, mask);
        true
    }

    /// Zero-HTTP atomic check for a newer retro RGBA frame (FC 256x240 or GBA 240x160) when embedded.
    /// - `None`: remote HTTP mode (caller should fall back to HTTP)
    /// - `Some(None)`: embedded mode, frame unchanged since `last_seq`
    /// - `Some(Some((seq, width, height, rgba)))`: embedded mode, new frame ready
    pub fn nes_latest_frame_direct(
        &self,
        last_seq: u64,
    ) -> Option<Option<(u64, u32, u32, Arc<Vec<u8>>)>> {
        if !self.is_embedded() {
            return None;
        }
        Some(qa_plugin_nes::console::global_console().latest_frame_rgba_if_newer(last_seq))
    }

    pub fn nes_state_direct(&self) -> Option<Value> {
        if !self.is_embedded() {
            return None;
        }
        serde_json::to_value(qa_plugin_nes::console::global_console().snapshot()).ok()
    }

    pub fn nes_library_direct(&self) -> Option<Value> {
        if !self.is_embedded() {
            return None;
        }
        serde_json::to_value(qa_plugin_nes::console::global_console().library_snapshot()).ok()
    }

    pub fn nes_action_direct(&self, payload: &Value) -> Option<Result<Value>> {
        if !self.is_embedded() {
            return None;
        }
        Some(qa_plugin_nes::console::global_console().apply_action(payload.clone()))
    }

    pub fn remote_http(url: &str) -> Result<Self> {
        let bridge = Self::remote_unchecked(url)?;
        let info: Value = bridge.http()?.get(format!("{}/agent/info", bridge.base_url))
            .timeout(Duration::from_secs(2)).send()?.error_for_status()?.json()?;
        // Agent info reports model readiness, not transport readiness.
        if !info["ready"].is_boolean() {
            bail!("kernel at {} did not return agent info", bridge.base_url);
        }
        Ok(bridge)
    }

    pub fn remote_unchecked(url: &str) -> Result<Self> {
        let base_url = url.trim().trim_end_matches('/').to_owned();
        let parsed = reqwest::Url::parse(&base_url)?;
        anyhow::ensure!(matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some(), "invalid kernel HTTP URL");
        Ok(Self { driver: Driver::RemoteHttp, base_url, http: Arc::default() })
    }

    pub fn get_json<T: DeserializeOwned>(&self, path: &str, same_origin: bool) -> Result<T> {
        self.json_response(self.http()?.get(format!("{}{path}", self.base_url)), same_origin, false)
    }

    pub fn send_json<T: DeserializeOwned>(&self, method: Method, path: &str, body: &impl Serialize, same_origin: bool) -> Result<T> {
        let req = self.http()?.request(method, format!("{}{path}", self.base_url)).json(body);
        self.json_response(req, same_origin, true)
    }

    fn json_response<T: DeserializeOwned>(&self, mut req: reqwest::blocking::RequestBuilder, same_origin: bool, with_status: bool) -> Result<T> {
        if same_origin {
            req = req.header("Sec-Fetch-Site", "same-origin");
        }
        let response = req.send()?;
        let status = response.status();
        if status.is_success() {
            return Ok(serde_json::from_reader(std::io::BufReader::new(response))?);
        }
        let text = response.text()?;
        let message = serde_json::from_str::<Value>(&text).ok()
            .and_then(|v| v["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("HTTP {status}: {text}"));
        if with_status { bail!("{status}::{message}"); }
        Err(anyhow!(message))
    }

    pub fn get_server_info(&self) -> Result<Value> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => Ok(runtime.block_on(kernel.get_server_info())),
            Driver::RemoteHttp => self.get_json("/agent/info", false),
        }
    }

    pub fn get_settings(&self) -> Result<Value> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => runtime.block_on(kernel.get_settings()),
            Driver::RemoteHttp => self.get_json("/agent/settings/data", false),
        }
    }

    pub fn list_projects(&self) -> Result<Vec<Value>> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => runtime.block_on(kernel.list_projects()),
            Driver::RemoteHttp => {
                #[derive(serde::Deserialize)]
                struct Projects { projects: Vec<Value> }
                Ok(self.get_json::<Projects>("/agent/workspaces", false)?.projects)
            }
        }
    }

    pub fn list_tasks(&self, limit: usize) -> Result<Vec<Value>> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => runtime.block_on(kernel.list_tasks(limit)),
            Driver::RemoteHttp => {
                #[derive(serde::Deserialize)]
                struct Tasks { tasks: Vec<Value> }
                Ok(self.get_json::<Tasks>(&format!("/agent/tasks?limit={limit}"), false)?.tasks)
            }
        }
    }

    pub fn get_task_events(&self, task_id: &str, after: Option<i64>) -> Result<TaskEventsPage> {
        self.get_task_events_page(task_id, after, None, None)
    }

    pub fn get_task_event_tree(&self, task: &str, node: &str, snapshot: Option<i64>, after: Option<i64>) -> Result<Value> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => {
                runtime.block_on(kernel.get_task_event_tree(task, Some(node), snapshot, after, Some(40)))
            }
            Driver::RemoteHttp => {
                let id = urlencoding::encode(task);
                let node = urlencoding::encode(node);
                let mut path = format!("/agent/tasks/{id}/event-tree?tree_id={node}&limit=40");
                if let Some(seq) = snapshot { path.push_str(&format!("&snapshot_seq={seq}")); }
                if let Some(seq) = after { path.push_str(&format!("&after_seq={seq}")); }
                self.get_json(&path, false)
            }
        }
    }

    pub fn get_task_events_page(
        &self,
        task_id: &str,
        after: Option<i64>,
        before: Option<i64>,
        limit: Option<usize>,
    ) -> Result<TaskEventsPage> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => {
                runtime.block_on(kernel.get_task_events_page(task_id, after, before, limit))
            }
            Driver::RemoteHttp => {
                let id = urlencoding::encode(task_id);
                let mut params = Vec::new();
                if let Some(seq) = after.filter(|seq| *seq >= 0) {
                    params.push(format!("after_seq={seq}"));
                }
                if let Some(seq) = before.filter(|seq| *seq >= 0) {
                    params.push(format!("before_seq={seq}"));
                }
                if let Some(lim) = limit.filter(|&l| l > 0) {
                    params.push(format!("limit={lim}"));
                }
                let path = if params.is_empty() {
                    format!("/agent/tasks/{id}/events")
                } else {
                    format!("/agent/tasks/{id}/events?{}", params.join("&"))
                };
                self.get_json(&path, false)
            }
        }
    }

    pub fn create_session(&self, workspace: Option<&str>, kind: &str) -> Result<String> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => runtime.block_on(kernel.create_session(
                workspace.filter(|s| !s.trim().is_empty()).map(str::to_owned),
                kind.to_owned(),
            )),
            Driver::RemoteHttp => {
                let mut payload = serde_json::json!({ "kind": kind });
                if let Some(ws) = workspace.filter(|s| !s.trim().is_empty()) {
                    payload["workspace"] = serde_json::json!(ws);
                }
                let res: Value = self.send_json(Method::POST, "/agent/sessions", &payload, false)?;
                res["task_id"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| anyhow!("missing task_id"))
            }
        }
    }

    pub fn send_message(&self, task_id: &str, payload: Value) -> Result<Value> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => runtime.block_on(kernel.send_message(task_id, payload)),
            Driver::RemoteHttp => {
                let id = urlencoding::encode(task_id);
                self.send_json(Method::POST, &format!("/agent/tasks/{id}/messages"), &payload, false)
            }
        }
    }

    pub fn cancel_task(&self, task_id: &str) -> Result<()> {
        match &self.driver {
            Driver::Embedded { kernel, runtime } => runtime.block_on(kernel.cancel_task(task_id)),
            Driver::RemoteHttp => {
                let id = urlencoding::encode(task_id);
                let response = self.http()?.delete(format!("{}/agent/tasks/{id}", self.base_url)).send()?;
                if response.status() != reqwest::StatusCode::NOT_FOUND { response.error_for_status()?; }
                Ok(())
            }
        }
    }

    pub async fn subscribe_task_events(&self, task_id: &str, since: i64) -> Result<EventStream> {
        if let Driver::Embedded { kernel, .. } = &self.driver {
            return Ok(Box::pin(kernel.subscribe_task_events(task_id, since).map(Ok)));
        }
        let id = urlencoding::encode(task_id);
        let response = reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(5)).build()?
            .get(format!("{}/agent/tasks/{id}/stream?since={since}&preview=true", self.base_url))
            .header("Accept", "text/event-stream").send().await?.error_for_status()?;
        let lines = StreamReader::new(response.bytes_stream().map_err(std::io::Error::other)).lines();
        Ok(Box::pin(stream::try_unfold(lines, |mut lines| async move {
            let mut event_name = String::new();
            let mut data_buf = String::new();
            while let Some(line) = lines.next_line().await? {
                if line.is_empty() {
                    if (event_name.is_empty() || event_name == "session/event") && !data_buf.is_empty() {
                        let event = serde_json::from_str(&data_buf)?;
                        return Ok(Some((event, lines)));
                    }
                    event_name.clear();
                    data_buf.clear();
                } else if let Some(name) = line.strip_prefix("event:") {
                    event_name = name.trim().to_owned();
                } else if let Some(data) = line.strip_prefix("data:") {
                    if !data_buf.is_empty() { data_buf.push('\n'); }
                    data_buf.push_str(data.strip_prefix(' ').unwrap_or(data));
                }
            }
            Ok(None)
        })))
    }
}

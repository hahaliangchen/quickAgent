//! KernelClient HTTP endpoints for chat, sessions, memory, history, blueprint KG, observer, and plugins.

use super::*;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::BufReader,
    path::{Path, PathBuf},
};

impl WorkspaceDoc {
    /// Only a complete, valid text document can be edited. Never decode an installer
    /// or an archive lossily into a writable code buffer.
    fn from_preview(path: String, bytes: &[u8], total: usize) -> Self {
        let truncated = total > Self::PREVIEW_LIMIT;
        let slice = &bytes[..bytes.len().min(Self::PREVIEW_LIMIT)];
        let decoded = match std::str::from_utf8(slice) {
            Ok(text) => Some(text),
            // A valid multibyte character may straddle the preview boundary.
            Err(e) if truncated && e.error_len().is_none() => {
                std::str::from_utf8(&slice[..e.valid_up_to()]).ok()
            }
            Err(_) => None,
        };
        let binary = decoded.is_none() || slice.contains(&0);
        let text = if binary { String::new() } else { decoded.unwrap_or_default().to_owned() };
        Self {
            path,
            version: if bytes.len() == total { compute_doc_version(bytes) } else { String::new() },
            bytes: total,
            line_ending: if text.contains("\r\n") { "crlf" } else { "lf" }.into(),
            truncated,
            binary,
            editable: !binary && !truncated,
            text,
        }
    }

    const PREVIEW_LIMIT: usize = 512 * 1024;

    fn read_preview(path: String, reader: impl std::io::Read, size: Option<u64>) -> Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        reader.take(Self::PREVIEW_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        let total = size.and_then(|n| usize::try_from(n).ok()).unwrap_or(bytes.len());
        ensure!(bytes.len() > Self::PREVIEW_LIMIT || bytes.len() == total, "文件读取不完整");
        Ok(Self::from_preview(path, &bytes, total.max(bytes.len())))
    }

    pub fn local_preview(workspace: &str, path: &str) -> Result<Self> {
        let path = path.replace('\\', "/");
        let full = resolve_workspace_file_within_root(workspace, &path)?;
        ensure!(full.is_file(), "文件不存在或无法访问");
        let file = std::fs::File::open(full)?;
        let size = file.metadata()?.len();
        Self::read_preview(path, file, Some(size))
    }
}

impl KernelClient {
    pub fn list_tasks(&self, limit: usize) -> Result<Vec<TaskItem>> {
        decode_list(self.bridge.list_tasks(limit)?)
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectItem>> {
        decode_list(self.bridge.list_projects()?)
    }

    pub fn add_project(&self, path: &str, title: Option<&str>) -> Result<ProjectItem> {
        let mut body = json!({ "path": path });
        if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
            body["title"] = json!(t);
        }
        self.send_json(reqwest::Method::POST, "/agent/workspaces", &body, false)
    }

    pub fn rename_project(&self, path: &str, title: &str) -> Result<()> {
        let _: Value = self.send_json(
            reqwest::Method::PATCH,
            "/agent/workspaces",
            &json!({ "path": path, "title": title }),
            false,
        )?;
        Ok(())
    }

    pub fn remove_project(&self, path: &str) -> Result<()> {
        let resp = self
            .http()?
            .delete(format!("{}/agent/workspaces", self.base_url))
            .json(&json!({ "path": path }))
            .send()?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status());
        }
        Ok(())
    }

    pub fn search_workspace_files(&self, query: &str) -> Result<Vec<String>> {
        let q = urlencoding::encode(query);
        let raw: Value = self.get_json(&format!("/agent/workspace/files?q={q}"), false)?;
        Ok(raw["files"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v["path"].as_str().or_else(|| v.as_str()).map(str::to_owned))
                    .take(20)
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn list_slash_commands(&self) -> Result<Vec<(String, String)>> {
        let raw: Value = self.get_json("/agent/commands", false)?;
        Ok(raw["commands"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| {
                        let name = v["name"].as_str()?.to_owned();
                        let desc = v["description"].as_str().unwrap_or("").to_owned();
                        Some((name, desc))
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn probe_image_capability(
        &self,
        revision: &str,
        provider: &str,
        model: &str,
    ) -> Result<String> {
        let raw: Value = self.send_json(
            reqwest::Method::POST,
            "/agent/settings/probe-image",
            &json!({ "revision": revision, "provider": provider, "model": model }),
            false,
        )?;
        let ok = raw["probe"]["supports_images"].as_bool().unwrap_or(false)
            || raw["probe"]["ok"].as_bool().unwrap_or(false);
        let msg = raw["probe"]["message"]
            .as_str()
            .unwrap_or(if ok { "该模型支持图像理解" } else { "探测完成（可能不支持图像）" });
        Ok(msg.to_owned())
    }

    pub fn fetch_visual_artifact_cached(
        &self,
        task_id: &str,
        artifact_id: &str,
    ) -> Result<PathBuf> {
        let cache_dir = std::env::temp_dir().join("quickagent-iced-visuals");
        let _ = std::fs::create_dir_all(&cache_dir);
        let safe_id: String = artifact_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let target = cache_dir.join(format!("{safe_id}.png"));
        if target.is_file() {
            return Ok(target);
        }
        let url = format!(
            "{}/agent/tasks/{}/visual-artifacts/{}/image",
            self.base_url,
            urlencoding::encode(task_id),
            urlencoding::encode(artifact_id),
        );
        let resp = self.http()?.get(&url).send()?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status());
        }
        let bytes = resp.bytes()?;
        std::fs::write(&target, &bytes)?;
        Ok(target)
    }

    pub fn get_server_info(&self) -> Result<ServerInfo> {
        Ok(serde_json::from_value(self.bridge.get_server_info()?)?)
    }

    pub fn update_session(&self, task_id: &str, body: Value) -> Result<()> {
        let id = urlencoding::encode(task_id);
        let _: Value = self.send_json(
            reqwest::Method::PATCH,
            &format!("/agent/sessions/{id}"),
            &body,
            false,
        )?;
        Ok(())
    }

    pub fn delete_session(&self, task_id: &str) -> Result<()> {
        let id = urlencoding::encode(task_id);
        let resp = self
            .http()?
            .delete(format!("{}/agent/sessions/{id}", self.base_url))
            .send()?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status());
        }
        Ok(())
    }

    pub fn decide_approval(&self, task_id: &str, call_id: &str, decision: &str) -> Result<()> {
        let id = urlencoding::encode(task_id);
        let _: Value = self.send_json(
            reqwest::Method::POST,
            &format!("/agent/tasks/{id}/approvals"),
            &json!({ "call_id": call_id, "decision": decision }),
            false,
        )?;
        Ok(())
    }

    pub fn get_task_events(&self, task_id: &str) -> Result<Vec<AgentEventItem>> {
        Ok(self.get_task_events_after(task_id, None)?.events)
    }

    pub fn get_task_events_after(&self, task_id: &str, after_seq: Option<i64>) -> Result<EventsPage> {
        self.get_task_events_page(task_id, after_seq, None, None)
    }

    pub fn get_task_events_tail(&self, task_id: &str, limit: usize) -> Result<EventsPage> {
        self.get_task_events_page(task_id, None, None, Some(limit))
    }

    pub fn get_task_events_page(
        &self,
        task_id: &str,
        after_seq: Option<i64>,
        before_seq: Option<i64>,
        limit: Option<usize>,
    ) -> Result<EventsPage> {
        let page = self
            .bridge
            .get_task_events_page(task_id, after_seq, before_seq, limit)?;
        Ok(EventsPage {
            metrics: page.metrics,
            events: page.events.into_iter().map(decode_event).collect::<Result<_>>()?,
            reset: page.reset,
            high_water: page.high_water,
            has_more: page.has_more,
            oldest_seq: page.oldest_seq,
        })
    }

    pub fn event_tree(&self,task:&str,args:&Value)->Result<Value> {
        self.bridge.get_task_event_tree(task,args["tree_id"].as_str().unwrap_or("session"),
            args["snapshot_seq"].as_i64(),args["after_seq"].as_i64())
    }

    pub fn get_task_event(&self, task_id: &str, seq: i64) -> Result<AgentEventItem> {
        let id = urlencoding::encode(task_id);
        let url = format!("{}/agent/tasks/{id}/events/{seq}", self.base_url);
        let response = self.http()?.get(url).send()?.error_for_status()?;
        Ok(serde_json::from_reader(BufReader::new(response))?)
    }

    pub fn get_task_frames(&self, task_id: &str) -> Result<Vec<TaskFrameItem>> {
        let id = urlencoding::encode(task_id);
        let res: Value = self.get_json(&format!("/agent/tasks/{id}/frames"), false)?;
        let list = res["frames"].as_array().cloned().unwrap_or_default();
        Ok(list
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    pub fn search_sessions(&self, query: &str) -> Result<Vec<(String, String)>> {
        let q = urlencoding::encode(query.trim());
        let raw: Value = self.get_json(&format!("/agent/sessions/search?q={q}"), false)?;
        let matches = raw["matches"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let tid = m["task_id"].as_str()?.to_owned();
                        let snippet = m["snippet"].as_str().unwrap_or("").to_owned();
                        Some((tid, snippet))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(matches)
    }

    pub fn get_task(&self, task_id: &str) -> Result<TaskItem> {
        let id = urlencoding::encode(task_id);
        self.get_json(&format!("/agent/tasks/{id}"), false)
    }

    pub fn update_task_generation(&self, task_id: &str, body: Value) -> Result<TaskItem> {
        let id = urlencoding::encode(task_id);
        self.send_json(
            reqwest::Method::PATCH,
            &format!("/agent/tasks/{id}"),
            &body,
            false,
        )
    }

    pub fn update_permission(&self, task_id: &str, mode: &str) -> Result<TaskItem> {
        let id = urlencoding::encode(task_id);
        self.send_json(
            reqwest::Method::PATCH,
            &format!("/agent/tasks/{id}"),
            &json!({"permission_mode": mode}),
            false,
        )
    }

    pub fn get_settings(&self) -> Result<SettingsSummary> {
        Ok(parse_settings_summary(&self.bridge.get_settings()?))
    }

    pub fn set_generation_options(
        &self,
        provider_id: Option<&str>,
        model_id: Option<&str>,
        reasoning_effort: Option<&str>,
        fast_mode: Option<bool>,
    ) -> Result<()> {
        let current: Value = self.get_json("/agent/settings/data", false)?;
        let revision = current["revision"].as_str().unwrap_or("").to_owned();
        let providers = current["providers"].as_array().cloned().unwrap_or_default();
        let next_provider = provider_id
            .map(str::to_owned)
            .unwrap_or_else(|| current["orchestrator_provider"].as_str().unwrap_or("").to_owned());
        let next_model = model_id
            .map(str::to_owned)
            .unwrap_or_else(|| current["orchestrator_model"].as_str().unwrap_or("").to_owned());
        let next_effort = reasoning_effort
            .map(str::to_owned)
            .unwrap_or_else(|| current["reasoning_effort"].as_str().unwrap_or("").to_owned());
        let next_fast = fast_mode.unwrap_or_else(|| current["fast_mode"].as_bool().unwrap_or(false));
        let mut payload = json!({
            "revision": revision,
            "providers": providers,
            "orchestrator_provider": if next_provider.is_empty() { Value::Null } else { json!(next_provider) },
            "orchestrator_model": if next_model.is_empty() { Value::Null } else { json!(next_model) },
            "reasoning_effort": next_effort,
            "fast_mode": next_fast,
        });
        for opt_key in [
            "bash_path",
            "pwsh_path",
            "web_search_provider",
            "visual_tool",
            "delegate_agent",
            "blueprint_archivist",
            "blueprint_archivist_mode",
            "plugin_models",
        ] {
            if let Some(v) = current.get(opt_key)
                && !v.is_null()
            {
                payload[opt_key] = v.clone();
            }
        }
        let _: Value = self.send_json(
            reqwest::Method::PUT,
            "/agent/settings/data",
            &payload,
            false,
        )?;
        Ok(())
    }

    /// Create a draft chat/code session (in-process via EmbeddedKernel when embedded).
    pub fn create_session(&self, workspace: Option<&str>, kind: &str) -> Result<String> {
        self.bridge.create_session(workspace, kind)
    }

    pub fn upload_attachment_binary(
        &self,
        task_id: &str,
        file_path: &std::path::Path,
    ) -> Result<String> {
        let name = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("attachment");
        let bytes = std::fs::read(file_path)?;
        let url = format!(
            "{}/api/session/uploadFileBinary?sessionId={}&name={}",
            self.base_url,
            urlencoding::encode(task_id),
            urlencoding::encode(name),
        );
        let resp = self
            .http()?
            .post(&url)
            .header("Content-Type", "application/octet-stream")
            .body(bytes)
            .send()?;
        let status = resp.status();
        let text = resp.text()?;
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|_| anyhow!("HTTP {status}: {text}"))?;
        if !status.is_success() || parsed["ok"].as_bool() != Some(true) {
            let msg = parsed["error"]["message"]
                .as_str()
                .or_else(|| parsed["error"].as_str())
                .unwrap_or("附件上传失败");
            bail!("{msg}");
        }
        parsed["value"]["receiptId"]
            .as_str()
            .map(str::to_owned)
            .context("missing receiptId")
    }

    pub fn send_prompt_with_attachments(
        &self,
        task_id: &str,
        prompt: &str,
        permission_mode: Option<&str>,
        paths: &[String],
        generation: Option<&ChatGeneration>,
        request_id: &str,
    ) -> Result<SendReceipt> {
        let (prompt, content) = self.prepare_prompt_attachments(task_id, prompt, paths)?;
        self.send_prompt_request(task_id, prompt_payload(&prompt, permission_mode, content, generation, request_id))
    }

    fn prepare_prompt_attachments(&self, task_id: &str, prompt: &str, paths: &[String]) -> Result<(String, Vec<Value>)> {
        ensure!(paths.len() <= 20, "单条消息最多可发送 20 个附件");
        let mut prompt = prompt.to_owned();
        let mut content = Vec::with_capacity(paths.len());
        for path in paths {
            if copied_file_link(path).is_some() {
                // Keep the reference in the user message without uploading the file itself.
                if !prompt.is_empty() {
                    prompt.push_str("\n\n");
                }
                prompt.push_str(path);
                continue;
            }
            let receipt = self.upload_attachment_binary(task_id, Path::new(path))
                .with_context(|| format!("上传附件 {}", workspace_basename(path)))?;
            content.push(json!({"type":"file","receiptId":receipt}));
        }
        Ok((prompt, content))
    }

    pub fn fetch_user_attachment(&self, task_id: &str, attachment: &UserAttachmentInfo) -> Result<PathBuf> {
        let url = attachment.download_url(task_id).context("invalid attachment reference")?;
        self.fetch_media_url_cached(&url, &attachment.name)
    }

    pub fn send_prompt(
        &self,
        task_id: &str,
        prompt: &str,
        permission_mode: Option<&str>,
        content: Vec<Value>,
        reasoning_effort: Option<&str>,
        fast_mode: bool,
    ) -> Result<()> {
        let request_id = format!("iced-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
        let generation = ChatGeneration {
            effort: reasoning_effort.unwrap_or_default().into(), fast: fast_mode,
            ..Default::default()
        };
        self.send_prompt_request(task_id, prompt_payload(prompt, permission_mode, content, Some(&generation), &request_id))
            .map(|_| ())
    }

    fn send_prompt_request(&self, task_id: &str, payload: Value) -> Result<SendReceipt> {
        Ok(serde_json::from_value(self.bridge.send_message(task_id, payload)?)?)
    }

    pub fn rewind_task(&self, task_id: &str, turn: usize) -> Result<String> {
        let id = urlencoding::encode(task_id);
        let res: Value = self.send_json(
            reqwest::Method::POST,
            &format!("/agent/tasks/{id}/rewind"),
            &json!({ "turn": turn }),
            false,
        )?;
        Ok(res["prompt"].as_str().unwrap_or("").to_owned())
    }

    pub fn add_project_note(&self, workspace: &str, note: &str) -> Result<String> {
        let res: Value = self.send_json(
            reqwest::Method::POST,
            "/agent/notes",
            &json!({ "workspace": workspace, "note": note }),
            false,
        )?;
        Ok(res["content"].as_str().unwrap_or("").to_owned())
    }

    pub fn get_project_notes(&self, workspace: &str) -> Result<String> {
        let ws = urlencoding::encode(workspace);
        let res: Value = self.get_json(&format!("/agent/notes?workspace={ws}"), false)?;
        Ok(res["content"].as_str().unwrap_or("").to_owned())
    }

    pub fn save_project_notes(&self, workspace: &str, content: &str) -> Result<String> {
        let res: Value = self.send_json(
            reqwest::Method::PUT,
            "/agent/notes",
            &json!({ "workspace": workspace, "content": content }),
            false,
        )?;
        Ok(res["content"].as_str().unwrap_or("").to_owned())
    }

    pub fn list_memories(&self, workspace: &str) -> Result<Vec<MemoryEntry>> {
        let ws = urlencoding::encode(workspace);
        let raw: Value = self.get_json(&format!("/agent/memories?workspace={ws}"), false)?;
        Ok(parse_memories_value(&raw))
    }

    pub fn update_memory(
        &self,
        workspace: &str,
        kind: &str,
        id: i64,
        summary: &str,
    ) -> Result<Vec<MemoryEntry>> {
        let raw: Value = self.send_json(
            reqwest::Method::PATCH,
            &format!("/agent/memories/{kind}/{id}"),
            &json!({ "workspace": workspace, "summary": summary }),
            false,
        )?;
        Ok(parse_memories_value(&raw))
    }

    pub fn forget_memory(&self, workspace: &str, kind: &str, id: i64) -> Result<Vec<MemoryEntry>> {
        let ws = urlencoding::encode(workspace);
        let resp = self
            .http()?
            .delete(format!(
                "{}/agent/memories/{kind}/{id}?workspace={ws}",
                self.base_url
            ))
            .send()?;
        let text = resp.text()?;
        let raw: Value = serde_json::from_str(&text).unwrap_or_default();
        Ok(parse_memories_value(&raw))
    }

    pub fn search_history_messages(
        &self,
        task_id: Option<&str>,
        q: &str,
        date: Option<&str>,
    ) -> Result<Vec<HistoryMessageItem>> {
        let mut params = vec!["limit=60".to_owned()];
        if let Some(tid) = task_id.filter(|s| !s.is_empty()) {
            params.push(format!("task_id={}", urlencoding::encode(tid)));
        }
        if !q.trim().is_empty() {
            params.push(format!("q={}", urlencoding::encode(q.trim())));
        }
        if let Some(d) = date.filter(|s| !s.is_empty()) {
            params.push(format!("date={}", urlencoding::encode(d)));
        }
        let raw: Value = self.get_json(
            &format!("/agent/history/messages?{}", params.join("&")),
            false,
        )?;
        let items = raw["items"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|it| HistoryMessageItem {
                        task_id: it["task_id"].as_str().unwrap_or("").to_owned(),
                        task_title: it["task_title"]
                            .as_str()
                            .or_else(|| it["title"].as_str())
                            .unwrap_or("会话")
                            .to_owned(),
                        role: it["role"].as_str().unwrap_or("assistant").to_owned(),
                        seq: it["seq"].as_i64().unwrap_or(0),
                        text: it["text"]
                            .as_str()
                            .or_else(|| it["snippet"].as_str())
                            .unwrap_or("")
                            .to_owned(),
                        time: it["time"].as_i64().unwrap_or(0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(items)
    }

    pub fn fetch_media_url_cached(&self, rel_url: &str, name_hint: &str) -> Result<PathBuf> {
        let full_url = if rel_url.starts_with("http://") || rel_url.starts_with("https://") {
            rel_url.to_owned()
        } else {
            format!("{}{}", self.base_url, rel_url)
        };
        let hash = compute_doc_version(full_url.as_bytes()).replace(':', "_");
        let ext = name_hint
            .rsplit_once('.')
            .map(|(_, e)| e.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "png".into());
        let dir = std::env::temp_dir().join("quickagent-iced-media-cache");
        let _ = std::fs::create_dir_all(&dir);
        let out_path = dir.join(format!("{hash}.{ext}"));
        if out_path.is_file() {
            return Ok(out_path);
        }
        let resp = self.http()?.get(&full_url).send()?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status());
        }
        let bytes = resp.bytes()?;
        std::fs::write(&out_path, &bytes)?;
        Ok(out_path)
    }

    pub fn search_history_media(
        &self,
        task_id: Option<&str>,
        kind: &str,
        q: &str,
    ) -> Result<Vec<HistoryMediaItem>> {
        let mut params = vec![format!("kind={kind}"), "limit=60".to_owned()];
        if let Some(tid) = task_id.filter(|s| !s.is_empty()) {
            params.push(format!("task_id={}", urlencoding::encode(tid)));
        }
        if !q.trim().is_empty() {
            params.push(format!("q={}", urlencoding::encode(q.trim())));
        }
        let raw: Value = self.get_json(
            &format!("/agent/history/media?{}", params.join("&")),
            false,
        )?;
        let mut items: Vec<HistoryMediaItem> = raw["items"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|it| {
                        let name = it["name"]
                            .as_str()
                            .or_else(|| it["path"].as_str())
                            .unwrap_or("媒体")
                            .to_owned();
                        let url = it["url"]
                            .as_str()
                            .or_else(|| it["download_url"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        let thumb_url = it["thumb_url"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&url)
                            .to_owned();
                        HistoryMediaItem {
                            task_id: it["task_id"].as_str().unwrap_or("").to_owned(),
                            seq: it["seq"].as_i64().unwrap_or(0),
                            name,
                            url,
                            thumb_url,
                            path: it["path"].as_str().map(str::to_owned),
                            source: it["source"].as_str().unwrap_or("").to_owned(),
                            added: it["added"].as_u64().map(|v| v as usize),
                            deleted: it["deleted"].as_u64().map(|v| v as usize),
                            bytes: it["bytes"].as_u64().unwrap_or(0),
                            local_thumb_path: None,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if kind == "images" {
            for item in items.iter_mut().take(24) {
                let target_url = if !item.thumb_url.is_empty() {
                    &item.thumb_url
                } else {
                    &item.url
                };
                if !target_url.is_empty()
                    && let Ok(p) = self.fetch_media_url_cached(target_url, &item.name)
                {
                    item.local_thumb_path = Some(p);
                }
            }
        }
        Ok(items)
    }

    pub fn get_history_dates(
        &self,
        task_id: Option<&str>,
        month: Option<&str>,
    ) -> Result<HistoryCalendarData> {
        let mut params = Vec::new();
        if let Some(tid) = task_id.filter(|s| !s.is_empty()) {
            params.push(format!("task_id={}", urlencoding::encode(tid)));
        }
        if let Some(m) = month.filter(|s| !s.is_empty()) {
            params.push(format!("month={}", urlencoding::encode(m)));
        }
        let qs = if params.is_empty() {
            String::new()
        } else {
            format!("?{}", params.join("&"))
        };
        let raw: Value = self.get_json(&format!("/agent/history/dates{qs}"), false)?;
        let mut days = Vec::new();
        if let Some(arr) = raw["days"].as_array().or_else(|| raw["dates"].as_array()) {
            for item in arr {
                if let Some(d) = item["date"].as_str() {
                    days.push((d.to_owned(), item["count"].as_u64().unwrap_or(1) as usize));
                } else if let Some(d) = item.as_str() {
                    days.push((d.to_owned(), 1));
                }
            }
        } else if let Some(obj) = raw["counts"].as_object().or_else(|| raw["days"].as_object()) {
            for (k, v) in obj {
                days.push((k.clone(), v.as_u64().unwrap_or(0) as usize));
            }
        }
        days.sort_by(|a, b| a.0.cmp(&b.0));
        let months: Vec<String> = raw["months"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let active_month = raw["month"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| months.last().cloned())
            .or_else(|| days.last().and_then(|(d, _)| d.get(..7).map(str::to_owned)))
            .unwrap_or_else(|| "2026-11".to_owned());
        Ok(HistoryCalendarData {
            month: active_month,
            months,
            days,
        })
    }

    pub fn get_full_settings(&self) -> Result<FullSettingsData> {
        let raw: Value = self.get_json("/agent/settings/data", false)?;
        Ok(parse_full_settings(raw))
    }

    pub fn save_full_settings(&self, payload: &Value) -> Result<FullSettingsData> {
        match self.send_json::<Value>(
            reqwest::Method::PUT,
            "/agent/settings/data",
            payload,
            false,
        ) {
            Ok(raw) => Ok(parse_full_settings(raw)),
            Err(err) => {
                let msg = format!("{err:#}");
                let is_conflict = msg.contains("409")
                    || msg.contains("settings changed since this page loaded");
                if !is_conflict {
                    return Err(err);
                }
                let latest: Value = self.get_json("/agent/settings/data", false)?;
                let mut retried = payload.clone();
                if let (Some(obj), Some(rev)) = (retried.as_object_mut(), latest.get("revision")) {
                    obj.insert("revision".into(), rev.clone());
                }
                let raw: Value = self.send_json(
                    reqwest::Method::PUT,
                    "/agent/settings/data",
                    &retried,
                    false,
                )?;
                Ok(parse_full_settings(raw))
            }
        }
    }

    pub fn discover_provider_models(
        &self,
        id: &str,
        url: &str,
        api_type: Option<&str>,
        api_key: Option<&str>,
    ) -> Result<Vec<String>> {
        let mut body = json!({ "id": id, "url": url });
        if let Some(proto) = api_type.filter(|s| !s.trim().is_empty()) {
            body["api_type"] = json!(proto.trim());
        }
        if let Some(key) = api_key.filter(|s| !s.trim().is_empty()) {
            body["api_key"] = json!(key.trim());
        }
        let res: Value = self.send_json(
            reqwest::Method::POST,
            "/agent/settings/discover",
            &body,
            false,
        )?;
        Ok(res["models"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn cancel_task(&self, task_id: &str) -> Result<()> {
        self.bridge.cancel_task(task_id)
    }

    pub fn read_workspace_doc(&self, task_id: &str, rel_path: &str) -> Result<WorkspaceDoc> {
        let (path, response) = self.workspace_doc_response(task_id, rel_path)?;
        let bytes = response.bytes()?;
        Ok(WorkspaceDoc::from_preview(path, &bytes, bytes.len()))
    }

    pub fn read_workspace_preview(&self, task_id: &str, rel_path: &str) -> Result<WorkspaceDoc> {
        let (path, response) = self.workspace_doc_response(task_id, rel_path)?;
        let size = response.content_length();
        WorkspaceDoc::read_preview(path, response, size)
    }

    fn workspace_doc_response(
        &self,
        task_id: &str,
        rel_path: &str,
    ) -> Result<(String, reqwest::blocking::Response)> {
        let id = urlencoding::encode(task_id);
        let normalized_rel = rel_path.replace('\\', "/");
        let path = urlencoding::encode(&normalized_rel);
        let url = format!("{}/agent/tasks/{id}/workspace-file?path={path}", self.base_url);
        let resp = self.http()?.get(&url).send()?;
        let status = resp.status();
        if !status.is_success() {
            if status == reqwest::StatusCode::NOT_FOUND {
                bail!("文件不存在或当前会话无法访问，请在系统文件管理器中确认位置。");
            }
            let err_text = resp.text().unwrap_or_default();
            bail!("HTTP {status}: {err_text}");
        }
        Ok((normalized_rel, resp))
    }

    /// Download a visual artifact image to a stable local cache path for `VisualEvidenceStrip` & `ImageLightbox`.
    pub fn download_visual_artifact_to_cache(
        &self,
        task_id: &str,
        artifact_id: &str,
    ) -> Result<PathBuf> {
        let dir = std::env::temp_dir().join("quickagent-visuals");
        let _ = std::fs::create_dir_all(&dir);
        let safe_tid: String = task_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let safe_aid: String = artifact_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let cache_path = dir.join(format!("{safe_tid}_{safe_aid}.png"));
        if cache_path.is_file() && std::fs::metadata(&cache_path).is_ok_and(|m| m.len() > 0) {
            return Ok(cache_path);
        }
        let tid = urlencoding::encode(task_id);
        let aid = urlencoding::encode(artifact_id);
        let url = format!(
            "{}/agent/tasks/{tid}/visual-artifacts/{aid}/image",
            self.base_url
        );
        let resp = self.http()?.get(&url).send()?;
        if !resp.status().is_success() {
            bail!("HTTP {} fetching visual artifact", resp.status());
        }
        let bytes = resp.bytes()?;
        if bytes.is_empty() {
            bail!("empty visual artifact");
        }
        std::fs::write(&cache_path, &bytes)?;
        Ok(cache_path)
    }

    /// Download raw bytes of a workspace file from the kernel (supports binary assets like PPTX/PDF/PNG).
    pub fn download_workspace_file_bytes(&self, task_id: &str, rel_path: &str) -> Result<Vec<u8>> {
        let id = urlencoding::encode(task_id);
        let normalized_rel = rel_path.replace('\\', "/");
        let path = urlencoding::encode(&normalized_rel);
        let url = format!("{}/agent/tasks/{id}/workspace-file?path={path}", self.base_url);
        let resp = self.http()?.get(&url).send()?;
        let status = resp.status();
        if !status.is_success() {
            let err_text = resp.text().unwrap_or_default();
            bail!("HTTP {status}: {err_text}");
        }
        Ok(resp.bytes()?.to_vec())
    }

    /// Download raw bytes from a kernel-relative media/attachment URL (e.g. `/agent/tasks/...`).
    pub fn download_kernel_url_bytes(&self, relative_or_abs_url: &str) -> Result<Vec<u8>> {
        let trimmed = relative_or_abs_url.trim();
        let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_owned()
        } else {
            let base = self.base_url.trim_end_matches('/');
            let suffix = trimmed.trim_start_matches('/');
            format!("{base}/{suffix}")
        };
        let resp = self.http()?.get(&url).send()?;
        let status = resp.status();
        if !status.is_success() {
            let err_text = resp.text().unwrap_or_default();
            bail!("HTTP {status}: {err_text}");
        }
        Ok(resp.bytes()?.to_vec())
    }

    pub fn patch_workspace_doc(
        &self,
        workspace_root: Option<&str>,
        rel_path: &str,
        base_version: &str,
        next_text: &str,
        force: bool,
    ) -> Result<PatchDocResponse> {
        let ws = workspace_root
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("当前会话未绑定工作区，无法保存文件")?;
        let target = resolve_workspace_file_within_root(ws, rel_path)?;
        if !force && !base_version.is_empty() && target.is_file() {
            let existing = std::fs::read(&target)?;
            let current_ver = compute_doc_version(&existing);
            if current_ver != base_version {
                bail!("409 Conflict: 文件已被外部修改（当前版本 {current_ver} != 基础版本 {base_version}）");
            }
        }
        let next_bytes = next_text.as_bytes();
        std::fs::write(&target, next_bytes)?;
        let line_ending = if next_text.contains("\r\n") { "crlf" } else { "lf" }.to_owned();
        Ok(PatchDocResponse {
            version: compute_doc_version(next_bytes),
            bytes: next_bytes.len(),
            line_ending,
        })
    }

    pub fn get_blueprint_kg(&self, workspace_root: &str) -> Result<BlueprintKgResponse> {
        let ws = urlencoding::encode(workspace_root);
        let kg_raw: Value = self.get_json(&format!("/api/blueprint/kg?workspace_root={ws}"), true)?;

        // Best-effort read of legacy graph coordinates so manually positioned legacy entities keep their layout.
        let mut primary_graph_id: Option<String> = None;
        let mut node_coords: std::collections::HashMap<String, (f32, f32)> =
            std::collections::HashMap::new();
        if let Ok(state) = self.get_json::<Value>(&format!("/api/blueprint/state?workspace_root={ws}"), true) {
            if let Some(graphs) = state["graphs"].as_array() {
                for g in graphs.iter().take(6) {
                    let Some(gid) = g["id"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    if primary_graph_id.is_none() {
                        primary_graph_id = Some(gid.to_owned());
                    }
                    let egid = urlencoding::encode(gid);
                    if let Ok(detail) = self.get_json::<Value>(
                        &format!("/api/blueprint/graph/{egid}?workspace_root={ws}"),
                        true,
                    ) {
                        if let Some(g_nodes) = detail["graph"]["nodes"]
                            .as_array()
                            .or_else(|| detail["nodes"].as_array())
                        {
                            for gn in g_nodes {
                                if let (Some(eid), Some(x), Some(y)) = (
                                    gn["entity_id"].as_str(),
                                    gn["x"].as_f64(),
                                    gn["y"].as_f64(),
                                ) {
                                    node_coords.entry(eid.to_owned()).or_insert((x as f32, y as f32));
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(parse_blueprint_kg_response(&kg_raw, &node_coords, primary_graph_id))
    }

    pub fn get_blueprint_source(
        &self,
        workspace_root: &str,
        file_path: &str,
        line_start: usize,
        line_end: usize,
    ) -> Result<String> {
        let ws = urlencoding::encode(workspace_root);
        let fp = urlencoding::encode(file_path);
        let ls = line_start.max(1);
        let le = line_end.max(ls).min(ls + 120);
        let val: Value = self.get_json(
            &format!(
                "/api/blueprint/source?workspace_root={ws}&file_path={fp}&line_start={ls}&line_end={le}&context_lines=4"
            ),
            true,
        )?;
        let lines = val["lines"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|l| {
                        let ln = l["line"].as_u64().unwrap_or(0);
                        let txt = l["text"].as_str().unwrap_or("");
                        format!("{ln:>4} | {txt}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if lines.is_empty() {
            Ok(serde_json::to_string_pretty(&val).unwrap_or_default())
        } else {
            Ok(lines)
        }
    }

    pub fn save_blueprint_graph_layout(
        &self,
        workspace_root: &str,
        graph_id: &str,
        nodes: &[(String, f32, f32)],
    ) -> Result<()> {
        let ws = urlencoding::encode(workspace_root);
        let gid = urlencoding::encode(graph_id);
        let arr: Vec<Value> = nodes
            .iter()
            .map(|(eid, x, y)| json!({ "entity_id": eid, "x": (*x as f64).round(), "y": (*y as f64).round() }))
            .collect();
        let _: Value = self.send_json(
            reqwest::Method::PUT,
            &format!("/api/blueprint/graph/{gid}/layout?workspace_root={ws}"),
            &json!({ "nodes": arr }),
            true,
        )?;
        Ok(())
    }

    pub fn upsert_blueprint_entity(
        &self,
        workspace_root: &str,
        id: &str,
        name: &str,
        kind: &str,
        file_path: Option<&str>,
        summary: &str,
    ) -> Result<()> {
        let ws = urlencoding::encode(workspace_root);
        let entity = json!({
            "id": id,
            "name": name,
            "kind": kind,
            "traits": [],
            "file_path": file_path.filter(|s| !s.trim().is_empty()),
            "summary": summary,
            "properties": [],
            "ports": []
        });
        let _: Value = self.send_json(
            reqwest::Method::PUT,
            &format!("/api/blueprint/entities?workspace_root={ws}"),
            &json!({ "entities": [entity] }),
            true,
        )?;
        Ok(())
    }

    pub fn delete_blueprint_entity(&self, workspace_root: &str, entity_id: &str) -> Result<()> {
        let ws = urlencoding::encode(workspace_root);
        let eid = urlencoding::encode(entity_id);
        let _: Value = self.send_json(
            reqwest::Method::DELETE,
            &format!("/api/blueprint/entities/{eid}?workspace_root={ws}"),
            &json!({}),
            true,
        )?;
        Ok(())
    }

    pub fn save_blueprint_module(
        &self,
        workspace_root: &str,
        namespace: &str,
        code: &str,
    ) -> Result<BlueprintModule> {
        let ws = urlencoding::encode(workspace_root);
        let raw: Value = self.send_json(
            reqwest::Method::PUT,
            &format!("/api/blueprint/modules?workspace_root={ws}"),
            &json!({ "namespace": namespace, "code": code }),
            true,
        )?;
        Ok(parse_blueprint_module(&raw))
    }

    pub fn delete_blueprint_module(&self, workspace_root: &str, namespace: &str) -> Result<()> {
        let ws = urlencoding::encode(workspace_root);
        let ns = urlencoding::encode(namespace);
        let _: Value = self.send_json(
            reqwest::Method::DELETE,
            &format!("/api/blueprint/modules?workspace_root={ws}&namespace={ns}"),
            &json!({}),
            true,
        )?;
        Ok(())
    }

    pub fn upsert_blueprint_relation(
        &self,
        workspace_root: &str,
        source_entity: &str,
        target_entity: &str,
        relation: &str,
        label: &str,
    ) -> Result<()> {
        let ws = urlencoding::encode(workspace_root);
        let rel = if relation.trim().is_empty() {
            "calls"
        } else {
            relation.trim()
        };
        let id = format!(
            "rel-{}-{}-{}",
            source_entity.replace('.', "_"),
            rel,
            target_entity.replace('.', "_")
        );
        let _: Value = self.send_json(
            reqwest::Method::PUT,
            &format!("/api/blueprint/relations?workspace_root={ws}"),
            &json!({
                "relations": [{
                    "id": id,
                    "source_entity": source_entity,
                    "target_entity": target_entity,
                    "relation": rel,
                    "label": if label.trim().is_empty() { rel } else { label.trim() },
                    "severity": "info"
                }],
                "replace_all": false
            }),
            true,
        )?;
        Ok(())
    }

    pub fn delete_blueprint_relation(&self, workspace_root: &str, id: &str) -> Result<()> {
        let ws = urlencoding::encode(workspace_root);
        let rid = urlencoding::encode(id);
        let _: Value = self.send_json(
            reqwest::Method::DELETE,
            &format!("/api/blueprint/relations?workspace_root={ws}&id={rid}"),
            &json!({}),
            true,
        )?;
        Ok(())
    }

    pub fn get_observer_state(&self, watched_task_id: &str) -> Result<ObserverStateResponse> {
        let wid = urlencoding::encode(watched_task_id);
        self.get_json(&format!("/api/blueprint/observer/state?watched_task_id={wid}"), true)
    }

    pub fn get_observer_config(&self) -> Result<ObserverConfig> {
        let res: ObserverConfigWrap = self.get_json("/api/blueprint/observer/config", true)?;
        Ok(res.config)
    }

    pub fn patch_observer_config(&self, patch: Value) -> Result<ObserverConfig> {
        let res: ObserverConfigWrap = self.send_json(
            reqwest::Method::PUT,
            "/api/blueprint/observer/config",
            &patch,
            true,
        )?;
        Ok(res.config)
    }

    pub fn trigger_observer_inspect(&self, watched_task_id: &str, trigger_kind: &str) -> Result<String> {
        let res: Value = self.send_json(
            reqwest::Method::POST,
            "/api/blueprint/observer/inspect",
            &json!({ "watched_task_id": watched_task_id, "trigger_kind": trigger_kind }),
            true,
        )?;
        Ok(res["observer_task_id"].as_str().unwrap_or("").to_owned())
    }

    pub fn send_observer_chat(&self, watched_task_id: &str, prompt: &str) -> Result<String> {
        let res: Value = self.send_json(
            reqwest::Method::POST,
            "/api/blueprint/observer/chat",
            &json!({ "watched_task_id": watched_task_id, "message": prompt }),
            true,
        )?;
        Ok(res["observer_task_id"].as_str().unwrap_or("").to_owned())
    }

    pub fn dismiss_observer_suggestion(
        &self,
        watched_task_id: &str,
        suggestion_id: &str,
    ) -> Result<ObserverLink> {
        let res: Value = self.send_json(
            reqwest::Method::POST,
            "/api/blueprint/observer/dismiss",
            &json!({ "watched_task_id": watched_task_id, "suggestion_id": suggestion_id }),
            true,
        )?;
        Ok(serde_json::from_value(res["link"].clone()).unwrap_or_default())
    }

    pub fn update_observer_goal(
        &self,
        watched_task_id: &str,
        op: &str,
        goal: Option<&str>,
        max_auto_turns: Option<i64>,
    ) -> Result<ObserverLink> {
        let mut payload = json!({ "watched_task_id": watched_task_id, "op": op });
        if let Some(g) = goal {
            payload["goal"] = json!(g);
        }
        if let Some(m) = max_auto_turns {
            payload["max_auto_turns"] = json!(m);
        }
        let res: Value = self.send_json(
            reqwest::Method::POST,
            "/api/blueprint/observer/goal",
            &payload,
            true,
        )?;
        Ok(serde_json::from_value(res["link"].clone()).unwrap_or_default())
    }

    pub fn reset_observer_session(&self, watched_task_id: &str) -> Result<()> {
        let _: Value = self.send_json(
            reqwest::Method::POST,
            "/api/blueprint/observer/reset",
            &json!({ "watched_task_id": watched_task_id }),
            true,
        )?;
        Ok(())
    }

    pub fn interject_task(&self, task_id: &str, text: &str) -> Result<()> {
        self.interject_with_attachments(task_id, text, &[], "").map(|_| ())
    }

    pub fn interject_with_attachments(
        &self, task_id: &str, text: &str, paths: &[String], request_id: &str,
    ) -> Result<SendReceipt> {
        let (text, content) = self.prepare_prompt_attachments(task_id, text, paths)?;
        let id = urlencoding::encode(task_id);
        let mut payload = json!({ "text": text, "content": content });
        if !request_id.is_empty() { payload["requestId"] = json!(request_id); }
        self.send_json(reqwest::Method::POST, &format!("/agent/tasks/{id}/interjections"), &payload, false)
    }

    pub fn get_change_diff(&self, task_id: &str, turn: usize, path: &str) -> Result<FileDiff> {
        let id = urlencoding::encode(task_id);
        let p = urlencoding::encode(path);
        self.get_json(
            &format!("/agent/tasks/{id}/changes/{turn}/files/0?path={p}"),
            false,
        )
    }

    pub fn undo_turn_changes(&self, task_id: &str, turn: usize) -> Result<()> {
        let id = urlencoding::encode(task_id);
        let _: Value = self.send_json(
            reqwest::Method::POST,
            &format!("/agent/tasks/{id}/changes/{turn}/undo"),
            &json!({}),
            false,
        )?;
        Ok(())
    }

    pub fn get_plugins_inventory(&self) -> Result<PluginsInventory> {
        let plugins_raw: Value = self.get_json("/agent/plugins", false).unwrap_or_default();
        let pkg_raw: Value = self
            .get_json("/agent/skill-packages", false)
            .unwrap_or_default();

        let plugins = plugins_raw["plugins"]
            .as_array()
            .map(|arr| {
                let str_vec = |v: &Value| -> Vec<String> {
                    v.as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| {
                                    x.as_str()
                                        .or_else(|| x["id"].as_str())
                                        .or_else(|| x["name"].as_str())
                                        .map(str::to_owned)
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                arr.iter()
                    .map(|p| PluginSummary {
                        name: p["name"]
                            .as_str()
                            .or_else(|| p["id"].as_str())
                            .unwrap_or("plugin")
                            .to_owned(),
                        status: p["status"].as_str().unwrap_or("active").to_owned(),
                        description: p["description"].as_str().unwrap_or("").to_owned(),
                        dependencies: str_vec(
                            p.get("inject")
                                .or_else(|| p.get("dependencies"))
                                .or_else(|| p.get("requires"))
                                .unwrap_or(&Value::Null),
                        ),
                        provides: str_vec(p.get("provides").unwrap_or(&Value::Null)),
                        slots: str_vec(
                            p.get("slots")
                                .or_else(|| p.get("ui_slots"))
                                .unwrap_or(&Value::Null),
                        ),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mcp_servers = plugins_raw["mcp_servers"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|m| McpSummary {
                        id: m["id"]
                            .as_str()
                            .or_else(|| m["name"].as_str())
                            .unwrap_or("mcp")
                            .to_owned(),
                        name: m["name"].as_str().unwrap_or("mcp").to_owned(),
                        library: m["library"].as_str().unwrap_or("").to_owned(),
                        enabled: m["enabled"].as_bool().unwrap_or(true),
                        status: m["status"].as_str().unwrap_or("disconnected").to_owned(),
                        transport: m["transport"].as_str().unwrap_or("stdio").to_owned(),
                        tool_count: m["tool_count"].as_u64().unwrap_or(0) as usize,
                        last_error: m["last_error"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let packages: Vec<SkillPackageSummary> = pkg_raw["packages"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|pk| {
                        let id = pk["id"].as_str().unwrap_or("").to_owned();
                        let title = pk["title"]
                            .as_str()
                            .or_else(|| pk["name"].as_str())
                            .or_else(|| pk["id"].as_str())
                            .unwrap_or("skill")
                            .to_owned();
                        let tools = pk["tools"]
                            .as_array()
                            .map(|t| {
                                t.iter()
                                    .filter_map(|v| {
                                        v.as_str()
                                            .or_else(|| v["name"].as_str())
                                            .map(str::to_owned)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let pages = pk["pages"]
                            .as_array()
                            .map(|ps| {
                                ps.iter()
                                    .filter_map(|pg| {
                                        let pid = pg["id"].as_str()?.to_owned();
                                        Some(SkillPageInfo {
                                            id: pid.clone(),
                                            title: pg["title"]
                                                .as_str()
                                                .unwrap_or(&pid)
                                                .to_owned(),
                                            renderer: pg["renderer"]
                                                .as_str()
                                                .unwrap_or("html")
                                                .to_owned(),
                                            available: pg["available"].as_bool().unwrap_or(true),
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        SkillPackageSummary {
                            id: id.clone(),
                            name: pk["name"]
                                .as_str()
                                .or_else(|| pk["title"].as_str())
                                .unwrap_or(&id)
                                .to_owned(),
                            title,
                            description: pk["description"].as_str().unwrap_or("").to_owned(),
                            enabled: pk["enabled"].as_bool().unwrap_or(true),
                            origin: pk["origin"].as_str().unwrap_or("external").to_owned(),
                            scope: pk["scope"].as_u64(),
                            remote: pk["remote"].as_bool().unwrap_or(false),
                            mcp: pk["mcp"].as_bool().unwrap_or(false),
                            tools,
                            pages,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let daily_report_available = packages.iter().any(|pkg| {
            pkg.id == "daily-report" && pkg.enabled && !pkg.remote
        }) && self.get_json::<Value>("/api/daily-report/status", false)
            .is_ok_and(|status| status["session"]["logged_in"].is_boolean());

        Ok(PluginsInventory {
            plugins,
            mcp_servers,
            packages,
            daily_report_available,
        })
    }

    pub fn get_skills_inventory(&self, workspace: Option<&str>) -> Result<SkillsInventoryResponse> {
        let mut url = "/agent/skills".to_owned();
        if let Some(ws) = workspace.map(str::trim).filter(|s| !s.is_empty()) {
            url.push_str("?workspace=");
            url.push_str(&urlencoding::encode(ws));
        }
        let val: Value = self.get_json(&url, false)?;
        Ok(serde_json::from_value(val)?)
    }

    pub fn toggle_installed_skill(
        &self,
        skill_dir: &str,
        enabled: bool,
        workspace: Option<&str>,
    ) -> Result<()> {
        let body = json!({
            "skill_dir": skill_dir,
            "enabled": enabled,
            "workspace": workspace,
        });
        let _: Value = self.send_json(reqwest::Method::POST, "/agent/skills/toggle", &body, false)?;
        Ok(())
    }

    pub fn delete_installed_skill(&self, skill_dir: &str, workspace: Option<&str>) -> Result<()> {
        let body = json!({
            "skill_dir": skill_dir,
            "workspace": workspace,
        });
        let _: Value = self.send_json(reqwest::Method::POST, "/agent/skills/delete", &body, false)?;
        Ok(())
    }

    pub fn import_local_skill(
        &self,
        source_path: &str,
        scope: &str,
        workspace: Option<&str>,
    ) -> Result<Vec<InstalledSkillEntry>> {
        let body = json!({
            "source_path": source_path,
            "scope": scope,
            "workspace": workspace,
        });
        let val: Value =
            self.send_json(reqwest::Method::POST, "/agent/skills/import-local", &body, false)?;
        Ok(serde_json::from_value(val["imported"].clone()).unwrap_or_default())
    }

    pub fn get_skill_market_catalog(
        &self,
        source_id: &str,
        refresh: bool,
        workspace: Option<&str>,
    ) -> Result<MarketCatalogResponse> {
        let mut url = format!(
            "/agent/skills/market?source_id={}&refresh={}",
            urlencoding::encode(source_id),
            if refresh { "true" } else { "false" }
        );
        if let Some(ws) = workspace.map(str::trim).filter(|s| !s.is_empty()) {
            url.push_str("&workspace=");
            url.push_str(&urlencoding::encode(ws));
        }
        let val: Value = self.get_json(&url, false)?;
        Ok(serde_json::from_value(val)?)
    }

    pub fn add_skill_market_source(
        &self,
        name: &str,
        url: &str,
        branch: &str,
    ) -> Result<Vec<SkillMarketSource>> {
        let body = json!({
            "name": name,
            "url": url,
            "branch": branch,
        });
        let val: Value =
            self.send_json(reqwest::Method::POST, "/agent/skills/market/sources", &body, false)?;
        Ok(serde_json::from_value(val["sources"].clone()).unwrap_or_default())
    }

    pub fn remove_skill_market_source(&self, id: &str) -> Result<Vec<SkillMarketSource>> {
        let enc = urlencoding::encode(id);
        let val: Value = self.send_json(
            reqwest::Method::DELETE,
            &format!("/agent/skills/market/sources/{enc}"),
            &json!({}),
            false,
        )?;
        Ok(serde_json::from_value(val["sources"].clone()).unwrap_or_default())
    }

    pub fn install_market_skill(
        &self,
        item: &MarketSkillItem,
        scope: &str,
        workspace: Option<&str>,
    ) -> Result<InstalledSkillEntry> {
        let body = json!({
            "source_id": item.source_id,
            "repo_dir": item.repo_dir,
            "skill_md_path": item.skill_md_path,
            "slug": item.slug,
            "scope": scope,
            "workspace": workspace,
        });
        let val: Value =
            self.send_json(reqwest::Method::POST, "/agent/skills/market/install", &body, false)?;
        Ok(serde_json::from_value(val["installed"].clone())?)
    }

    pub fn plugin_session(&self, id: &str, payload: &Value) -> Result<Value> {
        let enc = urlencoding::encode(id);
        self.send_json(
            reqwest::Method::POST,
            &format!("/agent/skill-packages/{enc}/session"),
            payload,
            true,
        )
    }

    pub fn plugin_service(&self, id: &str, payload: &Value) -> Result<Value> {
        let enc = urlencoding::encode(id);
        self.send_json(
            reqwest::Method::POST,
            &format!("/agent/skill-packages/{enc}/service"),
            payload,
            true,
        )
    }

    pub fn call_skill_tool(&self, id: &str, tool_name: &str, payload: &Value) -> Result<Value> {
        let enc_id = urlencoding::encode(id);
        let enc_tool = urlencoding::encode(tool_name);
        self.send_json(
            reqwest::Method::POST,
            &format!("/agent/skill-packages/{enc_id}/tools/{enc_tool}"),
            payload,
            true,
        )
    }

    pub fn install_skill_package(&self, path: &str) -> Result<()> {
        let _: Value = self.send_json(
            reqwest::Method::POST,
            "/agent/skill-packages",
            &json!({ "path": path }),
            false,
        )?;
        Ok(())
    }

    pub fn connect_remote_skill_package(&self, url: &str, token: &str) -> Result<()> {
        let _: Value = self.send_json(
            reqwest::Method::POST,
            "/agent/skill-packages/remote",
            &json!({ "url": url, "token": token }),
            false,
        )?;
        Ok(())
    }

    pub fn set_skill_package_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let enc = urlencoding::encode(id);
        let _: Value = self.send_json(
            reqwest::Method::POST,
            &format!("/agent/skill-packages/{enc}/enabled"),
            &json!({ "enabled": enabled }),
            false,
        )?;
        Ok(())
    }

    pub fn reload_skill_package(&self, id: &str) -> Result<()> {
        let enc = urlencoding::encode(id);
        let _: Value = self.send_json(
            reqwest::Method::POST,
            &format!("/agent/skill-packages/{enc}/reload"),
            &json!({}),
            false,
        )?;
        Ok(())
    }

    pub fn remove_skill_package(&self, id: &str) -> Result<()> {
        let enc = urlencoding::encode(id);
        let resp = self
            .http()?
            .delete(format!("{}/agent/skill-packages/{enc}", self.base_url))
            .send()?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status());
        }
        Ok(())
    }

    pub fn list_recent_office_docs(&self, workspace: Option<&str>) -> Result<Vec<OfficeRecentDoc>> {
        let qs = workspace
            .filter(|s| !s.is_empty())
            .map(|ws| format!("?workspace={}", urlencoding::encode(ws)))
            .unwrap_or_default();
        let raw: Value = self.get_json(&format!("/agent/office/recent-docs{qs}"), false)?;
        let items = raw["items"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|it| OfficeRecentDoc {
                        path: it["path"].as_str().unwrap_or("").to_owned(),
                        name: it["name"]
                            .as_str()
                            .or_else(|| it["filename"].as_str())
                            .unwrap_or("doc")
                            .to_owned(),
                        slot_id: it["slot_id"]
                            .as_str()
                            .or_else(|| it["slotId"].as_str())
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                match it["ext"].as_str().unwrap_or("").to_ascii_lowercase().as_str() {
                                    "docx" => "word",
                                    "xlsx" | "csv" => "excel",
                                    "pptx" => "ppt",
                                    "pdf" => "pdf",
                                    "md" | "markdown" => "markdown",
                                    "db" | "sqlite" | "sqlite3" => "database",
                                    "svg" | "qdesign" => "design",
                                    "dcm" => "medical",
                                    "nes" => "nes",
                                    _ => "",
                                }
                                .to_owned()
                            }),
                        file_url: it["url"]
                            .as_str()
                            .or_else(|| it["fileUrl"].as_str())
                            .unwrap_or("")
                            .to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(items)
    }

    pub fn reveal_office_folder(&self, path: &str) -> Result<()> {
        let _: Value = self.send_json(
            reqwest::Method::POST,
            "/agent/office/reveal-folder",
            &json!({ "path": path }),
            false,
        )?;
        Ok(())
    }

    pub fn open_plugin_native_ui(
        &self,
        owner: &str,
        page: Option<&str>,
        workspace: Option<&str>,
        file: Option<&str>,
        theme: &str,
    ) -> Result<Value> {
        let endpoint = format!(
            "/agent/skill-packages/{}/open-native-ui",
            urlencoding::encode(owner)
        );
        self.send_json(
            reqwest::Method::POST,
            &endpoint,
            &json!({
                "page": page,
                "workspace": workspace,
                "file": file,
                "theme": theme,
            }),
            false,
        )
    }

    pub fn list_studio_contexts(&self) -> Result<Vec<ExternalStudioContext>> {
        let raw: Value = self.get_json("/agent/skill-packages/studio-contexts", false)?;
        let mut items = Vec::new();
        if let Some(map) = raw["contexts"].as_object() {
            for (plugin_id, val) in map {
                let prompt_text = val["prompt_text"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                if prompt_text.is_empty() {
                    continue;
                }
                let badge = val["badge"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(plugin_id)
                    .to_owned();
                let detail = val["detail"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&badge)
                    .to_owned();
                let updated_at_ms = val["updated_at_ms"].as_u64().unwrap_or(0);
                items.push(ExternalStudioContext {
                    plugin_id: plugin_id.clone(),
                    badge,
                    detail,
                    prompt_text,
                    updated_at_ms,
                });
            }
        }
        items.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
        Ok(items)
    }

    pub fn clear_studio_context(&self, plugin_id: &str) -> Result<()> {
        let endpoint = format!(
            "/agent/skill-packages/{}/studio-context",
            urlencoding::encode(plugin_id)
        );
        let _: Value = self.send_json(reqwest::Method::DELETE, &endpoint, &json!({}), false)?;
        Ok(())
    }

}

fn decode_list<T: serde::de::DeserializeOwned>(rows: Vec<Value>) -> Result<Vec<T>> {
    rows.into_iter().map(|row| Ok(serde_json::from_value(row)?)).collect()
}

pub fn decode_event(event: quickagent_bridge::TaskEvent) -> Result<AgentEventItem> {
    Ok(AgentEventItem {
        seq: event.seq,
        time: event.time,
        event_type: event.kind,
        data: serde_json::from_str(event.data.get())?,
    })
}

#[cfg(test)]
mod settings_conflict_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn save_full_settings_refreshes_revision_and_retries_on_409_conflict() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for step in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut content_len = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':')
                        && k.eq_ignore_ascii_case("content-length")
                    {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body_bytes = vec![0u8; content_len];
                if content_len > 0 {
                    reader.read_exact(&mut body_bytes).unwrap();
                }
                let (status, resp_body) = match step {
                    0 => {
                        assert!(request_line.starts_with("PUT /agent/settings/data "));
                        let body: Value = serde_json::from_slice(&body_bytes).unwrap();
                        assert_eq!(body["revision"], "stale-rev");
                        (
                            "409 Conflict",
                            "settings changed since this page loaded; reload before saving".to_owned(),
                        )
                    }
                    1 => {
                        assert!(request_line.starts_with("GET /agent/settings/data "));
                        (
                            "200 OK",
                            json!({ "revision": "fresh-rev", "providers": [] }).to_string(),
                        )
                    }
                    _ => {
                        assert!(request_line.starts_with("PUT /agent/settings/data "));
                        let body: Value = serde_json::from_slice(&body_bytes).unwrap();
                        assert_eq!(body["revision"], "fresh-rev");
                        assert_eq!(body["providers"][0]["id"], "deepseek");
                        ("200 OK", body.to_string())
                    }
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                )
                .unwrap();
            }
        });

        let client = KernelClient::test_client_at(&format!("http://{addr}"));
        let saved = client
            .save_full_settings(&json!({
                "revision": "stale-rev",
                "providers": [{ "id": "deepseek", "models": ["deepseek-v4.1-flash-1214"] }]
            }))
            .unwrap();
        assert_eq!(saved.raw["revision"], "fresh-rev");
        assert_eq!(saved.providers.len(), 1);
        assert_eq!(saved.providers[0].id, "deepseek");
        server.join().unwrap();
    }
}

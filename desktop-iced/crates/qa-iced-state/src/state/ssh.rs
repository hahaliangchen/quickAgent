//! SSH workbench UI state, human Oh My Zsh tabs, and AI live stream cards.

use super::*;
use crate::kernel::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshTermLineKind {
    Prompt,
    Output,
    Error,
    Info,
}

#[derive(Debug, Clone)]
pub struct SshTermLine {
    pub kind: SshTermLineKind,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct SshServerModalState {
    pub editing_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub auth_type: String,
    pub key_path: String,
    pub secret: String,
    pub env_tier: String,
    pub default_dir: String,
    pub notes: String,
    pub saving: bool,
}

pub fn is_ssh_exec_tool(name: &str) -> bool {
    matches!(name, "ssh__exec" | "ssh_exec" | "ssh_run" | "ssh_command")
}

#[derive(Debug, Clone)]
pub struct SshCommandCard {
    pub seq: i64,
    pub is_ai: bool,
    pub tool_name: String,
    pub server_id: String,
    pub host_label: String,
    pub cwd: String,
    pub git_branch: Option<String>,
    pub git_dirty: bool,
    pub command: String,
    pub output_ansi: String,
    pub stderr_ansi: String,
    pub running: bool,
    pub exit_code: Option<i32>,
    #[allow(dead_code)]
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct SshHumanTab {
    pub id: u64,
    pub tab_key: String,
    pub server_id: String,
    pub cwd: String,
    pub last_exit_code: i32,
    pub git_branch: Option<String>,
    pub git_dirty: bool,
    pub entries: Vec<SshCommandCard>,
    pub running: bool,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct SshFollowAction {
    pub changed: bool,
    pub follow_server_id: Option<String>,
    pub follow_sftp_dir: Option<(String, String)>,
    /// Set when a newly observed live `ssh__*` call should auto-switch the UI
    /// to `ActiveDock::Ssh` (parity with React `App.tsx`).
    pub auto_open_server_id: Option<String>,
}

pub struct SshUiState {
    pub tab: Option<SshTab>,
    pub follow_ai: bool,
    pub sftp_panel_open: bool,
    pub omz_active: bool,
    pub servers: Vec<SshServerItem>,
    pub ai_streams: Vec<SshAiStreamItem>,
    pub selected_id: Option<String>,
    pub active_term_tab: Option<String>,
    pub human_tabs: Vec<SshHumanTab>,
    pub next_human_tab_id: u64,
    /// Open AI live terminal tabs in display order: `(tab_key, task_id, server_id)`.
    pub ai_tab_order: Vec<(String, String, String)>,
    /// Per-AI-tab command cards (strict parity with Web `AiTerminalPane.tsx`).
    pub ai_cards_by_tab: std::collections::HashMap<String, Vec<SshCommandCard>>,
    /// Raw ANSI live stream tail per AI tab while running mid-command.
    pub ai_live_raw_by_tab: std::collections::HashMap<String, String>,
    /// AI tabs closed by user so polling does not reopen until new activity.
    pub dismissed_ai_tabs: std::collections::HashSet<String>,
    pub history: Vec<SshUsageItem>,
    pub sftp_dir: String,
    pub sftp_entries: Vec<SshSftpEntry>,
    pub sftp_by_server: std::collections::HashMap<String, (String, Vec<SshSftpEntry>)>,
    pub sftp_preview: String,
    pub sftp_preview_path: String,
    pub sftp_mkdir_draft: String,
    pub term_lines: Vec<SshTermLine>,
    pub term_input: String,
    pub term_history: Vec<String>,
    pub term_history_idx: Option<usize>,
    pub term_running: bool,
    /// Tracks AI `ssh__*` blocks already mirrored:
    /// `(task_id, seq) -> completed_output_mirrored`.
    pub mirrored_ssh_calls: std::collections::HashMap<(String, i64), bool>,
    /// High-water event `seq` already observed per task, so reopening a historical
    /// conversation does not trigger an unsolicited jump to the SSH workbench.
    pub observed_seq_by_task: std::collections::HashMap<String, i64>,
    /// Brand-new tasks launched locally from the composer whose initial events
    /// are live (not historical replay) and eligible for SSH auto-jump.
    pub locally_launched_tasks: std::collections::HashSet<String>,
    /// `(task_id, server_id)` pairs already auto-opened in the current turn so
    /// switching back to Home Chat mid-turn does not re-hijack focus.
    pub auto_opened_targets: std::collections::HashSet<(String, String)>,
    /// Live tail output lines fetched from `/agent/ssh/ai-streams/{task_id}/{server_id}/tail`.
    pub ai_stream_tails: std::collections::HashMap<(String, String), Vec<String>>,
    pub server_modal: Option<SshServerModalState>,
    pub loading: bool,
    /// Set when the user explicitly closes/disconnects all SSH terminal tabs so
    /// background `SshLoaded` refreshes never silently auto-reconnect or reopen a tab.
    pub user_closed_tabs: bool,
}

impl Default for SshUiState {
    fn default() -> Self {
        Self {
            tab: None,
            follow_ai: true,
            sftp_panel_open: true,
            omz_active: true,
            servers: Vec::new(),
            ai_streams: Vec::new(),
            selected_id: None,
            active_term_tab: None,
            human_tabs: Vec::new(),
            next_human_tab_id: 1,
            ai_tab_order: Vec::new(),
            ai_cards_by_tab: std::collections::HashMap::new(),
            ai_live_raw_by_tab: std::collections::HashMap::new(),
            dismissed_ai_tabs: std::collections::HashSet::new(),
            history: Vec::new(),
            sftp_dir: String::new(),
            sftp_entries: Vec::new(),
            sftp_by_server: std::collections::HashMap::new(),
            sftp_preview: String::new(),
            sftp_preview_path: String::new(),
            sftp_mkdir_draft: String::new(),
            term_lines: Vec::new(),
            term_input: String::new(),
            term_history: Vec::new(),
            term_history_idx: None,
            term_running: false,
            mirrored_ssh_calls: std::collections::HashMap::new(),
            observed_seq_by_task: std::collections::HashMap::new(),
            locally_launched_tasks: std::collections::HashSet::new(),
            auto_opened_targets: std::collections::HashSet::new(),
            ai_stream_tails: std::collections::HashMap::new(),
            server_modal: None,
            loading: false,
            user_closed_tabs: false,
        }
    }
}

impl SshUiState {
    pub fn mark_locally_launched(&mut self, task_id: &str) {
        if task_id.trim().is_empty() {
            return;
        }
        self.locally_launched_tasks.insert(task_id.to_owned());
        self.observed_seq_by_task.insert(task_id.to_owned(), -1);
        self.auto_opened_targets.retain(|(tid, _)| tid != task_id);
    }

    pub fn reset_auto_open_for_new_turn(&mut self, task_id: &str) {
        if task_id.trim().is_empty() {
            return;
        }
        self.auto_opened_targets.retain(|(tid, _)| tid != task_id);
    }

    pub fn record_history_baseline(&mut self, task_id: &str, max_seq: i64) {
        if task_id.trim().is_empty() {
            return;
        }
        if self.locally_launched_tasks.remove(task_id) {
            self.observed_seq_by_task.entry(task_id.to_owned()).or_insert(-1);
        } else {
            self.observed_seq_by_task
                .entry(task_id.to_owned())
                .or_insert(max_seq);
        }
    }

    pub fn ai_tab_key(task_id: &str, server_id: &str) -> String {
        format!("ai:{task_id}:{server_id}")
    }

    pub fn human_tab_key(id: u64) -> String {
        format!("human:{id}")
    }

    pub fn open_human_tab(&mut self, server_id: &str) -> String {
        let id = self.next_human_tab_id.max(1);
        self.next_human_tab_id = id + 1;
        let tab_key = Self::human_tab_key(id);
        let default_dir = self
            .servers
            .iter()
            .find(|s| s.id == server_id)
            .and_then(|s| s.default_dir.clone())
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| "~".into());
        self.human_tabs.push(SshHumanTab {
            id,
            tab_key: tab_key.clone(),
            server_id: server_id.to_owned(),
            cwd: default_dir,
            last_exit_code: 0,
            git_branch: None,
            git_dirty: false,
            entries: Vec::new(),
            running: false,
            history: Vec::new(),
            history_idx: None,
        });
        self.active_term_tab = Some(tab_key.clone());
        self.selected_id = Some(server_id.to_owned());
        self.user_closed_tabs = false;
        tab_key
    }

    pub fn ensure_default_tab_for_server(&mut self, server_id: &str) {
        if self.user_closed_tabs {
            return;
        }
        if self.active_term_tab.is_none()
            && self.human_tabs.is_empty()
            && self.ai_tab_order.is_empty()
        {
            self.open_human_tab(server_id);
        }
    }

    pub fn select_term_tab(&mut self, tab_key: &str) -> Option<String> {
        self.active_term_tab = Some(tab_key.to_owned());
        let srv_id = if let Some(ht) = self.human_tabs.iter().find(|t| t.tab_key == tab_key) {
            Some(ht.server_id.clone())
        } else {
            self.ai_tab_order
                .iter()
                .find(|(k, _, _)| k == tab_key)
                .map(|(_, _, sid)| sid.clone())
        };
        if let Some(ref sid) = srv_id {
            self.selected_id = Some(sid.clone());
            self.restore_sftp_for_server(sid);
        }
        srv_id
    }

    pub fn close_term_tab(&mut self, tab_key: &str) {
        if tab_key.starts_with("ai:") {
            self.dismissed_ai_tabs.insert(tab_key.to_owned());
            self.ai_tab_order.retain(|(k, _, _)| k != tab_key);
        } else {
            self.human_tabs.retain(|t| t.tab_key != tab_key);
        }
        if self.active_term_tab.as_deref() == Some(tab_key) {
            self.active_term_tab = self
                .ai_tab_order
                .last()
                .map(|(k, _, _)| k.clone())
                .or_else(|| self.human_tabs.last().map(|t| t.tab_key.clone()));
            if let Some(next_key) = self.active_term_tab.clone() {
                let _ = self.select_term_tab(&next_key);
            }
        }
        if self.human_tabs.is_empty() && self.ai_tab_order.is_empty() {
            self.user_closed_tabs = true;
            self.term_running = false;
        }
    }

    pub fn active_human_tab(&self) -> Option<&SshHumanTab> {
        let key = self.active_term_tab.as_deref()?;
        self.human_tabs.iter().find(|t| t.tab_key == key)
    }

    pub fn active_human_tab_mut(&mut self) -> Option<&mut SshHumanTab> {
        let key = self.active_term_tab.clone()?;
        self.human_tabs.iter_mut().find(|t| t.tab_key == key)
    }

    pub fn active_ai_tab_info(&self) -> Option<&(String, String, String)> {
        let key = self.active_term_tab.as_deref()?;
        self.ai_tab_order.iter().find(|(k, _, _)| k == key)
    }

    pub fn restore_sftp_for_server(&mut self, server_id: &str) {
        if let Some((dir, entries)) = self.sftp_by_server.get(server_id).cloned() {
            self.sftp_dir = dir;
            self.sftp_entries = entries;
        } else {
            let def = self
                .servers
                .iter()
                .find(|s| s.id == server_id)
                .and_then(|s| s.default_dir.clone())
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| "/".into());
            self.sftp_dir = def;
            self.sftp_entries.clear();
        }
    }

    pub fn sync_ai_streams(&mut self, streams: &[SshAiStreamItem]) {
        for st in streams {
            if st.task_id.trim().is_empty() || st.server_id.trim().is_empty() {
                continue;
            }
            let key = Self::ai_tab_key(&st.task_id, &st.server_id);
            if self.dismissed_ai_tabs.contains(&key) {
                continue;
            }
            if !self.ai_tab_order.iter().any(|(k, _, _)| k == &key) {
                self.ai_tab_order
                    .push((key.clone(), st.task_id.clone(), st.server_id.clone()));
                if self.active_term_tab.is_none() || self.follow_ai {
                    self.active_term_tab = Some(key);
                    self.selected_id = Some(st.server_id.clone());
                }
            }
        }
    }

    pub fn resolve_term_server_prefixes(&mut self) {
        if self.servers.is_empty() {
            return;
        }
        for line in &mut self.term_lines {
            if line.kind != SshTermLineKind::Prompt {
                continue;
            }
            for srv in &self.servers {
                let raw_pat = format!("[AI] {}:", srv.id);
                if line.text.starts_with(&raw_pat) {
                    let pretty = format!("[AI] {}@{}:", srv.username, srv.host);
                    line.text = line.text.replacen(&raw_pat, &pretty, 1);
                    break;
                }
            }
        }
        for cards in self.ai_cards_by_tab.values_mut() {
            for card in cards.iter_mut() {
                if let Some(srv) = self
                    .servers
                    .iter()
                    .find(|s| s.id == card.server_id || s.id == card.host_label)
                {
                    card.server_id = srv.id.clone();
                    card.host_label = format!("{}@{}", srv.username, srv.host);
                }
            }
        }
    }

    pub fn mirror_blocks_to_terminal(
        &mut self,
        task_id: &str,
        blocks: &[TranscriptBlock],
        on_ssh_dock: bool,
    ) -> SshFollowAction {
        let mut action = SshFollowAction::default();
        if task_id.trim().is_empty() {
            return action;
        }
        let baseline_seq = self.observed_seq_by_task.get(task_id).copied();
        let mut max_seen_seq = baseline_seq.unwrap_or(-1);
        for blk in blocks {
            let TranscriptBlock::Tool {
                seq,
                name,
                status,
                full_args,
                full_result,
                ..
            } = blk
            else {
                continue;
            };
            max_seen_seq = max_seen_seq.max(*seq);
            let is_exec = is_ssh_exec_tool(name);
            let is_sftp_op = matches!(
                name.as_str(),
                "ssh__list_dir"
                    | "ssh__read_file"
                    | "ssh__tail_log"
                    | "ssh__write_file"
                    | "ssh__edit_file"
                    | "ssh__upload"
                    | "ssh__download"
            );
            if !is_exec && !is_sftp_op {
                continue;
            }

            let key = (task_id.to_owned(), *seq);
            let done_already = self.mirrored_ssh_calls.get(&key).copied();
            let is_running = status == "running";
            if done_already == Some(true) || (is_running && done_already == Some(false)) {
                continue;
            }

            let args_val = full_args.value();
            let full_result = full_result.to_string_lossy();
            let result_val = super::CompactText::parse(&full_result);
            let req_server = args_val["server_id"]
                .as_str()
                .or_else(|| args_val["server"].as_str())
                .or_else(|| result_val["server_id"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let matched_srv = req_server
                .and_then(|sid| {
                    self.servers
                        .iter()
                        .find(|s| s.id == sid || s.name == sid || s.host == sid)
                })
                .or_else(|| {
                    self.selected_id
                        .as_deref()
                        .and_then(|id| self.servers.iter().find(|s| s.id == id))
                })
                .or_else(|| self.servers.first())
                .cloned();

            let resolved_srv_id = matched_srv
                .as_ref()
                .map(|s| s.id.clone())
                .or_else(|| req_server.map(ToOwned::to_owned))
                .unwrap_or_else(|| "default".to_owned());

            let host_prefix = match matched_srv {
                Some(ref srv) => format!("{}@{}", srv.username, srv.host),
                None => req_server.unwrap_or("ssh").to_owned(),
            };

            let (cmd_text, card_cwd, sftp_follow_path) = if is_exec {
                let command = args_val["command"]
                    .as_str()
                    .or_else(|| args_val["cmd"].as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if command.is_empty() {
                    continue;
                }
                let cwd = result_val["cwd"]
                    .as_str()
                    .or_else(|| args_val["cwd"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                (
                    command.to_owned(),
                    cwd.unwrap_or("~").to_owned(),
                    cwd.map(ToOwned::to_owned),
                )
            } else {
                let path = result_val["path"]
                    .as_str()
                    .or_else(|| args_val["path"].as_str())
                    .or_else(|| args_val["remote_path"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(".");
                let parent_dir = if name == "ssh__list_dir" {
                    path.to_owned()
                } else {
                    match path.rfind('/') {
                        Some(0) => "/".to_owned(),
                        Some(idx) => path[..idx].to_owned(),
                        None => ".".to_owned(),
                    }
                };
                let cmd_desc = match name.as_str() {
                    "ssh__list_dir" => format!("ls -la {path}"),
                    "ssh__read_file" => format!("cat {path}"),
                    "ssh__tail_log" => {
                        let n = args_val["lines"].as_u64().unwrap_or(100);
                        format!("tail -n {n} {path}")
                    }
                    "ssh__write_file" => format!("write {path}"),
                    "ssh__edit_file" => format!("edit {path}"),
                    "ssh__upload" => format!("upload -> {path}"),
                    "ssh__download" => format!("download {path}"),
                    _ => format!("{name} {path}"),
                };
                (cmd_desc, parent_dir.clone(), Some(parent_dir))
            };

            let tab_key = Self::ai_tab_key(task_id, &resolved_srv_id);
            self.dismissed_ai_tabs.remove(&tab_key);
            if !self.ai_tab_order.iter().any(|(k, _, _)| k == &tab_key) {
                self.ai_tab_order.push((
                    tab_key.clone(),
                    task_id.to_owned(),
                    resolved_srv_id.clone(),
                ));
            }

            // Follow AI: auto-switch selected server and active AI live tab!
            if self.follow_ai {
                self.selected_id = Some(resolved_srv_id.clone());
                self.active_term_tab = Some(tab_key.clone());
                action.follow_server_id = Some(resolved_srv_id.clone());
                if req_server.is_some()
                    && baseline_seq.is_some_and(|b| *seq > b)
                    && !on_ssh_dock
                {
                    let conn_key = (task_id.to_owned(), resolved_srv_id.clone());
                    if self.auto_opened_targets.insert(conn_key) {
                        action.auto_open_server_id = Some(resolved_srv_id.clone());
                    }
                }
            } else if self.active_term_tab.is_none() {
                self.active_term_tab = Some(tab_key.clone());
            }

            // Legacy flat term_lines (kept synced for backwards compatibility)
            if done_already.is_none() {
                self.term_lines.push(SshTermLine {
                    kind: SshTermLineKind::Prompt,
                    text: format!("[AI] {host_prefix}:{card_cwd}$ {cmd_text}"),
                });
                action.changed = true;
            }

            // Build or update structured CommandCard in `ai_cards_by_tab`
            let mut output_ansi = String::new();
            let mut stderr_ansi = String::new();
            let mut exit_code: Option<i32> = None;

            if !is_running {
                if is_exec {
                    // Keep RAW ANSI color codes intact for Oh My Zsh / ANSI rendering!
                    output_ansi = result_val["stdout"].as_str().unwrap_or("").to_owned();
                    stderr_ansi = result_val["stderr"]
                        .as_str()
                        .or_else(|| result_val["error"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    exit_code = result_val["exit_code"]
                        .as_i64()
                        .or_else(|| result_val["exitCode"].as_i64())
                        .map(|c| c as i32)
                        .or_else(|| Some(if status == "error" { 1 } else { 0 }));
                    if output_ansi.trim().is_empty()
                        && stderr_ansi.trim().is_empty()
                        && !full_result.trim().is_empty()
                    {
                        if status == "error" {
                            stderr_ansi = full_result.to_string();
                        } else {
                            output_ansi = full_result.to_string();
                        }
                    }
                    if !output_ansi.trim().is_empty() {
                        self.term_lines.push(SshTermLine {
                            kind: SshTermLineKind::Output,
                            text: crate::kernel::strip_ansi_escapes(&output_ansi),
                        });
                    }
                    if !stderr_ansi.trim().is_empty() {
                        self.term_lines.push(SshTermLine {
                            kind: SshTermLineKind::Error,
                            text: crate::kernel::strip_ansi_escapes(&stderr_ansi),
                        });
                    }
                } else if name == "ssh__list_dir" {
                    exit_code = Some(if status == "error" { 1 } else { 0 });
                    let resolved_path = result_val["path"]
                        .as_str()
                        .or_else(|| args_val["path"].as_str())
                        .unwrap_or(".")
                        .to_owned();
                    if let Some(entries) = result_val["entries"].as_array() {
                        let mut colored_lines = Vec::with_capacity(entries.len());
                        let mut plain_lines = Vec::with_capacity(entries.len());
                        let mut parsed_sftp = Vec::with_capacity(entries.len());
                        for entry in entries {
                            let ename = entry["name"].as_str().unwrap_or("");
                            if ename.is_empty() {
                                continue;
                            }
                            let kind = entry["kind"].as_str().unwrap_or("file");
                            let size = entry["size"].as_u64();
                            let tag = match kind {
                                "dir" | "directory" => "d",
                                "symlink" | "link" => "l",
                                _ => "-",
                            };
                            let suffix = if tag == "d" { "/" } else { "" };
                            let size_col = match (tag, size) {
                                ("d", _) => "<DIR>".to_owned(),
                                (_, Some(b)) if b >= 1024 * 1024 => {
                                    format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0))
                                }
                                (_, Some(b)) if b >= 1024 => format!("{:.1} KiB", b as f64 / 1024.0),
                                (_, Some(b)) => format!("{b} B"),
                                _ => String::new(),
                            };
                            // Oh My Zsh / ls --color style: blue bold dirs, cyan symlinks, green scripts/bins
                            let colored_name = match tag {
                                "d" => format!("\x1b[1;34m{ename}/\x1b[0m"),
                                "l" => format!("\x1b[1;36m{ename}\x1b[0m"),
                                _ if ename.ends_with(".sh")
                                    || ename.ends_with(".py")
                                    || ename.ends_with(".rs") =>
                                {
                                    format!("\x1b[1;32m{ename}\x1b[0m")
                                }
                                _ => ename.to_owned(),
                            };
                            colored_lines.push(format!(
                                "\x1b[90m{tag}  {size_col:>9}\x1b[0m  {colored_name}"
                            ));
                            plain_lines.push(format!("{tag}  {size_col:>9}  {ename}{suffix}"));
                            parsed_sftp.push(SshSftpEntry {
                                name: ename.to_owned(),
                                kind: kind.to_owned(),
                                size,
                            });
                        }
                        let total = result_val["total"]
                            .as_u64()
                            .unwrap_or(colored_lines.len() as u64);
                        output_ansi = format!(
                            "\x1b[36m目录 {resolved_path}（共 {total} 项）\x1b[0m\n{}",
                            colored_lines.join("\n")
                        );
                        self.term_lines.push(SshTermLine {
                            kind: SshTermLineKind::Output,
                            text: plain_lines.join("\n"),
                        });
                        self.sftp_by_server.insert(
                            resolved_srv_id.clone(),
                            (resolved_path.clone(), parsed_sftp.clone()),
                        );
                        if self.selected_id.as_deref() == Some(resolved_srv_id.as_str())
                            || self.follow_ai
                        {
                            self.sftp_dir = resolved_path;
                            self.sftp_entries = parsed_sftp;
                        }
                    } else if let Some(err) = result_val["error"].as_str() {
                        stderr_ansi = err.to_owned();
                    }
                } else if matches!(name.as_str(), "ssh__read_file" | "ssh__tail_log") {
                    exit_code = Some(if status == "error" { 1 } else { 0 });
                    let content = result_val["content"]
                        .as_str()
                        .or_else(|| result_val["text"].as_str())
                        .or_else(|| result_val["lines"].as_str())
                        .unwrap_or("");
                    if !content.trim().is_empty() {
                        output_ansi = content.to_owned();
                        self.sftp_preview = crate::kernel::strip_ansi_escapes(content);
                        self.sftp_preview_path = args_val["path"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                    } else if let Some(err) = result_val["error"].as_str() {
                        stderr_ansi = err.to_owned();
                    }
                    if let Some(dir) = sftp_follow_path.clone() {
                        action.follow_sftp_dir = Some((resolved_srv_id.clone(), dir));
                    }
                } else {
                    exit_code = Some(if status == "error" { 1 } else { 0 });
                    if let Some(err) = result_val["error"].as_str() {
                        stderr_ansi = err.to_owned();
                    } else if let Some(bytes) = result_val["bytes_written"].as_u64() {
                        output_ansi = format!("\x1b[32m✓ 已写入 {bytes} bytes\x1b[0m");
                    } else if !full_result.trim().is_empty() {
                        output_ansi = full_result.to_string();
                    }
                    if let Some(dir) = sftp_follow_path.clone() {
                        action.follow_sftp_dir = Some((resolved_srv_id.clone(), dir));
                    }
                }
            }

            if is_exec && let Some(dir) = sftp_follow_path {
                action.follow_sftp_dir = Some((resolved_srv_id.clone(), dir));
            }

            let cards = self.ai_cards_by_tab.entry(tab_key.clone()).or_default();
            if let Some(existing) = cards.iter_mut().find(|c| c.seq == *seq) {
                existing.running = is_running;
                existing.cwd = card_cwd;
                existing.host_label = host_prefix;
                existing.output_ansi = output_ansi;
                existing.stderr_ansi = stderr_ansi;
                existing.exit_code = exit_code;
            } else {
                cards.push(SshCommandCard {
                    seq: *seq,
                    is_ai: true,
                    tool_name: name.clone(),
                    server_id: resolved_srv_id.clone(),
                    host_label: host_prefix,
                    cwd: card_cwd,
                    git_branch: None,
                    git_dirty: false,
                    command: cmd_text,
                    output_ansi,
                    stderr_ansi,
                    running: is_running,
                    exit_code,
                    elapsed_ms: None,
                });
                if cards.len() > 120 {
                    let excess = cards.len() - 120;
                    cards.drain(..excess);
                }
            }

            if self.term_lines.len() > 600 {
                let excess = self.term_lines.len() - 600;
                self.term_lines.drain(..excess);
            }
            self.mirrored_ssh_calls.insert(key, !is_running);
            action.changed = true;
        }
        if let Some(slot) = self.observed_seq_by_task.get_mut(task_id) {
            *slot = (*slot).max(max_seen_seq);
        }
        action
    }
}


#[cfg(test)]
mod ssh_mirror_tests {
    use super::*;
    use crate::tool_format::classify_tool;
    use serde_json::{Value, json};

    #[test]
    fn mirrors_ssh_list_dir_and_resolves_server_id_prefix() {
        let mut ssh = SshUiState::default();
        let blocks = vec![TranscriptBlock::Tool {
            seq: 10,
            call_id: "c1".into(),
            name: "ssh__list_dir".into(),
            meta: classify_tool("ssh__list_dir", &json!({"path": "/opt/rag-go"}), &Value::Null, "done", None),
            status: "done".into(),
            full_args: json!({"server_id": "srv-uuid-201", "path": "/opt/rag-go"}).to_string().into(),
            full_result: json!({
                "server_id": "srv-uuid-201",
                "path": "/opt/rag-go",
                "total": 2,
                "entries": [
                    {"name": "bin", "kind": "dir"},
                    {"name": "run-linux.sh", "kind": "file", "size": 2048}
                ]
            }).to_string().into(),
            detail_seq: None,
            result_preview: String::new(),
        }];

        // Mirror before servers arrive -> temporarily shows UUID, syncs SFTP entries & AI card
        let act = ssh.mirror_blocks_to_terminal("task-1", &blocks, true);
        assert!(act.changed);
        assert_eq!(ssh.sftp_dir, "/opt/rag-go");
        assert_eq!(ssh.sftp_entries.len(), 2);
        assert!(ssh.term_lines[0].text.contains("[AI] srv-uuid-201:/opt/rag-go$ ls -la /opt/rag-go"));
        let tab_key = SshUiState::ai_tab_key("task-1", "srv-uuid-201");
        assert_eq!(ssh.active_term_tab.as_deref(), Some(tab_key.as_str()));
        let cards = ssh.ai_cards_by_tab.get(&tab_key).expect("ai card created");
        assert_eq!(cards.len(), 1);
        assert!(cards[0].output_ansi.contains("\x1b[1;34mbin/\x1b[0m"));

        // Once servers load, UUID prefix resolves cleanly to username@host in both term_lines and AI cards
        ssh.servers.push(SshServerItem {
            id: "srv-uuid-201".into(),
            name: "服务器3 A100".into(),
            host: "192.0.2.201".into(),
            port: 22,
            username: "root".into(),
            auth_type: "password".into(),
            key_path: None,
            env_tier: "dev".into(),
            require_approval: false,
            default_dir: None,
            host_key_fingerprint: None,
        });
        ssh.resolve_term_server_prefixes();
        assert!(ssh.term_lines[0].text.starts_with("[AI] root@192.0.2.201:"));
        assert_eq!(ssh.ai_cards_by_tab[&tab_key][0].host_label, "root@192.0.2.201");
    }
}

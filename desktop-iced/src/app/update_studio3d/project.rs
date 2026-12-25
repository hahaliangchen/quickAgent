//! One in-flight job for toolbar, auto recovery and scoped desktop RPC.
use crate::{
    QuickAgentApp,
    kernel::desktop_data_dir,
    state::{
        ActiveDock, Message, ProjectAction as Action, Studio3DMessage,
        project::{self, Completion, Document, Outcome},
    },
};
use anyhow::{Context, Result, bail, ensure};
use iced::Task;
use quickagent_bridge::studio3d::{OPEN_PROJECT, Reply, Request};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

struct Job {
    action: Action,
    path: Option<PathBuf>,
    previous: Vec<PathBuf>,
    document: Option<Document>,
    overwrite: bool,
    confirm: bool,
}

fn confirmed(prompt: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title("建模工厂")
        .set_description(prompt)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}

fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("q3d"))
}

impl Job {
    fn run(self) -> Result<Outcome> {
        match self.action {
            Action::Open | Action::Recover => {
                let recovered = matches!(self.action, Action::Recover);
                let paths = if recovered {
                    self.previous
                } else {
                    let Some(path) = self.path.or_else(|| {
                        rfd::FileDialog::new()
                            .set_title("打开建模工程")
                            .add_filter("QuickAgent 3D", &["q3d"])
                            .pick_file()
                    }) else {
                        return Ok(Outcome::Cancelled);
                    };
                    vec![path]
                };
                if self.confirm
                    && !confirmed("打开工程会替换当前场景并清空撤销记录。确定放弃未保存的更改吗？")
                {
                    return Ok(Outcome::Cancelled);
                }
                let mut last_error = None;
                for path in paths {
                    ensure!(is_project(&path), "请选择 .q3d 工程");
                    match project::load(&path) {
                        Ok(doc) => return Ok(Outcome::Loaded(path, Box::new(doc))),
                        Err(e) => last_error = Some(e),
                    }
                }
                Err(last_error.unwrap_or_else(|| anyhow::anyhow!("没有可用的恢复草稿")))
            }
            Action::Save | Action::SaveAs | Action::Autosave => {
                let path = if let Some(path) = self.path {
                    path
                } else {
                    let Some(mut path) = rfd::FileDialog::new()
                        .set_title("保存建模工程")
                        .add_filter("QuickAgent 3D", &["q3d"])
                        .set_file_name("未命名.q3d")
                        .save_file()
                    else {
                        return Ok(Outcome::Cancelled);
                    };
                    if !is_project(&path) {
                        let mut name = path.into_os_string();
                        name.push(".q3d");
                        path = PathBuf::from(name);
                        if path.exists() && !confirmed("补全 .q3d 后文件已存在，是否覆盖？")
                        {
                            return Ok(Outcome::Cancelled);
                        }
                    }
                    path
                };
                ensure!(is_project(&path), "请选择 .q3d 工程");
                let document = self.document.context("缺少工程快照")?;
                if matches!(self.action, Action::Autosave) {
                    project::backup(document, &path)?;
                } else {
                    project::save(document, &path, self.overwrite)?;
                }
                Ok(Outcome::Saved(path))
            }
            Action::Completed(_) => unreachable!(),
        }
    }
}

impl QuickAgentApp {
    fn current_3d_task(&self, task: &str) -> bool {
        self.state.active_task_id.as_deref() == Some(task)
            || (self.state.code_chat.open && self.state.code_chat.task_id.as_deref() == Some(task))
    }

    pub(super) fn project_request(
        &mut self,
        task: String,
        name: String,
        args: Value,
        reply: Request,
    ) -> Task<Message> {
        let action = if name == OPEN_PROJECT {
            Action::Open
        } else {
            Action::SaveAs
        };
        let st = &self.state.studio3d;
        let error = if (!reply.is_direct() && !self.current_3d_task(&task)) || !reply.pending() {
            Some("inactive 3D conversation")
        } else if args["expected_revision"].as_u64() != Some(st.edit_revision) {
            Some("scene changed; read get_scene again")
        } else if matches!(action, Action::Open) && st.dirty() && args["discard_unsaved"] != true {
            Some("unsaved changes; save first or ask before discarding")
        } else {
            None
        };
        if let Some(message) = error {
            reply.respond(|_, _, _| bail!(message));
            return Task::none();
        }
        self.start_project(action, Some((task, reply, args)))
    }

    pub(super) fn handle_project(&mut self, action: Action) -> Task<Message> {
        if let Action::Completed(completion) = action {
            self.finish_project(*completion)
        } else {
            self.start_project(action, None)
        }
    }

    fn start_project(
        &mut self,
        action: Action,
        agent: Option<(String, Request, Value)>,
    ) -> Task<Message> {
        let autosave = matches!(action, Action::Autosave);
        let recovery = matches!(action, Action::Recover);
        let st = &mut self.state.studio3d;
        if autosave && !st.needs_backup() {
            return Task::none();
        }
        if st.project.busy
            || st.dragging()
            || (!autosave
                && (st.numeric.is_some()
                    || st.rename_draft.is_some()
                    || st.modifier_input.is_some()))
        {
            let text = "工程正在读写，或有尚未提交的输入或拖动，请稍后重试";
            if let Some((_, reply, _)) = agent {
                reply.respond(|_, _, _| bail!(text));
                return Task::none();
            }
            return self.notify_toast(text, true);
        }
        let (path, overwrite) = if let Some((_, _, args)) = &agent {
            let Some(path) = args["path"].as_str() else {
                return Task::none();
            };
            (Some(PathBuf::from(path)), args["overwrite"] == true)
        } else if autosave {
            (
                Some(st.project.recovery_file.clone().unwrap_or_else(|| {
                    project::new_slot(&desktop_data_dir().join("studio3d-recovery"))
                })),
                true,
            )
        } else if matches!(action, Action::Save) {
            (st.project.path.clone(), true)
        } else {
            (None, true)
        };
        let job = Job {
            path,
            overwrite,
            previous: st.project.previous.clone(),
            confirm: agent.is_none() && st.dirty(),
            document: matches!(action, Action::Save | Action::SaveAs | Action::Autosave)
                .then(|| st.document()),
            action,
        };
        let stamp = st.stamp();
        let clean_stamp = st.clean_stamp();
        st.project.busy = true;
        let agent = agent.map(|(task, request, _)| (task, request));
        Task::perform(
            async move {
                let result = tokio::task::spawn_blocking(move || job.run())
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| format!("{e:#}")));
                Completion {
                    stamp,
                    clean_stamp,
                    autosave,
                    recovery,
                    agent,
                    result,
                }
            },
            |done| Message::Studio3D(Studio3DMessage::Project(Action::Completed(Box::new(done)))),
        )
    }

    fn finish_project(&mut self, done: Completion) -> Task<Message> {
        let Completion {
            stamp,
            clean_stamp,
            autosave,
            recovery,
            agent,
            result,
        } = done;
        let active = agent
            .as_ref()
            .is_none_or(|(task, request)| {
                (request.is_direct() || self.current_3d_task(task)) && request.pending()
            });
        let st = &mut self.state.studio3d;
        st.project.busy = false;
        if autosave {
            match result {
                Ok(Outcome::Saved(path)) => {
                    st.project.backed_up = Some(clean_stamp);
                    st.project.recovery_file = Some(path);
                    st.project.autosave_error = None;
                }
                Err(e) => {
                    let first = st.project.autosave_error.is_none();
                    st.project.autosave_error = Some(e.clone());
                    if first {
                        return self.notify_toast(format!("草稿自动保存失败：{e}"), true);
                    }
                }
                _ => {}
            }
            return Task::none();
        }
        let mut loaded = false;
        let applied = (|| -> Result<(String, Value)> {
            let result = result.map_err(anyhow::Error::msg)?;
            ensure!(active, "会话已切换，未替换当前场景");
            let (path, label) = match result {
                Outcome::Cancelled => return Ok((String::new(), Value::Null)),
                Outcome::Saved(path) => {
                    st.project.path = Some(path.clone());
                    st.project.clean = Some(clean_stamp);
                    st.project.autosave_error = None;
                    if !st.dirty() {
                        if let Some(backup) = st.project.recovery_file.take() {
                            if backup != path {
                                let _ = std::fs::remove_file(backup);
                            }
                        }
                        st.project.backed_up = None;
                    }
                    (
                        path,
                        if st.dirty() {
                            "已保存快照，仍有新修改"
                        } else {
                            "已保存工程"
                        },
                    )
                }
                Outcome::Loaded(path, doc) => {
                    st.replace_document(*doc, stamp, (!recovery).then(|| path.clone()))?;
                    if recovery {
                        st.project.previous.retain(|p| p != &path);
                        st.project.recovery_file = Some(path.clone());
                        st.project.backed_up = Some(st.clean_stamp());
                    }
                    loaded = true;
                    (
                        path,
                        if recovery {
                            "已恢复草稿，请另存工程"
                        } else {
                            "已打开工程"
                        },
                    )
                }
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Ok((
                format!("{label}：{name}"),
                json!({"path":name,"revision":st.edit_revision,
                "unsaved":st.dirty(),"document_revision":if loaded {st.edit_revision}else{stamp.0}}),
            ))
        })();
        if let Some((_, reply)) = agent {
            reply.respond(|_, _, _| match &applied {
                Ok((_, value)) => Ok(Reply::Data(value.clone())),
                Err(e) => bail!("{e:#}"),
            });
        }
        match applied {
            Ok((msg, _)) if msg.is_empty() => Task::none(),
            Ok((msg, _)) => {
                st.error = None;
                st.notice = Some(msg.clone());
                if loaded {
                    self.state.active_dock = ActiveDock::Studio3D;
                    self.state.studio_home_slot = None;
                    self.refresh_studio3d_offscreen_if_needed();
                }
                self.notify_toast(msg, false)
            }
            Err(e) => self.notify_toast(format!("工程操作失败：{e:#}"), true),
        }
    }
}

//! Rebind an existing code conversation without creating a session or moving files.
use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use serde_json::json;

impl QuickAgentApp {
    pub(super) fn switch_project(&mut self, change: SessionSwitch) -> Task<Message> {
        if !self.state.valid_switch(&change) {
            return self.notify_toast("会话正在运行或项目已变更，请重新选择", true);
        }
        if self.state.open_preview_tabs.iter().any(|t| t.dirty || t.saving || t.loading) {
            return self.notify_toast("请等待文件加载完成并保存编辑后再切换项目", true);
        }
        let Some(client) = self.state.client.clone() else {
            return self.notify_toast("本地内核尚未连接", true);
        };
        self.state.switching_project = Some(change.clone());
        let SessionSwitch { task_id: tid, old_path, target_path } = change.clone();
        Task::perform(async move {
            tokio::task::spawn_blocking(move || {
                client.update_session(&tid, json!({
                    "workspace": target_path, "expected_workspace": old_path,
                })).map_err(|err| format!("{err:#}"))?;
                // Get the server revision to fence off older list/stream replies.
                Ok(client.get_task(&tid).ok())
            }).await.unwrap_or_else(|err| Err(err.to_string()))
        }, move |result| Message::SessionSwitched(change.clone(), result))
    }

    pub(super) fn session_switched(
        &mut self, change: SessionSwitch, result: Result<Option<TaskItem>, String>,
    ) -> Task<Message> {
        if self.state.switching_project.as_ref() != Some(&change) {
            return Task::none();
        }
        self.state.switching_project = None;
        let saved = match result {
            Ok(task) => task,
            Err(err) => return self.notify_toast(format!("切换项目失败：{err}"), true),
        };
        let SessionSwitch { task_id, old_path, target_path } = change;
        let Some(task) = self.state.tasks.iter_mut().find(|t| t.task_id == task_id) else {
            return self.update(Message::RefreshTick);
        };
        if task.workspace.as_ref() != Some(&old_path) && task.workspace.as_ref() != Some(&target_path) {
            return self.update(Message::RefreshTick);
        }
        if let Some(saved) = saved {
            if !same_workspace_path(saved.workspace.as_deref().unwrap_or_default(), &target_path) {
                return Task::batch([
                    self.notify_toast("会话项目与目标不一致，请刷新后重试", true),
                    self.update(Message::RefreshTick),
                ]);
            }
            task.updated_at = task.updated_at.max(saved.updated_at);
        } else {
            // Even if the read-back failed, snapshots from before the PATCH are obsolete.
            task.updated_at = task.updated_at.saturating_add(1);
        }
        task.workspace = Some(target_path.clone());
        if self.state.code_chat.task_id.as_ref() == Some(&task_id) {
            self.state.code_chat.file_suggestions.clear();
        }
        // A slow response can update the original sidebar row, never the new selection.
        if self.state.active_task_id.as_ref() != Some(&task_id) {
            self.state.session_inspectors.remove(&MainDraftKey::Session(task_id));
            return Task::none();
        }
        self.state.collapsed_projects.remove(&target_path);
        self.state.selected_workspace = Some(target_path);
        self.state.open_preview_tabs.clear();
        self.state.active_preview_idx = 0;
        self.persist_prefs();
        Task::batch([
            self.update(Message::LoadGit),
            self.update(Message::LoadWorkspaceFiles),
            self.trigger_draft_autocomplete(PermissionTarget::Main, &self.state.draft.clone()),
            self.notify_toast("已切换会话项目", false),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (QuickAgentApp, SessionSwitch) {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280.0, 800.0), 1.0);
        let change = SessionSwitch {
            task_id: "a".into(), old_path: r"\\?\C:\old".into(), target_path: "D:/新项目".into(),
        };
        app.state.tasks = vec![TaskItem {
            task_id: change.task_id.clone(), workspace: Some(change.old_path.clone()),
            kind: Some("code".into()), status: "completed".into(), updated_at: 1,
            ..Default::default()
        }];
        app.state.projects = vec![ProjectItem { path: change.target_path.clone(), title: "新项目".into() }];
        app.state.switch_main_draft(SidebarMode::Code, Some(change.task_id.clone()));
        app.state.hero_mode = false;
        app.state.loading_task = false;
        (app, change)
    }

    #[test]
    fn project_switch_rechecks_code_session_registration_and_busy_state() {
        let (mut app, mut change) = setup();
        assert!(app.state.valid_switch(&change));
        assert!(same_workspace_path(&change.old_path, "file:///c:/old/"));
        for status in ["running", "queued", "in_progress", "cancelling"] {
            app.state.tasks[0].status = status.into();
            assert!(!app.state.valid_switch(&change));
        }
        app.state.tasks[0].status = "completed".into();
        app.state.tasks[0].kind = Some("chat".into());
        assert!(!app.state.valid_switch(&change));
        app.state.tasks[0].kind = Some("code".into());
        app.state.tasks[0].plugin_id = Some("plugin".into());
        assert!(!app.state.valid_switch(&change));
        app.state.tasks[0].plugin_id = None;
        app.state.projects.clear();
        assert!(!app.state.valid_switch(&change));
        change.target_path = "c:/old/".into();
        app.state.projects.push(ProjectItem { path: change.target_path.clone(), title: "old".into() });
        assert!(!app.state.valid_switch(&change));
    }

    #[test]
    fn project_switch_preserves_draft_regroups_and_rejects_stale_refresh() {
        let (mut app, change) = setup();
        let old = app.state.tasks[0].clone();
        app.state.set_draft("keep");
        app.state.switching_project = Some(change.clone());
        app.state.collapsed_projects.insert(change.target_path.clone());
        assert!(app.composer_busy(PermissionTarget::Main));
        let saved = TaskItem { workspace: Some(change.target_path.clone()), updated_at: 2, ..old.clone() };
        let _ = app.update(Message::SessionSwitched(change.clone(), Ok(Some(saved))));
        let _ = app.update(Message::TasksRefreshed(vec![old]));
        assert_eq!(app.state.active_workspace(), change.target_path);
        assert_eq!(app.state.selected_workspace.as_ref(), Some(&change.target_path));
        assert_eq!(app.state.git.workspace, change.target_path);
        assert_eq!(app.state.editor.tree_root.as_ref(), Some(&change.target_path));
        assert_eq!(app.state.draft, "keep");
        assert!(!app.state.collapsed_projects.contains(&change.target_path));
        let (groups, _) = group_projects(&app.state.projects, &app.state.tasks, "");
        assert_eq!(groups[0].tasks[0].task_id, change.task_id);
    }

    #[test]
    fn project_switch_failure_and_late_success_do_not_steal_selection() {
        let (mut app, change) = setup();
        app.state.switching_project = Some(change.clone());
        let _ = app.update(Message::SessionSwitched(change.clone(), Err("conflict".into())));
        assert_eq!(app.state.active_workspace(), change.old_path);
        assert!(app.state.switching_project.is_none());
        app.state.switching_project = Some(change.clone());
        app.state.switch_main_draft(SidebarMode::Code, Some("b".into()));
        app.state.selected_workspace = Some("D:/other".into());
        let _ = app.update(Message::SessionSwitched(change.clone(), Ok(None)));
        assert_eq!(app.state.active_workspace(), "D:/other");
        assert_eq!(app.state.tasks[0].workspace.as_ref(), Some(&change.target_path));
    }
}

//! Global & VS Code-aligned Editor Mode keyboard shortcut routing.

use crate::QuickAgentApp;
use crate::state::*;
use iced::Task;

impl QuickAgentApp {
    pub(super) fn update_shortcut(&mut self, key: ShortcutKey) -> Task<Message> {
        match key {
            ShortcutKey::Escape => self.handle_escape_shortcut(),
            ShortcutKey::FocusSearch => {
                if self.state.active_dock == ActiveDock::Database {
                    let open = !self.state.db.quick_jump_open;
                    return self.update(Message::Db(DbMessage::QuickJump(open)));
                }
                self.state.active_dock = ActiveDock::Home;
                self.state.sidebar_collapsed = false;
                self.state.sidebar_search_open = true;
                Task::none()
            }
            ShortcutKey::OpenHistory => {
                if self.state.active_dock == ActiveDock::Home
                    && (self.state.editor_overview || self.state.right_open)
                    && self.state.active_preview_tab().is_some()
                {
                    self.update_editor(EditorMessage::OpenFind { with_replace: false })
                } else {
                    self.update(Message::OpenModal(ModalKind::History))
                }
            }
            ShortcutKey::QuickOpen => {
                if self.state.active_dock == ActiveDock::Home {
                    self.update_editor(EditorMessage::OpenQuickOpen)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::CommandPalette => {
                if self.state.active_dock == ActiveDock::Home {
                    self.update_editor(EditorMessage::OpenCommandPalette)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::GotoSymbol => {
                if self.state.active_dock == ActiveDock::Home
                    && self.state.active_preview_tab().is_some()
                {
                    self.update_editor(EditorMessage::OpenSymbolPalette)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::GlobalSearch => {
                if self.state.active_dock == ActiveDock::Home {
                    self.state.editor_overview = true;
                    self.state.editor.left_sidebar_hidden = false;
                    self.state.editor.sidebar_tab = EditorSidebarTab::Search;
                    self.ensure_editor_tree_loaded()
                } else {
                    Task::none()
                }
            }
            ShortcutKey::GotoLine => {
                if self.state.active_dock == ActiveDock::Home
                    && self.state.active_preview_tab().is_some()
                {
                    self.update_editor(EditorMessage::OpenGotoLine)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::ToggleEditorMode => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    self.update(Message::ToggleEditorOverview)
                } else {
                    self.update_editor(EditorMessage::EnterEditorMode)
                }
            }
            ShortcutKey::ToggleLeftSidebar => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    self.update_editor(EditorMessage::ToggleLeftSidebar)
                } else if self.state.active_dock == ActiveDock::Home {
                    self.update(Message::ToggleSidebarCollapsed)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::ToggleBottomPanel => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    self.update_editor(EditorMessage::ToggleBottomPanel(None))
                } else {
                    Task::none()
                }
            }
            ShortcutKey::ToggleTerminal => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    self.update_editor(EditorMessage::ToggleBottomPanel(Some(
                        EditorBottomTab::Terminal,
                    )))
                } else {
                    Task::none()
                }
            }
            ShortcutKey::ToggleProblems => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    self.update_editor(EditorMessage::ToggleBottomPanel(Some(
                        EditorBottomTab::Problems,
                    )))
                } else {
                    Task::none()
                }
            }
            ShortcutKey::ToggleRightAiPanel => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    self.update_editor(EditorMessage::ToggleRightAiPanel)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::CloseActiveTab => {
                if self.state.active_dock == ActiveDock::Home
                    && (self.state.editor_overview || self.state.right_open)
                    && !self.state.open_preview_tabs.is_empty()
                {
                    self.update(Message::ClosePreviewTab(self.state.active_preview_idx))
                } else {
                    Task::none()
                }
            }
            ShortcutKey::ReopenClosedTab => {
                if self.state.active_dock == ActiveDock::Home
                    && (self.state.editor_overview || self.state.right_open)
                {
                    self.update_editor(EditorMessage::ReopenClosedTab)
                } else {
                    Task::none()
                }
            }
            ShortcutKey::FocusPane(n) => {
                if self.state.active_dock == ActiveDock::Home && self.state.editor_overview {
                    let pane = if n == 2 {
                        EditorPaneFocus::Secondary
                    } else {
                        EditorPaneFocus::Primary
                    };
                    self.update_editor(EditorMessage::FocusEditorPane(pane))
                } else {
                    Task::none()
                }
            }
            ShortcutKey::TogglePinActiveConversation => {
                let target_tid = if self.state.active_dock == ActiveDock::Home {
                    (!self.state.hero_mode)
                        .then(|| self.state.active_task_id.clone())
                        .flatten()
                } else if self.state.supports_code_chat_dock() && self.state.code_chat.open {
                    self.state.code_chat.task_id.clone()
                } else {
                    None
                };
                let Some(tid) = target_tid else {
                    return Task::none();
                };
                let currently_pinned = self
                    .state
                    .tasks
                    .iter()
                    .find(|t| t.task_id == tid)
                    .map(|t| t.pinned)
                    .unwrap_or(false);
                self.update(Message::PinTask(tid, !currently_pinned))
            }
        }
    }

    fn handle_escape_shortcut(&mut self) -> Task<Message> {
        if self.state.image_menu.take().is_some() {
            return Task::none();
        }
        if let Some((key, _)) = self.state.outside_approval() {
            return self.update(Message::DismissApproval(key));
        }
        if self.state.active_dock == ActiveDock::Database
            && (self.state.db.commit.is_some()
                || self.state.db.diagnosis_commit.is_some()
                || self.state.db.designer.is_some()
                || self.state.db.tab().is_some_and(|t| t.execution.review)
                || self.state.db.quick_jump_open
                || self.state.db.export_path.is_some()
                || self.state.db.tab().is_some_and(|t| t.grid.editing.is_some()))
        {
            return self.update(Message::Db(DbMessage::CancelDialog));
        }
        if self.state.editor.quick_open_visible {
            return self.update_editor(EditorMessage::CloseQuickOpen);
        }
        if self.state.editor.inline_fs_op.is_some() {
            return self.update_editor(EditorMessage::CancelInlineFs);
        }
        if self.state.editor.tree_context_menu.is_some() {
            return self.update_editor(EditorMessage::CloseTreeContextMenu);
        }
        if self.state.editor.code_context_menu.is_some() {
            return self.update_editor(EditorMessage::CloseCodeContextMenu);
        }
        if self.state.editor.tab_context_menu.is_some() {
            return self.update_editor(EditorMessage::CloseTabContextMenu);
        }
        if self.state.editor.completion_open {
            return self.update_editor(EditorMessage::DismissCompletion);
        }
        if self.state.editor.hover_card.is_some() {
            return self.update_editor(EditorMessage::DismissHover);
        }
        if self.state.editor.goto_line_open {
            return self.update_editor(EditorMessage::CloseGotoLine);
        }
        if self.state.editor.find_open {
            return self.update_editor(EditorMessage::CloseFind);
        }
        if self.state.model_picker.target.is_some() {
            return self.update(Message::CloseModelPicker);
        }
        if self.state.lightbox.is_some() {
            self.state.lightbox = None;
        } else if self.state.ssh.server_modal.is_some() {
            self.state.ssh.server_modal = None;
        } else if self.state.confirm_dialog.is_some() {
            self.state.confirm_dialog = None;
        } else if self.state.rename_dialog.is_some() {
            self.state.rename_dialog = None;
        } else if self.state.active_modal.is_some() {
            self.state.active_modal = None;
        } else if self.state.open_row_menu.is_some() {
            self.state.open_row_menu = None;
        } else if self.state.sidebar_search_open {
            self.state.sidebar_search_open = false;
            self.state.sidebar_search.clear();
            self.state.search_snippets.clear();
        } else if self.state.workspace_menu_open {
            self.state.workspace_menu_open = false;
        } else if self.state.model_menu_open {
            self.state.model_menu_open = false;
        } else if self.state.select_mode {
            self.state.select_mode = false;
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::TaskItem;

    fn sample_task(id: &str, pinned: bool, archived: bool) -> TaskItem {
        TaskItem {
            task_id: id.into(),
            prompt: format!("prompt {id}"),
            title: Some(format!("Session {id}")),
            model: "gpt-5.4".into(),
            status: "completed".into(),
            workspace: Some("D:/repo".into()),
            archived,
            pinned,
            kind: Some("code".into()),
            created_at: 100,
            updated_at: 200,
            ..TaskItem::default()
        }
    }

    #[test]
    fn alt_shift_p_toggles_pin_for_main_and_code_chat_sessions() {
        let mut app = QuickAgentApp::boot_headless(
            iced::Size::new(1420.0, 880.0),
            1.0,
        );
        app.state.tasks = vec![
            sample_task("t1", false, true),
            sample_task("t2", true, false),
        ];
        app.state.active_dock = ActiveDock::Home;
        app.state.hero_mode = false;
        app.state.active_task_id = Some("t1".into());
        app.state.open_row_menu = Some(RowMenuTarget::Session("t1".into()));

        // Pin via Alt+Shift+P: optimistically pins, unarchives, and closes row menu.
        let _ = app.update(Message::KeyShortcut(
            ShortcutKey::TogglePinActiveConversation,
        ));
        assert!(app.state.tasks[0].pinned);
        assert!(!app.state.tasks[0].archived);
        assert!(app.state.open_row_menu.is_none());

        // Press again: unpins.
        let _ = app.update(Message::KeyShortcut(
            ShortcutKey::TogglePinActiveConversation,
        ));
        assert!(!app.state.tasks[0].pinned);

        // In non-Home dock with CodeChat open, Alt+Shift+P toggles the side-chat session.
        app.state.active_dock = ActiveDock::Git;
        app.state.code_chat.open = true;
        app.state.code_chat.task_id = Some("t2".into());
        let _ = app.update(Message::KeyShortcut(
            ShortcutKey::TogglePinActiveConversation,
        ));
        assert!(!app.state.tasks[1].pinned);
    }
}

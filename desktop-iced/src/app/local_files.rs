//! Check the current files separately from the historical change summaries.
//! The subscription is cancelled when its workspace, page or active image changes.
use crate::QuickAgentApp;
use crate::kernel::{
    is_image_path, parse_local_file_link, resolve_preview_image_path, strip_verbatim_prefix,
};
use crate::state::{
    ActiveDock, AppRuntime, LocalFileSnapshot, Message, PermissionTarget, TranscriptBlock,
};
use iced::{Subscription, widget::Id};
use std::{collections::HashSet, path::Path, sync::Arc, time::Duration};

#[derive(Hash)]
struct Watch {
    target: PermissionTarget,
    workspace: String,
    paths: Vec<String>,
    image: Option<(Id, String)>,
}

impl Watch {
    fn new(state: &AppRuntime, target: PermissionTarget) -> Option<Self> {
        let main = target == PermissionTarget::Main;
        let (changes, blocks) = if main {
            if state.active_dock != ActiveDock::Home {
                return None;
            }
            (
                &state.cached_changes,
                &state.transcript_blocks[state.chat_history_start()..],
            )
        } else {
            let side = &state.code_chat;
            if !side.open || !state.supports_code_chat_dock() {
                return None;
            }
            (&side.evidence.changes, &side.blocks[side.history_start()..])
        };
        let image = state
            .active_preview_tab()
            .filter(|tab| main && tab.is_image && (state.right_open || state.editor_overview))
            .map(|tab| (tab.id.clone(), tab.path.clone()));
        if changes.is_empty() && image.is_none() {
            return None;
        }
        // Avoid polling the entire history when only its last page is rendered.
        let first = blocks.iter().find_map(|block| match block {
            TranscriptBlock::User {
                turn,
                interjection: false,
                ..
            } if *turn > 0 => Some(*turn),
            _ => None,
        });
        let first = first
            .or_else(|| changes.last().map(|c| c.turn))
            .unwrap_or(0);
        let mut seen = HashSet::new();
        let paths: Vec<_> = changes[changes.partition_point(|c| c.turn < first)..]
            .iter()
            .filter(|c| c.files.iter().any(|f| !f.reverted))
            .flat_map(|c| &c.files)
            .filter(|f| seen.insert(f.path.as_str()))
            .map(|f| f.path.clone())
            .collect();
        if paths.is_empty() && image.is_none() {
            return None;
        }
        Some(Self {
            target,
            workspace: state.transcript_workspace(target),
            paths,
            image,
        })
    }

    fn scan(&self) -> LocalFileSnapshot {
        let root = strip_verbatim_prefix(&self.workspace);
        let root = Path::new(&root);
        let local = root.is_dir();
        let mut missing = HashSet::new();
        for raw in &self.paths {
            let Some(link) = parse_local_file_link(raw, &self.workspace) else {
                continue;
            };
            let path = Path::new(&link.path);
            // Don't report an inaccessible workspace or a permission error as a deletion.
            if !path.is_absolute() && !local {
                continue;
            }
            let full = root.join(path);
            match std::fs::metadata(full) {
                Ok(meta) if meta.is_file() || meta.is_dir() => continue,
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => continue,
                _ => {}
            }
            // Image links also support assets in the general chat directory.
            if is_image_path(&link.path)
                && resolve_preview_image_path(Some(&self.workspace), &link.path).is_some()
            {
                continue;
            }
            missing.insert(raw.clone());
        }
        let image = self.image.as_ref().map(|(id, path)| {
            (
                id.clone(),
                resolve_preview_image_path(Some(&self.workspace), path),
            )
        });
        LocalFileSnapshot {
            workspace: self.workspace.clone(),
            missing,
            image,
        }
    }
}

#[derive(Hash)]
struct OpenCodeWatch {
    workspace: String,
    tab_id: Id,
    path: String,
    known_fp: Option<(u64, u64)>,
}

impl QuickAgentApp {
    pub(crate) fn local_file_subscriptions(
        &self,
    ) -> Vec<Subscription<Message>> {
        let mut subs: Vec<Subscription<Message>> = [PermissionTarget::Main, PermissionTarget::CodeChat]
            .into_iter()
            .filter_map(|target| {
                let watch = Arc::new(Watch::new(&self.state, target)?);
                Some(Subscription::run_with(watch, |watch| {
                    let watch = Arc::clone(watch);
                    iced::stream::channel(1, move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                        use iced::futures::SinkExt;
                        let mut last = None;
                        loop {
                            let current = Arc::clone(&watch);
                            if let Ok(snapshot) = tokio::task::spawn_blocking(move || current.scan()).await
                                && last.as_deref() != Some(&snapshot)
                            {
                                let snapshot = Arc::new(snapshot);
                                let msg = Message::LocalFilesChecked(watch.target, Arc::clone(&snapshot));
                                if output.send(msg).await.is_err() {
                                    break;
                                }
                                last = Some(snapshot);
                            }
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        }
                    })
                }))
            })
            .collect();

        // Watch active open code tab on disk for Agent/external edits (auto hot-reload or conflict banner).
        if self.state.active_dock == ActiveDock::Home
            && (self.state.editor_overview || self.state.right_open)
            && let Some(tab) = self.state.active_preview_tab()
            && !tab.is_image
            && !tab.loading
            && tab.doc.as_ref().is_some_and(|d| !d.binary && !d.truncated)
        {
            let ws = self.state.active_session_workspace();
            if !ws.trim().is_empty() {
                let cw = Arc::new(OpenCodeWatch {
                    workspace: ws,
                    tab_id: tab.id.clone(),
                    path: tab.path.clone(),
                    known_fp: tab.disk_fingerprint,
                });
                subs.push(Subscription::run_with(cw, |cw| {
                    let cw = Arc::clone(cw);
                    iced::stream::channel(1, move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                        use iced::futures::SinkExt;
                        let mut last_fp = cw.known_fp;
                        loop {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            let ws_c = cw.workspace.clone();
                            let path_c = cw.path.clone();
                            let polled = tokio::task::spawn_blocking(move || {
                                let fp = crate::app::update_preview::read_disk_fingerprint(&ws_c, &path_c)?;
                                if Some(fp) == last_fp {
                                    return None;
                                }
                                let (abs, _) = crate::kernel::resolve_workspace_rel(&ws_c, &path_c, false).ok()?;
                                let bytes = std::fs::read(abs).ok()?;
                                if bytes.len() > 4 * 1024 * 1024 {
                                    return None;
                                }
                                let text = String::from_utf8(bytes).ok()?;
                                Some((fp, text))
                            })
                            .await
                            .ok()
                            .flatten();
                            if let Some((fp, disk_text)) = polled {
                                last_fp = Some(fp);
                                let msg = Message::Editor(crate::state::EditorMessage::ExternalFilePolled {
                                    tab_id: cw.tab_id.clone(),
                                    disk_text,
                                    fingerprint: fp,
                                });
                                if output.send(msg).await.is_err() {
                                    break;
                                }
                            }
                        }
                    })
                }));
            }
        }

        subs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{FileChangeEntry, TaskItem, TurnChangeSummary};

    #[test]
    fn missing_image_recovers_in_place_and_stale_results_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280., 800.), 1.0);
        app.state.active_dock = ActiveDock::Home;
        app.state.tasks = vec![TaskItem {
            task_id: "swatch".into(),
            workspace: Some(dir.path().to_string_lossy().into_owned()),
            ..Default::default()
        }];
        app.state.active_task_id = Some("swatch".into());
        let name = "试色/清透水彩.png";
        let file = dir.path().join(name);
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"existing").unwrap();
        app.state.cached_changes = vec![TurnChangeSummary {
            turn: 1,
            files: vec![FileChangeEntry {
                path: name.into(),
                added: 0,
                deleted: 0,
                reverted: false,
            }],
            undo_available: true,
        }];
        let _ = app.update(Message::PreviewFile(name.into()));
        let target = PermissionTarget::Main;
        let watch = Watch::new(&app.state, target).unwrap();
        let refresh = |app: &mut QuickAgentApp| {
            let _ = app.update(Message::LocalFilesChecked(target, Arc::new(watch.scan())));
        };
        let current =
            |app: &QuickAgentApp| app.state.active_preview_tab().unwrap().image_path.clone();
        let id = app.state.active_preview_tab().unwrap().id.clone();
        assert_eq!(current(&app).as_deref(), Some(file.as_path()));
        std::fs::remove_file(&file).unwrap();
        refresh(&mut app);
        assert_eq!(current(&app), None);
        assert!(app.state.local_files[&target].missing.contains(name));
        let mut late = watch.scan();
        std::fs::write(&file, b"restored").unwrap();
        refresh(&mut app);
        assert_eq!(app.state.active_preview_tab().unwrap().id, id);
        assert_eq!(current(&app).as_deref(), Some(file.as_path()));
        assert!(app.state.local_files[&target].missing.is_empty());
        late.workspace.push_str("-other");
        let _ = app.update(Message::LocalFilesChecked(target, Arc::new(late)));
        assert_eq!(current(&app).as_deref(), Some(file.as_path()));
        assert!(app.state.local_files[&target].missing.is_empty());
        let _ = app.update(Message::PreviewFile("另一张.svg".into()));
        refresh(&mut app);
        assert_eq!(current(&app), None);
    }

    #[test]
    fn availability_checks_use_the_transcript_root_and_normalized_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("docs").join("样例 1.pdf");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"pdf").unwrap();
        let abs = path.to_string_lossy().into_owned();
        let uri = format!("file://{}", abs.replace('\\', "/").replace(' ', "%20"));
        let watch = Watch {
            target: PermissionTarget::CodeChat,
            workspace: dir.path().to_string_lossy().into_owned(),
            paths: vec![
                abs,
                uri,
                r"docs\样例 1.pdf".into(),
                "docs/missing.rs".into(),
                "docs/".into(),
                "docs".into(),
            ],
            image: None,
        };
        assert_eq!(
            watch.scan().missing,
            HashSet::from(["docs/missing.rs".to_string()])
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(watch.scan().missing.len(), 4);
    }
}

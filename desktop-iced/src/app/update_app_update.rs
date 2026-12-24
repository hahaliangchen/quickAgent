//! Cross-platform self-updater message handlers (GitHub Releases / intranet `latest.json`).

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use iced::futures::SinkExt;
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn update_app_update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::CheckForUpdates { silent } => {
                if matches!(
                    self.state.app_update.status,
                    UpdateStatus::Checking | UpdateStatus::Installing { .. }
                ) {
                    return Task::none();
                }
                if !silent
                    || matches!(
                        self.state.app_update.status,
                        UpdateStatus::Idle | UpdateStatus::Error(_)
                    )
                {
                    self.state.app_update.status = UpdateStatus::Checking;
                }
                self.state.app_update.last_error = None;
                let source = self.state.app_update.source_url.clone();
                Task::perform(
                    async move {
                        let result = tokio::task::spawn_blocking(move || {
                            check_for_updates(&source).map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")));
                        Message::UpdatesChecked { silent, result }
                    },
                    |m| m,
                )
            }
            Message::UpdatesChecked { silent, result } => match result {
                Ok(UpdateCheckResult::Available(info)) => {
                    let ver = info.version.clone();
                    self.state.app_update.last_error = None;
                    self.state.app_update.status = UpdateStatus::Available(info);
                    if !silent {
                        self.notify_toast(
                            format!("发现新版本 v{ver}，可点击左下角下载按钮一键更新并重启"),
                            false,
                        )
                    } else {
                        Task::none()
                    }
                }
                Ok(UpdateCheckResult::UpToDate { latest_version, .. }) => {
                    self.state.app_update.last_error = None;
                    self.state.app_update.status = UpdateStatus::UpToDate { latest_version };
                    if !silent {
                        self.notify_toast(
                            format!("当前已是最新版本（v{CURRENT_APP_VERSION}）"),
                            false,
                        )
                    } else {
                        Task::none()
                    }
                }
                Err(err) => {
                    if silent {
                        if matches!(self.state.app_update.status, UpdateStatus::Checking) {
                            self.state.app_update.status = UpdateStatus::Idle;
                        }
                        Task::none()
                    } else {
                        self.state.app_update.status = UpdateStatus::Error(err.clone());
                        self.notify_toast(format!("检查更新失败：{err}"), true)
                    }
                }
            },
            Message::StartAppUpdate => {
                let release = match &self.state.app_update.status {
                    UpdateStatus::Available(info) => info.clone(),
                    _ => return Task::none(),
                };
                let target = self
                    .state
                    .app_update
                    .install_target
                    .clone()
                    .or_else(|| current_install_target().ok());
                let Some(target) = target else {
                    return self.notify_toast("无法定位当前应用安装目录", true);
                };
                if release.archive_kind.supports_in_place_replace() && !target.can_self_replace {
                    let reason = target
                        .reason
                        .clone()
                        .unwrap_or_else(|| "当前安装目录不支持自动覆盖更新".into());
                    self.state.active_modal = Some(ModalKind::Settings);
                    self.state.settings_tab = SettingsTab::General;
                    return self.notify_toast(reason, true);
                }
                self.state.app_update.last_error = None;
                let initial = UpdateDownloadProgress::initial(release.asset_size);
                self.state.app_update.status = UpdateStatus::Installing {
                    release: release.clone(),
                    progress: initial,
                };
                Task::stream(iced::stream::channel(
                    32,
                    move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Message>();
                        let worker_tx = tx.clone();
                        let handle = tokio::task::spawn_blocking(move || {
                            let res = download_and_stage_update_with_progress(&release, |progress| {
                                let _ = worker_tx.send(Message::AppUpdateProgress(progress));
                            })
                            .map_err(|e| format!("{e:#}"))
                            .and_then(|staged| {
                                apply_staged_update_and_relaunch(&staged, &target)
                                    .map_err(|e| format!("{e:#}"))
                            });
                            let _ = worker_tx.send(Message::AppUpdateApplied(res));
                        });
                        drop(tx);
                        while let Some(ev) = rx.recv().await {
                            if output.send(ev).await.is_err() {
                                break;
                            }
                        }
                        if let Err(join_err) = handle.await {
                            let _ = output
                                .send(Message::AppUpdateApplied(Err(format!(
                                    "更新后台线程异常中止：{join_err}"
                                ))))
                                .await;
                        }
                    },
                ))
            }
            Message::AppUpdateProgress(progress) => {
                if let UpdateStatus::Installing {
                    progress: current, ..
                } = &mut self.state.app_update.status
                {
                    *current = progress;
                }
                Task::none()
            }
            Message::AppUpdateApplied(Ok(true)) => {
                if !self.persist_ui_prefs {
                    return Task::none();
                }
                iced::exit()
            }
            Message::AppUpdateApplied(Ok(false)) => {
                if let UpdateStatus::Installing { release, .. } = &self.state.app_update.status {
                    self.state.app_update.status = UpdateStatus::Available(release.clone());
                }
                self.notify_toast("安装包已下载并打开，请按系统提示完成更新", false)
            }
            Message::AppUpdateApplied(Err(err)) => {
                self.state.app_update.last_error = Some(err.clone());
                if let UpdateStatus::Installing { release, .. } = &self.state.app_update.status {
                    self.state.app_update.status = UpdateStatus::Available(release.clone());
                } else {
                    self.state.app_update.status = UpdateStatus::Error(err.clone());
                }
                self.notify_toast(format!("更新失败：{err}"), true)
            }
            Message::SkipAvailableUpdate => {
                if let UpdateStatus::Available(info) = &self.state.app_update.status {
                    let ver = info.version.clone();
                    self.state.app_update.skipped_version = Some(ver.clone());
                    self.persist_prefs();
                    return self.notify_toast(format!("已忽略 v{ver} 更新提醒"), false);
                }
                Task::none()
            }
            Message::OpenReleasePage(url) => {
                let trimmed = url.trim();
                if trimmed.is_empty() {
                    return Task::none();
                }
                if let Err(err) = open_path_in_os(Path::new(trimmed)) {
                    return self.notify_toast(format!("无法打开链接：{err}"), true);
                }
                Task::none()
            }
            Message::SettingsUpdateSourceChanged(val) => {
                self.state.app_update.source_url = val;
                self.persist_prefs();
                Task::none()
            }
            Message::SettingsToggleAutoCheckUpdates => {
                self.state.app_update.auto_check = !self.state.app_update.auto_check;
                self.persist_prefs();
                Task::none()
            }
            Message::SettingsResetUpdateSource => {
                self.state.app_update.source_url.clear();
                self.persist_prefs();
                self.notify_toast("已恢复默认 GitHub Release 更新源", false)
            }
            _ => Task::none(),
        }
    }
}

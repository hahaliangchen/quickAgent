//! Application self-update section rendered inside Settings -> General.

use crate::icons::{UiIcon, ui_icon};
use crate::kernel::{
    CURRENT_APP_VERSION, DEFAULT_GITHUB_REPO, UpdateDownloadPhase, UpdateDownloadProgress,
    current_platform_key,
};
use crate::state::{AppRuntime, Message, UpdateStatus};
use crate::theme::{
    Palette, borderless_input, capsule_cut_radius, flat_button, flat_surface, leaf_stamp_radius,
    rgba,
};
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::{leaf_primary_btn, mono_font, semibold_font, ui_font};
use crate::widgets::{download_progress_ring, leaf_dot};
use iced::widget::{button, column, container, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding};

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn ring_visual(progress: &UpdateDownloadProgress) -> (f32, String) {
    match progress.phase {
        UpdateDownloadPhase::Downloading => match progress.percent() {
            Some(pct) => (progress.ratio().max(0.04), format!("{pct}")),
            None => (0.25, "…".to_owned()),
        },
        UpdateDownloadPhase::Verifying | UpdateDownloadPhase::Extracting => {
            (1.0, "100".to_owned())
        }
        UpdateDownloadPhase::Applying => (1.0, "✓".to_owned()),
    }
}

fn progress_summary_text(version: &str, progress: &UpdateDownloadProgress) -> String {
    match progress.phase {
        UpdateDownloadPhase::Downloading => match (progress.percent(), progress.total_bytes) {
            (Some(pct), Some(total)) if total > 0 => format!(
                "正在下载 QuickAgent v{version} · {pct}%（{} / {}）",
                format_bytes(progress.downloaded_bytes),
                format_bytes(total)
            ),
            _ if progress.downloaded_bytes > 0 => format!(
                "正在下载 QuickAgent v{version} · 已下载 {}",
                format_bytes(progress.downloaded_bytes)
            ),
            _ => format!("正在连接下载 QuickAgent v{version}…"),
        },
        UpdateDownloadPhase::Verifying => format!("正在校验 QuickAgent v{version} SHA-256…"),
        UpdateDownloadPhase::Extracting => format!("正在解压 QuickAgent v{version} 更新包…"),
        UpdateDownloadPhase::Applying => {
            format!("下载完成，正在自动替换并重启 QuickAgent v{version}…")
        }
    }
}

/// Compact update control mounted on the left Dock rail (just above Pin / Weather / Settings).
/// - Hidden when no update is available (or user skipped the version).
/// - Shows a crisp Download button when an update is available.
/// - Morphs into a 4x-supersampled circular progress ring while downloading/verifying/relaunching.
pub fn view_dock_update_control<'a>(
    app: &'a AppRuntime,
    p: Palette,
) -> Option<(Element<'a, Message>, String)> {
    let upd = &app.app_update;
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let ink1 = rgba(p.ink_1);
    let track = app.tone.ring_track();
    let can_replace = upd
        .install_target
        .as_ref()
        .is_none_or(|t| t.can_self_replace);

    match &upd.status {
        UpdateStatus::Available(info)
            if upd.skipped_version.as_deref() != Some(info.version.as_str()) =>
        {
            let size_text = info
                .asset_size
                .map(|s| format!(" · {}", format_bytes(s)))
                .unwrap_or_default();
            let tip = if info.archive_kind.supports_in_place_replace() && can_replace {
                format!("发现新版本 v{}{size_text} · 点击下载并自动替换重启", info.version)
            } else if !info.archive_kind.supports_in_place_replace() {
                format!("发现新版本 v{}{size_text} · 点击下载安装包", info.version)
            } else {
                format!("发现新版本 v{}{size_text} · 点击查看更新方式", info.version)
            };
            let icon_stack: Element<'a, Message> = stack![
                container(ui_icon(UiIcon::Download, 17.5, brand))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
                container(leaf_dot(5.5, brand))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(Padding {
                        top: 4.5,
                        right: 4.5,
                        bottom: 0.0,
                        left: 0.0,
                    })
                    .align_x(Alignment::End)
                    .align_y(Alignment::Start),
            ]
            .into();
            let btn = button(icon_stack)
                .width(Length::Fixed(34.0))
                .height(Length::Fixed(34.0))
                .padding(0)
                .style(flat_button(
                    p.brand_soft,
                    p.bg_tint_hover,
                    ink1,
                    leaf_stamp_radius(),
                ))
                .on_press(Message::StartAppUpdate);
            Some((btn.into(), tip))
        }
        UpdateStatus::Installing { release, progress } => {
            let (ratio, label) = ring_visual(progress);
            let tip = progress_summary_text(&release.version, progress);
            let ring_box = container(download_progress_ring(
                28,
                ratio,
                label,
                track,
                brand,
                brand_deep,
            ))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(p.brand_soft, leaf_stamp_radius()));
            Some((ring_box.into(), tip))
        }
        _ => None,
    }
}

pub(super) fn view_update_section(app: &AppRuntime, p: Palette) -> Element<'_, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let upd = &app.app_update;
    let busy = matches!(
        upd.status,
        UpdateStatus::Checking | UpdateStatus::Installing { .. }
    );
    let can_replace = upd
        .install_target
        .as_ref()
        .is_none_or(|t| t.can_self_replace);

    let mut card = column![
        row![
            column![
                row![
                    typo::title("应用更新", TitleLevel::H5, p),
                    typo::inline_code(format!("v{CURRENT_APP_VERSION}"), p),
                    typo::inline_code(current_platform_key(), p),
                    typo::status_pill(
                        if can_replace {
                            "支持自动替换重启"
                        } else {
                            "开发/只读目录"
                        },
                        if can_replace {
                            TextTone::Success
                        } else {
                            TextTone::Secondary
                        },
                        p,
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                typo::caption(
                    format!(
                        "从 GitHub Releases（{DEFAULT_GITHUB_REPO}）或自定义内网地址拉取发布包，自动校验 SHA-256 并安全重启更新，用户数据与配置不受影响。"
                    ),
                    p,
                ),
            ]
            .spacing(3)
            .width(Length::Fill),
            button(
                text(match upd.status {
                    UpdateStatus::Checking => "检查中…",
                    UpdateStatus::Installing { .. } => "更新中…",
                    _ => "检查更新",
                })
                .size(11.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if busy { ink3 } else { brand_deep }),
            )
            .padding([6, 12])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press_maybe((!busy).then_some(Message::CheckForUpdates { silent: false })),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ]
    .spacing(9);

    match &upd.status {
        UpdateStatus::Idle => {}
        UpdateStatus::Checking => {
            card = card.push(
                text("正在连接更新源查询最新版本…")
                    .size(11.5)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            );
        }
        UpdateStatus::UpToDate { latest_version } => {
            card = card.push(
                row![
                    leaf_dot(6.5, brand),
                    text(format!(
                        "当前已是最新版本（本地 v{CURRENT_APP_VERSION} / 最新 v{latest_version}）"
                    ))
                    .size(11.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            );
        }
        UpdateStatus::Installing { release, progress } => {
            let (ratio, label) = ring_visual(progress);
            let track = app.tone.ring_track();
            let headline = progress_summary_text(&release.version, progress);
            let subtitle = match progress.phase {
                UpdateDownloadPhase::Downloading => {
                    "下载完成并通过 SHA-256 校验后将自动替换程序并重启，请稍候。"
                }
                UpdateDownloadPhase::Verifying => {
                    "正在核对安装包 SHA-256 签名以确保文件完整可信…"
                }
                UpdateDownloadPhase::Extracting => {
                    "校验通过，正在解压更新内容到独立暂存目录…"
                }
                UpdateDownloadPhase::Applying => {
                    "即将退出当前进程、原子替换程序文件并自动重新打开 QuickAgent。"
                }
            };
            card = card.push(
                container(
                    row![
                        download_progress_ring(32, ratio, label, track, brand, brand_deep),
                        column![
                            text(headline)
                                .size(12.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                            text(subtitle)
                                .size(11.0)
                                .font(ui_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        ]
                        .spacing(2),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([9, 12]))
                .style(move |_| flat_surface(p.brand_mist, 11.0.into())),
            );
        }
        UpdateStatus::Available(info) => {
            let size_text = info
                .asset_size
                .map(|s| format!(" · {}", format_bytes(s)))
                .unwrap_or_default();
            let sha_text = if info.expected_sha256.is_some() {
                " · SHA-256 校验"
            } else {
                ""
            };
            let mut banner = column![
                row![
                    leaf_dot(7.0, brand),
                    text(format!("发现新版本 v{}", info.version))
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                    typo::inline_code(format!("{}{size_text}{sha_text}", info.asset_name), p),
                    space::horizontal(),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            ]
            .spacing(6);

            if !info.notes.is_empty() {
                let preview: String = info
                    .notes
                    .lines()
                    .take(6)
                    .collect::<Vec<_>>()
                    .join("\n");
                banner = banner.push(
                    container(
                        text(preview)
                            .size(11.0)
                            .font(ui_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([7, 10]))
                    .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                );
            }

            let primary_label = if info.archive_kind.supports_in_place_replace() {
                format!("下载并重启更新 (v{})", info.version)
            } else {
                format!("下载安装包 (v{})", info.version)
            };

            let mut actions = row![].spacing(8).align_y(Alignment::Center);
            if can_replace || !info.archive_kind.supports_in_place_replace() {
                actions = actions.push(leaf_primary_btn(primary_label, p, Message::StartAppUpdate));
            }
            if !info.release_page_url.is_empty() {
                actions = actions.push(
                    button(
                        text("查看发布页")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    )
                    .padding([6, 11])
                    .style(flat_button(
                        p.bg_paper,
                        p.bg_tint_hover,
                        ink1,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::OpenReleasePage(info.release_page_url.clone())),
                );
            }
            actions = actions.push(
                button(
                    text("忽略此版本")
                        .size(11.0)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([5, 9])
                .style(flat_button(
                    iced::Color::TRANSPARENT,
                    p.bg_tint_hover,
                    ink2,
                    capsule_cut_radius(),
                ))
                .on_press(Message::SkipAvailableUpdate),
            );
            banner = banner.push(actions);

            if info.archive_kind.supports_in_place_replace()
                && let Some(reason) = upd
                    .install_target
                    .as_ref()
                    .and_then(|t| t.reason.as_deref())
            {
                banner = banner.push(
                    text(reason)
                        .size(10.5)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
            }

            if let Some(err) = upd.last_error.as_deref() {
                banner = banner.push(
                    text(format!("上次更新失败：{err}"))
                        .size(10.5)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(coral),
                );
            }

            card = card.push(
                container(banner)
                    .width(Length::Fill)
                    .padding(Padding::from([10, 12]))
                    .style(move |_| flat_surface(p.brand_mist, 12.0.into())),
            );
        }
        UpdateStatus::Error(err) => {
            card = card.push(
                text(format!("检查/更新失败：{err}"))
                    .size(11.0)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(coral),
            );
        }
    }

    // Source URL & silent auto-check toggle
    let mut source_row = row![
        container(
            text_input(
                "留空默认 GitHub（quickagent-lab/quickagent），或填内网 latest.json URL",
                &upd.source_url,
            )
            .on_input(Message::SettingsUpdateSourceChanged)
            .size(11.5)
            .font(mono_font())
            .padding([6, 9])
            .style(borderless_input(p)),
        )
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if !upd.source_url.trim().is_empty() {
        source_row = source_row.push(
            button(
                text("恢复默认")
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([5, 10])
            .style(flat_button(
                p.bg_tint_solid,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::SettingsResetUpdateSource),
        );
    }

    card = card
        .push(
            column![
                typo::field_label("更新源地址（可选：GitHub 仓库或内网 latest.json）", p),
                source_row,
            ]
            .spacing(4),
        )
        .push(
            row![
                button(
                    text(if upd.auto_check {
                        "✓ 启动时静默检查更新"
                    } else {
                        "启动时静默检查更新（已关闭）"
                    })
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(if upd.auto_check { brand_deep } else { ink3 }),
                )
                .padding([5, 11])
                .style(flat_button(
                    if upd.auto_check {
                        p.brand_soft
                    } else {
                        p.bg_tint_solid
                    },
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::SettingsToggleAutoCheckUpdates),
                space::horizontal(),
            ]
            .align_y(Alignment::Center),
        );

    column![
        typo::field_label("应用更新", p),
        container(card)
            .padding(Padding::from([4, 0]))
            .width(Length::Fill)
            .style(move |_| super::modal_settings::settings_card(p, 14.0)),
    ]
    .spacing(8)
    .into()
}

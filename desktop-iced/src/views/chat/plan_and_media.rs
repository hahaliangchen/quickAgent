use crate::icons::{chevron_icon, plan_check_icon};
use crate::kernel::workspace_basename;
use crate::state::*;
use crate::theme::*;
use crate::views::{mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::gradient::Linear;
use iced::widget::{button, column, container, image, row, space, text};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Gradient, Length, Padding, Radians, Shadow};

use super::truncate_single_line;

fn is_step_done(status: &str) -> bool {
    matches!(status, "completed" | "done")
}

fn is_step_running(status: &str) -> bool {
    matches!(status, "in_progress" | "running")
}

fn is_step_blocked(status: &str) -> bool {
    status == "blocked"
}

fn is_step_failed(status: &str) -> bool {
    matches!(status, "interrupted" | "failed")
}

#[derive(Clone, Copy)]
struct PlanChrome {
    track_bg: Color,
    active_row_bg: Color,
    active_halo: Color,
    done_title: Color,
    pending_dot: Color,
    grad_start: Color,
    grad_mid: Color,
    grad_end: Color,
    brand_hex: &'static str,
    white_hex: &'static str,
}

fn plan_chrome(tone: PaperTone) -> PlanChrome {
    match tone {
        PaperTone::PureWhite => PlanChrome {
            track_bg: Color::from_rgb8(0xE8, 0xF0, 0xEC),
            active_row_bg: Color::from_rgb8(0xED, 0xF8, 0xF3),
            active_halo: Color::from_rgb8(0xD2, 0xEF, 0xE2),
            done_title: Color::from_rgb8(0x34, 0x40, 0x3C),
            pending_dot: Color::from_rgb8(0xB8, 0xC4, 0xBF),
            // Smooth Aurora-Jade horizontal gradient (deep teal -> emerald -> mint-cyan)
            grad_start: Color::from_rgb8(0x0D, 0x85, 0x62),
            grad_mid: Color::from_rgb8(0x1D, 0xB5, 0x84),
            grad_end: Color::from_rgb8(0x47, 0xE2, 0xB0),
            brand_hex: "#1D9E75",
            white_hex: "#FFFFFF",
        },
        PaperTone::WarmCotton => PlanChrome {
            track_bg: Color::from_rgb8(0xE8, 0xE4, 0xDA),
            active_row_bg: Color::from_rgb8(0xEB, 0xF4, 0xEE),
            active_halo: Color::from_rgb8(0xD1, 0xE8, 0xDC),
            done_title: Color::from_rgb8(0x3D, 0x41, 0x3A),
            pending_dot: Color::from_rgb8(0xBF, 0xBC, 0xB2),
            grad_start: Color::from_rgb8(0x0E, 0x7E, 0x5C),
            grad_mid: Color::from_rgb8(0x1C, 0xAB, 0x7C),
            grad_end: Color::from_rgb8(0x44, 0xD8, 0xA6),
            brand_hex: "#1B936D",
            white_hex: "#FAF8F3",
        },
        PaperTone::FlatInk => PlanChrome {
            track_bg: Color::from_rgb8(0x22, 0x2F, 0x2B),
            active_row_bg: Color::from_rgb8(0x17, 0x2A, 0x24),
            active_halo: Color::from_rgb8(0x1F, 0x44, 0x38),
            done_title: Color::from_rgb8(0xAD, 0xBC, 0xB7),
            pending_dot: Color::from_rgb8(0x52, 0x64, 0x5E),
            grad_start: Color::from_rgb8(0x16, 0x99, 0x71),
            grad_mid: Color::from_rgb8(0x29, 0xC8, 0x96),
            grad_end: Color::from_rgb8(0x63, 0xF2, 0xC4),
            brand_hex: "#29BE8F",
            white_hex: "#0C1412",
        },
    }
}

fn find_focus_step<'a>(
    steps: &'a [crate::kernel::PlanStepItem],
) -> Option<(&'a str, String)> {
    let pick = |pred: fn(&str) -> bool| -> Option<(&'a str, String)> {
        for step in steps {
            if let Some(sub) = step.substeps.iter().find(|c| pred(&c.status)) {
                return Some((sub.status.as_str(), sub.title.clone()));
            }
            if pred(&step.status) {
                return Some((step.status.as_str(), step.title.clone()));
            }
        }
        None
    };
    pick(is_step_failed)
        .or_else(|| pick(is_step_blocked))
        .or_else(|| pick(is_step_running))
}

fn compute_progress_ratio(steps: &[crate::kernel::PlanStepItem]) -> f32 {
    if steps.is_empty() {
        return 0.0;
    }
    let mut weight = 0.0f32;
    for step in steps {
        if is_step_done(&step.status) {
            weight += 1.0;
        } else if is_step_running(&step.status) {
            let sub_total = step.substeps.len();
            if sub_total > 0 {
                let sub_done = step.substeps.iter().filter(|c| is_step_done(&c.status)).count();
                weight += (sub_done as f32 / sub_total as f32).clamp(0.18, 0.90);
            } else {
                weight += 0.35;
            }
        }
    }
    (weight / steps.len() as f32).clamp(0.0, 1.0)
}

fn build_gradient_progress_bar<'a>(
    ratio: f32,
    width: f32,
    start: Color,
    mid: Color,
    end: Color,
    track: Color,
) -> Element<'a, Message> {
    let filled = (ratio.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let rem = 1000u16.saturating_sub(filled);
    let mut bar = row![].width(Length::Fill).height(Length::Fixed(5.0));
    if filled > 0 {
        bar = bar.push(
            container(space())
                .width(Length::FillPortion(filled))
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Gradient(Gradient::Linear(
                        Linear::new(Radians(std::f32::consts::FRAC_PI_2))
                            .add_stop(0.0, start)
                            .add_stop(0.55, mid)
                            .add_stop(1.0, end),
                    ))),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 999.0.into(),
                    },
                    shadow: Shadow::default(),
                    ..container::Style::default()
                }),
        );
    }
    if rem > 0 {
        bar = bar.push(space().width(Length::FillPortion(rem)));
    }
    container(bar)
        .width(Length::Fixed(width))
        .height(Length::Fixed(5.0))
        .style(move |_| flat_surface(track, 999.0.into()))
        .into()
}

pub(super) fn view_plan_progress<'a>(
    steps: &'a [crate::kernel::PlanStepItem],
    plan_expanded_override: Option<bool>,
    task_running: bool,
    running_badge: Option<&super::TurnDurationBadge>,
    p: Palette,
    tone: PaperTone,
    content_w: f32,
    toggle: impl FnOnce(bool) -> Message,
) -> Element<'a, Message> {
    if steps.is_empty() {
        return space().width(0).height(0).into();
    }

    let is_dark = tone.is_dark();
    let chrome = plan_chrome(tone);
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let coral = rgba(p.coral);
    let ochre = rgba(p.ochre);

    let total = steps.len();
    let done = steps.iter().filter(|s| is_step_done(&s.status)).count();
    let has_failed = steps
        .iter()
        .any(|s| is_step_failed(&s.status) || s.substeps.iter().any(|c| is_step_failed(&c.status)));
    let has_blocked = steps
        .iter()
        .any(|s| is_step_blocked(&s.status) || s.substeps.iter().any(|c| is_step_blocked(&c.status)));
    let has_halted = has_failed || has_blocked;
    let all_done = total > 0 && done == total && !has_halted;
    let ratio = compute_progress_ratio(steps);

    // Smart default: expanded while work is active/incomplete, calm compact single-line once 100% done
    let expanded = plan_expanded_override.unwrap_or(!all_done);

    let (dot_color, grad_start, grad_mid, grad_end) = if has_failed {
        (
            coral,
            Color::from_rgb8(0xB9, 0x2F, 0x22),
            coral,
            Color::from_rgb8(0xF5, 0x82, 0x73),
        )
    } else if has_blocked {
        (
            ochre,
            Color::from_rgb8(0xA6, 0x67, 0x00),
            ochre,
            Color::from_rgb8(0xF4, 0xB9, 0x42),
        )
    } else if !all_done && !task_running {
        (
            ink3,
            Color::from_rgb8(0x6D, 0x7C, 0x77),
            ink3,
            Color::from_rgb8(0x9E, 0xAC, 0xA7),
        )
    } else {
        (brand, chrome.grad_start, chrome.grad_mid, chrome.grad_end)
    };

    // Option 1: frameless flush-left header directly on canvas with continuous gradient bar (no segments, no box, no divider)
    let bar_w = (content_w * 0.28).clamp(96.0, 180.0);
    let progress_bar = build_gradient_progress_bar(
        ratio,
        bar_w,
        grad_start,
        grad_mid,
        grad_end,
        chrome.track_bg,
    );

    let mut header_row = row![
        leaf_dot(7.0, dot_color),
        text("任务计划")
            .size(12.5)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        progress_bar,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if all_done {
        header_row = header_row.push(
            text(format!("{done}/{total} 已完成"))
                .size(11.5)
                .font(mono_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    } else if !expanded
        && let Some((status, title)) = find_focus_step(steps)
    {
        let reserved = if running_badge.is_some() { 285.0 } else { 190.0 };
        let avail = content_w - bar_w - reserved;
        header_row = header_row.push(
            text(format!("{done}/{total}"))
                .size(11.5)
                .font(mono_font())
                .color(ink2),
        );
        if avail >= 60.0 {
            let max_chars = (avail / 12.0).clamp(6.0, 28.0) as usize;
            let short_title = truncate_single_line(&title, max_chars);
            header_row = header_row.push(
                text(short_title)
                    .size(11.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if is_step_failed(status) {
                        coral
                    } else if is_step_blocked(status) {
                        ochre
                    } else {
                        ink1
                    }),
            );
        }
    } else {
        header_row = header_row.push(
            text(format!("{done}/{total}"))
                .size(11.5)
                .font(mono_font())
                .color(ink2),
        );
    }

    header_row = header_row.push(space::horizontal());
    if let Some(badge) = running_badge {
        header_row = header_row.push(super::view_turn_duration_badge(badge, p, true));
    }
    header_row = header_row.push(chevron_icon(expanded, is_dark));

    let header_btn = button(header_row.width(Length::Fill))
        .width(Length::Fill)
        .padding(Padding {
            top: 4.0,
            right: 4.0,
            bottom: 4.0,
            left: 0.0,
        })
        .style(ghost_button(ink1, ink1))
        .on_press(toggle(!expanded));

    let mut root_col = column![header_btn].spacing(6).width(Length::Fill);

    if expanded {
        let mut list_col = column![].spacing(4).width(Length::Fill);

        for (idx, step) in steps.iter().enumerate() {
            let done_s = is_step_done(&step.status);
            let run_s = is_step_running(&step.status);
            let fail_s = is_step_failed(&step.status);
            let blk_s = is_step_blocked(&step.status);
            let highlighted = run_s || fail_s || blk_s;

            let node: Element<'a, Message> = if done_s {
                container(plan_check_icon(9.5, chrome.white_hex))
                    .width(Length::Fixed(17.0))
                    .height(Length::Fixed(17.0))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .style(move |_| flat_surface(brand, 999.0.into()))
                    .into()
            } else if highlighted {
                let (inner_dot, halo_bg) = if fail_s {
                    (coral, p.coral_soft)
                } else if blk_s {
                    (ochre, p.ochre_soft)
                } else {
                    (
                        if task_running { brand } else { ink3 },
                        if task_running {
                            chrome.active_halo
                        } else {
                            p.bg_tint_hover
                        },
                    )
                };
                container(leaf_dot(7.0, inner_dot))
                    .width(Length::Fixed(17.0))
                    .height(Length::Fixed(17.0))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .style(move |_| flat_surface(halo_bg, 999.0.into()))
                    .into()
            } else {
                container(
                    text(format!("{}", idx + 1))
                        .size(10.0)
                        .font(mono_font())
                        .color(ink2),
                )
                .width(Length::Fixed(17.0))
                .height(Length::Fixed(17.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| flat_surface(p.bg_tint_solid, 999.0.into()))
                .into()
            };

            let title_color = if highlighted {
                if fail_s {
                    coral
                } else if blk_s {
                    ochre
                } else {
                    ink1
                }
            } else if done_s {
                chrome.done_title
            } else {
                ink2
            };

            let mut step_body = column![
                text(step.title.clone())
                    .size(12.5)
                    .font(if highlighted { semibold_font() } else { ui_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(title_color),
            ]
            .spacing(3)
            .width(Length::Fill);

            if highlighted
                && let Some(note) = step.note.as_deref().filter(|s| !s.trim().is_empty())
            {
                step_body = step_body.push(
                    text(note.trim().to_owned())
                        .size(11.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                );
            }

            if !step.substeps.is_empty() && (highlighted || !done_s) {
                let mut sub_col = column![]
                    .spacing(4)
                    .padding(Padding {
                        top: 3.0,
                        right: 0.0,
                        bottom: 1.0,
                        left: 1.0,
                    })
                    .width(Length::Fill);
                for sub in &step.substeps {
                    let s_done = is_step_done(&sub.status);
                    let s_run = is_step_running(&sub.status);
                    let s_fail = is_step_failed(&sub.status);
                    let s_blk = is_step_blocked(&sub.status);
                    let sub_icon: Element<'a, Message> = if s_done {
                        container(plan_check_icon(9.5, chrome.brand_hex))
                            .width(Length::Fixed(12.0))
                            .align_x(Alignment::Center)
                            .into()
                    } else if s_fail {
                        container(leaf_dot(6.0, coral))
                            .width(Length::Fixed(12.0))
                            .align_x(Alignment::Center)
                            .into()
                    } else if s_blk {
                        container(leaf_dot(6.0, ochre))
                            .width(Length::Fixed(12.0))
                            .align_x(Alignment::Center)
                            .into()
                    } else if s_run {
                        container(leaf_dot(6.0, if task_running { brand } else { ink3 }))
                            .width(Length::Fixed(12.0))
                            .align_x(Alignment::Center)
                            .into()
                    } else {
                        container(leaf_dot(5.0, chrome.pending_dot))
                            .width(Length::Fixed(12.0))
                            .align_x(Alignment::Center)
                            .into()
                    };
                    let sub_color = if s_fail {
                        coral
                    } else if s_blk {
                        ochre
                    } else if s_run {
                        ink1
                    } else if s_done {
                        ink2
                    } else {
                        ink3
                    };
                    sub_col = sub_col.push(
                        row![
                            sub_icon,
                            text(sub.title.clone())
                                .size(11.5)
                                .font(if s_run || s_fail || s_blk {
                                    semibold_font()
                                } else {
                                    ui_font()
                                })
                                .shaping(text::Shaping::Advanced)
                                .color(sub_color),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    );
                }
                step_body = step_body.push(sub_col);
            }

            let step_row = row![
                container(node).padding(Padding {
                    top: 1.0,
                    ..Padding::ZERO
                }),
                step_body,
            ]
            .spacing(9)
            .align_y(Alignment::Start)
            .width(Length::Fill);

            if highlighted {
                let row_bg = if fail_s {
                    p.coral_soft
                } else if blk_s {
                    p.ochre_soft
                } else {
                    chrome.active_row_bg
                };
                list_col = list_col.push(
                    container(step_row)
                        .padding(Padding::from([8, 10]))
                        .width(Length::Fill)
                        .style(move |_| flat_surface(row_bg, 10.0.into())),
                );
            } else {
                list_col = list_col.push(
                    container(step_row)
                        .padding(Padding::from([4, 10]))
                        .width(Length::Fill),
                );
            }
        }

        root_col = root_col.push(
            container(paper_scroll(list_col, p))
                .max_height(216.0)
                .width(Length::Fill),
        );
    }

    container(root_col)
        .padding(Padding {
            top: 2.0,
            right: 0.0,
            bottom: 2.0,
            left: 0.0,
        })
        .width(Length::Fixed(content_w))
        .into()
}

pub(super) fn approval_tool_label(tool: &str) -> &'static str {
    match tool {
        "exec_command" | "run_program" => "运行命令",
        "write_stdin" => "向命令会话写入输入或读取输出",
        "kill_session" => "终止命令会话",
        "run_project_script" => "运行项目脚本",
        "install_dependencies" => "安装依赖",
        "stop_project_process" => "停止项目进程",
        "browser_open" => "打开浏览器",
        "browser_click" => "在浏览器里点击",
        "browser_press_key" => "在浏览器里按键",
        "browser_upload" => "在浏览器里上传文件",
        "browser_screenshot" => "浏览器截图",
        "browser_read" => "读取浏览器页面",
        "browser_wait" => "等待浏览器页面",
        "browser_diagnostics" => "读取浏览器诊断",
        "browser_close" => "关闭浏览器",
        "write_file" => "写入工作区外的文件",
        "edit_file" | "replace_range" => "修改工作区外的文件",
        "sync_git" => "同步 Git 仓库",
        "read_git" => "读取工作区外的 Git 仓库",
        "read_file" | "read_file_lines" => "读取工作区外的文件",
        "list_dir" => "查看工作区外的目录",
        "search_text" => "在工作区外搜索",
        _ => "敏感操作授权",
    }
}

pub(super) fn view_visual_evidence_strip<'a>(
    app: &'a AppRuntime,
    items: &[&crate::kernel::VisualEvidenceItem],
    content_w: f32,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let gallery: Vec<LightboxItem> = items
        .iter()
        .filter_map(|it| {
            let key = format!("{}/{}", it.task_id, it.artifact_id);
            let path = app
                .visual_cache_paths
                .get(&key)
                .cloned()
                .or_else(|| {
                    let direct = std::path::PathBuf::from(&it.artifact_id);
                    direct.is_file().then_some(direct)
                })?;
            Some(LightboxItem {
                title: workspace_basename(&it.artifact_id),
                subtitle: format!("{} · 视觉证据", it.tool),
                path,
                task_id: Some(it.task_id.clone()),
            })
        })
        .collect();

    let mut strip = row![].spacing(10).align_y(Alignment::Center);
    for it in items.iter().take(8) {
        let key = format!("{}/{}", it.task_id, it.artifact_id);
        let local_path = app
            .visual_cache_paths
            .get(&key)
            .cloned()
            .or_else(|| {
                let direct = std::path::PathBuf::from(&it.artifact_id);
                direct.is_file().then_some(direct)
            });

        let thumb_body: Element<'a, Message> = if let Some(pth) = local_path.as_ref() {
            container(
                image(image::Handle::from_path(pth))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::Contain),
            )
            .width(Length::Fixed(136.0))
            .height(Length::Fixed(82.0))
            .padding(6)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
            .into()
        } else {
            container(
                text(if app.failed_visual_downloads.contains_key(&key)
                    && !app.pending_visual_downloads.contains(&key)
                { "图片不可用" } else { "加载图片…" })
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            )
            .width(Length::Fixed(136.0))
            .height(Length::Fixed(82.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
            .into()
        };

        let short_name = truncate_single_line(&workspace_basename(&it.artifact_id), 14);
        let dl_source = if let Some(pth) = local_path.clone() {
            crate::kernel::DownloadAssetSource::LocalFile {
                path: pth,
                suggested_name: Some(workspace_basename(&it.artifact_id)),
            }
        } else {
            crate::kernel::DownloadAssetSource::VisualArtifact {
                task_id: it.task_id.clone(),
                artifact_id: it.artifact_id.clone(),
                suggested_name: Some(workspace_basename(&it.artifact_id)),
            }
        };
        let badge_row = row![
            container(
                text(truncate_single_line(&it.tool, 10))
                    .size(9.5)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(brand_deep),
            )
            .padding([1, 5])
            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
            text(short_name)
                .size(10.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        ]
        .spacing(5)
        .align_y(Alignment::Center);

        let lb_idx = local_path.as_ref().and_then(|pth| gallery.iter().position(|g| {
            &g.path == pth && g.title == workspace_basename(&it.artifact_id)
                && g.task_id.as_deref() == Some(it.task_id.as_str())
        }));

        let mut thumb_btn = button(
            container(thumb_body).id(iced::widget::Id::new("visual-evidence-thumbnail")),
        )
        .padding(0)
        .style(flat_button(
            Color::TRANSPARENT,
            p.bg_tint_hover,
            ink1,
            10.0.into(),
        ));
        if let Some(index) = lb_idx {
            thumb_btn = thumb_btn.on_press(Message::OpenLightbox {
                items: gallery.clone(),
                index,
            });
        }

        let card = container(column![thumb_btn, badge_row].spacing(6))
            .padding(8)
            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()));

        strip = strip.push(crate::views::ui::image_menu::target(card, dl_source));
    }

    container(
        paper_scroll_x(
            strip.padding(Padding {
                bottom: 4.0,
                ..Padding::ZERO
            }),
            p,
        )
        .width(Length::Fixed((content_w - 30.0).max(200.0))),
    )
    .padding(Padding {
        left: 30.0,
        ..Padding::ZERO
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::{compute_progress_ratio, find_focus_step};
    use crate::kernel::PlanStepItem;

    fn step(title: &str, status: &str, substeps: Vec<PlanStepItem>) -> PlanStepItem {
        PlanStepItem {
            title: title.to_owned(),
            status: status.to_owned(),
            note: None,
            substeps,
        }
    }

    #[test]
    fn focus_step_prefers_active_substep_and_severity_order() {
        let running_with_sub = vec![
            step("第一步", "done", vec![]),
            step(
                "第二步",
                "in_progress",
                vec![
                    step("子步骤 A", "done", vec![]),
                    step("子步骤 B", "in_progress", vec![]),
                ],
            ),
            step("第三步", "pending", vec![]),
        ];
        assert_eq!(
            find_focus_step(&running_with_sub),
            Some(("in_progress", "子步骤 B".to_owned()))
        );
        let ratio = compute_progress_ratio(&running_with_sub);
        assert!(ratio > 0.45 && ratio < 0.55, "ratio={ratio}");

        let failed_overrides_running = vec![
            step("进行中步骤", "in_progress", vec![]),
            step(
                "受阻步骤",
                "blocked",
                vec![step("失败子步骤", "failed", vec![])],
            ),
        ];
        assert_eq!(
            find_focus_step(&failed_overrides_running),
            Some(("failed", "失败子步骤".to_owned()))
        );
    }
}

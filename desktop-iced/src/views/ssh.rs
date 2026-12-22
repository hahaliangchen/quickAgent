//! SSH Workbench — strictly aligned with Web (`frontend/src/builtin_plugins/ssh/`)
//! featuring 3-column layout (Servers + Activity | Multi-Tab Terminal | SFTP Explorer),
//! Follow-AI synchronization, Oh My Zsh `robbyrussell` colorful prompts, and ANSI 16/256/24-bit rendering.

use crate::ansi::{TerminalPalette, parse_ansi_lines};
use crate::icons::{
    DockIcon, UiIcon, dock_icon, material_file_icon, material_folder_icon, ui_icon,
};
use crate::kernel::{join_remote_posix, parent_remote_posix};
use crate::preview_syntax::shell_spans;
use crate::state::*;
use crate::theme::*;
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::{bold_font, leaf_primary_btn, mono_font, panel_resizer, semibold_font, ui_font};
use crate::widgets::{OwnedTextSpan, leaf_dot, selectable_rich_text};
use iced::widget::{
    button, column, container, row, space, text, text_input,
};
use iced::{Alignment, Color, Element, Length, Padding};

fn fmt_sftp_size(bytes: Option<u64>) -> String {
    match bytes {
        None => String::new(),
        Some(b) if b < 1024 => format!("{b} B"),
        Some(b) if b < 1024 * 1024 => format!("{:.1} KiB", b as f64 / 1024.0),
        Some(b) => format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0)),
    }
}

fn terminal_text<'a>(
    spans: Vec<OwnedTextSpan>,
    tp: TerminalPalette,
    size: f32,
) -> Element<'a, Message> {
    selectable_rich_text(
        spans,
        size,
        16.0,
        f32::INFINITY,
        mono_font(),
        tp.foreground,
        Color { a: 0.28, ..tp.ansi16[4] },
    )
}

fn view_ansi_block<'a>(
    chunks: &[(&str, Color)],
    tp: TerminalPalette,
    is_dark: bool,
) -> Element<'a, Message> {
    const MAX_RENDER_LINES: usize = 160;
    let mut spans = Vec::new();
    for &(raw, default_fg) in chunks {
        if raw.trim().is_empty() {
            continue;
        }
        let lines = parse_ansi_lines(raw.trim_end_matches(['\r', '\n']));
        let total = lines.len();
        if !spans.is_empty() {
            spans.push(OwnedTextSpan::new("\n", default_fg, mono_font()));
        }
        for (i, line) in lines.into_iter().take(MAX_RENDER_LINES).enumerate() {
            if i > 0 {
                spans.push(OwnedTextSpan::new("\n", default_fg, mono_font()));
            }
            spans.extend(line.into_iter().map(|s| {
                let color = s.fg.map(|c| tp.resolve(c, is_dark, s.dim))
                    .unwrap_or(if s.dim { tp.muted } else { default_fg });
                let font = iced::Font {
                    weight: if s.bold { iced::font::Weight::Bold } else { iced::font::Weight::Normal },
                    style: if s.italic { iced::font::Style::Italic } else { iced::font::Style::Normal },
                    ..mono_font()
                };
                OwnedTextSpan {
                    underline: s.underline,
                    strikethrough: s.strike,
                    ..OwnedTextSpan::new(s.text, color, font)
                }
            }));
        }
        if total > MAX_RENDER_LINES {
            spans.push(OwnedTextSpan::new(
                format!("\n…（已截断，共 {total} 行）"), tp.muted, mono_font(),
            ));
        }
    }
    terminal_text(spans, tp, 12.0)
}

/// Oh My Zsh `robbyrussell`-inspired colorful prompt line:
/// `➜  root@host  /opt/rag-go  git:(main) ✗  ❯`
fn view_omz_prompt_spans<'a>(
    ok: bool,
    host_label: &str,
    cwd: &str,
    git_branch: Option<&str>,
    git_dirty: bool,
    omz_active: bool,
    tp: TerminalPalette,
    trailing_cmd: Option<Vec<OwnedTextSpan>>,
) -> Element<'a, Message> {
    let mut spans = Vec::new();
    let bold_mono = iced::Font {
        weight: iced::font::Weight::Bold,
        ..mono_font()
    };
    let status = if ok { tp.ansi16[2] } else { tp.ansi16[1] };
    if omz_active {
        spans.push(OwnedTextSpan::new("➜ ", status, bold_mono));
        spans.push(OwnedTextSpan::new(host_label, tp.ansi16[5], bold_mono));
        spans.push(OwnedTextSpan::new(" ", tp.foreground, mono_font()));
        spans.push(OwnedTextSpan::new(cwd, tp.ansi16[6], bold_mono));
        if let Some(br) = git_branch.filter(|br| !br.trim().is_empty()) {
            spans.push(OwnedTextSpan::new(" git:(", tp.ansi16[4], bold_mono));
            spans.push(OwnedTextSpan::new(br, tp.ansi16[1], bold_mono));
            spans.push(OwnedTextSpan::new(")", tp.ansi16[4], bold_mono));
            if git_dirty {
                spans.push(OwnedTextSpan::new(" ✗", tp.ansi16[3], bold_mono));
            }
        }
        spans.push(OwnedTextSpan::new(" ❯", status, bold_mono));
    } else {
        spans.push(OwnedTextSpan::new(format!("{host_label}:{cwd}$"), tp.foreground, mono_font()));
    }
    if let Some(cmd) = trailing_cmd {
        spans.push(OwnedTextSpan::new(" ", tp.foreground, mono_font()));
        spans.extend(cmd);
    }
    terminal_text(spans, tp, 12.0)
}

fn view_ai_terminal_exchange<'a>(
    card: &SshCommandCard,
    live_raw: Option<&str>,
    omz_active: bool,
    tp: TerminalPalette,
    is_dark: bool,
) -> Element<'a, Message> {
    let label = |value: &'static str, color| {
        text(value).size(11.0).font(semibold_font()).shaping(text::Shaping::Advanced).color(color)
    };
    let copy = |body: String, notice: &'static str| {
        button(ui_icon(UiIcon::Copy, 11.5, tp.muted))
            .padding([2, 4])
            .style(ghost_button(tp.muted, tp.foreground))
            .on_press(Message::CopyToClipboard(body, notice.into()))
    };
    let input = container(column![
        row![label("AI 输入", tp.ansi16[4]), text(card.tool_name.clone()).size(10.5).font(mono_font()).color(tp.muted), space::horizontal(),
            copy(card.command.clone(), "已复制 AI 输入")].spacing(8).align_y(Alignment::Center),
        view_omz_prompt_spans(
            card.running || card.exit_code.unwrap_or(0) == 0,
            &card.host_label, &card.cwd, card.git_branch.as_deref(), card.git_dirty,
            omz_active, tp, None,
        ),
        terminal_text(
            if is_ssh_exec_tool(&card.tool_name) {
                shell_spans(&card.command, is_dark, tp.foreground, mono_font())
            } else {
                vec![OwnedTextSpan::new(&card.command, tp.foreground, mono_font())]
            },
            tp,
            12.0,
        ),
    ].spacing(4))
        .width(Length::FillPortion(9))
        .padding([7, 10])
        .style(move |_| flat_surface(tp.card_header_bg, 8.0.into()));

    let (status, color) = match (card.running, card.exit_code) {
        (true, _) => ("执行中…".to_owned(), tp.ansi16[4]),
        (false, Some(0)) => ("退出 0".to_owned(), tp.ansi16[2]),
        (false, Some(code)) => (format!("退出 {code}"), tp.ansi16[1]),
        (false, None) => ("已结束".to_owned(), tp.muted),
    };
    let chunks = [
        (card.output_ansi.as_str(), tp.foreground),
        (card.stderr_ansi.as_str(), tp.ansi16[1]),
        (live_raw.unwrap_or_default(), tp.foreground),
    ];
    let mut header = row![label("终端输出", tp.foreground), space::horizontal(),
        text(status).size(10.5).shaping(text::Shaping::Advanced).color(color),
    ].spacing(8).align_y(Alignment::Center);
    let plain: Vec<_> = chunks.iter().filter(|(raw, _)| !raw.trim().is_empty())
        .map(|(raw, _)| crate::kernel::strip_ansi_escapes(raw.trim_end_matches(['\r', '\n'])))
        .collect();
    let output = if plain.is_empty() {
        let empty = if card.running { "等待输出…" } else { "无输出" };
        label(empty, tp.muted).into()
    } else {
        header = header.push(copy(plain.join("\n"), "已复制终端输出"));
        view_ansi_block(&chunks, tp, is_dark)
    };
    let response = container(column![header, output].spacing(5))
        .width(Length::FillPortion(9))
        .padding([7, 10])
        .style(move |_| flat_surface(tp.card_bg, 8.0.into()));
    column![
        row![space().width(Length::FillPortion(1)), input].width(Length::Fill),
        row![response, space().width(Length::FillPortion(1))].width(Length::Fill),
    ].spacing(5).width(Length::Fill).into()
}

fn view_ssh_command_card<'a>(
    card: &SshCommandCard,
    omz_active: bool,
    tp: TerminalPalette,
    is_dark: bool,
) -> Element<'a, Message> {
    let ok = card.running || card.exit_code.unwrap_or(0) == 0;
    // Human interactive entry keeps its inline shell prompt.
    let mut body = column![view_omz_prompt_spans(
        ok,
        &card.host_label,
        &card.cwd,
        card.git_branch.as_deref(),
        card.git_dirty,
        omz_active,
        tp,
        Some(shell_spans(&card.command, is_dark, tp.foreground, mono_font())),
    )]
    .spacing(4)
    .width(Length::Fill);
    if card.running {
        body = body.push(
            text("⏳ 正在执行远端命令…")
                .size(11.5)
                .font(mono_font())
                .shaping(text::Shaping::Advanced)
                .color(tp.ansi16[4]),
        );
    }
    if !card.output_ansi.trim().is_empty() || !card.stderr_ansi.trim().is_empty() {
        body = body.push(view_ansi_block(&[
            (&card.output_ansi, tp.foreground), (&card.stderr_ansi, tp.ansi16[1]),
        ], tp, is_dark));
    }
    if let Some(code) = card.exit_code
        && code != 0
    {
        body = body.push(
            text(format!("[退出码 {code}]"))
                .size(11.0)
                .font(mono_font())
                .shaping(text::Shaping::Advanced)
                .color(tp.ansi16[1]),
        );
    }
    body.into()
}

pub fn view_ssh<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ink4 = rgba(p.ink_4);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let is_dark = app.tone.is_dark();
    let tp = TerminalPalette::for_theme(is_dark);

    let active_srv = app
        .ssh
        .servers
        .iter()
        .find(|s| app.ssh.selected_id.as_deref() == Some(s.id.as_str()));

    // 1. Topbar (strictly aligned with Web `builtin_plugins/ssh/page.tsx:199-204`)
    let follow_bg = if app.ssh.follow_ai {
        p.brand_soft
    } else {
        p.bg_tint_solid
    };
    let follow_fg = if app.ssh.follow_ai { brand_deep } else { ink3 };
    let follow_btn = button(
        row![
            leaf_dot(6.0, if app.ssh.follow_ai { brand } else { ink4 }),
            text(if app.ssh.follow_ai {
                "✓ 跟随 AI 操作"
            } else {
                "跟随 AI 操作"
            })
            .size(11.5)
            .font(if app.ssh.follow_ai {
                semibold_font()
            } else {
                ui_font()
            })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(follow_fg),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .style(flat_button(
        follow_bg,
        p.bg_tint_hover,
        follow_fg,
        capsule_cut_radius(),
    ))
    .on_press(Message::SshToggleFollowAi);

    let sftp_toggle_btn = button(
        text(if app.ssh.sftp_panel_open {
            "SFTP ✓"
        } else {
            "SFTP"
        })
        .size(11.0)
        .font(semibold_font())
        .wrapping(text::Wrapping::None)
        .shaping(text::Shaping::Advanced)
        .color(if app.ssh.sftp_panel_open {
            brand_deep
        } else {
            ink2
        }),
    )
    .padding([3, 9])
    .style(flat_button(
        if app.ssh.sftp_panel_open {
            p.brand_soft
        } else {
            p.bg_tint_solid
        },
        p.bg_tint_hover,
        ink1,
        999.0.into(),
    ))
    .on_press(Message::SshToggleSftpPanel);

    let mut top_row = row![
        dock_icon(DockIcon::Ssh, 16.0, brand),
        text("远程终端")
            .size(14.5)
            .font(bold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        sftp_toggle_btn,
        follow_btn,
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(srv) = active_srv {
        top_row = top_row.push(
            container(
                text(format!("{}@{}:{}", srv.username, srv.host, srv.port))
                    .size(11.5)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink2),
            )
            .padding([3, 9])
            .style(move |_| flat_surface(p.bg_tint_solid, 7.0.into())),
        );
        if srv.require_approval {
            top_row = top_row.push(typo::status_pill("需确认", TextTone::Danger, p));
        }
    }
    top_row = top_row.push(leaf_primary_btn("刷新", p, Message::LoadSsh));

    let topbar = container(top_row)
        .height(Length::Fixed(48.0))
        .width(Length::Fill)
        .padding(Padding::from([0, 14]))
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 2. Column 1: Left Sidebar — Servers + Actions + Recent Activity (`page.tsx:207-225`)
    let mut slist = column![].spacing(5).width(Length::Fill);
    if app.ssh.servers.is_empty() {
        slist = slist.push(
            container(
                column![
                    typo::title("没有服务器档案", TitleLevel::H5, p),
                    typo::caption("点击右上角「+ 添加」新建服务器连接。", p),
                ]
                .spacing(4),
            )
            .padding(12)
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
        );
    }
    for srv in &app.ssh.servers {
        let sel = app.ssh.selected_id.as_deref() == Some(srv.id.as_str());
        let tier_tone = if srv.env_tier == "prod" {
            TextTone::Danger
        } else if sel {
            TextTone::Success
        } else {
            TextTone::Secondary
        };
        slist = slist.push(
            button(
                row![
                    column![
                        text(srv.name.clone())
                            .size(12.5)
                            .font(if sel { bold_font() } else { semibold_font() })
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(if sel { brand_deep } else { ink1 }),
                        text(srv.host.clone())
                            .size(11.0)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    if !srv.env_tier.is_empty() {
                        typo::status_pill(srv.env_tier.clone(), tier_tone, p)
                    } else {
                        space().into()
                    },
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(flat_button(
                if sel { p.brand_soft } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                9.0.into(),
            ))
            .on_press(Message::SelectSshServer(srv.id.clone())),
        );
    }

    let mut left_body = column![
        row![
            text("服务器")
                .size(12.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            space::horizontal(),
            button(
                text("＋ 添加")
                    .size(11.0)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([3, 8])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                7.0.into()
            ))
            .on_press(Message::SshOpenServerModal(None)),
        ]
        .align_y(Alignment::Center),
        slist,
    ]
    .spacing(8)
    .width(Length::Fill);

    if let Some(srv) = active_srv {
        let srv_id = srv.id.clone();
        let srv_name = srv.name.clone();
        let srv_host = srv.host.clone();
        left_body = left_body.push(
            row![
                button(
                    text("测试连接")
                        .size(11.0)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                )
                .padding([4, 8])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 7.0.into()))
                .on_press(Message::SshTestServer(srv_id.clone())),
                button(
                    text("设置")
                        .size(11.0)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([4, 8])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 7.0.into()))
                .on_press(Message::SshOpenServerModal(Some(srv_id.clone()))),
                space::horizontal(),
                button(ui_icon(UiIcon::Close, 12.0, coral))
                    .padding([4, 6])
                    .style(flat_button(Color::TRANSPARENT, p.coral_soft, coral, 7.0.into()))
                    .on_press(Message::RequestConfirm(ConfirmDialogState {
                        title: "删除服务器档案？".into(),
                        body: format!("确认删除档案「{srv_name}」({srv_host}) 及其已保存凭据？"),
                        confirm_label: "删除".into(),
                        action: ConfirmAction::DeleteSshServer(srv_id),
                    })),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );

        left_body = left_body.push(
            text("最近活动")
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
        if app.ssh.history.is_empty() {
            left_body = left_body.push(
                text("暂无使用记录")
                    .size(11.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            );
        } else {
            let mut hcol = column![].spacing(4).width(Length::Fill);
            for item in app.ssh.history.iter().take(8) {
                let act_zh = match item.action.as_str() {
                    "terminal" => "终端会话",
                    "exec" => "执行命令",
                    "upload" => "上传文件",
                    "download" => "下载文件",
                    "read_file" => "预览文件",
                    "write_file" => "修改目录",
                    _ => item.summary.as_str(),
                };
                let mut hrow = row![
                    text(act_zh)
                        .size(11.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    space::horizontal(),
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                if let Some(tid) = item.task_id.clone() {
                    hrow = hrow.push(
                        button(
                            text("会话↗")
                                .size(10.0)
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([1, 5])
                        .style(flat_button(
                            p.brand_soft,
                            p.bg_tint_hover,
                            brand_deep,
                            5.0.into(),
                        ))
                        .on_press(Message::SelectTask(tid)),
                    );
                }
                hcol = hcol.push(
                    container(
                        column![
                            hrow,
                            text(
                                item.remote_path
                                    .as_deref()
                                    .unwrap_or(item.created_at.as_str())
                            )
                            .size(10.0)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                        ]
                        .spacing(1),
                    )
                    .padding([4, 6])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 6.0.into())),
                );
            }
            left_body = left_body.push(hcol);
        }
    }

    let left_w = app.splits.ssh_left_width.clamp(184.0, 260.0);
    let left_rail = container(paper_scroll(left_body, p).height(Length::Fill))
        .width(Length::Fixed(left_w))
        .height(Length::Fill)
        .padding(10)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 3. Column 2: Center Terminal Column — Multi-Tab Bar + Oh My Zsh ANSI Pane
    let active_tab_key = app.ssh.active_term_tab.as_deref();
    let mut tabs_row = row![].spacing(4).align_y(Alignment::Center);

    for (tab_key, task_id, srv_id) in &app.ssh.ai_tab_order {
        let is_active = active_tab_key == Some(tab_key.as_str());
        let srv_name = app
            .ssh
            .servers
            .iter()
            .find(|s| s.id == *srv_id)
            .map(|s| s.name.as_str())
            .unwrap_or("SSH");
        let same_srv_count = app
            .ssh
            .ai_tab_order
            .iter()
            .filter(|(_, _, sid)| sid == srv_id)
            .count();
        let label = if same_srv_count > 1 {
            let short_id = &task_id[task_id.len().saturating_sub(6)..];
            format!("{srv_name} · AI · {short_id}")
        } else {
            format!("{srv_name} · AI 实时")
        };
        tabs_row = tabs_row.push(
            container(
                row![
                    button(
                        row![
                            leaf_dot(5.5, if is_active { brand } else { ink4 }),
                            text(label)
                                .size(11.5)
                                .font(if is_active { semibold_font() } else { ui_font() })
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(if is_active { brand_deep } else { ink2 }),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 7])
                    .style(ghost_button(ink2, ink1))
                    .on_press(Message::SshSelectTermTab(tab_key.clone())),
                    button(ui_icon(UiIcon::Close, 10.0, ink3))
                        .padding([2, 4])
                        .style(ghost_button(ink3, coral))
                        .on_press(Message::SshCloseTermTab(tab_key.clone())),
                ]
                .spacing(1)
                .align_y(Alignment::Center),
            )
            .style(move |_| {
                flat_surface(
                    if is_active {
                        p.brand_soft
                    } else {
                        p.bg_tint_solid
                    },
                    8.0.into(),
                )
            }),
        );
    }

    for ht in &app.ssh.human_tabs {
        let is_active = active_tab_key == Some(ht.tab_key.as_str());
        let srv_name = app
            .ssh
            .servers
            .iter()
            .find(|s| s.id == ht.server_id)
            .map(|s| s.name.as_str())
            .unwrap_or("SSH");
        tabs_row = tabs_row.push(
            container(
                row![
                    button(
                        row![
                            text(">_")
                                .size(10.5)
                                .font(mono_font())
                                .color(if is_active { brand_deep } else { ink3 }),
                            text(format!("{srv_name} · {}", ht.id))
                                .size(11.5)
                                .font(if is_active { semibold_font() } else { ui_font() })
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(if is_active { ink1 } else { ink2 }),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 7])
                    .style(ghost_button(ink2, ink1))
                    .on_press(Message::SshSelectTermTab(ht.tab_key.clone())),
                    button(ui_icon(UiIcon::Close, 10.0, ink3))
                        .padding([2, 4])
                        .style(ghost_button(ink3, coral))
                        .on_press(Message::SshCloseTermTab(ht.tab_key.clone())),
                ]
                .spacing(1)
                .align_y(Alignment::Center),
            )
            .style(move |_| {
                flat_surface(
                    if is_active {
                        p.bg_paper
                    } else {
                        p.bg_tint_solid
                    },
                    8.0.into(),
                )
            }),
        );
    }

    let new_term_btn: Element<'a, Message> = if let Some(srv) = active_srv {
        button(
            text("＋ 新建终端")
                .size(11.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        )
        .padding([4, 9])
        .style(flat_button(
            p.brand_soft,
            p.bg_tint_hover,
            brand_deep,
            7.0.into(),
        ))
        .on_press(Message::SshNewHumanTab(srv.id.clone()))
        .into()
    } else {
        space().into()
    };

    let disconnect_btn: Element<'a, Message> = if let Some(active_key) = active_tab_key {
        button(
            text("断开会话")
                .size(11.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(coral),
        )
        .padding([4, 9])
        .style(flat_button(
            coral.scale_alpha(0.10),
            coral.scale_alpha(0.18),
            coral,
            7.0.into(),
        ))
        .on_press(Message::SshCloseTermTab(active_key.to_owned()))
        .into()
    } else {
        space().into()
    };

    let tabbar = container(
        row![
            paper_scroll_x(tabs_row, p).width(Length::Fill),
            disconnect_btn,
            new_term_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([6, 10])
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    let omz_btn = button(
        text(if app.ssh.omz_active {
            "✦ 彩色提示符已启用"
        } else {
            "✦ 彩色提示符"
        })
        .size(10.8)
        .font(semibold_font())
        .wrapping(text::Wrapping::None)
        .shaping(text::Shaping::Advanced)
        .color(if app.ssh.omz_active { brand_deep } else { ink2 }),
    )
    .padding([3, 8])
    .style(flat_button(
        if app.ssh.omz_active {
            p.brand_soft
        } else {
            p.bg_tint_solid
        },
        p.bg_tint_hover,
        ink1,
        7.0.into(),
    ))
    .on_press(Message::SshToggleOmz);

    let web_pty_btn = button(
        text("Web PTY ↗")
            .size(10.8)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(brand_deep),
    )
    .padding([3, 8])
    .style(flat_button(
        p.brand_soft,
        p.bg_tint_hover,
        brand_deep,
        7.0.into(),
    ))
    .on_press(Message::SshOpenWebTerminal);

    let active_ai_tab = app.ssh.active_ai_tab_info();
    let active_human = app.ssh.active_human_tab();

    let (term_tools_bar, term_canvas, bottom_input_opt): (
        Element<'a, Message>,
        Element<'a, Message>,
        Option<Element<'a, Message>>,
    ) = if let Some((ai_key, _tid, sid)) = active_ai_tab {
        let cards = app
            .ssh
            .ai_cards_by_tab
            .get(ai_key)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let live_raw = app.ssh.ai_live_raw_by_tab.get(ai_key);
        let total_cmds = cards.len();
        let failed_cmds = cards
            .iter()
            .filter(|c| !c.running && c.exit_code.is_some_and(|rc| rc != 0))
            .count();
        let summary = if total_cmds == 0 {
            "暂无命令".to_owned()
        } else if failed_cmds == 0 {
            format!("{total_cmds} 条命令")
        } else {
            format!("{total_cmds} 条命令 · {failed_cmds} 失败")
        };

        let tools = container(
            row![
                text("AI 实时终端 · 只读")
                    .size(11.8)
                    .font(bold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                container(
                    text(summary)
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(if failed_cmds > 0 { coral } else { ink3 }),
                )
                .padding([2, 7])
                .style(move |_| flat_surface(p.bg_tint_solid, 999.0.into())),
                container(
                    row![
                        leaf_dot(5.5, brand),
                        text("已连接")
                            .size(10.5)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([2, 7])
                .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
                space::horizontal(),
                omz_btn,
                button(
                    text("＋ 打开人工终端")
                        .size(10.8)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                )
                .padding([3, 8])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 7.0.into()))
                .on_press(Message::SshNewHumanTab(sid.clone())),
                web_pty_btn,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 12])
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

        let mut list = column![].spacing(10).width(Length::Fill);
        if cards.is_empty() && live_raw.is_none() {
            list = list.push(
                container(
                    text("暂无 AI 终端记录")
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(tp.muted),
                )
                .padding(20)
                .width(Length::Fill),
            );
        } else {
            for (index, card) in cards.iter().enumerate() {
                let raw = (index + 1 == cards.len() && card.running)
                    .then_some(live_raw.map(String::as_str)).flatten();
                list = list.push(view_ai_terminal_exchange(card, raw, app.ssh.omz_active, tp, is_dark));
            }
            if let Some(raw) = live_raw
                && !raw.trim().is_empty()
                && cards.is_empty()
            {
                list = list.push(
                    container(
                        column![
                            text("终端输出 · 实时")
                                .size(10.5)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(tp.ansi16[2]),
                            view_ansi_block(&[(raw, tp.foreground)], tp, is_dark),
                        ]
                        .spacing(5),
                    )
                    .padding(10)
                    .width(Length::Fill)
                    .style(move |_| flat_surface(tp.card_bg, 9.0.into())),
                );
            }
        }
        (
            tools.into(),
            container(
                paper_scroll(list, p)
                    .anchor_bottom()
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| flat_surface(tp.background, 0.0.into()))
            .into(),
            None,
        )
    } else if active_human.is_none() {
        let disconnected_tools = container(
            row![
                container(
                    text("会话已断开")
                        .size(11.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([2, 8])
                .style(move |_| flat_surface(p.bg_tint_solid, 6.0.into())),
                space::horizontal(),
                web_pty_btn,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 12])
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

        let reconnect_action: Element<'a, Message> = if let Some(srv) = active_srv {
            button(
                text(format!("重新连接 {}", srv.name))
                    .size(12.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([7, 16])
            .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 999.0.into()))
            .on_press(Message::SshNewHumanTab(srv.id.clone()))
            .into()
        } else {
            text("请在左侧选择一台 SSH 服务器开始连接")
                .size(12.0)
                .shaping(text::Shaping::Advanced)
                .color(ink3)
                .into()
        };

        (
            disconnected_tools.into(),
            container(
                column![
                    text("当前没有活动的 SSH 终端会话")
                        .size(14.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    text("关闭或退出会话后不会自动重连，随时可按需新建终端。")
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                    reconnect_action,
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
            .into(),
            None,
        )
    } else {
        // Human Interactive Oh My Zsh Terminal
        let host_lbl = active_srv
            .map(|s| format!("{}@{}", s.username, s.host))
            .unwrap_or_else(|| "ssh".into());
        let (cwd_now, last_rc, git_br, git_dirty, human_entries) = match active_human {
            Some(ht) => (
                ht.cwd.as_str(),
                ht.last_exit_code,
                ht.git_branch.as_deref(),
                ht.git_dirty,
                ht.entries.as_slice(),
            ),
            None => ("~", 0, None, false, &[][..]),
        };

        let tools = container(
            row![
                container(
                    text("交互终端")
                        .size(11.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                )
                .padding([2, 7])
                .style(move |_| flat_surface(p.brand_soft, 6.0.into())),
                text(host_lbl.clone())
                    .size(11.5)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink2),
                container(
                    row![
                        leaf_dot(5.5, if active_srv.is_some() { brand } else { ink4 }),
                        text(if app.ssh.term_running {
                            "执行中…"
                        } else if active_srv.is_some() {
                            "已连接"
                        } else {
                            "未选择"
                        })
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(if active_srv.is_some() {
                            brand_deep
                        } else {
                            ink3
                        }),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([2, 7])
                .style(move |_| flat_surface(p.bg_tint_solid, 999.0.into())),
                space::horizontal(),
                omz_btn,
                button(
                    text("↑ 历史")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([3, 7])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 6.0.into()))
                .on_press(Message::SshTermHistoryStep(-1)),
                button(
                    text("清屏")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .padding([3, 7])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 6.0.into()))
                .on_press(Message::SshTermClear),
                web_pty_btn,
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 12])
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

        let mut out_col = column![].spacing(8).width(Length::Fill);
        if !human_entries.is_empty() {
            for entry in human_entries {
                out_col = out_col.push(view_ssh_command_card(
                    entry,
                    app.ssh.omz_active,
                    tp,
                    is_dark,
                ));
            }
        } else if !app.ssh.term_lines.is_empty() {
            for line in &app.ssh.term_lines {
                match line.kind {
                    SshTermLineKind::Prompt => {
                        if let Some((lhs, rhs)) = line.text.split_once("$ ") {
                            let (h, d) = lhs.split_once(':').unwrap_or((lhs, "~"));
                            out_col = out_col.push(view_omz_prompt_spans(
                                true,
                                h.trim_start_matches("[AI] "),
                                d,
                                None,
                                false,
                                app.ssh.omz_active,
                                tp,
                                Some(shell_spans(rhs, is_dark, tp.foreground, mono_font())),
                            ));
                        } else {
                            out_col = out_col.push(terminal_text(
                                vec![OwnedTextSpan::new(&line.text, tp.ansi16[2], mono_font())], tp, 12.0,
                            ));
                        }
                    }
                    SshTermLineKind::Output => {
                        out_col =
                            out_col.push(view_ansi_block(&[(&line.text, tp.foreground)], tp, is_dark));
                    }
                    SshTermLineKind::Error => {
                        out_col =
                            out_col.push(view_ansi_block(&[(&line.text, tp.ansi16[1])], tp, is_dark));
                    }
                    SshTermLineKind::Info => {
                        out_col = out_col.push(terminal_text(
                            vec![OwnedTextSpan::new(&line.text, tp.muted, mono_font())], tp, 11.5,
                        ));
                    }
                }
            }
        } else {
            out_col = out_col.push(
                column![
                    view_omz_prompt_spans(
                        true,
                        &host_lbl,
                        cwd_now,
                        git_br,
                        git_dirty,
                        app.ssh.omz_active,
                        tp,
                        Some(shell_spans("ls -la", is_dark, tp.foreground, mono_font())),
                    ),
                    text("输入远程命令并回车执行（支持 cd 持久切换目录、Git 分支状态、ANSI 彩色高亮与历史命令）；\n右侧 AI 操作远端主机时，将按「跟随 AI 操作」自动切主机、同步 SFTP 并在 AI 实时终端标签展示卡片流。")
                        .size(11.5)
                        .font(mono_font())
                        .shaping(text::Shaping::Advanced)
                        .color(tp.muted),
                ]
                .spacing(6),
            );
        }

        let prompt_widget = view_omz_prompt_spans(
            last_rc == 0,
            &host_lbl,
            cwd_now,
            git_br,
            git_dirty,
            app.ssh.omz_active,
            tp,
            None,
        );
        let cmd_bar = container(
            container(
                column![
                    prompt_widget,
                    row![
                        text_input("输入远程命令并回车执行…", &app.ssh.term_input)
                            .on_input(Message::SshTermInputChanged)
                            .on_submit(Message::SshTermRun)
                            .font(mono_font())
                            .size(12.2)
                            .padding([5, 6])
                            .style(borderless_input(p)),
                        leaf_primary_btn(
                            if app.ssh.term_running {
                                "执行中…"
                            } else {
                                "执行"
                            },
                            p,
                            Message::SshTermRun,
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(3),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, composer_radius())),
        )
        .padding([6, 12])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

        (
            tools.into(),
            container(
                paper_scroll(out_col, p)
                    .anchor_bottom()
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding(14)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| flat_surface(tp.background, 0.0.into()))
            .into(),
            Some(cmd_bar.into()),
        )
    };

    let mut term_col = column![tabbar, term_tools_bar, term_canvas]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(bar) = bottom_input_opt {
        term_col = term_col.push(bar);
    }

    // 4. Column 3: Right SFTP Explorer (`SftpExplorer.tsx` strict parity)
    let mut main_cols = row![
        left_rail,
        panel_resizer(app, ResizeSide::SshLeft, p),
        term_col,
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill);

    if app.ssh.sftp_panel_open {
        let dir_now = if app.ssh.sftp_dir.trim().is_empty() {
            "/"
        } else {
            app.ssh.sftp_dir.as_str()
        };
        let srv_id = app.ssh.selected_id.clone().unwrap_or_default();

        let mut crumb_row = row![].spacing(3).align_y(Alignment::Center);
        if dir_now.starts_with('/') {
            crumb_row = crumb_row.push(
                button(text("/").size(11.0).font(mono_font()).color(brand_deep))
                    .padding([2, 5])
                    .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 5.0.into()))
                    .on_press(Message::SshSftpList("/".into())),
            );
        }
        let parts: Vec<&str> = dir_now.split('/').filter(|s| !s.is_empty()).collect();
        for (idx, part) in parts.iter().enumerate() {
            let target_dir = if dir_now.starts_with('/') {
                format!("/{}", parts[..=idx].join("/"))
            } else {
                parts[..=idx].join("/")
            };
            let is_last = idx + 1 == parts.len();
            crumb_row = crumb_row.push(
                button(
                    text((*part).to_owned())
                        .size(11.0)
                        .font(mono_font())
                        .wrapping(text::Wrapping::None)
                        .color(if is_last { brand_deep } else { ink2 }),
                )
                .padding([2, 6])
                .style(flat_button(
                    if is_last {
                        p.brand_soft
                    } else {
                        p.bg_tint_solid
                    },
                    p.bg_tint_hover,
                    ink1,
                    5.0.into(),
                ))
                .on_press(Message::SshSftpList(target_dir)),
            );
        }

        let sftp_header = row![
            text("SFTP 文件")
                .size(12.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            space::horizontal(),
            button(text("↻").size(12.0).color(ink2))
                .padding([2, 6])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 6.0.into()))
                .on_press(Message::SshSftpList(dir_now.to_owned())),
            button(
                text("上级")
                    .size(10.5)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([2, 6])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 6.0.into()))
            .on_press(Message::SshSftpList(parent_remote_posix(dir_now))),
            button(
                text("上传")
                    .size(10.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([2, 7])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                6.0.into()
            ))
            .on_press(Message::SshSftpUploadPick),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let mkdir_row = row![
            container(
                text_input("新建目录名…", &app.ssh.sftp_mkdir_draft)
                    .on_input(Message::SshSftpMkdirDraftChanged)
                    .on_submit(Message::SshSftpMkdirSubmit)
                    .size(11.0)
                    .padding([4, 7])
                    .style(borderless_input(p)),
            )
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 6.0.into())),
            button(
                text("+ 目录")
                    .size(10.5)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            )
            .padding([4, 7])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 6.0.into()))
            .on_press(Message::SshSftpMkdirSubmit),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let mut entries_list = column![].spacing(2).width(Length::Fill);
        if app.ssh.sftp_entries.is_empty() {
            entries_list = entries_list.push(
                container(
                    column![
                        text("点击刷新打开远程目录，或让 AI 浏览目录自动同步")
                            .size(11.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                        button(
                            text("打开远程目录")
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([4, 10])
                        .style(flat_button(
                            p.brand_soft,
                            p.bg_tint_hover,
                            brand_deep,
                            7.0.into()
                        ))
                        .on_press(Message::SshSftpList(dir_now.to_owned())),
                    ]
                    .spacing(6),
                )
                .padding(10)
                .width(Length::Fill),
            );
        } else {
            for e in &app.ssh.sftp_entries {
                let next_path = join_remote_posix(dir_now, &e.name);
                let is_dir = e.kind == "dir" || e.kind == "directory";
                let mut erow = row![
                    button(
                        row![
                            if is_dir {
                                material_folder_icon(false, 14.5)
                            } else {
                                material_file_icon(&e.name, 14.5)
                            },
                            text(e.name.clone())
                                .size(11.5)
                                .font(mono_font())
                                .wrapping(text::Wrapping::None)
                                .color(if is_dir { ink1 } else { ink2 })
                                .width(Length::Fill),
                            text(if is_dir {
                                String::new()
                            } else {
                                fmt_sftp_size(e.size)
                            })
                            .size(10.0)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([4, 5])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_hover,
                        ink1,
                        6.0.into()
                    ))
                    .on_press(if is_dir {
                        Message::SshSftpList(next_path.clone())
                    } else {
                        Message::SshSftpPreview(next_path.clone())
                    }),
                ]
                .spacing(2)
                .align_y(Alignment::Center);

                if !is_dir {
                    erow = erow.push(
                        button(text("↓").size(11.0).color(brand_deep))
                            .padding([2, 4])
                            .style(ghost_button(ink3, brand_deep))
                            .on_press(Message::SshSftpDownload(next_path.clone())),
                    );
                }
                if !srv_id.is_empty() {
                    erow = erow.push(
                        button(text("×").size(11.0).color(ink3))
                            .padding([2, 4])
                            .style(ghost_button(ink3, coral))
                            .on_press(Message::RequestConfirm(ConfirmDialogState {
                                title: format!("删除远端{}？", if is_dir { "目录" } else { "文件" }),
                                body: format!("将永久删除远端路径：{next_path}"),
                                confirm_label: "删除".into(),
                                action: ConfirmAction::DeleteSshSftp(srv_id.clone(), next_path),
                            })),
                    );
                }
                entries_list = entries_list.push(erow);
            }
        }

        let mut sftp_col = column![
            sftp_header,
            paper_scroll_x(crumb_row, p).width(Length::Fill),
            mkdir_row,
            paper_scroll(entries_list, p)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(7)
        .width(Length::Fill)
        .height(Length::Fill);

        if !app.ssh.sftp_preview.is_empty() {
            let preview_title = if app.ssh.sftp_preview_path.is_empty() {
                "文件预览".to_owned()
            } else {
                app.ssh.sftp_preview_path.clone()
            };
            sftp_col = sftp_col.push(
                container(
                    column![
                        row![
                            text(preview_title)
                                .size(10.5)
                                .font(mono_font())
                                .wrapping(text::Wrapping::None)
                                .color(brand_deep)
                                .width(Length::Fill),
                            button(ui_icon(UiIcon::Close, 11.0, ink3))
                                .padding([1, 3])
                                .style(ghost_button(ink3, ink1))
                                .on_press(Message::SshCloseSftpPreview),
                        ]
                        .align_y(Alignment::Center),
                        paper_scroll(
                            text(app.ssh.sftp_preview.clone())
                                .size(11.0)
                                .font(mono_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                            p,
                        )
                        .height(Length::Fixed(180.0))
                        .width(Length::Fill),
                    ]
                    .spacing(5),
                )
                .padding(8)
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
            );
        }

        let sftp_w = if app.code_chat.open { 235.0 } else { 280.0 };
        let sftp_panel = container(sftp_col)
            .width(Length::Fixed(sftp_w))
            .height(Length::Fill)
            .padding(10)
            .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

        main_cols = main_cols.push(sftp_panel);
    }

    column![topbar, main_cols]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

//! Pure-Paper Skills, Market, Plugins & MCP, and Runtime tab views for the Skills & Plugins Hub.
//! Follows QuickAgent's borderless soft-elevation card language (`office/hub.rs` & `studio_home.rs`).

use crate::icons::{UiIcon, ui_icon};
use crate::state::{
    AppRuntime, Message, SkillHubMessage, SkillHubSelection, SkillInstallTarget, SkillScopeFilter,
};
use crate::theme::{
    Palette, borderless_input, capsule_cut_radius, flat_button, flat_surface, ghost_button,
    leaf_stamp_radius, paper_scroll_x, rgba,
};
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, leaf_primary_btn, mono_font, semibold_font, status_color, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

pub(super) fn scope_badge(scope: &str) -> (&'static str, TextTone) {
    match scope {
        "project" => ("当前项目", TextTone::Success),
        "global" => ("全局", TextTone::Success),
        "imported" => ("已导入", TextTone::Secondary),
        _ => ("外部发现", TextTone::Warning),
    }
}

pub(super) fn card_shadow(is_dark: bool, elevated: bool) -> Shadow {
    let alpha = if is_dark {
        if elevated { 0.36 } else { 0.24 }
    } else if elevated {
        0.105
    } else {
        0.058
    };
    Shadow {
        color: Color::from_rgba(0.05, 0.09, 0.14, alpha),
        offset: Vector::new(0.0, if elevated { 5.0 } else { 2.0 }),
        blur_radius: if elevated { 18.0 } else { 10.0 },
    }
}

pub(super) fn paper_card_surface(
    p: Palette,
    is_dark: bool,
    selected: bool,
) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(if selected { p.brand_mist } else { p.bg_paper }.into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 16.0.into(),
        },
        shadow: card_shadow(is_dark, selected),
        ..iced::widget::container::Style::default()
    }
}

pub(super) fn icon_stamp<'a>(
    icon: UiIcon,
    bg: Color,
    fg: Color,
    size: f32,
) -> Element<'a, Message> {
    let icon_sz = (size * 0.46).clamp(14.0, 20.0);
    container(ui_icon(icon, icon_sz, fg))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(bg, leaf_stamp_radius()))
        .into()
}

/// Crisp Pure-Paper 36×20 capsule toggle switch rendered with native iced containers.
pub(super) fn paper_toggle<'a>(
    on: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let is_dark = p.bg_paper.r < 0.5;
    let off_track = if is_dark {
        Color::from_rgb8(0x2F, 0x3D, 0x39)
    } else {
        Color::from_rgb8(0xD3, 0xDD, 0xD9)
    };
    let track_bg = if on { rgba(p.brand) } else { off_track };
    let track_hover = if on {
        rgba(p.brand_deep)
    } else {
        rgba(p.ink_3)
    };
    let knob = container(space::horizontal())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(|_| iced::widget::container::Style {
            background: Some(Color::WHITE.into()),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.16),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            ..iced::widget::container::Style::default()
        });

    let track_inner = container(knob)
        .width(Length::Fixed(36.0))
        .height(Length::Fixed(20.0))
        .padding(2)
        .align_y(Alignment::Center)
        .align_x(if on { Alignment::End } else { Alignment::Start });

    button(track_inner)
        .padding(0)
        .style(flat_button(track_bg, track_hover, Color::WHITE, 999.0.into()))
        .on_press(msg)
        .into()
}

fn empty_state_card<'a>(
    icon: UiIcon,
    title: impl Into<String>,
    hint: impl Into<String>,
    action: Option<(&'static str, Message)>,
    is_dark: bool,
    p: Palette,
) -> Element<'a, Message> {
    let brand_deep = rgba(p.brand_deep);
    let mut inner = column![
        icon_stamp(icon, p.brand_soft, brand_deep, 46.0),
        typo::title(title.into(), TitleLevel::H4, p),
        typo::secondary(hint.into(), p),
    ]
    .spacing(10)
    .align_x(Alignment::Center);

    if let Some((label, msg)) = action {
        inner = inner.push(
            button(
                text(label)
                    .size(12.0)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([7, 16])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(msg),
        );
    }

    container(inner)
        .padding(42)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .style(move |_| paper_card_surface(p, is_dark, false))
        .into()
}

fn pack_grid<'a>(cards: Vec<Element<'a, Message>>, cols: usize) -> Element<'a, Message> {
    let cols = cols.max(1);
    let mut grid = column![].spacing(16).width(Length::Fill);
    let mut iter = cards.into_iter();
    loop {
        let mut row_items: Vec<Element<'a, Message>> = Vec::with_capacity(cols);
        for _ in 0..cols {
            if let Some(card) = iter.next() {
                row_items.push(card);
            } else {
                break;
            }
        }
        if row_items.is_empty() {
            break;
        }
        let len = row_items.len();
        let mut r = row![].spacing(16).width(Length::Fill);
        for card in row_items {
            r = r.push(card);
        }
        for _ in len..cols {
            r = r.push(container(space::horizontal()).width(Length::Fill));
        }
        grid = grid.push(r);
    }
    grid.into()
}

/// Tab 1: Installed `SKILL.md` skills in an airy 2/3-column soft-shadow Pure-Paper grid.
pub(super) fn view_installed_skills_grid<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cols: usize,
) -> Element<'a, Message> {
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let sm = &app.skill_market;
    let needle = sm.query.trim().to_ascii_lowercase();

    let filtered: Vec<_> = sm
        .installed_skills
        .iter()
        .filter(|s| {
            let scope_ok = match sm.scope_filter {
                SkillScopeFilter::All => true,
                SkillScopeFilter::Global => s.scope == "global" || s.scope == "imported",
                SkillScopeFilter::Project => s.scope == "project",
                SkillScopeFilter::External => s.scope == "external",
            };
            let query_ok = needle.is_empty()
                || s.title.to_ascii_lowercase().contains(&needle)
                || s.name.to_ascii_lowercase().contains(&needle)
                || s.description.to_ascii_lowercase().contains(&needle);
            scope_ok && query_ok
        })
        .collect();

    if filtered.is_empty() {
        let (title, hint, action) = if !needle.is_empty() {
            (
                "没有匹配的技能",
                "尝试更换关键词，或切换到「技能市场」搜索社区 SKILL.md。",
                None,
            )
        } else {
            (
                "当前筛选下暂无 SKILL.md 技能",
                "点击右上角「＋ 添加 / 导入」导入本地技能，或前往社区技能市场一键安装。",
                Some((
                    "逛社区技能市场 →",
                    Message::SkillHub(SkillHubMessage::SelectTab(
                        crate::state::SkillsHubTab::Market,
                    )),
                )),
            )
        };
        return empty_state_card(UiIcon::Bolt, title, hint, action, is_dark, p);
    }

    let mut cards: Vec<Element<'a, Message>> = Vec::with_capacity(filtered.len());
    for sk in filtered {
        let is_external = sk.scope == "external";
        let (scope_txt, scope_tone) = scope_badge(&sk.scope);
        let selected = sm.selected == Some(SkillHubSelection::Skill(sk.skill_dir.clone()));

        let stamp = icon_stamp(
            if is_external {
                UiIcon::Download
            } else if sk.scope == "project" {
                UiIcon::Code
            } else {
                UiIcon::Bolt
            },
            if is_external {
                p.bg_tint_solid
            } else if sk.enabled {
                p.brand_soft
            } else {
                p.bg_tint_solid
            },
            if is_external || !sk.enabled {
                ink2
            } else {
                brand_deep
            },
            36.0,
        );

        let right_ctrl: Element<'a, Message> = if is_external {
            button(
                text("导入")
                    .size(11.0)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([4, 10])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::SkillHub(SkillHubMessage::ImportLocalPath {
                path: sk.skill_dir.clone(),
                scope: SkillInstallTarget::Global,
            }))
            .into()
        } else {
            paper_toggle(
                sk.enabled,
                p,
                Message::SkillHub(SkillHubMessage::ToggleSkill {
                    skill_dir: sk.skill_dir.clone(),
                    enabled: !sk.enabled,
                }),
            )
        };

        let header_left = button(
            row![
                stamp,
                column![
                    container(
                        text(truncate_display_units(&sk.title, 22))
                            .size(13.8)
                            .font(bold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    )
                    .width(Length::Fill)
                    .clip(true),
                    typo::status_pill(scope_txt, scope_tone, p),
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(11)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding(0)
        .width(Length::Fill)
        .style(ghost_button(ink1, brand_deep))
        .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
            SkillHubSelection::Skill(sk.skill_dir.clone()),
        ))));

        let top_row = row![header_left, right_ctrl]
            .spacing(10)
            .align_y(Alignment::Start)
            .width(Length::Fill);

        let desc_snippet = truncate_display_units(&sk.description, 68);
        let body_btn = button(
            column![
                text(desc_snippet)
                    .size(12.0)
                    .font(ui_font())
                    .line_height(1.48)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                space::vertical(),
                row![
                    container(
                        text(format!("/{}", sk.name))
                            .size(10.8)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                    )
                    .width(Length::Fill)
                    .clip(true),
                    text(if selected { "已展开" } else { "详情 →" })
                        .size(11.2)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            ]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ghost_button(ink2, ink1))
        .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
            SkillHubSelection::Skill(sk.skill_dir.clone()),
        ))));

        cards.push(
            container(
                column![top_row, body_btn]
                    .spacing(10)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding(Padding::from([15, 16]))
            .width(Length::Fill)
            .height(Length::Fixed(148.0))
            .style(move |_| paper_card_surface(p, is_dark, selected))
            .into(),
        );
    }

    pack_grid(cards, cols)
}

/// Tab 2: Community / Private Git Skill Market view with source bar + soft-shadow card grid.
pub(super) fn view_skill_market_tab<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cols: usize,
) -> Element<'a, Message> {
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let sm = &app.skill_market;

    let mut source_pills = row![].spacing(6).align_y(Alignment::Center);
    for src in &sm.sources {
        let active = sm.active_source_id == src.id;
        source_pills = source_pills.push(
            button(
                text(src.name.clone())
                    .size(11.5)
                    .font(if active { bold_font() } else { semibold_font() })
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if active { brand_deep } else { ink2 }),
            )
            .padding([5, 12])
            .style(flat_button(
                if active { p.brand_soft } else { p.bg_paper },
                p.bg_tint_hover,
                ink1,
                999.0.into(),
            ))
            .on_press(Message::SkillHub(SkillHubMessage::SelectMarketSource(
                src.id.clone(),
            ))),
        );
        if !src.builtin && active {
            source_pills = source_pills.push(
                button(
                    text("移除源")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(coral),
                )
                .padding([4, 8])
                .style(flat_button(
                    p.coral_soft,
                    p.bg_tint_hover,
                    coral,
                    999.0.into(),
                ))
                .on_press(Message::SkillHub(SkillHubMessage::RemoveSource(
                    src.id.clone(),
                ))),
            );
        }
    }

    let active_src_desc = sm
        .sources
        .iter()
        .find(|s| s.id == sm.active_source_id)
        .map(|s| format!("{} · {}", s.url, s.description))
        .unwrap_or_else(|| "支持直接浏览 GitHub / 私有 Git 仓库中的标准 SKILL.md 并一键安装".into());

    let mut col = column![
        container(
            column![
                row![
                    paper_scroll_x(source_pills, p).width(Length::Fill),
                    button(
                        text(if sm.add_source_open {
                            "收起表单"
                        } else {
                            "+ 添加 Git 源"
                        })
                        .size(11.2)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                    )
                    .padding([5, 12])
                    .style(flat_button(
                        p.brand_soft,
                        p.bg_tint_hover,
                        brand_deep,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::SkillHub(SkillHubMessage::ToggleAddSource)),
                    button(
                        text("刷新目录")
                            .size(11.2)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .padding([5, 11])
                    .style(flat_button(
                        p.bg_paper,
                        p.bg_tint_hover,
                        ink1,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::SkillHub(SkillHubMessage::LoadMarket {
                        source_id: sm.active_source_id.clone(),
                        refresh: true,
                    })),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                text(active_src_desc)
                    .size(11.0)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .spacing(8),
        )
        .padding([12, 16])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
    ]
    .spacing(16)
    .width(Length::Fill);

    if sm.add_source_open {
        col = col.push(
            container(
                column![
                    typo::title("添加自定义 / 团队私有 Git 技能仓库", TitleLevel::H5, p),
                    typo::caption(
                        "支持 GitHub 仓库（如 owner/repo）、公司内网 GitLab/Gitea SSH 或 HTTPS 地址，以及本机共享目录。",
                        p,
                    ),
                    row![
                        container(
                            text_input("名称（如：团队技能库）", &sm.new_source_name)
                                .on_input(|v| {
                                    Message::SkillHub(SkillHubMessage::NewSourceNameChanged(v))
                                })
                                .size(12.0)
                                .padding([7, 10])
                                .style(borderless_input(p)),
                        )
                        .width(Length::FillPortion(2))
                        .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                        container(
                            text_input(
                                "仓库 URL（如 https://github.com/openclaw/agent-skills）",
                                &sm.new_source_url,
                            )
                            .on_input(|v| {
                                Message::SkillHub(SkillHubMessage::NewSourceUrlChanged(v))
                            })
                            .on_submit(Message::SkillHub(SkillHubMessage::SubmitAddSource))
                            .size(12.0)
                            .font(mono_font())
                            .padding([7, 10])
                            .style(borderless_input(p)),
                        )
                        .width(Length::FillPortion(4))
                        .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                        container(
                            text_input("分支（默认 main）", &sm.new_source_branch)
                                .on_input(|v| {
                                    Message::SkillHub(SkillHubMessage::NewSourceBranchChanged(v))
                                })
                                .size(12.0)
                                .font(mono_font())
                                .padding([7, 10])
                                .style(borderless_input(p)),
                        )
                        .width(Length::FillPortion(1))
                        .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                        leaf_primary_btn(
                            "添加并拉取",
                            p,
                            Message::SkillHub(SkillHubMessage::SubmitAddSource),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(8),
            )
            .padding([14, 16])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.brand_mist, 14.0.into())),
        );
    }

    if sm.market_loading {
        col = col.push(empty_state_card(
            UiIcon::Download,
            "正在拉取社区技能目录…",
            "正在从当前 Git 仓库读取 SKILL.md 清单，请稍候。",
            None,
            is_dark,
            p,
        ));
        return col.into();
    }

    if let Some(err) = &sm.market_error {
        col = col.push(
            container(
                column![
                    text(format!("拉取技能市场失败：{err}"))
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(coral),
                    typo::caption(
                        "提示：若访问 GitHub 受限，可点击上方「+ 添加 Git 源」接入内网仓库，或点右上角「＋ 添加 / 导入」直接导入本地 SKILL.md。",
                        p,
                    ),
                ]
                .spacing(6),
            )
            .padding([16, 18])
            .width(Length::Fill)
            .style(move |_| paper_card_surface(p, is_dark, false)),
        );
        return col.into();
    }

    let needle = sm.query.trim().to_ascii_lowercase();
    let visible: Vec<_> = sm
        .market_items
        .iter()
        .filter(|it| {
            needle.is_empty()
                || it.slug.to_ascii_lowercase().contains(&needle)
                || it.name.to_ascii_lowercase().contains(&needle)
                || it.description.to_ascii_lowercase().contains(&needle)
        })
        .collect();

    if visible.is_empty() {
        col = col.push(empty_state_card(
            UiIcon::Search,
            "该仓库暂无匹配的 SKILL.md 技能",
            "尝试清空搜索词，或切换上方其他社区 / 私有仓库源。",
            None,
            is_dark,
            p,
        ));
        return col.into();
    }

    let mut cards: Vec<Element<'a, Message>> = Vec::with_capacity(visible.len());
    for item in visible {
        let is_installing = sm.installing_slug.as_deref() == Some(item.slug.as_str());
        let selected = sm.selected == Some(SkillHubSelection::Market(item.slug.clone()));

        let install_label = if is_installing {
            "安装中…"
        } else if item.installed {
            "更新"
        } else {
            "安装"
        };

        let header_left = button(
            row![
                icon_stamp(
                    if item.installed {
                        UiIcon::Check
                    } else {
                        UiIcon::Download
                    },
                    if item.installed {
                        p.brand_soft
                    } else {
                        p.bg_tint_solid
                    },
                    if item.installed { brand_deep } else { ink2 },
                    36.0,
                ),
                column![
                    row![
                        container(
                            text(truncate_display_units(&item.name, 20))
                                .size(13.8)
                                .font(bold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                        )
                        .clip(true),
                        if item.installed {
                            Element::from(typo::status_pill("已安装", TextTone::Success, p))
                        } else {
                            Element::from(space::horizontal().width(0))
                        },
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    container(
                        text(format!("/{}", item.slug))
                            .size(10.8)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                    )
                    .width(Length::Fill)
                    .clip(true),
                ]
                .spacing(3)
                .width(Length::Fill),
            ]
            .spacing(11)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding(0)
        .width(Length::Fill)
        .style(ghost_button(ink1, brand_deep))
        .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
            SkillHubSelection::Market(item.slug.clone()),
        ))));

        let install_btn = button(
            text(install_label)
                .size(11.2)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if is_installing {
                    ink3
                } else if item.installed {
                    ink2
                } else {
                    brand_deep
                }),
        )
        .padding([5, 12])
        .style(flat_button(
            if item.installed {
                p.bg_tint_solid
            } else {
                p.brand_soft
            },
            p.bg_tint_hover,
            brand_deep,
            capsule_cut_radius(),
        ))
        .on_press_maybe((!is_installing).then(|| {
            Message::SkillHub(SkillHubMessage::InstallMarketSkill((*item).clone()))
        }));

        let top_row = row![header_left, install_btn]
            .spacing(10)
            .align_y(Alignment::Start)
            .width(Length::Fill);

        let body_btn = button(
            column![
                text(truncate_display_units(&item.description, 68))
                    .size(12.0)
                    .font(ui_font())
                    .line_height(1.48)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                space::vertical(),
                row![
                    container(
                        text(truncate_display_units(&item.repo_dir, 26))
                            .size(10.5)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                    )
                    .width(Length::Fill)
                    .clip(true),
                    text(if selected { "已展开" } else { "详情 →" })
                        .size(11.2)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            ]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ghost_button(ink2, ink1))
        .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
            SkillHubSelection::Market(item.slug.clone()),
        ))));

        cards.push(
            container(
                column![top_row, body_btn]
                    .spacing(10)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding(Padding::from([15, 16]))
            .width(Length::Fill)
            .height(Length::Fixed(148.0))
            .style(move |_| paper_card_surface(p, is_dark, selected))
            .into(),
        );
    }

    col = col.push(pack_grid(cards, cols));
    col.into()
}

/// Tab 3: Standalone Extension Pages, Installed Skill Packages, and MCP Server Connections.
pub(super) fn view_plugins_and_mcp_tab<'a>(
    app: &'a AppRuntime,
    p: Palette,
    cols: usize,
) -> Element<'a, Message> {
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let needle = app.skill_market.query.trim().to_ascii_lowercase();
    let is_builtin_dock_pkg = |id: &str| {
        matches!(
            id,
            "daily-report"
                | "blueprint"
                | "git"
                | "ssh"
                | "db"
                | "word"
                | "excel"
                | "ppt"
                | "pdf"
                | "markdown"
                | "design"
                | "medical"
                | "nes"
                | "studio3d"
        )
    };

    let mut sections = column![].spacing(24).width(Length::Fill);

    // 1. Extension pages (Daily Report + third-party HTML plugin pages)
    let mut page_cards: Vec<Element<'a, Message>> = Vec::new();
    if app.daily_report_available()
        && (needle.is_empty()
            || "工作日报".contains(&needle)
            || "daily-report".contains(&needle))
    {
        page_cards.push(
            button(
                row![
                    icon_stamp(UiIcon::Doc, p.brand_soft, brand_deep, 38.0),
                    column![
                        row![
                            text("工作日报")
                                .size(14.0)
                                .font(bold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                            space::horizontal(),
                            text("打开 →")
                                .size(11.5)
                                .font(semibold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                        text("日历回顾、昨日内容继承、三段式表单与远端提交")
                            .size(11.8)
                            .font(ui_font())
                            .line_height(1.42)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(Padding::from([14, 16]))
            .width(Length::Fill)
            .height(Length::Fixed(86.0))
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(if hovered { p.brand_mist } else { p.bg_paper }.into()),
                    text_color: ink1,
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 16.0.into(),
                    },
                    shadow: card_shadow(is_dark, hovered),
                    ..button::Style::default()
                }
            })
            .on_press(Message::OpenPluginPage(Some("daily-report".into())))
            .into(),
        );
    }

    if let Some(inv) = &app.plugins_inventory {
        for pkg in &inv.packages {
            if !pkg.enabled || pkg.pages.is_empty() || is_builtin_dock_pkg(&pkg.id) {
                continue;
            }
            for pg in &pkg.pages {
                if pg.id == "studio-iced" || pg.renderer == "iced" {
                    continue;
                }
                let title = if pg.title.is_empty() || pg.title == pkg.title {
                    pkg.title.clone()
                } else {
                    format!("{} · {}", pkg.title, pg.title)
                };
                let subtitle = if !pkg.description.trim().is_empty() {
                    pkg.description.clone()
                } else {
                    format!("外部插件页 · {} / {}", pkg.id, pg.id)
                };
                if !needle.is_empty()
                    && !title.to_ascii_lowercase().contains(&needle)
                    && !subtitle.to_ascii_lowercase().contains(&needle)
                {
                    continue;
                }
                page_cards.push(
                    button(
                        row![
                            icon_stamp(UiIcon::Doc, p.bg_tint_solid, ink2, 38.0),
                            column![
                                row![
                                    container(
                                        text(truncate_display_units(&title, 22))
                                            .size(14.0)
                                            .font(bold_font())
                                            .wrapping(text::Wrapping::None)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink1),
                                    )
                                    .width(Length::Fill)
                                    .clip(true),
                                    text("打开 ↗")
                                        .size(11.5)
                                        .font(semibold_font())
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced)
                                        .color(brand_deep),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center)
                                .width(Length::Fill),
                                text(truncate_display_units(&subtitle, 46))
                                    .size(11.8)
                                    .font(ui_font())
                                    .line_height(1.42)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    )
                    .padding(Padding::from([14, 16]))
                    .width(Length::Fill)
                    .height(Length::Fixed(86.0))
                    .style(move |_, status| {
                        let hovered =
                            matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(
                                if hovered { p.brand_mist } else { p.bg_paper }.into(),
                            ),
                            text_color: ink1,
                            border: Border {
                                color: Color::TRANSPARENT,
                                width: 0.0,
                                radius: 16.0.into(),
                            },
                            shadow: card_shadow(is_dark, hovered),
                            ..button::Style::default()
                        }
                    })
                    .on_press(Message::OpenPluginWebPage {
                        owner: pkg.id.clone(),
                        page: pg.id.clone(),
                    })
                    .into(),
                );
            }
        }
    }

    if !page_cards.is_empty() {
        sections = sections.push(
            column![
                row![
                    typo::title("扩展页面", TitleLevel::H4, p),
                    typo::caption("独立全屏扩展页 · 内置创作工具可直接从左侧「创作台」进入", p),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                pack_grid(page_cards, cols),
            ]
            .spacing(12)
            .width(Length::Fill),
        );
    }

    // 2. Installed Skill Packages
    if let Some(inv) = &app.plugins_inventory {
        let pkgs: Vec<_> = inv
            .packages
            .iter()
            .filter(|pk| {
                needle.is_empty()
                    || pk.title.to_ascii_lowercase().contains(&needle)
                    || pk.name.to_ascii_lowercase().contains(&needle)
                    || pk.description.to_ascii_lowercase().contains(&needle)
            })
            .collect();

        let mut pkg_cards: Vec<Element<'a, Message>> = Vec::with_capacity(pkgs.len());
        for pkg in &pkgs {
            let selected =
                app.skill_market.selected == Some(SkillHubSelection::Package(pkg.id.clone()));
            let header_left = button(
                row![
                    icon_stamp(
                        UiIcon::Layers,
                        if pkg.enabled {
                            p.brand_soft
                        } else {
                            p.bg_tint_solid
                        },
                        if pkg.enabled { brand_deep } else { ink2 },
                        36.0,
                    ),
                    column![
                        container(
                            text(truncate_display_units(&pkg.title, 22))
                                .size(13.8)
                                .font(bold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                        )
                        .width(Length::Fill)
                        .clip(true),
                        text(format!("{} 工具 · {}", pkg.tools.len(), pkg.origin))
                            .size(10.8)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .color(ink3),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                ]
                .spacing(11)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(0)
            .width(Length::Fill)
            .style(ghost_button(ink1, brand_deep))
            .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
                SkillHubSelection::Package(pkg.id.clone()),
            ))));

            let top_row = row![
                header_left,
                paper_toggle(
                    pkg.enabled,
                    p,
                    Message::ToggleSkillPackage(pkg.id.clone(), !pkg.enabled),
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Start)
            .width(Length::Fill);

            let body_btn = button(
                column![
                    text(truncate_display_units(&pkg.description, 64))
                        .size(12.0)
                        .font(ui_font())
                        .line_height(1.48)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    space::vertical(),
                    row![
                        container(
                            text(pkg.name.clone())
                                .size(10.8)
                                .font(mono_font())
                                .wrapping(text::Wrapping::None)
                                .color(ink3),
                        )
                        .width(Length::Fill)
                        .clip(true),
                        text(if selected { "已展开" } else { "工具清单 →" })
                            .size(11.2)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                ]
                .spacing(8)
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(ghost_button(ink2, ink1))
            .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
                SkillHubSelection::Package(pkg.id.clone()),
            ))));

            pkg_cards.push(
                container(
                    column![top_row, body_btn]
                        .spacing(10)
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .padding(Padding::from([15, 16]))
                .width(Length::Fill)
                .height(Length::Fixed(140.0))
                .style(move |_| paper_card_surface(p, is_dark, selected))
                .into(),
            );
        }

        let pkg_body: Element<'a, Message> = if pkg_cards.is_empty() {
            empty_state_card(
                UiIcon::Layers,
                "暂未安装工具插件包",
                "点击右上角「＋ 添加 / 导入」输入本地路径或远端 URL 安装。",
                None,
                is_dark,
                p,
            )
        } else {
            pack_grid(pkg_cards, cols)
        };

        sections = sections.push(
            column![
                row![
                    typo::title(format!("工具插件包 ({})", pkgs.len()), TitleLevel::H4, p),
                    typo::caption("点击卡片查看工具列表、重载或卸载", p),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                pkg_body,
            ]
            .spacing(12)
            .width(Length::Fill),
        );

        // 3. MCP Servers
        let mcps: Vec<_> = inv
            .mcp_servers
            .iter()
            .filter(|m| {
                needle.is_empty()
                    || m.name.to_ascii_lowercase().contains(&needle)
                    || m.transport.to_ascii_lowercase().contains(&needle)
            })
            .collect();

        let mut mcp_cards: Vec<Element<'a, Message>> = Vec::with_capacity(mcps.len());
        for srv in &mcps {
            let key = if srv.id.is_empty() {
                srv.name.clone()
            } else {
                srv.id.clone()
            };
            let selected = app.skill_market.selected == Some(SkillHubSelection::Mcp(key.clone()));
            let ok = srv.status.eq_ignore_ascii_case("ready")
                || srv.status.eq_ignore_ascii_case("connected")
                || srv.status.eq_ignore_ascii_case("running");

            mcp_cards.push(
                button(
                    row![
                        container(
                            text("MCP")
                                .size(10.5)
                                .font(mono_font())
                                .color(if ok { brand_deep } else { rgba(p.ochre) }),
                        )
                        .width(Length::Fixed(38.0))
                        .height(Length::Fixed(38.0))
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .style(move |_| {
                            flat_surface(
                                if ok { p.brand_soft } else { p.ochre_soft },
                                leaf_stamp_radius(),
                            )
                        }),
                        column![
                            row![
                                container(
                                    text(truncate_display_units(&srv.name, 22))
                                        .size(13.8)
                                        .font(bold_font())
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink1),
                                )
                                .width(Length::Fill)
                                .clip(true),
                                typo::status_pill(
                                    srv.status.clone(),
                                    if ok {
                                        TextTone::Success
                                    } else {
                                        TextTone::Warning
                                    },
                                    p,
                                ),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                            text(format!("{} · {} tools", srv.transport, srv.tool_count))
                                .size(11.2)
                                .font(mono_font())
                                .wrapping(text::Wrapping::None)
                                .color(ink3),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .padding(Padding::from([14, 16]))
                .width(Length::Fill)
                .height(Length::Fixed(84.0))
                .style(move |_, status| {
                    let hovered =
                        matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(
                            if selected || hovered {
                                p.brand_mist
                            } else {
                                p.bg_paper
                            }
                            .into(),
                        ),
                        text_color: ink1,
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 16.0.into(),
                        },
                        shadow: card_shadow(is_dark, selected || hovered),
                        ..button::Style::default()
                    }
                })
                .on_press(Message::SkillHub(SkillHubMessage::SelectItem(Some(
                    SkillHubSelection::Mcp(key),
                ))))
                .into(),
            );
        }

        let mcp_body: Element<'a, Message> = if mcp_cards.is_empty() {
            empty_state_card(
                UiIcon::Bolt,
                "暂无已连接的 MCP 服务",
                "在工作区或全局配置 MCP 后点击刷新即可在此查看连接与工具数。",
                None,
                is_dark,
                p,
            )
        } else {
            pack_grid(mcp_cards, cols)
        };

        sections = sections.push(
            column![
                typo::title(format!("MCP 服务连接 ({})", mcps.len()), TitleLevel::H4, p),
                mcp_body,
            ]
            .spacing(12)
            .width(Length::Fill),
        );
    }

    sections.into()
}

/// Tab 4: Calm developer-oriented Runtime Plugins topology view.
pub(super) fn view_runtime_tab<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let needle = app.skill_market.query.trim().to_ascii_lowercase();

    let mut col = column![
        container(
            row![
                ui_icon(UiIcon::Bolt, 14.0, rgba(p.brand_deep)),
                typo::caption(
                    "内置运行时插件由 QuickAgent 内核自动托管，以下展示实时挂载状态、依赖与能力插槽拓扑。",
                    p,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([10, 14])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
    ]
    .spacing(12)
    .width(Length::Fill);

    let Some(inv) = &app.plugins_inventory else {
        col = col.push(empty_state_card(
            UiIcon::Layers,
            "等待内核返回运行时清单",
            "本地内核连接后将自动显示内置运行时插件状态。",
            None,
            is_dark,
            p,
        ));
        return col.into();
    };

    let filtered: Vec<_> = inv
        .plugins
        .iter()
        .filter(|pl| {
            needle.is_empty()
                || pl.name.to_ascii_lowercase().contains(&needle)
                || pl.slots.iter().any(|s| s.to_ascii_lowercase().contains(&needle))
        })
        .collect();

    if filtered.is_empty() {
        col = col.push(empty_state_card(
            UiIcon::Layers,
            "暂无匹配的运行时插件",
            "尝试清空顶栏搜索关键词。",
            None,
            is_dark,
            p,
        ));
        return col.into();
    }

    for pl in filtered {
        let deps = if pl.dependencies.is_empty() {
            "无".to_owned()
        } else {
            pl.dependencies.join(", ")
        };
        let slots = if pl.slots.is_empty() {
            "无".to_owned()
        } else {
            pl.slots.join(", ")
        };
        col = col.push(
            container(
                row![
                    leaf_dot(7.0, status_color(&pl.status, p)),
                    column![
                        text(pl.name.clone())
                            .size(13.5)
                            .font(mono_font())
                            .color(ink1),
                        text(format!("依赖: [{deps}]   ·   插槽: [{slots}]"))
                            .size(11.2)
                            .font(mono_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    typo::status_pill(pl.status.clone(), TextTone::Success, p),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(Padding::from([14, 18]))
            .width(Length::Fill)
            .style(move |_| paper_card_surface(p, is_dark, false)),
        );
    }

    col.into()
}

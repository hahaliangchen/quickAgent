//! Pure-Paper 360px Master-Detail floating inspector drawer for the Skills & Plugins Hub.
//! Displays full metadata, native Markdown rendering for `SKILL.md` previews, exposed tool
//! checklists for skill packages, and contextual secondary actions (open folder / reload / remove).

use crate::icons::{UiIcon, ui_icon};
use crate::markdown_view::{MarkdownMedia, render_markdown};
use crate::state::{
    AppRuntime, ConfirmAction, ConfirmDialogState, Message, SkillHubMessage, SkillHubSelection,
    SkillInstallTarget,
};
use crate::text_cache::MacTextCache;
use crate::theme::{
    Palette, capsule_cut_radius, flat_button, flat_surface, leaf_stamp_radius, paper_scroll, rgba,
};
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, mono_font, semibold_font, status_color, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use super::skills_hub::{icon_stamp, paper_toggle, scope_badge};

fn drawer_shadow(is_dark: bool) -> Shadow {
    let alpha = if is_dark { 0.34 } else { 0.085 };
    Shadow {
        color: Color::from_rgba(0.05, 0.09, 0.14, alpha),
        offset: Vector::new(0.0, 4.0),
        blur_radius: 20.0,
    }
}

fn meta_row<'a>(label: &'static str, value: String, mono: bool, p: Palette) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    row![
        text(label)
            .size(11.5)
            .font(ui_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        space::horizontal(),
        container(
            text(truncate_display_units(&value, 32))
                .size(if mono { 11.0 } else { 11.5 })
                .font(if mono { mono_font() } else { semibold_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        )
        .clip(true),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn close_button<'a>(p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    button(ui_icon(UiIcon::Close, 14.0, ink2))
        .padding(6)
        .style(flat_button(
            p.bg_tint_solid,
            p.bg_tint_hover,
            ink1,
            8.0.into(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::SelectItem(None)))
        .into()
}

pub(super) fn view_detail_drawer<'a>(
    app: &'a AppRuntime,
    p: Palette,
    text_cache: &'a MacTextCache,
) -> Option<Element<'a, Message>> {
    let selection = app.skill_market.selected.as_ref()?;
    let is_dark = app.tone.is_dark();

    let inner: Element<'a, Message> = match selection {
        SkillHubSelection::Skill(skill_dir) => {
            let sk = app
                .skill_market
                .installed_skills
                .iter()
                .find(|s| &s.skill_dir == skill_dir)?;
            view_skill_detail(app, sk, p, text_cache)
        }
        SkillHubSelection::Market(slug) => {
            let item = app
                .skill_market
                .market_items
                .iter()
                .find(|m| &m.slug == slug)?;
            view_market_detail(app, item, p)
        }
        SkillHubSelection::Package(pkg_id) => {
            let pkg = app
                .plugins_inventory
                .as_ref()?
                .packages
                .iter()
                .find(|pk| &pk.id == pkg_id)?;
            view_package_detail(pkg, p)
        }
        SkillHubSelection::Mcp(mcp_id) => {
            let srv = app
                .plugins_inventory
                .as_ref()?
                .mcp_servers
                .iter()
                .find(|m| &m.id == mcp_id || &m.name == mcp_id)?;
            view_mcp_detail(srv, p)
        }
    };

    Some(
        container(inner)
            .width(Length::Fixed(360.0))
            .height(Length::Fill)
            .padding(Padding::from([20, 20]))
            .style(move |_| iced::widget::container::Style {
                background: Some(p.bg_paper.into()),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 18.0.into(),
                },
                shadow: drawer_shadow(is_dark),
                ..iced::widget::container::Style::default()
            })
            .into(),
    )
}

fn view_skill_detail<'a>(
    app: &'a AppRuntime,
    sk: &'a crate::kernel::InstalledSkillEntry,
    p: Palette,
    text_cache: &'a MacTextCache,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let is_external = sk.scope == "external";
    let (scope_txt, scope_tone) = scope_badge(&sk.scope);

    let header = row![
        icon_stamp(
            if is_external {
                UiIcon::Download
            } else {
                UiIcon::Bolt
            },
            if is_external { p.bg_tint_solid } else { p.brand_soft },
            if is_external { ink2 } else { brand_deep },
            40.0,
        ),
        column![
            text(truncate_display_units(&sk.title, 26))
                .size(15.0)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            row![
                text(format!("/{}", sk.name))
                    .size(11.0)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink3),
                typo::status_pill(scope_txt, scope_tone, p),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(3)
        .width(Length::Fill),
        close_button(p),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let status_bar = row![
        if is_external {
            typo::status_pill("外部发现 · 未导入", TextTone::Warning, p)
        } else if sk.enabled {
            typo::status_pill("● 已启用", TextTone::Success, p)
        } else {
            typo::status_pill("○ 已停用", TextTone::Secondary, p)
        },
        space::horizontal(),
        if is_external {
            button(
                text("导入到全局")
                    .size(11.5)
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
        },
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut meta_items = column![
        meta_row("来源", sk.source_label.clone(), false, p),
        meta_row("路径", sk.path.clone(), true, p),
    ]
    .spacing(8)
    .width(Length::Fill);
    if let Some(repo) = &sk.repo_source {
        meta_items = meta_items.push(meta_row("仓库", repo.clone(), false, p));
    }

    let meta_card = container(meta_items)
        .padding([12, 14])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into()));

    let md_source = if sk.preview.trim().is_empty() {
        "（当前 SKILL.md 暂无预览内容）"
    } else {
        sk.preview.as_str()
    };
    let ws = app.active_workspace();
    let md_body = render_markdown(
        md_source,
        292.0,
        p,
        text_cache,
        MarkdownMedia {
            workspace: &ws,
            document: None,
            visual_cache: None,
            task_id: None,
        },
        |code| Message::CopyToClipboard(code, "已复制代码片段".into()),
        Message::OpenLink,
    );

    let preview_section = column![
        typo::title("SKILL.md 预览", TitleLevel::H5, p),
        container(md_body)
            .padding([12, 14])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
    ]
    .spacing(8)
    .width(Length::Fill);

    let scroll_body = paper_scroll(
        column![
            text(sk.description.clone())
                .size(12.2)
                .font(ui_font())
                .line_height(1.55)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            status_bar,
            meta_card,
            preview_section,
        ]
        .spacing(14)
        .width(Length::Fill),
        p,
    )
    .height(Length::Fill);

    let mut footer = row![
        button(
            row![
                ui_icon(UiIcon::Folder, 13.0, ink2),
                text("打开目录")
                    .size(11.8)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(flat_button(
            p.bg_tint_solid,
            p.bg_tint_hover,
            ink1,
            capsule_cut_radius(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::RevealSkillDir(
            sk.skill_dir.clone(),
        ))),
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !is_external {
        footer = footer.push(
            button(
                text("删除")
                    .size(11.8)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(coral),
            )
            .padding([7, 14])
            .style(flat_button(
                p.coral_soft,
                p.bg_tint_hover,
                coral,
                capsule_cut_radius(),
            ))
            .on_press(Message::SkillHub(SkillHubMessage::DeleteSkill(
                sk.skill_dir.clone(),
            ))),
        );
    }

    column![header, scroll_body, footer]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_market_detail<'a>(
    app: &'a AppRuntime,
    item: &'a crate::kernel::MarketSkillItem,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let sm = &app.skill_market;
    let is_installing = sm.installing_slug.as_deref() == Some(item.slug.as_str());

    let header = row![
        icon_stamp(UiIcon::Download, p.brand_soft, brand_deep, 40.0),
        column![
            text(truncate_display_units(&item.name, 26))
                .size(15.0)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text(format!("/{}", item.slug))
                .size(11.0)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .color(ink3),
        ]
        .spacing(3)
        .width(Length::Fill),
        close_button(p),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let meta_card = container(
        column![
            meta_row("来源仓库", item.source_name.clone(), false, p),
            meta_row("仓库目录", item.repo_dir.clone(), true, p),
            meta_row("技能文件", item.skill_md_path.clone(), true, p),
            meta_row(
                "安装状态",
                if item.installed {
                    format!(
                        "已安装 ({})",
                        item.installed_scope.as_deref().unwrap_or("global")
                    )
                } else {
                    "未安装".into()
                },
                false,
                p,
            ),
        ]
        .spacing(8),
    )
    .padding([12, 14])
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into()));

    let scroll_body = paper_scroll(
        column![
            if item.installed {
                typo::status_pill("✓ 已安装到本地", TextTone::Success, p)
            } else {
                typo::status_pill("社区可用技能", TextTone::Secondary, p)
            },
            text(item.description.clone())
                .size(12.5)
                .font(ui_font())
                .line_height(1.58)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            meta_card,
        ]
        .spacing(14)
        .width(Length::Fill),
        p,
    )
    .height(Length::Fill);

    let install_label = if is_installing {
        "安装中…"
    } else if item.installed {
        "更新技能"
    } else {
        "一键安装"
    };

    let mut footer = row![].spacing(8).align_y(Alignment::Center).width(Length::Fill);
    if let Some(url) = &item.html_url {
        footer = footer.push(
            button(
                text("查看源码 ↗")
                    .size(11.8)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([7, 13])
            .style(flat_button(
                p.bg_tint_solid,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::OpenReleasePage(url.clone())),
        );
    }
    footer = footer.push(space::horizontal()).push(
        button(
            text(install_label)
                .size(12.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if is_installing { ink3 } else { p.brand_ink }),
        )
        .padding([7, 16])
        .style(flat_button(
            if is_installing {
                p.bg_tint_solid
            } else {
                rgba(p.brand)
            },
            rgba(p.brand_deep),
            p.brand_ink,
            capsule_cut_radius(),
        ))
        .on_press_maybe(
            (!is_installing)
                .then(|| Message::SkillHub(SkillHubMessage::InstallMarketSkill(item.clone()))),
        ),
    );

    column![header, scroll_body, footer]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_package_detail<'a>(
    pkg: &'a crate::kernel::SkillPackageSummary,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let header = row![
        icon_stamp(UiIcon::Layers, p.brand_soft, brand_deep, 40.0),
        column![
            text(truncate_display_units(&pkg.title, 26))
                .size(15.0)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text(pkg.name.clone())
                .size(11.0)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .color(ink3),
        ]
        .spacing(3)
        .width(Length::Fill),
        close_button(p),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let status_bar = row![
        if pkg.enabled {
            typo::status_pill("● 已启用", TextTone::Success, p)
        } else {
            typo::status_pill("○ 已停用", TextTone::Secondary, p)
        },
        space::horizontal(),
        paper_toggle(
            pkg.enabled,
            p,
            Message::ToggleSkillPackage(pkg.id.clone(), !pkg.enabled),
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let meta_card = container(
        column![
            meta_row("包 ID", pkg.id.clone(), true, p),
            meta_row("来源", pkg.origin.clone(), false, p),
            meta_row("暴露工具", format!("{} 个", pkg.tools.len()), false, p),
        ]
        .spacing(8),
    )
    .padding([12, 14])
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into()));

    let mut tools_col = column![typo::title(
        format!("包含工具 ({})", pkg.tools.len()),
        TitleLevel::H5,
        p
    )]
    .spacing(6)
    .width(Length::Fill);

    if pkg.tools.is_empty() {
        tools_col = tools_col.push(typo::caption("该技能包暂未声明工具条目。", p));
    } else {
        for tool_name in &pkg.tools {
            tools_col = tools_col.push(
                container(
                    row![
                        leaf_dot(5.5, rgba(p.brand)),
                        text(tool_name.clone())
                            .size(11.2)
                            .font(mono_font())
                            .color(ink1),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([7, 10])
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
            );
        }
    }

    let scroll_body = paper_scroll(
        column![
            text(pkg.description.clone())
                .size(12.2)
                .font(ui_font())
                .line_height(1.55)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            status_bar,
            meta_card,
            tools_col,
        ]
        .spacing(14)
        .width(Length::Fill),
        p,
    )
    .height(Length::Fill);

    let footer = row![
        button(
            text("重载技能包")
                .size(11.8)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        )
        .padding([7, 13])
        .style(flat_button(
            p.bg_tint_solid,
            p.bg_tint_hover,
            ink1,
            capsule_cut_radius(),
        ))
        .on_press(Message::ReloadSkillPackage(pkg.id.clone())),
        space::horizontal(),
        button(
            text("卸载")
                .size(11.8)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(coral),
        )
        .padding([7, 14])
        .style(flat_button(
            p.coral_soft,
            p.bg_tint_hover,
            coral,
            capsule_cut_radius(),
        ))
        .on_press(Message::RequestConfirm(ConfirmDialogState {
            title: "卸载技能包？".into(),
            body: format!("确认移除技能包「{}」？", pkg.title),
            confirm_label: "卸载".into(),
            action: ConfirmAction::RemoveSkillPackage(pkg.id.clone()),
        })),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    column![header, scroll_body, footer]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_mcp_detail<'a>(
    srv: &'a crate::kernel::McpSummary,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let st_color = status_color(&srv.status, p);

    let header = row![
        container(
            text("MCP")
                .size(11.0)
                .font(mono_font())
                .color(brand_deep),
        )
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(p.brand_soft, leaf_stamp_radius())),
        column![
            text(truncate_display_units(&srv.name, 26))
                .size(15.0)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text(format!("{} · {} tools", srv.transport, srv.tool_count))
                .size(11.0)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .color(ink3),
        ]
        .spacing(3)
        .width(Length::Fill),
        close_button(p),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let meta_card = container(
        column![
            meta_row("服务 ID", srv.id.clone(), true, p),
            meta_row("传输协议", srv.transport.clone(), true, p),
            meta_row("连接状态", srv.status.clone(), false, p),
            meta_row("已注册工具", format!("{} 个", srv.tool_count), false, p),
        ]
        .spacing(8),
    )
    .padding([12, 14])
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into()));

    let status_row = row![
        leaf_dot(7.0, st_color),
        text(format!("当前状态：{}", srv.status))
            .size(12.2)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let body = column![
        status_row,
        meta_card,
        typo::caption(
            "MCP 服务由当前工作区与全局配置文件自动托管，点击顶栏刷新可重新同步工具目录。",
            p,
        ),
        space::vertical(),
    ]
    .spacing(14)
    .width(Length::Fill)
    .height(Length::Fill);

    column![header, body]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

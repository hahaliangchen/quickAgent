//! SSH Workbench, Office Studio Hub, Skills & Plugins Workbench,
//! plus all Modal overlays (`Settings`, `ChatHistory`, `Workspace`, `Memory`,
//! `ProjectNotes`, `ConfirmDialog`, and floating `Toasts`) in Pure-Paper Flat Poster style.

use crate::icons::{
    DockIcon, UiIcon, dock_icon, ui_icon,
};
use crate::state::*;
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{
    bold_font, leaf_primary_btn, mono_font, semibold_font, ui_font,
};
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Color, Element, Length, Padding};


// =========================================================================
/// G11 · Pure-Paper `ServerModal` overlay (create & edit SSH server, masked password/key).
pub fn view_ssh_server_modal_overlay<'a>(
    app: &'a AppRuntime,
    p: Palette,
) -> Option<Element<'a, Message>> {
    let modal = app.ssh.server_modal.as_ref()?;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);
    let is_edit = modal.editing_id.is_some();

    let field_box = |label: &'static str,
                     placeholder: &'static str,
                     val: &'a str,
                     field: SshField,
                     secure: bool| {
        let mut ti = text_input(placeholder, val)
            .on_input(move |v| Message::SshModalFieldChanged(field, v))
            .size(12.5)
            .padding([7, 10])
            .style(borderless_input(p));
        if secure {
            ti = ti.secure(true);
        }
        column![
            typo::field_label(label, p),
            container(ti)
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
        ]
        .spacing(4)
        .width(Length::Fill)
    };

    let auth_pill = |val: &'static str, label: &'static str| {
        let active = modal.auth_type == val;
        button(
            text(label)
                .size(11.5)
                .font(if active { semibold_font() } else { ui_font() })
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink2 }),
        )
        .padding([5, 11])
        .style(flat_button(
            if active { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            capsule_cut_radius(),
        ))
        .on_press(Message::SshModalFieldChanged(SshField::AuthType, val.into()))
    };

    let tier_pill = |val: &'static str, label: &'static str| {
        let active = modal.env_tier == val;
        button(
            text(label)
                .size(11.5)
                .font(if active { semibold_font() } else { ui_font() })
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink2 }),
        )
        .padding([5, 11])
        .style(flat_button(
            if active { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            capsule_cut_radius(),
        ))
        .on_press(Message::SshModalFieldChanged(SshField::EnvTier, val.into()))
    };

    let mut form = column![
        row![
            dock_icon(DockIcon::Ssh, 18.0, rgba(p.brand)),
            typo::title(
                if is_edit { "编辑 SSH 服务器" } else { "添加 SSH 服务器" },
                TitleLevel::H3,
                p,
            ),
            space::horizontal(),
            button(ui_icon(UiIcon::Close, 15.0, ink2))
                .padding(5)
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 8.0.into()))
                .on_press(Message::SshCloseServerModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        row![
            field_box("服务器名称", "例如 prod-gpu-201", &modal.name, SshField::Name, false),
            field_box("主机地址 / IP", "192.168.1.201", &modal.host, SshField::Host, false),
        ]
        .spacing(10),
        row![
            field_box("端口", "22", &modal.port, SshField::Port, false),
            field_box("用户名", "root", &modal.username, SshField::Username, false),
        ]
        .spacing(10),
        column![
            typo::field_label("认证方式", p),
            row![
                auth_pill("agent", "SSH Agent"),
                auth_pill("key_file", "私钥文件"),
                auth_pill("password", "密码认证"),
            ]
            .spacing(8),
        ]
        .spacing(5),
    ]
    .spacing(12);

    if modal.auth_type == "key_file" {
        form = form.push(field_box(
            "私钥文件路径",
            "~/.ssh/id_ed25519 或 C:/Users/Admin/.ssh/id_ed25519",
            &modal.key_path,
            SshField::KeyPath,
            false,
        ));
    }
    if modal.auth_type != "agent" {
        form = form.push(field_box(
            if modal.auth_type == "password" {
                "登录密码（掩码保护）"
            } else {
                "私钥口令（选填，掩码保护）"
            },
            if is_edit {
                "留空则保持已保存凭据不变"
            } else {
                "输入密码或口令"
            },
            &modal.secret,
            SshField::Secret,
            true,
        ));
    }

    form = form.push(
        column![
            typo::field_label("环境级别", p),
            row![
                tier_pill("dev", "Dev"),
                tier_pill("staging", "Staging"),
                tier_pill("prod", "Prod（强制审批）"),
            ]
            .spacing(8),
        ]
        .spacing(5),
    );

    form = form.push(
        row![
            field_box("默认目录", "/workspace", &modal.default_dir, SshField::DefaultDir, false),
            field_box("备注", "用途或集群说明", &modal.notes, SshField::Notes, false),
        ]
        .spacing(10),
    );

    form = form.push(
        row![
            typo::caption(
                if is_edit {
                    "提示：密码与私钥口令仅通过安全凭据接口更新。"
                } else {
                    "提示：首次连接将自动校验并记录主机指纹。"
                },
                p,
            ),
            space::horizontal(),
            button(
                text("取消")
                    .size(12.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([8, 16])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
            .on_press(Message::SshCloseServerModal),
            leaf_primary_btn(
                if modal.saving { "保存中…" } else { "保存配置" },
                p,
                Message::SshSaveServerModal,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    let card = container(form)
        .width(Length::Fixed(560.0))
        .padding(Padding::from([22, 24]))
        .style(move |_| flat_surface(p.bg_paper, 22.0.into()));

    Some(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(|_| flat_surface(Color::from_rgba(0.05, 0.08, 0.07, 0.36), 0.0.into()))
            .into(),
    )
}

// =========================================================================
// PHASE 8 (T37–T38) · PURE-PAPER SKILLS & PLUGINS HUB (MASTER-DETAIL)
// =========================================================================

pub fn view_skills<'a>(
    app: &'a AppRuntime,
    p: Palette,
    text_cache: &'a MacTextCache,
) -> Element<'a, Message> {
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    // G02 · Mounted built-in plugin page host (`daily-report/page.tsx`) — owns its unified 52px header
    if app.active_plugin_page.as_deref() == Some("daily-report") {
        return crate::views::workbenches::view_daily_report(app, p);
    }

    let sm = &app.skill_market;
    let active_tab = sm.tab;
    let skill_count = sm.installed_skills.len();
    let active_skills = sm
        .installed_skills
        .iter()
        .filter(|s| s.enabled && s.scope != "external")
        .count();
    let pkg_count = app
        .plugins_inventory
        .as_ref()
        .map(|inv| inv.packages.len())
        .unwrap_or(0);
    let active_pkgs = app
        .plugins_inventory
        .as_ref()
        .map(|inv| inv.packages.iter().filter(|pk| pk.enabled).count())
        .unwrap_or(0);
    let mcp_count = app
        .plugins_inventory
        .as_ref()
        .map(|inv| inv.mcp_servers.len())
        .unwrap_or(0);
    let rt_count = app
        .plugins_inventory
        .as_ref()
        .map(|inv| inv.plugins.len())
        .unwrap_or(0);

    let summary_text = format!("{} 已启用 · {} MCP", active_skills + active_pkgs, mcp_count);

    // 1. Clean 60px Pure-Paper Top Header (aligned with Office Hub & Studio Home)
    let search_box = container(
        row![
            ui_icon(UiIcon::Search, 13.0, ink3),
            text_input("搜索技能、插件或 MCP…", &sm.query)
                .on_input(|v| Message::SkillHub(SkillHubMessage::QueryChanged(v)))
                .size(12.0)
                .padding([4, 2])
                .width(Length::Fixed(200.0))
                .style(borderless_input(p)),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([4, 13])
    .style(move |_| {
        flat_surface(p.bg_paper, 999.0.into())
            .shadow(super::skills_hub::card_shadow(is_dark, false))
    });

    let add_cta: Element<'a, Message> = if sm.add_panel_open {
        button(
            text("收起添加")
                .size(12.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        )
        .padding([7, 15])
        .style(flat_button(
            p.brand_soft,
            p.bg_tint_hover,
            brand_deep,
            capsule_cut_radius(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::ToggleAddPanel))
        .into()
    } else {
        button(
            text("＋ 添加 / 导入")
                .size(12.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(p.brand_ink),
        )
        .padding([7, 15])
        .style(flat_button(
            brand,
            brand_deep,
            p.brand_ink,
            capsule_cut_radius(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::ToggleAddPanel))
        .into()
    };

    let top_header = container(
        row![
            container(dock_icon(DockIcon::Plugins, 18.0, brand))
                .width(Length::Fixed(34.0))
                .height(Length::Fixed(34.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| flat_surface(p.brand_soft, leaf_stamp_radius())),
            column![
                typo::title("技能与插件", TitleLevel::H3, p),
                typo::caption(summary_text, p),
            ]
            .spacing(1),
            space::horizontal(),
            search_box,
            button(
                text("刷新")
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
            .on_press(Message::LoadPluginsInventory),
            add_cta,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(64.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 26]))
    .align_y(Alignment::Center);

    // 2. Unified Collapsible Add / Import Mint Panel
    let target_pill = |label: &'static str, target: SkillInstallTarget| {
        let active = sm.install_target == target;
        button(
            text(label)
                .size(11.0)
                .font(if active { bold_font() } else { semibold_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink3 }),
        )
        .padding([4, 10])
        .style(flat_button(
            if active { p.brand_soft } else { p.bg_paper },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::SetInstallTarget(target)))
    };

    // 3. Segmented Navigation (4 focused tabs) + Contextual Sub-Filters
    let tab_btn = |label: String, tab: SkillsHubTab| {
        let active = active_tab == tab;
        button(
            text(label)
                .size(12.0)
                .font(if active { bold_font() } else { semibold_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink2 }),
        )
        .padding([6, 13])
        .style(flat_button(
            if active {
                p.brand_soft
            } else {
                Color::TRANSPARENT
            },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::SelectTab(tab)))
    };

    let tab_switcher = container(
        row![
            tab_btn(format!("技能  {skill_count}"), SkillsHubTab::Installed),
            tab_btn("技能市场".to_owned(), SkillsHubTab::Market),
            tab_btn(
                format!("插件与 MCP  {}", pkg_count + mcp_count),
                SkillsHubTab::Plugins,
            ),
            tab_btn(format!("运行时  {rt_count}"), SkillsHubTab::Runtime),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([3, 4])
    .style(move |_| flat_surface(p.bg_tint_solid, 999.0.into()));

    let filter_pill = |label: &'static str, filter: SkillScopeFilter| {
        let active = sm.scope_filter == filter;
        button(
            text(label)
                .size(11.2)
                .font(if active { bold_font() } else { semibold_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink3 }),
        )
        .padding([5, 11])
        .style(flat_button(
            if active {
                p.brand_soft
            } else {
                p.bg_tint_solid
            },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::SkillHub(SkillHubMessage::SetScopeFilter(filter)))
    };

    let sub_controls: Element<'a, Message> = match active_tab {
        SkillsHubTab::Installed => row![
            filter_pill("全部", SkillScopeFilter::All),
            filter_pill("全局", SkillScopeFilter::Global),
            filter_pill("当前项目", SkillScopeFilter::Project),
            filter_pill("外部发现", SkillScopeFilter::External),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into(),
        SkillsHubTab::Market => row![
            typo::caption("安装目标：", p),
            target_pill("全局（全部项目）", SkillInstallTarget::Global),
            target_pill("当前项目", SkillInstallTarget::Project),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into(),
        SkillsHubTab::Plugins => {
            typo::caption("点击卡片可在右侧展开工具清单或连接详情", p).into()
        }
        SkillsHubTab::Runtime => {
            typo::caption("内核托管运行时插件与插槽拓扑", p).into()
        }
    };

    let nav_strip = container(
        row![tab_switcher, space::horizontal(), sub_controls]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 2.0,
        right: 26.0,
        bottom: 12.0,
        left: 26.0,
    });

    // 4. Master-Detail Body
    let drawer = super::skills_hub_drawer::view_detail_drawer(app, p, text_cache);
    let cols = if drawer.is_some() {
        2
    } else if app.window_width >= 1360.0 {
        3
    } else {
        2
    };

    let tab_body = match active_tab {
        SkillsHubTab::Installed => super::skills_hub::view_installed_skills_grid(app, p, cols),
        SkillsHubTab::Market => super::skills_hub::view_skill_market_tab(app, p, cols),
        SkillsHubTab::Plugins => super::skills_hub::view_plugins_and_mcp_tab(app, p, cols),
        SkillsHubTab::Runtime => super::skills_hub::view_runtime_tab(app, p),
    };

    let main_scroll = paper_scroll(
        container(tab_body)
            .width(Length::Fill)
            .padding(Padding {
                top: 4.0,
                right: 4.0,
                bottom: 24.0,
                left: 2.0,
            }),
        p,
    )
    .height(Length::Fill);

    let body_row: Element<'a, Message> = if let Some(drawer_el) = drawer {
        row![
            container(main_scroll)
                .width(Length::Fill)
                .height(Length::Fill),
            // Leave bottom clearance so the global bottom-right 44px AI chat FAB never overlaps drawer footer actions.
            container(drawer_el)
                .height(Length::Fill)
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 58.0,
                    left: 0.0,
                }),
        ]
        .spacing(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        container(main_scroll)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    let mut page = column![top_header].spacing(0).width(Length::Fill).height(Length::Fill);

    if sm.add_panel_open {
        let add_panel = container(
            container(
                column![
                    row![
                        typo::title("统一添加与导入", TitleLevel::H5, p),
                        typo::caption(
                            "支持本地 SKILL.md、技能文件夹，或通过路径 / URL 安装技能包",
                            p,
                        ),
                        space::horizontal(),
                        row![
                            typo::caption("导入至：", p),
                            target_pill("全局", SkillInstallTarget::Global),
                            target_pill("当前项目", SkillInstallTarget::Project),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    row![
                        container(
                            row![
                                text_input(
                                    "输入本地技能包路径或远端 URL…",
                                    &app.skill_install_path,
                                )
                                .on_input(Message::SkillInstallPathChanged)
                                .on_submit(Message::InstallSkillPackage)
                                .size(12.0)
                                .font(mono_font())
                                .padding([6, 8])
                                .width(Length::Fill)
                                .style(borderless_input(p)),
                                leaf_primary_btn("安装技能包", p, Message::InstallSkillPackage),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        )
                        .padding([3, 6])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_paper, 12.0.into())),
                        button(
                            text("+ 导入 SKILL.md")
                                .size(11.5)
                                .font(semibold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([8, 14])
                        .style(flat_button(
                            p.bg_paper,
                            p.bg_tint_hover,
                            brand_deep,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::SkillHub(SkillHubMessage::PickLocalSkillFile)),
                        button(
                            text("+ 导入文件夹")
                                .size(11.5)
                                .font(semibold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        )
                        .padding([8, 14])
                        .style(flat_button(
                            p.bg_paper,
                            p.bg_tint_hover,
                            ink1,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::SkillHub(SkillHubMessage::PickLocalSkillFolder)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                ]
                .spacing(10),
            )
            .padding([14, 16])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.brand_mist, 16.0.into())),
        )
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 26.0,
            bottom: 12.0,
            left: 26.0,
        });
        page = page.push(add_panel);
    }

    page = page.push(nav_strip).push(
        container(body_row)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 26.0,
                bottom: 20.0,
                left: 26.0,
            }),
    );

    page.into()
}


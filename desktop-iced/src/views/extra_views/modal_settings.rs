//! SSH Workbench, Office Studio Hub, Skills & Plugins Workbench,
//! plus all Modal overlays (`Settings`, `ChatHistory`, `Workspace`, `Memory`,
//! `ProjectNotes`, `ConfirmDialog`, and floating `Toasts`) in Pure-Paper Flat Poster style.

use crate::icons::{
    SettingsIcon, UiIcon, settings_icon, ui_icon,
};
use crate::state::*;
use crate::theme::*;
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::{
    bold_font, leaf_primary_btn, mono_font, semibold_font,
    status_color, ui_font,
};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::border::Radius;
use iced::{Alignment, Color, Element, Length, Padding};

const SETTINGS_MODAL_RADIUS: f32 = 22.0;


pub(super) fn view_settings_modal_card<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
            let nav_item = |tab: SettingsTab, label: &'static str, icon: Element<'a, Message>, alert_dot: bool| {
                let active = app.settings_tab == tab;
                let mut content = row![
                    icon,
                    text(label)
                        .size(13.0)
                        .font(if active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if active { ink1 } else { ink2 }),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill);
                if alert_dot {
                    content = content.push(space::horizontal()).push(leaf_dot(6.0, coral));
                }
                button(content)
                .width(Length::Fill)
                .padding(Padding::from([9, 12]))
                .style(flat_button(
                    if active { p.bg_paper } else { Color::TRANSPARENT },
                    p.bg_tint_hover,
                    ink1,
                    11.0.into(),
                ))
                .on_press(Message::SelectSettingsTab(tab))
            };

            let nav_rail = container(
                column![
                    typo::title("设置", TitleLevel::H3, p),
                    column![
                        nav_item(
                            SettingsTab::General,
                            "通用",
                            settings_icon(SettingsIcon::General, 18.0),
                            false,
                        ),
                        nav_item(
                            SettingsTab::Models,
                            "模型与提供商",
                            settings_icon(SettingsIcon::Models, 18.0),
                            false,
                        ),
                        nav_item(
                            SettingsTab::SpecialModels,
                            "专用模型",
                            settings_icon(SettingsIcon::SpecialModels, 18.0),
                            false,
                        ),
                        nav_item(
                            SettingsTab::Usage,
                            "用量统计",
                            settings_icon(SettingsIcon::Usage, 18.0),
                            false,
                        ),
                        nav_item(
                            SettingsTab::PluginsAndMcp,
                            "插件状态",
                            settings_icon(SettingsIcon::Plugins, 18.0),
                            false,
                        ),
                        nav_item(
                            SettingsTab::Diagnostics,
                            "内存诊断",
                            settings_icon(SettingsIcon::Diagnostics, 18.0),
                            app.memory_diag.alert,
                        ),
                    ]
                    .spacing(4),
                    space::vertical(),
                    text(format!("DPI {:.2}×", app.scale_factor))
                        .size(10.5)
                        .font(mono_font())
                        .color(ink3),
                ]
                .spacing(16)
                .height(Length::Fill),
            )
            .width(Length::Fixed(186.0))
            .height(Length::Fill)
            .padding(Padding::from([20, 14]))
            .style(move |_| {
                flat_surface(
                    p.bg_tint_panel,
                    Radius {
                        top_left: SETTINGS_MODAL_RADIUS,
                        bottom_left: SETTINGS_MODAL_RADIUS,
                        ..Radius::default()
                    },
                )
            });

            let right_content: Element<'a, Message> = match app.settings_tab {
                // T18 · General tab with user-approved 3-way Paper Tone selector + Watermark + Shell + Workspace
                SettingsTab::General => {
                    let shell_section: Element<'a, Message> = if let Some(sh) = &app.shell_status {
                        row![
                            column![
                                row![
                                    leaf_dot(7.0, if sh.available { brand } else { coral }),
                                    text(if sh.available {
                                        "命令运行环境可用"
                                    } else {
                                        "命令运行环境需要配置"
                                    })
                                    .size(12.5)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink1),
                                ]
                                .spacing(7)
                                .align_y(Alignment::Center),
                                text(format!(
                                    "{} · {}",
                                    sh.os,
                                    if sh.executable.is_empty() {
                                        "未检测到可执行文件"
                                    } else {
                                        &sh.executable
                                    }
                                ))
                                .size(11.5)
                                .font(mono_font())
                                .color(ink3),
                                if !sh.version.is_empty() {
                                    Element::from(
                                        text(format!("版本 {}", sh.version))
                                            .size(11.0)
                                            .font(mono_font())
                                            .color(ink3),
                                    )
                                } else {
                                    space().into()
                                },
                            ]
                            .spacing(3)
                            .width(Length::Fill),
                            button(
                                text("重新检测")
                                    .size(11.5)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand_deep),
                            )
                            .padding([6, 12])
                            .style(flat_button(
                                p.brand_soft,
                                p.bg_tint_hover,
                                brand_deep,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::DetectShellNow),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center)
                        .into()
                    } else {
                        row![
                            text("尚未检测本地 Shell 环境")
                                .size(12.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3)
                                .width(Length::Fill),
                            button(
                                text("检测环境")
                                    .size(11.5)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand_deep),
                            )
                            .padding([6, 12])
                            .style(flat_button(
                                p.brand_soft,
                                p.bg_tint_hover,
                                brand_deep,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::DetectShellNow),
                        ]
                        .align_y(Alignment::Center)
                        .into()
                    };

                    let ws_raw = app.active_workspace();
                    let ws_display = if ws_raw.is_empty() {
                        "尚未选择工作区".to_string()
                    } else {
                        ws_raw
                    };
                    let default_dl = crate::kernel::strip_verbatim_prefix(
                        &crate::kernel::default_download_dir().to_string_lossy(),
                    );
                    let effective_dl = crate::kernel::strip_verbatim_prefix(
                        &app.effective_download_dir().to_string_lossy(),
                    );
                    let dl_placeholder = format!("留空使用系统默认（{default_dl}）");
                    let mut dl_actions = row![
                        button(
                            text("选择文件夹")
                                .size(11.5)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                        )
                        .padding([6, 12])
                        .style(flat_button(
                            p.brand_soft,
                            p.bg_tint_hover,
                            brand_deep,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::PickDownloadDir),
                        button(
                            text("打开目录")
                                .size(11.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                        )
                        .padding([6, 12])
                        .style(flat_button(
                            p.bg_paper,
                            p.bg_tint_hover,
                            ink1,
                            capsule_cut_radius(),
                        ))
                        .on_press(Message::OpenDownloadDir),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center);
                    if !app.download_dir.trim().is_empty() {
                        dl_actions = dl_actions.push(
                            button(
                                text("恢复默认")
                                    .size(11.5)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            )
                            .padding([6, 12])
                            .style(flat_button(
                                p.bg_paper,
                                p.bg_tint_hover,
                                ink1,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::ResetDownloadDir),
                        );
                    }
                    let general_col = column![
                        column![
                            typo::title("通用设置", TitleLevel::H2, p),
                            typo::secondary("自定义纸面主题、纸面水印、默认下载目录与命令运行环境。", p),
                        ]
                        .spacing(4),
                        // Appearance Block: 3-way Paper Tone Swatch Cards (PureWhite / WarmCotton / FlatInk)
                        column![
                            typo::field_label("纸面主题", p),
                            row![
                                paper_swatch_card(
                                    "纯白纸",
                                    "#FFFFFF",
                                    Color::from_rgb8(255, 255, 255),
                                    Color::from_rgb8(242, 246, 244),
                                    PaperTone::PureWhite,
                                    app.tone,
                                    p,
                                ),
                                paper_swatch_card(
                                    "暖棉纸",
                                    "#FAF8F3",
                                    Color::from_rgb8(250, 248, 243),
                                    Color::from_rgb8(240, 236, 228),
                                    PaperTone::WarmCotton,
                                    app.tone,
                                    p,
                                ),
                                paper_swatch_card(
                                    "墨松夜",
                                    "#121716",
                                    Color::from_rgb8(18, 23, 22),
                                    Color::from_rgb8(28, 37, 34),
                                    PaperTone::FlatInk,
                                    app.tone,
                                    p,
                                ),
                            ]
                            .spacing(10),
                        ]
                        .spacing(8),
                        // Botanical Watermark Controls
                        container(
                            column![
                                row![
                                    column![
                                        typo::title("四叶纸面水印", TitleLevel::H5, p),
                                        typo::caption("调节对角出血水印排布、印染浓度与叶脉绘制方式", p),
                                    ]
                                    .spacing(2),
                                ],
                                row![
                                    button(
                                        text(app.stamp_layout.label())
                                            .size(11.5)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink1),
                                    )
                                    .padding([6, 12])
                                    .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, capsule_cut_radius()))
                                    .on_press(Message::CycleStampLayout),
                                    button(
                                        text(app.art_intensity.label())
                                            .size(11.5)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink1),
                                    )
                                    .padding([6, 12])
                                    .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, capsule_cut_radius()))
                                    .on_press(Message::CycleArtIntensity),
                                    button(
                                        text(if app.veined_logo {
                                            "叶纹: 发丝羽脉版"
                                        } else {
                                            "叶纹: 经典单脉"
                                        })
                                        .size(11.5)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(brand_deep),
                                    )
                                    .padding([6, 12])
                                    .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, capsule_cut_radius()))
                                    .on_press(Message::ToggleVeinedLogo),
                                ]
                                .spacing(8),
                            ]
                            .spacing(10),
                        )
                        .padding(Padding::from([12, 14]))
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
                        // Shell Environment Block (exact React SettingsModal -> General placement + editable paths)
                        column![
                            row![
                                typo::field_label("命令运行环境", p),
                                space::horizontal(),
                                button(
                                    text("打开 Shell 引导")
                                        .size(11.0)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(brand_deep),
                                )
                                .padding([3, 10])
                                .style(flat_button(
                                    p.brand_soft,
                                    p.bg_tint_hover,
                                    brand_deep,
                                    999.0.into(),
                                ))
                                .on_press(Message::OpenModal(ModalKind::ShellSetup)),
                            ]
                            .align_y(Alignment::Center),
                            container(
                                column![
                                    shell_section,
                                    row![
                                        column![
                                            typo::field_label("Bash 路径（Linux / macOS / Git Bash）", p),
                                            container(
                                                text_input("留空自动检测（如 /bin/bash）", &app.settings_draft.bash_path)
                                                    .on_input(|v| Message::SettingsShellPathChanged(false, v))
                                                    .size(11.5)
                                                    .font(mono_font())
                                                    .padding([6, 9])
                                                    .style(borderless_input(p)),
                                            )
                                            .width(Length::Fill)
                                            .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                        ]
                                        .spacing(4)
                                        .width(Length::Fill),
                                        column![
                                            typo::field_label("PowerShell 7 路径（Windows pwsh.exe）", p),
                                            container(
                                                text_input("留空自动检测（如 pwsh.exe）", &app.settings_draft.pwsh_path)
                                                    .on_input(|v| Message::SettingsShellPathChanged(true, v))
                                                    .size(11.5)
                                                    .font(mono_font())
                                                    .padding([6, 9])
                                                    .style(borderless_input(p)),
                                            )
                                            .width(Length::Fill)
                                            .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                        ]
                                        .spacing(4)
                                        .width(Length::Fill),
                                    ]
                                    .spacing(10),
                                ]
                                .spacing(10),
                            )
                            .padding(Padding::from([12, 14]))
                            .width(Length::Fill)
                            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
                        ]
                        .spacing(8),
                        // Default Asset Download Directory Block
                        column![
                            typo::field_label("默认下载目录", p),
                            container(
                                column![
                                    typo::caption(
                                        "AI 生成的图片、PPT、Markdown、Word、Excel、PDF 等资产默认下载到此文件夹",
                                        p,
                                    ),
                                    row![
                                        container(
                                            text_input(&dl_placeholder, &app.download_dir)
                                                .id(iced::widget::Id::new("settings-download-dir-input"))
                                                .on_input(Message::SettingsDownloadDirChanged)
                                                .size(11.5)
                                                .font(mono_font())
                                                .padding([6, 9])
                                                .style(borderless_input(p)),
                                        )
                                        .width(Length::Fill)
                                        .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                        dl_actions,
                                    ]
                                    .spacing(8)
                                    .align_y(Alignment::Center),
                                    row![
                                        ui_icon(UiIcon::Download, 13.0, brand_deep),
                                        text(format!("当前生效：{effective_dl}"))
                                            .size(11.0)
                                            .font(mono_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink3),
                                    ]
                                    .spacing(6)
                                    .align_y(Alignment::Center),
                                ]
                                .spacing(8),
                            )
                            .padding(Padding::from([12, 14]))
                            .width(Length::Fill)
                            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
                        ]
                        .spacing(8),
                        // Workspace Block
                        column![
                            typo::field_label("当前工作区", p),
                            container(
                                row![
                                    ui_icon(UiIcon::Folder, 15.0, brand_deep),
                                    text(ws_display)
                                        .size(11.5)
                                        .font(mono_font())
                                        .color(ink1),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                            )
                            .padding(Padding::from([11, 14]))
                            .width(Length::Fill)
                            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
                        ]
                        .spacing(8),
                    ]
                    .spacing(16);

                    paper_scroll(general_col, p).height(Length::Fill).into()
                }
                // G05 (T19) · Editable Models & Providers
                SettingsTab::Models => {
                    let mut mcol = column![
                        row![
                            column![
                                typo::title("模型与提供商", TitleLevel::H2, p),
                                typo::secondary(
                                    "管理提供商连接与已注册的模型。",
                                    p,
                                ),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                            button(
                                text("AI 调研计费")
                                    .size(11.5)
                                    .font(semibold_font())
                                    .wrapping(text::Wrapping::None)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink1),
                            )
                            .padding([6, 12])
                            .style(flat_button(
                                p.bg_paper,
                                p.bg_tint_hover,
                                ink1,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::SettingsResearchPricing(None)),
                            button(
                                text("+ 新增提供商")
                                    .size(11.5)
                                    .font(semibold_font())
                                    .wrapping(text::Wrapping::None)
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand_deep),
                            )
                            .padding([6, 12])
                            .style(flat_button(
                                p.brand_soft,
                                p.bg_tint_hover,
                                brand_deep,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::SettingsAddProvider),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(12);

                    if let Some(fs) = &app.full_settings {
                        mcol = mcol.push(
                            container(
                                row![
                                    leaf_dot(7.5, brand),
                                    column![
                                        typo::eyebrow("当前默认编排模型", p),
                                        typo::title(
                                            format!("{} · {}", fs.orchestrator_provider, fs.orchestrator_model),
                                            TitleLevel::H4,
                                            p,
                                        ),
                                    ]
                                    .spacing(2),
                                    space::horizontal(),
                                    typo::status_pill(
                                        format!("思考 {}", fs.reasoning_effort),
                                        TextTone::Success,
                                        p,
                                    ),
                                ]
                                .spacing(10)
                                .align_y(Alignment::Center),
                            )
                            .padding(Padding::from([11, 14]))
                            .width(Length::Fill)
                            .style(move |_| flat_surface(p.brand_mist, 14.0.into())),
                        );

                        for (idx, pr) in app.settings_draft.providers.iter().enumerate() {
                            let is_editing = app.settings_draft.editing_provider_idx == Some(idx);
                            let proto = match pr.api_type.as_str() {
                                "anthropic-messages" => "Anthropic",
                                "openai-responses" => "Responses",
                                _ => "Chat",
                            };

                            let mut model_chips = row![].spacing(6).align_y(Alignment::Center);
                            for mid in pr.models.iter().filter(|id| {
                                fs.providers.iter().any(|saved| saved.id == pr.id && saved.models.contains(id))
                            }).take(8) {
                                let is_cur = pr.id == fs.orchestrator_provider
                                    && *mid == fs.orchestrator_model;
                                model_chips = model_chips.push(
                                    button(
                                        text(mid.clone())
                                            .size(11.0)
                                            .font(if is_cur { semibold_font() } else { mono_font() })
                                            .color(if is_cur { p.brand_ink } else { ink2 }),
                                    )
                                    .padding([4, 9])
                                    .style(flat_button(
                                        if is_cur { brand } else { p.bg_paper },
                                        p.bg_tint_hover,
                                        ink1,
                                        capsule_cut_radius(),
                                    ))
                                    .on_press(Message::SelectModel(pr.id.clone(), mid.clone())),
                                );
                            }

                            let saved_provider =
                                fs.providers.iter().find(|saved| saved.id == pr.id);
                            let saved_models: Vec<&String> = pr
                                .models
                                .iter()
                                .filter(|id| {
                                    saved_provider.is_some_and(|s| s.models.contains(id))
                                })
                                .collect();
                            let priced_count = saved_provider
                                .map(|s| {
                                    saved_models
                                        .iter()
                                        .filter(|id| s.model_costs.contains_key(id.as_str()))
                                        .count()
                                })
                                .unwrap_or(0);
                            let total_saved = saved_models.len();
                            let pricing_badge = if total_saved == 0 {
                                "待保存模型".to_string()
                            } else if priced_count == total_saved {
                                format!("计费 {priced_count}/{total_saved}")
                            } else if priced_count > 0 {
                                format!("计费 {priced_count}/{total_saved}")
                            } else {
                                "未配计费".to_string()
                            };
                            let pricing_tone = if total_saved > 0 && priced_count == total_saved {
                                TextTone::Success
                            } else {
                                TextTone::Secondary
                            };

                            let has_key = pr.has_api_key || !pr.api_key_input.is_empty();
                            let mut card_col = column![
                                row![
                                    typo::title(
                                        if pr.display_name.is_empty() {
                                            pr.id.clone()
                                        } else {
                                            pr.display_name.clone()
                                        },
                                        TitleLevel::H4,
                                        p,
                                    ),
                                    typo::inline_code(proto, p),
                                    space::horizontal(),
                                    typo::status_pill(
                                        pricing_badge,
                                        pricing_tone,
                                        p,
                                    ),
                                    typo::status_pill(
                                        if has_key { "Key 已配置" } else { "未配置 Key" },
                                        if has_key { TextTone::Success } else { TextTone::Secondary },
                                        p,
                                    ),
                                    button(
                                        text("调研计费")
                                            .size(11.0)
                                            .font(semibold_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(brand_deep),
                                    )
                                    .padding([3, 9])
                                    .style(flat_button(
                                        p.brand_soft,
                                        p.bg_tint_hover,
                                        brand_deep,
                                        999.0.into(),
                                    ))
                                    .on_press(Message::SettingsResearchPricing(Some(
                                        pr.id.clone(),
                                    ))),
                                    button(
                                        text(if is_editing { "收起" } else { "编辑" })
                                            .size(11.0)
                                            .font(semibold_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(if is_editing { brand_deep } else { ink2 }),
                                    )
                                    .padding([3, 9])
                                    .style(flat_button(
                                        if is_editing { p.brand_soft } else { p.bg_paper },
                                        p.bg_tint_hover,
                                        ink1,
                                        999.0.into(),
                                    ))
                                    .on_press(Message::SettingsEditProvider(if is_editing {
                                        None
                                    } else {
                                        Some(idx)
                                    })),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                                text(pr.url.clone())
                                    .size(11.0)
                                    .font(mono_font())
                                    .color(ink3),
                            ]
                            .spacing(7);

                            if !is_editing && !pr.models.is_empty() {
                                card_col = card_col.push(paper_scroll_x(model_chips, p));
                                // Read-only billing reference summary (populated via AI `pricing.update`)
                                if let Some(sp) = saved_provider {
                                    let mut priced_rows = column![].spacing(3);
                                    let mut shown = 0usize;
                                    for mid in &saved_models {
                                        if let Some(cost) = sp.model_costs.get(mid.as_str()) {
                                            if shown < 6 {
                                                priced_rows = priced_rows.push(
                                                    row![
                                                        text((*mid).clone())
                                                            .size(10.5)
                                                            .font(mono_font())
                                                            .color(ink2),
                                                        space::horizontal(),
                                                        text(cost.compact_rate_summary())
                                                            .size(10.5)
                                                            .font(mono_font())
                                                            .shaping(text::Shaping::Advanced)
                                                            .color(ink3),
                                                    ]
                                                    .spacing(8)
                                                    .align_y(Alignment::Center),
                                                );
                                            }
                                            shown += 1;
                                        }
                                    }
                                    if shown > 0 {
                                        if shown > 6 {
                                            priced_rows = priced_rows.push(
                                                text(format!("另有 {} 个模型已配置计费参考", shown - 6))
                                                    .size(10.0)
                                                    .shaping(text::Shaping::Advanced)
                                                    .color(ink3),
                                            );
                                        }
                                        card_col = card_col.push(
                                            container(
                                                column![
                                                    text("计费参考（AI 调研自动应用）")
                                                        .size(10.5)
                                                        .font(semibold_font())
                                                        .shaping(text::Shaping::Advanced)
                                                        .color(ink2),
                                                    priced_rows,
                                                ]
                                                .spacing(4),
                                            )
                                            .padding(Padding::from([7, 10]))
                                            .width(Length::Fill)
                                            .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                                        );
                                    } else if total_saved > 0 {
                                        card_col = card_col.push(
                                            text("暂无计费参考 · 点击右上角「调研计费」让 AI 自动统计价格并写入应用")
                                                .size(10.5)
                                                .shaping(text::Shaping::Advanced)
                                                .color(ink3),
                                        );
                                    }
                                }
                            }

                            if is_editing {
                                let proto_pill = |label: &'static str, code: &'static str| {
                                    let active = pr.api_type == code;
                                    button(
                                        text(label)
                                            .size(11.0)
                                            .font(if active { bold_font() } else { semibold_font() })
                                            .shaping(text::Shaping::Advanced)
                                            .color(if active { brand_deep } else { ink3 }),
                                    )
                                    .padding([4, 9])
                                    .style(flat_button(
                                        if active { p.brand_soft } else { p.bg_paper },
                                        p.bg_tint_hover,
                                        ink1,
                                        999.0.into(),
                                    ))
                                    .on_press(Message::SettingsProviderField(
                                        idx,
                                        ProviderField::ApiType,
                                        code.into(),
                                    ))
                                };

                                card_col = card_col.push(
                                    container(
                                        column![
                                            row![
                                                column![
                                                    typo::field_label("显示名称", p),
                                                    container(
                                                        text_input("例如：OpenAI / DeepSeek", &pr.display_name)
                                                            .on_input(move |v| Message::SettingsProviderField(idx, ProviderField::DisplayName, v))
                                                            .size(12.0)
                                                            .padding([6, 9])
                                                            .style(borderless_input(p)),
                                                    )
                                                    .width(Length::Fill)
                                                    .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                                ]
                                                .spacing(4)
                                                .width(Length::Fill),
                                                column![
                                                    typo::field_label("提供商 ID", p),
                                                    container(
                                                        text_input("provider_id", &pr.id)
                                                            .on_input(move |v| Message::SettingsProviderField(idx, ProviderField::Id, v))
                                                            .size(12.0)
                                                            .font(mono_font())
                                                            .padding([6, 9])
                                                            .style(borderless_input(p)),
                                                    )
                                                    .width(Length::Fill)
                                                    .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                                ]
                                                .spacing(4)
                                                .width(Length::Fill),
                                            ]
                                            .spacing(8),
                                            row![
                                                typo::field_label("接口协议", p),
                                                proto_pill("OpenAI Chat", "openai-completions"),
                                                proto_pill("OpenAI Responses", "openai-responses"),
                                                proto_pill("Anthropic Messages", "anthropic-messages"),
                                            ]
                                            .spacing(6)
                                            .align_y(Alignment::Center),
                                            column![
                                                typo::field_label("Base URL", p),
                                                container(
                                                    text_input("https://api.openai.com/v1", &pr.url)
                                                        .on_input(move |v| Message::SettingsProviderField(idx, ProviderField::Url, v))
                                                        .size(12.0)
                                                        .font(mono_font())
                                                        .padding([6, 9])
                                                        .style(borderless_input(p)),
                                                )
                                                .width(Length::Fill)
                                                .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                            ]
                                            .spacing(4),
                                            column![
                                                typo::field_label(
                                                    if pr.has_api_key {
                                                        "API Key（已配置，留空保持原 Key 不变）"
                                                    } else {
                                                        "API Key"
                                                    },
                                                    p,
                                                ),
                                                container(
                                                    text_input("sk-...", &pr.api_key_input)
                                                        .on_input(move |v| Message::SettingsProviderField(idx, ProviderField::ApiKey, v))
                                                        .secure(true)
                                                        .size(12.0)
                                                        .font(mono_font())
                                                        .padding([6, 9])
                                                        .style(borderless_input(p)),
                                                )
                                                .width(Length::Fill)
                                                .style(move |_| flat_surface(p.bg_paper, 9.0.into())),
                                            ]
                                            .spacing(4),
                                            super::settings_model_directory::model_directory(
                                                pr,
                                                idx,
                                                (pr.id == fs.orchestrator_provider)
                                                    .then_some(fs.orchestrator_model.as_str()),
                                                app.settings_draft.saving,
                                                p,
                                            ),
                                            row![
                                                space::horizontal(),
                                                button(
                                                    text("删除此提供商")
                                                        .size(11.5)
                                                        .font(semibold_font())
                                                        .shaping(text::Shaping::Advanced)
                                                        .color(coral),
                                                )
                                                .padding([5, 11])
                                                .style(flat_button(p.coral_soft, p.bg_tint_hover, coral, 999.0.into()))
                                                .on_press(Message::SettingsDeleteProvider(idx)),
                                            ],
                                        ]
                                        .spacing(8),
                                    )
                                    .width(Length::Fill)
                                    .padding(Padding::from([10, 12]))
                                    .style(move |_| flat_surface(p.bg_tint_panel, 12.0.into())),
                                );
                            }

                            mcol = mcol.push(
                                container(card_col)
                                    .padding(Padding::from([12, 14]))
                                    .width(Length::Fill)
                                    .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
                            );
                        }
                    } else {
                        mcol = mcol.push(
                            text("正在读取模型与提供商配置…")
                                .size(12.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        );
                    }
                    paper_scroll(mcol, p).height(Length::Fill).into()
                }
                // G05 (T20) · Editable Special Models (`专用模型`)
                SettingsTab::SpecialModels => {
                    super::settings_special_models::view_special_models_tab(app, p)
                }
                SettingsTab::Usage => {
                    super::usage_view::view_usage_stats_tab(app, p)
                }
                // T20 · Plugins Status (`插件状态`)
                SettingsTab::PluginsAndMcp => {
                    let mut pcol = column![
                        row![
                            column![
                                typo::title("插件状态", TitleLevel::H2, p),
                                typo::secondary("查看已安装的技能包、MCP 服务连接与内置运行时插件状态。", p),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                            leaf_primary_btn(
                                "打开插件工作台 →",
                                p,
                                Message::SelectDock(ActiveDock::Plugins),
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(12);

                    if let Some(inv) = &app.plugins_inventory {
                        pcol = pcol.push(
                            row![
                                stat_pill("技能包", inv.packages.len(), p),
                                stat_pill("MCP 服务", inv.mcp_servers.len(), p),
                                stat_pill("运行时插件", inv.plugins.len(), p),
                            ]
                            .spacing(10),
                        );

                        if !inv.mcp_servers.is_empty() {
                            pcol = pcol.push(typo::field_label("MCP 服务", p));
                            for m in &inv.mcp_servers {
                                pcol = pcol.push(
                                    container(
                                        row![
                                            leaf_dot(7.0, status_color(&m.status, p)),
                                            text(format!("{} · {}", m.name, m.transport))
                                                .size(12.0)
                                                .font(semibold_font())
                                                .color(ink1)
                                                .width(Length::Fill),
                                            text(format!("{} tools", m.tool_count))
                                                .size(11.0)
                                                .font(mono_font())
                                                .color(ink3),
                                            text(m.status.clone())
                                                .size(11.0)
                                                .color(brand_deep),
                                        ]
                                        .spacing(8)
                                        .align_y(Alignment::Center),
                                    )
                                    .padding(Padding::from([9, 12]))
                                    .width(Length::Fill)
                                    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
                                );
                            }
                        }
                    } else {
                        pcol = pcol.push(
                            text("正在加载插件与 MCP 清单…")
                                .size(12.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        );
                    }
                    paper_scroll(pcol, p).height(Length::Fill).into()
                }
                SettingsTab::Diagnostics => {
                    super::diagnostics_view::view_memory_diagnostics_tab(app, p)
                }
            };

            let mut right_col = column![
                row![
                    space::horizontal(),
                    button(
                        container(ui_icon(UiIcon::Close, 15.0, ink2))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_x(Alignment::Center)
                            .align_y(Alignment::Center),
                    )
                    .width(Length::Fixed(28.0))
                    .height(Length::Fixed(28.0))
                    .padding(0)
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_solid,
                        ink1,
                        8.0.into(),
                    ))
                    .on_press(Message::CloseModal),
                ],
                right_content,
            ]
            .spacing(8)
            .height(Length::Fill);

            if app.settings_draft.dirty {
                right_col = right_col.push(
                    container(
                        row![
                            leaf_dot(7.0, brand),
                            text("有未保存的设置更改")
                                .size(12.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                            space::horizontal(),
                            button(
                                text("放弃修改")
                                    .size(12.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink2),
                            )
                            .padding([6, 12])
                            .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, 999.0.into()))
                            .on_press(Message::SettingsDiscard),
                            leaf_primary_btn(
                                if app.settings_draft.saving {
                                    "保存中…"
                                } else {
                                    "保存设置"
                                },
                                p,
                                Message::SettingsSave,
                            ),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([9, 14]))
                    .style(move |_| flat_surface(p.brand_mist, 14.0.into())),
                );
            } else if matches!(
                app.settings_tab,
                SettingsTab::Models | SettingsTab::SpecialModels
            ) && app.full_settings.is_some()
            {
                right_col = right_col.push(
                    container(
                        row![
                            text("✓ 当前配置已是最新；修改任意选项后可在此保存生效")
                                .size(11.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                            space::horizontal(),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([8, 14]))
                    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
                );
            }

            let right_pane = container(right_col)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding::from([14, 22]));

            container(
                row![nav_rail, right_pane]
                    .spacing(0)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .max_width(1120.0)
            .max_height(780.0)
            .clip(true)
            .style(move |_| flat_surface(p.bg_paper, SETTINGS_MODAL_RADIUS.into()))
            .into()
}

fn paper_swatch_card<'a>(
    label: &'static str,
    hex: &'static str,
    paper_c: Color,
    tint_c: Color,
    target: PaperTone,
    current: PaperTone,
    p: Palette,
) -> Element<'a, Message> {
    let active = target == current;
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);

    // Visual miniature paper preview chip (zero border, tonal contrast)
    let preview = container(
        column![
            container(space())
                .width(Length::Fill)
                .height(Length::Fixed(10.0))
                .style(move |_| flat_surface(tint_c, 4.0.into())),
            row![
                container(space())
                    .width(Length::Fixed(18.0))
                    .height(Length::Fixed(6.0))
                    .style(move |_| flat_surface(brand, 999.0.into())),
                container(space())
                    .width(Length::Fill)
                    .height(Length::Fixed(6.0))
                    .style(move |_| flat_surface(tint_c, 999.0.into())),
            ]
            .spacing(5),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .height(Length::Fixed(42.0))
    .padding(8)
    .style(move |_| flat_surface(paper_c, 10.0.into()));

    let mut title_row = row![
        text(label)
            .size(12.5)
            .font(if active { bold_font() } else { semibold_font() })
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        space::horizontal(),
    ]
    .align_y(Alignment::Center);

    if active {
        title_row = title_row.push(ui_icon(UiIcon::Check, 13.5, brand));
    }

    button(
        column![
            preview,
            title_row,
            text(hex).size(10.5).font(mono_font()).color(ink3),
        ]
        .spacing(6)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(10)
    .style(flat_button(
        if active { p.brand_soft } else { p.bg_tint_solid },
        p.bg_tint_hover,
        ink1,
        14.0.into(),
    ))
    .on_press(Message::SetTone(target))
    .into()
}

pub(super) fn stat_pill<'a>(label: &'static str, count: usize, p: Palette) -> Element<'a, Message> {
    container(
        column![
            typo::title(count.to_string(), TitleLevel::H2, p),
            typo::caption(label, p),
        ]
        .spacing(2),
    )
    .width(Length::Fill)
    .padding(Padding::from([10, 14]))
    .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
    .into()
}


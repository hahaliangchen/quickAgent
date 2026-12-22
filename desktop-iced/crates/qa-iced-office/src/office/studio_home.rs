//! Unified per-application "Recent Files & Create New" start screen for every Office/Creative Studio.
//! Follows QuickAgent's pure-paper aesthetic: borderless soft-shadow cards, airy typography,
//! per-app template shortcuts, and inline two-step file deletion so users can manage files directly.

use crate::icons::{UiIcon, material_file_icon, material_studio_icon, ui_icon};
use crate::kernel::OfficeRecentDoc;
use crate::state::{AppRuntime, Message};
use crate::theme::{
    Palette, borderless_input, capsule_cut_radius, flat_button, flat_surface, ghost_button,
    leaf_stamp_radius, paper_scroll, rgba,
};
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, leaf_primary_btn, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use super::studio_back_button;

struct QuickCreateCard {
    template_key: &'static str,
    title: &'static str,
    desc: &'static str,
    badge: &'static str,
    primary: bool,
}

struct StudioHomeMeta {
    title: &'static str,
    subtitle: &'static str,
    formats: &'static str,
    primary_cta: &'static str,
    primary_template: &'static str,
    cards: &'static [QuickCreateCard],
}

fn meta_for_slot(slot_id: &str) -> StudioHomeMeta {
    match slot_id {
        "word" => StudioHomeMeta {
            title: "Word 文档",
            subtitle: "A4 连续排版编辑、大纲导航与无损样式处理",
            formats: ".docx",
            primary_cta: "＋ 新建空白文档",
            primary_template: "blank",
            cards: &[
                QuickCreateCard {
                    template_key: "blank",
                    title: "空白文档",
                    desc: "标准 A4 排版纸面，即刻开始撰写",
                    badge: ".docx",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "tech_spec",
                    title: "技术方案模板",
                    desc: "内置目标、架构、里程碑与评审表格结构",
                    badge: "模板",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "meeting",
                    title: "会议纪要模板",
                    desc: "议程、决议结论与行动项追踪清单",
                    badge: "模板",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "pick_local",
                    title: "打开本地文件",
                    desc: "从电脑选择任意 .docx 文档进入编辑",
                    badge: "导入",
                    primary: false,
                },
            ],
        },
        "excel" => StudioHomeMeta {
            title: "Excel 表格",
            subtitle: "多工作表网格、公式实时求值与数据透视导出",
            formats: ".xlsx / .csv",
            primary_cta: "＋ 新建空白表格",
            primary_template: "blank",
            cards: &[
                QuickCreateCard {
                    template_key: "blank",
                    title: "空白工作簿",
                    desc: "干净多工作表网格，支持常用 Excel 公式",
                    badge: ".xlsx",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "revenue",
                    title: "营收与预算报表",
                    desc: "内置季度汇总、同比计算与财务格式",
                    badge: "模板",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "tracker",
                    title: "项目进度跟踪表",
                    desc: "负责人、状态、优先级与完成率统计",
                    badge: "模板",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "pick_local",
                    title: "打开本地表格",
                    desc: "打开电脑上的 .xlsx 或 .csv 数据文件",
                    badge: "导入",
                    primary: false,
                },
            ],
        },
        "ppt" => StudioHomeMeta {
            title: "PPT 演示文稿",
            subtitle: "16:9 矢量幻灯片排版、演讲备注与全窗放映",
            formats: ".pptx",
            primary_cta: "＋ 新建空白演示",
            primary_template: "blank",
            cards: &[
                QuickCreateCard {
                    template_key: "blank",
                    title: "空白演示文稿",
                    desc: "16:9 高清宽屏画布，从零构思每一页",
                    badge: "16:9",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "quarterly",
                    title: "季度复盘汇报",
                    desc: "含核心指标、进展亮点与下季规划版式",
                    badge: "模板",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "launch",
                    title: "产品发布演示",
                    desc: "封面、痛点对比、核心能力与路线图页面",
                    badge: "模板",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "pick_local",
                    title: "打开本地 PPT",
                    desc: "导入已有 .pptx 文件继续排版或放映",
                    badge: "导入",
                    primary: false,
                },
            ],
        },
        "pdf" => StudioHomeMeta {
            title: "PDF 阅读与批注",
            subtitle: "高清分页阅读、目录缩略图、矢量批注与合并拆分",
            formats: ".pdf",
            primary_cta: "打开本地 PDF",
            primary_template: "pick_local",
            cards: &[
                QuickCreateCard {
                    template_key: "pick_local",
                    title: "打开本地 PDF",
                    desc: "从电脑选择任意 PDF 文档阅读与批注",
                    badge: ".pdf",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "enter",
                    title: "进入 PDF 工作台",
                    desc: "打开阅读器并浏览工作区内的全部 PDF",
                    badge: "工作台",
                    primary: false,
                },
            ],
        },
        "markdown" => StudioHomeMeta {
            title: "Markdown 文档",
            subtitle: "分屏实时预览、标题大纲、代码高亮与双栏撰写",
            formats: ".md",
            primary_cta: "＋ 新建 Markdown",
            primary_template: "blank",
            cards: &[
                QuickCreateCard {
                    template_key: "blank",
                    title: "新建空白笔记",
                    desc: "纯粹分屏写作空间，支持代码与数学公式",
                    badge: ".md",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "pick_local",
                    title: "打开本地文档",
                    desc: "从本地磁盘打开任意 .md / .markdown 文件",
                    badge: "导入",
                    primary: false,
                },
            ],
        },
        "database" => StudioHomeMeta {
            title: "数据库工作台",
            subtitle: "数据表浏览、SQL 查询编辑、结构 DDL 与结果导出",
            formats: ".db / SQL",
            primary_cta: "进入数据库工作台",
            primary_template: "enter",
            cards: &[
                QuickCreateCard {
                    template_key: "enter",
                    title: "连接管理与 SQL 控制台",
                    desc: "支持 SQLite、MySQL、PostgreSQL 表结构与查询",
                    badge: "SQL",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "pick_local",
                    title: "打开本地 SQLite 库",
                    desc: "直接打开 .db / .sqlite 数据库文件",
                    badge: ".db",
                    primary: false,
                },
            ],
        },
        "design" => StudioHomeMeta {
            title: "矢量绘图与 UI 设计",
            subtitle: "贝塞尔钢笔、分层位图画笔、精准抠图与 SVG/PNG 导出",
            formats: ".svg / .qdesign",
            primary_cta: "＋ 新建画布",
            primary_template: "blank_1080",
            cards: &[
                QuickCreateCard {
                    template_key: "blank_1080",
                    title: "方形画布",
                    desc: "1080 × 1080 · 适合插画、头像、社媒配图",
                    badge: "1:1",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "widescreen",
                    title: "宽屏画布",
                    desc: "1920 × 1080 · 适合海报横幅与桌面界面稿",
                    badge: "16:9",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "blank_512",
                    title: "图标画布",
                    desc: "512 × 512 · 适合矢量 SVG 徽标与精细图标",
                    badge: "SVG",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "ui_card",
                    title: "UI 设计模板",
                    desc: "预置矢量卡片示例，快速体验图层与组件",
                    badge: "模板",
                    primary: false,
                },
            ],
        },
        "medical" => StudioHomeMeta {
            title: "医学工作台",
            subtitle: "纯 Rust DICOM 16-bit HU 阅片、MPR/MIP/3D 容积与毫米测距",
            formats: ".dcm / .zip",
            primary_cta: "进入阅片工作台",
            primary_template: "enter",
            cards: &[
                QuickCreateCard {
                    template_key: "demo",
                    title: "载入示例胸部 CT",
                    desc: "一键体验多窗位、十字线 MPR 与 3D 容积重建",
                    badge: "示例",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "pick_folder",
                    title: "打开 DICOM 目录",
                    desc: "自动扫描医院影像文件夹中的全套序列切片",
                    badge: "文件夹",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "pick_file",
                    title: "打开 .dcm / .zip",
                    desc: "直接解析单个切片或整包压缩 CT/MRI 归档",
                    badge: "压缩包",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "enter",
                    title: "进入当前阅片",
                    desc: "打开医学阅片界面继续当前序列分析",
                    badge: "工作台",
                    primary: false,
                },
            ],
        },
        "nes" => StudioHomeMeta {
            title: "复古游戏机",
            subtitle: "纯 Rust 60 FPS 双核主机（FC 红白机 + GBA 掌机）· 本地持久存档与手机 2P 联机",
            formats: ".nes / .gba / .zip",
            primary_cta: "启动演示卡带",
            primary_template: "demo",
            cards: &[
                QuickCreateCard {
                    template_key: "demo",
                    title: "自制 2P 演示卡带",
                    desc: "纯 6502 原创双人互动卡带，零外部文件即刻开玩",
                    badge: "演示",
                    primary: true,
                },
                QuickCreateCard {
                    template_key: "pick_rom",
                    title: "插入本地 FC / GBA 卡带",
                    desc: "支持 .nes / .gba / .zip 及无后缀卡带，自动识别内核启动",
                    badge: ".nes/.gba",
                    primary: false,
                },
                QuickCreateCard {
                    template_key: "enter",
                    title: "进入复古游戏主机",
                    desc: "打开游戏机主界面与本地卡带库（FC + GBA）",
                    badge: "主机",
                    primary: false,
                },
            ],
        },
        _ => StudioHomeMeta {
            title: "创作应用",
            subtitle: "快速新建或打开最近文档",
            formats: "",
            primary_cta: "打开本地文件",
            primary_template: "pick_local",
            cards: &[],
        },
    }
}

fn card_shadow(is_dark: bool, hovered: bool) -> Shadow {
    let alpha = if is_dark {
        if hovered { 0.34 } else { 0.22 }
    } else if hovered {
        0.10
    } else {
        0.055
    };
    Shadow {
        color: Color::from_rgba(0.05, 0.09, 0.14, alpha),
        offset: Vector::new(0.0, if hovered { 5.0 } else { 2.0 }),
        blur_radius: if hovered { 18.0 } else { 10.0 },
    }
}

fn collect_slot_recents(app: &AppRuntime, slot_id: &str) -> Vec<OfficeRecentDoc> {
    let mut out: Vec<OfficeRecentDoc> = app
        .office_recents
        .iter()
        .filter(|d| d.slot_id == slot_id)
        .cloned()
        .collect();

    if slot_id == "design" {
        for f in &app.design_studio.files {
            let norm = f.path.replace('\\', "/");
            let dup = out.iter().any(|d| {
                let dp = d.path.replace('\\', "/");
                dp == norm || norm.ends_with(&format!("/{dp}"))
            });
            if !dup {
                out.push(OfficeRecentDoc {
                    path: norm,
                    name: f.name.clone(),
                    slot_id: "design".into(),
                    file_url: String::new(),
                });
            }
        }
    }
    out
}

pub(super) fn view_studio_home<'a>(
    app: &'a AppRuntime,
    slot_id: &'a str,
    p: Palette,
) -> Element<'a, Message> {
    let meta = meta_for_slot(slot_id);
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let top_header = container(
        row![
            studio_back_button(p, Message::CloseStudioHome),
            container(material_studio_icon(slot_id, 24.0))
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            column![
                row![
                    typo::title(meta.title, TitleLevel::H3, p),
                    if !meta.formats.is_empty() {
                        container(
                            text(meta.formats)
                                .size(10.5)
                                .font(mono_font())
                                .color(ink3),
                        )
                        .padding([2, 7])
                        .style(move |_| flat_surface(p.bg_tint_solid, 999.0.into()))
                    } else {
                        container(space().width(0))
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                typo::caption(meta.subtitle, p),
            ]
            .spacing(2),
            space::horizontal(),
            button(
                text("打开本地文件")
                    .size(11.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([6, 13])
            .style(flat_button(
                p.bg_tint_solid,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::PickLocalOfficeFile),
            leaf_primary_btn(
                meta.primary_cta,
                p,
                Message::StudioHomeCreateNew {
                    slot_id: slot_id.to_owned(),
                    template_key: meta.primary_template.to_owned(),
                },
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(64.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 26]))
    .align_y(Alignment::Center);

    // Section 1: Quick Create / Templates (borderless pure-paper cards with soft elevation)
    let mut create_row = row![].spacing(14).width(Length::Fill);
    for card in meta.cards {
        let is_primary = card.primary;
        let card_body = column![
            row![
                text(card.title)
                    .size(14.0)
                    .font(bold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if is_primary { brand_deep } else { ink1 }),
                space::horizontal(),
                container(
                    text(card.badge)
                        .size(10.0)
                        .font(mono_font())
                        .shaping(text::Shaping::Advanced)
                        .color(if is_primary { brand_deep } else { ink3 }),
                )
                .padding([2, 7])
                .style(move |_| {
                    flat_surface(
                        if is_primary {
                            p.brand_soft
                        } else {
                            p.bg_tint_solid
                        },
                        999.0.into(),
                    )
                }),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            text(card.desc)
                .size(11.8)
                .font(ui_font())
                .line_height(1.45)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        ]
        .spacing(8)
        .width(Length::Fill);

        create_row = create_row.push(
            button(card_body)
                .width(Length::Fill)
                .height(Length::Fixed(94.0))
                .padding(Padding::from([14, 16]))
                .style(move |_, status| {
                    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(
                            if hovered {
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
                            radius: 14.0.into(),
                        },
                        shadow: card_shadow(is_dark, hovered),
                        ..button::Style::default()
                    }
                })
                .on_press(Message::StudioHomeCreateNew {
                    slot_id: slot_id.to_owned(),
                    template_key: card.template_key.to_owned(),
                }),
        );
    }
    for _ in meta.cards.len()..4 {
        create_row = create_row.push(container(space::horizontal()).width(Length::Fill));
    }

    let create_section = column![
        typo::title("新建与快捷入口", TitleLevel::H4, p),
        create_row,
    ]
    .spacing(12)
    .width(Length::Fill);

    // Section 2: Recent Files strictly scoped to this application + direct delete
    let all_slot_docs = collect_slot_recents(app, slot_id);
    let needle = app.studio_home_search.trim().to_lowercase();
    let filtered_docs: Vec<OfficeRecentDoc> = all_slot_docs
        .into_iter()
        .filter(|doc| {
            needle.is_empty()
                || doc.name.to_lowercase().contains(&needle)
                || doc.path.to_lowercase().contains(&needle)
        })
        .collect();

    let search_box = container(
        row![
            ui_icon(UiIcon::Search, 13.0, ink3),
            text_input("筛选最近文件…", &app.studio_home_search)
                .style(borderless_input(p))
                .size(12.0)
                .padding([4, 2])
                .width(Length::Fixed(210.0))
                .on_input(Message::SetStudioHomeSearch),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([3, 12])
    .style(move |_| {
        flat_surface(p.bg_paper, 999.0.into()).shadow(card_shadow(is_dark, false))
    });

    let recents_header = row![
        typo::title(format!("最近文件 ({})", filtered_docs.len()), TitleLevel::H4, p),
        space::horizontal(),
        search_box,
        button(
            text("刷新")
                .size(11.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        )
        .padding([6, 12])
        .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 999.0.into()))
        .on_press(Message::LoadOfficeRecents),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut recents_list = column![].spacing(8).width(Length::Fill);

    if filtered_docs.is_empty() {
        let empty_hint = if needle.is_empty() {
            format!("暂无最近的{}文件，点击上方卡片即可新建或打开本地文件", meta.title)
        } else {
            "没有匹配当前关键词的文件".to_owned()
        };
        recents_list = recents_list.push(
            container(
                column![
                    container(material_studio_icon(slot_id, 34.0))
                        .width(Length::Fixed(48.0))
                        .height(Length::Fixed(48.0))
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                    typo::secondary(empty_hint, p),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .padding(44)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .style(move |_| {
                flat_surface(p.bg_paper, 16.0.into()).shadow(card_shadow(is_dark, false))
            }),
        );
    } else {
        for doc in filtered_docs.into_iter().take(40) {
            let is_confirming = app.pending_delete_office_path.as_deref() == Some(doc.path.as_str());
            let doc_path_open = doc.path.clone();
            let doc_slot_open = doc.slot_id.clone();
            let doc_path_btn = doc.path.clone();
            let doc_slot_btn = doc.slot_id.clone();
            let doc_path_reveal = doc.path.clone();
            let doc_path_del = doc.path.clone();

            let icon_elem = if !doc.slot_id.is_empty() {
                material_studio_icon(&doc.slot_id, 22.0)
            } else {
                material_file_icon(&doc.name, 20.0)
            };

            let delete_controls: Element<'a, Message> = if is_confirming {
                row![
                    button(
                        text("确认删除")
                            .size(11.2)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(Color::WHITE),
                    )
                    .padding([5, 10])
                    .style(flat_button(coral, coral.scale_alpha(0.86), Color::WHITE, 8.0.into()))
                    .on_press(Message::ConfirmDeleteOfficeFile(doc_path_del)),
                    button(
                        text("取消")
                            .size(11.2)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .padding([5, 9])
                    .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 8.0.into()))
                    .on_press(Message::CancelDeleteOfficeFile),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            } else {
                button(
                    text("删除")
                        .size(11.5)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(coral.scale_alpha(0.88)),
                )
                .padding([5, 9])
                .style(flat_button(
                    Color::TRANSPARENT,
                    coral.scale_alpha(0.12),
                    coral,
                    8.0.into(),
                ))
                .on_press(Message::RequestDeleteOfficeFile(doc_path_del))
                .into()
            };

            let row_card = container(
                row![
                    button(
                        row![
                            container(icon_elem)
                                .width(Length::Fixed(36.0))
                                .height(Length::Fixed(36.0))
                                .align_x(Alignment::Center)
                                .align_y(Alignment::Center)
                                .style(move |_| flat_surface(p.bg_tint_solid, leaf_stamp_radius())),
                            column![
                                container(
                                    text(truncate_display_units(&doc.name, 56))
                                        .size(13.2)
                                        .font(semibold_font())
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink1),
                                )
                                .width(Length::Fill)
                                .clip(true),
                                container(
                                    text(truncate_display_units(&doc.path, 96))
                                        .size(11.0)
                                        .font(mono_font())
                                        .wrapping(text::Wrapping::None)
                                        .color(ink3),
                                )
                                .width(Length::Fill)
                                .clip(true),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(ghost_button(ink1, brand_deep))
                    .on_press(Message::OpenOfficeInWebEditor {
                        path: doc_path_open,
                        slot_id: doc_slot_open,
                    }),
                    button(
                        text("打开")
                            .size(11.5)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    )
                    .padding([5, 11])
                    .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 8.0.into()))
                    .on_press(Message::OpenOfficeInWebEditor {
                        path: doc_path_btn,
                        slot_id: doc_slot_btn,
                    }),
                    button(
                        text("目录")
                            .size(11.5)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([5, 9])
                    .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 8.0.into()))
                    .on_press(Message::RevealOfficeFolder(doc_path_reveal)),
                    delete_controls,
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([10, 14]))
            .width(Length::Fill)
            .style(move |_| {
                flat_surface(p.bg_paper, 12.0.into()).shadow(card_shadow(is_dark, false))
            });

            recents_list = recents_list.push(row_card);
        }
    }

    let recents_section = column![recents_header, recents_list]
        .spacing(12)
        .width(Length::Fill);

    column![
        top_header,
        paper_scroll(
            column![create_section, recents_section]
                .spacing(26)
                .padding(Padding {
                    top: 10.0,
                    right: 26.0,
                    bottom: 32.0,
                    left: 26.0,
                })
                .width(Length::Fill),
            p,
        )
        .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

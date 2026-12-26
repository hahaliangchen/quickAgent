//! Pure-Paper Office & Creative Studio Hub — clean 3-column grid of studio apps.
//! Clicking any app enters its dedicated "Recent Files & Create New" start screen (`studio_home`).

use crate::icons::{DockIcon, dock_icon, material_studio_icon};
use crate::state::{ActiveDock, AppRuntime, Message};
use crate::theme::{Palette, capsule_cut_radius, flat_button, paper_scroll, rgba};
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

struct HubModuleSpec {
    slot_id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    formats: &'static str,
}

const HUB_MODULES: [HubModuleSpec; 11] = [
    HubModuleSpec {
        slot_id: "word",
        title: "Word 文档",
        subtitle: "A4 连续排版编辑、大纲导航、样式与表格无损处理",
        formats: ".docx",
    },
    HubModuleSpec {
        slot_id: "excel",
        title: "Excel 表格",
        subtitle: "多工作表网格、公式实时求值、排序筛选与无损导出",
        formats: ".xlsx",
    },
    HubModuleSpec {
        slot_id: "ppt",
        title: "PPT 演示文稿",
        subtitle: "16:9 矢量画布排版、演讲备注、全窗放映与无损导出",
        formats: ".pptx",
    },
    HubModuleSpec {
        slot_id: "pdf",
        title: "PDF 阅读与批注",
        subtitle: "高清分页阅读、目录缩略图、矢量批注、检索与合并拆分",
        formats: ".pdf",
    },
    HubModuleSpec {
        slot_id: "markdown",
        title: "Markdown 文档",
        subtitle: "分屏实时预览、标题大纲、代码高亮与表格任务",
        formats: ".md",
    },
    HubModuleSpec {
        slot_id: "database",
        title: "数据库工作台",
        subtitle: "数据表浏览、SQL 查询编辑、结构 DDL 与结果导出",
        formats: ".db / SQL",
    },
    HubModuleSpec {
        slot_id: "design",
        title: "矢量绘图与 UI 设计",
        subtitle: "贝塞尔钢笔与 SVG 矢量、UI 画板对齐、分块位图画笔与 PNG 导出",
        formats: ".svg / .qdesign",
    },
    HubModuleSpec {
        slot_id: "medical",
        title: "医学工作台",
        subtitle: "纯 Rust DICOM 16-bit HU 阅片、MPR/MIP/3D 容积、毫米测距与隐私脱敏",
        formats: ".dcm / DICOM",
    },
    HubModuleSpec {
        slot_id: "nes",
        title: "复古游戏机",
        subtitle: "纯 Rust 60 FPS 双核主机（FC 红白机 + GBA 掌机）、全游戏持久存档与手机 2P 联机",
        formats: ".nes / .gba / .zip",
    },
    HubModuleSpec {
        slot_id: "studio3d",
        title: "建模工厂",
        subtitle: "纯 Rust WGPU 4×MSAA 实时 PBR 建模与光影引擎、三维拖拽、场景大纲与 glTF / OBJ 资产互通",
        formats: ".glb / .obj",
    },
    HubModuleSpec {
        slot_id: "soulsmod",
        title: "魂游 Mod 工坊",
        subtitle: "纯 Rust regulation.bin 解密合并、5 万行 HKS 内存槽位与动作信号体检、容器整合与 ModEngine2 出包",
        formats: ".bin / .hks / .dcx",
    },
];

fn render_module_card<'a>(
    app: &'a AppRuntime,
    spec: &'static HubModuleSpec,
    p: Palette,
) -> Element<'a, Message> {
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let recent_count = app
        .office_recents
        .iter()
        .filter(|d| d.slot_id == spec.slot_id)
        .count();

    let running_detail = app.running_office_summary(spec.slot_id);
    let is_running = running_detail.is_some();

    let count_badge: Element<'a, Message> = if let Some(detail) = running_detail {
        container(
            text(format!("● 运行中 · {detail}"))
                .size(10.6)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        )
        .padding([2, 8])
        .style(move |_| crate::theme::flat_surface(p.brand_soft, 999.0.into()))
        .into()
    } else if spec.slot_id == "nes" {
        text("点击直接进入游戏主机")
            .size(10.8)
            .font(ui_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(brand_deep.scale_alpha(0.85))
            .into()
    } else if spec.slot_id == "studio3d" {
        text("点击直接进入建模工厂")
            .size(10.8)
            .font(ui_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(brand_deep.scale_alpha(0.85))
            .into()
    } else if spec.slot_id == "soulsmod" {
        text("点击直接进入 Mod 工坊")
            .size(10.8)
            .font(ui_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(brand_deep.scale_alpha(0.85))
            .into()
    } else if recent_count > 0 {
        text(format!("{recent_count} 个最近文件"))
            .size(10.8)
            .font(ui_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(brand_deep.scale_alpha(0.85))
            .into()
    } else {
        text("最近文件 · 新建")
            .size(10.8)
            .font(ui_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink3)
            .into()
    };

    let title_row = row![
        text(spec.title)
            .size(15.5)
            .font(bold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        space::horizontal(),
        text(spec.formats)
            .size(10.8)
            .font(mono_font())
            .wrapping(text::Wrapping::None)
            .color(ink3.scale_alpha(0.85)),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let desc = text(spec.subtitle)
        .size(12.2)
        .font(ui_font())
        .line_height(1.48)
        .shaping(text::Shaping::Advanced)
        .color(ink2);

    let footer_row = row![count_badge]
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let content = row![
        container(material_studio_icon(spec.slot_id, 34.0))
            .width(Length::Fixed(44.0))
            .height(Length::Fixed(44.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        column![title_row, desc, space::vertical(), footer_row]
            .spacing(6)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .spacing(14)
    .align_y(Alignment::Start)
    .width(Length::Fill)
    .height(Length::Fill);

    button(content)
        .width(Length::Fill)
        .height(Length::Fixed(118.0))
        .padding(Padding::from([16, 18]))
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let shadow_alpha = if is_dark {
                if hovered { 0.34 } else { 0.22 }
            } else if hovered {
                0.10
            } else {
                0.055
            };
            button::Style {
                background: Some(if hovered { p.brand_mist } else { p.bg_paper }.into()),
                text_color: ink1,
                border: Border {
                    color: if is_running {
                        rgba(p.brand).scale_alpha(0.45)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if is_running { 1.2 } else { 0.0 },
                    radius: 16.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.05, 0.09, 0.14, shadow_alpha),
                    offset: Vector::new(0.0, if hovered { 5.0 } else { 2.0 }),
                    blur_radius: if hovered { 18.0 } else { 10.0 },
                },
                ..button::Style::default()
            }
        })
        .on_press(Message::OpenStudioHome(spec.slot_id.to_owned()))
        .into()
}

pub fn view_office_hub<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    if let Some(slot_id) = app.studio_home_slot.as_deref() {
        return super::studio_home::view_studio_home(app, slot_id, p);
    }

    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    let top_header = container(
        row![
            dock_icon(DockIcon::Office, 19.0, brand),
            typo::title("Office 创作台", TitleLevel::H3, p),
            typo::caption("选择创作软件进入专属最近文件与新建首页", p),
            space::horizontal(),
            button(
                text("+ 打开本地文档")
                    .size(11.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([6, 14])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::PickLocalOfficeFile),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(60.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 26]))
    .align_y(Alignment::Center);

    let running_apps = app.running_office_apps();
    let mut grid = column![].spacing(18).width(Length::Fill);

    if !running_apps.is_empty() {
        let mut running_row = row![
            text("正在运行")
                .size(11.5)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        for (dock, slot_id, title, detail) in running_apps {
            let chip_label = format!("{title} · {detail}");
            running_row = running_row.push(
                button(
                    row![
                        material_studio_icon(slot_id, 16.0),
                        text(chip_label)
                            .size(11.5)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 11])
                .style(flat_button(
                    p.brand_soft,
                    p.bg_tint_hover,
                    brand_deep,
                    capsule_cut_radius(),
                ))
                .on_press(Message::SelectDock(dock)),
            );
        }

        grid = grid.push(
            container(running_row)
                .width(Length::Fill)
                .padding(Padding::from([9, 14]))
                .style(move |_| crate::theme::flat_surface(p.bg_paper, 12.0.into())),
        );
    }

    // Strictly 3 spacious pure-paper cards per row; pad trailing row for crisp alignment.
    for chunk in HUB_MODULES.chunks(3) {
        let mut r = row![].spacing(18).width(Length::Fill);
        for spec in chunk {
            r = r.push(render_module_card(app, spec, p));
        }
        for _ in chunk.len()..3 {
            r = r.push(container(space::horizontal()).width(Length::Fill));
        }
        grid = grid.push(r);
    }

    let _ = ActiveDock::Office;
    column![
        top_header,
        paper_scroll(
            container(grid)
                .padding(Padding {
                    top: 12.0,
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

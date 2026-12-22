//! Embedded Pro Vector + UI + Krita-Style Tiled-Raster Design Studio (`.svg` / `.qdesign`).

mod brushes;
mod canvas;
mod canvas_draw;
mod canvas_hit;
mod coach_bar;
mod color_picker;
mod handoff_code;
mod handoff_panel;
mod inspector;
mod layers;
mod proto_draw;
mod ref_panel;
mod region_panel;
mod step_bar;
pub(crate) mod svg_code;
mod tool_icons;

use crate::icons::material_file_icon;
use crate::state::{
    ActiveDock, AppRuntime, DesignAlign, DesignInspectorTab, DesignMessage, DesignPosterMsg,
    DesignTool, DesignWorkspaceMode, Message, RegionFillStyleKind,
};
use crate::theme::{Palette, flat_button, flat_surface, rgba};
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use canvas::DesignCanvas;
use iced::widget::{
    button, canvas as canvas_widget, column, container, row, slider, space, stack, text, tooltip,
};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use rust_design::{BrushPresetId, DesignTemplate, NodeKind};
use tool_icons::{StudioChromeIcon, chrome_icon, design_tool_icon};

fn top_btn<'a>(label: &'a str, accent: bool, p: Palette, msg: Message) -> Element<'a, Message> {
    let bg = if accent { p.brand_soft } else { p.bg_tint_solid };
    let fg = if accent { rgba(p.brand_deep) } else { rgba(p.ink_1) };
    button(
        text(label)
            .size(11.5)
            .font(if accent { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([5, 9])
    .style(flat_button(bg, p.bg_tint_hover, rgba(p.ink_1), 7.0.into()))
    .on_press(msg)
    .into()
}

fn icon_btn<'a>(
    icon: StudioChromeIcon,
    tip: &'static str,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let bg = if active { p.brand_soft } else { Color::TRANSPARENT };
    let fg = if active { rgba(p.brand_deep) } else { rgba(p.ink_2) };
    let ink1 = rgba(p.ink_1);
    tooltip(
        button(
            container(chrome_icon(icon, 15.0, fg))
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(26.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(flat_button(bg, p.bg_tint_hover, ink1, 6.0.into()))
        .on_press(msg),
        container(
            text(tip)
                .size(11.0)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        )
        .padding([4, 8])
        .style(move |_| {
            flat_surface(p.bg_paper, 6.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.35),
                width: 1.0,
                radius: 6.0.into(),
            })
        }),
        tooltip::Position::Bottom,
    )
    .into()
}

fn compact_slider<'a>(
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    width: f32,
    p: Palette,
    on_change: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    let brand = rgba(p.brand);
    let rail_bg = rgba(p.ink_4).scale_alpha(0.35);
    slider(range, value, on_change)
        .step(step)
        .width(Length::Fixed(width))
        .height(14.0)
        .style(move |_, _| slider::Style {
            rail: slider::Rail {
                backgrounds: (brand.into(), rail_bg.into()),
                width: 3.5,
                border: Border {
                    radius: 2.0.into(),
                    ..Border::default()
                },
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius: 5.5 },
                background: Color::WHITE.into(),
                border_width: 1.6,
                border_color: brand,
            },
        })
        .into()
}

fn tool_hint(tool: DesignTool, pen_len: usize, brush_label: &str) -> String {
    match tool {
        DesignTool::Select => "选择 (V)：框选/Shift+点击多选 · Shift 等比缩放/正交移动 · Alt 中心缩放/克隆 · 空格抓手 · 方向键微调".into(),
        DesignTool::DirectSelect => "锚点 (A)：双击折角切换尖角↔圆滑曲线 · 拖线段中段直接拽弯 · Alt+拖方块拉手柄 · Del 删点".into(),
        DesignTool::Crop => "裁剪 (C)：拖拽裁剪框边缘调整（Shift 等比），按 Enter 裁剪选中图层或画板，Esc 取消".into(),
        DesignTool::MagicWand => "魔棒 (K)：点击画布按颜色容差抠选区域 · 顶部可羽化/反选/填充/清空/转图层蒙版 · Esc 取消选区".into(),
        DesignTool::Pen if pen_len > 0 => "Shift 45° · Ctrl 调点 · Alt 折角".into(),
        DesignTool::Pen => "Shift 45° · Ctrl+Enter 转选区".into(),
        DesignTool::Pencil => "铅笔 (N)：自由手绘，松手自动平滑拟合为干净 SVG 贝塞尔路径".into(),
        DesignTool::Rect => "矩形 (R)：拖拽圈定范围，选中后可点「转为路径」削角雕形状".into(),
        DesignTool::Ellipse => "椭圆 (O)：拖拽创建圆/椭圆，选中后可点「转为路径」自由调弧度".into(),
        DesignTool::Line => "直线 (L)：拖拽绘制矢量直线".into(),
        DesignTool::Text => "文字 (T)：点击画板放置可编辑排版文字".into(),
        DesignTool::Brush => format!("画笔 (B) · {brush_label}：Shift 两点直排线 · [ ] 调大小 · Alt 吸色 · 顶部可调防抖"),
        DesignTool::LassoFill => "套索 (W)：顶部可切换「套索选区」(圈定后切画笔 B 在选区内自由上色不越界) 或「直接铺调」 · Esc 取消选区".into(),
        DesignTool::Eraser => "橡皮 (E)：柔和擦除位图图层 · Shift 拉直擦除 · [ ] 调大小 · 顶部可调防抖".into(),
        DesignTool::Hand => "抓手 (H)：拖拽平移画布，滚轮缩放视口".into(),
    }
}

fn v_divider<'a>(divider_c: Color, h: f32) -> Element<'a, Message> {
    container(space::horizontal())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(h))
        .style(move |_| flat_surface(divider_c, 0.0.into()))
        .into()
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_owned()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn mode_segment<'a>(
    label: &'a str,
    with_play: bool,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let fg = if active { rgba(p.brand_deep) } else { rgba(p.ink_2) };
    let ink1 = rgba(p.ink_1);
    let bg = if active { p.bg_paper } else { Color::TRANSPARENT };
    let hover_bg = if active { p.bg_paper } else { p.bg_tint_hover };
    let mut content = row![].spacing(4).align_y(Alignment::Center);
    if with_play {
        content = content.push(chrome_icon(StudioChromeIcon::Play, 10.5, fg));
    }
    content = content.push(
        text(label)
            .size(11.2)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    );
    button(content)
        .padding([4, 11])
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered);
            let mut st = button::Style {
                background: Some(if hovered { hover_bg } else { bg }.into()),
                text_color: if hovered && !active { ink1 } else { fg },
                border: Border {
                    radius: 6.5.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            };
            if active {
                st.shadow = iced::Shadow {
                    color: Color::from_rgba8(15, 23, 42, 0.08),
                    offset: iced::Vector::new(0.0, 1.0),
                    blur_radius: 3.0,
                };
            }
            st
        })
        .on_press(msg)
        .into()
}

pub fn view_design_studio<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    if app.active_dock != ActiveDock::Design {
        return space::horizontal().into();
    }
    let st = &app.design_studio;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let divider_c = rgba(p.ink_4).scale_alpha(0.24);

    // 1. Top Studio Header — Figma / Apple Craft 3-Zone Layout (fits cleanly even with AI chat open)
    let title_str = truncate_title(&st.display_title(), 18);
    let mut title_group = row![
        material_file_icon("artwork.qdesign", 17.0),
        text(title_str)
            .size(12.8)
            .font(bold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if st.dirty {
        let dot_c = Color::from_rgb8(0xF5, 0x9E, 0x0B);
        title_group = title_group.push(
            container(space::horizontal())
                .width(Length::Fixed(6.0))
                .height(Length::Fixed(6.0))
                .style(move |_| flat_surface(dot_c, 3.0.into())),
        );
    }

    let new_tpl_btn = button(
        row![
            chrome_icon(
                StudioChromeIcon::Plus,
                12.0,
                if st.show_template_bar { brand_deep } else { ink2 },
            ),
            text("新建")
                .size(11.0)
                .font(if st.show_template_bar { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if st.show_template_bar { brand_deep } else { ink2 }),
        ]
        .spacing(3)
        .align_y(Alignment::Center),
    )
    .padding([4, 8])
    .style(flat_button(
        if st.show_template_bar { p.brand_soft } else { p.bg_tint_solid },
        p.bg_tint_hover,
        ink1,
        7.0.into(),
    ))
    .on_press(Message::Design(DesignMessage::ToggleTemplateBar));

    // Center Segmented Control (`设计` | `标注` | `演示`)
    let mode_segmented = container(
        row![
            mode_segment(
                "设计",
                false,
                st.workspace_mode == DesignWorkspaceMode::Design,
                p,
                Message::Design(DesignMessage::SetWorkspaceMode(DesignWorkspaceMode::Design)),
            ),
            mode_segment(
                "标注",
                false,
                st.workspace_mode == DesignWorkspaceMode::Inspect,
                p,
                Message::Design(DesignMessage::SetWorkspaceMode(DesignWorkspaceMode::Inspect)),
            ),
            mode_segment(
                "演示",
                true,
                st.workspace_mode == DesignWorkspaceMode::Preview,
                p,
                Message::Design(DesignMessage::SetWorkspaceMode(DesignWorkspaceMode::Preview)),
            ),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding(3)
    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into()));

    // Unified Zoom Pill (`−  72%  +`)
    let zoom_pill = container(
        row![
            button(chrome_icon(StudioChromeIcon::Minus, 11.5, ink2))
                .padding([4, 5])
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 6.0.into()))
                .on_press(Message::Design(DesignMessage::ZoomOut)),
            button(
                text(format!("{:.0}%", st.zoom * 100.0))
                    .size(10.8)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink1),
            )
            .padding([3, 4])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 5.0.into()))
            .on_press(Message::Design(DesignMessage::ZoomReset)),
            button(chrome_icon(StudioChromeIcon::Plus, 11.5, ink2))
                .padding([4, 5])
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 6.0.into()))
                .on_press(Message::Design(DesignMessage::ZoomIn)),
        ]
        .spacing(0)
        .align_y(Alignment::Center),
    )
    .padding([1, 2])
    .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into()));

    let save_btn = button(
        row![
            chrome_icon(StudioChromeIcon::Save, 13.0, if st.dirty { brand_deep } else { ink2 }),
            text("保存")
                .size(11.2)
                .font(if st.dirty { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if st.dirty { brand_deep } else { ink2 }),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([5, 9])
    .style(flat_button(
        if st.dirty { p.brand_soft } else { Color::TRANSPARENT },
        p.bg_tint_hover,
        ink1,
        8.0.into(),
    ))
    .on_press(Message::Design(DesignMessage::Save));

    let svg_dl_btn = tooltip(
        button(
            text("SVG")
                .size(11.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .color(ink2),
        )
        .padding([5, 8])
        .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 8.0.into()))
        .on_press(Message::Design(DesignMessage::ExportSvgDownload)),
        container(
            text("下载矢量 SVG")
                .size(11.0)
                .shaping(text::Shaping::Advanced)
                .color(Color::WHITE),
        )
        .padding([4, 8])
        .style(move |_| flat_surface(Color::from_rgba8(15, 23, 42, 0.92), 6.0.into())),
        tooltip::Position::Bottom,
    )
    .gap(5);

    let brand_solid = rgba(p.brand);
    let brand_hover = rgba(p.brand_deep);
    let export_png_btn = button(
        row![
            chrome_icon(StudioChromeIcon::Download, 13.0, Color::WHITE),
            text("导出 PNG")
                .size(11.2)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(Color::WHITE),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([5, 11])
    .style(flat_button(brand_solid, brand_hover, Color::WHITE, 8.0.into()))
    .on_press(Message::Design(DesignMessage::ExportPng(2.0)));

    let header = container(
        row![
            super::studio_back_button(p, Message::Design(DesignMessage::Exit)),
            v_divider(divider_c, 16.0),
            title_group,
            new_tpl_btn,
            space::horizontal(),
            mode_segmented,
            space::horizontal(),
            icon_btn(
                StudioChromeIcon::Undo,
                "撤销 (Ctrl+Z)",
                !st.undo_stack.is_empty(),
                p,
                Message::Design(DesignMessage::Undo),
            ),
            icon_btn(
                StudioChromeIcon::Redo,
                "重做 (Ctrl+Shift+Z)",
                !st.redo_stack.is_empty(),
                p,
                Message::Design(DesignMessage::Redo),
            ),
            zoom_pill,
            v_divider(divider_c, 16.0),
            save_btn,
            svg_dl_btn,
            export_png_btn,
            v_divider(divider_c, 16.0),
            icon_btn(
                StudioChromeIcon::PanelLeft,
                if st.show_left_panel { "隐藏左侧图层栏" } else { "显示左侧图层栏" },
                st.show_left_panel,
                p,
                Message::Design(DesignMessage::ToggleLeftPanel),
            ),
            icon_btn(
                StudioChromeIcon::PanelRight,
                if st.show_inspector { "隐藏右侧属性栏" } else { "显示右侧属性栏" },
                st.show_inspector,
                p,
                Message::Design(DesignMessage::ToggleInspector),
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(44.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 12]))
    .align_y(Alignment::Center)
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // Optional clean Template Picker Drawer (toggled via `+ 新建`)
    let template_bar_opt: Option<Element<'a, Message>> = if st.show_template_bar {
        Some(
            container(
                row![
                    text("新建模板")
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                    top_btn(
                        "空白画布 (512×512)",
                        false,
                        p,
                        Message::Design(DesignMessage::LoadTemplate(DesignTemplate::BlankSvg512)),
                    ),
                    top_btn(
                        "SVG 矢量徽标",
                        false,
                        p,
                        Message::Design(DesignMessage::LoadTemplate(DesignTemplate::VectorLeafIcon)),
                    ),
                    top_btn(
                        "桌面 UI 卡片",
                        false,
                        p,
                        Message::Design(DesignMessage::LoadTemplate(DesignTemplate::UiDashboardCard)),
                    ),
                    top_btn(
                        "移动端界面",
                        false,
                        p,
                        Message::Design(DesignMessage::LoadTemplate(DesignTemplate::MobileAppScreen)),
                    ),
                    top_btn(
                        "3屏蓝湖原型",
                        true,
                        p,
                        Message::Design(DesignMessage::LoadTemplate(
                            DesignTemplate::MobilePrototypeFlow,
                        )),
                    ),
                    space::horizontal(),
                    button(
                        text("收起")
                            .size(10.8)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([3, 8])
                    .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 6.0.into()))
                    .on_press(Message::Design(DesignMessage::ToggleTemplateBar)),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .height(Length::Fixed(36.0))
            .width(Length::Fill)
            .padding(Padding::from([0, 12]))
            .align_y(Alignment::Center)
            .style(move |_| flat_surface(p.bg_tint_panel, 0.0.into()))
            .into(),
        )
    } else {
        None
    };

    // 2. Context Tool Options Bar (Krita / Illustrator Top Control Strip)
    let is_brush_mode = matches!(st.tool, DesignTool::Brush | DesignTool::Eraser);
    let mut ctx_row = row![
        container(
            row![
                design_tool_icon(st.tool, 14.0, brand_deep),
                text(format!("{} ({})", st.tool.label(), st.tool.shortcut()))
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .style(move |_| flat_surface(p.brand_soft, 6.0.into())),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if st.tool == DesignTool::Crop {
        let crop_dim = st
            .crop_rect_draft
            .map(|[_, _, cw, ch]| format!("{:.0} × {:.0} px", cw, ch))
            .unwrap_or_else(|| "拖拽框选范围".to_owned());
        let target_lbl = match st.effective_selected_ids().len() {
            0 => "目标：整张画板".to_owned(),
            1 => "目标：选中图层".to_owned(),
            n => format!("目标：{n} 个选中图层"),
        };
        ctx_row = ctx_row
            .push(text(target_lbl).size(11.0).shaping(text::Shaping::Advanced).color(ink2))
            .push(text(crop_dim).size(11.0).font(mono_font()).color(ink1))
            .push(top_btn(
                "确认裁剪 (Enter)",
                true,
                p,
                Message::Design(DesignMessage::ApplyCropDraft),
            ))
            .push(top_btn(
                "取消 (Esc)",
                false,
                p,
                Message::Design(DesignMessage::CancelCropDraft),
            ));
    } else if is_brush_mode {
        // Compact preset quick bar (3 mask-focused brushes when editing a Layer Mask so Row 2 never overflows)
        let quick_presets: &[BrushPresetId] = if st.editing_layer_mask {
            &[
                BrushPresetId::InkPen,
                BrushPresetId::SoftAirbrush,
                BrushPresetId::PencilHatch,
            ]
        } else {
            &[
                BrushPresetId::InkPen,
                BrushPresetId::SoftAirbrush,
                BrushPresetId::PencilHatch,
                BrushPresetId::ImpastoMix,
                BrushPresetId::Watercolor,
                BrushPresetId::CleanWater,
                BrushPresetId::SmudgeBlender,
            ]
        };
        for &preset in quick_presets {
            let active = st.active_imported_brush_id.is_none() && st.brush.preset == preset;
            ctx_row = ctx_row.push(
                button(
                    text(preset.label())
                        .size(10.5)
                        .font(if active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if active { brand_deep } else { ink2 }),
                )
                .padding([3, 6])
                .style(flat_button(
                    if active { p.brand_soft } else { p.bg_tint_solid },
                    p.bg_tint_hover,
                    ink1,
                    6.0.into(),
                ))
                .on_press(Message::Design(DesignMessage::SelectBrushPreset(preset))),
            );
        }
        ctx_row = ctx_row.push(
            button(
                text("全部画笔")
                    .size(10.5)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([3, 7])
            .style(flat_button(p.bg_tint_solid, p.brand_soft, brand_deep, 6.0.into()))
            .on_press(Message::Design(DesignMessage::SetInspectorTab(
                DesignInspectorTab::Brushes,
            ))),
        );
        if st.editing_layer_mask {
            ctx_row = ctx_row
                .push(top_btn(
                    "蒙版编辑中 · 切换黑白(X)",
                    true,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::SwapMaskBlackWhite)),
                ))
                .push(top_btn(
                    "退出蒙版",
                    false,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::ToggleEditLayerMask)),
                ));
        }
        if st.active_selection.as_ref().is_some_and(|s| !s.is_empty()) {
            ctx_row = ctx_row.push(top_btn(
                "选区已锁定 · 取消(Esc)",
                true,
                p,
                Message::Design(DesignMessage::Poster(DesignPosterMsg::ClearSelection)),
            ));
        }
        ctx_row = ctx_row
            .push(
                text(format!("大小 {:.0}px", st.brush_radius))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .push(compact_slider(1.0..=96.0, st.brush_radius, 0.5, 68.0, p, |v| {
                Message::Design(DesignMessage::SetBrushRadius(v))
            }))
            .push(
                text(format!("流量 {:.0}%", st.brush.opacity * 100.0))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .push(compact_slider(0.05..=1.0, st.brush.opacity, 0.02, 74.0, p, |v| {
                Message::Design(DesignMessage::SetBrushOpacity(v))
            }))
            .push(
                text(format!("防抖 {:.0}%", st.brush_stabilizer * 100.0))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .push(compact_slider(0.0..=1.0, st.brush_stabilizer, 0.05, 68.0, p, |v| {
                Message::Design(DesignMessage::SetBrushStabilizer(v))
            }));
    } else if st.tool == DesignTool::MagicWand
        || (st.tool != DesignTool::LassoFill
            && st.active_selection.as_ref().is_some_and(|s| !s.is_empty()))
    {
        let has_sel = st.active_selection.as_ref().is_some_and(|s| !s.is_empty());
        ctx_row = ctx_row
            .push(
                text(format!("容差 {}", st.wand_tolerance))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .push(compact_slider(0.0..=128.0, st.wand_tolerance as f32, 2.0, 80.0, p, |v| {
                Message::Design(DesignMessage::Poster(DesignPosterMsg::SetWandTolerance(
                    v.round().clamp(0.0, 255.0) as u8,
                )))
            }))
            .push(top_btn(
                if st.wand_contiguous { "连续区域:开" } else { "全局同色" },
                st.wand_contiguous,
                p,
                Message::Design(DesignMessage::Poster(DesignPosterMsg::ToggleWandContiguous)),
            ));
        if has_sel {
            ctx_row = ctx_row
                .push(top_btn(
                    "羽化 +4px",
                    false,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::FeatherSelection(4.0))),
                ))
                .push(top_btn(
                    "反选",
                    false,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::InvertSelection)),
                ))
                .push(top_btn(
                    "填充前景色",
                    false,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::FillSelection)),
                ))
                .push(top_btn(
                    "清空选区",
                    false,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::ClearSelectionPixels)),
                ))
                .push(top_btn(
                    "转为图层蒙版",
                    true,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::SelectionToLayerMask)),
                ))
                .push(top_btn(
                    "取消选区",
                    false,
                    p,
                    Message::Design(DesignMessage::Poster(DesignPosterMsg::ClearSelection)),
                ));
        } else {
            ctx_row = ctx_row.push(
                text("点击画布任意颜色即可抠出选区，选区状态下画笔仅在选区内生效")
                    .size(10.5)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            );
        }
    } else if st.tool == DesignTool::LassoFill {
        let cfg = st.region_fill;
        let has_sel = st.active_selection.as_ref().is_some_and(|s| !s.is_empty());
        ctx_row = ctx_row
            .push(top_btn(
                "套索选区",
                st.lasso_selection_mode,
                p,
                Message::Design(DesignMessage::Poster(
                    DesignPosterMsg::SetLassoSelectionMode(true),
                )),
            ))
            .push(top_btn(
                "直接铺调",
                !st.lasso_selection_mode,
                p,
                Message::Design(DesignMessage::Poster(
                    DesignPosterMsg::SetLassoSelectionMode(false),
                )),
            ))
            .push(v_divider(divider_c, 16.0));
        if st.lasso_selection_mode {
            ctx_row = ctx_row
                .push(
                    text(format!("羽化 {:.0}px", cfg.feather_px))
                        .size(10.5)
                        .font(mono_font())
                        .color(ink2),
                )
                .push(compact_slider(0.0..=32.0, cfg.feather_px, 1.0, 62.0, p, |v| {
                    Message::Design(DesignMessage::SetRegionFillFeather(v))
                }));
            if has_sel {
                ctx_row = ctx_row
                    .push(top_btn(
                        "去画笔涂色(B)",
                        true,
                        p,
                        Message::Design(DesignMessage::SelectTool(DesignTool::Brush)),
                    ))
                    .push(top_btn(
                        "羽化 +4px",
                        false,
                        p,
                        Message::Design(DesignMessage::Poster(
                            DesignPosterMsg::FeatherSelection(4.0),
                        )),
                    ))
                    .push(top_btn(
                        "反选",
                        false,
                        p,
                        Message::Design(DesignMessage::Poster(DesignPosterMsg::InvertSelection)),
                    ))
                    .push(top_btn(
                        "填充前景色",
                        false,
                        p,
                        Message::Design(DesignMessage::Poster(DesignPosterMsg::FillSelection)),
                    ))
                    .push(top_btn(
                        "转为图层蒙版",
                        false,
                        p,
                        Message::Design(DesignMessage::Poster(
                            DesignPosterMsg::SelectionToLayerMask,
                        )),
                    ))
                    .push(top_btn(
                        "取消选区",
                        false,
                        p,
                        Message::Design(DesignMessage::Poster(DesignPosterMsg::ClearSelection)),
                    ));
            } else {
                ctx_row = ctx_row.push(
                    text("在画布上随手圈出闭合区域，松手即锁定选区，再切画笔(B)在选区内自由上色")
                        .size(10.5)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
            }
        } else {
        for kind in RegionFillStyleKind::ALL {
            let active = cfg.style == kind;
            ctx_row = ctx_row.push(
                button(
                    text(kind.label())
                        .size(10.5)
                        .font(if active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if active { brand_deep } else { ink2 }),
                )
                .padding([3, 6])
                .style(flat_button(
                    if active { p.brand_soft } else { p.bg_tint_solid },
                    p.bg_tint_hover,
                    ink1,
                    6.0.into(),
                ))
                .on_press(Message::Design(DesignMessage::SetRegionFillStyle(kind))),
            );
        }
        ctx_row = ctx_row
            .push(top_btn(
                if cfg.alpha_lock { "锁定像素:开" } else { "锁定像素" },
                cfg.alpha_lock,
                p,
                Message::Design(DesignMessage::ToggleRegionFillAlphaLock),
            ))
            .push(
                text(format!("透明 {:.0}%", cfg.opacity * 100.0))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .push(compact_slider(0.05..=1.0, cfg.opacity, 0.05, 68.0, p, |v| {
                Message::Design(DesignMessage::SetRegionFillOpacity(v))
            }))
            .push(
                text(format!("羽化 {:.0}px", cfg.feather_px))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .push(compact_slider(0.0..=32.0, cfg.feather_px, 1.0, 62.0, p, |v| {
                Message::Design(DesignMessage::SetRegionFillFeather(v))
            }))
            .push(top_btn(
                "铺调参数",
                st.inspector_tab == DesignInspectorTab::RegionFill,
                p,
                Message::Design(DesignMessage::SetInspectorTab(
                    DesignInspectorTab::RegionFill,
                )),
            ));
        }
    } else {
        // Illustrator-style quick alignment icons + brush drawer shortcut + stroke readout
        ctx_row = ctx_row
            .push(icon_btn(
                StudioChromeIcon::AlignLeft,
                "左对齐画板",
                false,
                p,
                Message::Design(DesignMessage::AlignSelected(DesignAlign::Left)),
            ))
            .push(icon_btn(
                StudioChromeIcon::AlignCenterH,
                "水平居中",
                false,
                p,
                Message::Design(DesignMessage::AlignSelected(DesignAlign::CenterH)),
            ))
            .push(icon_btn(
                StudioChromeIcon::AlignRight,
                "右对齐画板",
                false,
                p,
                Message::Design(DesignMessage::AlignSelected(DesignAlign::Right)),
            ))
            .push(icon_btn(
                StudioChromeIcon::AlignTop,
                "顶对齐画板",
                false,
                p,
                Message::Design(DesignMessage::AlignSelected(DesignAlign::Top)),
            ))
            .push(icon_btn(
                StudioChromeIcon::AlignCenterV,
                "垂直居中",
                false,
                p,
                Message::Design(DesignMessage::AlignSelected(DesignAlign::CenterV)),
            ))
            .push(icon_btn(
                StudioChromeIcon::AlignBottom,
                "底对齐画板",
                false,
                p,
                Message::Design(DesignMessage::AlignSelected(DesignAlign::Bottom)),
            ))
            .push(
                container(space::horizontal())
                    .width(Length::Fixed(1.0))
                    .height(Length::Fixed(16.0))
                    .style(move |_| flat_surface(divider_c, 0.0.into())),
            )
            .push(top_btn(
                if st.lock_aspect_ratio { "等比:开" } else { "等比(Shift)" },
                st.lock_aspect_ratio,
                p,
                Message::Design(DesignMessage::ToggleLockAspectRatio),
            ))
            .push(top_btn(
                "水平翻转",
                false,
                p,
                Message::Design(DesignMessage::FlipSelectedHorizontal),
            ))
            .push(top_btn(
                "垂直翻转",
                false,
                p,
                Message::Design(DesignMessage::FlipSelectedVertical),
            ))
            .push(top_btn(
                "裁剪层(C)",
                false,
                p,
                Message::Design(DesignMessage::StartLayerCrop),
            ));
        // Vector mouse-sculpting quick actions: Convert Rect/Ellipse to Path, Subtract Top Shape, Smooth Anchor
        let sel_ids = st.effective_selected_ids();
        if sel_ids.len() == 1
            && let Some(sel) = st.selected_node()
            && matches!(sel.kind, NodeKind::Rect { .. } | NodeKind::Ellipse { .. })
        {
            ctx_row = ctx_row.push(top_btn(
                "转为路径",
                true,
                p,
                Message::Design(DesignMessage::ConvertSelectedToPath),
            ));
        }
        if sel_ids.len() >= 2 {
            ctx_row = ctx_row.push(top_btn(
                "削切减法",
                true,
                p,
                Message::Design(DesignMessage::SubtractTopShape),
            ));
        }
        if st.tool == DesignTool::DirectSelect
            && let Some((ref aid, aidx)) = st.selected_anchor
        {
            ctx_row = ctx_row.push(top_btn(
                "折角↔圆滑",
                true,
                p,
                Message::Design(DesignMessage::ToggleBezierAnchorSmooth {
                    id: aid.clone(),
                    index: aidx,
                }),
            ));
        }
        ctx_row = ctx_row.push(
                button(
                    row![
                        chrome_icon(StudioChromeIcon::BrushSmall, 13.0, brand_deep),
                        text(format!("画笔库 · {}", st.brush.preset.label()))
                            .size(10.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([3, 8])
                .style(flat_button(p.brand_mist, p.brand_soft, ink1, 6.0.into()))
                .on_press(Message::Design(DesignMessage::SetInspectorTab(
                    DesignInspectorTab::Brushes,
                ))),
            );
    }

    ctx_row = ctx_row.push(space::horizontal());
    if st.reveal_anim.is_some() {
        ctx_row = ctx_row.push(top_btn(
            "跳过动画",
            true,
            p,
            Message::Design(DesignMessage::SkipReveal),
        ));
    } else {
        ctx_row = ctx_row.push(icon_btn(
            StudioChromeIcon::Play,
            "回放绘制过程",
            false,
            p,
            Message::Design(DesignMessage::ReplayDrawing),
        ));
    }
    let mut value_strip = row![].spacing(2).align_y(Alignment::Center);
    for vm in rust_design::ValueCheckMode::ALL {
        let active = st.value_check_mode == vm;
        value_strip = value_strip.push(
            button(
                text(vm.label())
                    .size(10.2)
                    .font(if active { semibold_font() } else { ui_font() })
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if active { brand_deep } else { ink2 }),
            )
            .padding([3, 6])
            .style(flat_button(
                if active { p.brand_soft } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                5.0.into(),
            ))
            .on_press(Message::Design(DesignMessage::Poster(
                DesignPosterMsg::SetValueCheckMode(vm),
            ))),
        );
    }
    let value_pill = container(value_strip)
        .padding([1, 2])
        .style(move |_| flat_surface(p.bg_tint_solid, 6.0.into()));

    ctx_row = ctx_row
        .push(value_pill)
        .push(icon_btn(
            StudioChromeIcon::Coach,
            if st.coach.active { "关闭私教模式" } else { "开启 AI 私教模式" },
            st.coach.active,
            p,
            Message::Design(DesignMessage::CoachStartQuickLesson),
        ))
        .push(icon_btn(
            StudioChromeIcon::Mirror,
            if st.mirror_view { "关闭水平镜像检形 (M)" } else { "水平镜像检形 (M)" },
            st.mirror_view,
            p,
            Message::Design(DesignMessage::ToggleMirrorView),
        ))
        .push(icon_btn(
            StudioChromeIcon::RefImage,
            if st.ref_image.open { "隐藏参考图浮窗" } else { "打开参考图浮窗" },
            st.ref_image.open,
            p,
            Message::Design(DesignMessage::ToggleReferencePanel),
        ))
        .push(v_divider(divider_c, 15.0))
        .push(icon_btn(
            StudioChromeIcon::Ruler,
            "显示/隐藏像素标尺",
            st.show_rulers,
            p,
            Message::Design(DesignMessage::ToggleRulers),
        ))
        .push(icon_btn(
            StudioChromeIcon::Grid,
            "显示/隐藏画板网格",
            st.show_grid,
            p,
            Message::Design(DesignMessage::ToggleGrid),
        ))
        .push(icon_btn(
            StudioChromeIcon::Magnet,
            "智能吸附参考线",
            st.snap_enabled,
            p,
            Message::Design(DesignMessage::ToggleSnap),
        ));

    let options_bar = container(ctx_row)
        .height(Length::Fixed(34.0))
        .width(Length::Fill)
        .padding(Padding::from([0, 12]))
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(p.bg_tint_panel, 0.0.into()));

    // 3. Vertical Left Tool Rail with Crisp Vector Icons + Illustrator Fill/Stroke Wells
    let mut tool_rail = column![].spacing(3).align_x(Alignment::Center);
    let groups: [&[DesignTool]; 4] = [
        &[
            DesignTool::Select,
            DesignTool::DirectSelect,
            DesignTool::Crop,
            DesignTool::MagicWand,
        ],
        &[
            DesignTool::Pen,
            DesignTool::Pencil,
            DesignTool::Rect,
            DesignTool::Ellipse,
            DesignTool::Line,
            DesignTool::Text,
        ],
        &[DesignTool::Brush, DesignTool::LassoFill, DesignTool::Eraser],
        &[DesignTool::Hand],
    ];
    for (gi, grp) in groups.iter().enumerate() {
        if gi > 0 {
            tool_rail = tool_rail.push(
                container(space::horizontal())
                    .width(Length::Fixed(28.0))
                    .height(Length::Fixed(1.0))
                    .style(move |_| flat_surface(divider_c, 0.0.into())),
            );
        }
        for &tool in *grp {
            let active = st.tool == tool;
            let bg = if active { p.brand_soft } else { Color::TRANSPARENT };
            let fg = if active { brand_deep } else { ink2 };
            let tip = format!("{} ({})", tool.label(), tool.shortcut());
            tool_rail = tool_rail.push(
                tooltip(
                    button(
                        container(design_tool_icon(tool, 18.0, fg))
                            .width(Length::Fixed(34.0))
                            .height(Length::Fixed(32.0))
                            .align_x(Alignment::Center)
                            .align_y(Alignment::Center),
                    )
                    .padding(0)
                    .style(flat_button(bg, p.bg_tint_hover, ink1, 8.0.into()))
                    .on_press(Message::Design(DesignMessage::SelectTool(tool))),
                    container(
                        text(tip)
                            .size(11.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    )
                    .padding([4, 8])
                    .style(move |_| {
                        flat_surface(p.bg_paper, 6.0.into()).border(Border {
                            color: rgba(p.ink_4).scale_alpha(0.35),
                            width: 1.0,
                            radius: 6.0.into(),
                        })
                    }),
                    tooltip::Position::Right,
                ),
            );
        }
    }

    // PS / Krita-style overlapping Foreground & Secondary/Stroke swatch + Reset/Swap micro-bar
    let color_wells = color_picker::view_fg_bg_swatch_widget(st, p);

    tool_rail = tool_rail.push(space::vertical()).push(color_wells);
    let tool_rail_box = container(tool_rail)
        .width(Length::Fixed(48.0))
        .height(Length::Fill)
        .padding(Padding::from([8, 4]))
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 4. Center Canvas (with optional floating Reference Photo card) + Bottom Status Bar
    let canvas_view: Element<'a, Message> = canvas_widget(DesignCanvas { state: st, palette: p })
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let stage: Element<'a, Message> = if let Some(ref_card) = ref_panel::view_reference_overlay(st, p) {
        stack![canvas_view, ref_card]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        canvas_view
    };

    let hint_text = match st.workspace_mode {
        DesignWorkspaceMode::Inspect => {
            "蓝湖标注模式：点击任意图层查参数/CSS/Tailwind/切图 · 选中后悬停其他图层或空白处即显红线间距 · 滚轮缩放/空格拖拽".to_string()
        }
        DesignWorkspaceMode::Preview => {
            "交互原型演示模式：点击蓝框热区即可跳转目标页 · 支持右侧切换页面与导出独立交互 HTML".to_string()
        }
        DesignWorkspaceMode::Design => {
            tool_hint(st.tool, st.pen_draft.len(), st.brush.preset.label())
        }
    };
    let mut status_row = row![
        text(hint_text)
            .size(10.8)
            .shaping(text::Shaping::Advanced)
            .color(ink3)
            .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if st.workspace_mode == DesignWorkspaceMode::Preview {
        status_row = status_row
            .push(top_btn(
                "← 返回上一页",
                !st.preview_history.is_empty(),
                p,
                Message::Design(DesignMessage::ProtoPreviewBack),
            ))
            .push(top_btn(
                if st.show_preview_hotspots { "热点:开" } else { "热点:关" },
                st.show_preview_hotspots,
                p,
                Message::Design(DesignMessage::ProtoToggleHotspots),
            ))
            .push(top_btn(
                "导出交互 HTML",
                true,
                p,
                Message::Design(DesignMessage::ExportPrototypeHtml),
            ));
    }

    if st.tool == DesignTool::Pen || st.work_path.is_some() {
        for mode in crate::state::PenMode::ALL {
            status_row = status_row.push(top_btn(
                mode.label(),
                st.pen_mode == mode,
                p,
                Message::Design(DesignMessage::SetPenMode(mode)),
            ));
        }
        status_row = status_row
            .push(top_btn(
                if st.pen_rubber_band { "橡皮筋:开" } else { "橡皮筋:关" },
                st.pen_rubber_band,
                p,
                Message::Design(DesignMessage::TogglePenRubberBand),
            ))
            .push(top_btn(
                if st.pen_auto_add_delete { "自动增删点:开" } else { "自动增删点:关" },
                st.pen_auto_add_delete,
                p,
                Message::Design(DesignMessage::TogglePenAutoAddDelete),
            ));
    }
    if st.tool == DesignTool::Pen && !st.pen_draft.is_empty() {
        status_row = status_row
            .push(top_btn(
                "闭合路径",
                true,
                p,
                Message::Design(DesignMessage::PenFinish { closed: true }),
            ))
            .push(top_btn(
                "完成开放",
                false,
                p,
                Message::Design(DesignMessage::PenFinish { closed: false }),
            ))
            .push(top_btn(
                "转选区",
                true,
                p,
                Message::Design(DesignMessage::PenPathToSelection),
            ))
            .push(top_btn("取消", false, p, Message::Design(DesignMessage::PenCancel)));
    } else if st.work_path.is_some() {
        status_row = status_row
            .push(top_btn(
                "路径转选区 (Ctrl+Enter)",
                true,
                p,
                Message::Design(DesignMessage::PenPathToSelection),
            ))
            .push(top_btn(
                "填充路径",
                false,
                p,
                Message::Design(DesignMessage::PenFillWorkPath),
            ))
            .push(top_btn(
                "描边路径",
                false,
                p,
                Message::Design(DesignMessage::PenStrokeWorkPath),
            ))
            .push(top_btn(
                "转形状",
                false,
                p,
                Message::Design(DesignMessage::PenWorkPathToShape),
            ))
            .push(top_btn(
                "删除路径",
                false,
                p,
                Message::Design(DesignMessage::ClearWorkPath),
            ));
    } else if st.tool == DesignTool::Pen
        && st.selected_node().is_some_and(|n| matches!(n.kind, rust_design::NodeKind::Path { .. }))
    {
        status_row = status_row.push(top_btn(
            "转选区 (Ctrl+Enter)",
            true,
            p,
            Message::Design(DesignMessage::PenPathToSelection),
        ));
    }
    if st.active_selection.is_some() {
        status_row = status_row.push(top_btn(
            "抠出新图层 (Ctrl+J)",
            true,
            p,
            Message::Design(DesignMessage::SelectionCopyToNewLayer),
        ));
    }
    if let Some(anim) = &st.reveal_anim {
        let label = anim.status_label(&st.doc);
        status_row = status_row
            .push(
                container(
                    text(label)
                        .size(10.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                )
                .padding([2, 8])
                .style(move |_| flat_surface(p.brand_soft, 6.0.into())),
            )
            .push(top_btn(
                "跳过",
                false,
                p,
                Message::Design(DesignMessage::SkipReveal),
            ));
    } else if let Some(err) = &st.error {
        status_row = status_row.push(
            button(
                text(format!("错误：{err}"))
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(rgba(p.coral)),
            )
            .padding([2, 6])
            .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 6.0.into()))
            .on_press(Message::Design(DesignMessage::DismissNotice)),
        );
    } else if let Some(note) = &st.notice {
        status_row = status_row.push(
            button(
                text(note.as_str())
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([2, 6])
            .style(flat_button(p.brand_soft, p.bg_tint_hover, ink1, 6.0.into()))
            .on_press(Message::Design(DesignMessage::DismissNotice)),
        );
    }

    let status_bar = container(status_row)
        .height(Length::Fixed(28.0))
        .width(Length::Fill)
        .padding(Padding::from([0, 12]))
        .align_y(Alignment::Center)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    let mut body = row![].spacing(1).height(Length::Fill);
    if st.workspace_mode == DesignWorkspaceMode::Design {
        body = body.push(tool_rail_box);
    }
    if st.show_left_panel && st.workspace_mode != DesignWorkspaceMode::Preview {
        body = body.push(layers::view_left_panel(st, p));
    }
    let mut center_col = column![stage]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(step_strip) = step_bar::view_step_book_bar(st, p) {
        center_col = center_col.push(step_strip);
    }
    center_col = center_col.push(status_bar);
    body = body.push(center_col);
    if st.show_inspector {
        body = body.push(inspector::view_inspector(st, p));
    }

    let mut root_col = column![header]
        .spacing(1)
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(tpl_strip) = template_bar_opt {
        root_col = root_col.push(tpl_strip);
    }
    root_col = root_col.push(options_bar);
    if let Some(coach_strip) = coach_bar::view_coach_bar(st, p) {
        root_col = root_col.push(coach_strip);
    }
    let body_el: Element<'a, Message> = if let Some(popover) = color_picker::view_color_popover(st, p) {
        stack![body, popover]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        body.into()
    };
    root_col = root_col.push(body_el);

    container(root_col)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| flat_surface(rgba(p.ink_4).scale_alpha(0.22), 0.0.into()))
    .into()
}

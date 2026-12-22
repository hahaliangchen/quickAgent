//! Native Pure-Rust NES / Famicom Retro Console Studio (`红白机游戏机`).
//! - Crisp 4:3 integer/nearest-neighbor 60 FPS pixel display (`256x240` RGBA) + optional NTSC CRT filter
//! - 1P & 2P local keyboard controls + 4 instant save-state slots (F5/F8)
//! - Mobile/Browser 2P Netplay share card (`/agent/nes/pad`) for instant LAN/Cloud co-op!

use crate::icons::material_studio_icon;
use crate::state::{
    AppRuntime, Message, NES_BTN_A, NES_BTN_B, NES_BTN_DOWN, NES_BTN_LEFT, NES_BTN_RIGHT,
    NES_BTN_SELECT, NES_BTN_START, NES_BTN_UP, NesMessage,
};
use crate::theme::{Palette, flat_button, flat_surface, paper_scroll, rgba};
use crate::views::{bold_font, leaf_primary_btn, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, image, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use super::studio_back_button;

fn pill<'a>(label: impl Into<String>, active: bool, p: Palette, msg: Message) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);
    button(
        text(label.into())
            .size(11.2)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { brand_deep } else { ink2 }),
    )
    .padding([5, 10])
    .style(flat_button(
        if active { p.brand_soft } else { p.bg_tint_solid },
        p.bg_tint_hover,
        if active { brand_deep } else { ink1 },
        7.0.into(),
    ))
    .on_press(msg)
    .into()
}

fn pad_indicator<'a>(label: &'static str, active: bool, accent: Color, p: Palette) -> Element<'a, Message> {
    let ink3 = rgba(p.ink_3);
    container(
        text(label)
            .size(10.5)
            .font(mono_font())
            .color(if active { Color::WHITE } else { ink3 }),
    )
    .padding([3, 7])
    .style(move |_| {
        flat_surface(
            if active { accent } else { p.bg_tint_solid },
            6.0.into(),
        )
    })
    .into()
}

pub fn view_nes_studio<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.nes_studio;
    let snap = &st.snapshot;
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);
    let burgundy = Color::from_rgb8(176, 36, 54);
    let mint = Color::from_rgb8(16, 185, 129);

    let speed_label = format!("速度 {:.1}×", snap.speed.max(0.5));
    let filter_label = if snap.filter == "ntsc" {
        "CRT NTSC"
    } else {
        "锐利像素"
    };

    let topbar = container(
        row![
            studio_back_button(p, Message::Nes(NesMessage::Exit)),
            material_studio_icon("nes", 22.0),
            text("红白机游戏机")
                .size(14.5)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            container(
                text(if snap.loaded {
                    snap.rom_name.clone()
                } else {
                    "NES / FC · 纯 Rust 核心".into()
                })
                .size(10.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
            )
            .padding([3, 9])
            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
            space::horizontal(),
            pill("演示卡带", snap.is_demo, p, Message::Nes(NesMessage::LoadDemo)),
            pill("插入 .nes / .zip", false, p, Message::Nes(NesMessage::PickRom)),
            text("|").size(11.0).color(ink3),
            pill(
                if snap.paused { "继续 (P)" } else { "暂停 (P)" },
                snap.paused,
                p,
                Message::Nes(NesMessage::TogglePause),
            ),
            pill("复位", false, p, Message::Nes(NesMessage::Reset { hard: false })),
            pill(filter_label, snap.filter == "ntsc", p, Message::Nes(NesMessage::ToggleFilter)),
            pill(speed_label, (snap.speed - 1.0).abs() > 0.05, p, Message::Nes(NesMessage::CycleSpeed)),
            pill(
                if snap.muted { "已静音 (M)" } else { "声音开 (M)" },
                !snap.muted,
                p,
                Message::Nes(NesMessage::ToggleMute),
            ),
            if snap.loaded {
                pill("弹出卡带", false, p, Message::Nes(NesMessage::UnloadRom))
            } else {
                space().width(0).into()
            },
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([8, 14]))
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()));

    // Center 4:3 CRT / Pixel Screen Stage
    let screen_content: Element<'a, Message> = if snap.loaded {
        if let Some(handle) = &st.frame_handle {
            let mut bezel_col = column![
                container(
                    image(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(iced::ContentFit::Contain)
                        .filter_method(image::FilterMethod::Nearest),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(|_| flat_surface(Color::from_rgb8(5, 7, 11), 10.0.into())),
            ]
            .width(Length::Fill)
            .height(Length::Fill);

            if snap.paused {
                bezel_col = bezel_col.push(
                    container(
                        text("已暂停 · 按 P 键或点击顶部「继续」恢复游戏")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(253, 224, 71)),
                    )
                    .padding([5, 12])
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                );
            }
            bezel_col.into()
        } else {
            container(
                text("正在启动红白机画面…")
                    .size(13.0)
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(148, 163, 184)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
        }
    } else {
        container(
            column![
                material_studio_icon("nes", 64.0),
                text("QuickAgent 纯 Rust 红白机")
                    .size(20.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(244, 234, 213)),
                text("支持 NROM / MMC1 / UxROM / CNROM / MMC3 等主流卡带 · 60 FPS 画面与 8-bit 音效 · 手机扫码 2P 联机")
                    .size(12.2)
                    .line_height(1.5)
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(148, 163, 184)),
                row![
                    leaf_primary_btn("载入自制 2P 演示卡带", p, Message::Nes(NesMessage::LoadDemo)),
                    button(
                        text("选择本地 .nes / .zip 卡带")
                            .size(12.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(244, 234, 213)),
                    )
                    .padding([8, 16])
                    .style(flat_button(
                        burgundy,
                        burgundy.scale_alpha(0.85),
                        Color::WHITE,
                        999.0.into(),
                    ))
                    .on_press(Message::Nes(NesMessage::PickRom)),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                text("仅提供开源模拟器主机与自编 6502 演示程序，请自行加载本地合法持有的 .nes 卡带文件。")
                    .size(10.8)
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(100, 116, 139)),
            ]
            .spacing(14)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    };

    let screen_stage = container(screen_content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(14)
        .style(|_| {
            flat_surface(Color::from_rgb8(10, 13, 19), 16.0.into()).border(Border {
                color: Color::from_rgba8(148, 163, 184, 0.16),
                width: 1.0,
                radius: 16.0.into(),
            })
        });

    // Right Control & Netplay Rail
    let card_style = move |_: &_| {
        flat_surface(p.bg_paper, 14.0.into()).shadow(Shadow {
            color: Color::from_rgba(0.05, 0.09, 0.14, if is_dark { 0.25 } else { 0.06 }),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 10.0,
        })
    };

    // 1. Mobile 2P Netplay Card
    let netplay_status = if snap.remote_p2_count > 0 || snap.remote_p1_count > 0 {
        format!(
            "在线联机：1P 远程 {} · 2P 远程 {}",
            snap.remote_p1_count, snap.remote_p2_count
        )
    } else {
        "手机浏览器打开下方链接即可直接加入当 2P".into()
    };
    let pad_url_display = if st.mobile_pad_url.is_empty() {
        "http://127.0.0.1:<port>/agent/nes/pad".to_owned()
    } else {
        st.mobile_pad_url.clone()
    };
    let netplay_card = container(
        column![
            row![
                text("手机 / 网页 2P 联机手柄")
                    .size(12.5)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                container(
                    text(if snap.remote_p2_count > 0 { "2P 已连" } else { "待加入" })
                        .size(10.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(if snap.remote_p2_count > 0 { brand_deep } else { ink3 }),
                )
                .padding([2, 7])
                .style(move |_| {
                    flat_surface(
                        if snap.remote_p2_count > 0 { p.brand_soft } else { p.bg_tint_solid },
                        999.0.into(),
                    )
                }),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            text(netplay_status)
                .size(11.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            container(
                text(pad_url_display)
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .padding([6, 8])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
            row![
                pill("复制联机链接", true, p, Message::Nes(NesMessage::CopyMobilePadUrl)),
                pill("浏览器预览手柄", false, p, Message::Nes(NesMessage::OpenMobilePadBrowser)),
            ]
            .spacing(6),
        ]
        .spacing(8),
    )
    .padding(14)
    .width(Length::Fill)
    .style(card_style);

    // 2. Instant Save-State Slots (4 slots)
    let mut slots_col = column![
        text("即时存档（F5 存 · F8 读）")
            .size(12.5)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    ]
    .spacing(6);
    for slot in 0..4 {
        let has_data = snap.save_slots[slot];
        slots_col = slots_col.push(
            row![
                text(format!("槽位 {}", slot + 1))
                    .size(11.2)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(if has_data { ink1 } else { ink3 }),
                space::horizontal(),
                pill("保存", false, p, Message::Nes(NesMessage::SaveSlot(slot))),
                pill("读取", has_data, p, Message::Nes(NesMessage::LoadSlot(slot))),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }
    let save_card = container(slots_col)
        .padding(14)
        .width(Length::Fill)
        .style(card_style);

    // 3. Live 1P & 2P Controller Indicators + Quick Tap
    let m1 = snap.p1_mask | st.p1_local_mask;
    let m2 = snap.p2_mask | st.p2_local_mask;
    let keys_card = container(
        column![
            text("手柄键位与实时状态")
                .size(12.5)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text("1P：WASD 方向 · J=B · K=A · U/I 连发 · Enter 开始 · Shift 选择")
                .size(10.8)
                .line_height(1.45)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            row![
                pad_indicator("W", (m1 & NES_BTN_UP) != 0, burgundy, p),
                pad_indicator("S", (m1 & NES_BTN_DOWN) != 0, burgundy, p),
                pad_indicator("A", (m1 & NES_BTN_LEFT) != 0, burgundy, p),
                pad_indicator("D", (m1 & NES_BTN_RIGHT) != 0, burgundy, p),
                pad_indicator("B", (m1 & NES_BTN_B) != 0, burgundy, p),
                pad_indicator("A", (m1 & NES_BTN_A) != 0, burgundy, p),
            ]
            .spacing(4),
            text("2P：方向键 · ,=B · .=A（或手机扫码/AI 协玩）")
                .size(10.8)
                .line_height(1.45)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            row![
                pad_indicator("↑", (m2 & NES_BTN_UP) != 0, mint, p),
                pad_indicator("↓", (m2 & NES_BTN_DOWN) != 0, mint, p),
                pad_indicator("←", (m2 & NES_BTN_LEFT) != 0, mint, p),
                pad_indicator("→", (m2 & NES_BTN_RIGHT) != 0, mint, p),
                pad_indicator("B", (m2 & NES_BTN_B) != 0, mint, p),
                pad_indicator("A", (m2 & NES_BTN_A) != 0, mint, p),
            ]
            .spacing(4),
            row![
                pill("1P START", (m1 & NES_BTN_START) != 0, p, Message::Nes(NesMessage::TapButton { player: 1, bit: NES_BTN_START })),
                pill("1P SELECT", (m1 & NES_BTN_SELECT) != 0, p, Message::Nes(NesMessage::TapButton { player: 1, bit: NES_BTN_SELECT })),
                pill("1P A", (m1 & NES_BTN_A) != 0, p, Message::Nes(NesMessage::TapButton { player: 1, bit: NES_BTN_A })),
            ]
            .spacing(5),
        ]
        .spacing(7),
    )
    .padding(14)
    .width(Length::Fill)
    .style(card_style);

    let mut side_col = column![netplay_card, save_card, keys_card]
        .spacing(12)
        .width(Length::Fill);

    if let Some(err) = st.error.as_deref() {
        let red = Color::from_rgb8(244, 63, 94);
        side_col = side_col.push(
            container(
                column![
                    row![
                        text("无法打开卡带：")
                            .size(11.8)
                            .font(bold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(red),
                        space::horizontal(),
                        button(
                            text("关闭")
                                .size(10.5)
                                .shaping(text::Shaping::Advanced)
                                .color(red),
                        )
                        .padding([2, 6])
                        .style(flat_button(
                            Color::from_rgba8(244, 63, 94, 0.14),
                            Color::from_rgba8(244, 63, 94, 0.24),
                            red,
                            6.0.into(),
                        ))
                        .on_press(Message::Nes(NesMessage::ClearError)),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    text(err)
                        .size(11.2)
                        .line_height(1.45)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                ]
                .spacing(5),
            )
            .padding(11)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Color::from_rgba8(244, 63, 94, 0.11).into()),
                border: Border {
                    color: Color::from_rgba8(244, 63, 94, 0.30),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            }),
        );
    } else if let Some(note) = snap.notice.as_deref() {
        side_col = side_col.push(
            text(note)
                .size(11.0)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }

    let side_rail = container(paper_scroll(side_col, p))
        .width(Length::Fixed(296.0))
        .height(Length::Fill);

    let body = row![screen_stage, side_rail]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    column![topbar, body]
        .spacing(10)
        .padding(Padding::from([10, 14]))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

//! Native Pure-Rust Retro Console Studio (`复古游戏机`: FC / NES + GBA dual core).
//! - Pure-Paper frameless 56px topbar with 999px capsule pills & 1-click Cinema Mode
//! - Sleek charcoal console screen bezel with integrated bottom status HUD
//! - Borderless soft-shadow Save Slots (with disabled empty-slot reads) & Handheld D-Pad layout

use crate::icons::material_studio_icon;
use crate::state::{
    AppRuntime, Message, NES_BTN_A, NES_BTN_B, NES_BTN_DOWN, NES_BTN_L, NES_BTN_LEFT, NES_BTN_R,
    NES_BTN_RIGHT, NES_BTN_SELECT, NES_BTN_START, NES_BTN_UP, NesKeyBindings, NesMessage,
};
use crate::theme::{Palette, capsule_cut_radius, flat_button, flat_surface, paper_scroll, rgba};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, image, responsive, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use super::studio_back_button;
mod arcade_pad;
mod library_rail;
mod netplay_card;

fn card_shadow(is_dark: bool) -> Shadow {
    Shadow {
        color: Color::from_rgba(0.05, 0.09, 0.14, if is_dark { 0.28 } else { 0.06 }),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 12.0,
    }
}

fn pill<'a>(
    label: impl Into<String>,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);
    button(
        text(label.into())
            .size(11.4)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { brand_deep } else { ink2 }),
    )
    .padding([6, 12])
    .style(flat_button(
        if active { p.brand_soft } else { p.bg_tint_solid },
        p.bg_tint_hover,
        if active { brand_deep } else { ink1 },
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn primary_pill<'a>(
    label: impl Into<String>,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    button(
        text(label.into())
            .size(11.6)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(p.brand_ink),
    )
    .padding([6, 14])
    .style(flat_button(
        rgba(p.brand),
        rgba(p.brand_deep),
        p.brand_ink,
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn keycap<'a>(
    label: &'static str,
    active: bool,
    accent: Color,
    size: f32,
    p: Palette,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    container(
        text(label)
            .size(10.5)
            .font(mono_font())
            .color(if active { Color::WHITE } else { ink2 }),
    )
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_| {
        flat_surface(
            if active { accent } else { p.bg_tint_solid },
            8.0.into(),
        )
    })
    .into()
}

fn keycap_btn<'a>(
    label: impl Into<String>,
    active: bool,
    accent: Color,
    size: f32,
    p: Palette,
    msg: Option<Message>,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    let inner = text(label.into())
        .size(10.0)
        .font(mono_font())
        .wrapping(text::Wrapping::None)
        .shaping(text::Shaping::Advanced)
        .color(if active { Color::WHITE } else { ink2 });
    if let Some(m) = msg {
        button(
            container(inner)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(flat_button(
            if active { accent } else { p.bg_tint_solid },
            if active { accent } else { p.bg_tint_hover },
            if active { Color::WHITE } else { ink2 },
            8.0.into(),
        ))
        .on_press(m)
        .into()
    } else {
        container(inner)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| {
                flat_surface(
                    if active { accent } else { p.bg_tint_solid },
                    8.0.into(),
                )
            })
            .into()
    }
}

fn action_pad_btn<'a>(
    label: impl Into<String>,
    active: bool,
    accent: Color,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    button(
        text(label.into())
            .size(10.5)
            .font(mono_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { Color::WHITE } else { ink2 }),
    )
    .padding([6, 10])
    .style(flat_button(
        if active { accent } else { p.bg_tint_solid },
        if active { accent } else { p.bg_tint_hover },
        if active { Color::WHITE } else { ink2 },
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn combo_chip_btn<'a>(
    label: impl Into<String>,
    highlighted: bool,
    accent: Color,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    button(
        text(label.into())
            .size(10.2)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if highlighted { Color::WHITE } else { accent }),
    )
    .padding([5, 8])
    .style(flat_button(
        if highlighted { accent } else { p.bg_paper },
        if highlighted { accent } else { p.bg_tint_hover },
        if highlighted { Color::WHITE } else { ink1 },
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn mini_dpad<'a>(
    kb: &NesKeyBindings,
    editing: bool,
    rebinding: Option<&str>,
    mask: u16,
    accent: Color,
    p: Palette,
) -> Element<'a, Message> {
    let cell = 28.0;
    let center = container(space::horizontal())
        .width(Length::Fixed(cell))
        .height(Length::Fixed(cell))
        .style(move |_| flat_surface(p.bg_tint_solid.scale_alpha(0.55), 6.0.into()));
    let cap = |slot: &'static str, code: &str, bit: u16| {
        let is_cap = rebinding == Some(slot);
        let lbl = if is_cap {
            "?".to_owned()
        } else {
            NesKeyBindings::short_label(code)
        };
        let active = is_cap || (mask & bit) != 0;
        let msg = editing.then(|| Message::Nes(NesMessage::StartRebind(slot.into())));
        keycap_btn(lbl, active, accent, cell, p, msg)
    };

    column![
        row![
            space::horizontal().width(Length::Fixed(cell)),
            cap("up", &kb.up, NES_BTN_UP),
            space::horizontal().width(Length::Fixed(cell)),
        ]
        .spacing(3)
        .align_y(Alignment::Center),
        row![
            cap("left", &kb.left, NES_BTN_LEFT),
            center,
            cap("right", &kb.right, NES_BTN_RIGHT),
        ]
        .spacing(3)
        .align_y(Alignment::Center),
        row![
            space::horizontal().width(Length::Fixed(cell)),
            cap("down", &kb.down, NES_BTN_DOWN),
            space::horizontal().width(Length::Fixed(cell)),
        ]
        .spacing(3)
        .align_y(Alignment::Center),
    ]
    .spacing(3)
    .align_x(Alignment::Center)
    .into()
}

pub fn view_nes_studio<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.nes_studio;
    let snap = &st.snapshot;
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ink4 = rgba(p.ink_4);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let burgundy = Color::from_rgb8(176, 36, 54);
    let mint = Color::from_rgb8(16, 185, 129);
    let indigo = Color::from_rgb8(91, 97, 214);

    let is_gba = snap.loaded && snap.system == "gba";
    let is_arcade = snap.loaded && snap.system == "arcade";
    let is_guest = snap.netplay.mode == "guest";
    let is_host = snap.netplay.mode == "host";
    let amber = Color::from_rgb8(217, 119, 6);
    let speed_label = format!("{:.1}×", snap.speed.max(0.5));
    let filter_label = match snap.filter.as_str() {
        "xbrz4x" => "xBRZ 4× 高清",
        "ntsc" => "CRT NTSC",
        _ => "锐利像素",
    };
    let filter_active = snap.filter == "xbrz4x" || snap.filter == "ntsc";

    // 1. Frameless 56px Pure-Paper Topbar (all 999px capsule pills + Cinema Mode CTA)
    let rom_badge_text = if is_guest {
        let seat_txt = if (1..=4).contains(&snap.netplay.my_seat) {
            format!("{}P", snap.netplay.my_seat)
        } else {
            "观战".into()
        };
        let rtt_txt = snap
            .netplay
            .rtt_ms
            .map(|m| format!(" · {m}ms"))
            .unwrap_or_default();
        format!(
            "联机 {seat_txt}{rtt_txt} · {}",
            truncate_display_units(&snap.rom_name, 20)
        )
    } else if snap.loaded {
        format!(
            "{} · {}",
            if is_arcade {
                "街机"
            } else if is_gba {
                "GBA"
            } else {
                "FC"
            },
            truncate_display_units(&snap.rom_name, 26)
        )
    } else {
        "FC / GBA / 街机 · 三核".into()
    };

    let cinema_btn: Element<'a, Message> = if st.cinema_mode {
        pill("退出影院", true, p, Message::Nes(NesMessage::ToggleCinemaMode))
    } else {
        primary_pill("影院模式", p, Message::Nes(NesMessage::ToggleCinemaMode))
    };

    let netplay_top_btn: Element<'a, Message> = if is_guest {
        pill("退出联机", true, p, Message::Nes(NesMessage::NetplayLeave))
    } else if is_host {
        pill(
            format!("联机中 ({}人)", snap.netplay.peers.len() + 1),
            true,
            p,
            Message::Nes(NesMessage::NetplayStopHost),
        )
    } else {
        pill(
            "加入联机",
            st.netplay_join_open,
            p,
            Message::Nes(NesMessage::NetplayToggleJoinForm),
        )
    };

    let mut topbar_row = row![
            studio_back_button(p, Message::Nes(NesMessage::Exit)),
            material_studio_icon("nes", 22.0),
            text("复古游戏机")
                .size(15.0)
                .font(bold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            container(
                text(rom_badge_text)
                    .size(10.8)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if is_arcade {
                        amber
                    } else if is_gba {
                        indigo
                    } else {
                        brand_deep
                    }),
            )
            .padding([4, 10])
            .style(move |_| {
                flat_surface(
                    if is_arcade {
                        Color::from_rgba8(217, 119, 6, if is_dark { 0.24 } else { 0.13 })
                    } else if is_gba {
                        Color::from_rgba8(91, 97, 214, if is_dark { 0.24 } else { 0.11 })
                    } else {
                        p.brand_soft
                    },
                    capsule_cut_radius(),
                )
            }),
            space::horizontal(),
            pill(
                if st.library_roms.is_empty() {
                    "卡带库".into()
                } else {
                    format!("卡带库 ({})", st.library_roms.len())
                },
                st.library_open && !st.cinema_mode,
                p,
                Message::Nes(NesMessage::ToggleLibraryDrawer),
            ),
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if !is_guest {
        topbar_row = topbar_row
            .push(pill(
                if snap.paused {
                    if st.easy_combo_mode && !is_gba {
                        "继续"
                    } else {
                        "继续 (P)"
                    }
                } else if st.easy_combo_mode && !is_gba {
                    "暂停"
                } else {
                    "暂停 (P)"
                },
                snap.paused,
                p,
                Message::Nes(NesMessage::TogglePause),
            ))
            .push(pill(
                "复位",
                false,
                p,
                Message::Nes(NesMessage::Reset { hard: false }),
            ));
    }

    topbar_row = topbar_row.push(pill(
        filter_label,
        filter_active,
        p,
        Message::Nes(NesMessage::ToggleFilter),
    ));

    if !is_guest {
        topbar_row = topbar_row.push(pill(
            speed_label,
            (snap.speed - 1.0).abs() > 0.05,
            p,
            Message::Nes(NesMessage::CycleSpeed),
        ));
    }

    topbar_row = topbar_row
        .push(pill(
            if snap.muted { "已静音 (M)" } else { "声音开 (M)" },
            !snap.muted,
            p,
            Message::Nes(NesMessage::ToggleMute),
        ))
        .push(netplay_top_btn)
        .push(cinema_btn);

    let topbar = container(topbar_row)
    .height(Length::Fixed(56.0))
    .width(Length::Fill)
    .padding(Padding::from([0, 18]))
    .align_y(Alignment::Center);

    // 2. Center Console Screen Stage + Integrated Dark Bottom HUD
    let screen_content: Element<'a, Message> = if snap.loaded || is_guest {
        if let Some(handle) = &st.frame_handle {
            let hud_left = if is_guest {
                let seat_txt = if (1..=4).contains(&snap.netplay.my_seat) {
                    format!("{}P", snap.netplay.my_seat)
                } else {
                    "观战席".into()
                };
                format!(
                    "联机 {seat_txt} · {}",
                    truncate_display_units(&snap.rom_name, 34)
                )
            } else {
                format!(
                    "{} · {}",
                    if is_arcade {
                        "街机"
                    } else if is_gba {
                        "GBA"
                    } else {
                        "FC"
                    },
                    truncate_display_units(&snap.rom_name, 38)
                )
            };
            let hud_right = if is_guest {
                let rtt = snap
                    .netplay
                    .rtt_ms
                    .map(|m| format!("{m} ms"))
                    .unwrap_or_else(|| snap.netplay.connection_state.clone());
                format!("60 FPS · {rtt} · 本机 {filter_label}")
            } else {
                format!(
                    "60 FPS · {:.1}× · {} · F5 存档",
                    snap.speed.max(0.5),
                    filter_label
                )
            };

            let filter_method = if snap.filter == "xbrz4x" {
                image::FilterMethod::Linear
            } else {
                image::FilterMethod::Nearest
            };
            let screen_viewport: Element<'a, Message> = if st.frame_strips.len() > 1 {
                let strips_clone = st.frame_strips.clone();
                let (fw, fh) = if st.frame_size.0 > 0 && st.frame_size.1 > 0 {
                    st.frame_size
                } else if is_gba {
                    (960, 640)
                } else {
                    (1024, 960)
                };
                let aspect = (fw as f32) / (fh as f32).max(1.0);
                let total_h = fh.max(1) as f32;
                responsive(move |bounds| {
                    let fit_w = bounds.width.min(bounds.height * aspect).floor().max(1.0);
                    let fit_h = (fit_w / aspect).floor().max(2.0);
                    let mut col = column![].spacing(0);
                    let mut used_px = 0.0f32;
                    let n = strips_clone.len();
                    for (idx, (shdl, sh)) in strips_clone.iter().enumerate() {
                        let px_h = if idx + 1 == n {
                            (fit_h - used_px).max(1.0)
                        } else {
                            let h_piece = (fit_h * (*sh as f32 / total_h)).round().max(1.0);
                            used_px += h_piece;
                            h_piece
                        };
                        col = col.push(
                            image(shdl.clone())
                                .width(Length::Fixed(fit_w))
                                .height(Length::Fixed(px_h))
                                .content_fit(iced::ContentFit::Fill)
                                .filter_method(filter_method),
                        );
                    }
                    container(col)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .into()
                })
                .into()
            } else {
                image(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(iced::ContentFit::Contain)
                    .filter_method(filter_method)
                    .into()
            };

            let mut bezel_col = column![
                container(screen_viewport)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(|_| flat_surface(Color::from_rgb8(7, 10, 15), 12.0.into())),
            ]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill);

            if snap.paused {
                bezel_col = bezel_col.push(
                    container(
                        text("已暂停 · 按 P 键或点击顶栏「继续」恢复游戏")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(253, 224, 71)),
                    )
                    .padding([4, 12])
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                );
            }

            let hud_right_pad = if st.cinema_mode { 56.0 } else { 12.0 };
            let console_hud = container(
                row![
                    container(
                        text(hud_left)
                            .size(10.8)
                            .font(mono_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(168, 179, 196)),
                    )
                    .width(Length::Fill)
                    .clip(true),
                    text(hud_right)
                        .size(10.5)
                        .font(mono_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(Color::from_rgb8(122, 136, 158)),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(Padding {
                top: 6.0,
                right: hud_right_pad,
                bottom: 6.0,
                left: 12.0,
            })
            .width(Length::Fill)
            .style(|_| flat_surface(Color::from_rgb8(17, 22, 32), 10.0.into()));

            bezel_col = bezel_col.push(console_hud);
            bezel_col.into()
        } else {
            container(
                text(if is_guest {
                    format!(
                        "正在连接房主画面（{}）…",
                        snap.netplay.target_addr.as_deref().unwrap_or("联机房间")
                    )
                } else {
                    "正在启动游戏画面…".into()
                })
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
                text("QuickAgent 纯 Rust 复古游戏机")
                    .size(20.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(244, 234, 213)),
                text("内置 FC 红白机 + GBA 掌机 + FBNeo 街机三核 · xBRZ 4× 高清滤镜 · 1P~4P OpenVPN 联机 · 全游戏本地存档")
                    .size(12.2)
                    .line_height(1.5)
                    .shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(148, 163, 184)),
                row![
                    primary_pill("选择卡带文件夹", p, Message::Nes(NesMessage::PickLibraryDir)),
                    button(
                        text("单选卡带文件")
                            .size(11.6)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(244, 234, 213)),
                    )
                    .padding([6, 15])
                    .style(flat_button(
                        burgundy,
                        burgundy.scale_alpha(0.85),
                        Color::WHITE,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::Nes(NesMessage::PickRom)),
                    button(
                        text("演示卡带")
                            .size(11.6)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(203, 213, 225)),
                    )
                    .padding([6, 14])
                    .style(flat_button(
                        Color::from_rgb8(26, 33, 46),
                        Color::from_rgb8(36, 45, 62),
                        Color::WHITE,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::Nes(NesMessage::LoadDemo)),
                    button(
                        text("加入联机房间")
                            .size(11.6)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb8(110, 231, 183)),
                    )
                    .padding([6, 14])
                    .style(flat_button(
                        Color::from_rgba8(16, 185, 129, 0.22),
                        Color::from_rgba8(16, 185, 129, 0.34),
                        Color::WHITE,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::Nes(NesMessage::NetplayToggleJoinForm)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text("支持 .nes / .gba / .zip 及无后缀卡带，直接拖入窗口即可自动切核启动")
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

    // Compute aspect-fitted console bezel dimensions so GBA (3:2) / FC (4:3) hugs the screen
    // tightly on the Pure-Paper canvas without huge dead black bars above and below.
    let screen_stage: Element<'a, Message> = if snap.loaded && st.frame_handle.is_some() {
        let win_w = app.window_width.max(960.0);
        let win_h = app.window_height.max(600.0);
        let mut avail_w = win_w - 48.0 - 36.0;
        if !st.cinema_mode {
            avail_w -= 288.0 + 16.0;
            if st.library_open {
                avail_w -= 264.0 + 16.0;
            }
        }
        let avail_h = (win_h - 56.0 - 20.0).max(240.0);
        let avail_w = avail_w.max(320.0);
        let aspect = if is_arcade && st.frame_size.0 > 0 && st.frame_size.1 > 0 {
            ((st.frame_size.0 as f32) / (st.frame_size.1 as f32)).clamp(0.65, 2.1)
        } else if is_gba {
            240.0 / 160.0
        } else {
            4.0 / 3.0
        };
        let chrome_w = 24.0;
        let chrome_h = if snap.paused { 90.0 } else { 64.0 };
        let max_img_w = (avail_w - chrome_w).max(240.0);
        let max_img_h = (avail_h - chrome_h).max(160.0);
        let img_w = max_img_w.min(max_img_h * aspect);
        let img_h = img_w / aspect;

        let bezel = container(screen_content)
            .width(Length::Fixed((img_w + chrome_w).round()))
            .height(Length::Fixed((img_h + chrome_h).round()))
            .padding(12)
            .style(move |_| iced::widget::container::Style {
                background: Some(Color::from_rgb8(11, 14, 20).into()),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 18.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.03, 0.06, 0.11, if is_dark { 0.42 } else { 0.14 }),
                    offset: Vector::new(0.0, 6.0),
                    blur_radius: 22.0,
                },
                ..iced::widget::container::Style::default()
            });

        container(bezel)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    } else {
        container(screen_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(12)
            .style(move |_| iced::widget::container::Style {
                background: Some(Color::from_rgb8(11, 14, 20).into()),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 18.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.03, 0.06, 0.11, if is_dark { 0.42 } else { 0.14 }),
                    offset: Vector::new(0.0, 6.0),
                    blur_radius: 22.0,
                },
                ..iced::widget::container::Style::default()
            })
            .into()
    };

    // 3. Right Control & Netplay Rail (borderless soft-shadow cards, 58px bottom clearance for AI FAB)
    let card_style = move |_: &_| {
        flat_surface(p.bg_paper, 16.0.into()).shadow(card_shadow(is_dark))
    };

    // Card A: Instant Save-State Slots (active dot + disabled empty Load)
    let mut slots_col = column![
        row![
            text("即时存档")
                .size(13.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            space::horizontal(),
            text("F5 存 · F8 读")
                .size(10.5)
                .font(mono_font())
                .color(ink3),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(8);

    for slot in 0..4 {
        let has_data = snap.save_slots[slot];
        let load_btn = button(
            text("读取")
                .size(11.0)
                .font(if has_data { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if has_data { brand_deep } else { ink4 }),
        )
        .padding([4, 11])
        .style(flat_button(
            if has_data { p.brand_soft } else { p.bg_tint_solid },
            if has_data { p.bg_tint_hover } else { p.bg_tint_solid },
            if has_data { brand_deep } else { ink4 },
            capsule_cut_radius(),
        ))
        .on_press_maybe(has_data.then_some(Message::Nes(NesMessage::LoadSlot(slot))));

        let save_btn = button(
            text("保存")
                .size(11.0)
                .font(ui_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        )
        .padding([4, 11])
        .style(flat_button(
            p.bg_tint_solid,
            p.bg_tint_hover,
            ink1,
            capsule_cut_radius(),
        ))
        .on_press(Message::Nes(NesMessage::SaveSlot(slot)));

        slots_col = slots_col.push(
            row![
                leaf_dot(6.5, if has_data { brand } else { ink4 }),
                text(format!("槽位 {}", slot + 1))
                    .size(11.6)
                    .font(if has_data { semibold_font() } else { ui_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if has_data { ink1 } else { ink2 }),
                text(if has_data { "已存" } else { "空" })
                    .size(10.4)
                    .shaping(text::Shaping::Advanced)
                    .color(if has_data { brand_deep } else { ink4 }),
                space::horizontal(),
                save_btn,
                load_btn,
            ]
            .spacing(7)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }

    let save_card = container(slots_col)
        .padding(16)
        .width(Length::Fill)
        .style(card_style);

    // Card B: Visual Handheld / Console Controller Layout + Custom Keybinding Remapper
    let m1 = snap.p1_mask | st.p1_local_mask;
    let m2 = snap.p2_mask | st.p2_local_mask;
    let kb = &st.keybinds;
    let editing_kb = st.editing_keybinds;
    let rebinding = st.rebinding_action.as_deref();
    let bind_lbl = |prefix: &str, slot: &str, code: &str| -> String {
        if rebinding == Some(slot) {
            format!("{prefix} [按键…]")
        } else {
            format!("{prefix} ({})", NesKeyBindings::short_label(code))
        }
    };
    let bind_or_tap = |slot: &'static str, bit: u16| -> Message {
        if editing_kb {
            Message::Nes(NesMessage::StartRebind(slot.into()))
        } else {
            Message::Nes(NesMessage::TapButton { player: 1, bit })
        }
    };

    let edit_banner = || -> Element<'a, Message> {
        container(
            column![
                row![
                    text(if let Some(slot) = rebinding {
                        format!("请按键盘绑定「{}」…", NesKeyBindings::slot_title(slot))
                    } else {
                        "点下方任意按键后再按键盘改键".into()
                    })
                    .size(10.3)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
                    space::horizontal(),
                    combo_chip_btn(
                        "恢复默认",
                        false,
                        ink2,
                        p,
                        Message::Nes(NesMessage::ResetKeybinds),
                    ),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
                row![
                    combo_chip_btn(
                        bind_lbl("连发B", "turbo_b", &kb.turbo_b),
                        rebinding == Some("turbo_b"),
                        burgundy,
                        p,
                        Message::Nes(NesMessage::StartRebind("turbo_b".into())),
                    ),
                    combo_chip_btn(
                        bind_lbl("连发A", "turbo_a", &kb.turbo_a),
                        rebinding == Some("turbo_a"),
                        brand_deep,
                        p,
                        Message::Nes(NesMessage::StartRebind("turbo_a".into())),
                    ),
                ]
                .spacing(6),
            ]
            .spacing(6),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.brand_soft, 10.0.into()))
        .into()
    };

    let keys_body: Element<'a, Message> = if is_arcade {
        let dpad = mini_dpad(kb, editing_kb, rebinding, m1, amber, p);
        arcade_pad::view_arcade_pad(app, p, dpad)
    } else if is_gba {
        let mut gba_col = column![
            row![
                text("GBA 掌机键位")
                    .size(13.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                pill(
                    if editing_kb { "完成改键" } else { "改键" },
                    editing_kb,
                    p,
                    Message::Nes(NesMessage::ToggleEditKeybinds),
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                action_pad_btn(
                    bind_lbl("L", "l", &kb.l),
                    rebinding == Some("l") || (m1 & NES_BTN_L) != 0,
                    indigo,
                    p,
                    bind_or_tap("l", NES_BTN_L),
                ),
                space::horizontal(),
                action_pad_btn(
                    bind_lbl("R", "r", &kb.r),
                    rebinding == Some("r") || (m1 & NES_BTN_R) != 0,
                    indigo,
                    p,
                    bind_or_tap("r", NES_BTN_R),
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                mini_dpad(kb, editing_kb, rebinding, m1, indigo, p),
                space::horizontal(),
                row![
                    action_pad_btn(
                        bind_lbl("B", "b", &kb.b),
                        rebinding == Some("b") || (m1 & NES_BTN_B) != 0,
                        indigo,
                        p,
                        bind_or_tap("b", NES_BTN_B),
                    ),
                    action_pad_btn(
                        bind_lbl("A", "a", &kb.a),
                        rebinding == Some("a") || (m1 & NES_BTN_A) != 0,
                        brand,
                        p,
                        bind_or_tap("a", NES_BTN_A),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                space::horizontal(),
                action_pad_btn(
                    bind_lbl("SELECT", "select", &kb.select),
                    rebinding == Some("select") || (m1 & NES_BTN_SELECT) != 0,
                    indigo,
                    p,
                    bind_or_tap("select", NES_BTN_SELECT),
                ),
                action_pad_btn(
                    bind_lbl("START", "start", &kb.start),
                    rebinding == Some("start") || (m1 & NES_BTN_START) != 0,
                    brand,
                    p,
                    bind_or_tap("start", NES_BTN_START),
                ),
                space::horizontal(),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(10);
        if editing_kb {
            gba_col = gba_col.push(edit_banner());
        }
        gba_col.into()
    } else {
        let mut fc_col = column![
            row![
                text("FC 手柄")
                    .size(13.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                pill(
                    if st.easy_combo_mode {
                        "绝招 开"
                    } else {
                        "绝招"
                    },
                    st.easy_combo_mode,
                    p,
                    Message::Nes(NesMessage::ToggleEasyCombo),
                ),
                pill(
                    if editing_kb { "完成" } else { "改键" },
                    editing_kb,
                    p,
                    Message::Nes(NesMessage::ToggleEditKeybinds),
                ),
            ]
            .spacing(5)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                mini_dpad(kb, editing_kb, rebinding, m1, burgundy, p),
                space::horizontal(),
                row![
                    action_pad_btn(
                        bind_lbl("B", "b", &kb.b),
                        rebinding == Some("b") || (m1 & NES_BTN_B) != 0,
                        burgundy,
                        p,
                        bind_or_tap("b", NES_BTN_B),
                    ),
                    action_pad_btn(
                        bind_lbl("A", "a", &kb.a),
                        rebinding == Some("a") || (m1 & NES_BTN_A) != 0,
                        brand,
                        p,
                        bind_or_tap("a", NES_BTN_A),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                space::horizontal(),
                action_pad_btn(
                    bind_lbl("SEL", "select", &kb.select),
                    rebinding == Some("select") || (m1 & NES_BTN_SELECT) != 0,
                    burgundy,
                    p,
                    bind_or_tap("select", NES_BTN_SELECT),
                ),
                action_pad_btn(
                    bind_lbl("START", "start", &kb.start),
                    rebinding == Some("start") || (m1 & NES_BTN_START) != 0,
                    brand,
                    p,
                    bind_or_tap("start", NES_BTN_START),
                ),
                space::horizontal(),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(10);

        if st.easy_combo_mode || editing_kb {
            let combo_label = |name: &str, slot: &str, code: &str| -> String {
                if rebinding == Some(slot) {
                    format!("[按键…] {name}")
                } else {
                    format!("{} {name}", NesKeyBindings::short_label(code))
                }
            };
            let combo_msg = |slot: &'static str, macro_name: &'static str| -> Message {
                if editing_kb {
                    Message::Nes(NesMessage::StartRebind(slot.into()))
                } else {
                    Message::Nes(NesMessage::TriggerMacro(macro_name.into()))
                }
            };
            fc_col = fc_col.push(
                container(
                    column![
                        row![
                            text("一键绝招（内存监测 · 自动朝向）")
                                .size(10.3)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                            space::horizontal(),
                            combo_chip_btn(
                                combo_label("跳", "combo_jump", &kb.combo_jump),
                                rebinding == Some("combo_jump"),
                                ink2,
                                p,
                                combo_msg("combo_jump", "jump"),
                            ),
                        ]
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                        row![
                            combo_chip_btn(
                                combo_label("旋风脚", "combo_hurricane", &kb.combo_hurricane),
                                rebinding == Some("combo_hurricane"),
                                brand_deep,
                                p,
                                combo_msg("combo_hurricane", "hurricane"),
                            ),
                            combo_chip_btn(
                                combo_label("大点炮", "combo_knee", &kb.combo_knee),
                                rebinding == Some("combo_knee"),
                                burgundy,
                                p,
                                combo_msg("combo_knee", "hyper_knee"),
                            ),
                            combo_chip_btn(
                                combo_label("升龙拳", "combo_uppercut", &kb.combo_uppercut),
                                rebinding == Some("combo_uppercut"),
                                indigo,
                                p,
                                combo_msg("combo_uppercut", "hyper_uppercut"),
                            ),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    ]
                    .spacing(6),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(move |_| flat_surface(p.brand_soft, 10.0.into())),
            );
        }

        if editing_kb {
            fc_col = fc_col.push(edit_banner());
        }

        fc_col = fc_col.push(
            row![
                text(format!(
                    "连发 {}/{} · 2P 方向键 , .",
                    NesKeyBindings::short_label(&kb.turbo_b),
                    NesKeyBindings::short_label(&kb.turbo_a)
                ))
                .size(10.0)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
                space::horizontal(),
                keycap("↑", (m2 & NES_BTN_UP) != 0, mint, 20.0, p),
                keycap("↓", (m2 & NES_BTN_DOWN) != 0, mint, 20.0, p),
                keycap("←", (m2 & NES_BTN_LEFT) != 0, mint, 20.0, p),
                keycap("→", (m2 & NES_BTN_RIGHT) != 0, mint, 20.0, p),
            ]
            .spacing(3)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
        fc_col.into()
    };

    let keys_card = container(keys_body)
        .padding(16)
        .width(Length::Fill)
        .style(card_style);

    // Card C: 1P~4P + Spectator Isolated LAN / OpenVPN Netplay Room Card
    let netplay_card = netplay_card::view_netplay_card(app, p);

    // Card D: Compact Cartridge Quick Actions (keeps low-frequency actions off the topbar)
    let cartridge_actions_card = container(
        row![
            button(
                container(
                    text("插入卡带")
                        .size(11.5)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                )
                .width(Length::Fill)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 10])
            .style(flat_button(
                p.bg_tint_solid,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::Nes(NesMessage::PickRom)),
            if snap.loaded && !is_guest {
                button(
                    container(
                        text("弹出卡带")
                            .size(11.5)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(flat_button(
                    p.coral_soft,
                    p.bg_tint_hover,
                    coral,
                    capsule_cut_radius(),
                ))
                .on_press(Message::Nes(NesMessage::UnloadRom))
            } else {
                button(
                    container(
                        text("演示卡带")
                            .size(11.5)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    )
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(flat_button(
                    p.brand_soft,
                    p.bg_tint_hover,
                    brand_deep,
                    capsule_cut_radius(),
                ))
                .on_press(Message::Nes(NesMessage::LoadDemo))
            },
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(12)
    .width(Length::Fill)
    .style(card_style);

    let mut side_col = if is_guest {
        column![netplay_card, keys_card]
            .spacing(12)
            .width(Length::Fill)
    } else if is_host || st.netplay_join_open {
        column![netplay_card, save_card, keys_card, cartridge_actions_card]
            .spacing(12)
            .width(Length::Fill)
    } else {
        column![save_card, keys_card, netplay_card, cartridge_actions_card]
            .spacing(12)
            .width(Length::Fill)
    };

    if let Some(err) = st.error.as_deref() {
        side_col = side_col.push(
            container(
                column![
                    row![
                        text("无法打开卡带")
                            .size(11.8)
                            .font(bold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                        space::horizontal(),
                        button(
                            text("关闭")
                                .size(10.5)
                                .shaping(text::Shaping::Advanced)
                                .color(coral),
                        )
                        .padding([2, 8])
                        .style(flat_button(
                            p.bg_paper,
                            p.bg_tint_hover,
                            coral,
                            capsule_cut_radius(),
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
                .spacing(6),
            )
            .padding(12)
            .width(Length::Fill)
            .style(move |_| flat_surface(p.coral_soft, 14.0.into())),
        );
    } else if !snap.loaded
        && let Some(note) = snap.notice.as_deref()
    {
        side_col = side_col.push(
            text(note)
                .size(11.0)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }

    let side_rail = container(
        paper_scroll(
            side_col.padding(Padding {
                top: 2.0,
                right: 2.0,
                bottom: 58.0,
                left: 2.0,
            }),
            p,
        ),
    )
    .width(Length::Fixed(288.0))
    .height(Length::Fill);

    let body: Element<'a, Message> = if st.cinema_mode {
        container(screen_stage)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else if st.library_open {
        row![
            library_rail::view_library_rail(app, p),
            screen_stage,
            side_rail
        ]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        row![screen_stage, side_rail]
            .spacing(16)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    column![
        topbar,
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 4.0,
                right: 18.0,
                bottom: 16.0,
                left: 18.0,
            }),
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

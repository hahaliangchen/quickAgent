//! Pure-Paper 1P~4P + Spectator LAN / OpenVPN Netplay Room Card for Retro Console Studio.
//!
//! Supports three clean states:
//! - Solo (`mode == "off"`): 1-click Host Room (optional PIN) or inline Join Room form
//! - Host (`mode == "host"`): isolated port badge, VPN-first / LAN IP address list with 1-click copy,
//!   browser `/pad` link, and interactive 1P~4P / Spectator seat management & swap
//! - Guest (`mode == "guest"`): live seat & RTT indicator, 1-click seat switch (`1P~4P` / `观战`),
//!   online player roster, and 1-click Leave back to solo mode

use crate::state::{AppRuntime, Message, NesMessage};
use crate::theme::{Palette, capsule_cut_radius, flat_button, flat_surface, rgba};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Shadow, Vector};

fn card_shadow(is_dark: bool) -> Shadow {
    Shadow {
        color: Color::from_rgba(0.05, 0.09, 0.14, if is_dark { 0.28 } else { 0.06 }),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 12.0,
    }
}

fn mini_pill<'a>(
    label: impl Into<String>,
    active: bool,
    accent: Color,
    accent_bg: Color,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    button(
        text(label.into())
            .size(10.3)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { accent } else { ink2 }),
    )
    .padding([4, 9])
    .style(flat_button(
        if active { accent_bg } else { p.bg_tint_solid },
        p.bg_tint_hover,
        if active { accent } else { ink1 },
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn seat_label(seat: u8) -> String {
    if (1..=4).contains(&seat) {
        format!("{seat}P")
    } else {
        "观战".into()
    }
}

fn input_style(p: Palette) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_col = match status {
            text_input::Status::Focused { .. } => rgba(p.brand),
            _ => p.bg_tint_hover,
        };
        text_input::Style {
            background: p.bg_tint_solid.into(),
            border: Border {
                color: border_col,
                width: 1.0,
                radius: 10.0.into(),
            },
            icon: rgba(p.ink_3),
            placeholder: rgba(p.ink_4),
            value: rgba(p.ink_1),
            selection: p.brand_soft,
        }
    }
}

fn seat_selector_row<'a>(
    current_seat: u8,
    max_players: u8,
    p: Palette,
    make_msg: impl Fn(u8) -> Message,
) -> Element<'a, Message> {
    let brand_deep = rgba(p.brand_deep);
    let indigo = Color::from_rgb8(91, 97, 214);
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    for s in 1..=max_players.clamp(1, 4) {
        r = r.push(mini_pill(
            format!("{s}P"),
            current_seat == s,
            brand_deep,
            p.brand_soft,
            p,
            make_msg(s),
        ));
    }
    r = r.push(mini_pill(
        "观战",
        current_seat == 0,
        indigo,
        Color::from_rgba8(91, 97, 214, 0.14),
        p,
        make_msg(0),
    ));
    r.into()
}

pub fn view_netplay_card<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.nes_studio;
    let np = &st.snapshot.netplay;
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let mint = Color::from_rgb8(16, 185, 129);
    let indigo = Color::from_rgb8(91, 97, 214);

    let card_style = move |_: &_| {
        flat_surface(p.bg_paper, 16.0.into()).shadow(card_shadow(is_dark))
    };

    let content: Element<'a, Message> = match np.mode.as_str() {
        "host" => {
            let mut col = column![
                row![
                    text("联机房间 · 房主")
                        .size(12.8)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    container(
                        text(format!(":{}", np.port))
                            .size(10.2)
                            .font(mono_font())
                            .color(brand_deep),
                    )
                    .padding([2, 8])
                    .style(move |_| flat_surface(p.brand_soft, capsule_cut_radius())),
                    mini_pill(
                        "关闭",
                        true,
                        coral,
                        p.coral_soft,
                        p,
                        Message::Nes(NesMessage::NetplayStopHost),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
                text(if let Some(ref pin) = np.pin {
                    format!("仅暴露游戏路由 · PIN：{pin} · 关房即释放端口")
                } else {
                    "仅暴露游戏路由（/pad 与 /ws）· 关房即释放端口".into()
                })
                .size(10.4)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            ]
            .spacing(8);

            // Address list (VPN prioritized first, then LAN)
            let mut addr_col = column![].spacing(6).width(Length::Fill);
            for addr in np.addresses.iter().take(4) {
                let is_vpn = addr.kind == "vpn";
                let tag_text = if is_vpn { "VPN" } else { "LAN" };
                let tag_col = if is_vpn { mint } else { indigo };
                let tag_bg = if is_vpn {
                    Color::from_rgba8(16, 185, 129, if is_dark { 0.24 } else { 0.13 })
                } else {
                    Color::from_rgba8(91, 97, 214, if is_dark { 0.24 } else { 0.12 })
                };
                let host_port = addr.host_port.clone();
                let pad_url = addr.pad_url.clone();
                let pad_url_open = addr.pad_url.clone();
                addr_col = addr_col.push(
                    container(
                        column![
                            row![
                                container(
                                    text(tag_text)
                                        .size(9.5)
                                        .font(bold_font())
                                        .color(tag_col),
                                )
                                .padding([2, 6])
                                .style(move |_| flat_surface(tag_bg, capsule_cut_radius())),
                                text(truncate_display_units(&addr.host_port, 22))
                                    .size(10.8)
                                    .font(mono_font())
                                    .wrapping(text::Wrapping::None)
                                    .color(ink1),
                                space::horizontal(),
                                text(truncate_display_units(&addr.interface, 10))
                                    .size(9.5)
                                    .wrapping(text::Wrapping::None)
                                    .color(ink3),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                            row![
                                mini_pill(
                                    "复制房号",
                                    true,
                                    brand_deep,
                                    p.brand_soft,
                                    p,
                                    Message::Nes(NesMessage::NetplayCopyText {
                                        text: host_port,
                                        label: "桌面联机地址".into(),
                                    }),
                                ),
                                mini_pill(
                                    "网页手柄",
                                    false,
                                    ink2,
                                    p.bg_tint_solid,
                                    p,
                                    Message::Nes(NesMessage::NetplayCopyText {
                                        text: pad_url,
                                        label: "网页手柄链接".into(),
                                    }),
                                ),
                                mini_pill(
                                    "预览",
                                    false,
                                    ink2,
                                    p.bg_tint_solid,
                                    p,
                                    Message::Nes(NesMessage::NetplayOpenUrl(pad_url_open)),
                                ),
                            ]
                            .spacing(5),
                        ]
                        .spacing(6),
                    )
                    .padding([7, 9])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                );
            }
            col = col.push(addr_col);

            // Seat table: Host + online peers with 1-click swap / spectator rotation
            let mut seats_col = column![
                row![
                    text(format!("在线座位（{} 人在线）", np.peers.len() + 1))
                        .size(11.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    space::horizontal(),
                    text(format!("最多 {}P", np.max_players))
                        .size(10.0)
                        .font(mono_font())
                        .color(ink3),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
                container(
                    column![
                        row![
                            text("我（房主）")
                                .size(11.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink1),
                            space::horizontal(),
                            text(seat_label(np.host_seat))
                                .size(10.2)
                                .font(mono_font())
                                .color(brand_deep),
                        ]
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                        seat_selector_row(np.host_seat, np.max_players, p, |s| {
                            Message::Nes(NesMessage::NetplayAssignSeat {
                                target: "host".into(),
                                seat: s,
                            })
                        }),
                    ]
                    .spacing(5),
                )
                .padding([6, 8])
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
            ]
            .spacing(6);

            if np.peers.is_empty() {
                seats_col = seats_col.push(
                    text("把上方 VPN / 局域网房号发给同事，桌面端「加入联机」或浏览器打开即可同屏")
                        .size(10.4)
                        .line_height(1.4)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
            } else {
                for peer in &np.peers {
                    let pid = peer.peer_id.clone();
                    let kind_lbl = if peer.client_kind == "desktop" {
                        "桌面"
                    } else {
                        "网页"
                    };
                    seats_col = seats_col.push(
                        container(
                            column![
                                row![
                                    text(truncate_display_units(&peer.name, 14))
                                        .size(11.0)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink1),
                                    text(format!("· {kind_lbl}"))
                                        .size(9.8)
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink3),
                                    space::horizontal(),
                                    text(seat_label(peer.seat))
                                        .size(10.2)
                                        .font(mono_font())
                                        .color(if peer.seat > 0 { brand_deep } else { indigo }),
                                ]
                                .spacing(4)
                                .align_y(Alignment::Center)
                                .width(Length::Fill),
                                seat_selector_row(peer.seat, np.max_players, p, move |s| {
                                    Message::Nes(NesMessage::NetplayAssignSeat {
                                        target: pid.clone(),
                                        seat: s,
                                    })
                                }),
                            ]
                            .spacing(5),
                        )
                        .padding([6, 8])
                        .width(Length::Fill)
                        .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                    );
                }
            }
            col = col.push(seats_col);
            col.into()
        }
        "guest" => {
            let conn_badge = match np.connection_state.as_str() {
                "connected" => {
                    if let Some(ms) = np.rtt_ms {
                        format!("{} · {}ms", seat_label(np.my_seat), ms)
                    } else {
                        format!("{} 已连", seat_label(np.my_seat))
                    }
                }
                "reconnecting" => "重连中…".into(),
                "connecting" => "连接中…".into(),
                _ => "未连接".into(),
            };
            let is_conn = np.connection_state == "connected";
            let mut col = column![
                row![
                    text("桌面联机 · 访客")
                        .size(12.8)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    container(
                        text(conn_badge)
                            .size(10.0)
                            .font(semibold_font())
                            .color(if is_conn { brand_deep } else { coral }),
                    )
                    .padding([2, 8])
                    .style(move |_| flat_surface(
                        if is_conn { p.brand_soft } else { p.coral_soft },
                        capsule_cut_radius(),
                    )),
                    mini_pill(
                        "退出",
                        true,
                        coral,
                        p.coral_soft,
                        p,
                        Message::Nes(NesMessage::NetplayLeave),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
                text(format!(
                    "房间：{} · 本机 P1 键位自动映射为 {}",
                    np.target_addr.as_deref().unwrap_or("-"),
                    seat_label(np.my_seat)
                ))
                .size(10.6)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
                text("画质滤镜（xBRZ 4×）与静音均在本机独立生效")
                    .size(10.1)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                row![
                    text("切换座位")
                        .size(10.6)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    space::horizontal(),
                    seat_selector_row(np.my_seat, np.max_players, p, |s| {
                        Message::Nes(NesMessage::NetplayRequestSeat(s))
                    }),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            ]
            .spacing(8);

            if let Some(ref err) = np.last_error {
                col = col.push(
                    container(
                        text(err)
                            .size(10.5)
                            .line_height(1.4)
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .padding([6, 9])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.coral_soft, 10.0.into())),
                );
            }

            // Show current room roster
            let mut roster = column![
                text(format!("房间玩家（共 {} 人）", np.peers.len() + 1))
                    .size(10.6)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                row![
                    text("房主")
                        .size(10.6)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    text(seat_label(np.host_seat))
                        .size(10.2)
                        .font(mono_font())
                        .color(brand_deep),
                ]
                .width(Length::Fill),
            ]
            .spacing(4);
            for peer in &np.peers {
                let is_me = np.my_peer_id.as_deref() == Some(peer.peer_id.as_str());
                roster = roster.push(
                    row![
                        text(if is_me {
                            format!("{}（我）", truncate_display_units(&peer.name, 12))
                        } else {
                            truncate_display_units(&peer.name, 14)
                        })
                        .size(10.6)
                        .font(if is_me { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if is_me { brand_deep } else { ink2 }),
                        space::horizontal(),
                        text(seat_label(peer.seat))
                            .size(10.2)
                            .font(mono_font())
                            .color(if peer.seat > 0 { brand_deep } else { indigo }),
                    ]
                    .width(Length::Fill),
                );
            }
            col = col.push(
                container(roster)
                    .padding([7, 9])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
            );
            col.into()
        }
        _ => {
            let mut col = column![
                row![
                    text("多人联机房间")
                        .size(12.8)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    container(
                        text("1P~4P · 隔离端口")
                            .size(9.8)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([2, 8])
                    .style(move |_| flat_surface(p.bg_tint_solid, capsule_cut_radius())),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
                text("支持 OpenVPN / 局域网桌面直连与网页手柄；主服务不对外暴露")
                    .size(10.6)
                    .line_height(1.4)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                row![
                    text_input("可选 PIN (4~6位)", &st.netplay_host_pin)
                        .on_input(|v| Message::Nes(NesMessage::NetplayHostPinChanged(v)))
                        .size(11.0)
                        .padding([6, 9])
                        .width(Length::Fill)
                        .style(input_style(p)),
                    text_input("端口(自动)", &st.netplay_host_port)
                        .on_input(|v| Message::Nes(NesMessage::NetplayHostPortChanged(v)))
                        .size(11.0)
                        .padding([6, 9])
                        .width(Length::Fixed(86.0))
                        .style(input_style(p)),
                ]
                .spacing(6)
                .width(Length::Fill),
                row![
                    button(
                        container(
                            text("开启多人联机")
                                .size(11.4)
                                .font(semibold_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(p.brand_ink),
                        )
                        .width(Length::Fill)
                        .align_x(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([7, 10])
                    .style(flat_button(
                        brand,
                        brand_deep,
                        p.brand_ink,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::Nes(NesMessage::NetplayStartHost)),
                    button(
                        container(
                            text(if st.netplay_join_open {
                                "收起加入"
                            } else {
                                "加入联机"
                            })
                            .size(11.4)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(if st.netplay_join_open { brand_deep } else { ink1 }),
                        )
                        .width(Length::Fill)
                        .align_x(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([7, 10])
                    .style(flat_button(
                        if st.netplay_join_open {
                            p.brand_soft
                        } else {
                            p.bg_tint_solid
                        },
                        p.bg_tint_hover,
                        ink1,
                        capsule_cut_radius(),
                    ))
                    .on_press(Message::Nes(NesMessage::NetplayToggleJoinForm)),
                ]
                .spacing(8)
                .width(Length::Fill),
            ]
            .spacing(8);

            if st.netplay_join_open {
                col = col.push(
                    container(
                        column![
                            text("加入房主房间（桌面端直连）")
                                .size(10.8)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(brand_deep),
                            text_input("房主地址，如 10.10.10.120:49321", &st.netplay_join_addr)
                                .on_input(|v| Message::Nes(NesMessage::NetplayJoinAddrChanged(v)))
                                .on_submit(Message::Nes(NesMessage::NetplayJoin))
                                .size(11.2)
                                .padding([6, 9])
                                .width(Length::Fill)
                                .style(input_style(p)),
                            row![
                                text_input("PIN (可选)", &st.netplay_join_pin)
                                    .on_input(|v| {
                                        Message::Nes(NesMessage::NetplayJoinPinChanged(v))
                                    })
                                    .on_submit(Message::Nes(NesMessage::NetplayJoin))
                                    .size(11.0)
                                    .padding([6, 9])
                                    .width(Length::Fill)
                                    .style(input_style(p)),
                                text_input("昵称 (可选)", &st.netplay_nick)
                                    .on_input(|v| Message::Nes(NesMessage::NetplayNickChanged(v)))
                                    .on_submit(Message::Nes(NesMessage::NetplayJoin))
                                    .size(11.0)
                                    .padding([6, 9])
                                    .width(Length::Fill)
                                    .style(input_style(p)),
                            ]
                            .spacing(6)
                            .width(Length::Fill),
                            button(
                                container(
                                    text("连接并加入座位")
                                        .size(11.2)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(p.brand_ink),
                                )
                                .width(Length::Fill)
                                .align_x(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding([7, 10])
                            .style(flat_button(
                                brand,
                                brand_deep,
                                p.brand_ink,
                                capsule_cut_radius(),
                            ))
                            .on_press(Message::Nes(NesMessage::NetplayJoin)),
                        ]
                        .spacing(7),
                    )
                    .padding(10)
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.brand_soft, 12.0.into())),
                );
            }
            col.into()
        }
    };

    container(content)
        .padding(15)
        .width(Length::Fill)
        .style(card_style)
        .into()
}

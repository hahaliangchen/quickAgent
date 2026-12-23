//! Arcade 6-Button Fightstick Layout + One-Key Special Macros (KOF / KOV / CPS) + Coin/Start
//! with live 68000 RAM auto-facing indicator & full visual keybinding remapper.

use crate::state::{
    AppRuntime, Message, NES_BTN_A, NES_BTN_B, NES_BTN_COIN, NES_BTN_DOWN, NES_BTN_L,
    NES_BTN_LEFT, NES_BTN_R, NES_BTN_RIGHT, NES_BTN_SELECT, NES_BTN_START, NES_BTN_UP, NES_BTN_X,
    NES_BTN_Y, NesKeyBindings, NesMessage,
};
use crate::theme::{Palette, capsule_cut_radius, flat_button, flat_surface, rgba};
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};

fn pill_btn<'a>(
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
            .size(11.0)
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
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn arc_btn<'a>(
    label: impl Into<String>,
    active: bool,
    accent: Color,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);
    button(
        text(label.into())
            .size(10.2)
            .font(mono_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { Color::WHITE } else { ink2 }),
    )
    .padding([5, 9])
    .style(flat_button(
        if active { accent } else { p.bg_tint_solid },
        if active { accent } else { p.bg_tint_hover },
        if active { Color::WHITE } else { ink2 },
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn macro_chip<'a>(
    label: impl Into<String>,
    highlighted: bool,
    accent: Color,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    button(
        text(label.into())
            .size(10.0)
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

pub fn arcade_family_kind(rom_name: &str) -> &'static str {
    let lower = rom_name.to_ascii_lowercase();
    if lower.contains("kof") || lower.contains("kf2k") || rom_name.contains("拳皇") {
        "kof"
    } else if lower.contains("kov")
        || lower.contains("orleg")
        || lower.contains("olds")
        || lower.contains("dino")
        || lower.contains("wof")
        || lower.contains("captcomm")
        || lower.contains("knights")
        || rom_name.contains("三国战纪")
        || rom_name.contains("西游释厄传")
        || rom_name.contains("恐龙快打")
        || rom_name.contains("吞食天地")
        || rom_name.contains("名将")
    {
        "kov"
    } else {
        "generic"
    }
}

pub fn view_arcade_pad<'a>(
    app: &'a AppRuntime,
    p: Palette,
    dpad_elem: Element<'a, Message>,
) -> Element<'a, Message> {
    let st = &app.nes_studio;
    let snap = &st.snapshot;
    let kb = &st.keybinds;
    let editing = st.editing_keybinds;
    let rebinding = st.rebinding_action.as_deref();
    let m1 = snap.p1_mask | st.p1_local_mask;

    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let amber = Color::from_rgb8(217, 119, 6);
    let burgundy = Color::from_rgb8(176, 36, 54);
    let indigo = Color::from_rgb8(91, 97, 214);

    let bind_lbl = |prefix: &str, slot: &str, code: &str| -> String {
        if rebinding == Some(slot) {
            format!("{prefix} [?]")
        } else {
            format!("{prefix} ({})", NesKeyBindings::short_label(code))
        }
    };
    let bind_or_tap = |slot: &'static str, bit: u16| -> Message {
        if editing {
            Message::Nes(NesMessage::StartRebind(slot.into()))
        } else {
            Message::Nes(NesMessage::TapButton { player: 1, bit })
        }
    };

    let mut col = column![
        row![
            text("街机 6键摇杆")
                .size(13.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            space::horizontal(),
            pill_btn(
                if st.easy_combo_mode { "必杀 开" } else { "必杀" },
                st.easy_combo_mode,
                p,
                Message::Nes(NesMessage::ToggleEasyCombo),
            ),
            pill_btn(
                if editing { "完成" } else { "改键" },
                editing,
                p,
                Message::Nes(NesMessage::ToggleEditKeybinds),
            ),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        row![
            dpad_elem,
            space::horizontal(),
            column![
                row![
                    arc_btn(
                        bind_lbl("A", "b", &kb.b),
                        rebinding == Some("b") || (m1 & NES_BTN_B) != 0,
                        burgundy,
                        p,
                        bind_or_tap("b", NES_BTN_B),
                    ),
                    arc_btn(
                        bind_lbl("B", "a", &kb.a),
                        rebinding == Some("a") || (m1 & NES_BTN_A) != 0,
                        brand,
                        p,
                        bind_or_tap("a", NES_BTN_A),
                    ),
                ]
                .spacing(5),
                row![
                    arc_btn(
                        bind_lbl("C", "turbo_b", &kb.turbo_b),
                        rebinding == Some("turbo_b") || (m1 & NES_BTN_Y) != 0,
                        indigo,
                        p,
                        bind_or_tap("turbo_b", NES_BTN_Y),
                    ),
                    arc_btn(
                        bind_lbl("D", "turbo_a", &kb.turbo_a),
                        rebinding == Some("turbo_a") || (m1 & NES_BTN_X) != 0,
                        amber,
                        p,
                        bind_or_tap("turbo_a", NES_BTN_X),
                    ),
                ]
                .spacing(5),
                row![
                    arc_btn(
                        bind_lbl("5", "l", &kb.l),
                        rebinding == Some("l") || (m1 & NES_BTN_L) != 0,
                        ink2,
                        p,
                        bind_or_tap("l", NES_BTN_L),
                    ),
                    arc_btn(
                        bind_lbl("6", "r", &kb.r),
                        rebinding == Some("r") || (m1 & NES_BTN_R) != 0,
                        ink2,
                        p,
                        bind_or_tap("r", NES_BTN_R),
                    ),
                ]
                .spacing(5),
            ]
            .spacing(5)
            .align_x(Alignment::End),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        row![
            space::horizontal(),
            arc_btn(
                bind_lbl("投币", "coin", &kb.coin),
                rebinding == Some("coin") || (m1 & (NES_BTN_COIN | NES_BTN_SELECT)) != 0,
                amber,
                p,
                if editing {
                    Message::Nes(NesMessage::StartRebind("coin".into()))
                } else {
                    Message::Nes(NesMessage::TriggerMacro("arcade_coin".into()))
                },
            ),
            arc_btn(
                bind_lbl("START", "start", &kb.start),
                rebinding == Some("start") || (m1 & NES_BTN_START) != 0,
                brand,
                p,
                bind_or_tap("start", NES_BTN_START),
            ),
            space::horizontal(),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(9);

    if st.easy_combo_mode || editing {
        let fam = arcade_family_kind(&snap.rom_name);
        let facing_txt = if snap.p1_facing_right {
            "自动朝向：右 →"
        } else {
            "自动朝向：← 左"
        };
        let chip_lbl = |name: &str, slot: &str, code: &str| -> String {
            if rebinding == Some(slot) {
                format!("[按键…] {name}")
            } else {
                format!("{} {name}", NesKeyBindings::short_label(code))
            }
        };
        let chip_msg = |slot: &'static str, macro_name: &'static str| -> Message {
            if editing {
                Message::Nes(NesMessage::StartRebind(slot.into()))
            } else {
                Message::Nes(NesMessage::TriggerMacro(macro_name.into()))
            }
        };

        let macro_rows: Element<'a, Message> = match fam {
            "kof" => column![
                row![
                    macro_chip(
                        chip_lbl("八稚女", "combo_hurricane", &kb.combo_hurricane),
                        rebinding == Some("combo_hurricane"),
                        burgundy,
                        p,
                        chip_msg("combo_hurricane", "kof_maiden"),
                    ),
                    macro_chip(
                        chip_lbl("大蛇薙", "combo_knee", &kb.combo_knee),
                        rebinding == Some("combo_knee"),
                        amber,
                        p,
                        chip_msg("combo_knee", "kof_orochinagi"),
                    ),
                    macro_chip(
                        chip_lbl("葵花三段", "combo_uppercut", &kb.combo_uppercut),
                        rebinding == Some("combo_uppercut"),
                        indigo,
                        p,
                        chip_msg("combo_uppercut", "kof_aoi_hana"),
                    ),
                ]
                .spacing(5),
                row![
                    macro_chip(
                        chip_lbl("ABC爆气", "combo_jump", &kb.combo_jump),
                        rebinding == Some("combo_jump"),
                        brand_deep,
                        p,
                        chip_msg("combo_jump", "kof_max"),
                    ),
                    macro_chip(
                        "AB闪避",
                        false,
                        ink2,
                        p,
                        Message::Nes(NesMessage::TriggerMacro("kof_dodge".into())),
                    ),
                ]
                .spacing(5),
            ]
            .spacing(5)
            .into(),
            "kov" => column![
                row![
                    macro_chip(
                        chip_lbl("A+B保险", "combo_hurricane", &kb.combo_hurricane),
                        rebinding == Some("combo_hurricane"),
                        burgundy,
                        p,
                        chip_msg("combo_hurricane", "kov_burst"),
                    ),
                    macro_chip(
                        chip_lbl("→→A跑攻", "combo_knee", &kb.combo_knee),
                        rebinding == Some("combo_knee"),
                        amber,
                        p,
                        chip_msg("combo_knee", "kov_dash_atk"),
                    ),
                ]
                .spacing(5),
                row![
                    macro_chip(
                        chip_lbl("切道具", "combo_uppercut", &kb.combo_uppercut),
                        rebinding == Some("combo_uppercut"),
                        indigo,
                        p,
                        chip_msg("combo_uppercut", "kov_item_next"),
                    ),
                    macro_chip(
                        chip_lbl("用道具", "combo_jump", &kb.combo_jump),
                        rebinding == Some("combo_jump"),
                        brand_deep,
                        p,
                        chip_msg("combo_jump", "kov_item_use"),
                    ),
                ]
                .spacing(5),
            ]
            .spacing(5)
            .into(),
            _ => column![
                row![
                    macro_chip(
                        chip_lbl("波动拳", "combo_hurricane", &kb.combo_hurricane),
                        rebinding == Some("combo_hurricane"),
                        brand_deep,
                        p,
                        chip_msg("combo_hurricane", "sf_hadouken"),
                    ),
                    macro_chip(
                        chip_lbl("升龙拳", "combo_knee", &kb.combo_knee),
                        rebinding == Some("combo_knee"),
                        burgundy,
                        p,
                        chip_msg("combo_knee", "sf_shoryuken"),
                    ),
                    macro_chip(
                        chip_lbl("A+B保险", "combo_uppercut", &kb.combo_uppercut),
                        rebinding == Some("combo_uppercut"),
                        amber,
                        p,
                        chip_msg("combo_uppercut", "kov_burst"),
                    ),
                ]
                .spacing(5),
            ]
            .spacing(5)
            .into(),
        };

        col = col.push(
            container(
                column![
                    row![
                        text("一键必杀（只读 68k 内存镜像）")
                            .size(10.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                        space::horizontal(),
                        text(facing_txt)
                            .size(9.6)
                            .font(mono_font())
                            .color(amber),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    macro_rows,
                ]
                .spacing(6),
            )
            .padding([8, 9])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.brand_soft, 10.0.into())),
        );
    }

    if editing {
        col = col.push(
            row![
                text(if let Some(slot) = rebinding {
                    format!("请按键盘绑定「{}」…", NesKeyBindings::slot_title(slot))
                } else {
                    "点上方任意按键后再按键盘改键".into()
                })
                .size(10.2)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
                space::horizontal(),
                macro_chip(
                    "恢复默认",
                    false,
                    ink2,
                    p,
                    Message::Nes(NesMessage::ResetKeybinds),
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }

    col = col.push(
        text(format!(
            "投币 {} / RShift · 1P~4P 联机自动生效 · F5 存档",
            NesKeyBindings::short_label(&kb.coin)
        ))
        .size(9.8)
        .shaping(text::Shaping::Advanced)
        .color(ink3),
    );

    // Silence unused imports if any button bits are only used in dpad
    let _ = (NES_BTN_UP, NES_BTN_DOWN, NES_BTN_LEFT, NES_BTN_RIGHT);
    col.into()
}

//! Searchable collapsible local ROM cartridge library rail for the Retro Console Studio.
//! Uses QuickAgent's Pure-Paper transparent list rows, borderless capsule search, and compact pill filters.

use crate::icons::{UiIcon, ui_icon};
use crate::state::{AppRuntime, Message, NesMessage};
use crate::theme::{
    Palette, borderless_input, capsule_cut_radius, flat_button, flat_surface, paper_scroll, rgba,
};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Length, Padding, Shadow, Vector};

fn mini_pill<'a>(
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
            .size(10.8)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if active { brand_deep } else { ink2 }),
    )
    .padding([4, 9])
    .style(flat_button(
        if active { p.brand_soft } else { p.bg_tint_solid },
        p.bg_tint_hover,
        if active { brand_deep } else { ink1 },
        capsule_cut_radius(),
    ))
    .on_press(msg)
    .into()
}

fn short_dir_label(dir: &str) -> String {
    let parts: Vec<&str> = dir
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() <= 2 {
        dir.to_owned()
    } else {
        format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    }
}

const LIBRARY_PAGE_SIZE: usize = 24;

pub(super) fn view_library_rail<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.nes_studio;
    let snap = &st.snapshot;
    let is_dark = app.tone.is_dark();
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ink4 = rgba(p.ink_4);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    let total = st.library_roms.len();
    let saved_total = st.library_roms.iter().filter(|r| r.has_save).count();
    let sys_filter = st.library_system_filter.as_str();

    let tokens: Vec<String> = st
        .library_query
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .collect();

    let filtered: Vec<_> = st
        .library_roms
        .iter()
        .enumerate()
        .filter(|(idx, entry)| {
            if sys_filter == "nes" && entry.system != "nes" {
                return false;
            }
            if sys_filter == "gba" && entry.system != "gba" {
                return false;
            }
            if sys_filter == "arcade" && entry.system != "arcade" {
                return false;
            }
            if st.library_only_saved && !entry.has_save {
                return false;
            }
            if tokens.is_empty() {
                return true;
            }
            if let Some(lower) = st.library_lower_names.get(*idx) {
                tokens.iter().all(|tok| lower.contains(tok))
            } else {
                let hay = entry.name.to_lowercase();
                tokens.iter().all(|tok| hay.contains(tok))
            }
        })
        .map(|(_, entry)| entry)
        .collect();

    let filtered_len = filtered.len();
    let page_count = filtered_len.div_ceil(LIBRARY_PAGE_SIZE).max(1);
    let page = st.library_page.min(page_count - 1);
    let page_start = page * LIBRARY_PAGE_SIZE;
    let page_slice = &filtered[page_start..(page_start + LIBRARY_PAGE_SIZE).min(filtered_len)];

    let active_dir_label = if sys_filter == "arcade" {
        st.library_arcade_dir.as_deref()
    } else if sys_filter == "gba" {
        st.library_gba_dir.as_deref()
    } else if sys_filter == "nes" {
        st.library_dir.as_deref()
    } else {
        st.library_arcade_dir
            .as_deref()
            .or(st.library_gba_dir.as_deref())
            .or(st.library_dir.as_deref())
    };
    let dir_tip = active_dir_label
        .map(|d| format!("当前目录：{}", short_dir_label(d)))
        .unwrap_or_else(|| "选择本地 FC / GBA / 街机 ROM 目录".to_owned());

    let pick_dir_btn = tooltip(
        mini_pill("换目录", false, p, Message::Nes(NesMessage::PickLibraryDir)),
        container(
            text(dir_tip)
                .size(11.0)
                .font(mono_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        )
        .padding([5, 9])
        .style(move |_| {
            flat_surface(p.bg_paper, 8.0.into()).shadow(Shadow {
                color: Color::from_rgba(0.05, 0.09, 0.14, if is_dark { 0.35 } else { 0.12 }),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 10.0,
            })
        }),
        tooltip::Position::Bottom,
    );

    // Row 1: Title + total badge + subtle utility pills
    let header = row![
        text("卡带库")
            .size(13.5)
            .font(bold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        container(
            text(format!("{total}"))
                .size(10.2)
                .font(mono_font())
                .color(brand_deep),
        )
        .padding([2, 7])
        .style(move |_| flat_surface(p.brand_soft, capsule_cut_radius())),
        space::horizontal(),
        pick_dir_btn,
        mini_pill("刷新", false, p, Message::Nes(NesMessage::RefreshLibrary)),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // Row 2: Borderless soft-tint capsule search box
    let mut search_row = row![
        ui_icon(UiIcon::Search, 12.5, ink3),
        text_input("搜索游戏名…", &st.library_query)
            .size(11.8)
            .padding([5, 2])
            .style(borderless_input(p))
            .on_input(|v| Message::Nes(NesMessage::LibraryQueryChanged(v))),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !st.library_query.is_empty() {
        search_row = search_row.push(
            button(ui_icon(UiIcon::Close, 11.0, ink3))
                .padding(3)
                .style(flat_button(
                    Color::TRANSPARENT,
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::Nes(NesMessage::LibraryQueryChanged(String::new()))),
        );
    }

    let search = container(search_row)
        .padding([2, 11])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_solid, capsule_cut_radius()));

    // Row 3: Compact pill filters (全部 / FC / GBA / 街机 + 已存档)
    let filter_pills = column![
        row![
            mini_pill(
                "全部",
                sys_filter.is_empty() || sys_filter == "all",
                p,
                Message::Nes(NesMessage::SetLibrarySystemFilter("all".into())),
            ),
            mini_pill(
                "FC",
                sys_filter == "nes",
                p,
                Message::Nes(NesMessage::SetLibrarySystemFilter("nes".into())),
            ),
            mini_pill(
                "GBA",
                sys_filter == "gba",
                p,
                Message::Nes(NesMessage::SetLibrarySystemFilter("gba".into())),
            ),
            mini_pill(
                "街机",
                sys_filter == "arcade",
                p,
                Message::Nes(NesMessage::SetLibrarySystemFilter("arcade".into())),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        row![
            mini_pill(
                if saved_total > 0 {
                    format!("已存档 ({saved_total})")
                } else {
                    "已存档".into()
                },
                st.library_only_saved,
                p,
                Message::Nes(NesMessage::ToggleLibraryOnlySaved),
            ),
            space::horizontal(),
            text(if snap.arcade_core_available {
                "FBNeo 就绪"
            } else {
                "FC/GBA 就绪"
            })
            .size(9.6)
            .font(mono_font())
            .color(if snap.arcade_core_available { brand_deep } else { ink4 }),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(5)
    .width(Length::Fill);

    // Optional pinned "正在游玩" highlight strip (only shown when active ROM is off the current page, avoiding duplicate row 1)
    let active_path = snap.rom_path.as_deref();
    let active_visible_in_page = active_path
        .is_some_and(|ap| page_slice.iter().any(|entry| entry.path == ap));
    let pinned_playing: Option<Element<'a, Message>> =
        if snap.loaded && !snap.rom_name.is_empty() && !active_visible_in_page {
        let active_has_save = snap.save_slots.iter().any(|&v| v)
            || active_path.is_some_and(|ap| {
                st.library_roms
                    .iter()
                    .any(|r| r.path == ap && r.has_save)
            });
        let mut pinned_row = row![
            leaf_dot(6.5, brand),
            container(
                text(truncate_display_units(&snap.rom_name, 22))
                    .size(11.6)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if active_has_save {
            pinned_row = pinned_row.push(
                row![
                    leaf_dot(5.5, brand),
                    text("存档")
                        .size(9.8)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }

        Some(
            column![
                text("正在游玩")
                    .size(10.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                container(pinned_row)
                    .padding([7, 10])
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.brand_soft, 10.0.into())),
            ]
            .spacing(4)
            .width(Length::Fill)
            .into(),
        )
    } else {
        None
    };

    // Main ROM list (transparent airy rows — zero gray brick wall)
    let list_body: Element<'a, Message> = if st.library_loading && st.library_roms.is_empty() {
        container(
            text("正在扫描本地卡带目录…")
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else if st.library_dir.is_none()
        && st.library_gba_dir.is_none()
        && st.library_arcade_dir.is_none()
    {
        container(
            column![
                text("还没有指定卡带目录")
                    .size(12.2)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                text("选择存放 FC (.nes)、GBA (.gba) 或街机 (.zip) ROM 的文件夹，游戏会直接列在这里一键畅玩（自动跳过 neogeo.zip / pgm.zip 等 BIOS）。")
                    .size(11.0)
                    .line_height(1.48)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                button(
                    text("选择卡带文件夹")
                        .size(11.5)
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
                .on_press(Message::Nes(NesMessage::PickLibraryDir)),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .padding(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else if filtered.is_empty() {
        container(
            column![
                text(if total == 0 {
                    "当前目录未发现有效卡带"
                } else {
                    "没有匹配的游戏"
                })
                .size(11.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
                if total == 0 {
                    mini_pill("重新选择目录", true, p, Message::Nes(NesMessage::PickLibraryDir))
                } else {
                    mini_pill(
                        "显示全部游戏",
                        true,
                        p,
                        Message::Nes(NesMessage::LibraryQueryChanged(String::new())),
                    )
                },
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else {
        let mut col = column![].spacing(2).width(Length::Fill);
        for entry in page_slice {
            let is_active = snap.loaded && active_path == Some(entry.path.as_str());
            let mut item_row = row![].spacing(7).align_y(Alignment::Center).width(Length::Fill);
            if is_active {
                item_row = item_row.push(leaf_dot(6.5, brand));
            }
            item_row = item_row.push(
                container(
                    text(truncate_display_units(&entry.name, 23))
                        .size(11.8)
                        .font(if is_active { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(if is_active { brand_deep } else { ink1 }),
                )
                .width(Length::Fill)
                .clip(true),
            );

            if entry.has_save {
                item_row = item_row.push(leaf_dot(5.5, brand));
            }
            if sys_filter.is_empty() || sys_filter == "all" {
                let is_gba = entry.system == "gba";
                let is_arc = entry.system == "arcade";
                let amber = Color::from_rgb8(217, 119, 6);
                let tag_color = if is_arc {
                    amber
                } else if is_gba {
                    Color::from_rgb8(91, 97, 214)
                } else {
                    ink3
                };
                let tag_bg = if is_arc {
                    Color::from_rgba8(217, 119, 6, if is_dark { 0.24 } else { 0.13 })
                } else if is_gba {
                    Color::from_rgba8(91, 97, 214, if is_dark { 0.24 } else { 0.11 })
                } else {
                    p.bg_tint_solid
                };
                item_row = item_row.push(
                    container(
                        text(if is_arc {
                            "街机"
                        } else if is_gba {
                            "GBA"
                        } else {
                            "FC"
                        })
                        .size(9.2)
                        .font(mono_font())
                        .color(tag_color),
                    )
                    .padding([1, 6])
                    .style(move |_| flat_surface(tag_bg, capsule_cut_radius())),
                );
            }

            col = col.push(
                button(item_row)
                    .padding([7, 10])
                    .width(Length::Fill)
                    .style(flat_button(
                        if is_active {
                            p.brand_soft
                        } else {
                            Color::TRANSPARENT
                        },
                        p.bg_tint_hover,
                        if is_active { brand_deep } else { ink1 },
                        10.0.into(),
                    ))
                    .on_press(Message::Nes(NesMessage::LoadRomPath(entry.path.clone()))),
            );
        }
        paper_scroll(col.padding(Padding::from([2, 2])), p)
            .height(Length::Fill)
            .into()
    };

    let mut panel_col = column![header, search, filter_pills]
        .spacing(9)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(pinned) = pinned_playing {
        panel_col = panel_col.push(pinned);
    }

    panel_col = panel_col.push(list_body);

    // Clean pagination footer (properly disabled at boundaries, never clips last ROM row)
    if page_count > 1 {
        let can_prev = page > 0;
        let can_next = page + 1 < page_count;
        let prev_btn = button(
            text("‹ 上一页")
                .size(10.8)
                .font(if can_prev { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if can_prev { ink2 } else { ink4 }),
        )
        .padding([4, 9])
        .style(flat_button(
            Color::TRANSPARENT,
            if can_prev {
                p.bg_tint_hover
            } else {
                Color::TRANSPARENT
            },
            if can_prev { ink1 } else { ink4 },
            capsule_cut_radius(),
        ))
        .on_press_maybe(can_prev.then_some(Message::Nes(NesMessage::LibraryPage(
            page.saturating_sub(1),
        ))));

        let next_btn = button(
            text("下一页 ›")
                .size(10.8)
                .font(if can_next { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if can_next { ink2 } else { ink4 }),
        )
        .padding([4, 9])
        .style(flat_button(
            Color::TRANSPARENT,
            if can_next {
                p.bg_tint_hover
            } else {
                Color::TRANSPARENT
            },
            if can_next { ink1 } else { ink4 },
            capsule_cut_radius(),
        ))
        .on_press_maybe(can_next.then_some(Message::Nes(NesMessage::LibraryPage(
            (page + 1).min(page_count - 1),
        ))));

        panel_col = panel_col.push(
            container(
                row![
                    prev_btn,
                    space::horizontal(),
                    text(format!("{} / {}", page + 1, page_count))
                        .size(10.8)
                        .font(mono_font())
                        .color(ink3),
                    space::horizontal(),
                    next_btn,
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            })
            .width(Length::Fill),
        );
    }

    container(panel_col)
        .padding(14)
        .width(Length::Fixed(264.0))
        .height(Length::Fill)
        .style(move |_| {
            flat_surface(p.bg_paper, 16.0.into()).shadow(Shadow {
                color: Color::from_rgba(0.05, 0.09, 0.14, if is_dark { 0.28 } else { 0.06 }),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 12.0,
            })
        })
        .into()
}

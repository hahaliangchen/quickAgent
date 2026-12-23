//! SSH Workbench, Office Studio Hub, Skills & Plugins Workbench,
//! plus all Modal overlays (`Settings`, `ChatHistory`, `Workspace`, `Memory`,
//! `ProjectNotes`, `ConfirmDialog`, and floating `Toasts`) in Pure-Paper Flat Poster style.

use crate::icons::{
    UiIcon, material_file_icon, ui_icon,
};
use crate::kernel::build_calendar_month_cells;
use crate::state::*;
use crate::theme::*;
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{
    bold_font, leaf_primary_btn, mono_font, semibold_font, ui_font,
};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, image as iced_image, row, space, text, text_input};
use iced::{Alignment, Color, ContentFit, Element, Length, Padding};


// =========================================================================
// T18–T23 · REACT-ALIGNED MODALS (`SettingsModal`, `ChatHistoryModal`, `WorkspaceModal`, `Confirm`, `Toasts`)
// =========================================================================

pub fn view_modal_overlay<'a>(app: &'a AppRuntime, p: Palette) -> Option<Element<'a, Message>> {
    let kind = app.active_modal?;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let card: Element<'a, Message> = match kind {
        // -----------------------------------------------------------------
        // T18–T20 · SettingsModal (Exact React 2-Column Nav Rail + 4 Tabs)
        // -----------------------------------------------------------------
        ModalKind::Settings => super::modal_settings::view_settings_modal_card(app, p),
        ModalKind::EventTree => crate::views::event_tree::card(app,p),
        ModalKind::Weather => crate::views::weather::card(app, p),
        ModalKind::History => {
            let scope_btn = |sc: HistoryScope, label: &'static str| {
                let active = app.history_scope == sc;
                button(
                    text(label)
                        .size(11.5)
                        .font(if active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if active { ink1 } else { ink3 }),
                )
                .padding([4, 10])
                .style(flat_button(
                    if active { p.bg_paper } else { Color::TRANSPARENT },
                    p.bg_tint_hover,
                    ink1,
                    7.0.into(),
                ))
                .on_press(Message::SelectHistoryScope(sc))
            };

            let scope_seg = container(
                row![
                    scope_btn(HistoryScope::Session, "当前会话"),
                    scope_btn(HistoryScope::All, "全部会话"),
                ]
                .spacing(2),
            )
            .padding(3)
            .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into()));

            let tab_btn = |tb: HistoryTab, label: &'static str| {
                let active = app.history_tab == tb;
                button(
                    text(label)
                        .size(12.0)
                        .font(if active { semibold_font() } else { ui_font() })
                        .shaping(text::Shaping::Advanced)
                        .color(if active { brand_deep } else { ink2 }),
                )
                .padding([5, 13])
                .style(flat_button(
                    if active { p.brand_soft } else { Color::TRANSPARENT },
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::SelectHistoryTab(tb))
            };

            let search_bar = row![
                container(
                    row![
                        ui_icon(UiIcon::Search, 14.0, ink3),
                        text_input("检索聊天内容、代码片段或文件名…", &app.history_query)
                            .on_input(Message::HistoryQueryChanged)
                            .on_submit(Message::SearchHistorySubmit)
                            .size(13.0)
                            .padding([4, 0])
                            .style(borderless_input(p)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([5, 12])
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
                leaf_primary_btn("搜索", p, Message::SearchHistorySubmit),
            ]
            .spacing(10)
            .align_y(Alignment::Center);

            let tabs_row = row![
                tab_btn(HistoryTab::All, "全部"),
                tab_btn(HistoryTab::Images, "图片"),
                tab_btn(HistoryTab::Files, "文件"),
                tab_btn(HistoryTab::Dates, "日期"),
                space::horizontal(),
                scope_seg,
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            let results_body: Element<'a, Message> = match app.history_tab {
                HistoryTab::All => {
                    let mut list = column![].spacing(7);
                    let active_id = app.active_task_id.as_deref();
                    let filtered: Vec<_> = app
                        .history_messages
                        .iter()
                        .filter(|m| {
                            app.history_scope == HistoryScope::All
                                || active_id.is_none_or(|id| m.task_id == id)
                        })
                        .take(40)
                        .collect();
                    if filtered.is_empty() {
                        list = list.push(
                            container(
                                column![
                                    ui_icon(UiIcon::Search, 22.0, ink3),
                                    text("输入关键词按回车搜索历史消息与记录")
                                        .size(12.5)
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink3),
                                ]
                                .spacing(8)
                                .align_x(Alignment::Center),
                            )
                            .padding(36)
                            .width(Length::Fill)
                            .align_x(Alignment::Center),
                        );
                    } else {
                        for m in filtered {
                            let is_user = m.role == "user";
                            let title_one_line: String = {
                                let clean = m
                                    .task_title
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                if clean.chars().count() > 44 {
                                    format!("{}…", clean.chars().take(44).collect::<String>())
                                } else if clean.is_empty() {
                                    "会话记录".into()
                                } else {
                                    clean
                                }
                            };
                            let snippet_clean: String = {
                                let clean = m
                                    .text
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                if clean.chars().count() > 130 {
                                    format!("{}…", clean.chars().take(130).collect::<String>())
                                } else {
                                    clean
                                }
                            };
                            list = list.push(
                                button(
                                    column![
                                        row![
                                            container(
                                                text(if is_user { "你" } else { "AI" })
                                                    .size(10.0)
                                                    .font(semibold_font())
                                                    .wrapping(text::Wrapping::None)
                                                    .color(if is_user { brand_deep } else { ink2 }),
                                            )
                                            .padding([2, 7])
                                            .style(move |_| {
                                                flat_surface(
                                                    if is_user { p.brand_soft } else { p.bg_paper },
                                                    999.0.into(),
                                                )
                                            }),
                                            text(title_one_line)
                                                .size(12.0)
                                                .font(semibold_font())
                                                .wrapping(text::Wrapping::None)
                                                .shaping(text::Shaping::Advanced)
                                                .color(ink1),
                                        ]
                                        .spacing(7)
                                        .align_y(Alignment::Center),
                                        text(snippet_clean)
                                            .size(11.5)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink2),
                                    ]
                                    .spacing(4),
                                )
                                .width(Length::Fill)
                                .padding(Padding::from([10, 12]))
                                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 12.0.into()))
                                .on_press(Message::JumpToHistoryTask(m.task_id.clone())),
                            );
                        }
                    }
                    paper_scroll(list, p).height(Length::Fixed(370.0)).into()
                }
                // G06 · Real Monthly Calendar Grid (`日期` Tab) with per-day message counts + click-to-filter
                HistoryTab::Dates => {
                    let month = if !app.history_month.is_empty() {
                        app.history_month.clone()
                    } else if !app.history_calendar.month.is_empty() {
                        app.history_calendar.month.clone()
                    } else {
                        "2026-11".to_string()
                    };
                    let cells = build_calendar_month_cells(&month, &app.history_calendar.days);
                    let active_days = cells.iter().filter(|c| c.day > 0 && c.count > 0).count();
                    let month_label = if let Some((y, m)) = month.split_once('-') {
                        format!("{y} 年 {m} 月")
                    } else {
                        month.clone()
                    };

                    let mut wk_hdr = row![].spacing(3);
                    for w in ["一", "二", "三", "四", "五", "六", "日"] {
                        wk_hdr = wk_hdr.push(
                            container(
                                text(w)
                                    .size(10.5)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(rgba(p.ink_4)),
                            )
                            .width(Length::Fill)
                            .align_x(Alignment::Center),
                        );
                    }

                    let mut cal_col = column![
                        row![
                            typo::title(month_label, TitleLevel::H4, p),
                            space::horizontal(),
                            button(text("‹").size(14.0).font(semibold_font()).color(ink2))
                                .padding([2, 8])
                                .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, 8.0.into()))
                                .on_press(Message::HistoryShiftMonth(-1)),
                            button(text("›").size(14.0).font(semibold_font()).color(ink2))
                                .padding([2, 8])
                                .style(flat_button(p.bg_paper, p.bg_tint_hover, ink1, 8.0.into()))
                                .on_press(Message::HistoryShiftMonth(1)),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                        typo::caption(format!("本月 {active_days} 天有对话记录 · 点击日期筛选"), p),
                        wk_hdr,
                    ]
                    .spacing(7);

                    for week in cells.chunks(7) {
                        let mut wrow = row![].spacing(3);
                        for cell in week {
                            if cell.day > 0 {
                                let has_msg = cell.count > 0;
                                let is_sel =
                                    app.history_selected_date.as_deref() == Some(cell.date.as_str());
                                let (bg, fg, cnt_fg) = if is_sel {
                                    (brand, p.brand_ink, p.brand_ink)
                                } else if has_msg {
                                    (p.brand_soft, brand_deep, brand_deep)
                                } else {
                                    (p.bg_paper, ink3, Color::TRANSPARENT)
                                };
                                let next_date = if is_sel {
                                    None
                                } else {
                                    Some(cell.date.clone())
                                };
                                wrow = wrow.push(
                                    button(
                                        container(
                                            column![
                                                text(format!("{}", cell.day))
                                                    .size(11.5)
                                                    .font(if is_sel || has_msg {
                                                        bold_font()
                                                    } else {
                                                        ui_font()
                                                    })
                                                    .color(fg),
                                                text(if has_msg {
                                                    format!("{}条", cell.count)
                                                } else {
                                                    String::new()
                                                })
                                                .size(8.5)
                                                .shaping(text::Shaping::Advanced)
                                                .color(cnt_fg),
                                            ]
                                            .spacing(1)
                                            .align_x(Alignment::Center),
                                        )
                                        .width(Length::Fill)
                                        .height(Length::Fill)
                                        .align_x(Alignment::Center)
                                        .align_y(Alignment::Center),
                                    )
                                    .width(Length::Fill)
                                    .height(Length::Fixed(38.0))
                                    .padding(0)
                                    .style(flat_button(bg, p.bg_tint_hover, fg, 9.0.into()))
                                    .on_press(Message::HistorySelectDate(next_date)),
                                );
                            } else {
                                wrow = wrow.push(space().width(Length::Fill));
                            }
                        }
                        for _ in week.len()..7 {
                            wrow = wrow.push(space().width(Length::Fill));
                        }
                        cal_col = cal_col.push(wrow);
                    }

                    let cal_card = container(cal_col)
                        .width(Length::Fixed(296.0))
                        .padding(14)
                        .style(move |_| flat_surface(p.bg_tint_solid, 16.0.into()));

                    // Right side: filtered messages for selected date (or month overview)
                    let active_id = app.active_task_id.as_deref();
                    let filtered: Vec<_> = app
                        .history_messages
                        .iter()
                        .filter(|m| {
                            app.history_scope == HistoryScope::All
                                || active_id.is_none_or(|id| m.task_id == id)
                        })
                        .take(36)
                        .collect();

                    let mut day_list = column![].spacing(6);
                    let mut day_hdr = row![
                        text(if let Some(d) = &app.history_selected_date {
                            format!("{d} · {} 条消息", filtered.len())
                        } else {
                            format!("全部日期 · {} 条结果", filtered.len())
                        })
                        .size(12.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                        space::horizontal(),
                    ]
                    .align_y(Alignment::Center);

                    if app.history_selected_date.is_some() {
                        day_hdr = day_hdr.push(
                            button(
                                text("清除日期")
                                    .size(11.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand_deep),
                            )
                            .padding([3, 9])
                            .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 999.0.into()))
                            .on_press(Message::HistorySelectDate(None)),
                        );
                    }
                    day_list = day_list.push(day_hdr);

                    if filtered.is_empty() {
                        day_list = day_list.push(
                            container(
                                text("该日期暂无匹配的对话记录")
                                    .size(12.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                            )
                            .padding([28, 12]),
                        );
                    } else {
                        for m in filtered {
                            let is_user = m.role == "user";
                            let title_short: String = {
                                let clean = m
                                    .task_title
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                if clean.chars().count() > 26 {
                                    format!("{}…", clean.chars().take(25).collect::<String>())
                                } else if clean.is_empty() {
                                    "会话记录".into()
                                } else {
                                    clean
                                }
                            };
                            let snip: String = {
                                let clean =
                                    m.text.split_whitespace().collect::<Vec<_>>().join(" ");
                                if clean.chars().count() > 76 {
                                    format!("{}…", clean.chars().take(75).collect::<String>())
                                } else {
                                    clean
                                }
                            };
                            day_list = day_list.push(
                                button(
                                    column![
                                        row![
                                            container(
                                                text(if is_user { "你" } else { "AI" })
                                                    .size(9.5)
                                                    .font(semibold_font())
                                                    .color(if is_user { brand_deep } else { ink2 }),
                                            )
                                            .padding([1, 6])
                                            .style(move |_| {
                                                flat_surface(
                                                    if is_user { p.brand_soft } else { p.bg_paper },
                                                    999.0.into(),
                                                )
                                            }),
                                            text(title_short)
                                                .size(11.5)
                                                .font(semibold_font())
                                                .wrapping(text::Wrapping::None)
                                                .shaping(text::Shaping::Advanced)
                                                .color(ink1),
                                        ]
                                        .spacing(6)
                                        .align_y(Alignment::Center),
                                        text(snip)
                                            .size(11.0)
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink2),
                                    ]
                                    .spacing(3),
                                )
                                .width(Length::Fill)
                                .padding([8, 10])
                                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 10.0.into()))
                                .on_press(Message::JumpToHistoryTask(m.task_id.clone())),
                            );
                        }
                    }

                    row![
                        cal_card,
                        paper_scroll(day_list, p)
                            .width(Length::Fill)
                            .height(Length::Fixed(370.0)),
                    ]
                    .spacing(12)
                    .height(Length::Fixed(370.0))
                    .into()
                }
                // G06 · Visual Thumbnail Grid (`图片` Tab) -> clicks open shared global `ImageLightbox`
                HistoryTab::Images => {
                    let items: Vec<_> = app
                        .history_media
                        .iter()
                        .filter(|it| !it.thumb_url.is_empty() || crate::kernel::is_image_path(&it.name))
                        .take(36)
                        .collect();

                    let gallery_items: Vec<LightboxItem> = items
                        .iter()
                        .filter_map(|it| {
                            let path = it
                                .local_thumb_path
                                .clone()
                                .or_else(|| it.path.as_ref().map(std::path::PathBuf::from))?;
                            Some(LightboxItem {
                                title: it.name.clone(),
                                subtitle: if it.bytes > 0 {
                                    format!("{} KB · {}", (it.bytes / 1024).max(1), it.source)
                                } else {
                                    it.source.clone()
                                },
                                path,
                                task_id: Some(it.task_id.clone()),
                            })
                        })
                        .collect();

                    let mut grid = column![].spacing(10);
                    if items.is_empty() {
                        grid = grid.push(
                            container(
                                column![
                                    ui_icon(UiIcon::Paperclip, 22.0, ink3),
                                    text("暂无匹配的历史图片记录")
                                        .size(12.5)
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink3),
                                ]
                                .spacing(8)
                                .align_x(Alignment::Center),
                            )
                            .padding(36)
                            .width(Length::Fill)
                            .align_x(Alignment::Center),
                        );
                    } else {
                        for row_chunk in items.chunks(3) {
                            let mut r = row![].spacing(10);
                            for it in row_chunk {
                                let thumb_path = it
                                    .local_thumb_path
                                    .as_ref()
                                    .filter(|p| p.exists())
                                    .cloned()
                                    .or_else(|| {
                                        it.path
                                            .as_ref()
                                            .map(std::path::PathBuf::from)
                                            .filter(|p| p.exists())
                                    });
                                let preview: Element<'a, Message> = if let Some(tp) = &thumb_path {
                                    container(
                                        iced_image(iced_image::Handle::from_path(tp))
                                            .content_fit(ContentFit::Cover)
                                            .width(Length::Fill)
                                            .height(Length::Fixed(108.0)),
                                    )
                                    .width(Length::Fill)
                                    .height(Length::Fixed(108.0))
                                    .clip(true)
                                    .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
                                    .into()
                                } else {
                                    container(ui_icon(UiIcon::Paperclip, 20.0, ink3))
                                        .width(Length::Fill)
                                        .height(Length::Fixed(108.0))
                                        .align_x(Alignment::Center)
                                        .align_y(Alignment::Center)
                                        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
                                        .into()
                                };
                                let short_name: String = if it.name.chars().count() > 20 {
                                    format!("{}…", it.name.chars().take(19).collect::<String>())
                                } else {
                                    it.name.clone()
                                };
                                let lb_idx = gallery_items
                                    .iter()
                                    .position(|g| g.title == it.name && g.task_id.as_deref() == Some(it.task_id.as_str()))
                                    .unwrap_or(0);
                                let click_msg = if !gallery_items.is_empty() && thumb_path.is_some() {
                                    Message::OpenLightbox {
                                        items: gallery_items.clone(),
                                        index: lb_idx,
                                    }
                                } else {
                                    Message::JumpToHistoryTask(it.task_id.clone())
                                };
                                let preview = match thumb_path {
                                    Some(path) => crate::views::ui::image_menu::target(preview, crate::kernel::DownloadAssetSource::LocalFile {
                                        path, suggested_name: Some(it.name.clone()),
                                    }),
                                    None => preview,
                                };
                                r = r.push(
                                    button(
                                        column![
                                            preview,
                                            text(short_name)
                                                .size(11.5)
                                                .font(semibold_font())
                                                .wrapping(text::Wrapping::None)
                                                .shaping(text::Shaping::Advanced)
                                                .color(ink1),
                                        ]
                                        .spacing(6),
                                    )
                                    .width(Length::Fill)
                                    .padding(8)
                                    .style(flat_button(
                                        p.bg_tint_solid,
                                        p.bg_tint_hover,
                                        ink1,
                                        14.0.into(),
                                    ))
                                    .on_press(click_msg),
                                );
                            }
                            for _ in row_chunk.len()..3 {
                                r = r.push(space().width(Length::Fill));
                            }
                            grid = grid.push(r);
                        }
                    }
                    paper_scroll(grid, p).height(Length::Fixed(370.0)).into()
                }
                HistoryTab::Files => {
                    let mut list = column![].spacing(7);
                    let items: Vec<_> = app
                        .history_media
                        .iter()
                        .filter(|it| it.thumb_url.is_empty() && !crate::kernel::is_image_path(&it.name))
                        .take(36)
                        .collect();
                    if items.is_empty() {
                        list = list.push(
                            container(
                                column![
                                    ui_icon(UiIcon::Paperclip, 22.0, ink3),
                                    text("暂无匹配的历史文件记录")
                                        .size(12.5)
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink3),
                                ]
                                .spacing(8)
                                .align_x(Alignment::Center),
                            )
                            .padding(36)
                            .width(Length::Fill)
                            .align_x(Alignment::Center),
                        );
                    } else {
                        for it in items {
                            let meta_txt = if it.bytes > 0 {
                                format!("{} KB", (it.bytes / 1024).max(1))
                            } else {
                                it.source.clone()
                            };
                            let dl_source = if let Some(path) = it.path.as_deref().filter(|s| !s.trim().is_empty()) {
                                Some(crate::kernel::DownloadAssetSource::WorkspaceFile {
                                    workspace_root: app.active_workspace(),
                                    task_id: Some(it.task_id.clone()),
                                    path: path.to_owned(),
                                    suggested_name: Some(it.name.clone()),
                                })
                            } else if !it.url.trim().is_empty() {
                                Some(crate::kernel::DownloadAssetSource::KernelUrl {
                                    url: it.url.clone(),
                                    suggested_name: Some(it.name.clone()),
                                })
                            } else {
                                None
                            };
                            let mut item_row = row![
                                button(
                                    row![
                                        material_file_icon(&it.name, 16.0),
                                        text(it.name.clone())
                                            .size(12.5)
                                            .font(semibold_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink1)
                                            .width(Length::Fill),
                                        text(meta_txt)
                                            .size(11.0)
                                            .font(mono_font())
                                            .color(ink3),
                                    ]
                                    .spacing(8)
                                    .align_y(Alignment::Center),
                                )
                                .width(Length::Fill)
                                .padding(Padding::from([10, 12]))
                                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 10.0.into()))
                                .on_press(Message::JumpToHistoryTask(it.task_id.clone())),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center);
                            if let Some(src) = dl_source {
                                item_row = item_row.push(
                                    button(
                                        row![
                                            ui_icon(UiIcon::Download, 12.0, rgba(p.brand_deep)),
                                            text("下载")
                                                .size(11.0)
                                                .font(semibold_font())
                                                .shaping(text::Shaping::Advanced)
                                                .color(rgba(p.brand_deep)),
                                        ]
                                        .spacing(4)
                                        .align_y(Alignment::Center),
                                    )
                                    .padding([6, 10])
                                    .style(flat_button(p.brand_soft, p.bg_tint_hover, rgba(p.brand_deep), 8.0.into()))
                                    .on_press(Message::DownloadAsset(src)),
                                );
                            }
                            list = list.push(
                                container(item_row)
                                    .padding(Padding {
                                        top: 0.0,
                                        right: 8.0,
                                        bottom: 0.0,
                                        left: 0.0,
                                    })
                                    .width(Length::Fill)
                                    .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
                            );
                        }
                    }
                    paper_scroll(list, p).height(Length::Fixed(370.0)).into()
                }
            };

            container(
                column![
                    row![
                        typo::title("查找聊天内容", TitleLevel::H3, p),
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
                        .style(flat_button(Color::TRANSPARENT, p.bg_tint_solid, ink1, 8.0.into()))
                        .on_press(Message::CloseModal),
                    ]
                    .align_y(Alignment::Center),
                    search_bar,
                    tabs_row,
                    results_body,
                ]
                .spacing(12),
            )
            .width(Length::Fixed(680.0))
            .padding(Padding::from([20, 24]))
            .style(move |_| flat_surface(p.bg_paper, 22.0.into()))
            .into()
        }

        // -----------------------------------------------------------------
        // T22 · WorkspaceModal (Exact React `创建项目` + Cross-Platform Folder Picker)
        // -----------------------------------------------------------------
        ModalKind::Workspace => {
            let mut list = column![].spacing(6);
            for prj in &app.projects {
                let is_cur = app.active_workspace() == prj.path;
                list = list.push(
                    container(
                        row![
                            ui_icon(UiIcon::Folder, 14.5, if is_cur { brand } else { ink3 }),
                            button(
                                column![
                                    text(prj.title.clone())
                                        .size(12.5)
                                        .font(semibold_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink1),
                                    text(prj.path.clone())
                                        .size(10.5)
                                        .font(mono_font())
                                        .shaping(text::Shaping::Advanced)
                                        .color(ink3),
                                ]
                                .spacing(1),
                            )
                            .width(Length::Fill)
                            .padding([2, 0])
                            .style(ghost_button(ink1, brand))
                            .on_press(Message::SelectWorkspace(Some(prj.path.clone()))),
                            button(
                                text("移除")
                                    .size(11.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(coral),
                            )
                            .padding([4, 8])
                            .style(flat_button(Color::TRANSPARENT, p.coral_soft, coral, 7.0.into()))
                            .on_press(Message::RequestConfirm(ConfirmDialogState {
                                title: "移除工作区项目？".into(),
                                body: format!("仅从列表移除「{}」，不会删除本地磁盘文件。", prj.title),
                                confirm_label: "移除".into(),
                                action: ConfirmAction::RemoveProject(prj.path.clone()),
                            })),
                        ]
                        .spacing(9)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([9, 12]))
                    .style(move |_| {
                        flat_surface(
                            if is_cur { p.brand_mist } else { p.bg_tint_solid },
                            12.0.into(),
                        )
                    }),
                );
            }

            let source_box = container(
                column![
                    row![
                        typo::field_label("源文件夹", p),
                        space::horizontal(),
                        button(
                            row![
                                ui_icon(UiIcon::Folder, 13.0, brand_deep),
                                text("浏览文件夹")
                                    .size(11.5)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand_deep),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center),
                        )
                        .padding([5, 11])
                        .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, capsule_cut_radius()))
                        .on_press(Message::PickWorkspaceFolder),
                    ]
                    .align_y(Alignment::Center),
                    container(
                        text_input(
                            "点击「浏览文件夹」或直接输入绝对路径 (如 /path/to/repo 或 C:\\repo)",
                            &app.new_project_path,
                        )
                        .on_input(Message::NewProjectPathChanged)
                        .on_submit(Message::AddProjectSubmit)
                        .size(12.5)
                        .padding([6, 10])
                        .style(borderless_input(p)),
                    )
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                ]
                .spacing(8),
            )
            .padding(Padding::from([12, 14]))
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()));

            let name_field = container(
                row![
                    ui_icon(UiIcon::Folder, 15.0, ink2),
                    text_input("项目名称（留空自动取文件夹名）", &app.new_project_title)
                        .on_input(Message::NewProjectTitleChanged)
                        .on_submit(Message::AddProjectSubmit)
                        .size(13.0)
                        .padding([5, 0])
                        .style(borderless_input(p)),
                ]
                .spacing(9)
                .align_y(Alignment::Center),
            )
            .padding([5, 12])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into()));

            let modal_w = (app.window_width * 0.56).clamp(640.0, 820.0);
            let list_h = (app.window_height * 0.42).clamp(280.0, 440.0);
            container(
                column![
                    row![
                        typo::title("创建项目", TitleLevel::H3, p),
                        space::horizontal(),
                        button(
                            container(ui_icon(UiIcon::Close, 15.0, ink2))
                                .width(Length::Fill)
                                .height(Length::Fill)
                                .align_x(Alignment::Center)
                                .align_y(Alignment::Center),
                        )
                        .width(Length::Fixed(30.0))
                        .height(Length::Fixed(30.0))
                        .padding(0)
                        .style(flat_button(Color::TRANSPARENT, p.bg_tint_solid, ink1, 8.0.into()))
                        .on_press(Message::CloseModal),
                    ]
                    .align_y(Alignment::Center),
                    name_field,
                    source_box,
                    row![
                        space::horizontal(),
                        button(
                            text("取消")
                                .size(13.0)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                        )
                        .padding([9, 18])
                        .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
                        .on_press(Message::CloseModal),
                        leaf_primary_btn("创建项目", p, Message::AddProjectSubmit),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                    if !app.projects.is_empty() {
                        Element::from(
                            column![
                                text(format!("已注册工作区 ({})", app.projects.len()))
                                    .size(12.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                                paper_scroll(list, p).height(Length::Fixed(list_h)),
                            ]
                            .spacing(8),
                        )
                    } else {
                        space().into()
                    },
                ]
                .spacing(16),
            )
            .width(Length::Fixed(modal_w))
            .padding(Padding::from([26, 30]))
            .style(move |_| flat_surface(p.bg_paper, 22.0.into()))
            .into()
        }
        // G05 (T22) · Standalone `ShellSetupDialog` (exact React `ShellSetupDialog.tsx` parity)
        ModalKind::ShellSetup => {
            let st = app.shell_status.as_ref();
            let avail = st.map(|s| s.available).unwrap_or(false);
            let shell_name = st
                .map(|s| s.version.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| st.map(|s| s.os.as_str()).filter(|s| !s.is_empty()))
                .unwrap_or("Shell");
            let shell_path = st.map(|s| s.executable.as_str()).unwrap_or("");
            let install_cmd = "winget install --id 9MZ1SNWT0N5D --source msstore";

            let mut scol = column![
                row![
                    leaf_dot(8.0, if avail { brand } else { rgba(p.ochre) }),
                    typo::title(
                        if avail {
                            format!("Shell 运行环境已就绪 · {shell_name}")
                        } else {
                            "代码任务需要配置 Shell 运行环境".into()
                        },
                        TitleLevel::H3,
                        p,
                    ),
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
                    .style(flat_button(Color::TRANSPARENT, p.bg_tint_solid, ink1, 8.0.into()))
                    .on_press(Message::CloseModal),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                typo::secondary(
                    if avail {
                        format!("当前检测到可执行路径：{shell_path}。你仍可在此重新检测或手动切换路径。")
                    } else {
                        "安装或配置 Shell 后即可执行命令、启动服务和验证代码。未安装前仍可使用文件读取与编辑工具。".into()
                    },
                    p,
                ),
                container(
                    column![
                        typo::caption("Windows PowerShell 7 推荐安装命令（Linux / macOS 默认使用系统 Bash）", p),
                        text(install_cmd)
                            .size(12.0)
                            .font(mono_font())
                            .color(ink1),
                    ]
                    .spacing(4),
                )
                .width(Length::Fill)
                .padding([10, 14])
                .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
                row![
                    leaf_primary_btn(
                        if app.shell_setup.busy {
                            "正在执行…"
                        } else {
                            "一键安装 / 修复"
                        },
                        p,
                        Message::ShellSetupStartInstall,
                    ),
                    button(
                        text("重新检测")
                            .size(12.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                    )
                    .padding([8, 14])
                    .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, capsule_cut_radius()))
                    .on_press(Message::DetectShellNow),
                    button(
                        text(if app.shell_setup.manual_open {
                            "收起手动路径"
                        } else {
                            "手动指定路径"
                        })
                        .size(12.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                    )
                    .padding([8, 14])
                    .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, capsule_cut_radius()))
                    .on_press(Message::ShellSetupToggleManual),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(12);

            if app.shell_setup.manual_open {
                scol = scol.push(
                    container(
                        column![
                            text("指定 Bash 或 PowerShell 7（pwsh.exe）可执行路径")
                                .size(11.5)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                            row![
                                container(
                                    text_input(
                                        "例如 C:/Program Files/PowerShell/7/pwsh.exe 或 /bin/bash",
                                        &app.shell_setup.manual_path,
                                    )
                                    .on_input(Message::ShellSetupManualPathChanged)
                                    .on_submit(Message::ShellSetupDetectManual)
                                    .size(12.0)
                                    .font(mono_font())
                                    .padding([7, 10])
                                    .style(borderless_input(p)),
                                )
                                .width(Length::Fill)
                                .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
                                leaf_primary_btn("保存并检测", p, Message::ShellSetupDetectManual),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                            text("留空将恢复自动查找；支持 Microsoft Store 版本，无需重启应用。")
                                .size(11.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        ]
                        .spacing(8),
                    )
                    .width(Length::Fill)
                    .padding(12)
                    .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
                );
            }

            if !app.shell_setup.log_text.is_empty() {
                scol = scol.push(
                    container(
                        column![
                            row![
                                text("安装 / 检测输出")
                                    .size(11.0)
                                    .font(semibold_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                                space::horizontal(),
                                if app.shell_setup.busy {
                                    Element::from(
                                        button(
                                            text("取消安装")
                                                .size(11.0)
                                                .shaping(text::Shaping::Advanced)
                                                .color(coral),
                                        )
                                        .padding([2, 8])
                                        .style(flat_button(p.coral_soft, p.bg_tint_hover, coral, 999.0.into()))
                                        .on_press(Message::ShellSetupCancelInstall),
                                    )
                                } else {
                                    Element::from(space().width(0))
                                },
                            ],
                            text(app.shell_setup.log_text.clone())
                                .size(11.5)
                                .font(mono_font())
                                .color(ink2),
                        ]
                        .spacing(6),
                    )
                    .width(Length::Fill)
                    .padding(12)
                    .style(move |_| flat_surface(p.bg_code, 12.0.into())),
                );
            }

            if !app.shell_setup.error.is_empty() {
                scol = scol.push(
                    container(
                        text(app.shell_setup.error.clone())
                            .size(12.0)
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .width(Length::Fill)
                    .padding([8, 12])
                    .style(move |_| flat_surface(p.coral_soft, 10.0.into())),
                );
            }

            scol = scol.push(
                row![
                    space::horizontal(),
                    button(
                        text("暂不安装，继续使用文件工具")
                            .size(12.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    )
                    .padding([6, 10])
                    .style(ghost_button(ink3, ink1))
                    .on_press(Message::CloseModal),
                ],
            );

            container(scol)
                .width(Length::Fixed(580.0))
                .padding(Padding::from([20, 24]))
                .style(move |_| flat_surface(p.bg_paper, 22.0.into()))
                .into()
        }
    };

    let scrim = container(card)
        .padding(if kind == ModalKind::Settings { 16 } else { 0 })
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(|_| flat_surface(Color::from_rgba8(14, 24, 21, 0.36), 0.0.into()));

    Some(iced::widget::opaque(scrim))
}


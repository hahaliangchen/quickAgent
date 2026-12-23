mod browse_controls;
mod diagnosis_graph;
mod editor;
mod grid;
mod modals;
mod row_inspector;
mod sidebar;
mod studio;

use crate::icons::{UiIcon, ui_icon};
use crate::state::{AppRuntime, DbMessage, DbStudioState, DbTabKind, DbTarget, Message};
use crate::theme::{Palette, flat_button, flat_surface, leaf_stamp_radius, rgba};
use crate::views::ui::truncate_display_units;
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{Id, button, column, container, row, space, stack, text};
use iced::{Alignment, Border, Color, Element, Length};

pub(crate) fn horizontal_id(tab: u64) -> Id {
    Id::from(format!("db-horizontal-{tab}"))
}
pub(crate) fn vertical_id(tab: u64) -> Id {
    Id::from(format!("db-vertical-{tab}"))
}

fn control<'a>(
    label: impl Into<String>,
    action: Option<DbMessage>,
    p: Palette,
) -> button::Button<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let border_c = rgba(p.ink_4).scale_alpha(0.28);
    let hover_border = rgba(p.ink_4).scale_alpha(0.5);
    button(
        text(label.into())
            .size(12)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .on_press_maybe(action.map(Message::Db))
    .padding([5, 10])
    .style(move |_, status| {
        let disabled = matches!(status, button::Status::Disabled);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(
                if hovered {
                    p.bg_tint_hover
                } else {
                    p.bg_paper
                }
                .into(),
            ),
            text_color: if disabled { ink3 } else { ink1 },
            border: Border {
                color: if hovered { hover_border } else { border_c },
                width: 1.0,
                radius: 8.0.into(),
            },
            ..button::Style::default()
        }
    })
}

fn selected<'a>(
    label: impl Into<String>,
    action: DbMessage,
    p: Palette,
) -> button::Button<'a, Message> {
    let brand_deep = rgba(p.brand_deep);
    let brand = rgba(p.brand);
    button(
        text(label.into())
            .size(12)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .on_press(Message::Db(action))
    .padding([5, 10])
    .style(move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(
                if hovered {
                    p.bg_tint_hover
                } else {
                    p.brand_soft
                }
                .into(),
            ),
            text_color: brand_deep,
            border: Border {
                color: brand.scale_alpha(0.32),
                width: 1.0,
                radius: 8.0.into(),
            },
            ..button::Style::default()
        }
    })
}

fn active_connection_summary(db: &DbStudioState) -> Option<(String, String, String, bool)> {
    match db.target.as_ref()? {
        DbTarget::Saved(id) => db.connections.iter().find(|c| &c.id == id).map(|c| {
            let driver = match c.driver.to_ascii_lowercase().as_str() {
                "postgres" | "postgresql" | "pg" => "PostgreSQL",
                "mysql" => "MySQL",
                "sqlite" | "sqlite3" => "SQLite",
                _ => "SQL",
            };
            (
                c.name.clone(),
                driver.to_owned(),
                c.env.trim().to_ascii_uppercase(),
                c.read_only,
            )
        }),
        DbTarget::File(path) => Some((
            crate::kernel::workspace_basename(path),
            "SQLite".to_owned(),
            "LOCAL".to_owned(),
            false,
        )),
    }
}

fn empty_workspace_view<'a>(db: &'a DbStudioState, p: Palette) -> Element<'a, Message> {
    use DbMessage::*;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    let conn_info = active_connection_summary(db);
    let has_conn = conn_info.is_some();

    let emblem = container(ui_icon(UiIcon::Database, 22.0, brand))
        .width(Length::Fixed(52.0))
        .height(Length::Fixed(52.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| {
            flat_surface(p.brand_soft, leaf_stamp_radius()).border(Border {
                color: brand.scale_alpha(0.24),
                width: 1.0,
                radius: leaf_stamp_radius(),
            })
        });

    let mut card = column![emblem]
        .spacing(14)
        .align_x(Alignment::Center)
        .width(Length::Fill);

    if let Some((name, driver, env, read_only)) = conn_info {
        let mut pill = row![
            leaf_dot(7.0, brand),
            text(truncate_display_units(&name, 26))
                .size(12.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text(format!("·  {driver}"))
                .size(11.5)
                .font(ui_font())
                .wrapping(text::Wrapping::None)
                .color(ink3),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if !db.selected_schema.is_empty() {
            pill = pill.push(
                text(format!("·  {}", truncate_display_units(&db.selected_schema, 16)))
                    .size(11.5)
                    .font(mono_font())
                    .wrapping(text::Wrapping::None)
                    .color(ink2),
            );
        }
        if !db.tables.is_empty() {
            pill = pill.push(
                container(
                    text(format!("{} 张表", db.tables.len()))
                        .size(10.5)
                        .font(mono_font())
                        .color(brand_deep),
                )
                .padding([2, 7])
                .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
            );
        }
        if env == "PROD" {
            pill = pill.push(
                container(
                    text("PROD")
                        .size(10.0)
                        .font(mono_font())
                        .color(rgba(p.coral)),
                )
                .padding([2, 6])
                .style(move |_| flat_surface(p.coral_soft, 999.0.into())),
            );
        }
        if read_only {
            pill = pill.push(
                container(
                    text("只读")
                        .size(10.0)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .padding([2, 6])
                .style(move |_| flat_surface(p.bg_tint_hover, 999.0.into())),
            );
        }

        card = card.push(
            container(pill)
                .padding([6, 12])
                .style(move |_| {
                    flat_surface(p.bg_paper, 999.0.into()).border(Border {
                        color: rgba(p.ink_4).scale_alpha(0.25),
                        width: 1.0,
                        radius: 999.0.into(),
                    })
                }),
        );
    }

    let (headline, subtitle) = if has_conn {
        (
            "从左侧选择数据表，或新建 SQL 查询",
            "浏览数据网格、查看表结构与建表 DDL，也可以点右下角 AI 助手直接用自然语言查数。",
        )
    } else {
        (
            "连接数据库，开始浏览与查询",
            "支持 SQLite、MySQL 与 PostgreSQL，提供只读保护、表结构检查、SQL 执行计划与 AI 联动。",
        )
    };

    card = card.push(
        column![
            text(headline)
                .size(17.5)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text(subtitle)
                .size(12.5)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        ]
        .spacing(6)
        .align_x(Alignment::Center),
    );

    let mut actions = row![].spacing(10).align_y(Alignment::Center);
    if has_conn {
        actions = actions.push(
            button(
                row![
                    ui_icon(UiIcon::Plus, 13.0, p.brand_ink),
                    text("新建 SQL 查询")
                        .size(12.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(p.brand_ink),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 16])
            .style(flat_button(brand, brand_deep, p.brand_ink, 9.0.into()))
            .on_press(Message::Db(NewSql)),
        );
        if let Some(first_table) = db.tables.first() {
            actions = actions.push(
                button(
                    row![
                        ui_icon(UiIcon::Table, 13.0, brand_deep),
                        text(format!("打开 {}", truncate_display_units(first_table, 22)))
                            .size(12.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([8, 14])
                .style(flat_button(
                    p.brand_soft,
                    p.bg_tint_hover,
                    brand_deep,
                    9.0.into(),
                ))
                .on_press(Message::Db(Open(first_table.clone(), DbTabKind::Table))),
            );
        }
        actions = actions.push(control("+ 新建连接", Some(Drawer(true)), p).padding([8, 13]));
    } else {
        actions = actions
            .push(
                button(
                    row![
                        ui_icon(UiIcon::Plus, 13.0, p.brand_ink),
                        text("新建数据库连接")
                            .size(12.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(p.brand_ink),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([8, 16])
                .style(flat_button(brand, brand_deep, p.brand_ink, 9.0.into()))
                .on_press(Message::Db(Drawer(true))),
            )
            .push(control("刷新连接", Some(Connections), p).padding([8, 14]));
    }
    card = card.push(actions);

    if has_conn && !db.tables.is_empty() {
        let mut quick_rows = column![
            text("快速打开数据表")
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        for chunk in db.tables.iter().take(6).collect::<Vec<_>>().chunks(2) {
            let mut chip_row = row![].spacing(8).align_y(Alignment::Center).width(Length::Fill);
            for tbl in chunk {
                chip_row = chip_row.push(
                    button(
                        row![
                            ui_icon(UiIcon::Table, 12.0, ink3),
                            container(
                                text(truncate_display_units(tbl, 24))
                                    .size(11.5)
                                    .font(mono_font())
                                    .wrapping(text::Wrapping::None)
                                    .color(ink1),
                            )
                            .width(Length::Fill)
                            .clip(true),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([7, 11])
                    .style(move |_, status| {
                        let hovered =
                            matches!(status, button::Status::Hovered | button::Status::Pressed);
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
                                color: if hovered {
                                    brand.scale_alpha(0.55)
                                } else {
                                    rgba(p.ink_4).scale_alpha(0.26)
                                },
                                width: 1.0,
                                radius: 8.0.into(),
                            },
                            ..button::Style::default()
                        }
                    })
                    .on_press(Message::Db(Open((*tbl).clone(), DbTabKind::Table))),
                );
            }
            if chunk.len() == 1 {
                chip_row = chip_row.push(space::horizontal());
            }
            quick_rows = quick_rows.push(chip_row);
        }

        card = card.push(
            container(quick_rows)
                .padding([12, 14])
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
        );
    }

    let hints = row![
        text("点击左侧表名浏览数据")
            .size(11.0)
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        text("·").size(11.0).color(rgba(p.ink_4)),
        text("点「结构」查看列与 DDL")
            .size(11.0)
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        text("·").size(11.0).color(rgba(p.ink_4)),
        text("右下角 AI 助手联动查数")
            .size(11.0)
            .shaping(text::Shaping::Advanced)
            .color(ink3),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    card = card.push(hints);

    let framed = container(card)
        .max_width(600.0)
        .padding([28, 30])
        .style(move |_| {
            flat_surface(p.bg_paper, 16.0.into()).border(Border {
                color: rgba(p.ink_4).scale_alpha(0.22),
                width: 1.0,
                radius: 16.0.into(),
            })
        });

    container(framed)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(move |_| flat_surface(Color::TRANSPARENT, 0.0.into()))
        .into()
}

pub fn view_db(app: &AppRuntime, p: Palette) -> Element<'_, Message> {
    use DbMessage::*;
    let db = &app.db;
    let mut tabs = row![].spacing(6).align_y(Alignment::Center);
    for tab in &db.tabs {
        let title = format!(
            "{}{}",
            tab.title,
            if tab.grid.changes() > 0 { " ●" } else { "" }
        );
        let tab_button = if db.active_tab == Some(tab.id) {
            selected(title, Activate(tab.id), p)
        } else {
            control(title, Some(Activate(tab.id)), p)
        };
        tabs = tabs.push(
            row![tab_button, control("×", Some(Close(tab.id)), p).padding([5, 7])]
                .spacing(2)
                .align_y(Alignment::Center),
        );
    }
    let mut tabbar_row = row![
        crate::theme::paper_scroll_x(tabs, p).width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if db.diagnosis.is_some() {
        tabbar_row = tabbar_row.push(control("诊治图", Some(OpenDiagnosis), p));
    }
    if db.target.is_some() {
        let create = crate::state::DbStudioOp::Design(crate::state::DbDesignKind::Create);
        tabbar_row = tabbar_row.push(control("+ 新建表",Some(Studio(create)),p));
    }
    let tabbar = tabbar_row.push(selected("+ 新建 SQL 查询", NewSql, p));
    let header = row![
        button(
            text("← 返回创作台")
                .size(12)
                .shaping(text::Shaping::Advanced)
        )
        .on_press(Message::SelectDock(crate::state::ActiveDock::Office))
        .padding([6, 10])
        .style(flat_button(
            p.bg_tint_solid,
            p.bg_tint_hover,
            rgba(p.ink_2),
            8.0.into()
        )),
        text("数据库工作台")
            .font(semibold_font())
            .size(18)
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_1)),
        space::horizontal(),
        control("⌘K 搜表", Some(QuickJump(true)), p),
        control("诊断日志", Some(OpenDiagnostics), p),
        control("刷新连接", Some(Connections), p),
        button(
            text("独立窗口 ↗")
                .size(11.5)
                .shaping(text::Shaping::Advanced)
        )
        .padding([6, 10])
        .on_press(Message::OpenPluginNativeUi {
            owner: "db".into(),
            page: "studio-iced".into(),
            file: None
        })
        .style(flat_button(
            p.bg_tint_solid,
            p.bg_tint_hover,
            rgba(p.ink_2),
            8.0.into()
        )),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let mut center = column![header, tabbar]
        .spacing(10)
        .padding([12, 16])
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(error) = db.error.as_ref().or_else(|| db.tab()?.error.as_ref()) {
        center = center.push(
            container(
                text(error)
                    .size(12)
                    .color(rgba(p.coral))
                    .shaping(text::Shaping::Advanced),
            )
            .padding([6, 10])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.coral_soft, 8.0.into())),
        );
    } else if let Some(notice) = &db.notice {
        center = center.push(
            container(
                text(notice)
                    .size(12)
                    .color(rgba(p.brand_deep))
                    .shaping(text::Shaping::Advanced),
            )
            .padding([6, 10])
            .width(Length::Fill)
            .style(move |_| flat_surface(p.brand_soft, 8.0.into())),
        );
    }
    if let Some(tab) = db.tab() {
        center = center.push(match tab.kind {
            DbTabKind::Sql | DbTabKind::Ai => editor::view(db, tab, app.tone.is_dark(), p),
            DbTabKind::Table => grid::table_view(db, tab, p),
            DbTabKind::Structure => modals::structure(tab, p),
            DbTabKind::Diagnosis => diagnosis_graph::view(db, p),
        });
    } else {
        center = center.push(empty_workspace_view(db, p));
    }
    let base = row![sidebar::view(db, p), center].height(Length::Fill);
    if let Some(dialog) = modals::dialog(db, p) {
        stack![
            base,
            iced::widget::opaque(
                container(dialog)
                    .center(Length::Fill)
                    .style(|_| flat_surface(
                        iced::Color::from_rgba(0.0, 0.0, 0.0, 0.32),
                        0.0.into()
                    ))
            )
        ]
        .into()
    } else {
        base.into()
    }
}

use super::{control, grid, selected};
use crate::state::{DbMessage, DbStudioOp, DbStudioState, DbTab, DbTabKind, Message};
use crate::theme::{Palette, paper_scroll, rgba};
use crate::views::mono_font;
use crate::views::ui::paper_pick_list;
use iced::widget::{column, container, row, text, text_editor};
use iced::{Alignment, Element, Length};

pub(super) fn view<'a>(
    db: &'a DbStudioState,
    tab: &'a DbTab,
    dark: bool,
    p: Palette,
) -> Element<'a, Message> {
    use DbMessage::*;
    let editable = tab.kind == DbTabKind::Sql;
    let enabled = !tab.busy && editable;
    let source = tab.target.as_ref().map_or("未绑定", |t| t.label());
    let mut toolbar = row![].spacing(6).align_y(Alignment::Center);
    if editable {
        toolbar = toolbar
            .push(
                selected(
                    if tab.sql.selection().is_some() {
                        "执行选中"
                    } else {
                        "执行当前"
                    },
                    Run(false),
                    p,
                )
                .on_press_maybe(enabled.then_some(Message::Db(Run(false)))),
            )
            .push(control(
                "执行全部",
                enabled.then_some(Studio(DbStudioOp::RunAll)),
                p,
            ))
            .push(control("Explain", enabled.then_some(Run(true)), p));
    }
    if tab.busy {
        toolbar = toolbar.push(control(
            "停止查询",
            (tab.query_id.is_some() && !tab.cancelling).then_some(CancelQuery),
            p,
        ));
    }
    if !tab.executed_sql.is_empty() {
        toolbar = toolbar.push(control(
            "导出 .xlsx",
            (!tab.busy).then_some(ExportDialog),
            p,
        ));
    }
    if editable && !db.query_history.is_empty() {
        toolbar = toolbar.push(
            paper_pick_list(
                db.query_history
                    .iter()
                    .enumerate()
                    .map(|(i, sql)| {
                        let line: String = sql
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(32)
                            .collect();
                        format!("{} · {line}", i + 1)
                    })
                    .collect::<Vec<_>>(),
                None::<String>,
                move |label: String| {
                    let sql = label
                        .split(' ')
                        .next()
                        .and_then(|i| i.parse::<usize>().ok())
                        .and_then(|i| i.checked_sub(1))
                        .and_then(|i| db.query_history.get(i))
                        .cloned()
                        .unwrap_or_default();
                    Message::Db(History(sql))
                },
                p,
            )
            .placeholder("最近查询…"),
        );
    }
    let mut edit = text_editor(&tab.sql)
        .font(mono_font())
        .size(13)
        .padding(8)
        .height(Length::Fixed(126.0))
        .placeholder("SELECT …")
        .highlight_with::<iced_highlighter::Highlighter>(
            crate::preview_syntax::settings("query.sql", dark),
            crate::preview_syntax::editor_format,
        );
    if editable {
        edit = edit
            .on_action(|action| Message::Db(SqlAction(action)))
            .key_binding(|press| {
                if matches!(press.status, text_editor::Status::Focused { .. })
                    && press.modifiers.command()
                    && matches!(
                        press.key,
                        iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter)
                    )
                {
                    let msg = if press.modifiers.shift() {
                        Studio(DbStudioOp::RunAll)
                    } else {
                        Run(false)
                    };
                    return Some(text_editor::Binding::Custom(Message::Db(msg)));
                }
                text_editor::Binding::from_key_press(press)
            });
    }
    let body: Element<'_, Message> = if let Some(plan) = &tab.explain {
        paper_scroll(
            column![
                text("执行计划").size(13),
                grid::rich(plan.clone(), 2200.0, p, false)
            ]
            .spacing(8),
            p,
        )
        .height(Length::Fill)
        .into()
    } else if !tab.grid.columns.is_empty() {
        grid::table_view(db, tab, p)
    } else {
        text(if tab.busy {
            "正在处理…"
        } else {
            if tab.execution.messages.is_empty() {
                "暂无结果"
            } else {
                ""
            }
        })
        .size(12)
        .color(rgba(p.ink_2))
        .shaping(text::Shaping::Advanced)
        .into()
    };
    let hint = if editable {
        if cfg!(target_os = "macos") {
            "⌘↵ 执行当前或选中 · ⇧⌘↵ 全部"
        } else {
            "Ctrl+Enter 执行当前或选中 · Ctrl+Shift+Enter 全部"
        }
    } else {
        "只读预览"
    };
    let mut layout = column![
        text(format!("{source}   ·   {hint}"))
            .size(11)
            .color(rgba(p.ink_2))
            .shaping(text::Shaping::Advanced),
        crate::theme::paper_scroll_x(toolbar, p).width(Length::Fill),
        container(edit),
    ]
    .spacing(8)
    .height(Length::Fill);
    let results = &tab.execution;
    if !results.messages.is_empty() {
        layout = layout.push(
            paper_scroll(
                text(results.messages.join("\n"))
                    .size(12)
                    .shaping(text::Shaping::Advanced),
                p,
            )
            .height(Length::Fixed(
                (results.messages.len().min(4) * 19 + 2) as f32,
            )),
        );
    }
    if results.pages.len() > 1 {
        let mut pages = row![].spacing(6);
        for (i, (number, sql, _)) in results.pages.iter().enumerate() {
            let action = Studio(DbStudioOp::Page(i));
            let label = format!("结果 {number}");
            pages = pages.push(if sql == &tab.executed_sql {
                selected(label, action, p)
            } else {
                control(label, Some(action), p)
            });
        }
        layout = layout.push(crate::theme::paper_scroll_x(pages, p).width(Length::Fill));
    }
    layout.push(body).into()
}

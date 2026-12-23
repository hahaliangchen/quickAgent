use super::{control, grid, selected};
use crate::kernel::{DbDialect, build_commit_rollback_sql};
use crate::state::{DbMessage, DbStudioState, DbTab, Message, db_display_value, value_text};
use crate::theme::{Palette, flat_surface, paper_scroll, rgba};
use crate::views::semibold_font;
use crate::views::ui::{paper_checkbox_style, paper_input_style};
use iced::widget::{checkbox, column, container, row, text, text_input};
use iced::{Element, Length};

pub(super) fn structure(tab: &DbTab, p: Palette) -> Element<'_, Message> {
    let Some(meta) = &tab.structure else {
        let mut loading = column![text(if tab.busy {
            "正在读取表结构…"
        } else {
            "无结构信息"
        })
        .size(12)
        .shaping(text::Shaping::Advanced)].spacing(6);
        if tab.query_id.is_some() {
            loading = loading.push(control("取消查询", (!tab.cancelling).then_some(DbMessage::CancelQuery), p));
        }
        return loading.into();
    };
    let heading = |label| {
        text(label)
            .size(13)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
    };
    let mut items = column![heading("字段 · 类型 · 可空 · 默认值 · 主键")].spacing(7);
    use crate::state::{DbDesignKind as Kind,DbStudioOp};
    let action=|k|Some(DbMessage::Studio(DbStudioOp::Design(k)));
    items=items.push(row![
        control("新建索引",action(Kind::Index),p),
        control("删除索引",(!meta.indexes.is_empty()).then(||action(Kind::Drop).unwrap()),p),
        control("添加字段",action(Kind::Add),p),
        control("重命名字段",action(Kind::Rename),p),
    ].spacing(6));
    items=items.push(row![
        control("修改字段属性",action(Kind::Alter),p),
        control("复制表",action(Kind::CopyTable),p),
        control("重命名表",action(Kind::RenameTable),p),
        control("清空表",action(Kind::ClearTable),p),
        control("删除表",action(Kind::DropTable),p),
    ].spacing(6));
    for c in &meta.columns {
        let flags = format!(
            "{}{}{}",
            if c.nullable { "NULL" } else { "NOT NULL" },
            if c.primary_key { " · PK" } else { "" },
            if c.generated { " · GENERATED" } else { "" }
        );
        let default = c.default.as_ref().map_or_else(|| "—".into(), value_text);
        items = items.push(grid::rich(
            format!(
                "{}   ·   {}   ·   {}   ·   {}",
                c.name, c.data_type, flags, default
            ),
            1600.0,
            p,
            true,
        ));
    }
    items = items.push(heading("索引"));
    if meta.indexes.is_empty() {
        items = items.push(text("无索引").size(12).shaping(text::Shaping::Advanced));
    }
    for index in &meta.indexes {
        items = items.push(grid::rich(
            serde_json::to_string_pretty(index).unwrap_or_default(),
            1600.0,
            p,
            true,
        ));
    }
    items = items.push(heading("建表 DDL")).push(grid::rich(
        meta.ddl
            .clone()
            .unwrap_or_else(|| "服务端未返回 DDL".into()),
        1600.0,
        p,
        true,
    ));
    paper_scroll(items, p)
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
}

pub(super) fn dialog(db: &DbStudioState, p: Palette) -> Option<Element<'_, Message>> {
    use DbMessage::*;
    let mut contents = column![].spacing(10);
    if let Some(content)=super::studio::dialog(db,p) {
        return Some(container(content).width(Length::Fill).max_width(640.0).padding(18)
            .style(move |_|flat_surface(p.bg_paper,10.0.into())).into());
    }
    if let Some(commit) = &db.commit {
        let t = db.tabs.iter().find(|t| t.id == commit.tab)?;
        let source = t.target.as_ref().map_or("未绑定", |target| target.label());
        let mut preview = commit
            .patches
            .iter()
            .map(|patch| {
                format!(
                    "{} (主键 {})\n  旧值: {}\n  新值: {}",
                    patch.column,
                    serde_json::json!(patch.keys),
                    db_display_value(&patch.previous),
                    db_display_value(&patch.value),
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        for row in &commit.inserts {
            preview.push_str(&format!(
                "\n\n新增行（未填写的列使用默认值）: {}",
                serde_json::json!(row)
            ));
        }
        for row in &commit.deletes {
            preview.push_str(&format!(
                "\n\n删除行（主键 {}）",
                serde_json::json!(row.keys)
            ));
        }
        let dialect = t
            .connection(&db.connections)
            .map(|c| DbDialect::from_driver(&c.driver))
            .unwrap_or(DbDialect::Sqlite);
        let rollback_sql = build_commit_rollback_sql(dialect, &t.schema, &t.table, commit);
        contents = contents
            .push(
                text("事务预览")
                    .size(18)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced),
            )
            .push(
                text(format!(
                    "{source} · {} · {} 项更改（同一事务）",
                    t.title,
                    commit.len()
                ))
                .size(12)
                .shaping(text::Shaping::Advanced),
            )
            .push(
                paper_scroll(grid::rich(preview, 590.0, p, true), p).height(Length::Fixed(150.0)),
            )
            .push(
                row![
                    text("自动生成反向回滚 SQL（Rollback）")
                        .size(12.0)
                        .font(semibold_font())
                        .color(rgba(p.brand_deep))
                        .shaping(text::Shaping::Advanced),
                    iced::widget::space::horizontal(),
                    control("复制回滚 SQL", Some(CopyRollbackSql(rollback_sql.clone())), p)
                        .padding([3, 8]),
                ]
                .align_y(iced::Alignment::Center),
            )
            .push(
                paper_scroll(grid::rich(rollback_sql, 590.0, p, true), p)
                    .height(Length::Fixed(96.0)),
            );
        if commit.prod {
            contents = contents.push(
                checkbox(commit.confirmed)
                    .label("确认写入 PROD 生产环境")
                    .size(16)
                    .text_size(12.5)
                    .text_shaping(text::Shaping::Advanced)
                    .style(paper_checkbox_style(p))
                    .on_toggle(|b| Message::Db(ConfirmProd(b))),
            );
        }
        contents = contents.push(
            row![
                control("取消", Some(CancelDialog), p),
                selected("确认提交", Commit, p).on_press_maybe(
                    (!commit.prod || commit.confirmed).then_some(Message::Db(Commit))
                )
            ]
            .spacing(8),
        );
    } else if let Some(preview) = &db.diagnosis_commit {
        contents = contents
            .push(
                text("诊治修正单 · 事务预览")
                    .size(18)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced),
            )
            .push(
                text(format!(
                    "已人工勾选 {} 项修正（同一事务执行，附带完整反向回滚 SQL）",
                    preview.proposal_ids.len()
                ))
                .size(12)
                .color(rgba(p.ink_2))
                .shaping(text::Shaping::Advanced),
            )
            .push(
                text("正向修正 SQL（Forward）")
                    .size(12)
                    .font(semibold_font())
                    .color(rgba(p.ink_1))
                    .shaping(text::Shaping::Advanced),
            )
            .push(
                paper_scroll(grid::rich(preview.forward_sql.clone(), 590.0, p, true), p)
                    .height(Length::Fixed(145.0)),
            )
            .push(
                row![
                    text("反向回滚 SQL（Rollback）")
                        .size(12)
                        .font(semibold_font())
                        .color(rgba(p.brand_deep))
                        .shaping(text::Shaping::Advanced),
                    iced::widget::space::horizontal(),
                    control(
                        "复制回滚 SQL",
                        Some(CopyRollbackSql(preview.rollback_sql.clone())),
                        p,
                    )
                    .padding([3, 8]),
                ]
                .align_y(iced::Alignment::Center),
            )
            .push(
                paper_scroll(grid::rich(preview.rollback_sql.clone(), 590.0, p, true), p)
                    .height(Length::Fixed(115.0)),
            );
        if preview.prod {
            contents = contents.push(
                checkbox(preview.confirmed)
                    .label("确认写入 PROD 生产环境")
                    .size(16)
                    .text_size(12.5)
                    .text_shaping(text::Shaping::Advanced)
                    .style(paper_checkbox_style(p))
                    .on_toggle(|b| Message::Db(ConfirmDiagnosisProd(b))),
            );
        }
        contents = contents.push(
            row![
                control("取消", Some(CancelDialog), p),
                selected("确认执行修正单", ExecuteDiagnosisCommit, p).on_press_maybe(
                    (!preview.prod || preview.confirmed)
                        .then_some(Message::Db(ExecuteDiagnosisCommit))
                ),
            ]
            .spacing(8),
        );
    } else if db.quick_jump_open {
        let q = db.quick_jump_query.trim().to_ascii_lowercase();
        let matches: Vec<&String> = db
            .tables
            .iter()
            .filter(|t| q.is_empty() || t.to_ascii_lowercase().contains(&q))
            .take(18)
            .collect();
        contents = contents
            .push(
                row![
                    text("快速跳表 (Ctrl+K)")
                        .size(17)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced),
                    iced::widget::space::horizontal(),
                    control("关闭", Some(QuickJump(false)), p).padding([3, 8]),
                ]
                .align_y(iced::Alignment::Center),
            )
            .push(
                text_input("输入表名关键字，回车直接打开…", &db.quick_jump_query)
                    .size(13.0)
                    .padding([8, 11])
                    .style(paper_input_style(p))
                    .on_input(|s| Message::Db(QuickJumpQuery(s)))
                    .on_submit(Message::Db(QuickJumpSubmit)),
            );
        let mut list = column![].spacing(5).width(Length::Fill);
        if db.diagnosis.is_some() {
            list = list.push(
                row![
                    selected("打开当前库-码诊治图", OpenDiagnosis, p),
                    control("+ 新建 SQL 查询", Some(NewSql), p),
                ]
                .spacing(6),
            );
        }
        if matches.is_empty() {
            list = list.push(
                text("当前连接下没有匹配的数据表")
                    .size(12.0)
                    .color(rgba(p.ink_3))
                    .shaping(text::Shaping::Advanced),
            );
        } else {
            for tbl in matches {
                let row_hint = db
                    .table_objects
                    .get(tbl)
                    .and_then(|o| o.estimated_rows)
                    .map(|n| format!("≈ {n} 行"))
                    .unwrap_or_default();
                list = list.push(
                    row![
                        control(
                            if row_hint.is_empty() {
                                tbl.clone()
                            } else {
                                format!("{tbl}   ({row_hint})")
                            },
                            Some(Open(tbl.clone(), crate::state::DbTabKind::Table)),
                            p,
                        )
                        .width(Length::Fill),
                        control(
                            "结构",
                            Some(Open(tbl.clone(), crate::state::DbTabKind::Structure)),
                            p,
                        ),
                    ]
                    .spacing(6)
                    .align_y(iced::Alignment::Center),
                );
            }
        }
        contents = contents.push(
            paper_scroll(list, p)
                .width(Length::Fill)
                .height(Length::Fixed(270.0)),
        );
    } else if let Some(path) = &db.export_path {
        contents = contents
            .push(
                text("导出 .xlsx")
                    .size(17)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced),
            )
            .push(
                text_input("工作区相对路径", path)
                    .size(12.5)
                    .padding([7, 10])
                    .style(paper_input_style(p))
                    .on_input(|path| Message::Db(ExportPath(path))),
            )
            .push(
                row![
                    control("取消", Some(CancelDialog), p),
                    selected("导出", Export, p)
                ]
                .spacing(8),
            );
    } else {
        return None;
    }
    if let Some(error) = &db.error {
        contents = contents.push(
            text(error)
                .size(12)
                .color(rgba(p.coral))
                .shaping(text::Shaping::Advanced),
        );
    }
    Some(
        container(contents)
            .width(Length::Fill)
            .max_width(620.0)
            .padding(18)
            .style(move |_| flat_surface(p.bg_paper, 8.0.into()))
            .into(),
    )
}

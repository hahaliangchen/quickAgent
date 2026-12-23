use super::{control, selected};
use crate::state::{
    DbDesignKind as Kind,
    DbMessage::{self, Studio},
    DbStudioOp::*,
    DbStudioState, Message,
};
use crate::theme::{Palette, paper_scroll, rgba};
use crate::views::ui::{paper_checkbox_style, paper_input_style, paper_pick_list};
use iced::widget::{checkbox, column, row, text, text_input};
use iced::{Element, Length};

pub(super) fn dialog<'a>(db: &'a DbStudioState, p: Palette) -> Option<Element<'a, Message>> {
    let label = |s: String| text(s).size(13).shaping(text::Shaping::Advanced);
    let cancel = || control("取消", Some(DbMessage::CancelDialog), p);
    if let Some(form) = &db.designer {
        let title = match form.kind {
            Kind::Create => "新建表",
            Kind::Index => "新建索引",
            Kind::Add => "添加字段",
            Kind::Rename => "重命名字段",
            Kind::Drop => "删除索引",
            Kind::RenameTable => "重命名表",
            Kind::CopyTable => "复制表",
            Kind::ClearTable => "清空表 · 删除全部记录",
            Kind::DropTable => "删除表及全部数据",
            Kind::Alter => "修改字段属性",
        };
        let mut body = column![
            label(format!(
                "{title} · {} · {}.{}",
                form.target.label(),
                form.schema,
                form.table
            ))
            .size(16)
        ]
        .spacing(10);
        if form.kind == Kind::Create {
            body = body.push(
                text_input("表名", &form.table)
                    .style(paper_input_style(p))
                    .on_input(|v| Message::Db(Studio(Table(v)))),
            );
        }
        if !matches!(
            form.kind,
            Kind::Drop | Kind::DropTable | Kind::ClearTable | Kind::Alter
        ) {
            let hint = if form.kind == Kind::Index {
                "索引名"
            } else if matches!(form.kind, Kind::CopyTable | Kind::RenameTable) {
                "同一架构下的新表名"
            } else {
                "新字段名"
            };
            body = body.push(
                text_input(hint, &form.name)
                    .style(paper_input_style(p))
                    .on_input(|v| Message::Db(Studio(Name(v)))),
            );
        }
        if form.kind == Kind::Alter {
            let options = [
                "设置默认值",
                "移除默认值",
                "字段类型",
                "设为非空",
                "允许为空",
            ]
            .map(str::to_owned)
            .to_vec();
            body = body
                .push(paper_pick_list(
                    options,
                    Some(form.attribute.clone()),
                    |s| Message::Db(Studio(Attribute(s))),
                    p,
                ))
                .push(label(
                    "PostgreSQL 支持全部选项，MySQL 仅支持默认值。SQLite 不自动重建表。".into(),
                ));
        }
        if matches!(form.kind, Kind::Create | Kind::Add) {
            body = body.push(
                row![
                    checkbox(form.not_null)
                        .label("非空")
                        .style(paper_checkbox_style(p))
                        .text_shaping(text::Shaping::Advanced)
                        .on_toggle(|b| Message::Db(Studio(NotNull(b)))),
                    checkbox(form.use_default)
                        .label("指定默认值")
                        .style(paper_checkbox_style(p))
                        .text_shaping(text::Shaping::Advanced)
                        .on_toggle(|b| Message::Db(Studio(UseDefault(b)))),
                ]
                .spacing(16),
            );
        }
        if form.use_default || (form.kind == Kind::Alter && form.attribute == "设置默认值") {
            body = body.push(
                text_input("默认值（仅字面量，留空表示空字符串）", &form.default_value)
                    .style(paper_input_style(p))
                    .on_input(|v| Message::Db(Studio(DefaultValue(v)))),
            );
        }
        if form.kind == Kind::CopyTable {
            body = body
                .push(
                    checkbox(form.flag)
                        .label("同时复制可见数据")
                        .style(paper_checkbox_style(p))
                        .text_shaping(text::Shaping::Advanced)
                        .on_toggle(|v| Message::Db(Studio(Flag(v)))),
                )
                .push(label(
                    "复制查询结果列，不保留索引、主外键、默认值或触发器。".into(),
                ));
        }
        if matches!(form.kind, Kind::Create | Kind::Add)
            || (form.kind == Kind::Alter && form.attribute == "字段类型")
        {
            let types = [
                "text",
                "integer",
                "bigint",
                "boolean",
                "date",
                "timestamp",
                "decimal",
                "varchar",
            ]
            .map(str::to_owned)
            .to_vec();
            body = body.push(paper_pick_list(
                types,
                Some(form.data_type.clone()),
                |s| Message::Db(Studio(Type(s))),
                p,
            ));
        }
        if matches!(form.kind, Kind::Index | Kind::Create) {
            body = body.push(
                checkbox(form.flag)
                    .label(if form.kind == Kind::Index {
                        "唯一索引"
                    } else {
                        "设为主键"
                    })
                    .style(paper_checkbox_style(p))
                    .text_shaping(text::Shaping::Advanced)
                    .on_toggle(|v| Message::Db(Studio(Flag(v)))),
            );
        }
        if !form.choices.is_empty() {
            let hint = match form.kind {
                Kind::Index => "按点击顺序选择索引列，可多选",
                Kind::Drop => "选择要删除的索引",
                _ => "选择原字段",
            };
            let mut choices = column![label(hint.into()).color(rgba(p.ink_2))].spacing(4);
            for col in &form.choices {
                let msg = Studio(Pick(col.to_owned()));
                choices = choices.push(
                    if let Some(i) = form.selected.iter().position(|s| s == col) {
                        selected(format!("{} · {col}", i + 1), msg, p)
                    } else {
                        control(col.clone(), Some(msg), p)
                    },
                );
            }
            body = body.push(paper_scroll(choices, p).height(Length::Fixed(146.0)));
        }
        if matches!(form.kind, Kind::Index | Kind::Create) {
            body = body.push(control(
                if form.kind == Kind::Index {
                    "＋ 加入并继续添加索引"
                } else {
                    "＋ 加入并继续添加字段"
                },
                form.current().map(|_| Studio(AddItem)),
                p,
            ));
        }
        if !form.items.is_empty() {
            let mut queued = column![].spacing(4);
            for (i, row) in form.items.iter().enumerate() {
                let detail = if form.kind == Kind::Index {
                    format!(
                        "{} {}",
                        if row["unique"] == true {
                            "唯一"
                        } else {
                            "普通"
                        },
                        row["columns"]
                    )
                } else {
                    format!(
                        "{} {} {} {}",
                        row["data_type"],
                        if row["primary_key"] == true {
                            "主键"
                        } else {
                            ""
                        },
                        if row["not_null"] == true {
                            "非空"
                        } else {
                            ""
                        },
                        if row["default_value"].is_string() {
                            format!("默认 {}", row["default_value"])
                        } else {
                            String::new()
                        }
                    )
                };
                queued = queued.push(
                    row![
                        control("移除", Some(Studio(Remove(i))), p),
                        label(format!("{} · {detail}", row["name"]))
                    ]
                    .spacing(8),
                );
            }
            body = body.push(paper_scroll(queued, p).height(Length::Fixed(80.0)));
        }
        let preview = selected("预览变更", Studio(Preview), p)
            .on_press_maybe(form.intent().map(|_| Message::Db(Studio(Preview))));
        return Some(
            column![
                paper_scroll(body, p).height(Length::Shrink),
                row![cancel(), preview].spacing(8)
            ]
            .spacing(10)
            .into(),
        );
    }
    let tab = db.tab().filter(|t| t.execution.review)?;
    let run = &tab.execution;
    let plan = &run.plan;
    let src = &plan["source"];
    let prod = src["env"] == "prod";
    let target = src["database"]
        .as_str()
        .or_else(|| src["file"].as_str())
        .unwrap_or_default();
    let title = format!(
        "确认变更 · {} · {} · {target}",
        src["env"].as_str().unwrap_or_default().to_uppercase(),
        src["name"].as_str().unwrap_or_default()
    );
    let mut body = column![
        label(title).size(16),
        label(format!(
            "{} · {} · {} 条写入",
            src["driver"].as_str().unwrap_or_default(),
            src["host"].as_str().unwrap_or("本地"),
            plan["writes"]
        ))
    ]
    .spacing(10);
    let mut lines = vec![];
    for (i, step) in plan["steps"].as_array()?.iter().enumerate() {
        let params = if step["params"].as_array().is_some_and(|a| !a.is_empty()) {
            format!("\n参数：{}", step["params"])
        } else {
            String::new()
        };
        lines.push(format!(
            "#{} {}  {}{params}",
            i + 1,
            if step["write"] == true {
                "写入"
            } else {
                "查询"
            },
            step["sql"].as_str()?
        ));
    }
    let warning = if plan["mixed"] == true {
        "混合批次逐条提交，出错即停，已提交的语句不会回滚。"
    } else if src["driver"] == "mysql" {
        "MySQL 的 DDL 可能隐式提交，非事务表无法回滚。失败后请逐条核对。"
    } else {
        "同一事务提交，出错回滚。请核对目标和影响范围，提交后不会自动撤销。"
    };
    body = body.push(label(warning.into()).color(rgba(p.coral))).push(
        paper_scroll(label(lines.join("\n\n")).width(Length::Fill), p).height(Length::Fixed(210.0)),
    );
    if plan["action"] == "copy_table" {
        body = body.push(label(
            "仅复制可见结果列，索引、约束、默认值和触发器不会复制。".into(),
        ));
    }
    if plan["destructive"] == true {
        let name = plan["table"].as_str().unwrap_or_default();
        let action = if plan["action"] == "drop_table" {
            "删除整张表及数据"
        } else {
            "删除表内全部记录"
        };
        body = body
            .push(
                label(format!(
                    "将{action}，可能触发级联删除。请确认已有备份并输入：{name}"
                ))
                .color(rgba(p.coral)),
            )
            .push(
                text_input("完整表名", &run.confirmation)
                    .style(paper_input_style(p))
                    .on_input(|v| Message::Db(Studio(ConfirmTable(v)))),
            );
    }
    if prod {
        body = body.push(
            checkbox(run.confirmed)
                .label("已核对目标并允许写入 PROD 生产环境")
                .style(paper_checkbox_style(p))
                .text_shaping(text::Shaping::Advanced)
                .on_toggle(|v| Message::Db(Studio(Acknowledge(v)))),
        );
    }
    if let Some(error) = &db.error {
        body = body.push(label(error.clone()).color(rgba(p.coral)));
    }
    let msg = Studio(Apply(tab.id));
    let apply = selected("确认执行", msg.clone(), p)
        .on_press_maybe(run.ready().then_some(Message::Db(msg)));
    Some(body.push(row![cancel(), apply].spacing(8)).into())
}

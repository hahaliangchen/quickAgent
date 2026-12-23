use super::*;
use DbMessage::Studio;
use DbStudioOp::*;

fn script(content: &text_editor::Content, all: bool) -> Value {
    if !all && let Some(selected) = content.selection().filter(|s| !s.is_empty()) {
        return json!({"action":"script","sql":selected});
    }
    let sql = editor_text(content);
    let pos = content.cursor().position;
    let at = sql
        .split_inclusive('\n')
        .take(pos.line)
        .map(str::len)
        .sum::<usize>()
        + pos.column;
    json!({"action":"script","sql":sql,"cursor":(!all).then_some(at.min(sql.len()))})
}
fn load_result(t: &mut DbTab, i: usize) {
    let Some((_, sql, v)) = t.execution.pages.get(i) else {
        return;
    };
    if let Ok(page) = serde_json::from_value(v.clone()) {
        t.grid = DbGrid {
            limit: 500,
            ..Default::default()
        };
        t.grid.load(page, None);
        t.executed_sql = sql.clone();
    }
}
fn draft(tab: &mut DbTab, request: Value, plan: Value) {
    let sql = plan["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["sql"].as_str())
        .collect::<Vec<_>>()
        .join(";\n");
    tab.sql = text_editor::Content::with_text(&sql);
    tab.execution = DbExecution {
        request,
        plan,
        review: true,
        ..Default::default()
    };
}

impl QuickAgentApp {
    pub(super) fn db_run(&mut self, explain: bool, all: bool) -> Task<Message> {
        let db = &mut self.state.db;
        if db.designer.is_some()
            || db.export_path.is_some()
            || db.quick_jump_open
            || db.drawer.is_some()
            || db.commit.is_some()
            || db.diagnosis_commit.is_some()
        {
            return Task::none();
        }
        let selected = db.target.clone();
        let Some(t) = db
            .tab_mut()
            .filter(|t| t.kind == DbTabKind::Sql && !t.busy && !t.execution.review)
        else {
            return Task::none();
        };
        if t.target.is_none() {
            t.target = selected;
        }
        let Some(target) = &t.target else {
            t.error = Some("请选择连接".into());
            return Task::none();
        };
        let mut body = request_target(target, &t.workspace);
        body["intent"] = script(&t.sql, all);
        let id = t.id;
        self.db_start_plan(id, body, explain)
    }
    fn db_start_plan(&mut self, id: u64, body: Value, explain: bool) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let db = &mut self.state.db;
        db.error = None;
        db.notice = None;
        let Some(t) = db.tab_by_id(id) else {
            return Task::none();
        };
        t.execution = DbExecution {
            request: body.clone(),
            explain,
            ..Default::default()
        };
        t.error = None;
        t.explain = None;
        t.busy = true;
        t.executed_sql.clear();
        t.grid = DbGrid::default();
        work(
            move || client.db_studio(&body),
            move |r| Studio(Planned(id, r)),
        )
    }
    pub(super) fn db_studio_op(&mut self, op: DbStudioOp) -> Task<Message> {
        let db = &mut self.state.db;
        match op {
            RunAll => return self.db_run(false, true),
            Planned(id, result) => {
                let Some(t) = db.tab_by_id(id) else {
                    return Task::none();
                };
                t.busy = false;
                let plan = match result {
                    Ok(v) => v,
                    Err(e) => {
                        t.error = Some(e);
                        return Task::none();
                    }
                };
                let write = plan["writes"].as_u64().unwrap_or_default() > 0;
                if t.execution.explain
                    && (write || plan["steps"].as_array().is_none_or(|a| a.len() != 1))
                {
                    t.error = Some("Explain 仅支持一条只读查询".into());
                    return Task::none();
                }
                if t.kind == DbTabKind::Ai {
                    let request = t.execution.request.take();
                    draft(t, request, plan);
                    return Task::none();
                }
                t.execution.plan = plan;
                if write {
                    t.execution.review = true;
                } else {
                    return self.db_next(id);
                }
            }
            ConfirmTable(value) => {
                if let Some(t) = db.tab_mut().filter(|t| t.execution.review) {
                    t.execution.confirmation = value;
                }
            }
            Acknowledge(flag) => {
                if let Some(t) = db.tab_mut().filter(|t| t.execution.review) {
                    t.execution.confirmed = flag;
                }
            }
            Apply(id) => {
                let Some(current) = db
                    .tab()
                    .filter(|t| t.id == id && t.execution.review && !t.busy)
                else {
                    return Task::none();
                };
                if !current.execution.ready() {
                    return Task::none();
                }
                if matches!(
                    current.execution.plan["action"].as_str(),
                    Some("drop_table" | "clear_table" | "rename_table" | "alter_column")
                ) && db.tabs.iter().any(|t| {
                    t.id != id
                        && t.target == current.target
                        && t.workspace == current.workspace
                        && t.table == current.table
                        && t.schema == current.schema
                        && (t.busy || t.grid.changes() > 0 || t.grid.editing.is_some())
                }) {
                    db.error = Some("请先处理该表的未提交编辑或等待操作完成，再重新预览".into());
                    return Task::none();
                }
                let Some(t) = db.tab_mut() else {
                    return Task::none();
                };
                if t.title.starts_with("AI 待审核 · ") {
                    t.title = format!("AI 变更 · {}", t.table);
                }
                t.execution.review = false;
                return self.db_next(id);
            }
            Finished(id, at, result) => return self.db_finish_step(id, at, result),
            Page(i) => {
                if let Some(t) = db.tab_mut() {
                    load_result(t, i)
                }
            }
            Design(kind) => {
                db.error = None;
                let (target, workspace, schema, table, choices) = if kind == DbDesignKind::Create {
                    let Some(target) = db.target.clone() else {
                        return Task::none();
                    };
                    (
                        target,
                        db.workspace.clone(),
                        db.selected_schema.clone(),
                        String::new(),
                        vec![],
                    )
                } else {
                    let Some(tab) = db.tab() else {
                        return Task::none();
                    };
                    let (Some(meta), Some(target)) = (&tab.structure, tab.target.clone()) else {
                        return Task::none();
                    };
                    let choices = if kind == DbDesignKind::Drop {
                        meta.indexes
                            .iter()
                            .filter_map(|v| v["name"].as_str().map(str::to_owned))
                            .collect()
                    } else {
                        meta.columns.iter().map(|c| c.name.clone()).collect()
                    };
                    (
                        target,
                        tab.workspace.clone(),
                        tab.schema.clone(),
                        tab.table.clone(),
                        choices,
                    )
                };
                db.designer = Some(DbDesigner {
                    kind,
                    table,
                    schema,
                    target,
                    workspace,
                    choices: if matches!(
                        kind,
                        DbDesignKind::RenameTable
                            | DbDesignKind::CopyTable
                            | DbDesignKind::ClearTable
                            | DbDesignKind::DropTable
                    ) {
                        vec![]
                    } else {
                        choices
                    },
                    selected: vec![],
                    name: String::new(),
                    data_type: "text".into(),
                    flag: false,
                    not_null: false,
                    use_default: false,
                    attribute: "设置默认值".into(),
                    default_value: String::new(),
                    items: vec![],
                });
            }
            op => {
                let Some(form) = db.designer.as_mut() else {
                    return Task::none();
                };
                match op {
                    Name(s) => form.name = s,
                    Table(s) => form.table = s,
                    Type(s) => form.data_type = s,
                    Flag(b) => form.flag = b,
                    Attribute(v) => form.attribute = v,
                    DefaultValue(v) => form.default_value = v,
                    UseDefault(b) => form.use_default = b,
                    NotNull(b) => form.not_null = b,
                    Pick(col) => {
                        if let Some(i) = form.selected.iter().position(|v| *v == col) {
                            form.selected.remove(i);
                        } else {
                            if form.kind != DbDesignKind::Index {
                                form.selected.clear();
                            }
                            form.selected.push(col);
                        }
                    }
                    Remove(i) => {
                        if i < form.items.len() {
                            form.items.remove(i);
                        }
                    }
                    AddItem => {
                        if let Some(item) = form.current() {
                            form.items.push(item);
                            form.name.clear();
                            form.selected.clear();
                            form.flag = false;
                            form.use_default = false;
                            form.default_value.clear();
                            form.not_null = false;
                        }
                    }
                    Preview => {
                        let Some(intent) = form.intent() else {
                            return Task::none();
                        };
                        let mut req = request_target(&form.target, &form.workspace);
                        req["intent"] = intent;
                        req["table"] = json!(form.table.trim());
                        if !form.schema.is_empty() {
                            req["schema"] = json!(form.schema);
                        }
                        let form = db.designer.take().unwrap();
                        let id = db.open(
                            DbTabKind::Ai,
                            format!("变更 · {}", form.table),
                            form.schema,
                            form.table,
                        );
                        let t = db.tab_by_id(id).unwrap();
                        t.workspace = form.workspace;
                        t.target = Some(form.target);
                        return self.db_start_plan(id, req, false);
                    }
                    _ => {}
                }
            }
        }
        Task::none()
    }
    fn db_next(&mut self, id: u64) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let Some(t) = self.state.db.tab_by_id(id) else {
            return Task::none();
        };
        let run = &t.execution;
        let at = run.step;
        let step = &run.plan["steps"][at];
        let Some(sql) = step["sql"].as_str() else {
            t.error = Some("执行计划无效".into());
            return Task::none();
        };
        t.busy = true;
        let reply = move |r| Studio(Finished(id, at, r));
        if step["write"] == true {
            let mut body = run.request.clone();
            body["reviewed"] = run.plan.clone();
            body["step"] = json!(at);
            body["confirm_prod"] = json!(run.confirmed);
            if run.plan["destructive"] == true {
                body["confirm_table"] = json!(run.confirmation);
            }
            return work(move || client.db_studio(&body), reply);
        }
        let target = request_target(t.target.as_ref().unwrap(), &t.workspace);
        let mut body = payload(&target, sql, 500, 0);
        if run.explain {
            return work(move || client.db_explain(&body), reply);
        }
        let query = uuid::Uuid::new_v4().to_string();
        body["diagnostic_id"] = json!(query);
        t.query_id = Some(query);
        work(move || client.db_query(&body), reply)
    }
    fn db_finish_step(
        &mut self,
        id: u64,
        at: usize,
        result: Result<Value, String>,
    ) -> Task<Message> {
        let db = &mut self.state.db;
        let Some(t) = db
            .tab_by_id(id)
            .filter(|t| t.busy && t.execution.step == at)
        else {
            return Task::none();
        };
        t.busy = false;
        t.query_id = None;
        let stopped = std::mem::take(&mut t.cancelling);
        let run = &mut t.execution;
        let total = run.plan["steps"].as_array().map_or(0, Vec::len);
        let write = run.plan["steps"][at]["write"] == true;
        let sql = run.plan["steps"][at]["sql"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let v = match result {
            Ok(v) => v,
            Err(e) => {
                let hint = if write {
                    "写入结果请先核对，勿直接重试"
                } else {
                    "后续未执行"
                };
                let pos = if write && total > 1 && run.plan["mixed"] != true {
                    "写入批次".to_string()
                } else {
                    format!("第 {}/{} 条", at + 1, total)
                };
                t.error = Some(format!("{pos}停止 · {hint}：{e}"));
                return Task::none();
            }
        };
        if write {
            let Some(results) = v["results"].as_array().filter(|r| !r.is_empty()) else {
                t.error = Some("无法确认提交结果，请核对数据库".into());
                return Task::none();
            };
            for item in results {
                run.step += 1;
                run.messages.push(format!(
                    "#{} 写入成功 · 影响 {} 行 · {} ms",
                    run.step, item["rows_affected"], item["elapsed_ms"]
                ));
            }
        } else {
            run.step += 1;
            if run.explain {
                t.explain = serde_json::to_string_pretty(&v).ok();
            } else {
                let bytes = serde_json::to_vec(&v).map_or(0, |v| v.len());
                run.messages.push(format!(
                    "#{} 查询 · {} 行{} · {} ms",
                    at + 1,
                    v["rows"].as_array().map_or(0, Vec::len),
                    if v["truncated"] == true {
                        "（已截断）"
                    } else {
                        ""
                    },
                    v["elapsed_ms"]
                ));
                while !run.pages.is_empty() && run.page_bytes + bytes > 24 * 1024 * 1024 {
                    let old = run.pages.remove(0);
                    run.page_bytes = run
                        .page_bytes
                        .saturating_sub(serde_json::to_vec(&old.2).map_or(0, |v| v.len()));
                    if !run.messages.iter().any(|s| s.starts_with("缓存")) {
                        run.messages.push("缓存达到 24 MiB，仅保留最近结果".into());
                    }
                }
                run.page_bytes += bytes;
                run.pages.push((at + 1, sql.clone(), v));
            }
        }
        let next = run.step < total;
        let refresh = run.plan["writes"].as_u64().unwrap_or_default() > 0;
        if !write && !run.explain {
            let i = run.pages.len() - 1;
            load_result(t, i);
        }
        if !write {
            db.query_history.retain(|s| s != &sql);
            db.query_history.push_front(sql);
            db.query_history.truncate(20);
        }
        if next && !stopped {
            return self.db_next(id);
        }
        if next {
            db.notice = Some("已停止，未执行剩余语句".into());
        }
        if refresh {
            return self.db_refresh_after_write(id);
        }
        Task::none()
    }

    // Refresh open structure tabs without switching the user's active connection or
    // replacing a data grid which may still contain unsaved cell edits.
    fn db_refresh_after_write(&mut self, id: u64) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let db = &mut self.state.db;
        let Some(src) = db.tabs.iter().find(|tab| tab.id == id) else {
            return Task::none();
        };
        let action = src.execution.plan["action"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let renamed = src.execution.request["intent"]["to"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let (target, workspace, table, schema) = (
            src.target.clone(),
            src.workspace.clone(),
            src.table.clone(),
            src.schema.clone(),
        );
        if matches!(
            action.as_str(),
            "drop_table" | "rename_table" | "clear_table" | "alter_column"
        ) {
            for tab in &mut db.tabs {
                if !matches!(tab.kind, DbTabKind::Table | DbTabKind::Structure)
                    || tab.busy
                    || tab.target != target
                    || tab.workspace != workspace
                    || tab.schema != schema
                    || tab.table != table
                {
                    continue;
                }
                if tab.grid.changes() > 0 || tab.grid.editing.is_some() {
                    tab.error = Some("表已变更，请核对未提交的编辑".into());
                    tab.grid.needs_reload = true;
                    continue;
                }
                if action == "rename_table" {
                    tab.table = renamed.clone();
                    tab.title = renamed.clone();
                }
                tab.grid = DbGrid::default();
                tab.structure = None;
                if action == "drop_table" {
                    tab.target = None;
                    tab.error = Some("该表已删除，请关闭此标签页".into());
                }
            }
        }
        let catalog = db.target == target && db.workspace == workspace;
        let affected = if action == "rename_table" {
            renamed
        } else {
            table
        };
        let ids = db
            .tabs
            .iter()
            .filter(|tab| {
                (tab.kind == DbTabKind::Structure
                    || (tab.kind == DbTabKind::Table
                        && matches!(
                            action.as_str(),
                            "rename_table" | "clear_table" | "alter_column"
                        )))
                    && !tab.busy
                    && tab.grid.changes() == 0
                    && tab.grid.editing.is_none()
                    && tab.target == target
                    && tab.workspace == workspace
                    && (affected.is_empty() || (tab.table == affected && tab.schema == schema))
            })
            .map(|tab| tab.id)
            .collect::<Vec<_>>();
        let mut tasks = ids
            .into_iter()
            .map(|id| self.db_refresh_metadata(id, client.clone()))
            .collect::<Vec<_>>();
        if catalog {
            tasks.push(self.update_db(DbMessage::Catalog));
        }
        Task::batch(tasks)
    }
    pub(super) fn db_accept_studio_action(&mut self, p: &Value) -> Task<Message> {
        let workspace = strip_verbatim_prefix(&self.state.active_workspace()).replace('\\', "/");
        let Some(root) = p["workspace_root"].as_str() else {
            return Task::none();
        };
        if !same_workspace_path(root.strip_prefix("//?/").unwrap_or(root), &workspace) {
            self.state.db.error = Some("AI 数据库操作来自不同工作区，未应用".into());
            return Task::none();
        }
        let Some(target) = p["connection_id"]
            .as_str()
            .map(|s| DbTarget::Saved(s.into()))
            .or_else(|| p["sqlite_path"].as_str().map(|s| DbTarget::File(s.into())))
        else {
            return Task::none();
        };
        let (Some(table), Some(schema)) = (p["table"].as_str(), p["schema"].as_str()) else {
            return Task::none();
        };
        let db = &mut self.state.db;
        if db.commit.is_some()
            || db.tab().is_some_and(|t| t.execution.review)
            || db.designer.is_some()
            || db.diagnosis_commit.is_some()
            || db.export_path.is_some()
        {
            db.error = Some("请先完成当前对话框，再重新请求 AI 操作".into());
            return Task::none();
        }
        let mut tasks = vec![
            self.update_db(DbMessage::Target(target.clone())),
            self.update_db(DbMessage::Schema(schema.into())),
        ];
        self.state.active_dock = ActiveDock::Database;
        if self.state.db.connections.is_empty() {
            tasks.push(self.update_db(DbMessage::Connections));
        }
        match p["intent"]["action"].as_str() {
            Some("structure") => tasks.push(self.db_open_table(
                schema.into(),
                table.into(),
                DbTabKind::Structure,
                None,
            )),
            Some("browse") => tasks.push(self.db_open_table(
                schema.into(),
                table.into(),
                DbTabKind::Table,
                Some(p["intent"].clone()),
            )),
            Some(
                "create_table" | "rename_column" | "add_column" | "create_index" | "drop_index"
                | "edit_rows" | "copy_table" | "clear_table" | "rename_table" | "drop_table"
                | "alter_column",
            ) if p["review"]["status"] == "awaiting_confirmation" => {
                let mut body = request_target(&target, &workspace);
                body["schema"] = json!(schema);
                body["table"] = json!(table);
                body["intent"] = p["intent"].clone();
                let db = &mut self.state.db;
                let id = db.open(
                    DbTabKind::Ai,
                    format!("AI 待审核 · {table}"),
                    schema.into(),
                    table.into(),
                );
                let mut plan = p["review"].clone();
                plan.as_object_mut().unwrap().remove("workspace_root");
                draft(db.tab_by_id(id).unwrap(), body, plan);
            }
            _ => {}
        }
        Task::batch(tasks)
    }
    pub(super) fn db_apply_browse(&mut self, id: u64) -> Task<Message> {
        let Some(t) = self.state.db.tab_by_id(id) else {
            return Task::none();
        };
        let Some(intent) = t.focus.take() else {
            return Task::none();
        };
        if t.grid.changes() > 0 || t.grid.editing.is_some() {
            t.error = Some("请先处理未提交的更改".into());
            return Task::none();
        }
        let Some(meta) = &t.structure else {
            return Task::none();
        };
        let sort = if let Some(s) = intent["sort"].as_str() {
            let Some(i) = meta.columns.iter().position(|c| c.name == s) else {
                t.error = Some("排序列不存在，请刷新结构".into());
                return Task::none();
            };
            Some((i, intent["descending"] == true))
        } else {
            None
        };
        let grid = &mut t.grid;
        if grid.columns.is_empty() {
            grid.columns = meta.columns.clone();
        }
        grid.sort = sort;
        let f = &intent["filter"];
        grid.filter = DbFilter {
            column: f["column"].as_str().unwrap_or_default().into(),
            op: f["op"].as_str().unwrap_or("=").into(),
            value: f["value"].as_str().unwrap_or_default().into(),
        };
        grid.applied_filter = f.is_object().then(|| grid.filter.clone());
        grid.invalidate_count();
        grid.reset_page(0);
        grid.needs_reload = true;
        self.db_reload(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::text_editor::{Content, Cursor, Position};
    #[test]
    fn destructive_confirmation_is_separate_from_prod() {
        let mut run = DbExecution::default();
        run.plan = json!({"action":"drop_table","table":"orders","source":{"env":"prod"},"destructive":true});
        assert!(!run.ready());
        run.confirmation = "orders".into();
        assert!(!run.ready());
        run.confirmed = true;
        assert!(run.ready());
        run.confirmation = "orders_old".into();
        assert!(!run.ready());
    }
    #[test]
    fn db_studio_selection_current_and_all_are_distinct() {
        let mut content = Content::with_text("SELECT '城市';\nSELECT 2;");
        let pos = Position { line: 1, column: 0 };
        content.move_to(Cursor {
            position: pos,
            selection: None,
        });
        assert_eq!(script(&content, false)["cursor"], "SELECT '城市';\n".len());
        content.move_to(Cursor {
            position: Position { line: 1, column: 8 },
            selection: Some(pos),
        });
        assert_eq!(script(&content, false)["sql"], "SELECT 2");
        assert!(
            script(&content, true)["sql"]
                .as_str()
                .unwrap()
                .contains("城市")
        );
        assert!(script(&content, true)["cursor"].is_null());
    }
    #[test]
    fn db_studio_ai_draft_does_not_auto_apply_prod_or_switch_workspace() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280., 800.), 1.);
        let workspace = app.state.active_workspace();
        let mut p = json!({"workspace_root":"/elsewhere/another/workspace","connection_id":"test","table":"city","schema":"public",
            "intent":{"action":"create_index","indexes":[{"name":"ix","columns":["phone"]}]},
            "review":{"status":"awaiting_confirmation","source":{"env":"prod"},"writes":1,"steps":[{"write":true,"sql":"CREATE INDEX ix ON city(phone)"}]}});
        let _ = app.db_accept_studio_action(&p);
        assert!(app.state.db.tabs.is_empty());
        p["workspace_root"] = json!(workspace);
        let _ = app.db_accept_studio_action(&p);
        let id = app.state.db.tab().unwrap().id;
        let _ = app.db_studio_op(Apply(id));
        assert!(app.state.db.tab().unwrap().execution.review);
        assert!(!app.state.db.tab().unwrap().busy);
        let _ = app.update_db(DbMessage::CancelDialog);
        assert!(!app.state.db.tab().unwrap().execution.review);
    }
}

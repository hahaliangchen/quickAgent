mod studio;
use crate::{QuickAgentApp, kernel::*, state::*};
use iced::{
    Task,
    widget::{operation, scrollable, text_editor},
};
use serde_json::{Value, json};

fn work<T: Send + 'static>(
    run: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
    reply: impl Fn(Result<T, String>) -> DbMessage + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(run)
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
        },
        move |result| Message::Db(reply(result)),
    )
}

fn cancel_accepted(value: &Value) -> bool {
    matches!(value["status"].as_str(), Some("registered" | "pending"))
}

fn request_target(target: &DbTarget, workspace: &str) -> Value {
    let mut body = target.payload();
    if !workspace.is_empty() {
        body["workspace_root"] = json!(workspace);
    }
    body
}

fn db_grid_connection_prod(tab: &DbTab, connections: &[DbConnection]) -> anyhow::Result<bool> {
    match tab.target.as_ref() {
        Some(DbTarget::File(_)) => Ok(false),
        Some(DbTarget::Saved(_)) => {
            let connection = tab
                .connection(connections)
                .ok_or_else(|| anyhow::anyhow!("连接不可用，不能提交"))?;
            anyhow::ensure!(!connection.read_only, "该连接为只读");
            anyhow::ensure!(
                !connection.driver.eq_ignore_ascii_case("mysql"),
                "未验证 MySQL 表能否回滚，网格仅供浏览"
            );
            anyhow::ensure!(
                matches!(
                    connection.driver.to_ascii_lowercase().as_str(),
                    "sqlite" | "postgres" | "postgresql"
                ),
                "此驱动未启用网格事务写入"
            );
            Ok(connection.env == "prod")
        }
        None => anyhow::bail!("当前表没有绑定连接"),
    }
}

fn db_patch_result(
    result: anyhow::Result<Value>,
    expected: usize,
) -> Result<usize, DbCommitFailure> {
    match result {
        Ok(value)
            if value["grid_patch_version"].as_u64() == Some(1)
                && value["operations_applied"].as_u64() == Some(expected as u64)
                && value["error"].is_null()
                && value["ok"].as_bool() != Some(false) =>
        {
            Ok(expected)
        }
        Ok(_) => Err(DbCommitFailure::Unconfirmed("无有效事务提交回执".into())),
        Err(error) => {
            let message = error.to_string();
            // The bridge prefixes server errors with the HTTP status. Other errors
            // (including generic HTTP 400 responses) do not prove rollback.
            let server_message = match error.downcast_ref::<DbHttpError>() {
                Some(response) if response.status == 400 => Some(response.message.as_str()),
                Some(_) => None,
                None => message.strip_prefix("400 Bad Request::"),
            };
            match server_message {
                Some("exactly one SQL statement is required") => Err(DbCommitFailure::Rejected(
                    "服务端不支持网格事务，请升级；未提交更改".into(),
                )),
                Some("row changed since preview; no changes committed") => {
                    Err(DbCommitFailure::Conflict)
                }
                Some(
                    "connection is read_only"
                    | "prod write requires confirm_prod: true"
                    | "MySQL grid writes require verified transactional storage; no changes committed",
                ) => Err(DbCommitFailure::Rejected(message)),
                _ => Err(DbCommitFailure::Unconfirmed(message)),
            }
        }
    }
}

fn payload(target: &Value, sql: &str, limit: usize, offset: usize) -> Value {
    let mut body = target.clone();
    body["sql"] = json!(sql);
    body["limit"] = json!(limit);
    body["offset"] = json!(offset);
    body
}

fn select_sql(
    tab: &DbTab,
    dialect: DbDialect,
    position: &DbBrowsePosition,
) -> anyhow::Result<DbBrowseQuery> {
    let condition = tab.grid.where_clause(dialect)?;
    let empty = DbStructure::default();
    build_db_browse_query(
        dialect,
        &tab.schema,
        &tab.table,
        tab.structure.as_ref().unwrap_or(&empty),
        tab.grid.browse_metadata.as_ref(),
        tab.grid.sort,
        &condition,
        position,
    )
}

fn read_page(
    client: &KernelClient,
    target: &Value,
    query: DbBrowseQuery,
    limit: usize,
) -> anyhow::Result<DbBrowsePage> {
    let mut request = payload(target, &query.sql, limit, query.api_offset);
    request["grid_snapshot"] = json!(query.postgres_snapshot);
    if let Some(id) = target["diagnostic_id"].as_str() {
        request["diagnostic_id"] = json!(id);
    }
    if !query.params.is_empty() {
        request["params"] = json!(&query.params);
    }
    query.finish(serde_json::from_value(client.db_query(&request)?)?)
}

fn focus_reload_offset(tab: &DbTab) -> Option<usize> {
    let focus = tab.focus.as_ref()?;
    if tab.kind != DbTabKind::Table || (focus["row"].is_null() && focus["offset"].is_null()) {
        return None;
    }
    let offset = focus_offset(focus, tab.grid.limit);
    (tab.grid.offset != offset || tab.grid.browse_after.is_some() || tab.grid.needs_reload)
        .then_some(offset)
}

fn focus_grid(tab: &mut DbTab) -> Task<Message> {
    let Some(focus) = tab.focus.take() else {
        return Task::none();
    };
    let g = &mut tab.grid;
    let find_col = |name: &str| {
        g.columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                name.parse::<usize>()
                    .ok()?
                    .checked_sub(1)
                    .filter(|&c| c < g.columns.len())
            })
            .or_else(|| {
                let col = name
                    .bytes()
                    .try_fold(0usize, |n, c| {
                        c.is_ascii_alphabetic().then_some(())?;
                        n.checked_mul(26)?
                            .checked_add(usize::from(c.to_ascii_uppercase() - b'A' + 1))
                    })?
                    .checked_sub(1)?;
                (col < g.columns.len()).then_some(col)
            })
    };
    let mut c = focus["column"].as_str().and_then(find_col);
    let mut r = focus["row"]
        .as_u64()
        .and_then(|r| usize::try_from(r).ok())
        .and_then(|r| r.checked_sub(g.offset.saturating_add(1)))
        .filter(|r| *r < g.rows.len());
    if let (Some(col), Some(needle)) = (
        focus["find_column"].as_str().and_then(find_col),
        focus["find_value"].as_str(),
    ) {
        let needle = needle.to_lowercase();
        if let Some((found, _)) = g.rows.iter().enumerate().find(|(r, row)| {
            !g.lob_previews.contains_key(&(*r, col))
                && row
                    .get(col)
                    .is_some_and(|val| value_text(val).to_lowercase().contains(&needle))
        }) {
            r = Some(found);
            c = Some(col);
        }
    }
    g.selection = match (r, c) {
        (Some(r), Some(c)) => Some(DbSelection::Cell(r, c)),
        (Some(r), None) => Some(DbSelection::Row(r)),
        (None, Some(c)) => Some(DbSelection::Column(c)),
        _ => None,
    };
    let x = c.map_or(0.0, |c| g.col_widths.iter().take(c).sum::<f32>());
    let y = r.map_or(0.0, |r| r as f32 * g.row_height);
    Task::batch([
        operation::scroll_to(
            crate::views::db::horizontal_id(tab.id),
            scrollable::AbsoluteOffset { x, y: 0.0 },
        ),
        operation::scroll_to(
            crate::views::db::vertical_id(tab.id),
            scrollable::AbsoluteOffset { x: 0.0, y },
        ),
    ])
}

impl QuickAgentApp {
    pub(super) fn update_db(&mut self, msg: DbMessage) -> Task<Message> {
        if let Some(task) = self.update_db_diagnosis(&msg) {
            return task;
        }
        use DbMessage::*;
        let workspace = matches!(msg, Enter(_) | Connections | Target(_) | NewSql)
            .then(|| strip_verbatim_prefix(&self.state.active_workspace()).replace('\\', "/"))
            .unwrap_or_default();
        match msg {
            Enter(file) => {
                self.state.active_dock = ActiveDock::Database;
                if let Some(file) = file {
                    return self.update_db(Target(DbTarget::File(file)));
                }
                if self.state.db.connections.is_empty() {
                    return self.update_db(Connections);
                }
            }
            OpenDiagnostics => {
                return work(
                    || {
                        let dir = ensure_db_diagnostics_dir()?;
                        open_path_in_os(&dir)
                    },
                    DiagnosticsOpened,
                );
            }
            DiagnosticsOpened(Err(error)) => self.state.db.error = Some(error),
            DiagnosticsOpened(Ok(())) => {}
            Connections => {
                if let Some(c) = self.state.client.clone() {
                    if self.state.db.workspace.is_empty() {
                        self.state.db.workspace = workspace;
                    }
                    let workspace = self.state.db.workspace.clone();
                    return work(move || c.db_list_connections(&workspace), ConnectionsLoaded);
                }
            }
            ConnectionsLoaded(result) => match result {
                Ok(v) => {
                    let db = &mut self.state.db;
                    db.connections =
                        serde_json::from_value(v["connections"].clone()).unwrap_or_default();
                    db.workspace_sqlite = v["workspace_sqlite"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|file| file["path"].as_str())
                        .filter(|path| !path.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if db.target.is_none() {
                        db.target = db
                            .connections
                            .first()
                            .map(|c| DbTarget::Saved(c.id.clone()))
                            .or_else(|| db.workspace_sqlite.first().cloned().map(DbTarget::File));
                    }
                    return self.update_db(Catalog);
                }
                Err(e) => self.state.db.error = Some(e),
            },
            Target(target) => {
                let db = &mut self.state.db;
                if db.target.as_ref() != Some(&target) || db.workspace != workspace {
                    if db.workspace != workspace {
                        db.workspace_sqlite.clear();
                    }
                    db.workspace = workspace;
                    db.schemas.clear();
                    db.tables.clear();
                    db.table_objects.clear();
                    db.selected_schema.clear();
                }
                db.target = Some(target);
                db.schema_menu_open = false;
                return self.update_db(Catalog);
            }
            Schema(schema) => {
                self.state.db.selected_schema = schema;
                self.state.db.schema_menu_open = false;
                self.state.db.tables.clear();
                self.state.db.table_objects.clear();
                return self.update_db(Catalog);
            }
            ToggleSchemaMenu => {
                self.state.db.schema_menu_open = !self.state.db.schema_menu_open;
            }
            Catalog => {
                let db = &mut self.state.db;
                if let (Some(c), Some(target)) = (self.state.client.clone(), db.target.clone()) {
                    db.error = None;
                    let requested = db.selected_schema.clone();
                    let workspace = db.workspace.clone();
                    let returned = (target.clone(), requested.clone(), workspace.clone());
                    return work(
                        move || {
                            let target = request_target(&target, &workspace);
                            let (schemas, default_schema) = c.db_schemas(&target)?;
                            let schema = if requested.is_empty() {
                                default_schema
                            } else {
                                requested
                            };
                            let tables = c.db_tables(&target, &schema)?;
                            Ok((schemas, schema, tables))
                        },
                        move |r| {
                            CatalogLoaded(
                                returned.0.clone(),
                                returned.1.clone(),
                                returned.2.clone(),
                                r,
                            )
                        },
                    );
                }
            }
            CatalogLoaded(target, requested, workspace, result) => {
                let db = &mut self.state.db;
                if db.target.as_ref() == Some(&target)
                    && db.selected_schema == requested
                    && db.workspace == workspace
                {
                    match result {
                        Ok((schemas, schema, tables)) => {
                            db.schemas = schemas;
                            db.selected_schema = schema;
                            db.tables = tables.iter().map(|object| object.name.clone()).collect();
                            db.table_objects = tables
                                .into_iter()
                                .map(|object| (object.name.clone(), object))
                                .collect();
                            for tab in &mut db.tabs {
                                if tab.kind == DbTabKind::Table
                                    && tab.target.as_ref() == Some(&target)
                                    && tab.workspace == workspace
                                    && tab.schema == db.selected_schema
                                {
                                    tab.grid.estimated_rows = db
                                        .table_objects
                                        .get(&tab.table)
                                        .and_then(|object| object.estimated_rows);
                                }
                            }
                        }
                        Err(e) => db.error = Some(e),
                    }
                }
            }
            Search(value) => self.state.db.search = value,
            Drawer(open) => {
                if !self.state.db.connection_busy {
                    self.state.db.schema_menu_open = false;
                    if open {
                        let ws = self.state.active_workspace();
                        self.state.db.detected_profiles = detect_workspace_db_configs(&ws);
                    }
                    self.state.db.drawer = open.then(|| DbConnectionDraft {
                        driver: "sqlite".into(),
                        env: "dev".into(),
                        ..Default::default()
                    });
                }
            }
            Field(field, value) => {
                if let Some(d) = &mut self.state.db.drawer {
                    *match field {
                        DbConnectionField::Name => &mut d.name,
                        DbConnectionField::Driver => &mut d.driver,
                        DbConnectionField::Env => &mut d.env,
                        DbConnectionField::File => &mut d.file,
                        DbConnectionField::Host => &mut d.host,
                        DbConnectionField::Port => &mut d.port,
                        DbConnectionField::Database => &mut d.database,
                        DbConnectionField::User => &mut d.user,
                        DbConnectionField::Password => &mut d.password,
                    } = value;
                }
            }
            ReadOnly(value) => {
                if let Some(d) = &mut self.state.db.drawer {
                    d.read_only = value;
                }
            }
            SaveConnection(save) => return self.db_save_connection(save),
            ConnectionDone(save, result) => {
                let db = &mut self.state.db;
                db.connection_busy = false;
                match result {
                    Ok(v) if save => {
                        db.drawer = None;
                        db.notice = Some("连接已保存".into());
                        if let Some(id) = v["connection"]["id"].as_str() {
                            db.target = Some(DbTarget::Saved(id.into()));
                            db.selected_schema.clear();
                        }
                        return self.update_db(Connections);
                    }
                    Ok(v) if v["ok"].as_bool() == Some(true) => {
                        db.notice = Some("连接测试成功".into())
                    }
                    Ok(v) => db.error = Some(v["error"].as_str().unwrap_or("连接测试失败").into()),
                    Err(e) => db.error = Some(e),
                }
            }
            Open(table, kind) => {
                self.state.db.quick_jump_open = false;
                let schema = self.state.db.selected_schema.clone();
                return self.db_open_table(schema, table, kind, None);
            }
            NewSql => {
                self.state.db.quick_jump_open = false;
                if self.state.db.workspace.is_empty() {
                    self.state.db.workspace = workspace;
                }
                self.state.db.open(
                    DbTabKind::Sql,
                    "SQL 查询".into(),
                    String::new(),
                    String::new(),
                );
            }
            Activate(id) => {
                self.state.db.active_tab = Some(id);
                self.state.db.drag = None;
            }
            Close(id) => {
                let db = &mut self.state.db;
                if let Some(index) = db.tabs.iter().position(|t| t.id == id) {
                    if db.tabs[index].busy
                        || db.tabs[index].grid.changes() > 0
                        || db.tabs[index].grid.editing.is_some()
                    {
                        db.error = Some("请先完成操作、提交或放弃修改".into());
                    } else {
                        let count = db.tabs.remove(index).count_request;
                        if db.active_tab == Some(id) {
                            db.active_tab = db.tabs.get(index.saturating_sub(1)).map(|t| t.id);
                        }
                        if let (Some(count), Some(client)) = (count, self.state.client.clone()) {
                            let id = count.key.query_id.to_string();
                            return work(
                                move || client.db_cancel_query(&id).map(|v| cancel_accepted(&v)),
                                move |result| DbMessage::CountCancelDone(count.key, result),
                            );
                        }
                    }
                }
            }
            TableLoaded(id, result) => {
                let db = &mut self.state.db;
                let write_lock = db
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| db_grid_connection_prod(t, &db.connections).err())
                    .map(|e| e.to_string());
                if let Some(t) = db.tab_by_id(id) {
                    let cancelled = t.cancelling;
                    t.busy = false;
                    t.query_id = None;
                    t.cancelling = false;
                    if cancelled {
                        t.error = Some("已取消打开".into());
                        return Task::none();
                    }
                    match result {
                        Ok((schema, structure, metadata)) => {
                            t.schema = schema;
                            t.grid.read_only_reason = write_lock.or_else(|| {
                                if !metadata.is_table {
                                    Some("只有基表可以写入".into())
                                } else {
                                    (!structure.columns.iter().any(|c| c.primary_key))
                                        .then(|| "表没有主键".into())
                                }
                            });
                            t.grid.browse_metadata = Some(metadata);
                            t.structure = Some(structure);
                            if t.kind == DbTabKind::Table {
                                if t.focus.as_ref().is_some_and(|f| f["action"] == "browse") {
                                    return self.db_apply_browse(id);
                                }
                                return self.db_reload(id);
                            }
                            return self.db_finish_focus(id);
                        }
                        Err(e) => t.error = Some(e),
                    }
                }
            }
            PageLoaded(id, movement, position, result) => {
                if let Some(t) = self.state.db.tab_by_id(id) {
                    t.busy = false;
                    t.query_id = None;
                    t.cancelling = false;
                    match result {
                        Ok(page) => {
                            t.grid.load_browse(
                                movement,
                                position,
                                page,
                                t.structure.as_ref().map(|s| s.columns.clone()),
                            );
                            t.error = None;
                            if t.focus.is_some() {
                                return self.db_finish_focus(id);
                            }
                            return operation::scroll_to(
                                crate::views::db::vertical_id(id),
                                scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                            );
                        }
                        Err(e) => {
                            if movement == DbBrowseMove::Refresh {
                                t.grid.needs_reload = true;
                            }
                            t.error = Some(e);
                        }
                    }
                }
            }
            ReadLargeCell => return self.db_read_large_cell(),
            LargeCellLoaded(id, cell, result) => {
                if let Some(t) = self.state.db.tab_by_id(id) {
                    t.busy = false;
                    if t.grid.selection == Some(DbSelection::Cell(cell.0, cell.1)) {
                        t.grid.lob_detail = Some((cell, result));
                    }
                    if t.focus.is_some() {
                        return self.db_finish_focus(id);
                    }
                }
            }
            CountRows => return self.db_count_rows(),
            CancelCount => return self.db_cancel_count(),
            CountCancelDone(key, result) => {
                if let Some(tab) = self.state.db.tab_by_id(key.tab_id)
                    && let Some(request) = tab.count_request.as_mut().filter(|r| r.key == key)
                {
                    match result {
                        Ok(true) => {}
                        Ok(false) => request.cancelling = false,
                        Err(error) => {
                            request.cancelling = false;
                            tab.grid.count_error = Some(error);
                        }
                    }
                }
            }
            CountLoaded(key, result) => self.state.db.finish_count(key, result),
            Select(selection) => {
                if let Some(t) = self.state.db.tab_mut() {
                    if t.grid.selection != Some(selection) {
                        t.grid.lob_detail = None;
                    }
                    t.grid.selection = Some(selection);
                }
            }
            Density(height) => self.db_grid(|g| g.set_row_density(height)),
            Fit(i) => self.db_grid(|g| g.autofit_column(i)),
            ResetWidths => self.db_grid(DbGrid::reset_widths),
            BeginResize(target) => {
                let db = &mut self.state.db;
                if let Some(id) = db.active_tab {
                    let (x, y) = db.pointer;
                    db.drag = Some((
                        id,
                        target,
                        match target {
                            DbResize::Column(_) => x,
                            DbResize::RowHeight => y,
                        },
                    ));
                }
            }
            Pointer(x, y) => {
                let db = &mut self.state.db;
                db.pointer = (x, y);
                if let Some((id, resize, old)) = db.drag {
                    let next = match resize {
                        DbResize::Column(_) => x,
                        DbResize::RowHeight => y,
                    };
                    db.drag = Some((id, resize, next));
                    if let Some(tab) = db.tab_by_id(id) {
                        match resize {
                            DbResize::Column(i) => tab.grid.resize_column(i, next - old),
                            DbResize::RowHeight => tab.grid.resize_row_height(next - old),
                        }
                    }
                }
            }
            EndResize => self.state.db.drag = None,
            Filter(field, value) => self.db_grid(|g| match field {
                DbFilterField::Column => g.filter.column = value,
                DbFilterField::Operator => g.filter.op = value,
                DbFilterField::Value => g.filter.value = value,
            }),
            m @ (Sort(_) | ApplyFilter(_) | Page(_) | Limit(_) | Reload) => return self.db_page(m),
            Inspector => self.db_grid(|g| g.show_inspector = !g.show_inspector),
            Copy(mode) => return self.db_copy(mode),
            EditCell => {
                if self.state.db.commit.is_none()
                    && let Some(t) = self.state.db.tab_mut()
                    && !t.busy
                    && let Some(DbSelection::Cell(r, c)) = t.grid.selection
                    && t.grid.cell_editable(r, c)
                {
                    let text = t
                        .grid
                        .value(r, c)
                        .filter(|v| !v.is_null())
                        .map(value_text)
                        .unwrap_or_default();
                    t.grid.show_inspector = true;
                    t.grid.editing = Some((r, c, text_editor::Content::with_text(&text)));
                }
            }
            EditAction(action) => self.db_grid(|g| {
                if let Some((_, _, edit)) = &mut g.editing {
                    edit.perform(action);
                }
            }),
            SaveCell(null) => self.db_grid(|g| {
                if let Some((r, c, edit)) = g.editing.take()
                    && g.cell_editable(r, c)
                {
                    let text = editor_text(&edit);
                    let value = if null {
                        Value::Null
                    } else {
                        parse_cell(&text, &g.columns[c].data_type)
                    };
                    g.set_value(r, c, value);
                }
            }),
            action @ (AddRow | DeleteRow) => {
                if self.state.db.commit.is_none()
                    && let Some(t) = self.state.db.tab_mut()
                    && t.kind == DbTabKind::Table
                    && !t.busy
                {
                    if matches!(action, AddRow) {
                        t.grid.insert_row();
                    } else if let Some(r) = t.grid.selection.and_then(DbSelection::row) {
                        t.grid.toggle_delete(r);
                    }
                }
            }
            Discard => {
                if let Some(t) = self.state.db.tab_mut()
                    && !t.busy
                {
                    t.grid.discard();
                }
            }
            Preview => self.db_preview(),
            ConfirmProd(confirmed) => {
                if let Some(commit) = &mut self.state.db.commit {
                    commit.confirmed = confirmed;
                }
            }
            CancelDialog => {
                if self.state.db.designer.take().is_some() {
                    self.state.db.error = None;
                } else if let Some(t) = self.state.db.tab_mut().filter(|t| t.execution.review) {
                    if t.title.starts_with("AI 待审核 · ") {
                        t.title = format!("已取消 · {}", t.table);
                    }
                    t.execution.review = false;
                    t.execution.confirmed = false;
                    t.execution.messages = vec!["已取消，未提交任何变更".into()];
                } else if self.state.db.quick_jump_open {
                    self.state.db.quick_jump_open = false;
                } else if self.state.db.commit.take().is_none()
                    && self.state.db.diagnosis_commit.take().is_none()
                    && self.state.db.export_path.take().is_none()
                {
                    self.db_grid(|g| g.editing = None);
                }
            }
            Commit => return self.db_commit(),
            Committed(id, result) => {
                let Some(t) = self.state.db.tab_by_id(id) else {
                    return Task::none();
                };
                t.busy = false;
                match result {
                    Ok(n) => {
                        t.grid.discard();
                        t.grid.invalidate_count();
                        t.grid.needs_reload = true;
                        t.error = None;
                        self.state.db.notice = Some(format!("事务已提交 · {n} 项更改"));
                        return self.db_reload(id);
                    }
                    Err(DbCommitFailure::Conflict) => {
                        t.error = Some("原始值已变更，事务已回滚；草稿已保留。".into());
                    }
                    Err(DbCommitFailure::Rejected(e)) => {
                        t.error = Some(format!("事务被拒绝，草稿已保留：{e}"));
                    }
                    Err(DbCommitFailure::Unconfirmed(e)) => {
                        t.grid.needs_reload = true;
                        t.error = Some(format!(
                            "无法确认事务结果，不会重试。草稿已保留供核对；请放弃草稿并重新查询：{e}"
                        ));
                    }
                }
            }
            SqlAction(action) => {
                if let Some(t) = self.state.db.tab_mut()
                    && t.kind == DbTabKind::Sql
                {
                    t.sql.perform(action);
                }
            }
            History(sql) => {
                if let Some(t) = self.state.db.tab_mut()
                    && t.kind == DbTabKind::Sql
                {
                    t.sql = text_editor::Content::with_text(&sql);
                }
            }
            Studio(op) => return self.db_studio_op(op),
            Run(explain) => return self.db_run(explain, false),
            CancelQuery => return self.db_cancel_query(),
            QueryCancelDone(id, query, result) => {
                if let Some(t) = self
                    .state
                    .db
                    .tab_by_id(id)
                    .filter(|tab| tab.query_id.as_deref() == Some(&query))
                {
                    match result {
                        Ok(true) => {}
                        Ok(false) => t.cancelling = false,
                        Err(e) => {
                            t.cancelling = false;
                            t.error = Some(e);
                        }
                    }
                }
            }
            ExportDialog => self.state.db.export_path = Some("query-result.xlsx".into()),
            ExportPath(path) => self.state.db.export_path = Some(path),
            Export => return self.db_export(),
            Exported(result) => match result {
                Ok(v) => {
                    self.state.db.notice = Some(format!(
                        "XLSX 已导出 · {}",
                        v["output_path"].as_str().unwrap_or("工作区")
                    ))
                }
                Err(e) => self.state.db.error = Some(e),
            },
            ActionPoll(result) => return self.db_actions(result),
            OpenDiagnosis
            | SelectDiagnosisNode(_)
            | MoveDiagnosisNode(_, _, _)
            | PanDiagnosis(_, _)
            | ZoomDiagnosis(_)
            | ResetDiagnosisView
            | ToggleDiagnosisProposal(_, _)
            | ToggleNodeProposals(_, _)
            | JumpDiagnosisTarget { .. }
            | PreviewDiagnosisCommit
            | ConfirmDiagnosisProd(_)
            | CopyRollbackSql(_)
            | ExecuteDiagnosisCommit
            | DiagnosisCommitDone(_)
            | InspectorFilter(_)
            | QuickJump(_)
            | QuickJumpQuery(_)
            | QuickJumpSubmit
            | DetectWorkspaceConfigs
            | ApplyDetectedProfile(_) => {}
        }
        Task::none()
    }

    fn db_grid(&mut self, f: impl FnOnce(&mut DbGrid)) {
        if let Some(t) = self.state.db.tab_mut() {
            f(&mut t.grid);
        }
    }

    pub(super) fn db_open_table(
        &mut self,
        schema: String,
        table: String,
        kind: DbTabKind,
        focus: Option<Value>,
    ) -> Task<Message> {
        let db = &mut self.state.db;
        let Some(target) = db.target.clone() else {
            return Task::none();
        };
        if let Some(index) = db.tabs.iter().position(|t| {
            t.target.as_ref() == Some(&target)
                && t.workspace == db.workspace
                && t.kind == kind
                && t.schema == schema
                && t.table == table
        }) {
            let t = &mut db.tabs[index];
            if t.busy || t.structure.is_some() {
                let id = t.id;
                db.active_tab = Some(id);
                if let Some(focus) = focus {
                    t.focus = Some(focus);
                    return self.db_finish_focus(id);
                }
                return Task::none();
            }
            // A failed/cancelled metadata read left no usable tab to activate.
            db.tabs.remove(index);
        }
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let title = if kind == DbTabKind::Structure {
            format!("{table} · 结构")
        } else {
            table.clone()
        };
        let id = db.open(kind, title, schema.clone(), table.clone());
        let t = db.tabs.last_mut().unwrap();
        if kind == DbTabKind::Table && db.selected_schema == schema {
            t.grid.estimated_rows = db
                .table_objects
                .get(&table)
                .and_then(|object| object.estimated_rows);
        }
        t.grid.offset = focus.as_ref().map_or(0, |f| focus_offset(f, t.grid.limit));
        t.focus = focus;
        self.db_refresh_metadata(id,client)
    }

    fn db_refresh_metadata(&mut self, id: u64, client: std::sync::Arc<KernelClient>) -> Task<Message> {
        let db = &mut self.state.db;
        let Some(t) = db.tabs.iter_mut().find(|t| t.id == id && !t.busy) else {
            return Task::none();
        };
        let Some(target) = t.target.clone() else { return Task::none() };
        let schema = t.schema.clone();
        let table = t.table.clone();
        t.error = None;
        t.structure = None;
        t.busy = true;
        let connection_dialect = t
            .connection(&db.connections)
            .map(|c| DbDialect::from_driver(&c.driver));
        let mut target = request_target(&target, &t.workspace);
        let query_id = uuid::Uuid::new_v4().to_string();
        target["diagnostic_id"] = json!(&query_id);
        t.query_id = Some(query_id);
        work(
            move || {
                let meta = client.db_schema(
                    &target,
                    (!schema.is_empty()).then_some(schema.as_str()),
                    Some(&table),
                )?;
                let driver = meta["driver"]
                    .as_str()
                    .map(DbDialect::from_driver)
                    .or(connection_dialect);
                let dialect = driver.unwrap_or(DbDialect::Sqlite);
                let schema = meta["schema"].as_str().unwrap_or(&schema).to_owned();
                let metadata = DbBrowseMetadata {
                    postgres_primary_seek: meta["seek_primary_key"].as_bool().unwrap_or(false),
                    dialect,
                    is_table: (driver.is_some() || target["sqlite_path"].is_string())
                        && meta["kind"] == "table",
                    primary_key: serde_json::from_value(meta["primary_key"].clone())
                        .unwrap_or_default(),
                };
                let structure: DbStructure = serde_json::from_value(meta)?;
                Ok((schema, structure, metadata))
            },
            move |r| DbMessage::TableLoaded(id, r),
        )
    }

    fn db_finish_focus(&mut self, id: u64) -> Task<Message> {
        let Some(t) = self.state.db.tab_by_id(id) else {
            return Task::none();
        };
        if t.busy {
            return Task::none();
        }
        if t.focus.as_ref().is_some_and(|f| f["action"] == "browse") {
            return self.db_apply_browse(id);
        }
        if let Some(offset) = focus_reload_offset(t) {
            if t.grid.changes() > 0 || t.grid.editing.is_some() {
                t.focus = None;
                t.error = Some("请先提交或放弃更改，再定位到指定行".into());
                return Task::none();
            }
            t.grid.reset_page(offset);
            t.grid.needs_reload = true;
            return self.db_reload(id);
        }
        focus_grid(t)
    }

    fn db_reload(&mut self, id: u64) -> Task<Message> {
        self.db_load_page(id, DbBrowseMove::Refresh)
    }

    fn db_load_page(&mut self, id: u64, movement: DbBrowseMove) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let db = &mut self.state.db;
        let Some(t) = db.tabs.iter_mut().find(|t| t.id == id) else {
            return Task::none();
        };
        let (Some(target), Some(position)) = (t.target.as_ref(), t.grid.browse_position(movement))
        else {
            return Task::none();
        };
        let dialect = t
            .grid
            .browse_metadata
            .as_ref()
            .map_or_else(|| t.dialect(&db.connections), |m| m.dialect);
        let query = match select_sql(t, dialect, &position) {
            Ok(query) => query,
            Err(e) => {
                t.grid.needs_reload = true;
                t.error = Some(e.to_string());
                return Task::none();
            }
        };
        t.busy = true;
        t.grid.lob_detail = None;
        let limit = t.grid.limit;
        let mut target = request_target(target, &t.workspace);
        let query_id = uuid::Uuid::new_v4().to_string();
        target["diagnostic_id"] = json!(&query_id);
        t.query_id = Some(query_id);
        work(
            move || read_page(&client, &target, query, limit),
            move |r| DbMessage::PageLoaded(id, movement, position.clone(), r),
        )
    }

    fn db_read_large_cell(&mut self) -> Task<Message> {
        let (Some(client), Some(t)) = (self.state.client.clone(), self.state.db.tab_mut()) else {
            return Task::none();
        };
        let (Some(DbSelection::Cell(r, c)), Some(target)) = (t.grid.selection, t.target.as_ref())
        else {
            return Task::none();
        };
        let Some(query) = db_large_cell_query(t, r, c) else {
            return Task::none();
        };
        let mut request = payload(&request_target(target, &t.workspace), &query.sql, 2, 0);
        request["params"] = json!(&query.params);
        t.busy = true;
        t.grid.lob_detail = None;
        let id = t.id;
        work(
            move || query.finish(serde_json::from_value(client.db_query(&request)?)?),
            move |rval| DbMessage::LargeCellLoaded(id, (r, c), rval),
        )
    }

    fn db_count_rows(&mut self) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let db = &mut self.state.db;
        let Some(t) = db.tabs.iter_mut().find(|t| Some(t.id) == db.active_tab) else {
            return Task::none();
        };
        if t.count_request.is_some() || !t.can_count_rows() {
            return Task::none();
        }
        let Some(target) = &t.target else {
            return Task::none();
        };
        let dialect = t.dialect(&db.connections);
        let condition = match t.grid.where_clause(dialect) {
            Ok(condition) => condition,
            Err(e) => {
                t.grid.count_error = Some(e.to_string());
                return Task::none();
            }
        };
        let source = dialect.qualified_table(&t.schema, &t.table);
        let sql = format!("SELECT COUNT(*) AS total FROM {source}{condition}");
        let mut request = payload(&request_target(target, &t.workspace), &sql, 1, 0);
        let key = DbCountKey {
            tab_id: t.id,
            revision: t.grid.count_revision,
            query_id: uuid::Uuid::new_v4(),
        };
        request["diagnostic_id"] = json!(key.query_id.to_string());
        t.grid.count_error = None;
        t.count_request = Some(DbCountRequest { key, cancelling: false });
        work(
            move || {
                let result = client.db_query(&request)?;
                db_row_count(&result["rows"][0][0])
                    .ok_or_else(|| anyhow::anyhow!("未返回有效的行数"))
            },
            move |result| DbMessage::CountLoaded(key, result),
        )
    }

    fn db_page(&mut self, msg: DbMessage) -> Task<Message> {
        use DbMessage::*;
        let online = self.state.client.is_some();
        let Some(t) = self.state.db.tab_mut() else {
            return Task::none();
        };
        let g = &mut t.grid;
        if t.busy {
            return Task::none();
        }
        if g.changes() > 0 || g.editing.is_some() {
            t.error = Some("请先提交或放弃更改".into());
            return Task::none();
        }
        if t.kind != DbTabKind::Table {
            if let Sort(c) = msg {
                let desc = g.sort.is_some_and(|s| s == (c, false));
                g.rows.sort_by_key(|row| row.get(c).map(value_text));
                if desc {
                    g.rows.reverse();
                }
                g.sort = Some((c, desc));
                g.selection = None;
            }
            return Task::none();
        }
        if !online {
            return Task::none();
        }
        match msg {
            Sort(c) => {
                g.sort = match g.sort {
                    Some((i, false)) if i == c => Some((c, true)),
                    Some((i, true)) if i == c => None,
                    _ => Some((c, false)),
                };
                g.reset_page(0);
                g.needs_reload = true;
            }
            ApplyFilter(apply) => {
                if apply && !g.columns.iter().any(|c| c.name == g.filter.column) {
                    t.error = Some("请选择筛选列".into());
                    return Task::none();
                }
                if !apply {
                    g.filter = DbFilter {
                        op: "=".into(),
                        ..Default::default()
                    };
                }
                g.applied_filter = apply.then(|| g.filter.clone());
                g.invalidate_count();
                g.reset_page(0);
                g.needs_reload = true;
            }
            Page(next) => {
                let id = t.id;
                return self.db_load_page(
                    id,
                    if next {
                        DbBrowseMove::Next
                    } else {
                        DbBrowseMove::Previous
                    },
                );
            }
            Limit(limit) => {
                g.limit = limit.clamp(1, 500);
                g.reset_page(0);
                g.needs_reload = true;
            }
            Reload => {
                g.invalidate_count();
                if g.browse_after.is_some() {
                    // A manual refresh restarts cursor traversal instead of claiming an absolute rank.
                    g.reset_page(0);
                    g.needs_reload = true;
                }
            }
            _ => {}
        }
        let id = t.id;
        self.db_reload(id)
    }

    fn db_cancel_count(&mut self) -> Task<Message> {
        let (Some(client), Some(tab)) = (self.state.client.clone(), self.state.db.tab_mut()) else {
            return Task::none();
        };
        let Some(count) = tab.count_request.as_mut().filter(|count| !count.cancelling) else {
            return Task::none();
        };
        count.cancelling = true;
        let key = count.key;
        let id = key.query_id.to_string();
        work(
            move || client.db_cancel_query(&id).map(|v| cancel_accepted(&v)),
            move |result| DbMessage::CountCancelDone(key, result),
        )
    }

    fn db_cancel_query(&mut self) -> Task<Message> {
        let (Some(client), Some(tab)) = (self.state.client.clone(), self.state.db.tab_mut()) else {
            return Task::none();
        };
        let Some(query) = tab.query_id.clone().filter(|_| !tab.cancelling) else {
            return Task::none();
        };
        tab.cancelling = true;
        let tab_id = tab.id;
        let request = query.clone();
        work(
            move || {
                client
                    .db_cancel_query(&request)
                    .map(|v| cancel_accepted(&v))
            },
            move |result| DbMessage::QueryCancelDone(tab_id, query.clone(), result),
        )
    }

    fn db_export(&mut self) -> Task<Message> {
        let Some(client) = self.state.client.clone() else {
            return Task::none();
        };
        let db = &mut self.state.db;
        let Some(path) = db.export_path.take().filter(|s| !s.trim().is_empty()) else {
            return Task::none();
        };
        let Some(t) = db.tab() else {
            return Task::none();
        };
        let Some(target) = &t.target else {
            return Task::none();
        };
        let sql = if t.executed_sql.is_empty() {
            editor_text(&t.sql)
        } else {
            t.executed_sql.clone()
        };
        if sql.trim().is_empty() {
            db.error = Some("没有可导出的 SQL".into());
            return Task::none();
        }
        let mut request = request_target(target, &t.workspace);
        request["sql"] = json!(sql);
        request["output_path"] = json!(path.trim());
        work(move || client.db_export_xlsx(&request), DbMessage::Exported)
    }

    fn db_preview(&mut self) {
        let db = &mut self.state.db;
        let Some(t) = db.tab() else {
            return;
        };
        if t.busy || t.grid.editing.is_some() || t.kind != DbTabKind::Table || db.commit.is_some() {
            return;
        }
        let preview = db_grid_connection_prod(t, &db.connections)
            .and_then(|prod| Ok((prod, t.grid.write_plan()?)));
        match preview {
            Ok((prod, plan)) if plan.len() > 0 => {
                db.commit = Some(DbCommit {
                    tab: t.id,
                    patches: plan.patches,
                    inserts: plan.inserts,
                    deletes: plan.deletes,
                    prod,
                    confirmed: false,
                });
                db.error = None;
            }
            Err(e) => db.error = Some(e.to_string()),
            _ => {}
        }
    }

    fn db_commit(&mut self) -> Task<Message> {
        let db = &mut self.state.db;
        let Some(commit) = db.commit.as_ref().filter(|c| !c.prod || c.confirmed) else {
            return Task::none();
        };
        let Some(client) = self.state.client.clone() else {
            db.error = Some("内核未连接，未提交任何写入".into());
            return Task::none();
        };
        let Some(t) = db.tabs.iter_mut().find(|t| t.id == commit.tab) else {
            db.commit = None;
            return Task::none();
        };
        if t.busy || t.kind != DbTabKind::Table || t.grid.editing.is_some() {
            return Task::none();
        }
        let plan = db_grid_connection_prod(t, &db.connections)
            .and_then(|prod| Ok((prod, t.grid.write_plan()?)));
        match plan {
            Ok((prod, plan)) if prod == commit.prod && plan.len() > 0 && commit.matches(&plan) => {}
            Ok(_) => {
                db.commit = None;
                db.error = Some("待提交的更改或连接环境已变更，请重新预览".into());
                return Task::none();
            }
            Err(e) => {
                db.commit = None;
                db.error = Some(e.to_string());
                return Task::none();
            }
        }
        let Some(target) = t.target.as_ref() else {
            return Task::none();
        };
        let mut body = request_target(target, &t.workspace);
        if !t.schema.is_empty() {
            body["schema"] = json!(t.schema);
        }
        body["table"] = json!(t.table);
        // Send no legacy patch or SQL: old engines cannot apply a subset.
        body["grid_patch"] = json!({
            "version": 1,
            "updates": commit.patches,
            "inserts": commit.inserts,
            "deletes": commit.deletes,
        });
        body["confirm_prod"] = json!(commit.prod && commit.confirmed);
        let id = commit.tab;
        let expected = commit.len();
        t.busy = true;
        t.error = None;
        db.error = None;
        db.notice = None;
        db.commit = None;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    db_patch_result(client.db_execute(&body), expected)
                })
                .await
                .unwrap_or_else(|e| Err(DbCommitFailure::Unconfirmed(e.to_string())))
            },
            move |result| Message::Db(DbMessage::Committed(id, result)),
        )
    }

    fn db_copy(&mut self, mode: DbCopy) -> Task<Message> {
        let db = &self.state.db;
        let Some(t) = db.tab() else {
            return Task::none();
        };
        let Some(selection) = t.grid.selection else {
            return Task::none();
        };
        if t.grid.needs_reload || (t.busy && t.kind == DbTabKind::Table) {
            return Task::none();
        }
        if t.grid.copy_uses_preview(selection, mode) {
            return self.notify_toast(
                "选区包含大字段预览，不能复制；请使用 SQL 查询读取原值",
                true,
            );
        }
        let row = selection.row();
        let pairs = row.map(|r| t.grid.row_pairs(r)).unwrap_or_default();
        let value = row
            .zip(selection.column())
            .and_then(|(r, c)| t.grid.value(r, c));
        let text = match mode {
            DbCopy::Cell => value.map(value_text).unwrap_or_default(),
            DbCopy::Tsv => pairs
                .iter()
                .map(|(_, v)| {
                    let text = value_text(v);
                    if text.contains(['\t', '\n', '\r', '"']) {
                        format!("\"{}\"", text.replace('"', "\"\""))
                    } else {
                        text
                    }
                })
                .collect::<Vec<_>>()
                .join("\t"),
            DbCopy::Insert if !t.table.is_empty() && !pairs.is_empty() => {
                let values: Vec<_> = pairs
                    .into_iter()
                    .filter(|(name, _)| {
                        t.grid
                            .columns
                            .iter()
                            .any(|c| &c.name == name && !c.generated)
                    })
                    .map(|(name, value)| (name, db_display_value(&value).clone()))
                    .collect();
                match build_insert(t.dialect(&db.connections), &t.schema, &t.table, &values) {
                    Ok(sql) => format!("{sql};"),
                    Err(e) => return self.notify_toast(e.to_string(), true),
                }
            }
            DbCopy::Insert => return Task::none(),
            DbCopy::Json => pretty_db_value(value, pairs),
            DbCopy::Markdown => {
                let esc = |s: String| s.replace('|', "\\|").replace('\n', " ");
                if !pairs.is_empty() {
                    let headers = pairs
                        .iter()
                        .map(|(k, _)| esc(k.clone()))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    let sep = pairs.iter().map(|_| "---").collect::<Vec<_>>().join(" | ");
                    let vals = pairs
                        .iter()
                        .map(|(_, v)| esc(value_text(db_display_value(v))))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    format!("| {headers} |\n| {sep} |\n| {vals} |")
                } else if let Some(col_idx) = selection.column() {
                    let cname = t
                        .grid
                        .columns
                        .get(col_idx)
                        .map(|c| esc(c.name.clone()))
                        .unwrap_or_else(|| "value".into());
                    let mut lines = vec![format!("| {cname} |"), "| --- |".to_owned()];
                    for r in 0..t.grid.row_count().min(200) {
                        let cell_txt = t
                            .grid
                            .value(r, col_idx)
                            .map(|v| esc(value_text(db_display_value(v))))
                            .unwrap_or_else(|| "NULL".into());
                        lines.push(format!("| {cell_txt} |"));
                    }
                    lines.join("\n")
                } else {
                    return Task::none();
                }
            }
            DbCopy::InList => {
                let Some(col_idx) = selection.column() else {
                    return Task::none();
                };
                let mut seen = std::collections::HashSet::new();
                let mut literals = Vec::new();
                for r in 0..t.grid.row_count().min(500) {
                    if let Some(raw) = t.grid.value(r, col_idx) {
                        let v = db_display_value(raw);
                        if v.is_null() {
                            continue;
                        }
                        let lit = match v {
                            Value::Number(n) => n.to_string(),
                            Value::Bool(b) => if *b { "TRUE".into() } else { "FALSE".into() },
                            _ => format!("'{}'", value_text(v).replace('\'', "''")),
                        };
                        if seen.insert(lit.clone()) {
                            literals.push(lit);
                        }
                    }
                }
                if literals.is_empty() {
                    return Task::none();
                }
                let cname = t
                    .grid
                    .columns
                    .get(col_idx)
                    .map(|c| c.name.as_str())
                    .unwrap_or("id");
                format!("{cname} IN ({})", literals.join(", "))
            }
            DbCopy::Ai => {
                let name = selection
                    .column()
                    .and_then(|i| t.grid.columns.get(i))
                    .map(|c| c.name.as_str())
                    .unwrap_or("全部列");
                let source = t.target.as_ref().map_or("未绑定", DbTarget::label);
                let where_at = row
                    .map(|r| {
                        let pos = t.grid.offset.saturating_add(r).saturating_add(1);
                        if t.grid.browse_after.is_some() {
                            format!(" · 浏览序号 {pos}")
                        } else {
                            format!(" · R{pos}")
                        }
                    })
                    .unwrap_or_default();
                let data = if let DbSelection::Column(c) = selection {
                    let values: Vec<_> = (0..t.grid.row_count())
                        .filter_map(|r| t.grid.value(r, c).map(db_display_value))
                        .collect();
                    serde_json::to_string_pretty(&values).unwrap_or_default()
                } else {
                    pretty_db_value(value, pairs)
                };
                let context = format!(
                    "DB Studio · {source} · {} · {name}{where_at}\n{data}",
                    t.title
                );
                self.state.code_chat.open = true;
                let draft = &self.state.code_chat.draft;
                self.state.set_code_chat_draft(if draft.is_empty() {
                    context
                } else {
                    format!("{draft}\n\n{context}")
                });
                return self.notify_toast("已将选区加入 AI 草稿，尚未发送", false);
            }
        };
        self.update(Message::CopyToClipboard(text, "已复制数据库选区".into()))
    }

    fn db_save_connection(&mut self, save: bool) -> Task<Message> {
        let db = &mut self.state.db;
        let (Some(client), Some(d)) = (self.state.client.clone(), db.drawer.as_ref()) else {
            return Task::none();
        };
        if db.connection_busy {
            return Task::none();
        }
        let mut request =
            json!({"name":d.name.trim(),"driver":d.driver,"env":d.env,"read_only":d.read_only});
        if !db.workspace.is_empty() {
            request["workspace_root"] = json!(db.workspace);
        }
        if d.driver == "sqlite" {
            request["file_path"] = json!(d.file.trim());
        } else {
            if !d.port.trim().is_empty() {
                let Ok(port) = d.port.trim().parse::<u16>() else {
                    db.error = Some("端口无效".into());
                    return Task::none();
                };
                if port == 0 {
                    db.error = Some("端口无效".into());
                    return Task::none();
                }
                request["port"] = json!(port);
            }
            request["host"] = json!(d.host.trim());
            request["database"] = json!(d.database.trim());
            request["username"] = json!(d.user.trim());
            request["password"] = json!(d.password);
            request["ssl_mode"] = json!("preferred");
        }
        db.connection_busy = true;
        db.error = None;
        db.notice = None;
        work(
            move || {
                if save {
                    client.db_save_connection(&request)
                } else {
                    client.db_test_connection(&request)
                }
            },
            move |r| DbMessage::ConnectionDone(save, r),
        )
    }

    fn db_actions(&mut self, result: Result<Value, String>) -> Task<Message> {
        self.state.db.action_polling = false;
        let Ok(raw) = result else {
            return Task::none();
        };
        let latest_seq = raw["latest_seq"].as_u64().unwrap_or(0);
        // On first poll after desktop startup, jump cursor to latest_seq so stale historical
        // diagnosis/focus actions left in a still-running kernel do not hijack the UI.
        if !self.state.db.action_cursor_initialized {
            self.state.db.action_cursor_initialized = true;
            if self.state.db.action_seq == 0 && latest_seq > 0 {
                self.state.db.action_seq = latest_seq;
                return Task::none();
            }
        }
        let mut tasks = vec![];
        if let Some(actions) = raw["actions"].as_array() {
            for a in actions {
                let p = &a["params"];
                let kind = a["action"].as_str().unwrap_or_default();
                if kind == "studio_action" {
                    tasks.push(self.db_accept_studio_action(p));
                    continue;
                }
                if kind == "present_diagnosis" {
                    tasks.push(self.db_apply_diagnosis_action(p));
                    continue;
                }
                if !matches!(kind, "focus_view" | "show_query") {
                    continue;
                }
                self.state.active_dock = ActiveDock::Database;
                let target = p["connection_id"]
                    .as_str()
                    .map(|id| DbTarget::Saved(id.into()))
                    .or_else(|| {
                        p["sqlite_path"]
                            .as_str()
                            .map(|path| DbTarget::File(path.into()))
                    });
                if let Some(target) = target {
                    tasks.push(self.update_db(DbMessage::Target(target)));
                }
                if self.state.db.connections.is_empty() {
                    tasks.push(self.update_db(DbMessage::Connections));
                }
                if kind == "show_query" {
                    let db = &mut self.state.db;
                    let id = db.open(
                        DbTabKind::Ai,
                        "AI 查询".into(),
                        String::new(),
                        String::new(),
                    );
                    let t = db.tab_by_id(id).unwrap();
                    t.executed_sql = p["sql"].as_str().unwrap_or_default().into();
                    t.sql = text_editor::Content::with_text(&t.executed_sql);
                    match serde_json::from_value(p["result"].clone()) {
                        Ok(page) => t.grid.load(page, None),
                        Err(e) => t.error = Some(e.to_string()),
                    }
                } else if let Some(table) = p["table"].as_str() {
                    let (schema, table) = if let Some(s) = p["schema"].as_str() {
                        (
                            s,
                            table
                                .strip_prefix(s)
                                .and_then(|t| t.strip_prefix('.'))
                                .unwrap_or(table),
                        )
                    } else if let Some(pair) = table.split_once('.') {
                        pair
                    } else {
                        (self.state.db.selected_schema.as_str(), table)
                    };
                    let (schema, table) = (schema.to_owned(), table.to_owned());
                    if !schema.is_empty() {
                        tasks.push(self.update_db(DbMessage::Schema(schema.clone())));
                    }
                    tasks.push(self.db_open_table(
                        schema,
                        table,
                        DbTabKind::Table,
                        Some(p.clone()),
                    ));
                } else if let Some(t) = self.state.db.tab_mut() {
                    t.focus = Some(p.clone());
                    let id = t.id;
                    tasks.push(self.db_finish_focus(id));
                }
            }
        }
        if let Some(seq) = raw["latest_seq"].as_u64() {
            self.state.db.action_seq = self.state.db.action_seq.max(seq);
        }
        Task::batch(tasks)
    }
}

fn focus_offset(focus: &Value, limit: usize) -> usize {
    focus["offset"]
        .as_u64()
        .or_else(|| {
            focus["row"]
                .as_u64()
                .map(|n| n.saturating_sub(1) / limit as u64 * limit as u64)
        })
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

fn editor_text(content: &text_editor::Content) -> String {
    let mut text = content.text();
    if text.ends_with('\n') {
        text.pop();
    }
    text
}

fn pretty_db_value(value: Option<&Value>, pairs: Vec<(String, Value)>) -> String {
    let data = value.map(db_display_value).cloned().unwrap_or_else(|| {
        Value::Object(pairs.into_iter().map(|(name, value)| (name, db_display_value(&value).clone())).collect())
    });
    serde_json::to_string_pretty(&data).unwrap_or_default()
}

#[cfg(test)]
mod write_tests {
    use super::*;

    #[test]
    fn browse_absolute_focus_does_not_use_cursor_position_as_an_exact_rank() {
        let mut db = DbStudioState::default();
        db.open(
            DbTabKind::Table,
            "items".into(),
            "main".into(),
            "items".into(),
        );
        let t = db.tab_mut().unwrap();
        t.grid.offset = 50;
        t.grid.browse_after = Some(vec![json!(101)]);
        t.focus = Some(json!({"row": 52}));
        assert_eq!(focus_reload_offset(t), Some(50));
        t.grid.reset_page(50);
        assert_eq!(focus_reload_offset(t), None);
        t.focus = Some(json!({"row": 5}));
        assert_eq!(focus_reload_offset(t), Some(0));
        t.focus = Some(json!({"column": "label"}));
        assert_eq!(focus_reload_offset(t), None);
    }

    #[test]
    fn traced_http_conflict_and_rejection_are_classified_without_display_parsing() {
        use std::io::{Read, Write};
        for (message, conflict) in [
            ("row changed since preview; no changes committed", true),
            ("connection is read_only", false),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let client =
                KernelClient::test_client_at(&format!("http://{}", listener.local_addr().unwrap()));
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut buffer = [0; 4096];
                assert!(socket.read(&mut buffer).unwrap() > 0);
                let body = json!({"error":message}).to_string();
                write!(
                    socket,
                    "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            });
            let error = client.db_execute(&json!({})).unwrap_err();
            server.join().unwrap();
            assert!(error.to_string().contains("诊断编号"));
            let result = db_patch_result(Err(error), 1);
            if conflict {
                assert_eq!(result, Err(DbCommitFailure::Conflict));
            } else {
                assert!(
                    matches!(result, Err(DbCommitFailure::Rejected(s)) if s.contains("诊断编号"))
                );
            }
        }
    }

    #[test]
    fn patch_commit_requires_a_receipt_and_distinguishes_rollback() {
        let receipt = json!({"grid_patch_version":1,"operations_applied":2,"rows_affected":1});
        assert_eq!(db_patch_result(Ok(receipt.clone()), 2), Ok(2));
        assert!(matches!(
            db_patch_result(Ok(receipt), 3),
            Err(DbCommitFailure::Unconfirmed(_))
        ));
        assert!(matches!(
            db_patch_result(Ok(json!({"rows_affected":2})), 2),
            Err(DbCommitFailure::Unconfirmed(_))
        ));
        assert_eq!(
            db_patch_result(
                Err(anyhow::anyhow!(
                    "400 Bad Request::row changed since preview; no changes committed"
                )),
                2,
            ),
            Err(DbCommitFailure::Conflict)
        );
        assert!(matches!(
            db_patch_result(
                Err(anyhow::anyhow!(
                    "400 Bad Request::database operation timed out"
                )),
                2
            ),
            Err(DbCommitFailure::Unconfirmed(_))
        ));
    }
}

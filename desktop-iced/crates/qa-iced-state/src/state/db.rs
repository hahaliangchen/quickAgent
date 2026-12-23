mod studio;
pub use studio::*;
use crate::kernel::{DbApiPage, DbCatalogObject, DbDialect, build_where};
use iced::widget::text_editor;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DbConnection {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub env: String,
    pub read_only: bool,
    pub database: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DbColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub data_type: String,
    pub nullable: bool,
    pub primary_key: bool,
    pub generated: bool,
    pub default: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbTarget {
    Saved(String),
    File(String),
}

impl DbTarget {
    pub fn payload(&self) -> Value {
        match self {
            Self::Saved(id) => json!({"connection_id":id}),
            Self::File(path) => json!({"sqlite_path":path}),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Saved(id) | Self::File(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbTabKind {
    Table,
    Sql,
    Structure,
    Ai,
    Diagnosis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbSelection {
    Cell(usize, usize),
    Row(usize),
    Column(usize),
}

impl DbSelection {
    pub fn row(self) -> Option<usize> {
        match self {
            Self::Cell(r, _) | Self::Row(r) => Some(r),
            _ => None,
        }
    }
    pub fn column(self) -> Option<usize> {
        match self {
            Self::Cell(_, c) | Self::Column(c) => Some(c),
            _ => None,
        }
    }
    pub fn contains(self, r: usize, c: usize) -> bool {
        self.row().is_none_or(|row| row == r) && self.column().is_none_or(|col| col == c)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DbFilter {
    pub column: String,
    pub op: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DbStructure {
    pub columns: Vec<DbColumn>,
    pub ddl: Option<String>,
    pub indexes: Vec<Value>,
}

#[derive(Clone, Debug)]
pub struct DbBrowseMetadata {
    pub postgres_primary_seek: bool,
    pub dialect: DbDialect,
    pub is_table: bool,
    pub primary_key: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DbBrowsePosition {
    pub offset: usize,
    pub after: Option<Vec<Value>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbBrowseMove {
    Refresh,
    Next,
    Previous,
}

#[derive(Clone, Debug, Default)]
pub struct DbBrowsePage {
    pub page: DbApiPage,
    pub next_cursor: Option<Vec<Value>>,
    pub lob_previews: BTreeMap<(usize, usize), Value>,
    pub point_key: Option<usize>,
}

#[derive(Debug)]
pub struct DbGrid {
    pub columns: Vec<DbColumn>,
    pub rows: Vec<Vec<Value>>,
    pub offset: usize,
    pub limit: usize,
    pub next_offset: Option<usize>,
    pub page_generation: u64,
    pub page_history: Vec<DbBrowsePosition>,
    pub browse_metadata: Option<DbBrowseMetadata>,
    pub browse_after: Option<Vec<Value>>,
    pub browse_next: Option<Vec<Value>>,
    pub lob_previews: BTreeMap<(usize, usize), Value>,
    pub point_key: Option<usize>,
    pub lob_detail: Option<((usize, usize), Result<Value, String>)>,
    pub total: Option<usize>,
    pub estimated_rows: Option<usize>,
    pub count_revision: u64,
    pub count_error: Option<String>,
    pub selection: Option<DbSelection>,
    pub col_widths: Vec<f32>,
    pub row_height: f32,
    pub sort: Option<(usize, bool)>,
    pub filter: DbFilter,
    pub applied_filter: Option<DbFilter>,
    pub read_only_reason: Option<String>,
    pub write_snapshot_mismatch: bool,
    pub dirty_cells: BTreeMap<(usize, usize), Value>,
    pub pending_deletes: BTreeSet<usize>,
    pub pending_inserts: Vec<BTreeMap<usize, Value>>,
    pub editing: Option<(usize, usize, text_editor::Content)>,
    pub show_inspector: bool,
    pub needs_reload: bool,
}

impl Default for DbGrid {
    fn default() -> Self {
        Self {
            columns: vec![],
            rows: vec![],
            offset: 0,
            limit: 50,
            next_offset: None,
            page_generation: 0,
            page_history: vec![],
            browse_metadata: None,
            browse_after: None,
            browse_next: None,
            lob_previews: BTreeMap::new(),
            point_key: None,
            lob_detail: None,
            total: None,
            estimated_rows: None,
            count_revision: 0,
            count_error: None,
            selection: None,
            col_widths: vec![],
            row_height: 32.0,
            sort: None,
            filter: DbFilter {
                op: "=".into(),
                ..DbFilter::default()
            },
            applied_filter: None,
            read_only_reason: Some("查询结果仅供浏览".into()),
            write_snapshot_mismatch: false,
            dirty_cells: BTreeMap::new(),
            pending_deletes: BTreeSet::new(),
            pending_inserts: vec![],
            editing: None,
            show_inspector: true,
            needs_reload: false,
        }
    }
}

impl DbGrid {
    pub fn load(&mut self, page: DbApiPage, columns: Option<Vec<DbColumn>>) {
        let first_load = self.columns.is_empty();
        // Draft coordinates are only safe for writes when the query matches the schema order.
        self.write_snapshot_mismatch = columns.as_ref().is_some_and(|schema| {
            schema
                .iter()
                .map(|c| &c.name)
                .ne(page.columns.iter().map(|c| &c.name))
        });
        self.columns = columns.unwrap_or(page.columns);
        self.rows = page.rows;
        self.page_generation = self.page_generation.wrapping_add(1);
        self.lob_previews.clear();
        self.point_key = None;
        self.lob_detail = None;
        self.next_offset = page.next_offset;
        self.total = page.total.or(self.total);
        self.selection = None;
        self.needs_reload = false;
        if first_load || self.col_widths.len() != self.columns.len() {
            self.reset_widths();
        }
    }
    pub fn has_more(&self) -> bool {
        self.next_offset.is_some_and(|next| next > self.offset)
    }

    pub fn reset_page(&mut self, offset: usize) {
        self.offset = offset;
        self.next_offset = None;
        self.page_history.clear();
        self.browse_after = None;
        self.browse_next = None;
    }

    pub fn browse_position(&self, movement: DbBrowseMove) -> Option<DbBrowsePosition> {
        use DbBrowseMove::*;
        match movement {
            Refresh => Some(DbBrowsePosition {
                offset: self.offset,
                after: self.browse_after.clone(),
            }),
            _ if self.needs_reload => None,
            Next if self.has_more() => Some(DbBrowsePosition {
                offset: self.next_offset?,
                after: self.browse_next.clone(),
            }),
            Previous if self.offset > 0 => Some(self.page_history.last().cloned().unwrap_or(
                DbBrowsePosition {
                    offset: self.offset.saturating_sub(self.limit),
                    after: None,
                },
            )),
            _ => None,
        }
    }

    pub fn load_browse(
        &mut self,
        movement: DbBrowseMove,
        position: DbBrowsePosition,
        page: DbBrowsePage,
        columns: Option<Vec<DbColumn>>,
    ) {
        match movement {
            DbBrowseMove::Next if page.page.rows.is_empty() => {
                // The last advertised continuation may have disappeared since the previous read.
                self.next_offset = None;
                self.browse_next = None;
                return;
            }
            DbBrowseMove::Next => self.page_history.push(DbBrowsePosition {
                offset: self.offset,
                after: self.browse_after.clone(),
            }),
            DbBrowseMove::Previous => {
                self.page_history.pop();
            }
            DbBrowseMove::Refresh => {}
        }
        self.offset = position.offset;
        self.browse_after = position.after;
        self.load(page.page, columns);
        self.browse_next = page.next_cursor;
        self.lob_previews = page.lob_previews;
        self.point_key = page.point_key;
    }

    pub fn browse_position_label(&self) -> String {
        if self.needs_reload {
            "位置待刷新".into()
        } else if self.rows.is_empty() {
            "0 行".into()
        } else {
            let first = self.offset.saturating_add(1);
            let last = self.offset.saturating_add(self.rows.len());
            if self.browse_after.is_some() {
                format!("浏览序号 {first}–{last}")
            } else {
                format!("{first}–{last} 行")
            }
        }
    }

    pub fn copy_uses_preview(&self, selection: DbSelection, mode: DbCopy) -> bool {
        self.lob_previews.keys().any(|&(r, c)| match mode {
            DbCopy::Cell => selection == DbSelection::Cell(r, c),
            DbCopy::Json if matches!(selection, DbSelection::Cell(_, _)) => {
                // JSON emits the selected value, including NULL, or a row when no cell exists.
                selection == DbSelection::Cell(r, c)
                    || (selection.row() == Some(r)
                        && selection.column().and_then(|c| self.value(r, c)).is_none())
            }
            DbCopy::Ai => match selection {
                DbSelection::Column(i) => c == i,
                DbSelection::Cell(_, _) => {
                    selection == DbSelection::Cell(r, c)
                        || (selection.row() == Some(r)
                            && selection.column().and_then(|c| self.value(r, c)).is_none())
                }
                DbSelection::Row(i) => r == i,
            },
            _ => selection.row() == Some(r),
        })
    }

    pub fn invalidate_count(&mut self) {
        self.count_revision = self.count_revision.wrapping_add(1);
        self.total = None;
        self.count_error = None;
    }

    pub fn row_total(&self) -> DbRowTotal {
        if let Some(total) = self.total {
            DbRowTotal::Exact(total)
        } else if let Some(total) = self
            .estimated_rows
            .filter(|_| self.applied_filter.is_none())
        {
            DbRowTotal::Estimate(total)
        } else {
            DbRowTotal::Unknown
        }
    }

    fn natural_width(&self, i: usize) -> f32 {
        fn units(s: &str) -> usize {
            s.lines()
                .map(|line| line.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum())
                .max()
                .unwrap_or(0)
        }
        let sample = self
            .rows
            .iter()
            .take(20)
            .filter_map(|r| r.get(i))
            .map(|value| units(&value_text(value)))
            .max()
            .unwrap_or(0);
        units(&self.columns[i].name).max(sample) as f32 * 7.0 + 38.0
    }
    pub fn reset_widths(&mut self) {
        self.col_widths = (0..self.columns.len())
            .map(|i| self.natural_width(i).clamp(72.0, 360.0))
            .collect();
    }
    pub fn resize_column(&mut self, i: usize, delta: f32) {
        if let Some(w) = self.col_widths.get_mut(i) {
            *w = (*w + delta).clamp(56.0, 900.0);
        }
    }
    pub fn autofit_column(&mut self, i: usize) {
        if i < self.col_widths.len() {
            self.col_widths[i] = self.natural_width(i).clamp(56.0, 900.0);
        }
    }
    pub fn resize_row_height(&mut self, delta: f32) {
        self.set_row_density(self.row_height + delta);
    }
    pub fn set_row_density(&mut self, px: f32) {
        self.row_height = px.clamp(24.0, 160.0);
    }
    pub fn row_count(&self) -> usize {
        self.rows.len() + self.pending_inserts.len()
    }
    pub fn value(&self, r: usize, c: usize) -> Option<&Value> {
        if r < self.rows.len() {
            if self.lob_previews.contains_key(&(r, c)) {
                return None;
            }
            self.dirty_cells
                .get(&(r, c))
                .or_else(|| self.rows.get(r)?.get(c))
        } else {
            self.pending_inserts.get(r - self.rows.len())?.get(&c)
        }
    }
    pub fn editable(&self) -> bool {
        self.read_only_reason.is_none() && !self.needs_reload && !self.write_snapshot_mismatch
    }
    pub fn changes(&self) -> usize {
        self.dirty_cells
            .keys()
            .filter(|(r, _)| !self.pending_deletes.contains(r))
            .count()
            + self.pending_inserts.len()
            + self.pending_deletes.len()
    }
    pub fn discard(&mut self) {
        self.editing = None;
        self.dirty_cells.clear();
        self.pending_inserts.clear();
        self.pending_deletes.clear();
        if self
            .selection
            .and_then(DbSelection::row)
            .is_some_and(|r| r >= self.rows.len())
        {
            self.selection = None;
        }
    }
    pub fn set_value(&mut self, r: usize, c: usize, value: Value) {
        if self.lob_previews.contains_key(&(r, c)) {
            return;
        }
        if r < self.rows.len() {
            if self.rows[r].get(c) == Some(&value) {
                self.dirty_cells.remove(&(r, c));
            } else {
                self.dirty_cells.insert((r, c), value);
            }
        } else if let Some(insert) = self.pending_inserts.get_mut(r - self.rows.len()) {
            insert.insert(c, value);
        }
    }
    pub fn where_clause(&self, dialect: DbDialect) -> anyhow::Result<String> {
        let Some(filter) = &self.applied_filter else {
            return Ok(String::new());
        };
        let column = self
            .columns
            .iter()
            .find(|c| c.name == filter.column)
            .ok_or_else(|| anyhow::anyhow!("筛选列不存在"))?;
        let value = if filter.op == "LIKE" {
            Value::String(filter.value.clone())
        } else {
            parse_cell(&filter.value, &column.data_type)
        };
        Ok(format!(
            " WHERE {}",
            build_where(dialect, &filter.column, &filter.op, Some(&value))?
        ))
    }
    pub fn row_pairs(&self, r: usize) -> Vec<(String, Value)> {
        self.columns
            .iter()
            .enumerate()
            .filter_map(|(i, col)| Some((col.name.clone(), self.value(r, i)?.clone())))
            .collect()
    }
    pub fn can_insert(&self) -> bool {
        self.editable() && self.editing.is_none() && !self.columns.is_empty()
    }

    pub fn insert_row(&mut self) {
        if !self.can_insert() {
            return;
        }
        let row = self.row_count();
        self.pending_inserts.push(BTreeMap::new());
        self.selection = Some(
            self.columns
                .iter()
                .position(|c| !c.generated && !c.data_type.trim_end().ends_with(']'))
                .map_or(DbSelection::Row(row), |col| DbSelection::Cell(row, col)),
        );
    }

    pub fn can_delete(&self, r: usize) -> bool {
        self.editable()
            && self.editing.is_none()
            && (r >= self.rows.len() && r < self.row_count()
                || r < self.rows.len()
                    && self.rows[r].len() == self.columns.len()
                    && !self.row_has_lob_preview(r)
                    && self.original_keys(r, &self.rows[r]).is_ok())
    }

    pub fn toggle_delete(&mut self, r: usize) {
        if !self.can_delete(r) {
            return;
        }
        if r >= self.rows.len() {
            self.pending_inserts.remove(r - self.rows.len());
            self.selection = None;
        } else if !self.pending_deletes.remove(&r) {
            self.pending_deletes.insert(r);
        }
    }

    pub fn cell_editable(&self, r: usize, c: usize) -> bool {
        if !self.editable()
            || self.pending_deletes.contains(&r)
            || self.lob_previews.contains_key(&(r, c))
        {
            return false;
        }
        self.columns.get(c).is_some_and(|col| {
            !col.generated
                && !col.data_type.trim_end().ends_with(']')
                && if let Some(row) = self.rows.get(r) {
                    !col.primary_key
                        && row
                            .get(c)
                            .is_some_and(|value| !is_pg_binary_snapshot(value))
                } else {
                    r < self.row_count()
                }
        })
    }

    fn row_has_lob_preview(&self, r: usize) -> bool {
        self.lob_previews
            .range((r, 0)..=(r, usize::MAX))
            .next()
            .is_some()
    }

    fn original_keys(&self, r: usize, row: &[Value]) -> anyhow::Result<BTreeMap<String, Value>> {
        let mut keys = BTreeMap::new();
        for (i, col) in self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, col)| col.primary_key)
        {
            anyhow::ensure!(
                !self.lob_previews.contains_key(&(r, i)),
                "原始主键仅有预览，不能安全写入"
            );
            let key = row
                .get(i)
                .filter(|v| !v.is_null())
                .ok_or_else(|| anyhow::anyhow!("原始主键缺失或为空，不能安全写入"))?;
            keys.insert(col.name.clone(), key.clone());
        }
        anyhow::ensure!(!keys.is_empty(), "表没有主键");
        Ok(keys)
    }

    pub fn write_plan(&self) -> anyhow::Result<DbGridWritePlan> {
        anyhow::ensure!(self.editable(), "当前表不能写入");
        anyhow::ensure!(self.changes() <= 1000, "单次事务最多提交 1000 项更改");
        let mut plan = DbGridWritePlan::default();
        let mut original_row = None;
        let mut keys = BTreeMap::new();
        for (&(r, c), value) in &self.dirty_cells {
            if self.pending_deletes.contains(&r) {
                continue;
            }
            let row = self
                .rows
                .get(r)
                .ok_or_else(|| anyhow::anyhow!("原始行缺失"))?;
            let previous = row
                .get(c)
                .ok_or_else(|| anyhow::anyhow!("原始单元格缺失"))?;
            if previous == value {
                continue;
            }
            anyhow::ensure!(self.cell_editable(r, c), "不能修改主键、生成列或预览值");
            if original_row != Some(r) {
                keys = self.original_keys(r, row)?;
                original_row = Some(r);
            }
            plan.patches.push(DbCellPatch {
                column: self.columns[c].name.clone(),
                keys: keys.clone(),
                previous: previous.clone(),
                value: value.clone(),
            });
        }
        for draft in &self.pending_inserts {
            let mut values = BTreeMap::new();
            for (&c, value) in draft {
                let col = self
                    .columns
                    .get(c)
                    .filter(|col| !col.generated && !col.data_type.trim_end().ends_with(']'))
                    .ok_or_else(|| anyhow::anyhow!("不能写入生成列、数组列或不存在的列"))?;
                values.insert(col.name.clone(), value.clone());
            }
            plan.inserts.push(values);
        }
        for &r in &self.pending_deletes {
            anyhow::ensure!(
                !self.row_has_lob_preview(r),
                "删除需要完整原始行，不能使用预览值"
            );
            let row = self
                .rows
                .get(r)
                .filter(|row| row.len() == self.columns.len())
                .ok_or_else(|| anyhow::anyhow!("删除需要完整原始行"))?;
            plan.deletes.push(DbRowDelete {
                keys: self.original_keys(r, row)?,
                previous: self
                    .columns
                    .iter()
                    .zip(row)
                    .filter(|(col, _)| !col.primary_key)
                    .map(|(col, value)| (col.name.clone(), value.clone()))
                    .collect(),
            });
        }
        Ok(plan)
    }
}

#[derive(Debug)]
pub struct DbTab {
    pub execution: DbExecution,
    pub id: u64,
    pub kind: DbTabKind,
    pub title: String,
    pub target: Option<DbTarget>,
    pub workspace: String,
    pub schema: String,
    pub table: String,
    pub grid: DbGrid,
    pub sql: text_editor::Content,
    pub executed_sql: String,
    pub explain: Option<String>,
    pub structure: Option<DbStructure>,
    pub busy: bool,
    pub query_id: Option<String>,
    pub count_request: Option<DbCountRequest>,
    pub cancelling: bool,
    pub error: Option<String>,
    pub focus: Option<Value>,
}

impl DbTab {
    pub fn can_count_rows(&self) -> bool {
        self.kind == DbTabKind::Table
            && self.target.is_some()
            && !self.busy
            && !self.grid.needs_reload
            && !self.grid.columns.is_empty()
    }

    pub fn dialect(&self, connections: &[DbConnection]) -> DbDialect {
        DbDialect::from_driver(
            self.connection(connections)
                .map_or("sqlite", |c| c.driver.as_str()),
        )
    }
    pub fn connection<'a>(&self, connections: &'a [DbConnection]) -> Option<&'a DbConnection> {
        match &self.target {
            Some(DbTarget::Saved(id)) => connections.iter().find(|c| &c.id == id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DbFilterField {
    Column,
    Operator,
    Value,
}
#[derive(Clone, Copy, Debug)]
pub enum DbCopy {
    Cell,
    Tsv,
    Insert,
    Json,
    Markdown,
    InList,
    Ai,
}
#[derive(Clone, Copy, Debug)]
pub enum DbResize {
    Column(usize),
    RowHeight,
}
#[derive(Clone, Copy, Debug)]
pub enum DbConnectionField {
    Name,
    Driver,
    Env,
    File,
    Host,
    Port,
    Database,
    User,
    Password,
}

#[derive(Default)]
pub struct DbConnectionDraft {
    pub name: String,
    pub driver: String,
    pub env: String,
    pub file: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub user: String,
    pub password: String,
    pub read_only: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct DbCellPatch {
    pub column: String,
    pub keys: BTreeMap<String, Value>,
    pub previous: Value,
    pub value: Value,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct DbRowDelete {
    pub keys: BTreeMap<String, Value>,
    pub previous: BTreeMap<String, Value>,
}

#[derive(Debug, Default, PartialEq)]
pub struct DbGridWritePlan {
    pub patches: Vec<DbCellPatch>,
    pub inserts: Vec<BTreeMap<String, Value>>,
    pub deletes: Vec<DbRowDelete>,
}

impl DbGridWritePlan {
    pub fn len(&self) -> usize {
        self.patches.len() + self.inserts.len() + self.deletes.len()
    }
}

pub struct DbCommit {
    pub tab: u64,
    pub patches: Vec<DbCellPatch>,
    pub inserts: Vec<BTreeMap<String, Value>>,
    pub deletes: Vec<DbRowDelete>,
    pub prod: bool,
    pub confirmed: bool,
}

impl DbCommit {
    pub fn len(&self) -> usize {
        self.patches.len() + self.inserts.len() + self.deletes.len()
    }

    pub fn matches(&self, plan: &DbGridWritePlan) -> bool {
        self.patches == plan.patches && self.inserts == plan.inserts && self.deletes == plan.deletes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbCommitFailure {
    Conflict,
    Rejected(String),
    Unconfirmed(String),
}

#[derive(Default)]
pub struct DbStudioState {
    pub connections: Vec<DbConnection>,
    pub target: Option<DbTarget>,
    pub workspace: String,
    pub selected_schema: String,
    pub schemas: Vec<String>,
    pub schema_menu_open: bool,
    pub tables: Vec<String>,
    pub table_objects: BTreeMap<String, DbCatalogObject>,
    pub workspace_sqlite: Vec<String>,
    pub search: String,
    pub tabs: Vec<DbTab>,
    pub active_tab: Option<u64>,
    pub next_tab: u64,
    pub designer: Option<DbDesigner>,
    pub query_history: VecDeque<String>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub action_seq: u64,
    pub action_cursor_initialized: bool,
    pub action_polling: bool,
    pub drawer: Option<DbConnectionDraft>,
    pub connection_busy: bool,
    pub commit: Option<DbCommit>,
    pub diagnosis: Option<crate::state::DbDiagnosisReport>,
    pub diagnosis_commit: Option<crate::state::DbDiagnosisCommitPreview>,
    pub inspector_filter: String,
    pub quick_jump_open: bool,
    pub quick_jump_query: String,
    pub detected_profiles: Vec<crate::kernel::DetectedDbProfile>,
    pub export_path: Option<String>,
    pub pointer: (f32, f32),
    pub drag: Option<(u64, DbResize, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbRowTotal {
    Exact(usize),
    Estimate(usize),
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DbCountKey {
    pub tab_id: u64,
    pub revision: u64,
    pub query_id: uuid::Uuid,
}

#[derive(Debug)]
pub struct DbCountRequest {
    pub key: DbCountKey,
    pub cancelling: bool,
}

impl DbStudioState {
    pub fn finish_count(&mut self, key: DbCountKey, result: Result<usize, String>) {
        if let Some(tab) = self.tab_by_id(key.tab_id)
            && tab.count_request.as_ref().is_some_and(|request| request.key == key)
        {
            tab.count_request = None;
            if tab.grid.count_revision == key.revision {
                match result {
                    Ok(total) => tab.grid.total = Some(total),
                    Err(error) => tab.grid.count_error = Some(error),
                }
            }
        }
    }

    pub fn tab(&self) -> Option<&DbTab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active_tab)
    }
    pub fn tab_mut(&mut self) -> Option<&mut DbTab> {
        self.tabs.iter_mut().find(|t| Some(t.id) == self.active_tab)
    }
    pub fn tab_by_id(&mut self, id: u64) -> Option<&mut DbTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    pub fn open(&mut self, kind: DbTabKind, title: String, schema: String, table: String) -> u64 {
        self.next_tab += 1;
        let id = self.next_tab;
        self.tabs.push(DbTab {
            execution: DbExecution::default(),
            id,
            kind,
            title,
            schema,
            table,
            target: self.target.clone(),
            workspace: self.workspace.clone(),
            grid: DbGrid::default(),
            sql: text_editor::Content::new(),
            executed_sql: String::new(),
            explain: None,
            structure: None,
            busy: false,
            query_id: None,
            count_request: None,
            cancelling: false,
            error: None,
            focus: None,
        });
        self.active_tab = Some(id);
        id
    }
}

#[derive(Clone, Debug)]
pub enum DbMessage {
    Enter(Option<String>),
    OpenDiagnostics,
    DiagnosticsOpened(Result<(), String>),
    Connections,
    ConnectionsLoaded(Result<Value, String>),
    Target(DbTarget),
    Schema(String),
    ToggleSchemaMenu,
    Catalog,
    CatalogLoaded(
        DbTarget,
        String,
        String,
        Result<(Vec<String>, String, Vec<DbCatalogObject>), String>,
    ),
    Search(String),
    Drawer(bool),
    Field(DbConnectionField, String),
    ReadOnly(bool),
    SaveConnection(bool),
    ConnectionDone(bool, Result<Value, String>),
    Open(String, DbTabKind),
    NewSql,
    Activate(u64),
    Close(u64),
    TableLoaded(u64, Result<(String, DbStructure, DbBrowseMetadata), String>),
    PageLoaded(
        u64,
        DbBrowseMove,
        DbBrowsePosition,
        Result<DbBrowsePage, String>,
    ),
    ReadLargeCell,
    LargeCellLoaded(u64, (usize, usize), Result<Value, String>),
    CountRows,
    CancelCount,
    CountCancelDone(DbCountKey, Result<bool, String>),
    CountLoaded(DbCountKey, Result<usize, String>),
    Select(DbSelection),
    Sort(usize),
    Density(f32),
    Fit(usize),
    ResetWidths,
    BeginResize(DbResize),
    Pointer(f32, f32),
    EndResize,
    Filter(DbFilterField, String),
    ApplyFilter(bool),
    Page(bool),
    Reload,
    Limit(usize),
    Inspector,
    Copy(DbCopy),
    EditCell,
    EditAction(text_editor::Action),
    SaveCell(bool),
    AddRow,
    DeleteRow,
    Discard,
    Preview,
    ConfirmProd(bool),
    CancelDialog,
    Commit,
    Committed(u64, Result<usize, DbCommitFailure>),
    SqlAction(text_editor::Action),
    History(String),
    Run(bool),
    Studio(DbStudioOp),
    CancelQuery,
    QueryCancelDone(u64, String, Result<bool, String>),
    ExportDialog,
    ExportPath(String),
    Export,
    Exported(Result<Value, String>),
    ActionPoll(Result<Value, String>),
    OpenDiagnosis,
    SelectDiagnosisNode(Option<String>),
    MoveDiagnosisNode(String, f32, f32),
    PanDiagnosis(f32, f32),
    ZoomDiagnosis(f32),
    ResetDiagnosisView,
    ToggleDiagnosisProposal(String, bool),
    ToggleNodeProposals(String, bool),
    JumpDiagnosisTarget {
        schema: String,
        table: String,
        column: Option<String>,
        find_value: Option<String>,
    },
    PreviewDiagnosisCommit,
    ConfirmDiagnosisProd(bool),
    CopyRollbackSql(String),
    ExecuteDiagnosisCommit,
    DiagnosisCommitDone(Result<(usize, u64), DbCommitFailure>),
    InspectorFilter(String),
    QuickJump(bool),
    QuickJumpQuery(String),
    QuickJumpSubmit,
    DetectWorkspaceConfigs,
    ApplyDetectedProfile(usize),
}

pub fn is_pg_binary_snapshot(value: &Value) -> bool {
    value.get("$pg_binary_snapshot").is_some_and(Value::is_object)
}

pub fn db_display_value(value: &Value) -> &Value {
    if is_pg_binary_snapshot(value) {
        return value.get("value").unwrap_or(&Value::Null);
    }
    value
}

pub fn value_text(value: &Value) -> String {
    match db_display_value(value) {
        Value::String(s) => s.clone(),
        Value::Null => "NULL".into(),
        other => other.to_string(),
    }
}

pub fn parse_cell(input: &str, data_type: &str) -> Value {
    let ty = data_type.to_ascii_lowercase();
    if [
        "int", "numeric", "decimal", "float", "real", "double", "bool", "json",
    ]
    .iter()
    .any(|hint| ty.contains(hint))
    {
        if let Ok(value) = serde_json::from_str(input) {
            return value;
        }
    }
    Value::String(input.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browse_uses_server_offsets_and_remembers_byte_limited_pages() {
        use DbBrowseMove::*;
        let mut grid = DbGrid::default();
        let mut position = DbBrowsePosition::default();
        for (movement, next_offset) in [(Refresh, 7), (Next, 13)] {
            let page = DbApiPage {
                next_offset: Some(next_offset),
                rows: vec![vec![json!(1)]],
                ..Default::default()
            };
            grid.load_browse(
                movement,
                position,
                DbBrowsePage {
                    page,
                    ..Default::default()
                },
                None,
            );
            assert!(grid.has_more());
            position = grid.browse_position(Next).unwrap();
            assert_eq!(position.offset, next_offset);
            assert_ne!(
                grid.offset, next_offset,
                "do not commit navigation before the reply"
            );
        }
        let page = DbApiPage {
            rows: vec![vec![json!(1)]],
            ..Default::default()
        };
        grid.load_browse(
            Next,
            position,
            DbBrowsePage {
                page: page.clone(),
                ..Default::default()
            },
            None,
        );
        assert!(!grid.has_more());
        assert!(grid.browse_position(Next).is_none());
        for offset in [7, 0] {
            let position = grid.browse_position(Previous).unwrap();
            assert_eq!(
                position,
                DbBrowsePosition {
                    offset,
                    after: None
                }
            );
            grid.load_browse(
                Previous,
                position,
                DbBrowsePage {
                    page: page.clone(),
                    ..Default::default()
                },
                None,
            );
        }
    }

    #[test]
    fn browse_replays_previous_anchor_and_keeps_last_page_when_rows_disappear() {
        use DbBrowseMove::*;
        let mut grid = DbGrid::default();
        let mut position = DbBrowsePosition::default();
        for (movement, next_offset, id) in [(Refresh, 3, 13), (Next, 6, 16), (Next, 9, 19)] {
            grid.load_browse(
                movement,
                position,
                DbBrowsePage {
                    page: DbApiPage {
                        rows: vec![vec![json!(id)]],
                        next_offset: Some(next_offset),
                        ..Default::default()
                    },
                    next_cursor: Some(vec![json!(id)]),
                    ..Default::default()
                },
                None,
            );
            position = grid.browse_position(Next).unwrap();
        }
        grid.load_browse(Next, position, DbBrowsePage::default(), None);
        assert_eq!(grid.offset, 6);
        assert_eq!(grid.rows[0][0], json!(19));
        assert!(!grid.has_more());
        let previous = grid.browse_position(Previous).unwrap();
        assert_eq!(previous.offset, 3);
        assert_eq!(previous.after, Some(vec![json!(13)]));
        assert!(grid.browse_position_label().starts_with("浏览序号"));
        grid.reset_page(0);
        assert!(grid.browse_position(Previous).is_none());
        assert!(grid.browse_position(Refresh).unwrap().after.is_none());
    }

    #[test]
    fn preview_is_not_an_original_value_or_a_copyable_value() {
        let mut grid = patch_grid();
        let coordinates = (0, 2);
        grid.rows[0][2] = Value::Null;
        grid.lob_previews.insert(coordinates, json!("prefix…"));
        grid.lob_detail = Some((coordinates, Ok(json!("latest full value"))));
        assert!(grid.value(0, 2).is_none());
        assert!(!grid.cell_editable(0, 2));
        assert!(!grid.can_delete(0));
        grid.set_value(0, 2, json!("do not persist"));
        assert!(grid.dirty_cells.is_empty());
        assert!(grid.copy_uses_preview(DbSelection::Cell(0, 2), DbCopy::Cell));
        assert!(grid.copy_uses_preview(DbSelection::Cell(0, 0), DbCopy::Tsv));
        assert!(grid.copy_uses_preview(DbSelection::Row(0), DbCopy::Insert));
        assert!(grid.copy_uses_preview(DbSelection::Column(2), DbCopy::Ai));
        assert!(!grid.copy_uses_preview(DbSelection::Cell(0, 0), DbCopy::Json));
        assert!(!grid.copy_uses_preview(DbSelection::Row(1), DbCopy::Tsv));
        assert!(grid.rows[0][2].is_null());
    }

    #[test]
    fn browse_count_distinguishes_totals_and_ignores_stale_results() {
        let mut db = DbStudioState::default();
        let tab_id = db.open(DbTabKind::Table, "a".into(), "main".into(), "a".into());
        let other_id = db.open(DbTabKind::Table, "b".into(), "main".into(), "b".into());
        let key = |tab_id, revision| DbCountKey { tab_id, revision, query_id: uuid::Uuid::new_v4() };
        let assign = |db: &mut DbStudioState, key: DbCountKey| {
            db.tab_by_id(key.tab_id).unwrap().count_request = Some(DbCountRequest { key, cancelling: false });
        };
        let grid = &mut db.tab_by_id(tab_id).unwrap().grid;
        grid.estimated_rows = Some(100);
        assert_eq!(grid.row_total(), DbRowTotal::Estimate(100));
        let old = key(tab_id, grid.count_revision);
        grid.applied_filter = Some(DbFilter::default());
        grid.invalidate_count();
        assert_eq!(grid.row_total(), DbRowTotal::Unknown);
        let current = key(tab_id, grid.count_revision);
        let other = key(other_id, db.tab_by_id(other_id).unwrap().grid.count_revision);
        assign(&mut db, old);
        assign(&mut db, other);
        db.finish_count(old, Ok(100));
        assert_eq!(db.tab_by_id(tab_id).unwrap().grid.row_total(), DbRowTotal::Unknown);
        assign(&mut db, current);
        db.finish_count(old, Ok(100));
        assert_eq!(db.tab_by_id(tab_id).unwrap().count_request.as_ref().unwrap().key, current);
        db.finish_count(current, Ok(0));
        let grid = &mut db.tab_by_id(tab_id).unwrap().grid;
        grid.load(DbApiPage::default(), None);
        assert_eq!(grid.row_total(), DbRowTotal::Exact(0));
        assert!(db.tab_by_id(other_id).unwrap().count_request.is_some());
        db.tabs.retain(|tab| tab.id != tab_id);
        db.finish_count(current, Err("closed tab".into()));
        db.finish_count(other, Ok(8));
        assert!(db.tab_by_id(other_id).unwrap().count_request.is_none());
    }

    fn patch_grid() -> DbGrid {
        let columns = serde_json::from_value(json!([
            {"name":"tenant","primary_key":true},
            {"name":"id","primary_key":true},
            {"name":"body","nullable":true},
            {"name":"derived","generated":true}
        ]))
        .unwrap();
        let mut grid = DbGrid::default();
        grid.load(
            DbApiPage {
                columns,
                rows: vec![
                    vec![json!(7), json!(3), json!("old"), json!(0)],
                    vec![json!(7), json!(4), Value::Null, json!(0)],
                ],
                ..Default::default()
            },
            None,
        );
        grid.read_only_reason = None;
        grid
    }

    #[test]
    fn patches_use_original_composite_keys_and_values_and_skip_noops() {
        let mut grid = patch_grid();
        grid.set_value(0, 2, Value::Null);
        grid.set_value(1, 2, json!("new"));
        grid.dirty_cells.insert((0, 3), json!(0));
        let patches = grid.write_plan().unwrap().patches;
        assert_eq!(
            json!(patches),
            json!([
                {"column":"body","keys":{"tenant":7,"id":3},"previous":"old","value":null},
                {"column":"body","keys":{"tenant":7,"id":4},"previous":null,"value":"new"}
            ])
        );
        grid.discard();
        assert_eq!(grid.changes(), 0);
        assert_eq!(grid.value(0, 2), Some(&json!("old")));
    }

    #[test]
    fn mismatched_query_columns_cannot_be_used_as_a_write_snapshot() {
        let mut grid = patch_grid();
        let schema = grid.columns.clone();
        let mut columns = schema.clone();
        columns.swap(0, 1);
        grid.load(
            DbApiPage {
                columns,
                ..Default::default()
            },
            Some(schema),
        );
        assert!(!grid.editable());
        assert!(grid.write_plan().is_err());
    }

    #[test]
    fn drafts_preserve_defaults_and_delete_uses_full_original_row() {
        let mut grid = patch_grid();
        grid.set_value(0, 2, json!("draft"));
        grid.set_value(1, 2, json!("to undo"));
        grid.insert_row();
        assert_eq!(grid.selection, Some(DbSelection::Cell(2, 0)));
        assert!(grid.cell_editable(2, 1));
        assert!(!grid.cell_editable(2, 3));
        grid.set_value(2, 0, json!(8));
        grid.set_value(2, 2, Value::Null);
        grid.toggle_delete(1);
        assert_eq!(grid.changes(), 3);
        let plan = grid.write_plan().unwrap();
        assert_eq!(plan.patches.len(), 1);
        assert_eq!(json!(plan.inserts), json!([{"tenant":8,"body":null}]));
        assert_eq!(
            json!(plan.deletes),
            json!([
                {"keys":{"tenant":7,"id":4},"previous":{"body":null,"derived":0}}
            ])
        );
        grid.toggle_delete(1);
        assert_eq!(grid.write_plan().unwrap().patches.len(), 2);
        grid.toggle_delete(2);
        assert!(grid.write_plan().unwrap().inserts.is_empty());
    }

    #[test]
    fn rejects_generated_writes_and_missing_original_keys() {
        let mut grid = patch_grid();
        assert!(!grid.cell_editable(0, 0));
        assert!(!grid.cell_editable(0, 3));
        grid.insert_row();
        grid.set_value(2, 3, json!(5));
        assert!(grid.write_plan().is_err());
        grid.toggle_delete(2);
        grid.set_value(0, 0, json!(9));
        assert!(grid.write_plan().is_err());
        grid.dirty_cells.remove(&(0, 0));
        grid.set_value(0, 2, json!("new"));
        grid.rows[0][1] = Value::Null;
        assert!(!grid.can_delete(0));
        assert!(grid.write_plan().is_err());
    }

    #[test]
    fn truncated_cells_never_become_delete_snapshots() {
        let mut grid = patch_grid();
        grid.lob_previews.insert((0, 2), json!("preview"));
        assert!(!grid.can_delete(0));
        assert!(!grid.cell_editable(0, 2));
        grid.pending_deletes.insert(0);
        assert!(grid.write_plan().is_err());
    }

    #[test]
    fn pg_binary_snapshots_and_array_columns_are_not_inline_editable_and_load_bumps_generation() {
        let mut grid = DbGrid::default();
        assert_eq!(grid.page_generation, 0);
        let columns: Vec<DbColumn> = serde_json::from_value(json!([
            {"name":"id","type":"integer","primary_key":true},
            {"name":"tags","type":"text[]","nullable":true},
            {"name":"score","type":"real","nullable":true},
            {"name":"note","type":"text","nullable":true}
        ]))
        .unwrap();
        let snapshot = json!({"$pg_binary_snapshot":{"encoding":"base64","data":"AAAA"},"value":["a"]});
        grid.load(
            DbApiPage {
                columns: columns.clone(),
                rows: vec![
                    vec![json!(1), snapshot.clone(), json!("1.5"), json!("ok")],
                    vec![json!(2), Value::Null, json!({"$pg_binary_snapshot":{"encoding":"base64","data":"BBBB"},"value":"NaN"}), json!("ok")],
                ],
                ..Default::default()
            },
            Some(columns.clone()),
        );
        grid.read_only_reason = None;
        assert_eq!(grid.page_generation, 1);
        assert!(!grid.cell_editable(0, 1));
        assert!(!grid.cell_editable(1, 1));
        assert!(!grid.cell_editable(1, 2));
        assert!(grid.cell_editable(0, 2));
        assert!(grid.cell_editable(0, 3));
        assert_eq!(db_display_value(&snapshot), &json!(["a"]));
        grid.load(DbApiPage { columns, rows: vec![], ..Default::default() }, None);
        assert_eq!(grid.page_generation, 2);
    }

    #[test]
    fn resizing_clamps_and_fit_restores_content_width() {
        let mut grid = DbGrid::default();
        grid.load(
            DbApiPage {
                columns: vec![DbColumn {
                    name: "name".into(),
                    ..Default::default()
                }],
                rows: vec![vec![json!("示例名称")]],
                ..Default::default()
            },
            None,
        );
        let natural = grid.col_widths[0];
        grid.resize_column(0, 2000.0);
        assert_eq!(grid.col_widths[0], 900.0);
        grid.resize_column(0, -2000.0);
        assert_eq!(grid.col_widths[0], 56.0);
        grid.autofit_column(0);
        assert_eq!(grid.col_widths[0], natural);
        grid.resize_row_height(2000.0);
        assert_eq!(grid.row_height, 160.0);
        grid.resize_row_height(-2000.0);
        assert_eq!(grid.row_height, 24.0);
    }
}

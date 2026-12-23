use super::*;

#[derive(Debug, Default)]
pub struct DbExecution {
    pub request: Value,
    pub plan: Value,
    pub review: bool,
    pub confirmed: bool,
    pub confirmation: String,
    pub explain: bool,
    pub step: usize,
    pub messages: Vec<String>,
    pub pages: Vec<(usize, String, Value)>,
    pub page_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbDesignKind {
    Index,
    Add,
    Rename,
    Create,
    Drop,
    CopyTable,
    RenameTable,
    DropTable,
    ClearTable,
    Alter,
}
#[derive(Debug, Clone)]
pub struct DbDesigner {
    pub kind: DbDesignKind,
    pub table: String,
    pub schema: String,
    pub target: DbTarget,
    pub workspace: String,
    pub choices: Vec<String>,
    pub selected: Vec<String>,
    pub name: String,
    pub data_type: String,
    pub flag: bool,
    pub not_null: bool,
    pub use_default: bool,
    pub default_value: String,
    pub attribute: String,
    pub items: Vec<Value>,
}
impl DbExecution {
    pub fn ready(&self) -> bool {
        (self.plan["source"]["env"] != "prod" || self.confirmed)
            && (self.plan["destructive"] != true
                || (!self.confirmation.is_empty()
                    && self.plan["table"].as_str() == Some(self.confirmation.as_str())))
    }
}
impl DbDesigner {
    pub fn current(&self) -> Option<Value> {
        let name = self.name.trim();
        if name.is_empty() {
            return None;
        }
        match self.kind {
            DbDesignKind::Index if !self.selected.is_empty() => {
                Some(json!({"name":name,"columns":self.selected,"unique":self.flag}))
            }
            DbDesignKind::Create | DbDesignKind::Add => Some(
                json!({"name":name,"data_type":self.data_type,"primary_key":self.kind==DbDesignKind::Create && self.flag,"not_null":self.not_null,"default_value":self.use_default.then_some(&self.default_value)}),
            ),
            _ => None,
        }
    }
    pub fn intent(&self) -> Option<Value> {
        let mut items = self.items.clone();
        if !self.name.trim().is_empty()
            && matches!(self.kind, DbDesignKind::Create | DbDesignKind::Index)
        {
            items.push(self.current()?);
        }
        if self.table.trim().is_empty() {
            return None;
        }
        Some(match self.kind {
            DbDesignKind::RenameTable | DbDesignKind::CopyTable => {
                let to = self.name.trim();
                if to.is_empty() || to == self.table {
                    return None;
                }
                if self.kind == DbDesignKind::CopyTable {
                    json!({"action":"copy_table","to":to,"with_data":self.flag})
                } else {
                    json!({"action":"rename_table","to":to})
                }
            }
            DbDesignKind::ClearTable => json!({"action":"clear_table"}),
            DbDesignKind::DropTable => json!({"action":"drop_table"}),
            DbDesignKind::Alter => {
                let change = match self.attribute.as_str() {
                    "字段类型" => json!({"kind":"type","data_type":self.data_type}),
                    "设置默认值" => json!({"kind":"set_default","value":self.default_value}),
                    "移除默认值" => json!({"kind":"drop_default"}),
                    "设为非空" => json!({"kind":"set_not_null"}),
                    "允许为空" => json!({"kind":"drop_not_null"}),
                    _ => return None,
                };
                json!({"action":"alter_column","name":self.selected.first()?,"change":change})
            }
            DbDesignKind::Create if !items.is_empty() => {
                json!({"action":"create_table","columns":items})
            }
            DbDesignKind::Index
                if !items.is_empty()
                    && (self.selected.is_empty() == self.name.trim().is_empty()) =>
            {
                json!({"action":"create_index","indexes":items})
            }
            DbDesignKind::Add => json!({"action":"add_column","column":self.current()?}),
            DbDesignKind::Drop => json!({"action":"drop_index","name":self.selected.first()?}),
            DbDesignKind::Rename if !self.name.trim().is_empty() => {
                json!({"action":"rename_column","from":self.selected.first()?,"to":self.name.trim()})
            }
            _ => return None,
        })
    }
}
#[derive(Debug, Clone)]
pub enum DbStudioOp {
    Design(DbDesignKind),
    Name(String),
    Table(String),
    Pick(String),
    Type(String),
    Flag(bool),
    NotNull(bool),
    UseDefault(bool),
    DefaultValue(String),
    Attribute(String),
    ConfirmTable(String),
    AddItem,
    Remove(usize),
    Preview,
    RunAll,
    Planned(u64, Result<Value, String>),
    Acknowledge(bool),
    Apply(u64),
    Finished(u64, usize, Result<Value, String>),
    Page(usize),
}

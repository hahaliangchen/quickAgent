//! State and messages for the native SoulsMod Studio (魂游 Mod 工坊).

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoulsModField {
    VanillaDir,
    ModADir,
    ModBDir,
    OutputDir,
    ToolsDir,
    ParamQuery,
}

#[derive(Debug, Clone)]
pub enum SoulsModMessage {
    Enter,
    RefreshState,
    StateLoaded(Result<Value, String>),
    ActionPoll(Result<Value, String>),
    SetTab(String),
    FieldChanged(SoulsModField, String),
    ConfigureAndScan,
    BuildPack,
    PackBuilt(Result<Value, String>),
    InspectTable(String),
    TableInspected(Result<Value, String>),
}

#[derive(Debug, Clone)]
pub struct SoulsModStudioState {
    pub active_tab: String, // "radar" | "params" | "hks" | "pipeline"
    pub vanilla_dir: String,
    pub mod_a_dir: String,
    pub mod_b_dir: String,
    pub output_dir: String,
    pub tools_dir: String,
    pub param_query: String,
    pub selected_table: Option<String>,
    pub snapshot: Option<Value>,
    pub inspected_table: Option<Value>,
    pub busy: bool,
    pub status_text: String,
    pub last_error: Option<String>,
    pub action_seq: u64,
    pub action_polling: bool,
}

impl Default for SoulsModStudioState {
    fn default() -> Self {
        Self {
            active_tab: "radar".into(),
            vanilla_dir: String::new(),
            mod_a_dir: String::new(),
            mod_b_dir: String::new(),
            output_dir: String::new(),
            tools_dir: String::new(),
            param_query: String::new(),
            selected_table: None,
            snapshot: None,
            inspected_table: None,
            busy: false,
            status_text: "填入 Mod A / Mod B 路径后点击「扫描资产与信号」，或直接让右侧 AI 操控整套流水线。".into(),
            last_error: None,
            action_seq: 0,
            action_polling: false,
        }
    }
}

impl SoulsModStudioState {
    pub fn sync_fields_from_snapshot(&mut self, snap: &Value) {
        if let Some(cfg) = snap.get("config") {
            if self.mod_a_dir.is_empty() {
                if let Some(s) = cfg["mod_a_dir"].as_str() {
                    self.mod_a_dir = s.to_owned();
                }
            }
            if self.mod_b_dir.is_empty() {
                if let Some(s) = cfg["mod_b_dir"].as_str() {
                    self.mod_b_dir = s.to_owned();
                }
            }
            if self.vanilla_dir.is_empty() {
                if let Some(s) = cfg["vanilla_dir"].as_str() {
                    self.vanilla_dir = s.to_owned();
                }
            }
            if self.output_dir.is_empty() {
                if let Some(s) = cfg["output_dir"].as_str() {
                    self.output_dir = s.to_owned();
                }
            }
        }
        if let Some(msg) = snap["last_message"].as_str() {
            if !msg.is_empty() {
                self.status_text = msg.to_owned();
            }
        }
        if let Some(tab) = snap["active_tab"].as_str() {
            if !tab.is_empty() {
                self.active_tab = tab.to_owned();
            }
        }
    }

    pub fn running_summary(&self) -> Option<String> {
        let snap = self.snapshot.as_ref()?;
        let scan = snap.get("scan").filter(|v| !v.is_null())?;
        let assets = scan["total_assets"].as_u64().unwrap_or(0);
        let conflicts = scan["conflict_assets"].as_u64().unwrap_or(0);
        Some(format!("{assets} 资产 · {conflicts} 冲突"))
    }
}

//! Zed / VSCode-style code editor & multi-level lazy workspace explorer state and messages.

use crate::kernel::{WorkspaceDirEntry, WorkspaceSearchGroup};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorSidebarTab {
    #[default]
    Explorer,
    Search,
    SourceControl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorBottomTab {
    #[default]
    Problems,
    References,
    Terminal,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalTabMeta {
    pub id: u64,
    pub title: String,
    pub exited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineFsOp {
    NewFile { parent_dir: String, draft: String },
    NewFolder { parent_dir: String, draft: String },
    Rename { old_path: String, draft: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorPaneFocus {
    #[default]
    Primary,
    Secondary,
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorContextMenuState {
    pub pane: EditorPaneFocus,
    pub pos: qa_editor_core::Pos,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabContextMenuState {
    pub tab_idx: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    Files,
    Commands,
    Symbols,
    GotoLine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPaletteEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub shortcut: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeContextMenuTarget {
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct EditorUiState {
    // True multi-level lazy directory tree
    pub tree_root: Option<String>,
    pub dir_children: BTreeMap<String, Vec<WorkspaceDirEntry>>,
    pub expanded_dirs: HashSet<String>,
    pub loading_dirs: HashSet<String>,
    pub git_status: HashMap<String, char>,
    /// Live per-file line-level Git gutter diff marks (`(1-based line, 0=Added | 1=Modified | 2=Deleted)`).
    pub git_line_marks: HashMap<String, Vec<(usize, u8)>>,
    pub selected_tree_path: Option<String>,
    pub selected_tree_is_dir: bool,
    pub tree_filter: String,
    pub tree_filter_hits: Vec<String>,
    pub inline_fs_op: Option<InlineFsOp>,
    pub sidebar_tab: EditorSidebarTab,

    /// In normal chat mode (right inspector), lets the user toggle back to the
    /// multi-level workspace explorer without closing open tabs.
    pub right_show_explorer: bool,

    // Global workspace text search & replace (Ctrl+Shift+F / Ctrl+Shift+H)
    pub global_query: String,
    pub global_replace_query: String,
    pub global_replace_open: bool,
    pub global_case_sensitive: bool,
    pub global_whole_word: bool,
    pub global_regex: bool,
    pub global_include: String,
    pub global_exclude: String,
    pub global_error: Option<String>,
    pub global_searching: bool,
    pub global_results: Vec<WorkspaceSearchGroup>,

    // Explorer collapsible sections (VS Code OPEN EDITORS + OUTLINE)
    pub open_editors_expanded: bool,
    pub outline_expanded: bool,

    // Quick Open & Unified Command Palette modal (Ctrl+P / Ctrl+Shift+P / @ / :)
    pub quick_open_visible: bool,
    pub quick_open_query: String,
    pub quick_open_results: Vec<String>,
    pub quick_open_selected: usize,

    // VS Code Workbench layout toggles & Tab management
    pub left_sidebar_hidden: bool,
    pub right_ai_hidden: bool,
    pub auto_save: bool,
    pub closed_tabs_history: Vec<String>,
    pub git_branch: Option<String>,
    pub tab_context_menu: Option<TabContextMenuState>,

    // In-file Find & Replace (Ctrl+F / Ctrl+H)
    pub find_open: bool,
    pub replace_open: bool,
    pub find_query: String,
    pub replace_query: String,
    pub find_case_sensitive: bool,
    pub find_whole_word: bool,
    pub find_regex: bool,
    pub find_error: Option<String>,
    pub find_matches: Vec<qa_editor_core::SearchMatch>,
    pub find_current: usize,

    // Go to line bar (Ctrl+G)
    pub goto_line_open: bool,
    pub goto_line_draft: String,

    // Editor display ergonomics
    pub font_size: f32,
    pub word_wrap: bool,

    // Classic Cursor Editor: Split pane + LSP (Diagnostics / Hover / Completion / References)
    pub split_open: bool,
    pub split_tab_idx: Option<usize>,
    pub bottom_panel_open: bool,
    pub bottom_tab: EditorBottomTab,
    pub bottom_panel_tall: bool,
    pub terminal_tabs: Vec<TerminalTabMeta>,
    pub active_terminal_id: Option<u64>,
    pub terminal_focused: bool,
    pub terminal_tick: u64,
    pub output_logs: Vec<String>,
    pub lsp_status: HashMap<qa_lsp::LspServerKind, qa_lsp::LspServerStatus>,
    pub diagnostics: HashMap<String, Vec<qa_lsp::LspDiagnostic>>,
    pub hover_card: Option<qa_lsp::LspHover>,
    pub hover_loading: bool,
    pub completions: Vec<qa_lsp::LspCompletionItem>,
    pub completion_open: bool,
    pub completion_selected: usize,
    pub references: Vec<qa_lsp::LspLocation>,
    pub references_symbol: String,
    /// When the user clicks `×` on the composer's active-file card, remember that file path
    /// so we don't re-attach it until they switch files or click to re-enable.
    pub dismissed_context_file: Option<String>,
    /// Active floating right-click context menu for an Explorer tree entry.
    pub tree_context_menu: Option<TreeContextMenuTarget>,
    /// Active floating right-click context menu for the code editor canvas.
    pub code_context_menu: Option<EditorContextMenuState>,
    /// Which editor pane currently owns keyboard focus (both primary and split are editable).
    pub focused_pane: EditorPaneFocus,
}

impl Default for EditorUiState {
    fn default() -> Self {
        let mut expanded_dirs = HashSet::new();
        expanded_dirs.insert(String::new()); // Workspace root always expanded
        Self {
            tree_root: None,
            dir_children: BTreeMap::new(),
            expanded_dirs,
            loading_dirs: HashSet::new(),
            git_status: HashMap::new(),
            git_line_marks: HashMap::new(),
            selected_tree_path: None,
            selected_tree_is_dir: false,
            tree_filter: String::new(),
            tree_filter_hits: Vec::new(),
            inline_fs_op: None,
            sidebar_tab: EditorSidebarTab::Explorer,
            right_show_explorer: false,
            global_query: String::new(),
            global_replace_query: String::new(),
            global_replace_open: false,
            global_case_sensitive: false,
            global_whole_word: false,
            global_regex: false,
            global_include: String::new(),
            global_exclude: String::new(),
            global_error: None,
            global_searching: false,
            global_results: Vec::new(),
            open_editors_expanded: true,
            outline_expanded: true,
            quick_open_visible: false,
            quick_open_query: String::new(),
            quick_open_results: Vec::new(),
            quick_open_selected: 0,
            left_sidebar_hidden: false,
            right_ai_hidden: false,
            auto_save: false,
            closed_tabs_history: Vec::new(),
            git_branch: None,
            tab_context_menu: None,
            find_open: false,
            replace_open: false,
            find_query: String::new(),
            replace_query: String::new(),
            find_case_sensitive: false,
            find_whole_word: false,
            find_regex: false,
            find_error: None,
            find_matches: Vec::new(),
            find_current: 0,
            goto_line_open: false,
            goto_line_draft: String::new(),
            font_size: 12.5,
            word_wrap: false,
            split_open: false,
            split_tab_idx: None,
            bottom_panel_open: false,
            bottom_tab: EditorBottomTab::Problems,
            bottom_panel_tall: false,
            terminal_tabs: Vec::new(),
            active_terminal_id: None,
            terminal_focused: false,
            terminal_tick: 0,
            output_logs: Vec::new(),
            lsp_status: HashMap::new(),
            diagnostics: HashMap::new(),
            hover_card: None,
            hover_loading: false,
            completions: Vec::new(),
            completion_open: false,
            completion_selected: 0,
            references: Vec::new(),
            references_symbol: String::new(),
            dismissed_context_file: None,
            tree_context_menu: None,
            code_context_menu: None,
            focused_pane: EditorPaneFocus::Primary,
        }
    }
}

impl EditorUiState {
    pub fn reset_for_workspace(&mut self, workspace: String) {
        self.tree_root = Some(workspace);
        self.dir_children.clear();
        self.expanded_dirs.clear();
        self.expanded_dirs.insert(String::new());
        self.loading_dirs.clear();
        self.git_status.clear();
        self.git_line_marks.clear();
        self.selected_tree_path = None;
        self.selected_tree_is_dir = false;
        self.tree_filter.clear();
        self.tree_filter_hits.clear();
        self.inline_fs_op = None;
        self.global_results.clear();
        self.quick_open_results.clear();
        self.closed_tabs_history.clear();
        self.git_branch = None;
        self.tab_context_menu = None;
        self.lsp_status.clear();
        self.diagnostics.clear();
        self.hover_card = None;
        self.hover_loading = false;
        self.completions.clear();
        self.completion_open = false;
        self.completion_selected = 0;
        self.references.clear();
        self.references_symbol.clear();
        self.dismissed_context_file = None;
        self.tree_context_menu = None;
        self.code_context_menu = None;
        self.focused_pane = EditorPaneFocus::Primary;
    }

    pub fn palette_mode(&self) -> PaletteMode {
        let q = self.quick_open_query.trim_start();
        if q.starts_with('>') {
            PaletteMode::Commands
        } else if q.starts_with('@') {
            PaletteMode::Symbols
        } else if q.starts_with(':') {
            PaletteMode::GotoLine
        } else {
            PaletteMode::Files
        }
    }

    pub fn palette_stripped_query(&self) -> &str {
        let q = self.quick_open_query.trim_start();
        q.strip_prefix(['>', '@', ':']).unwrap_or(q).trim()
    }

    pub fn diagnostic_counts(&self) -> (usize, usize) {
        let mut errors = 0usize;
        let mut warnings = 0usize;
        for items in self.diagnostics.values() {
            for d in items {
                match d.severity {
                    qa_lsp::LspSeverity::Error => errors += 1,
                    qa_lsp::LspSeverity::Warning => warnings += 1,
                    _ => {}
                }
            }
        }
        (errors, warnings)
    }

    pub fn diagnostics_for_file(&self, path: &str) -> &[qa_lsp::LspDiagnostic] {
        self.diagnostics
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Best parent folder target for "New File" / "New Folder" based on current selection.
    pub fn target_parent_dir(&self) -> String {
        let Some(sel) = self.selected_tree_path.as_deref() else {
            return String::new();
        };
        if self.selected_tree_is_dir {
            sel.to_owned()
        } else {
            sel.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_owned())
        }
    }

    pub fn search_query(&self) -> qa_editor_core::SearchQuery {
        qa_editor_core::SearchQuery {
            needle: self.find_query.clone(),
            case_sensitive: self.find_case_sensitive,
            whole_word: self.find_whole_word,
            use_regex: self.find_regex,
        }
    }

    pub fn recompute_find_matches_for_doc(&mut self, doc: &qa_editor_core::CodeDocument) {
        self.find_matches.clear();
        self.find_error = None;
        if self.find_query.is_empty() {
            self.find_current = 0;
            return;
        }
        match doc.find_all(&self.search_query()) {
            Ok(matches) => {
                self.find_matches = matches;
                if self.find_matches.is_empty() {
                    self.find_current = 0;
                } else if self.find_current >= self.find_matches.len() {
                    self.find_current = 0;
                }
            }
            Err(err) => {
                self.find_error = Some(err);
                self.find_current = 0;
            }
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum EditorMessage {
    // Explorer tree
    RefreshTree,
    ToggleDir(String),
    DirLoaded {
        workspace: String,
        rel_dir: String,
        entries: Vec<WorkspaceDirEntry>,
    },
    GitStatusLoaded {
        workspace: String,
        status: HashMap<String, char>,
    },
    CollapseAllDirs,
    SelectTreeEntry {
        path: String,
        is_dir: bool,
    },
    RevealPathInTree(String),
    ToggleRightExplorer,
    SetSidebarTab(EditorSidebarTab),
    TreeFilterChanged(String),
    TreeFilterLoaded {
        workspace: String,
        query: String,
        hits: Vec<String>,
    },

    // File / folder CRUD
    StartNewFile(String),
    StartNewFolder(String),
    StartRename(String),
    InlineFsDraftChanged(String),
    CancelInlineFs,
    CommitInlineFs,
    RequestDeleteEntry(String, bool),
    RevealInSystemExplorer(String),
    SystemExplorerOpened(Result<(), String>),

    // Global Search & Replace (Ctrl+Shift+F / Ctrl+Shift+H)
    GlobalQueryChanged(String),
    GlobalReplaceQueryChanged(String),
    ToggleGlobalReplaceOpen,
    ToggleGlobalCase,
    ToggleGlobalWholeWord,
    ToggleGlobalRegex,
    GlobalIncludeChanged(String),
    GlobalExcludeChanged(String),
    RunGlobalSearch,
    GlobalSearchLoaded {
        workspace: String,
        query: String,
        groups: Vec<WorkspaceSearchGroup>,
        error: Option<String>,
    },
    GlobalReplaceInFile(String),
    GlobalReplaceAll,
    GlobalReplaceDone {
        workspace: String,
        files: usize,
        count: usize,
        error: Option<String>,
    },
    ToggleOpenEditorsSection,
    ToggleOutlineSection,
    OpenGitDiffTab {
        path: String,
        staged: bool,
    },
    GitDiffTabLoaded {
        path: String,
        staged: bool,
        diff_text: String,
    },

    // Quick Open & Command Palette (Ctrl+P / Ctrl+Shift+P / Ctrl+Shift+O / Ctrl+G)
    OpenQuickOpen,
    OpenCommandPalette,
    OpenSymbolPalette,
    CloseQuickOpen,
    QuickOpenQueryChanged(String),
    QuickOpenLoaded {
        workspace: String,
        query: String,
        results: Vec<String>,
    },
    QuickOpenStep(i32),
    QuickOpenConfirm(Option<String>),
    RunPaletteCommand(String),

    // In-file Find & Replace (Ctrl+F / Ctrl+H)
    OpenFind { with_replace: bool },
    CloseFind,
    FindQueryChanged(String),
    ReplaceQueryChanged(String),
    ToggleFindCase,
    ToggleFindWholeWord,
    ToggleFindRegex,
    FindStep(i32),
    ReplaceCurrent,
    ReplaceAll,

    // Go to Line (Ctrl+G)
    OpenGotoLine,
    CloseGotoLine,
    GotoLineDraftChanged(String),
    GotoLineConfirm,

    // Editor ergonomics & AI bridge
    Undo,
    Redo,
    InsertTabIndent,
    InsertNewlineIndent,
    StepFontSize(i32),
    ToggleWordWrap,
    CloseOtherTabs(usize),
    CloseTabsToRight(usize),
    CloseSavedTabs,
    CloseAllTabs,
    ReopenClosedTab,
    PinTab(usize),
    OpenTabContextMenu(usize),
    CloseTabContextMenu,
    ToggleLeftSidebar,
    ToggleRightAiPanel,
    ToggleAutoSave,
    FocusEditorPane(EditorPaneFocus),
    ReloadTabFromDisk(iced::widget::Id),
    DismissDiskConflict(iced::widget::Id),
    ExternalFilePolled {
        tab_id: iced::widget::Id,
        disk_text: String,
        fingerprint: (u64, u64),
    },
    GitBranchLoaded {
        workspace: String,
        branch: Option<String>,
    },
    GitLineMarksLoaded {
        workspace: String,
        path: String,
        marks: Vec<(usize, u8)>,
    },
    AskAiAboutActiveFile,
    AskAiAboutSelection,
    ToggleActiveFileContext,
    OpenTreeContextMenu { path: String, is_dir: bool },
    CloseTreeContextMenu,
    OpenFileToSide(String),
    AddFileToAiChat(String),
    CopyTreePath { path: String, relative: bool },

    // Custom CodeEditor engine actions (both primary and split panes)
    CodeAction {
        pane: EditorPaneFocus,
        action: qa_editor_core::CodeEditorAction,
    },
    CloseCodeContextMenu,
    CycleIndentSpec,
    ToggleLineEnding,
    FoldAll,
    UnfoldAll,

    // Integrated local PTY terminal & Output channel (Ctrl+`)
    TerminalSpawn,
    TerminalSelect(u64),
    TerminalClose(u64),
    TerminalInput(u64, Vec<u8>),
    TerminalResize(u64, u16, u16),
    TerminalScroll(u64, i32),
    TerminalClear(u64),
    TerminalFocus(bool),
    TerminalPoll,
    ToggleBottomPanelTall,

    // Cursor Editor mode, Split view & Advanced line editing
    EnterEditorMode,
    ToggleSplitView,
    SelectSplitTab(usize),
    ToggleBottomPanel(Option<EditorBottomTab>),
    JumpToLocation { path: String, line: usize },
    ToggleLineComment,
    MoveLine(i32),
    DuplicateLine,
    DeleteLine,

    // LSP semantic engine
    LspPollEvents,
    LspSyncActive,
    LspRestart,
    LspHoverAtCursor,
    LspHoverLoaded(Result<Option<qa_lsp::LspHover>, String>),
    DismissHover,
    LspGotoDefinition,
    LspDefinitionLoaded(Result<Vec<qa_lsp::LspLocation>, String>),
    LspFindReferences,
    LspReferencesLoaded {
        symbol: String,
        result: Result<Vec<qa_lsp::LspLocation>, String>,
    },
    LspTriggerCompletion,
    LspCompletionLoaded(Result<Vec<qa_lsp::LspCompletionItem>, String>),
    LspCompletionStep(i32),
    LspApplyCompletion(Option<usize>),
    DismissCompletion,
    LspFormatDocument,
    LspFormatLoaded {
        tab_id: iced::widget::Id,
        result: Result<Vec<qa_lsp::LspTextEdit>, String>,
    },
    AskAiFixDiagnostic(qa_lsp::LspDiagnostic),
}

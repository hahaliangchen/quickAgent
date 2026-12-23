//! Zed / VSCode-style code editor & multi-level workspace explorer views.

mod chrome;
mod code_menu;
pub mod command_palette;
mod explorer;
mod explorer_menu;
mod lsp_panels;
mod scm_panel;
mod search_panel;
mod tab_menu;

pub use chrome::{
    view_breadcrumbs, view_disk_conflict_banner, view_find_replace_bar, view_goto_line_bar,
    view_status_bar, view_unavailable_preview,
};
pub use code_menu::view_code_context_menu;
pub use command_palette::view_command_palette_overlay as view_quick_open_overlay;
pub use explorer::view_explorer_panel;
pub use explorer_menu::view_tree_context_menu;
pub use lsp_panels::{
    view_editor_bottom_panel, view_lsp_completion_card, view_lsp_hover_card,
    view_split_secondary_pane,
};
pub use tab_menu::view_tab_context_menu;

/// Shared CodeEditor pane builder used identically by both the Primary editor and Secondary split pane.
/// Centralizes LSP diagnostic span mapping, in-editor find highlights, and live Git gutter marks.
pub fn view_code_editor_pane<'a>(
    tab: &'a crate::state::OpenPreviewTab,
    pane: crate::state::EditorPaneFocus,
    app: &'a crate::state::AppRuntime,
    p: crate::theme::Palette,
    editable: bool,
) -> iced::Element<'a, crate::state::Message> {
    use crate::code_editor::{CodeEditor, EditorDiagSpan, GitLineKind};
    use crate::state::{EditorMessage, EditorPaneFocus, Message};

    let diags: Vec<EditorDiagSpan> = app
        .editor
        .diagnostics_for_file(&tab.path)
        .iter()
        .map(|d| EditorDiagSpan {
            line: d.line,
            start_col: d.col,
            end_col: if d.end_line == d.line && d.end_col > d.col {
                d.end_col
            } else {
                d.col + 1
            },
            severity: d.severity as u8,
        })
        .collect();
    let git_marks: Vec<(usize, GitLineKind)> = app
        .editor
        .git_line_marks
        .get(&tab.path)
        .map(|items| {
            items
                .iter()
                .map(|&(ln, k)| {
                    let kind = match k {
                        0 => GitLineKind::Added,
                        2 => GitLineKind::Deleted,
                        _ => GitLineKind::Modified,
                    };
                    (ln, kind)
                })
                .collect()
        })
        .unwrap_or_default();
    let focused = app.editor.focused_pane == pane;
    let find_matches = if pane == EditorPaneFocus::Primary && app.editor.find_open {
        app.editor.find_matches.as_slice()
    } else {
        &[]
    };
    CodeEditor::new(&tab.code, &tab.path, p, app.tone.is_dark(), move |action| {
        Message::Editor(EditorMessage::CodeAction { pane, action })
    })
    .font_size(app.editor.font_size)
    .editable(editable)
    .focused(focused)
    .marked_lines(tab.highlight_lines)
    .find_matches(find_matches, app.editor.find_current)
    .diagnostics_owned(diags)
    .git_marks_owned(git_marks)
    .into_element()
}

/// Concise language display name for the editor bottom status bar.
pub fn language_label(path: &str) -> &'static str {
    let ext = path
        .rsplit('.')
        .next()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" => "Rust",
        "ts" => "TypeScript",
        "tsx" => "TSX",
        "js" | "mjs" | "cjs" => "JavaScript",
        "jsx" => "JSX",
        "py" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" => "Kotlin",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" => "C++",
        "cs" => "C#",
        "json" | "jsonc" => "JSON",
        "toml" => "TOML",
        "yaml" | "yml" => "YAML",
        "md" | "markdown" | "mdx" => "Markdown",
        "html" | "htm" => "HTML",
        "css" | "scss" | "less" => "CSS",
        "sql" => "SQL",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" => "PowerShell",
        "xml" | "svg" => "XML",
        "dockerfile" => "Dockerfile",
        _ => {
            let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
            if base.eq_ignore_ascii_case("dockerfile") {
                "Dockerfile"
            } else if base.eq_ignore_ascii_case("makefile") {
                "Makefile"
            } else {
                "纯文本"
            }
        }
    }
}

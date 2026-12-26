//! Read-only snapshots of the current workbench, shared by the side composer and its context chip.

use super::{
    ActiveDock, AppRuntime, DailyReportTab, DbSelection, DbStudioState, DbTabKind, DbTarget,
    ExcelStudioState, MarkdownStudioState, MarkdownViewMode, PdfStudioState, PptStudioState,
    StudioContextTag, WordStudioState,
};
use crate::kernel::{strip_verbatim_prefix, workspace_basename};
use excel_editor_engine::model::Coord;
use rust_docx::ast::Block;

#[cfg(test)]
mod tests;

const MAX_PROMPT: usize = 450;

// Treat doc excerpts and object names as display text, not markup in the context envelope.
fn excerpt(value: &str, max: usize) -> String {
    let mut chars = value.trim().chars().map(|c| match c {
        '<' => '＜',
        '>' => '＞',
        c if c.is_control() || c.is_whitespace() => ' ',
        c => c,
    });
    let mut out: String = chars.by_ref().take(max).collect();
    if max > 0 && chars.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

fn add(prompt: &mut String, label: &str, value: &str, max: usize) {
    let value = value.trim();
    let available = MAX_PROMPT.saturating_sub(prompt.chars().count() + label.chars().count() + 1);
    if !value.is_empty() && available > 0 {
        prompt.push('\n');
        prompt.push_str(label);
        prompt.push_str(&excerpt(value, available.min(max)));
    }
}

fn tag(id: String, badge: &str, detail: &str, prompt_text: String) -> StudioContextTag {
    StudioContextTag {
        id,
        badge: badge.into(),
        detail: excerpt(detail, 160),
        prompt_text,
    }
}

fn object_id(kind: &str, parts: &[&str]) -> String {
    let mut id = kind.to_owned();
    for part in parts {
        id.push(':');
        id.push_str(&part.replace('%', "%25").replace(':', "%3A"));
    }
    id
}

fn file_path(path: Option<&str>) -> String {
    path.map(|p| strip_verbatim_prefix(p).replace('\\', "/"))
        .unwrap_or_default()
}

fn file_name(path: &str, fallback: &str) -> String {
    if path.is_empty() {
        fallback.to_owned()
    } else {
        workspace_basename(path)
    }
}

fn qualified(schema: &str, table: &str) -> String {
    if schema.is_empty() {
        table.to_owned()
    } else {
        format!("{schema}.{table}")
    }
}

fn db_context(db: &DbStudioState) -> StudioContextTag {
    let tab = db.tab();
    // Tabs retain their own connection even if the navigation tree selects another one.
    let target = tab.map_or(db.target.as_ref(), |tab| tab.target.as_ref());
    let Some(target) = target else {
        return tag(
            "db:none".into(),
            "数据库",
            "未选择连接",
            "当前处于数据库工作台，尚未选择连接。不要猜测库表。".into(),
        );
    };
    let schema = tab
        .map(|t| t.schema.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| (db.target.as_ref() == Some(target)).then_some(db.selected_schema.as_str()))
        .unwrap_or_default();
    let table = tab.map_or("", |t| t.table.as_str());
    let (kind, badge, view) = match tab.map(|t| t.kind) {
        Some(DbTabKind::Table) => ("table", "数据库", "数据表"),
        Some(DbTabKind::Structure) => ("structure", "数据库", "表结构"),
        Some(DbTabKind::Sql) => ("sql", "SQL", "SQL 编辑器"),
        Some(DbTabKind::Ai) => ("ai", "SQL", "AI 查询结果"),
        Some(DbTabKind::Diagnosis) => ("diagnosis", "诊治图", "库-码体检与脏数据诊治图"),
        None => ("connection", "数据库", "连接浏览"),
    };
    let mut prompt = format!(
        "当前数据库视图：{view}。请使用 db 工具按连接和库表只读核查，敏感字段脱敏。自动上下文不包含行值。"
    );
    let (source, connection_name) = match target {
        DbTarget::Saved(id) => {
            let conn = db.connections.iter().find(|c| c.id == *id);
            add(&mut prompt, "connection_id=", id, 128);
            if let Some(conn) = conn {
                let driver = match conn.driver.to_ascii_lowercase().as_str() {
                    "mysql" | "mariadb" => "MySQL",
                    "postgres" | "postgresql" => "PostgreSQL",
                    "sqlite" => "SQLite",
                    _ => "未知",
                };
                let other = format!(
                    "{driver} · {} · read_only={}",
                    excerpt(&conn.env.to_uppercase(), 12),
                    conn.read_only
                );
                add(&mut prompt, "驱动/环境：", &other, 57);
                add(&mut prompt, "连接名：", &conn.name, 40);
                if conn.database != schema {
                    add(&mut prompt, "database=", &conn.database, 40);
                }
            }
            (
                id.clone(),
                conn.map_or(id.as_str(), |c| c.name.as_str()).to_owned(),
            )
        }
        DbTarget::File(path) => {
            let path = file_path(Some(path));
            add(&mut prompt, "sqlite_path=", &path, 135);
            add(
                &mut prompt,
                "驱动：",
                "SQLite（本地文件，仅做只读核查）",
                32,
            );
            (format!("sqlite:{path}"), file_name(&path, "SQLite"))
        }
    };
    add(&mut prompt, "schema=", schema, 65);
    add(&mut prompt, "table=", table, 65);
    let mut object = String::new();
    let detail = if let Some(tab) = tab {
        let grid = &tab.grid;
        let query_tab = matches!(tab.kind, DbTabKind::Sql | DbTabKind::Ai);
        if query_tab {
            // Two editors on the same connection are distinct objects; typing does not change the ID.
            object = tab.id.to_string();
            let sql = tab.sql.text();
            let preview = sql_preview(if sql.trim().is_empty() {
                &tab.executed_sql
            } else {
                &sql
            });
            add(&mut prompt, "SQL（脱敏结构）：", &preview, 130);
        }
        if !matches!(tab.kind, DbTabKind::Structure) {
            let page = (grid.offset / grid.limit.max(1)).saturating_add(1);
            let mut position = format!("第{page}页 offset={} limit={}", grid.offset, grid.limit);
            if let Some(selection) = grid.selection {
                let range = match selection {
                    DbSelection::Cell(r, c) => format!(
                        "R{}C{}",
                        grid.offset.saturating_add(r).saturating_add(1),
                        c.saturating_add(1)
                    ),
                    DbSelection::Row(r) => {
                        format!("R{}", grid.offset.saturating_add(r).saturating_add(1))
                    }
                    DbSelection::Column(c) => format!("C{}", c.saturating_add(1)),
                };
                position.push_str(&format!(" · 选中 {range}"));
            }
            add(&mut prompt, "定位：", &position, 75);
            if !query_tab && let Some(filter) = &grid.applied_filter {
                // Never serialize filter.value (even on a column not named password).
                let op = match filter.op.as_str() {
                    "=" | "!=" | "<>" | ">" | "<" | ">=" | "<=" | "LIKE" | "IS NULL"
                    | "IS NOT NULL" => filter.op.as_str(),
                    _ => "",
                };
                add(
                    &mut prompt,
                    "筛选：",
                    &format!("{} {op}（值隐藏）", excerpt(&filter.column, 30)),
                    46,
                );
            }
            if !query_tab
                && let Some((index, ascending)) = grid.sort
                && let Some(column) = grid.columns.get(index)
            {
                let order = if ascending { "ASC" } else { "DESC" };
                add(
                    &mut prompt,
                    "排序：",
                    &format!("{} {order}", excerpt(&column.name, 28)),
                    34,
                );
            }
        }
        // SQL result labels can contain literal values from expressions.
        let columns = if query_tab {
            &[]
        } else if grid.columns.is_empty() {
            tab.structure
                .as_ref()
                .map_or(&[][..], |s| s.columns.as_slice())
        } else {
            grid.columns.as_slice()
        };
        let names = columns
            .iter()
            .take(30)
            .map(|c| excerpt(&c.name, 24))
            .collect::<Vec<_>>()
            .join(", ");
        add(&mut prompt, "列：", &names, MAX_PROMPT);
        if table.is_empty() {
            tab.title.clone()
        } else {
            qualified(schema, table)
        }
    } else if schema.is_empty() {
        connection_name
    } else {
        schema.to_owned()
    };
    tag(
        object_id("db", &[&source, schema, table, kind, &object]),
        badge,
        &detail,
        prompt,
    )
}

// Only fixed keywords and punctuation are emitted; never return an arbitrary SQL token.
fn sql_preview(sql: &str) -> String {
    const WORDS: &[&str] = &[
        "SELECT", "FROM", "WHERE", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "ON", "AS",
        "AND", "OR", "NOT", "IS", "NULL", "DISTINCT", "ORDER", "BY", "GROUP", "HAVING", "ASC",
        "DESC", "LIMIT", "OFFSET", "WITH", "UNION", "ALL", "EXPLAIN", "SHOW", "DESCRIBE", "IN",
        "LIKE", "BETWEEN", "COUNT", "SUM", "AVG", "MIN", "MAX", "INSERT", "INTO", "VALUES",
        "UPDATE", "SET", "DELETE", "CREATE", "ALTER", "DROP", "TABLE", "CALL",
    ];
    let mut tokens = Vec::new();
    let mut rest = sql;
    while !rest.is_empty() && tokens.len() < 45 {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            break;
        };
        if rest.starts_with("--") || first == '#' {
            rest = rest.split_once('\n').map_or("", |(_, next)| next);
        } else if rest.starts_with("/*") || first == '$' {
            // Comment nesting and dollar quoting differ between dialects; omit the remainder.
            tokens.push("…".to_owned());
            break;
        } else if matches!(first, '\'' | '"' | '`' | '[') {
            let end = if first == '[' { ']' } else { first };
            let mut chars = rest[first.len_utf8()..].char_indices().peekable();
            let mut next = "";
            while let Some((index, ch)) = chars.next() {
                if ch == '\\' {
                    chars.next();
                } else if ch == end {
                    if chars.peek().is_some_and(|(_, c)| *c == end) {
                        chars.next();
                    } else {
                        next = &rest[first.len_utf8() + index + end.len_utf8()..];
                        break;
                    }
                }
            }
            tokens.push("?".to_owned());
            rest = next;
        } else if first.is_alphanumeric() || first == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let key = WORDS
                .iter()
                .find(|k| k.eq_ignore_ascii_case(word))
                .copied()
                .unwrap_or("?");
            tokens.push(key.to_owned());
            rest = &rest[end..];
        } else {
            tokens.push(if "*.,=<>+-/();".contains(first) {
                first.to_string()
            } else {
                "?".to_owned()
            });
            rest = &rest[first.len_utf8()..];
        }
    }
    excerpt(&tokens.join(" "), 400)
}

fn excel_context(excel: &ExcelStudioState) -> StudioContextTag {
    let path = file_path(excel.file_path.as_deref());
    let name = file_name(&path, &excel.title);
    let sheet = excel.current_sheet();
    let sheet_name = sheet.map_or("未选择工作表", |s| s.name.as_str());
    let mut prompt = "当前处于 Excel 工作台。".to_owned();
    add(
        &mut prompt,
        "文件：",
        if path.is_empty() { &name } else { &path },
        120,
    );
    add(&mut prompt, "当前工作表：", sheet_name, 55);
    if let Some(sheet) = sheet {
        let (rows, cols) = sheet
            .cells
            .keys()
            .filter_map(|key| Coord::parse(key).ok())
            .fold((0, 0), |(r, c), coord| (r.max(coord.row), c.max(coord.col)));
        add(
            &mut prompt,
            "有效区域与选区：",
            &format!(
                "{rows} 行 × {cols} 列 · 选区 {}{}",
                excel.selection_a1(),
                if sheet.frozen { "（已冻结首行）" } else { "" }
            ),
            65,
        );
        let (cnt, sum, avg, _, _) = excel.selection_stats();
        if excel.selection_range().size() > 1
            && let (Some(s), Some(a)) = (sum, avg)
        {
            add(
                &mut prompt,
                "选区统计：",
                &format!("计数 {cnt} · 求和 {s:.2} · 均值 {a:.2}"),
                65,
            );
        }
        let value_label = if excel.formula_input.starts_with('=') {
            "当前公式："
        } else {
            "公式栏："
        };
        add(&mut prompt, value_label, &excel.formula_input, 65);
        let sheets = excel
            .workbook
            .sheets
            .iter()
            .take(30)
            .map(|s| excerpt(&s.name, 24))
            .collect::<Vec<_>>()
            .join(", ");
        add(
            &mut prompt,
            "工作表列表：",
            &format!("共 {} 张 · {sheets}", excel.workbook.sheets.len()),
            92,
        );
        let headers = (1..=cols.min(20))
            .filter_map(|col| {
                let cell = sheet.cells.get(&Coord { row: 1, col }.a1())?;
                (!cell.display.trim().is_empty()).then(|| excerpt(&cell.display, 18))
            })
            .collect::<Vec<_>>()
            .join(", ");
        add(&mut prompt, "首行表头：", &headers, MAX_PROMPT);
    }
    let detail = format!("{} · {}", excerpt(&name, 76), excerpt(sheet_name, 60));
    tag(
        object_id(
            "excel",
            &[if path.is_empty() { &name } else { &path }, sheet_name],
        ),
        "Excel",
        &detail,
        prompt,
    )
}

fn word_context(word: &WordStudioState) -> StudioContextTag {
    let path = file_path(word.file_path.as_deref());
    let title = word.document.title.as_str();
    let name = file_name(
        &path,
        if title.trim().is_empty() {
            "未命名文档"
        } else {
            title
        },
    );
    let paragraphs = word
        .document
        .blocks
        .iter()
        .filter(|b| matches!(b, Block::Paragraph { .. } | Block::Heading { .. }))
        .count();
    let mut prompt = "当前处于 Word 工作台。".to_owned();
    add(
        &mut prompt,
        "文件：",
        if path.is_empty() { &name } else { &path },
        115,
    );
    add(&mut prompt, "标题：", title, 40);
    add(
        &mut prompt,
        "统计：",
        &format!("{} 字 · {paragraphs} 段", word.word_count()),
        40,
    );
    if let Some(heading) = word
        .outline
        .iter()
        .rev()
        .find(|h| h.block_index <= word.paper.caret.block)
    {
        add(&mut prompt, "光标所在章节：", &heading.title, 55);
    }
    let active_idx = word.selected_block.unwrap_or(word.paper.caret.block);
    if let Some(blk) = word.document.blocks.get(active_idx) {
        let kind_label = match blk {
            Block::Heading { level, .. } => format!("标题 H{level}"),
            Block::Paragraph { .. } => "段落".to_owned(),
            Block::ListItem { ordered: true, .. } => "编号列表".to_owned(),
            Block::ListItem { ordered: false, .. } => "无序列表".to_owned(),
            Block::Table { .. } => {
                if let Some((r, c)) = word.selected_cell {
                    format!("表格（选中单元格 row={r}, col={c}）")
                } else {
                    "表格".to_owned()
                }
            }
            Block::Image { width_px, .. } => format!("图片（宽 {:.0}px）", width_px),
            Block::PageBreak { .. } => "分页符".to_owned(),
        };
        add(
            &mut prompt,
            "当前光标块 ID：",
            &format!("{}（{}）", blk.id(), kind_label),
            90,
        );
    }
    let sel_range = word.paper.range();
    if sel_range.start.block < sel_range.end.block {
        let ids: Vec<&str> = (sel_range.start.block..=sel_range.end.block)
            .filter_map(|i| word.document.blocks.get(i).map(|b| b.id()))
            .take(12)
            .collect();
        if !ids.is_empty() {
            add(&mut prompt, "选区覆盖块 ID：", &ids.join(", "), 120);
        }
    }
    add(
        &mut prompt,
        "选中文本（摘录）：",
        &word_selection(word),
        300,
    );
    tag(
        object_id("word", &[if path.is_empty() { &name } else { &path }]),
        "Word",
        &name,
        prompt,
    )
}

fn word_selection(word: &WordStudioState) -> String {
    let range = word.paper.range();
    if range.is_empty() {
        return String::new();
    }
    let Some(blocks) = word
        .document
        .blocks
        .get(range.start.block..=range.end.block)
    else {
        return String::new();
    };
    // Limit extraction itself so a whole-document selection isn't copied on every redraw.
    let mut out = String::new();
    let mut remaining = 301;
    for (index, block) in blocks.iter().enumerate() {
        let Some(runs) = block.runs() else {
            continue;
        };
        let block_idx = range.start.block + index;
        let selected = super::block_range(range.clone(), block_idx, super::text_bytes(block));
        if !out.is_empty() {
            out.push('\n');
            remaining -= 1;
        }
        let mut start = 0usize;
        for run in runs {
            let end = start + run.text.len();
            if start < selected.end && end > selected.start {
                let from = selected.start.saturating_sub(start);
                let to = selected.end.min(end) - start;
                if let Some(text) = run.text.get(from..to) {
                    for ch in text.chars().take(remaining) {
                        out.push(ch);
                        remaining -= 1;
                    }
                    if remaining == 0 {
                        return out;
                    }
                }
            }
            start = end;
        }
        if remaining == 0 {
            break;
        }
    }
    out
}

fn pdf_context(pdf: &PdfStudioState) -> StudioContextTag {
    let path = file_path(pdf.file_path.as_deref());
    let name = file_name(&path, &pdf.title);
    let page = pdf.current_page_data();
    let position = if page.is_some() {
        format!("第 {}/{} 页", pdf.current_page, pdf.pages.len())
    } else {
        "未载入页面".into()
    };
    let view_mode = if pdf.continuous_view {
        "连续滚动"
    } else {
        "单页"
    };
    let mut prompt = "当前处于 PDF 工作台（支持 pdf__* 工具实时操控：阅读、检索、批注/箭头/高亮、斜向水印、页码、元数据、旋转/重排/拆分/合并及视图定位）。".to_owned();
    add(
        &mut prompt,
        "文件：",
        if path.is_empty() { &name } else { &path },
        135,
    );
    let page_meta = if let Some(pg) = page {
        format!(
            "{position} · {:.0}x{:.0}pt · 旋转 {}° · {}模式 · {}%缩放",
            pg.width_pt, pg.height_pt, pg.rotation, view_mode, pdf.zoom_pct
        )
    } else {
        format!("{position} · {view_mode}模式")
    };
    add(&mut prompt, "页面：", &page_meta, 85);
    if !pdf.notes.is_empty() {
        add(
            &mut prompt,
            "阅读笔记：",
            &format!("{} 条", pdf.notes.len()),
            24,
        );
    }
    if !pdf.search_query.trim().is_empty() {
        add(
            &mut prompt,
            "检索词：",
            &format!("{}（{} 处命中）", pdf.search_query.trim(), pdf.search_hits.len()),
            65,
        );
    }
    if let Some(page) = page {
        add(&mut prompt, "当前页文本（摘录）：", &page.text, 360);
    }
    tag(
        object_id("pdf", &[if path.is_empty() { &name } else { &path }]),
        "PDF",
        &format!("{} · {position}", excerpt(&name, 100)),
        prompt,
    )
}

fn ppt_context(ppt: &PptStudioState) -> StudioContextTag {
    let path = file_path(ppt.current_path.as_deref());
    let name = file_name(&path, "未命名演示文稿");
    let slide = ppt.active_slide();
    let position = if slide.is_some() {
        format!("第 {}/{} 页", ppt.current_slide + 1, ppt.deck.slides.len())
    } else {
        "未载入幻灯片".into()
    };
    let mut prompt = "当前处于 PPT 工作台（支持 ppt.* 工具实时操控：优先用 ppt.compose_svg 以 1280x720 SVG 设计语言直接生成/重排原生可编辑幻灯片，也支持局部编辑元素、表格、插图、主题、查找替换与画布定位）。".to_owned();
    add(
        &mut prompt,
        "文件：",
        if path.is_empty() { &name } else { &path },
        104,
    );
    add(
        &mut prompt,
        "幻灯片：",
        &format!(
            "{position} · {} 个元素",
            slide.map_or(0, |s| s.shapes.len())
        ),
        48,
    );
    if let Some(slide) = slide {
        add(&mut prompt, "当前页标题：", slide.title(), 48);
        if let Some((idx, shape)) = ppt.selected_shape.and_then(|i| Some((i, slide.shapes.get(i)?))) {
            add(
                &mut prompt,
                "选中元素：",
                &format!(
                    "#{idx} {} ({})",
                    shape.name,
                    shape.visual.kind_name()
                ),
                48,
            );
            add(
                &mut prompt,
                "元素文本（摘录）：",
                &shape.text,
                if slide.notes.trim().is_empty() {
                    180
                } else {
                    120
                },
            );
        }
        add(&mut prompt, "演讲者备注（摘录）：", &slide.notes, 140);
    }
    tag(
        object_id("ppt", &[if path.is_empty() { &name } else { &path }]),
        "PPT",
        &format!("{} · {position}", excerpt(&name, 100)),
        prompt,
    )
}

fn design_context(design: &super::DesignStudioState) -> StudioContextTag {
    let path = file_path(design.current_path.as_deref());
    let name = file_name(&path, &design.doc.artboard.name);
    let art = &design.doc.artboard;
    let mut prompt = "当前处于矢量绘图与 UI 设计工作台（支持 design.* 实时操控矢量 SVG、位图画笔、纯 Rust PS 精修与局部 AI 创成式填充，含裁切/抠层/消除/液化/曲线HSL/频率分离磨皮/透视/景深/调色）。".to_owned();
    add(
        &mut prompt,
        "文件：",
        if path.is_empty() { &name } else { &path },
        104,
    );
    add(
        &mut prompt,
        "画板：",
        &format!(
            "{} ({:.0}×{:.0}) · 共 {} 图层 · 当前工具 {}",
            art.name,
            art.width,
            art.height,
            design.doc.layers.len(),
            design.tool.label()
        ),
        96,
    );
    if let Some(node) = design.selected_node() {
        let [x, y, w, h] = node.bounds();
        let kind_label = match &node.kind {
            rust_design::NodeKind::Rect { .. } => "矩形",
            rust_design::NodeKind::Ellipse { .. } => "椭圆",
            rust_design::NodeKind::Line { .. } => "直线",
            rust_design::NodeKind::Path { .. } => "贝塞尔路径",
            rust_design::NodeKind::Text { .. } => "文本",
            rust_design::NodeKind::Raster { .. } => "位图图层",
            rust_design::NodeKind::Image { .. } => "照片图层",
        };
        add(
            &mut prompt,
            "选中图层：",
            &format!(
                "{}（id={}，{}，位置 {:.0},{:.0} 尺寸 {:.0}×{:.0}）",
                node.name,
                node.id,
                kind_label,
                x,
                y,
                w,
                h
            ),
            128,
        );
        if let rust_design::NodeKind::Path { points, closed, .. } = &node.kind {
            let mut summary = String::new();
            if let Some((_, aidx)) = design
                .selected_anchor
                .as_ref()
                .filter(|(aid, _)| aid == &node.id)
            {
                summary.push_str(&format!("当前选中锚点 #{aidx} · "));
            }
            summary.push_str(if *closed { "闭合" } else { "开放" });
            summary.push_str(&format!("共{}点：", points.len()));
            for (i, pt) in points.iter().take(12).enumerate() {
                if i > 0 {
                    summary.push_str(" | ");
                }
                summary.push_str(&format!("#{i}({:.0},{:.0})", pt.anchor[0], pt.anchor[1]));
                if let Some(hi) = pt.handle_in {
                    summary.push_str(&format!(" in({:.0},{:.0})", hi[0], hi[1]));
                }
                if let Some(ho) = pt.handle_out {
                    summary.push_str(&format!(" out({:.0},{:.0})", ho[0], ho[1]));
                }
            }
            add(&mut prompt, "贝塞尔锚点：", &summary, 280);
        }
    }
    if design.coach.active {
        add(
            &mut prompt,
            "私教模式：",
            &format!(
                "阶段={} · {} · {}",
                design.coach.phase, design.coach.step_title, design.coach.instruction
            ),
            140,
        );
    }
    if !design.svg_source_draft.is_empty() {
        add(&mut prompt, "SVG 源码摘录：", &design.svg_source_draft, 260);
    }
    tag(
        object_id("design", &[if path.is_empty() { &name } else { &path }]),
        "绘图",
        &format!(
            "{} · {:.0}×{:.0} ({} 图层)",
            excerpt(&name, 64),
            art.width,
            art.height,
            design.doc.layers.len()
        ),
        prompt,
    )
}

fn markdown_context(md: &MarkdownStudioState) -> StudioContextTag {
    let path = file_path(md.file_path.as_deref());
    let name = file_name(&path, &md.doc_title);
    let mode = match md.view_mode {
        MarkdownViewMode::Edit => "编辑",
        MarkdownViewMode::Split => "分屏",
        MarkdownViewMode::Preview => "预览",
    };
    let mut prompt = "当前处于 Markdown 工作台。".to_owned();
    add(
        &mut prompt,
        "文件：",
        if path.is_empty() { &name } else { &path },
        135,
    );
    add(
        &mut prompt,
        "视图：",
        &format!("{mode} · {} 行", md.raw_text.lines().count()),
        35,
    );
    let outline = md
        .headings
        .iter()
        .take(8)
        .map(|h| format!("H{} {}", h.level, excerpt(&h.title, 30)))
        .collect::<Vec<_>>()
        .join(" / ");
    add(&mut prompt, "标题大纲：", &outline, MAX_PROMPT);
    tag(
        object_id("markdown", &[if path.is_empty() { &name } else { &path }]),
        "Markdown",
        &name,
        prompt,
    )
}

pub(super) fn derive_active_studio_context(app: &AppRuntime) -> Option<StudioContextTag> {
    let ctx = match app.active_dock {
        ActiveDock::Git => {
            let ws_name = workspace_basename(&app.active_workspace());
            let branch = app
                .git
                .snapshot
                .as_ref()
                .map(|s| s.branch.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("HEAD");
            let changed = app
                .git
                .snapshot
                .as_ref()
                .map(|s| s.status.len())
                .unwrap_or(0);
            let active_file = app.git.active_file_path.trim();
            let detail = if !active_file.is_empty() {
                format!("{branch} · {active_file}")
            } else {
                format!("{ws_name} ({branch} · {changed} 改动)")
            };
            StudioContextTag {
                id: format!("git:{ws_name}:{branch}:{active_file}:{changed}"),
                badge: "Git 工作台".into(),
                detail,
                prompt_text: format!(
                    "当前处于 Git 工作台，仓库：{ws_name}，分支：{branch}，未提交改动：{changed} 项{}",
                    if active_file.is_empty() {
                        String::new()
                    } else {
                        format!("，当前选中文件：{active_file}")
                    }
                ),
            }
        }
        ActiveDock::Ssh => {
            let srv = app
                .ssh
                .selected_id
                .as_deref()
                .and_then(|id| app.ssh.servers.iter().find(|s| s.id == id));
            let (id, detail, prompt_text) = if let Some(s) = srv {
                (
                    format!("ssh:{}:{}", s.id, app.ssh.sftp_dir),
                    format!("{} ({})", s.name, s.host),
                    format!(
                        "当前处于 SSH 运维页，选中服务器：{} ({}@{}:{})，当前 SFTP 目录：{}",
                        s.name, s.username, s.host, s.port, app.ssh.sftp_dir
                    ),
                )
            } else {
                (
                    format!("ssh:list:{}", app.ssh.servers.len()),
                    format!("{} 台服务器", app.ssh.servers.len()),
                    format!(
                        "当前处于 SSH 运维页，共配置 {} 台服务器。",
                        app.ssh.servers.len()
                    ),
                )
            };
            StudioContextTag {
                id,
                badge: "SSH 运维".into(),
                detail,
                prompt_text,
            }
        }
        ActiveDock::Office => {
            if let Some(ext) = app.visible_external_studio_context() {
                StudioContextTag {
                    id: format!("ext:{}:{}", ext.plugin_id, ext.updated_at_ms),
                    badge: ext.badge.clone(),
                    detail: ext.detail.clone(),
                    prompt_text: ext.prompt_text.clone(),
                }
            } else {
                let ws_name = workspace_basename(&app.active_workspace());
                StudioContextTag {
                    id: format!("office:{ws_name}:{}", app.office_recents.len()),
                    badge: "Office Studio".into(),
                    detail: format!("{ws_name} · {} 份文档", app.office_recents.len()),
                    prompt_text: format!(
                        "当前处于 Office Studio，工作区：{ws_name}，最近文档数：{}。",
                        app.office_recents.len()
                    ),
                }
            }
        }
        ActiveDock::Plugins => {
            if app.active_plugin_page.as_deref() == Some("daily-report") {
                let is_guide = app.daily.tab == Some(DailyReportTab::Guide);
                let date = if app.daily.draft_date.is_empty() {
                    "今日"
                } else {
                    app.daily.draft_date.as_str()
                };
                let proj = if app.daily.draft_project.trim().is_empty() {
                    "未选项目"
                } else {
                    app.daily.draft_project.trim()
                };
                StudioContextTag {
                    id: format!(
                        "daily:{}:{}:{}:{}",
                        if is_guide { "guide" } else { "fill" },
                        date,
                        proj,
                        app.daily.draft_work.len()
                    ),
                    badge: if is_guide {
                        "日报规范".into()
                    } else {
                        "日报填报".into()
                    },
                    detail: format!("{date} · {proj}"),
                    prompt_text: format!(
                        "当前处于工作日报插件（{}），日期：{date}，项目：{proj}。\n当前草稿：\n{}",
                        if is_guide {
                            "写作规范"
                        } else {
                            "日报填报"
                        },
                        app.daily.draft_work.trim()
                    ),
                }
            } else {
                let pkg_cnt = app
                    .plugins_inventory
                    .as_ref()
                    .map(|inv| inv.packages.len())
                    .unwrap_or(0);
                StudioContextTag {
                    id: format!("plugins:{pkg_cnt}"),
                    badge: "技能与插件".into(),
                    detail: format!("{pkg_cnt} 技能包"),
                    prompt_text: format!("当前处于技能与插件管理页，已发现 {pkg_cnt} 个技能包。"),
                }
            }
        }
        ActiveDock::Database => db_context(&app.db),
        ActiveDock::Excel => excel_context(&app.excel_studio),
        ActiveDock::Word => word_context(&app.word_studio),
        ActiveDock::Pdf => pdf_context(&app.pdf_studio),
        ActiveDock::Ppt => ppt_context(&app.ppt_studio),
        ActiveDock::Markdown => markdown_context(&app.markdown_studio),
        ActiveDock::Design => design_context(&app.design_studio),
        ActiveDock::Medical => medical_context(&app.medical_studio),
        ActiveDock::Nes => nes_context(&app.nes_studio),
        ActiveDock::Studio3D => studio3d_context(&app.studio3d),
        ActiveDock::SoulsMod => soulsmod_context(&app.soulsmod_studio),
        _ => return None,
    };

    if app.code_chat.dismissed_context_id.as_deref() == Some(ctx.id.as_str()) {
        None
    } else {
        Some(ctx)
    }
}

fn soulsmod_context(st: &crate::state::SoulsModStudioState) -> StudioContextTag {
    let summary = st
        .running_summary()
        .unwrap_or_else(|| "待扫描 Mod 目录".into());
    StudioContextTag {
        id: format!("soulsmod:{}:{}", st.active_tab, summary),
        badge: "魂游 Mod 工坊".into(),
        detail: summary.clone(),
        prompt_text: format!(
            "当前处于纯 Rust 魂游 Mod AI 工坊（当前页签：{}，{}）。Mod A: `{}`，Mod B: `{}`，输出目录: `{}`。可直接调用 `soulsmod__configure_project`、`soulsmod__scan_registry`、`soulsmod__inspect_regulation`、`soulsmod__param_diff_merge`、`soulsmod__hks_audit`、`soulsmod__hks_merge_function`、`soulsmod__container_io` 与 `soulsmod__build_pack` 自动完成 regulation.bin 解析合并、5 万行 c0000.hks 内存槽位/骑马下马信号体检与 ModEngine2 出包。",
            st.active_tab, summary, st.mod_a_dir, st.mod_b_dir, st.output_dir,
        ),
    }
}

fn studio3d_context(st: &crate::state::Studio3DState) -> StudioContextTag {
    let (vis, verts, tris) = st.scene.total_stats();
    let sel = st
        .scene
        .selected_node()
        .map(|n| format!("选中 {} 个，活动物体「{}」", st.scene.selected_ids().count(), n.name))
        .unwrap_or_else(|| "未选中物体".into());
    StudioContextTag {
        id: format!("studio3d:rev{}:sel{:?}", st.edit_revision, st.scene.selected_id),
        badge: "建模工厂".into(),
        detail: format!("{} · {} 对象", st.scene.title, vis),
        prompt_text: format!(
            "当前处于纯 Rust WGPU 建模工厂，场景「{}」（着色模式：{}，可见对象 {} 个，{} 顶点 / {} 三角面，{}）。编辑前用 studio3d.get_scene 读取当前选择和版本，再用 studio3d.edit 批量修改，勿重建场景。用 studio3d.measure 量尺寸与净距，用 studio3d.capture_viewport 查看实际渲染图。用 studio3d.save_project / open_project 保存或打开工作区根目录的 .q3d 工程，不要擅自覆盖文件或丢弃修改。",
            st.scene.title,
            st.scene.shading.label(),
            vis,
            verts,
            tris,
            sel,
        ),
    }
}

fn nes_context(st: &crate::state::NesStudioState) -> StudioContextTag {
    let snap = &st.snapshot;
    if !snap.loaded {
        return StudioContextTag {
            id: "nes:empty".into(),
            badge: "复古游戏机".into(),
            detail: "未插入卡带".into(),
            prompt_text: "当前处于纯 Rust 复古游戏机（FC + GBA 双核，尚未插入卡带）。可调用 `nes__load_demo` 载入内置自制 2P 演示卡带，或 `nes__load_rom` 载入用户本地 .nes / .gba 卡带。".into(),
        };
    }
    let sys_label = if snap.system == "gba" { "GBA" } else { "FC" };
    StudioContextTag {
        id: format!("nes:{}:{}:{}", snap.system, snap.rom_name, snap.paused),
        badge: "复古游戏机".into(),
        detail: format!(
            "{sys_label} · {} · {}",
            snap.rom_name,
            if snap.paused { "已暂停" } else { "运行中" }
        ),
        prompt_text: format!(
            "当前复古游戏机（{sys_label} 核心）正在运行「{}」（帧数 {}，滤镜 {}，2P远程 {}）。可调用 `nes__press` 发送按键，或 `nes__save_state` / `nes__set_options` 控制主机。",
            snap.rom_name, snap.frame_count, snap.filter, snap.remote_p2_count
        ),
    }
}

fn medical_context(st: &crate::state::MedicalStudioState) -> StudioContextTag {
    let Some(snap) = st.snapshot.as_ref() else {
        return StudioContextTag {
            id: "medical:empty".into(),
            badge: "医学工作台".into(),
            detail: "未载入病例".into(),
            prompt_text: "当前处于医学工作台（尚未载入病例）。可调用 `medical__open_study` 打开本地 DICOM 目录或传 `demo: true` 载入双期胸部 CT 示例。".into(),
        };
    };
    let vp = snap.viewports.get(snap.active_viewport);
    let series_desc = vp
        .map(|v| format!("{} · {}", v.modality, v.series_description))
        .unwrap_or_else(|| "无活动序列".into());
    let slice_info = vp
        .map(|v| format!("第 {}/{} 层 · W:{:.0} L:{:.0} ({})", v.slice_index + 1, v.slice_count, v.window_width, v.window_center, v.window_preset))
        .unwrap_or_default();
    let probe_line = snap.last_probe.as_ref().map(|p| {
        format!(
            "\n最近像素探针：({}, {}) = {:.1} {}，物理坐标 ({:.1}, {:.1}, {:.1}) mm。",
            p.x, p.y, p.hu, p.unit, p.physical_mm[0], p.physical_mm[1], p.physical_mm[2]
        )
    }).unwrap_or_default();
    let ann_count = snap.annotations.len();
    StudioContextTag {
        id: format!("medical:rev{}", snap.revision),
        badge: "医学工作台".into(),
        detail: format!("{} · {} 标注", slice_info, ann_count),
        prompt_text: format!(
            "当前处于医学工作台（辅助阅片模式，非临床诊断替代）。\n布局：{}（活动视口 VP{}，同步滚层：{}，隐私遮罩：{}）。\n当前序列：{}，{}。已有测量/标注 {} 条。{}\n可通过 `medical__*` 工具实时控制本工作台的布局、切层、窗宽窗位、伪彩、测量与多窗拼图看图。",
            snap.layout,
            snap.active_viewport + 1,
            snap.sync_scroll,
            snap.mask_identity,
            series_desc,
            slice_info,
            ann_count,
            probe_line
        ),
    }
}

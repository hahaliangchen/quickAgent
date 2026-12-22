use super::*;
use std::path::Path;

#[test]
fn markdown_images_parse_spaces_and_balanced_paths_but_skip_code_and_escapes() {
    let input = r#"开头 ![First [alt]](<folder/图 (1).png> "a title") and ![Second](dir/a(b).png) `![code](a.png)` \![escaped](b.png)"#;
    let refs = markdown_images(input);
    assert_eq!(refs.iter().map(|r| (r.alt,r.destination)).collect::<Vec<_>>(),
        [("First [alt]", "folder/图 (1).png"), ("Second", "dir/a(b).png")]);
    assert_eq!(&input[refs[1].start..refs[1].end], "![Second](dir/a(b).png)");
    assert!(markdown_images("``` ![code](a.png) ```").is_empty());
    assert!(markdown_images("![partial](a.png").is_empty());
}

#[test]
fn html_images_mix_with_markdown_and_keep_quoted_attributes_literal() {
    let tag = r#"<IMG height='96' data-src="other.png" ALT='图 > [x](a.rs)' width = "180" Src='目录/a (1).png' />"#;
    let input = format!("前 {tag}![second](b.png) <img src=\"c.svg\"> [link](a.md)");
    let refs = markdown_images(&input);
    assert_eq!(refs.len(), 3);
    assert_eq!(&input[refs[0].start..refs[0].end], tag);
    assert_eq!(refs[0].destination, "目录/a (1).png");
    assert_eq!(refs[0].alt, "图 > [x](a.rs)");
    assert_eq!(thumbnail_limits(&refs[0], 800.0), (180.0, 96.0));
    assert_eq!(refs[1].destination, "b.png");
    assert_eq!((refs[1].width, refs[1].height), (None, None));
    assert_eq!((refs[2].alt, refs[2].destination), ("", "c.svg"));
    assert_eq!(extract_markdown_links(&input), [("link".to_owned(), "a.md".to_owned())]);
    assert!(has_user_markup(&parse_markdown_blocks("<img src='a.png'>")));
}

#[test]
fn html_image_dimensions_are_optional_and_capped() {
    let refs = markdown_images(r#"<img width='900' height="700" src="a.png">
        <img src='b.svg' width='72' height='auto'/>
        <img src='c.png' width='50%' height='0'>"#);
    assert_eq!(thumbnail_limits(&refs[0], 900.0), (640.0, 280.0));
    assert_eq!(thumbnail_limits(&refs[0], 250.0), (250.0, 280.0));
    assert_eq!((refs[1].width, refs[1].height), (Some(72), None));
    assert_eq!((refs[2].width, refs[2].height), (None, None));
}

#[test]
fn html_images_skip_code_escapes_and_incomplete_or_ambiguous_tags() {
    for input in [
        r#"`<img src='a.png'>` ``<img src="b.png">`` \<img src='c.png'>"#,
        "```html\n<img src='a.png'>\n```",
        "<image src='a.png'> <img-extra src='a.png'> <img data-src='a.png'>",
        "<img src=' '> <img src=a.png> <img src='a.png' SRC='b.png'>",
        "<img src='a.png'",
        "<img src='a.png>",
    ] {
        assert!(markdown_images(input).is_empty(), "{input}");
    }
}

#[test]
fn html_images_use_the_same_local_and_task_scoped_sources() {
    let refs = markdown_images(r#"<img src='..\assets\icons\icon.png'>
        <img src="https://example.invalid/a.png" onerror="ignored" />
        <img src='/agent/tasks/task_123/visual-artifacts/visual-123/image'>
        <img src='\\?\C:\repo\image.png'>"#);
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
    let root = desktop.to_str().unwrap();
    let icon = desktop.join("assets/icons/icon.png").canonicalize().unwrap();
    assert_eq!(local_image_path(root, Some("src/a.md"), refs[0].destination), Some(icon.clone()));
    assert!(local_image_path(root, None, refs[1].destination).is_none());
    let cache = std::collections::HashMap::from([("task_123/visual-123".to_owned(), icon.clone())]);
    let media = MarkdownMedia {
        workspace: root, document: None, visual_cache: Some(&cache), task_id: Some("task_123"),
    };
    assert!(cached_visual_path(media, refs[1].destination).is_none());
    assert_eq!(cached_visual_path(media, refs[2].destination), Some(icon));
    let other = MarkdownMedia { task_id: Some("other"), ..media };
    assert!(cached_visual_path(other, refs[2].destination).is_none());
    assert_eq!(refs[3].destination, r"\\?\C:\repo\image.png");
}

#[test]
fn markdown_image_paths_resolve_relative_to_the_document_but_never_escape_the_workspace() {
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
    let workspace = desktop.parent().unwrap();
    let root = workspace.to_str().unwrap();
    let icon = workspace.join("desktop-iced/assets/icons/icon.png").canonicalize().unwrap();
    assert_eq!(local_image_path(root, None, "desktop-iced/assets/icons/icon.png"), Some(icon.clone()));
    assert_eq!(local_image_path(root, Some("docs/README.md"), r"..\desktop-iced\assets\icons\icon.png"), Some(icon.clone()));
    let file_uri = reqwest::Url::from_file_path(workspace.join("desktop-iced/assets/icons/icon.png")).unwrap();
    assert_eq!(local_image_path(root, None, file_uri.as_str()), Some(icon));
    assert!(local_image_path(desktop.to_str().unwrap(), None, "../README.md").is_none());
    assert!(local_image_path(root, None, "//network/share/file.png").is_none());
    assert!(local_image_path(root, None, "https://example.invalid/test.png").is_none());
    assert!(local_image_path(root, None, "desktop-iced/assets/icons/missing.png").is_none());
}

#[test]
fn visual_routes_are_task_scoped_and_reject_other_paths() {
    let route = "/agent/tasks/task_123/visual-artifacts/visual-123/image";
    assert_eq!(visual_artifact_route(route), Some(("task_123", "visual-123")));
    assert!(visual_artifact_route("https://evil/agent/tasks/task_123/visual-artifacts/visual-123/image").is_none());
    assert!(visual_artifact_route("/agent/tasks/task_123/visual-artifacts/../image").is_none());
    assert!(visual_artifact_route("/agent/tasks/task_123/visual-artifacts/visual-123/image?x=1").is_none());
    assert!(visual_artifact_route("/agent/tasks/task_123/visual-artifacts/visual-123/image/extra").is_none());
}

#[test]
fn visual_cache_is_used_only_for_the_current_task() {
    let route = "/agent/tasks/task_123/visual-artifacts/visual-123/image";
    let mut cache = std::collections::HashMap::new();
    let path = std::env::current_exe().unwrap();
    cache.insert("task_123/visual-123".to_owned(), path.clone());
    let media = MarkdownMedia { workspace: "", document: None, visual_cache: Some(&cache), task_id: Some("task_123") };
    assert_eq!(cached_visual_path(media, route), Some(path));
    let other = MarkdownMedia { task_id: Some("task_other"), ..media };
    assert_eq!(cached_visual_path(other, route), None);
    assert_eq!(cached_visual_path(media, "/agent/tasks/task_123/visual-artifacts/visual-missing/image"), None);
}

#[test]
fn user_message_only_switches_renderer_when_markdown_is_present() {
    assert!(!has_user_markup(&parse_markdown_blocks("普通消息\n保留原始换行")));
    assert!(has_user_markup(&parse_markdown_blocks("Plain text with **bold** and `code`")));
    let pasted = "# 验收清单\n\n- [x] 第一项\n\n```rust\nfn main() {}\n```";
    let blocks = parse_markdown_blocks(pasted);
    assert!(has_user_markup(&blocks));
    assert!(matches!(blocks[0], MdBlock::Heading { .. }));
    assert!(matches!(blocks[1], MdBlock::ListItem { checked: Some(true), .. }));
    assert!(matches!(blocks[2], MdBlock::Code { .. }));
}

#[test]
fn parses_headings_code_lists_and_links() {
    let md = "# Title\n\nHello **world** with `code` and [file](file:///tmp/a.rs#L10).\n\n- [x] Done\n- [ ] Todo\n\n```rust\nfn main() {}\n```\n";
    let blocks = parse_markdown_blocks(md);
    assert!(matches!(blocks[0], MdBlock::Heading { level: 1, .. }));
    assert!(matches!(blocks[1], MdBlock::Paragraph(_)));
    assert!(matches!(blocks[2], MdBlock::ListItem { checked: Some(true), .. }));
    assert!(matches!(blocks[3], MdBlock::ListItem { checked: Some(false), .. }));
    assert!(matches!(blocks[4], MdBlock::Code { .. }));
    let links = extract_markdown_links(md);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].1, "file:///tmp/a.rs#L10");

    let rel_md = "See [right_panel.rs](src/views/right_panel.rs#L15-L22), [win](file:///C:/repo/a.ts#L3), ![img](pic.png), and [sec](#anchor).";
    let rel_links = extract_markdown_links(rel_md);
    assert_eq!(rel_links.len(), 2);
    assert_eq!(rel_links[0].1, "src/views/right_panel.rs#L15-L22");
    assert_eq!(rel_links[1].1, "file:///C:/repo/a.ts#L3");

    let tbl_md = "| 模块 | 状态 |\n| --- | --- |\n| G09 | 已验收 |\n| G10 | 进行中 |\n";
    let tbl_blocks = parse_markdown_blocks(tbl_md);
    assert_eq!(tbl_blocks.len(), 1);
    match &tbl_blocks[0] {
        MdBlock::Table { headers, rows } => {
            assert_eq!(headers, &vec!["模块".to_string(), "状态".to_string()]);
            assert_eq!(rows.len(), 2);
        }
        other => panic!("expected table, got {other:?}"),
    }
}

#[test]
fn leading_file_link_extracts_markdown_and_backtick_file_refs_cross_platform() {
    let (label, href, rest) =
        extract_leading_file_link("[tools_workspace.inc.rs](file:///repo/src/tools_workspace.inc.rs#L12)")
            .expect("should parse file URI link");
    assert_eq!(label, "tools_workspace.inc.rs");
    assert_eq!(href, "file:///repo/src/tools_workspace.inc.rs#L12");
    assert!(rest.is_empty());
    assert_eq!(
        icon_path_for_link(&label, &href),
        "/repo/src/tools_workspace.inc.rs"
    );

    let (label2, href2, rest2) =
        extract_leading_file_link("**[`database.rs`](file:///C:/repo/src/database.rs)** — 新增索引")
            .expect("should parse bold code link with description");
    assert_eq!(label2, "database.rs");
    assert_eq!(href2, "file:///C:/repo/src/database.rs");
    assert_eq!(rest2, "— 新增索引");

    let (label3, href3, rest3) =
        extract_leading_file_link("`frontend/tests/chat-process.test.mjs` — Node 单测")
            .expect("should parse bare backtick code file");
    assert_eq!(label3, "frontend/tests/chat-process.test.mjs");
    assert_eq!(href3, "frontend/tests/chat-process.test.mjs");
    assert_eq!(rest3, "— Node 单测");

    // Regular web URL or non-file text must NOT become a local file icon item
    assert!(extract_leading_file_link("[AntD](https://ant.design)").is_none());
    assert!(extract_leading_file_link("`cargo test --bin foo` — 通过").is_none());
}

#[test]
fn display_matrix_equation_keeps_one_outer_row_and_original_copy_source() {
    use crate::math_format::{MathPart, layout_latex_math};
    let source = r"\begin{bmatrix}
H_{ee}&H_{ei}\\
H_{ie}&H_{ii}
\end{bmatrix}
\begin{bmatrix}
X_e\\
X_i
\end{bmatrix}
=
\begin{bmatrix}
b_e\\
b_i
\end{bmatrix}";
    for (open, close) in [(r"\[", r"\]"), ("$$", "$$")] {
        let blocks = parse_markdown_blocks(&format!("{open}\n{source}\n{close}"));
        let [MdBlock::Math(latex)] = blocks.as_slice() else { panic!("{blocks:?}") };
        assert_eq!(latex, source);
        let layout = layout_latex_math(latex);
        let [MathPart::Grid { rows: h, .. }, MathPart::Grid { rows: x, .. },
             MathPart::Text(eq), MathPart::Grid { rows: b, .. }] = layout.parts.as_slice()
        else { panic!("{layout:?}") };
        assert_eq!(h, &[["Hₑₑ", "Hₑᵢ"], ["Hᵢₑ", "Hᵢᵢ"]]);
        assert_eq!(x, &[["Xₑ"], ["Xᵢ"]]);
        assert_eq!(eq, "=");
        assert_eq!(b, &[["bₑ"], ["bᵢ"]]);
    }
}
#[test]
fn markdown_math_parses_display_and_inline_without_breaking_prices() {
    let md = "设公式为 $s(A,V,B) = (e_A \\times e_B) \\cdot v$，价格 \\$100 与 $200 不应误判。\n\n$$\n\\frac{a + b}{2} \\le \\sqrt{x^2 + y_1^2}\n$$\n";
    let blocks = parse_markdown_blocks(md);
    assert_eq!(blocks.len(), 2);
    match &blocks[0] {
        MdBlock::Paragraph(p) => {
            let runs = parse_inline_runs(p);
            assert!(
                runs.iter()
                    .any(|r| r.math && r.text == "s(A,V,B) = (e_A × e_B) · v"),
                "expected prettified inline math run, got {runs:?}"
            );
            assert!(
                runs.iter().any(|r| !r.math && r.text.contains("$100")),
                "escaped dollar price must stay plain text: {runs:?}"
            );
            assert!(
                runs.iter().any(|r| !r.math && r.text.contains("$200")),
                "bare price must stay plain text: {runs:?}"
            );
        }
        other => panic!("expected paragraph, got {other:?}"),
    }
    match &blocks[1] {
        MdBlock::Math(latex) => {
            assert_eq!(
                crate::math_format::prettify_latex_math(latex),
                "(a + b) / 2 ≤ √(x² + y₁²)"
            );
        }
        other => panic!("expected display math block, got {other:?}"),
    }
}

#[test]
fn bottom_link_pills_hide_images_and_sources_but_keep_other_downloads_and_web_urls() {
    for hidden in [
        "desktop-iced/assets/icons/icon.png",
        "desktop-iced/assets/icons/icon.ico",
        "file:///C:/Users/Admin/preview.png",
        r"C:\repo\icons\app.ICO#preview",
        r"\\?\D:\exports\photo.PNG?v=1",
        "https://example.com/photo.webp?size=2#top",
        "/agent/tasks/task_1/visual-artifacts/visual-1/image",
        "desktop-iced/src/views/chat/mod.rs",
        "file:///D:/repo/desktop-iced/src/icons.rs#L10-L20",
        r"\\?\C:\repo\design\agent-foreground.svg",
        r"C:\repo\frontend\src\AgentPage.tsx:42",
        "docs/notes.md",
        "Cargo.toml",
    ] {
        assert!(!should_surface_link_pill(hidden), "should hide pill for {hidden}");
    }
    for shown in [
        "https://example.com/spec",
        "http://127.0.0.1:8080/health",
        "dist/QuickAgent-portable.zip",
        r"C:\Users\Admin\report.xlsx",
        r"\\?\D:\exports\deck.pptx",
        "exports/report.pdf",
        "exports/banner.qdesign",
    ] {
        assert!(should_surface_link_pill(shown), "should keep pill for {shown}");
    }
}

#[test]
fn markdown_surface_tokens_match_paper_booktabs_and_frosted_code_across_all_tones() {
    use crate::theme::PaperTone;

    for tone in [PaperTone::PureWhite, PaperTone::WarmCotton, PaperTone::FlatInk] {
        let off = markdown_surface_tokens(tone.palette(), false);
        assert!(
            off.code_bg.a >= 0.82 && off.code_bg.a <= 0.94,
            "code paper inset should shield background glare for {tone:?}, got {}",
            off.code_bg.a
        );
        assert_eq!(off.card_border_width, 1.0);
        assert_eq!(off.card_shadow.blur_radius, 0.0);
        assert!(
            off.table_header_rule.a >= 0.12 && off.table_header_rule.a <= 0.30,
            "booktabs header rule should be crisp for {tone:?}, got {}",
            off.table_header_rule.a
        );
        assert!(
            off.table_bottom_rule.a >= 0.10 && off.table_bottom_rule.a <= 0.25,
            "booktabs bottom rule should be subtle yet clear for {tone:?}, got {}",
            off.table_bottom_rule.a
        );
        assert!(
            off.table_header_rule.a >= off.table_bottom_rule.a,
            "header rule should be at least as strong as bottom rule for {tone:?}"
        );
        assert!(
            off.card_border.a > 0.03 && off.card_border.a < 0.15,
            "card hairline border should stay quiet for {tone:?}, got {}",
            off.card_border.a
        );
        assert!(
            off.math_bg.a > 0.50 && off.math_bg.a < 0.80,
            "math card should remain legible over bright wallpaper for {tone:?}, got {}",
            off.math_bg.a
        );

        let on = markdown_surface_tokens(tone.palette(), true);
        assert_eq!(on.card_border_width, 0.0, "weather mode replaces border with shadow");
        assert!(on.card_shadow.blur_radius >= 8.0, "weather mode should apply a fine shadow");
        assert!(on.card_shadow.color.a > 0.04, "weather mode shadow must be visible");
        assert_eq!(on.code_bg.a, 1.0, "weather mode code block should be fully opaque");
        assert_eq!(on.math_bg.a, 1.0, "weather mode math block should be fully opaque");
        if !tone.is_dark() {
            assert_eq!(on.code_bg, iced::Color::WHITE, "light weather mode uses pure white");
            assert_eq!(on.math_bg, iced::Color::WHITE, "light weather mode math uses pure white");
        }
    }
}

#[test]
fn booktabs_table_normalizes_status_and_keeps_short_two_column_tables_compact() {
    use table_block::{CellStatus, classify_cell_status, compute_column_widths};

    assert_eq!(classify_cell_status("✅ 已实现"), CellStatus::Done("已实现"));
    assert_eq!(
        classify_cell_status("✅ `Skill` 与蓝图已实现"),
        CellStatus::Done("`Skill` 与蓝图已实现")
    );
    assert_eq!(
        classify_cell_status("尚未实现，依赖视觉观察与辅助测量"),
        CellStatus::Todo("尚未实现，依赖视觉观察与辅助测量")
    );
    assert_eq!(classify_cell_status("虚拟数位笔与逐点压感"), CellStatus::Plain("虚拟数位笔与逐点压感"));

    let headers = vec!["能力".to_owned(), "实现情况".to_owned()];
    let rows = vec![
        vec!["虚拟数位笔与逐点压感".to_owned(), "✅ 已实现".to_owned()],
        vec!["局部比例坐标系".to_owned(), "✅ 已实现".to_owned()],
    ];
    let widths = compute_column_widths(&headers, &rows, 2, 820.0);
    let total: f32 = widths.iter().sum();
    assert!(
        total < 520.0,
        "short 2-column table should stay compact instead of stretching across 820px, got {total} ({widths:?})"
    );
}

#[test]
fn vertical_flow_parser_detects_arrow_steps_and_skips_ascii_diagrams() {
    let flow = "观察参考图\n↓\n明确关键形体与测量基准\n↓\n建立整体比例关系\n↓\n检查各个部位之间的比例";
    let steps = code_block::parse_vertical_flow(flow).expect("should parse vertical step flow");
    assert_eq!(
        steps,
        vec![
            "观察参考图",
            "明确关键形体与测量基准",
            "建立整体比例关系",
            "检查各个部位之间的比例",
        ]
    );

    let ascii_box = "观察参考图\n↓\n┌── 是否合格? ──┐\n│              │\n否             是";
    assert!(code_block::parse_vertical_flow(ascii_box).is_none());

    let plain_notes = "第一行\n第二行\n第三行";
    assert!(code_block::parse_vertical_flow(plain_notes).is_none());
}

#[test]
fn code_block_resolves_languages_formats_json_and_highlights_code_and_diagrams() {
    use crate::theme::PaperTone;
    use iced::Font;

    let rust_spec = code_block::resolve_code_spec("rust", "fn main() {}");
    assert_eq!(rust_spec.badge, "RUST");
    assert_eq!(rust_spec.syntax_hint.as_deref(), Some("snippet.rs"));
    assert!(!rust_spec.is_plain_text);

    let ts_spec = code_block::resolve_code_spec("ts", "const x = 42;");
    assert_eq!(ts_spec.badge, "TYPESCRIPT");
    assert!(!ts_spec.is_plain_text);

    let json_raw = r#"{"ok":true,"items":[1,2]}"#;
    let json_spec = code_block::resolve_code_spec("", json_raw);
    assert_eq!(json_spec.badge, "JSON");
    assert!(json_spec.is_json);
    let formatted_json = code_block::format_code_for_display(&json_spec, json_raw);
    assert!(formatted_json.contains('\n'), "minified JSON should be pretty-printed");
    assert!(formatted_json.contains("\"ok\": true"));

    let rust_src = "fn greet(name: &str) -> String {\n    // comment\n    format!(\"hi {name}\")\n}";
    for (lang, src) in [
        ("rust", rust_src),
        ("python", "def add(a, b):\n    # sum\n    return \"ok\" if a > 0 else b"),
        ("typescript", "const total = 42;\n// label\nexport function run(x) { return \"done\"; }"),
        ("json", &formatted_json),
        ("bash", "# comment\nif [ -n \"$HOME\" ]; then echo \"ok\"; fi"),
        ("sql", "-- query\nSELECT id, 'ok' FROM users WHERE active = 1;"),
    ] {
        let spec = code_block::resolve_code_spec(lang, src);
        for tone in [PaperTone::PureWhite, PaperTone::FlatInk] {
            let p = tone.palette();
            let spans = code_block::highlight_code_spans(&spec, src, p, Font::MONOSPACE);
            assert_eq!(spans.iter().map(|s| s.text.as_str()).collect::<String>(), src);
            let distinct_colors = spans
                .iter()
                .map(|s| {
                    (
                        (s.color.r * 255.0) as u8,
                        (s.color.g * 255.0) as u8,
                        (s.color.b * 255.0) as u8,
                    )
                })
                .collect::<std::collections::HashSet<_>>();
            assert!(
                distinct_colors.len() >= 3,
                "expected rich syntax coloring for lang={lang} {tone:?}, got only {distinct_colors:?}"
            );
        }
    }

    let diagram = "观察参考图\n   ↓\n┌── 是否合格? ──┐\n│              │\n否             是";
    let diag_spec = code_block::resolve_code_spec("text", diagram);
    assert!(diag_spec.is_plain_text);
    let p = PaperTone::PureWhite.palette();
    let diag_spans = code_block::highlight_code_spans(&diag_spec, diagram, p, Font::MONOSPACE);
    assert_eq!(diag_spans.iter().map(|s| s.text.as_str()).collect::<String>(), diagram);
    let arrow_span = diag_spans.iter().find(|s| s.text.contains('↓')).unwrap();
    let label_span = diag_spans.iter().find(|s| s.text.contains("观察参考图")).unwrap();
    assert_eq!(arrow_span.color, rgba(p.brand));
    assert_eq!(label_span.color, rgba(p.ink_1));
}

#[test]
fn inline_markdown_links_preserve_clickable_hrefs_across_platforms() {
    let md = concat!(
        "点击 [查看高清大图](/agent/tasks/t1/visual-artifacts/visual-9/image) ",
        "或 [本地原图](file:///C:/Users/Admin/a(1).png) ",
        "或 [反斜杠路径](<\\\\?\\D:\\renders\\hd.png>) ",
        "以及 [外链](https://example.com/view?a=1&b=2)。"
    );
    let runs = parse_inline_runs(md);
    let links: Vec<(&str, &str)> = runs
        .iter()
        .filter_map(|r| r.link_href.as_deref().map(|href| (r.text.as_str(), href)))
        .collect();
    assert_eq!(
        links,
        vec![
            ("查看高清大图", "/agent/tasks/t1/visual-artifacts/visual-9/image"),
            ("本地原图", "file:///C:/Users/Admin/a(1).png"),
            ("反斜杠路径", r"\\?\D:\renders\hd.png"),
            ("外链", "https://example.com/view?a=1&b=2"),
        ]
    );
}

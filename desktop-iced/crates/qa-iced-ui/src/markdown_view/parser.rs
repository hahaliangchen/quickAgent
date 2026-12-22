//! Markdown block/inline parser, link extractor, and workspace-bounded media path resolver.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum MdBlock {
    Heading { level: u8, text: String },
    Paragraph(String),
    Code { lang: String, code: String },
    Math(String),
    Quote(String),
    ListItem { marker: String, checked: Option<bool>, text: String },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    Rule,
}

pub fn parse_markdown_blocks(raw: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim().to_string();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(MdBlock::Code {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // Display math block `$$ ... $$` or `\[ ... \]`
        if let Some(rest) = trimmed.strip_prefix("$$") {
            let rest_trim = rest.trim();
            if let Some(single) = rest_trim.strip_suffix("$$")
                && !single.trim().is_empty()
            {
                blocks.push(MdBlock::Math(single.trim().to_string()));
                i += 1;
                continue;
            }
            i += 1;
            let mut math_lines = Vec::new();
            if !rest_trim.is_empty() {
                math_lines.push(rest_trim);
            }
            while i < lines.len() {
                let cur = lines[i].trim();
                if let Some(before_end) = cur.strip_suffix("$$") {
                    if !before_end.trim().is_empty() {
                        math_lines.push(before_end.trim());
                    }
                    i += 1;
                    break;
                }
                math_lines.push(lines[i]);
                i += 1;
            }
            let body = math_lines.join("\n").trim().to_string();
            if !body.is_empty() {
                blocks.push(MdBlock::Math(body));
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(r"\[") {
            let rest_trim = rest.trim();
            if let Some(single) = rest_trim.strip_suffix(r"\]")
                && !single.trim().is_empty()
            {
                blocks.push(MdBlock::Math(single.trim().to_string()));
                i += 1;
                continue;
            }
            i += 1;
            let mut math_lines = Vec::new();
            if !rest_trim.is_empty() {
                math_lines.push(rest_trim);
            }
            while i < lines.len() {
                let cur = lines[i].trim();
                if let Some(before_end) = cur.strip_suffix(r"\]") {
                    if !before_end.trim().is_empty() {
                        math_lines.push(before_end.trim());
                    }
                    i += 1;
                    break;
                }
                math_lines.push(lines[i]);
                i += 1;
            }
            let body = math_lines.join("\n").trim().to_string();
            if !body.is_empty() {
                blocks.push(MdBlock::Math(body));
            }
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "___"
            || (trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'*')) {
            blocks.push(MdBlock::Rule);
            i += 1;
            continue;
        }

        // Headings
        if let Some(h) = trimmed.strip_prefix("#### ") {
            blocks.push(MdBlock::Heading { level: 4, text: h.trim().to_string() });
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("### ") {
            blocks.push(MdBlock::Heading { level: 3, text: h.trim().to_string() });
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            blocks.push(MdBlock::Heading { level: 2, text: h.trim().to_string() });
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            blocks.push(MdBlock::Heading { level: 1, text: h.trim().to_string() });
            i += 1;
            continue;
        }

        // Blockquote
        if trimmed.starts_with("> ") || trimmed == ">" {
            let mut q = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if let Some(rest) = t.strip_prefix("> ") {
                    q.push(rest);
                    i += 1;
                } else if t == ">" {
                    q.push("");
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::Quote(q.join("\n")));
            continue;
        }

        // GFM Table
        if trimmed.contains('|')
            && i + 1 < lines.len()
            && is_table_separator(lines[i + 1].trim())
        {
            let headers = split_table_row(trimmed);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') && !lines[i].trim().is_empty() {
                rows.push(split_table_row(lines[i].trim()));
                i += 1;
            }
            blocks.push(MdBlock::Table { headers, rows });
            continue;
        }

        // Task list / Bullet list
        if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
        {
            blocks.push(MdBlock::ListItem {
                marker: "✓".into(),
                checked: Some(true),
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
            blocks.push(MdBlock::ListItem {
                marker: "○".into(),
                checked: Some(false),
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            blocks.push(MdBlock::ListItem {
                marker: "•".into(),
                checked: None,
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }
        if let Some((num, rest)) = split_ordered_list(trimmed) {
            blocks.push(MdBlock::ListItem {
                marker: num,
                checked: None,
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }

        // Paragraph (coalesce contiguous plain lines)
        let mut para = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || next.starts_with("```")
                || next.starts_with("$$")
                || next.starts_with(r"\[")
                || next.starts_with('#')
                || next.starts_with("> ")
                || next.starts_with("- ")
                || next.starts_with("* ")
                || split_ordered_list(next).is_some()
                || next == "---"
            {
                break;
            }
            para.push(next);
            i += 1;
        }
        blocks.push(MdBlock::Paragraph(para.join("\n")));
    }

    blocks
}

fn is_table_separator(line: &str) -> bool {
    let stripped = line.trim().trim_matches('|');
    if stripped.is_empty() {
        return false;
    }
    stripped
        .split('|')
        .all(|cell| {
            let c = cell.trim().trim_matches(':');
            c.len() >= 2 && c.chars().all(|ch| ch == '-')
        })
}

fn split_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|s| s.trim().to_string())
        .collect()
}

fn split_ordered_list(line: &str) -> Option<(String, &str)> {
    let bytes = line.as_bytes();
    let mut digits = 0;
    while digits < bytes.len() && bytes[digits].is_ascii_digit() {
        digits += 1;
    }
    if digits == 0 || digits > 3 || digits + 2 > bytes.len() {
        return None;
    }
    if bytes[digits] == b'.' && bytes[digits + 1] == b' ' {
        Some((format!("{}.", &line[..digits]), &line[digits + 2..]))
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub(super) struct InlineRun {
    pub(super) text: String,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) mono: bool,
    pub(super) math: bool,
    pub(super) is_link: bool,
    pub(super) link_href: Option<String>,
}

pub(super) fn parse_inline_runs(input: &str) -> Vec<InlineRun> {
    let mut runs = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut buf = String::new();

    let flush = |buf: &mut String, runs: &mut Vec<InlineRun>| {
        if !buf.is_empty() {
            runs.push(InlineRun {
                text: std::mem::take(buf),
                bold: false,
                italic: false,
                mono: false,
                math: false,
                is_link: false,
                link_href: None,
            });
        }
    };

    while i < n {
        // Escaped dollar `\$` -> literal `$` (never opens math)
        if chars[i] == '\\' && i + 1 < n && chars[i + 1] == '$' {
            buf.push('$');
            i += 2;
            continue;
        }
        // Inline code `...`
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                flush(&mut buf, &mut runs);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                runs.push(InlineRun {
                    text: code,
                    bold: false,
                    italic: false,
                    mono: true,
                    math: false,
                    is_link: false,
                    link_href: None,
                });
                i += end + 2;
                continue;
            }
        }
        // Inline LaTeX math `\(...\)`
        if chars[i] == '\\' && i + 1 < n && chars[i + 1] == '(' {
            if let Some(end) = (i + 2..n.saturating_sub(1))
                .find(|&k| chars[k] == '\\' && chars[k + 1] == ')')
            {
                let raw_math: String = chars[i + 2..end].iter().collect();
                if !raw_math.trim().is_empty() {
                    flush(&mut buf, &mut runs);
                    runs.push(InlineRun {
                        text: crate::math_format::prettify_latex_math(&raw_math),
                        bold: false,
                        italic: false,
                        mono: false,
                        math: true,
                        is_link: false,
                        link_href: None,
                    });
                    i = end + 2;
                    continue;
                }
            }
        }
        // Inline math `$ ... $` (Pandoc/KaTeX rules: skip prices like `$100` / `$200` & shell `$HOME`)
        if chars[i] == '$'
            && i + 1 < n
            && chars[i + 1] != '$'
            && !chars[i + 1].is_whitespace()
        {
            let prev_is_escape = i > 0 && chars[i - 1] == '\\';
            if !prev_is_escape {
                let mut close_idx = None;
                let mut k = i + 1;
                while k < n {
                    if chars[k] == '\n' {
                        break;
                    }
                    if chars[k] == '$'
                        && chars[k - 1] != '\\'
                        && !chars[k - 1].is_whitespace()
                        && chars.get(k + 1).is_none_or(|c| !c.is_ascii_digit())
                    {
                        // Avoid turning `$100 and $200` into math: if opening char is a digit and
                        // the span contains spaces + words (like `100 和 `), require real math operators/commands.
                        let inner: String = chars[i + 1..k].iter().collect();
                        let starts_like_price = chars[i + 1].is_ascii_digit()
                            && inner.contains(' ')
                            && !inner.contains('\\')
                            && !inner.contains('=')
                            && !inner.contains('^')
                            && !inner.contains('_')
                            && !inner.contains('+')
                            && !inner.contains('*');
                        if !inner.trim().is_empty() && !starts_like_price {
                            close_idx = Some(k);
                        }
                        break;
                    }
                    k += 1;
                }
                if let Some(end) = close_idx {
                    let raw_math: String = chars[i + 1..end].iter().collect();
                    flush(&mut buf, &mut runs);
                    runs.push(InlineRun {
                        text: crate::math_format::prettify_latex_math(&raw_math),
                        bold: false,
                        italic: false,
                        mono: false,
                        math: true,
                        is_link: false,
                        link_href: None,
                    });
                    i = end + 1;
                    continue;
                }
            }
        }
        // Bold **...**
        if i + 1 < n && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end) = (i + 2..n.saturating_sub(1))
                .find(|&k| chars[k] == '*' && chars[k + 1] == '*')
            {
                flush(&mut buf, &mut runs);
                let bold_text: String = chars[i + 2..end].iter().collect();
                runs.push(InlineRun {
                    text: bold_text,
                    bold: true,
                    italic: false,
                    mono: false,
                    math: false,
                    is_link: false,
                    link_href: None,
                });
                i = end + 2;
                continue;
            }
        }
        // Markdown link [label](url)
        if chars[i] == '[' {
            if let Some(close_br) = chars[i + 1..].iter().position(|&c| c == ']') {
                let after = i + 1 + close_br + 1;
                if after < n && chars[after] == '(' {
                    // Support balanced parentheses inside paths/URLs (e.g. `dir/a(1).png`)
                    let mut depth = 1usize;
                    let mut close_p = None;
                    for (offset, &ch) in chars[after + 1..].iter().enumerate() {
                        if ch == '\n' {
                            break;
                        }
                        if ch == '(' {
                            depth += 1;
                        } else if ch == ')' {
                            depth -= 1;
                            if depth == 0 {
                                close_p = Some(offset);
                                break;
                            }
                        }
                    }
                    if let Some(close_p) = close_p {
                        flush(&mut buf, &mut runs);
                        let label: String = chars[i + 1..i + 1 + close_br].iter().collect();
                        let raw_href: String = chars[after + 1..after + 1 + close_p].iter().collect();
                        let trimmed = raw_href.trim();
                        let cleaned = trimmed
                            .strip_prefix('<')
                            .and_then(|s| s.strip_suffix('>'))
                            .unwrap_or(trimmed)
                            .trim()
                            .to_owned();
                        runs.push(InlineRun {
                            text: label,
                            bold: false,
                            italic: false,
                            mono: false,
                            math: false,
                            is_link: true,
                            link_href: (!cleaned.is_empty()).then_some(cleaned),
                        });
                        i = after + 1 + close_p + 1;
                        continue;
                    }
                }
            }
        }
        // Italic *...*
        if chars[i] == '*' && (i + 1 < n && chars[i + 1] != ' ') {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '*') {
                flush(&mut buf, &mut runs);
                let it_text: String = chars[i + 1..i + 1 + end].iter().collect();
                runs.push(InlineRun {
                    text: it_text,
                    bold: false,
                    italic: true,
                    mono: false,
                    math: false,
                    is_link: false,
                    link_href: None,
                });
                i += end + 2;
                continue;
            }
        }

        buf.push(chars[i]);
        i += 1;
    }
    flush(&mut buf, &mut runs);
    runs
}

/// Extract clickable links `[label](href)` from a markdown string for clean link pills.
/// Includes `file://`, `http(s)://`, and local workspace/relative file paths (including `#L10-L25`).
pub fn extract_markdown_links(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Attribute values (including alt text) are not Markdown link pills.
        if bytes[i] == b'<' && let Some(image) = html_image_at(raw, i) {
            i = image.end;
            continue;
        }
        if bytes[i] == b'[' {
            // Skip Markdown image syntax `![alt](src)`
            if i > 0 && bytes[i - 1] == b'!' {
                i += 1;
                continue;
            }
            if let Some(rb) = raw[i + 1..].find(']') {
                let mid = i + 1 + rb;
                if raw.as_bytes().get(mid + 1) == Some(&b'(') {
                    if let Some(rp) = raw[mid + 2..].find(')') {
                        let label = raw[i + 1..mid].trim();
                        let href = raw[mid + 2..mid + 2 + rp].trim();
                        let is_web_or_file = href.starts_with("file://")
                            || href.starts_with("http://")
                            || href.starts_with("https://");
                        let is_local_path = !href.is_empty()
                            && !href.starts_with('#')
                            && !href.contains("://")
                            && !href.starts_with("mailto:")
                            && (href.contains('/')
                                || href.contains('\\')
                                || href.contains('.')
                                || href.contains("#L"));
                        if !label.is_empty() && (is_web_or_file || is_local_path) {
                            out.push((label.to_string(), href.to_string()));
                        }
                        i = mid + 2 + rp + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct MarkdownImage<'a> {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) alt: &'a str,
    pub(super) destination: &'a str,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
}

/// Only a complete `<img>` with quoted attributes. No HTML evaluation, CSS or alternate sources.
fn html_image_at(input: &str, start: usize) -> Option<MarkdownImage<'_>> {
    fn pixels(value: &str) -> Option<u32> {
        let value = value.trim();
        if !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        value.parse().ok().filter(|&n| n > 0)
    }

    let tag = input.get(start..)?;
    if !tag.get(..4)?.eq_ignore_ascii_case("<img") {
        return None;
    }
    let mut rest = &tag[4..];
    let mut src = None;
    let mut alt = "";
    let mut width = None;
    let mut height = None;
    loop {
        let attr = rest.trim_ascii_start();
        if let Some(after) = attr.strip_prefix("/>").or_else(|| attr.strip_prefix('>')) {
            return Some(MarkdownImage {
                start,
                end: input.len() - after.len(),
                alt,
                destination: src?,
                width,
                height,
            });
        }
        if attr.len() == rest.len() {
            return None;
        }
        let name_end = attr.find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | ':'))?;
        let (name, tail) = attr.split_at(name_end);
        if name.is_empty() {
            return None;
        }
        let quoted = tail.trim_ascii_start().strip_prefix('=')?.trim_ascii_start();
        let quote @ ('"' | '\'') = quoted.chars().next()? else { return None };
        let (value, after) = quoted[1..].split_once(quote)?;
        rest = after;
        if name.eq_ignore_ascii_case("src") {
            let value = value.trim();
            if src.is_some() || value.is_empty() || value.contains(char::is_control) {
                return None;
            }
            src = Some(value);
        } else if name.eq_ignore_ascii_case("alt") {
            alt = value;
        } else if name.eq_ignore_ascii_case("width") {
            width = pixels(value);
        } else if name.eq_ignore_ascii_case("height") {
            height = pixels(value);
        }
    }
}

fn image_at(input: &str, start: usize) -> Option<MarkdownImage<'_>> {
    fn closing(input: &str, open: char, close: char) -> Option<usize> {
        let mut depth = 1;
        let mut escaped = false;
        for (at, ch) in input.char_indices() {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 { return Some(at); }
            }
        }
        None
    }

    let alt = input.get(start..)?.strip_prefix("![")?;
    let alt_end = closing(alt, '[', ']')?;
    let body = alt[alt_end + 1..].strip_prefix('(')?.trim_start();
    let (destination, tail) = if let Some(angle) = body.strip_prefix('<') {
        let (path, rest) = angle.split_once('>')?;
        (path, rest)
    } else {
        let end = closing(body, '(', ')')?;
        let token_end = body[..end].find(char::is_whitespace).unwrap_or(end);
        (&body[..token_end], &body[token_end..])
    };
    let tail = tail.trim_start();
    let close = if let Some(quote @ ('"' | '\'')) = tail.chars().next() {
        let (_, rest) = tail[1..].split_once(quote)?;
        rest.trim_start().strip_prefix(')')?
    } else {
        tail.strip_prefix(')')?
    };
    if destination.is_empty() || destination.contains('\n') {
        return None;
    }
    Some(MarkdownImage {
        start,
        end: input.len() - close.len(),
        alt: &alt[..alt_end],
        destination,
        width: None,
        height: None,
    })
}

pub(super) fn markdown_images(input: &str) -> Vec<MarkdownImage<'_>> {
    let mut images = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 2,
            b'`' => {
                let start = i;
                while bytes.get(i) == Some(&b'`') { i += 1; }
                let count = i - start;
                let mut scan = i;
                while let Some(offset) = input[scan..].find('`') {
                    let open = scan + offset;
                    scan = open;
                    while bytes.get(scan) == Some(&b'`') { scan += 1; }
                    if scan - open == count {
                        i = scan;
                        break;
                    }
                }
            }
            b'!' | b'<' => {
                let reference = if bytes[i] == b'<' {
                    html_image_at(input, i)
                } else {
                    image_at(input, i)
                };
                if let Some(reference) = reference {
                    i = reference.end;
                    images.push(reference);
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    images
}

/// Markdown is untrusted. Only images inside the relevant workspace are read automatically.
pub(super) fn local_image_path(workspace: &str, document: Option<&str>, destination: &str) -> Option<PathBuf> {
    use crate::kernel::{classify_file_open_kind, strip_verbatim_prefix, FileOpenKind};
    let root = Path::new(workspace).canonicalize().ok()?;
    let source = if destination.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("file://")) {
        let url = reqwest::Url::parse(destination).ok()?;
        if url.host_str().is_some_and(|host| host != "localhost") { return None; }
        url.to_file_path().ok()?
    } else {
        let raw_no_frag = destination.split('#').next().unwrap_or(destination);
        let raw_path = raw_no_frag.split('?').next().unwrap_or(raw_no_frag);
        let decoded = urlencoding::decode(raw_path).ok()?;
        let cleaned = strip_verbatim_prefix(&decoded).replace('\\', "/");
        if cleaned.starts_with("//") || cleaned.contains("://") { return None; }
        PathBuf::from(cleaned)
    };
    let base = document.and_then(|doc| Path::new(doc).parent()).map_or_else(|| root.clone(), |dir| root.join(dir));
    let candidate = base.join(source).canonicalize().ok()?;
    if !candidate.starts_with(&root)
        || !matches!(classify_file_open_kind(&candidate.to_string_lossy()), FileOpenKind::Image { .. })
    {
        return None;
    }
    let meta = candidate.metadata().ok()?;
    (meta.is_file() && meta.len() <= 20 * 1024 * 1024).then_some(candidate)
}

/// Recognize only the host's task-scoped visual route, never arbitrary URLs or paths.
pub fn visual_artifact_route(destination: &str) -> Option<(&str, &str)> {
    let mut parts = destination.strip_prefix("/agent/tasks/")?.split('/');
    let task = parts.next()?;
    if parts.next()? != "visual-artifacts" { return None; }
    let artifact = parts.next()?;
    if parts.next()? != "image" || parts.next().is_some() { return None; }
    let safe = |s: &str| !s.is_empty() && s.len() < 160
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (safe(task) && safe(artifact) && artifact.starts_with("visual-")).then_some((task, artifact))
}

#[derive(Clone, Copy)]
pub struct MarkdownMedia<'a> {
    pub workspace: &'a str,
    pub document: Option<&'a str>,
    pub visual_cache: Option<&'a std::collections::HashMap<String, PathBuf>>,
    pub task_id: Option<&'a str>,
}

pub(super) fn cached_visual_path(media: MarkdownMedia<'_>, destination: &str) -> Option<PathBuf> {
    let (task, artifact) = visual_artifact_route(destination)?;
    if media.task_id != Some(task) { return None; }
    media.visual_cache?.get(&format!("{task}/{artifact}"))
        .filter(|path| path.is_file()).cloned()
}


//! Pure-Paper Markdown block parser & Mac-2x iced renderer.
//! Renders headings, inline bold/italic/code, fenced code blocks (with copy),
//! task/bullet/numbered lists, blockquotes, tables, and clickable file/URL links
//! with zero box borders — pure typographic hierarchy and flat tonal fills.

use crate::icons::{UiIcon, material_file_icon, ui_icon};
use crate::kernel::DownloadAssetSource;
use crate::state::{LightboxItem, Message};
use crate::text_cache::{MacTextCache, resolve_iced_font};
use crate::theme::{Palette, flat_button, flat_surface, ghost_button, rgba};
use crate::widgets::{OwnedTextSpan, leaf_dot};
use cosmic_text::Weight as CosmicWeight;
use iced::widget::{Id, button, column, container, image, row, space, svg, text};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Shadow, Vector};


mod code_block;
mod formula;
mod parser;
mod table_block;
#[cfg(test)]
mod tests;

pub use parser::{MarkdownMedia, MdBlock, extract_markdown_links, parse_markdown_blocks};
pub use parser::visual_artifact_route;
use parser::{cached_visual_path, local_image_path, markdown_images, parse_inline_runs};
#[cfg(test)]
#[allow(unused_imports)]
use parser::*;

fn has_user_markup(blocks: &[MdBlock]) -> bool {
    blocks.iter().any(|block| match block {
        MdBlock::Paragraph(body) => !markdown_images(body).is_empty() || parse_inline_runs(body)
            .iter().any(|run| run.bold || run.italic || run.mono || run.math || run.is_link),
        _ => true,
    })
}

pub fn render_user_message<'a>(
    raw: &str,
    max_width: f32,
    p: Palette,
    cache: &MacTextCache,
    media: MarkdownMedia<'_>,
    on_copy: impl Fn(String) -> Message + 'a,
    on_link: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let sanitized = crate::math_format::sanitize_pasted_katex_text(raw);
    let blocks = parse_markdown_blocks(&sanitized);
    if has_user_markup(&blocks) {
        render_blocks(&sanitized, blocks, max_width, p, cache, false, false, media, on_copy, on_link)
    } else {
        cache.render_selectable_text(&sanitized, 14.0, 23.0, max_width, p.ink_1, CosmicWeight::MEDIUM, false)
    }
}

pub fn render_markdown<'a>(
    raw: &str,
    max_width: f32,
    p: Palette,
    cache: &MacTextCache,
    media: MarkdownMedia<'_>,
    on_copy: impl Fn(String) -> Message + 'a,
    on_link: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    render_markdown_with_weather(raw, max_width, p, false, cache, media, on_copy, on_link)
}

#[allow(clippy::too_many_arguments)]
pub fn render_markdown_with_weather<'a>(
    raw: &str,
    max_width: f32,
    p: Palette,
    weather_active: bool,
    cache: &MacTextCache,
    media: MarkdownMedia<'_>,
    on_copy: impl Fn(String) -> Message + 'a,
    on_link: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    render_blocks(raw, parse_markdown_blocks(raw), max_width, p, cache, false, weather_active, media, on_copy, on_link)
}

pub fn reasoning_summary(raw: &str) -> Option<String> {
    let raw = crate::state::normalize_reasoning(raw);
    let line = raw.lines().rev().map(str::trim).find(|line| !line.is_empty())?;
    Some(parse_inline_runs(line).into_iter().map(|run| run.text).collect())
}

pub fn render_reasoning<'a>(
    raw: &str,
    max_width: f32,
    p: Palette,
    cache: &MacTextCache,
    media: MarkdownMedia<'_>,
) -> Element<'a, Message> {
    render_reasoning_with_weather(raw, max_width, p, false, cache, media)
}

pub fn render_reasoning_with_weather<'a>(
    raw: &str,
    max_width: f32,
    p: Palette,
    weather_active: bool,
    cache: &MacTextCache,
    media: MarkdownMedia<'_>,
) -> Element<'a, Message> {
    let raw = crate::state::normalize_reasoning(raw);
    render_blocks(
        &raw, parse_markdown_blocks(&raw), max_width, p, cache, true, weather_active, media,
        |code| Message::CopyToClipboard(code, "已复制代码块".into()), Message::OpenLink,
    )
}

pub(super) fn is_dark_palette(p: Palette) -> bool {
    (p.bg_paper.r + p.bg_paper.g + p.bg_paper.b) < 1.5
}

#[derive(Clone, Copy)]
pub(super) struct MarkdownSurfaceTokens {
    pub(super) card_border: Color,
    pub(super) card_border_width: f32,
    pub(super) card_shadow: Shadow,
    pub(super) code_bg: Color,
    pub(super) math_bg: Color,
    pub(super) math_border: Color,
    pub(super) table_header_rule: Color,
    pub(super) table_bottom_rule: Color,
    pub(super) table_divider: Color,
    pub(super) rule_bg: Color,
}

pub(super) fn markdown_surface_tokens(p: Palette, weather_active: bool) -> MarkdownSurfaceTokens {
    let dark = is_dark_palette(p);
    let ink = |a: f32| Color::from_rgba8(p.ink_1[0], p.ink_1[1], p.ink_1[2], a);
    let (card_border, card_border_width, card_shadow, code_bg, math_bg, math_border) =
        if weather_active {
            // Over live weather ambience, lift cards as crisp opaque paper sheets
            // with a delicate ambient shadow instead of a hard hairline border.
            let shadow = if dark {
                Shadow {
                    color: Color::from_rgba8(0, 0, 0, 0.36),
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 12.0,
                }
            } else {
                Shadow {
                    color: ink(0.085),
                    offset: Vector::new(0.0, 1.5),
                    blur_radius: 10.0,
                }
            };
            let elevated = if dark {
                Color { a: 1.0, ..p.bg_code }
            } else {
                Color::WHITE
            };
            (Color::TRANSPARENT, 0.0, shadow, elevated, elevated, Color::TRANSPARENT)
        } else {
            (
                ink(if dark { 0.09 } else { 0.055 }),
                1.0,
                Shadow::default(),
                Color { a: if dark { 0.86 } else { 0.88 }, ..p.bg_code },
                Color { a: if dark { 0.62 } else { 0.68 }, ..p.brand_mist },
                Color::from_rgba8(
                    p.brand[0],
                    p.brand[1],
                    p.brand[2],
                    if dark { 0.22 } else { 0.14 },
                ),
            )
        };
    MarkdownSurfaceTokens {
        card_border,
        card_border_width,
        card_shadow,
        code_bg,
        math_bg,
        math_border,
        table_header_rule: ink(if dark { 0.24 } else { 0.14 }),
        table_bottom_rule: ink(if dark { 0.18 } else { 0.12 }),
        table_divider: ink(if dark { 0.10 } else { 0.07 }),
        rule_bg: ink(if dark { 0.14 } else { 0.10 }),
    }
}

pub(super) fn surface_card(
    bg: Color,
    border_color: Color,
    border_width: f32,
    shadow: Shadow,
    radius: iced::border::Radius,
) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: border_width,
            radius,
        },
        shadow,
        ..container::Style::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_blocks<'a>(
    raw: &str,
    blocks: Vec<MdBlock>,
    max_width: f32,
    p: Palette,
    cache: &MacTextCache,
    compact: bool,
    weather_active: bool,
    media: MarkdownMedia<'_>,
    on_copy: impl Fn(String) -> Message + 'a,
    on_link: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let mut col = column![].spacing(if compact { 6 } else { 10 });
    let (body_size, body_height, body_ink) = if compact {
        (12.5, 20.5, p.ink_2)
    } else {
        (14.0, 22.5, p.ink_1)
    };
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let surface = markdown_surface_tokens(p, weather_active);

    for (block_idx, block) in blocks.into_iter().enumerate() {
        match block {
            MdBlock::Heading { level, text: h } => {
                // Ant Design natural heading scale + Gestalt proximity top margin
                let (sz, lh, top_pad) = match level {
                    _ if compact => (body_size, body_height, 0.0),
                    1 => (22.0, 30.0, if block_idx > 0 { 10.0 } else { 0.0 }),
                    2 => (18.0, 26.0, if block_idx > 0 { 8.0 } else { 0.0 }),
                    3 => (16.0, 24.0, if block_idx > 0 { 6.0 } else { 0.0 }),
                    _ => (14.5, 22.0, if block_idx > 0 { 4.0 } else { 0.0 }),
                };
                let heading_el = cache.render_selectable_text(
                    &h,
                    sz,
                    lh,
                    max_width,
                    body_ink,
                    CosmicWeight::SEMIBOLD,
                    false,
                );
                if top_pad > 0.0 {
                    col = col.push(container(heading_el).padding(Padding {
                        top: top_pad,
                        ..Padding::ZERO
                    }));
                } else {
                    col = col.push(heading_el);
                }
            }
            MdBlock::Paragraph(body) => {
                col = col.push(render_media_inline(&body, body_size, body_height, max_width, body_ink, p, cache, media, &on_link));
            }
            MdBlock::Quote(q) => {
                let bar = container(space())
                    .width(Length::Fixed(3.0))
                    .height(Length::Fixed(22.0))
                    .style(move |_| flat_surface(brand, 2.0.into()));
                col = col.push(
                    row![
                        bar,
                        render_media_inline(&q, 13.5, 22.0, (max_width - 18.0).max(120.0), p.ink_2, p, cache, media, &on_link),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Start),
                );
            }
            MdBlock::ListItem { marker, checked, text: item } => {
                if let Some((label, href, rest)) = extract_leading_file_link(&item) {
                    let icon_target = icon_path_for_link(&label, &href);
                    let image_source = if let Some((task, artifact)) = visual_artifact_route(&href) {
                        (media.task_id == Some(task)).then(|| DownloadAssetSource::VisualArtifact {
                            task_id: task.to_owned(),
                            artifact_id: artifact.to_owned(),
                            suggested_name: Some(label.clone()),
                        })
                    } else {
                        crate::kernel::is_image_path(strip_link_fragment_and_query(&href))
                            .then(|| workspace_asset(media, href.clone()))
                    };
                    let msg = on_link(href);
                    let file_btn = button(
                        row![
                            material_file_icon(&icon_target, 16.0),
                            text(label)
                                .size(13.5)
                                .font(crate::views::mono_font())
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced)
                                .color(rgba(p.brand_deep)),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .padding([3, 8])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.brand_soft,
                        rgba(p.brand_deep),
                        7.0.into(),
                    ))
                    .on_press(msg);

                    let mut frow = row![].spacing(6).align_y(Alignment::Center);
                    if let Some(done) = checked {
                        frow = frow.push(
                            text(if done { "✓" } else { "○" })
                                .size(13.0)
                                .color(if done { brand } else { ink3 }),
                        );
                    } else if marker != "•" {
                        frow = frow.push(
                            text(marker)
                                .size(12.5)
                                .font(crate::views::semibold_font())
                                .color(brand),
                        );
                    }
                    frow = frow.push(match image_source {
                        Some(source) => crate::views::ui::image_menu::target(file_btn, source),
                        None => file_btn.into(),
                    });
                    if !rest.is_empty() {
                        let rest_w = (max_width - 210.0).max(140.0);
                        frow = frow.push(render_media_inline(
                            &rest,
                            13.5,
                            22.0,
                            rest_w,
                            p.ink_2,
                            p,
                            cache,
                            media,
                            &on_link,
                        ));
                    }
                    col = col.push(frow);
                } else {
                    let bullet: Element<'a, Message> = if let Some(done) = checked {
                        text(if done { "✓" } else { "○" })
                            .size(13.0)
                            .color(if done { brand } else { ink3 })
                            .into()
                    } else if marker == "•" {
                        container(leaf_dot(6.0, brand))
                            .padding(Padding { top: 8.0, ..Padding::ZERO })
                            .into()
                    } else {
                        text(marker)
                            .size(12.5)
                            .font(crate::views::semibold_font())
                            .color(brand)
                            .into()
                    };
                    col = col.push(
                        row![
                            bullet,
                            render_media_inline(
                                &item,
                                body_size,
                                body_height,
                                (max_width - 24.0).max(120.0),
                                body_ink,
                                p,
                                cache,
                                media,
                                &on_link,
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Start),
                    );
                }
            }
            MdBlock::Code { lang, code } => {
                col = col.push(code_block::render_code_block(
                    &lang, &code, max_width, p, surface, cache, &on_copy,
                ));
            }
            MdBlock::Math(latex) => {
                let math_el = formula::render(&latex, compact, p, cache);
                let copy_msg = on_copy(latex);
                let card = container(
                    column![
                        row![
                            leaf_dot(5.5, brand),
                            text("公式")
                                .size(10.5)
                                .font(crate::views::semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(rgba(p.brand_deep)),
                            space::horizontal(),
                            button(
                                text("复制公式")
                                    .size(11.0)
                                    .shaping(text::Shaping::Advanced)
                                    .color(brand),
                            )
                            .padding([2, 4])
                            .style(ghost_button(brand, ink1))
                            .on_press(copy_msg),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                        container(math_el)
                            .width(Length::Fill)
                            .padding(Padding::from([2, 4])),
                    ]
                    .spacing(6),
                )
                .padding(Padding::from([10, 16]))
                .width(Length::Fixed(max_width))
                .style(move |_| {
                    surface_card(
                        surface.math_bg,
                        surface.math_border,
                        surface.card_border_width,
                        surface.card_shadow,
                        14.0.into(),
                    )
                });
                col = col.push(card);
            }
            MdBlock::Table { headers, rows } => {
                col = col.push(table_block::render_table_block(
                    &headers, rows, max_width, p, surface, cache, &on_link,
                ));
            }
            MdBlock::Rule => {
                col = col.push(
                    container(space())
                        .width(Length::Fixed(max_width * 0.45))
                        .height(Length::Fixed(1.0))
                        .style(move |_| flat_surface(surface.rule_bg, 1.0.into())),
                );
            }
        }
    }

    // Keep external URLs and non-image downloads accessible below the message.
    let links: Vec<_> = extract_markdown_links(raw)
        .into_iter()
        .filter(|(_, href)| should_surface_link_pill(href))
        .collect();
    if !links.is_empty() {
        let mut lrow = row![].spacing(8).align_y(Alignment::Center);
        for (label, href) in links.into_iter().take(16) {
            let short_label = if label.chars().count() > 28 {
                let mut s: String = label.chars().take(27).collect();
                s.push('…');
                s
            } else {
                label.clone()
            };
            let is_web = href.starts_with("http://") || href.starts_with("https://");
            let pill_content: Element<'a, Message> = if is_web {
                text(format!("↗ {short_label}"))
                    .size(11.5)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(rgba(p.brand_deep))
                    .into()
            } else {
                let icon_target = icon_path_for_link(&label, &href);
                row![
                    material_file_icon(&icon_target, 14.0),
                    text(short_label)
                        .size(11.5)
                        .font(crate::views::mono_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(rgba(p.brand_deep)),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            };
            let msg = on_link(href.clone());
            let open_pill = button(pill_content)
                .padding([4, 12])
                .style(flat_button(
                    p.brand_soft,
                    p.bg_tint_hover,
                    rgba(p.brand_deep),
                    999.0.into(),
                ))
                .on_press(msg);
            if is_web {
                lrow = lrow.push(open_pill);
            } else {
                let dl_source = workspace_asset(media, href);
                let dl_btn = button(
                    container(ui_icon(UiIcon::Download, 12.0, rgba(p.brand_deep)))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                )
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .padding(0)
                .style(flat_button(
                    p.brand_soft,
                    p.bg_tint_hover,
                    rgba(p.brand_deep),
                    999.0.into(),
                ))
                .on_press(Message::DownloadAsset(dl_source));
                lrow = lrow.push(
                    row![open_pill, dl_btn]
                        .spacing(3)
                        .align_y(Alignment::Center),
                );
            }
        }
        col = col.push(
            crate::theme::paper_scroll_x(
                lrow.padding(Padding {
                    bottom: 4.0,
                    ..Padding::ZERO
                }),
                p,
            )
            .width(Length::Fixed(max_width)),
        );
    }

    col.into()
}

fn workspace_asset(media: MarkdownMedia<'_>, path: String) -> DownloadAssetSource {
    DownloadAssetSource::WorkspaceFile {
        workspace_root: media.workspace.to_owned(),
        task_id: media.task_id.map(str::to_owned),
        path,
        suggested_name: None,
    }
}

/// Images already have inline controls; never repeat them in the footer.
pub(crate) fn should_surface_link_pill(href: &str) -> bool {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    let clean = strip_link_fragment_and_query(trimmed);
    if visual_artifact_route(clean).is_some() || crate::kernel::is_image_path(clean) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return true;
    }
    let ext = clean
        .rsplit(['/', '\\'])
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some(
            "pdf"
                | "doc"
                | "docx"
                | "xls"
                | "xlsx"
                | "ppt"
                | "pptx"
                | "csv"
                | "zip"
                | "tar"
                | "gz"
                | "tgz"
                | "7z"
                | "rar"
                | "mp4"
                | "webm"
                | "mov"
                | "mp3"
                | "wav"
                | "exe"
                | "msi"
                | "dmg"
                | "apk"
                | "qdesign"
        )
    )
}

fn strip_link_fragment_and_query(raw: &str) -> &str {
    // Strip Windows verbatim prefix before splitting `?` query strings
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\"))
        .unwrap_or(raw);
    let without_frag = stripped.split('#').next().unwrap_or(stripped);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    // Strip trailing `:line` or `:line:col` while preserving Windows drive prefixes like `C:\...`
    if let Some((head, tail)) = without_query.rsplit_once(':')
        && !head.is_empty()
        && head.len() > 1
        && tail
            .chars()
            .all(|c| c.is_ascii_digit() || c == '-')
    {
        return head.rsplit_once(':').map_or(head, |(h2, t2)| {
            if h2.len() > 1 && t2.chars().all(|c| c.is_ascii_digit()) {
                h2
            } else {
                head
            }
        });
    }
    without_query
}

/// Extract a leading clickable local file link from a Markdown list item:
/// supports `[label](href) ...`, `**[label](href)** ...`, ``[`label`](href) ...``,
/// and bare backtick file references like `` `src/main.rs` — desc ``.
fn extract_leading_file_link(item: &str) -> Option<(String, String, String)> {
    let s = item.trim();
    if s.is_empty() {
        return None;
    }

    // 1. Explicit Markdown link at start: `[label](href)` or `**[label](href)**`
    let (inner, wrapped_bold) = if let Some(rest) = s.strip_prefix("**") {
        (rest, true)
    } else {
        (s, false)
    };
    if let Some(after_open) = inner.strip_prefix('[')
        && let Some(close_br) = after_open.find(']')
    {
        let raw_label = &after_open[..close_br];
        let after_br = &after_open[close_br + 1..];
        if let Some(after_lp) = after_br.strip_prefix('(')
            && let Some(close_rp) = after_lp.find(')')
        {
            let href = after_lp[..close_rp].trim();
            let mut tail = &after_lp[close_rp + 1..];
            if wrapped_bold {
                tail = tail.strip_prefix("**").unwrap_or(tail);
            }
            let lower = href.to_ascii_lowercase();
            let is_web = lower.starts_with("http://") || lower.starts_with("https://");
            if !href.is_empty() && !href.starts_with('#') && !is_web {
                let clean_label = raw_label.trim().trim_matches('`').trim();
                let display = if clean_label.is_empty() {
                    href.to_string()
                } else {
                    clean_label.to_string()
                };
                return Some((display, href.to_string(), tail.trim().to_string()));
            }
        }
    }

    // 2. Bare inline-code file path/name at start: `` `path/file.rs` ... ``
    if let Some(after_tick) = s.strip_prefix('`')
        && let Some(close_tick) = after_tick.find('`')
    {
        let token = after_tick[..close_tick].trim();
        let tail = after_tick[close_tick + 1..].trim();
        if looks_like_file_ref(token) {
            return Some((token.to_string(), token.to_string(), tail.to_string()));
        }
    }

    None
}

fn looks_like_file_ref(token: &str) -> bool {
    if token.is_empty()
        || token.len() > 200
        || token.chars().any(char::is_whitespace)
        || token.starts_with('-')
        || token.starts_with("http://")
        || token.starts_with("https://")
    {
        return false;
    }
    let clean = token.split('#').next().unwrap_or(token);
    let clean = clean.split(':').next().unwrap_or(clean);
    let base = clean.rsplit(['/', '\\']).next().unwrap_or(clean);
    if matches!(
        base,
        "Cargo.toml" | "Cargo.lock" | "Makefile" | "Dockerfile" | ".gitignore" | "AGENTS.md"
    ) {
        return true;
    }
    let Some((_, ext)) = base.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "go"
            | "java"
            | "kt"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "rb"
            | "php"
            | "swift"
            | "sh"
            | "bash"
            | "zsh"
            | "ps1"
            | "sql"
            | "md"
            | "mdx"
            | "txt"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "html"
            | "css"
            | "scss"
            | "vue"
            | "svelte"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "svg"
            | "pdf"
            | "docx"
            | "doc"
            | "xlsx"
            | "xls"
            | "csv"
            | "pptx"
            | "ppt"
            | "db"
            | "sqlite"
            | "sqlite3"
    )
}

fn icon_path_for_link(label: &str, href: &str) -> String {
    let strip_frag = |s: &str| -> String {
        let no_scheme = s
            .strip_prefix("file://")
            .or_else(|| s.strip_prefix("FILE://"))
            .unwrap_or(s);
        let no_hash = no_scheme.split('#').next().unwrap_or(no_scheme);
        let decoded = urlencoding::decode(no_hash)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| no_hash.to_string());
        decoded
    };
    let h = strip_frag(href);
    if !h.is_empty() && h.contains('.') {
        h
    } else {
        strip_frag(label)
    }
}

fn thumbnail_limits(reference: &parser::MarkdownImage<'_>, available_width: f32) -> (f32, f32) {
    let limit = |pixels: Option<u32>, cap: f32| pixels.map_or(cap, |px| cap.min(px as f32));
    (limit(reference.width, available_width.min(640.0)), limit(reference.height, 280.0))
}

#[allow(clippy::too_many_arguments)]
fn render_media_inline<'a>(
    input: &str,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    base_color: [u8; 4],
    p: Palette,
    cache: &MacTextCache,
    media: MarkdownMedia<'_>,
    on_link: &impl Fn(String) -> Message,
) -> Element<'a, Message> {
    let refs = markdown_images(input);
    let copy = |text: &str| {
        render_rich_inline(text, font_size, line_height, max_width, base_color, p, cache, on_link)
    };
    if refs.is_empty() {
        return copy(input);
    }
    let mut parts = column![].spacing(6);
    let mut start = 0;
    for reference in refs {
        let before = input[start..reference.start].trim();
        if !before.is_empty() {
            parts = parts.push(copy(before));
        }
        start = reference.end;
        let caption = if reference.alt.is_empty() { "图片" } else { reference.alt };
        if let Some(path) = cached_visual_path(media, reference.destination)
            .or_else(|| local_image_path(media.workspace, media.document, reference.destination)) {
            let is_svg = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
            let (max_w, max_h) = thumbnail_limits(&reference, max_width);
            let width = reference.width.map_or(Length::Shrink, |_| Length::Fixed(max_w));
            let height = reference.height.map_or(Length::Shrink, |_| Length::Fixed(max_h));
            let visual: Element<'a, Message> = if is_svg {
                svg(svg::Handle::from_path(&path)).width(width).height(height)
                    .content_fit(ContentFit::Contain).into()
            } else {
                image(image::Handle::from_path(&path)).width(width).height(height)
                    .content_fit(ContentFit::Contain).into()
            };
            let item = LightboxItem {
                title: caption.to_owned(), subtitle: reference.destination.to_owned(), path, task_id: media.task_id.map(str::to_owned),
            };
            let picture = container(visual).max_width(max_w).max_height(max_h)
                .id(Id::new("markdown-image-thumbnail"));
            let preview = button(picture).padding(0)
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, rgba(p.ink_1), 6.0.into()))
                .on_press(Message::OpenLightbox { items: vec![item.clone()], index: 0 });
            let preview = crate::views::ui::image_menu::local(preview, &item);
            let enlarge = button(text("放大预览").size(11.0)
                .shaping(text::Shaping::Advanced).color(rgba(p.ink_2)))
                .padding([3, 9])
                .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, rgba(p.ink_1), 999.0.into()))
                .on_press(Message::OpenLightbox { items: vec![item], index: 0 });
            parts = parts.push(column![preview, enlarge].spacing(5));
        } else if let Some((task, artifact)) = visual_artifact_route(reference.destination)
            .filter(|(task, _)| media.task_id == Some(*task))
        {
            let load = button(text(format!("加载图片：{caption}")).size(12).shaping(text::Shaping::Advanced))
                .style(ghost_button(rgba(p.brand_deep), rgba(p.ink_1)))
                .on_press(Message::OpenLink(reference.destination.to_owned()));
            parts = parts.push(crate::views::ui::image_menu::target(load, DownloadAssetSource::VisualArtifact {
                task_id: task.to_owned(),
                artifact_id: artifact.to_owned(),
                suggested_name: Some(caption.to_owned()),
            }));
        } else if reqwest::Url::parse(reference.destination).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
            parts = parts.push(button(text(format!("↗ {caption}")).size(12).shaping(text::Shaping::Advanced))
                .style(ghost_button(rgba(p.brand_deep), rgba(p.ink_1)))
                .on_press(Message::OpenLink(reference.destination.to_owned())));
        } else {
            parts = parts.push(copy(&format!("图片不可用：{caption}")));
        }
    }
    let after = input[start..].trim();
    if !after.is_empty() {
        parts = parts.push(copy(after));
    }
    parts.into()
}

#[allow(clippy::too_many_arguments)]
fn render_rich_inline<'a, M: Clone + 'a>(
    input: &str,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    base_color: [u8; 4],
    p: Palette,
    cache: &MacTextCache,
    on_link: &impl Fn(String) -> M,
) -> Element<'a, M> {
    let runs = parse_inline_runs(input);
    if runs.is_empty() {
        return space().into();
    }
    let mut owned = Vec::with_capacity(runs.len());
    let mut span_links = Vec::new();
    for (idx, r) in runs.iter().enumerate() {
        let w = if r.bold {
            CosmicWeight::BOLD
        } else {
            CosmicWeight::NORMAL
        };
        let clickable_href = r
            .link_href
            .as_deref()
            .filter(|h| !h.is_empty() && !h.starts_with('#'));
        let color = if r.mono || r.math || r.is_link {
            rgba(p.brand_deep)
        } else {
            rgba(base_color)
        };
        let mut span = OwnedTextSpan::new(&r.text, color, resolve_iced_font(w, r.italic, r.mono));
        if let Some(href) = clickable_href {
            span.underline = true;
            span_links.push((idx, on_link(href.to_owned())));
        }
        owned.push(span);
    }
    cache.render_selectable_linked_spans(owned, span_links, font_size, line_height, max_width)
}


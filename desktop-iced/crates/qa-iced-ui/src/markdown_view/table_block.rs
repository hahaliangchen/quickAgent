//! Pure-Paper booktabs (three-line) table renderer for Markdown views.
//! Matches Variant B: zero outer border box, zero zebra stripes, zero body-row
//! dividers — only a crisp header underline and bottom closing rule, compact
//! column proportions, preserved inline Markdown, and calm semantic status marks.

use crate::icons::{UiIcon, ui_icon};
use crate::state::Message;
use crate::text_cache::MacTextCache;
use crate::theme::{Palette, flat_surface, rgba};
use cosmic_text::Weight as CosmicWeight;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow};

use super::{MarkdownSurfaceTokens, parser::parse_inline_runs, render_rich_inline};

const BODY_ROW_PAD_V: f32 = 7.5;
const EDGE_ROW_EXTRA_V: f32 = 2.5;
const COL_GAP_RIGHT: f32 = 16.0;
const FIRST_COL_PAD_LEFT: f32 = 2.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CellStatus<'a> {
    Done(&'a str),
    Todo(&'a str),
    Plain(&'a str),
}

/// Strip markdown emphasis/code delimiters for width estimation only.
fn strip_inline_markup_for_measure(raw: &str) -> String {
    parse_inline_runs(raw).into_iter().map(|r| r.text).collect()
}

fn display_units(s: &str) -> usize {
    s.chars()
        .map(|c| {
            if c == '✅' || c == '☑' || c == '\u{fe0f}' || c == '✓' {
                0
            } else if c.is_ascii() {
                1
            } else {
                2
            }
        })
        .sum()
}

/// Normalize leading emoji checkmarks or "尚未实现" status text into calm paper marks.
pub(super) fn classify_cell_status(raw: &str) -> CellStatus<'_> {
    let trimmed = raw.trim();
    for prefix in ["✅", "☑️", "☑", "✓ "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return CellStatus::Done(rest.trim_start());
        }
    }
    if trimmed.starts_with("尚未实现") || trimmed.starts_with("未实现") {
        return CellStatus::Todo(trimmed);
    }
    CellStatus::Plain(trimmed)
}

/// Compute compact, scannable column widths: avoid blindly stretching 2–3 short
/// columns across the whole chat viewport, while still letting wide tables fill
/// or scroll cleanly.
pub(super) fn compute_column_widths(
    headers: &[String],
    rows: &[Vec<String>],
    col_count: usize,
    max_width: f32,
) -> Vec<f32> {
    let mut natural_widths: Vec<f32> = vec![72.0; col_count];
    for (ci, h) in headers.iter().enumerate().take(col_count) {
        let plain = strip_inline_markup_for_measure(h);
        let w = (display_units(&plain) as f32 * 7.2 + 24.0).clamp(72.0, 240.0);
        natural_widths[ci] = natural_widths[ci].max(w);
    }
    for r in rows {
        for (ci, cell) in r.iter().enumerate().take(col_count) {
            let status_bonus = match classify_cell_status(cell) {
                CellStatus::Done(_) | CellStatus::Todo(_) => 20.0,
                CellStatus::Plain(_) => 0.0,
            };
            let plain = strip_inline_markup_for_measure(cell);
            let w = (display_units(&plain) as f32 * 6.9 + 22.0 + status_bonus).clamp(72.0, 300.0);
            natural_widths[ci] = natural_widths[ci].max(w);
        }
    }

    let natural_sum: f32 = natural_widths.iter().sum();
    let target_w = max_width.max(240.0);
    if natural_sum >= target_w {
        return natural_widths;
    }

    // For compact 2–3 column tables, cap stretching so eyes don't jump across empty space.
    let stretch_cap = match col_count {
        1 => 1.0,
        2 => 1.18,
        3 => 1.32,
        _ => f32::INFINITY,
    };
    let scale = (target_w / natural_sum.max(1.0)).min(stretch_cap);
    natural_widths.iter().map(|w| w * scale).collect()
}

pub(super) fn render_table_block<'a>(
    headers: &[String],
    rows: Vec<Vec<String>>,
    max_width: f32,
    p: Palette,
    surface: MarkdownSurfaceTokens,
    cache: &MacTextCache,
    on_link: &impl Fn(String) -> Message,
) -> Element<'a, Message> {
    let col_count = headers
        .len()
        .max(rows.iter().map(|r| r.len()).max().unwrap_or(0))
        .max(1);
    let target_w = max_width.max(240.0);
    let col_widths = compute_column_widths(headers, &rows, col_count, target_w);
    let table_total_w: f32 = col_widths.iter().sum();
    let header_fg = rgba(p.ink_3);

    let mut tcol = column![].spacing(0);

    // Header row: quiet editorial typography, zero fill band.
    let mut hrow = row![].spacing(0).align_y(Alignment::Center);
    for (ci, &cw) in col_widths.iter().enumerate() {
        let htxt = headers
            .get(ci)
            .map(|h| strip_inline_markup_for_measure(h))
            .unwrap_or_default();
        let pad_left = if ci == 0 { FIRST_COL_PAD_LEFT } else { 0.0 };
        hrow = hrow.push(
            container(
                text(htxt)
                    .size(11.5)
                    .font(crate::views::semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(header_fg),
            )
            .width(Length::Fixed(cw))
            .padding(Padding {
                top: 6.0,
                right: COL_GAP_RIGHT,
                bottom: 8.0,
                left: pad_left,
            }),
        );
    }
    tcol = tcol.push(hrow);

    // Header underline (1.5px crisp editorial rule).
    tcol = tcol.push(
        container(space())
            .width(Length::Fixed(table_total_w))
            .height(Length::Fixed(1.5))
            .style(move |_| flat_surface(surface.table_header_rule, 0.0.into())),
    );

    // Body rows: pure whitespace rhythm (Variant B — NO row divider lines, NO zebra fills).
    let row_len = rows.len();
    for (ri, r) in rows.into_iter().enumerate() {
        let top_pad = if ri == 0 {
            BODY_ROW_PAD_V + EDGE_ROW_EXTRA_V
        } else {
            BODY_ROW_PAD_V
        };
        let bottom_pad = if ri + 1 == row_len {
            BODY_ROW_PAD_V + EDGE_ROW_EXTRA_V
        } else {
            BODY_ROW_PAD_V
        };
        let mut rrow = row![].spacing(0).align_y(Alignment::Start);
        for (ci, &cw) in col_widths.iter().enumerate() {
            let cell_raw = r.get(ci).map(String::as_str).unwrap_or("");
            let pad_left = if ci == 0 { FIRST_COL_PAD_LEFT } else { 0.0 };
            let inner_w = (cw - pad_left - COL_GAP_RIGHT).max(40.0);
            let cell_el: Element<'a, Message> = match classify_cell_status(cell_raw) {
                CellStatus::Done(label) => {
                    let text_color = if label == "已实现" || label == "已完成" || label == "已验收" {
                        p.brand_deep
                    } else {
                        p.ink_2
                    };
                    let icon = container(ui_icon(UiIcon::Check, 13.0, rgba(p.brand)))
                        .padding(Padding {
                            top: 2.5,
                            ..Padding::ZERO
                        });
                    row![
                        icon,
                        render_rich_inline(
                            label,
                            12.2,
                            18.0,
                            (inner_w - 19.0).max(28.0),
                            text_color,
                            p,
                            cache,
                            on_link,
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Start)
                    .into()
                }
                CellStatus::Todo(label) => {
                    let ring_color = rgba(p.ink_4);
                    let ring = container(
                        container(space())
                            .width(Length::Fixed(9.5))
                            .height(Length::Fixed(9.5))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(Color::TRANSPARENT)),
                                border: Border {
                                    color: ring_color,
                                    width: 1.3,
                                    radius: 999.0.into(),
                                },
                                shadow: Shadow::default(),
                                ..container::Style::default()
                            }),
                    )
                    .padding(Padding {
                        top: 4.0,
                        left: 1.5,
                        right: 1.5,
                        bottom: 0.0,
                    });
                    row![
                        ring,
                        render_rich_inline(
                            label,
                            12.0,
                            18.0,
                            (inner_w - 19.0).max(28.0),
                            p.ink_3,
                            p,
                            cache,
                            on_link,
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Start)
                    .into()
                }
                CellStatus::Plain(label) => {
                    let base_color = if ci == 0 { p.ink_1 } else { p.ink_2 };
                    let has_markup = label.contains('*')
                        || label.contains('`')
                        || label.contains('$')
                        || label.contains('[');
                    if has_markup {
                        render_rich_inline(label, 12.2, 18.0, inner_w, base_color, p, cache, on_link)
                    } else {
                        let weight = if ci == 0 {
                            CosmicWeight::MEDIUM
                        } else {
                            CosmicWeight::NORMAL
                        };
                        cache.render_selectable_text(
                            label,
                            12.2,
                            18.0,
                            inner_w,
                            base_color,
                            weight,
                            false,
                        )
                    }
                }
            };

            rrow = rrow.push(
                container(cell_el)
                    .width(Length::Fixed(cw))
                    .padding(Padding {
                        top: top_pad,
                        right: COL_GAP_RIGHT,
                        bottom: bottom_pad,
                        left: pad_left,
                    }),
            );
        }
        tcol = tcol.push(rrow);
    }

    // Bottom closing rule (1px crisp booktabs rule).
    if row_len > 0 {
        tcol = tcol.push(
            container(space())
                .width(Length::Fixed(table_total_w))
                .height(Length::Fixed(1.0))
                .style(move |_| flat_surface(surface.table_bottom_rule, 0.0.into())),
        );
    }

    if table_total_w > target_w + 1.0 {
        crate::theme::paper_scroll_x(
            tcol.padding(Padding {
                bottom: 6.0,
                ..Padding::ZERO
            }),
            p,
        )
        .width(Length::Fixed(target_w))
        .into()
    } else {
        container(tcol)
            .width(Length::Shrink)
            .padding(Padding {
                top: 2.0,
                bottom: 4.0,
                ..Padding::ZERO
            })
            .into()
    }
}

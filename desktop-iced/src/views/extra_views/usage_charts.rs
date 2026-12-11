//! Native `iced::widget::canvas` charts for Settings -> Usage Statistics:
//! - Donut / Pie chart for share proportions (`按模型` / `Token 构成`)
//! - Stacked Bar chart for actual token volume (`每日用量` / `各模型`)

use crate::kernel::{
    UsageBarMode, UsagePieMode, UsageStatsReport, format_costs_joined, format_currency_amount,
    format_tokens_compact, format_u64_commas,
};
use crate::state::Message;
use crate::theme::{Palette, flat_button, flat_surface, rgba};
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::mouse;
use iced::widget::canvas::{self, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, space, stack, text};
use iced::{Alignment, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme};
use std::f32::consts::{FRAC_PI_2, TAU};

const SLICE_PALETTE_EXTRA: [Color; 5] = [
    Color::from_rgb(0.22, 0.74, 0.97), // Sky #38BDF8
    Color::from_rgb(0.96, 0.62, 0.04), // Amber #F59E0B
    Color::from_rgb(0.55, 0.36, 0.96), // Violet #8B5CF6
    Color::from_rgb(0.94, 0.41, 0.41), // Coral #EF6868
    Color::from_rgb(0.58, 0.64, 0.72), // Slate #94A3B8
];

#[derive(Clone, Debug)]
struct PieSlice {
    label: String,
    sub: String,
    value: u64,
    pct: f64,
    color: Color,
}

#[derive(Clone, Debug)]
struct BarEntry {
    label: String,
    sub_label: Option<String>,
    cached: u64,
    uncached: u64,
    output: u64,
    total: u64,
}

pub(super) fn view_usage_charts_row<'a>(
    report: &'a UsageStatsReport,
    pie_mode: UsagePieMode,
    bar_mode: UsageBarMode,
    p: Palette,
) -> Element<'a, Message> {
    let left = pie_chart_card(report, pie_mode, p);
    let right = bar_chart_card(report, bar_mode, p);
    row![left, right]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

fn pie_chart_card<'a>(
    report: &'a UsageStatsReport,
    mode: UsagePieMode,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand = rgba(p.brand);
    let ochre = rgba(p.ochre);
    let neutral = rgba(p.ink_3);
    let write_color = SLICE_PALETTE_EXTRA[0];

    let slices = build_pie_slices(report, mode, brand, ochre, neutral, write_color);

    let mut switcher = row![].spacing(3).align_y(Alignment::Center);
    for option in UsagePieMode::ALL {
        let active = mode == option;
        switcher = switcher.push(
            button(
                text(option.label())
                    .size(11.0)
                    .font(if active { semibold_font() } else { ui_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if active { ink1 } else { ink2 }),
            )
            .padding(Padding::from([3, 8]))
            .style(flat_button(
                if active { p.bg_tint_solid } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                7.0.into(),
            ))
            .on_press(Message::SelectUsagePieMode(option)),
        );
    }
    let switcher_box = container(switcher)
        .padding(2)
        .style(move |_| flat_surface(p.bg_paper, 9.0.into()));

    let pie_title = match mode {
        UsagePieMode::ByModel => "用量占比 · 按模型",
        UsagePieMode::ByComposition => "用量占比 · Token 构成",
    };

    let header = row![
        typo::title(pie_title, TitleLevel::H4, p),
        space::horizontal(),
        switcher_box,
    ]
    .align_y(Alignment::Center);

    let donut_size = 142.0;
    let donut_canvas = canvas::Canvas::new(DonutChartCanvas {
        slices: slices.clone(),
        track_color: p.bg_paper,
    })
    .width(Length::Fixed(donut_size))
    .height(Length::Fixed(donut_size));

    let center_overlay = container(
        column![
            text(format_tokens_compact(report.total_tokens))
                .size(15.5)
                .font(mono_font())
                .color(ink1),
            text("总 Token")
                .size(10.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        ]
        .spacing(2)
        .align_x(Alignment::Center),
    )
    .width(Length::Fixed(donut_size))
    .height(Length::Fixed(donut_size))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center);

    let donut_stack: Element<'a, Message> = stack![donut_canvas, center_overlay].into();

    let mut legend = column![].spacing(7).width(Length::Fill);
    if slices.is_empty() {
        legend = legend.push(
            text("当前时间范围暂无数据")
                .size(12.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    } else {
        for slice in &slices {
            legend = legend.push(
                column![
                    row![
                        leaf_dot(8.0, slice.color),
                        text(clip_label(&slice.label, 18))
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink1),
                        space::horizontal(),
                        text(format!("{:.1}%", slice.pct))
                            .size(11.5)
                            .font(mono_font())
                            .color(ink1),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    row![
                        space::horizontal().width(Length::Fixed(14.0)),
                        text(slice.sub.clone())
                            .size(10.5)
                            .font(mono_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    ],
                ]
                .spacing(1),
            );
        }
    }

    let chart_body = row![donut_stack, legend]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let mut cost_badges = row![].spacing(6).align_y(Alignment::Center);
    for c in &report.costs {
        let label = format!(
            "{} {}",
            c.currency,
            format_currency_amount(&c.currency, c.amount)
        );
        cost_badges = cost_badges.push(
            container(
                text(label)
                    .size(10.5)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            )
            .padding(Padding::from([2, 7]))
            .style(move |_| flat_surface(p.bg_paper, 7.0.into())),
        );
    }

    let mut col = column![header, chart_body].spacing(12).height(Length::Fill);
    col = col.push(space::vertical());
    if !report.costs.is_empty() {
        col = col.push(
            row![
                text("分币种")
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                cost_badges,
                space::horizontal(),
                text(format!("{} tokens", format_u64_commas(report.total_tokens)))
                    .size(10.5)
                    .font(mono_font())
                    .color(ink2),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    container(col)
        .width(Length::FillPortion(10))
        .height(Length::Fixed(254.0))
        .padding(Padding::from([12, 14]))
        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
        .into()
}

fn bar_chart_card<'a>(
    report: &'a UsageStatsReport,
    mode: UsageBarMode,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand = rgba(p.brand);
    let ochre = rgba(p.ochre);
    let neutral = rgba(p.ink_3);

    let entries = build_bar_entries(report, mode);

    let mut switcher = row![].spacing(3).align_y(Alignment::Center);
    for option in UsageBarMode::ALL {
        let active = mode == option;
        switcher = switcher.push(
            button(
                text(option.label())
                    .size(11.0)
                    .font(if active { semibold_font() } else { ui_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if active { ink1 } else { ink2 }),
            )
            .padding(Padding::from([3, 8]))
            .style(flat_button(
                if active { p.bg_tint_solid } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                7.0.into(),
            ))
            .on_press(Message::SelectUsageBarMode(option)),
        );
    }
    let switcher_box = container(switcher)
        .padding(2)
        .style(move |_| flat_surface(p.bg_paper, 9.0.into()));

    let bar_title = match mode {
        UsageBarMode::Daily => format!("实际用量 · {}", report.bar_granularity_label()),
        UsageBarMode::ByModel => "实际用量 · 按模型".to_owned(),
    };

    let header = row![
        typo::title(bar_title, TitleLevel::H4, p),
        space::horizontal(),
        switcher_box,
    ]
    .align_y(Alignment::Center);

    let has_data = entries.iter().any(|e| e.total > 0);
    let chart_widget: Element<'a, Message> = if !has_data {
        container(
            text("当前时间范围暂无用量记录")
                .size(12.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        )
        .width(Length::Fill)
        .height(Length::Fixed(166.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else {
        canvas::Canvas::new(UsageBarChartCanvas {
            entries,
            cached_color: brand,
            uncached_color: neutral,
            output_color: ochre,
            grid_color: Color {
                a: 0.22,
                ..rgba(p.ink_4)
            },
            label_color: ink2,
            value_color: ink1,
        })
        .width(Length::Fill)
        .height(Length::Fixed(166.0))
        .into()
    };

    let legend = row![
        row![
            leaf_dot(7.0, brand),
            text("缓存读取").size(10.5).shaping(text::Shaping::Advanced).color(ink2),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        row![
            leaf_dot(7.0, neutral),
            text("未命中输入").size(10.5).shaping(text::Shaping::Advanced).color(ink2),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        row![
            leaf_dot(7.0, ochre),
            text("输出").size(10.5).shaping(text::Shaping::Advanced).color(ink2),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        space::horizontal(),
        text("单位：Tokens")
            .size(10.5)
            .font(mono_font())
            .shaping(text::Shaping::Advanced)
            .color(ink2),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let col = column![header, chart_widget, space::vertical(), legend]
        .spacing(8)
        .height(Length::Fill);

    container(col)
        .width(Length::FillPortion(11))
        .height(Length::Fixed(254.0))
        .padding(Padding::from([12, 14]))
        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
        .into()
}

fn build_pie_slices(
    report: &UsageStatsReport,
    mode: UsagePieMode,
    brand: Color,
    ochre: Color,
    neutral: Color,
    write_color: Color,
) -> Vec<PieSlice> {
    let total = report.total_tokens;
    if total == 0 {
        return Vec::new();
    }
    match mode {
        UsagePieMode::ByModel => {
            let mut palette = Vec::with_capacity(6);
            palette.push(brand);
            palette.extend_from_slice(&SLICE_PALETTE_EXTRA);

            let mut out = Vec::new();
            let top_n = 4usize;
            for (idx, m) in report.models.iter().take(top_n).enumerate() {
                if m.total_tokens == 0 {
                    continue;
                }
                let pct = m.total_tokens as f64 / total as f64 * 100.0;
                let duplicate_model =
                    report.models.iter().filter(|x| x.model == m.model).count() > 1;
                let mut sub_parts = Vec::new();
                if duplicate_model {
                    sub_parts.push(m.provider.clone());
                }
                sub_parts.push(format_tokens_compact(m.total_tokens));
                if !m.costs.is_empty() {
                    sub_parts.push(format_costs_joined(&m.costs));
                }
                out.push(PieSlice {
                    label: m.model.clone(),
                    sub: sub_parts.join(" · "),
                    value: m.total_tokens,
                    pct,
                    color: palette[idx % palette.len()],
                });
            }
            if report.models.len() > top_n {
                let rest: u64 = report.models[top_n..]
                    .iter()
                    .map(|m| m.total_tokens)
                    .sum();
                if rest > 0 {
                    out.push(PieSlice {
                        label: format!("其他 {} 个路由", report.models.len() - top_n),
                        sub: format_tokens_compact(rest),
                        value: rest,
                        pct: rest as f64 / total as f64 * 100.0,
                        color: SLICE_PALETTE_EXTRA[4],
                    });
                }
            }
            out
        }
        UsagePieMode::ByComposition => {
            let raw = [
                ("缓存读取", report.cached_tokens, brand),
                ("未命中输入", report.uncached_input_tokens, neutral),
                ("输出 Token", report.output_tokens, ochre),
                ("缓存写入", report.cache_write_tokens, write_color),
            ];
            raw.into_iter()
                .filter(|(_, v, _)| *v > 0)
                .map(|(label, value, color)| PieSlice {
                    label: label.to_owned(),
                    sub: format_tokens_compact(value),
                    value,
                    pct: value as f64 / total as f64 * 100.0,
                    color,
                })
                .collect()
        }
    }
}

fn build_bar_entries(report: &UsageStatsReport, mode: UsageBarMode) -> Vec<BarEntry> {
    match mode {
        UsageBarMode::Daily => {
            if !report.series.is_empty() {
                let cap = if report.effective_granularity() == "hour" {
                    24
                } else {
                    12
                };
                let skip = report.series.len().saturating_sub(cap);
                return report
                    .series
                    .iter()
                    .skip(skip)
                    .map(|b| {
                        let uncached = b.input_tokens.saturating_sub(b.cached_tokens);
                        BarEntry {
                            label: b.short_label.clone(),
                            sub_label: None,
                            cached: b.cached_tokens,
                            uncached,
                            output: b.output_tokens,
                            total: b.total_tokens,
                        }
                    })
                    .collect();
            }
            // Fallback for older backends that only return `daily` (newest-first).
            let mut items: Vec<BarEntry> = report
                .daily
                .iter()
                .take(10)
                .map(|d| {
                    let uncached = d.input_tokens.saturating_sub(d.cached_tokens);
                    let short_date = d.date.get(5..).unwrap_or(&d.date).to_owned();
                    BarEntry {
                        label: short_date,
                        sub_label: None,
                        cached: d.cached_tokens,
                        uncached,
                        output: d.output_tokens,
                        total: d.total_tokens,
                    }
                })
                .collect();
            items.reverse();
            items
        }
        UsageBarMode::ByModel => report
            .models
            .iter()
            .take(6)
            .map(|m| {
                let uncached = m.input_tokens.saturating_sub(m.cached_tokens);
                let duplicate = report.models.iter().filter(|x| x.model == m.model).count() > 1;
                BarEntry {
                    label: m.model.clone(),
                    sub_label: duplicate.then(|| m.provider.clone()),
                    cached: m.cached_tokens,
                    uncached,
                    output: m.output_tokens,
                    total: m.total_tokens,
                }
            })
            .collect(),
    }
}

fn clip_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn format_axis_tokens(value: u64) -> String {
    let fmt = |n: f64, suffix: &str| {
        if (n - n.round()).abs() < 0.05 {
            format!("{}{suffix}", n.round() as u64)
        } else {
            format!("{n:.1}{suffix}")
        }
    };
    if value >= 1_000_000_000 {
        fmt(value as f64 / 1_000_000_000.0, "B")
    } else if value >= 1_000_000 {
        fmt(value as f64 / 1_000_000.0, "M")
    } else if value >= 1_000 {
        fmt(value as f64 / 1_000.0, "K")
    } else {
        value.to_string()
    }
}

fn nice_axis_max(max_val: u64) -> u64 {
    if max_val == 0 {
        return 12;
    }
    let exp = (max_val as f64).log10().floor().max(0.0);
    let mag = 10f64.powf(exp);
    let norm = max_val as f64 / mag;
    // Choose multiples of 3 so 3-interval Y-axis ticks stay clean (e.g. 0 / 50M / 100M / 150M, 0 / 400M / 800M / 1.2B).
    let nice = if norm <= 1.2 {
        1.2
    } else if norm <= 1.5 {
        1.5
    } else if norm <= 1.8 {
        1.8
    } else if norm <= 2.4 {
        2.4
    } else if norm <= 3.0 {
        3.0
    } else if norm <= 4.5 {
        4.5
    } else if norm <= 6.0 {
        6.0
    } else if norm <= 7.5 {
        7.5
    } else if norm <= 9.0 {
        9.0
    } else {
        12.0
    };
    (nice * mag).ceil() as u64
}

struct DonutChartCanvas {
    slices: Vec<PieSlice>,
    track_color: Color,
}

impl canvas::Program<Message> for DonutChartCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let outer_r = (bounds.width.min(bounds.height) * 0.5 - 4.0).max(16.0);
        let inner_r = outer_r * 0.58;

        if self.slices.is_empty() {
            let ring = donut_sector_path(Point::new(cx, cy), outer_r, inner_r, -FRAC_PI_2, TAU);
            frame.fill(&ring, self.track_color);
            return vec![frame.into_geometry()];
        }

        let total: f64 = self.slices.iter().map(|s| s.value as f64).sum();
        if total <= 0.0 {
            return vec![frame.into_geometry()];
        }

        // Guarantee tiny non-zero slices remain visible (>= 4 deg) while summing to TAU.
        let min_rad = 4.0_f32.to_radians();
        let mut raw_angles: Vec<f32> = self
            .slices
            .iter()
            .map(|s| ((s.value as f64 / total) as f32 * TAU).max(min_rad))
            .collect();
        let sum_raw: f32 = raw_angles.iter().sum();
        if sum_raw > 0.0 {
            let scale = TAU / sum_raw;
            for a in &mut raw_angles {
                *a *= scale;
            }
        }

        let gap = if self.slices.len() > 1 {
            1.6_f32.to_radians()
        } else {
            0.0
        };
        let mut angle = -FRAC_PI_2;
        for (slice, sweep) in self.slices.iter().zip(raw_angles.into_iter()) {
            let draw_sweep = (sweep - gap).max(0.02);
            let path = donut_sector_path(
                Point::new(cx, cy),
                outer_r,
                inner_r,
                angle + gap * 0.5,
                draw_sweep,
            );
            frame.fill(&path, slice.color);
            angle += sweep;
        }

        vec![frame.into_geometry()]
    }
}

fn donut_sector_path(
    center: Point,
    outer_r: f32,
    inner_r: f32,
    start_angle: f32,
    sweep: f32,
) -> Path {
    let steps = ((sweep / 0.05).ceil() as usize).clamp(8, 128);
    Path::new(|b| {
        let p0 = Point::new(
            center.x + outer_r * start_angle.cos(),
            center.y + outer_r * start_angle.sin(),
        );
        b.move_to(p0);
        for i in 1..=steps {
            let a = start_angle + sweep * (i as f32 / steps as f32);
            b.line_to(Point::new(
                center.x + outer_r * a.cos(),
                center.y + outer_r * a.sin(),
            ));
        }
        for i in (0..=steps).rev() {
            let a = start_angle + sweep * (i as f32 / steps as f32);
            b.line_to(Point::new(
                center.x + inner_r * a.cos(),
                center.y + inner_r * a.sin(),
            ));
        }
        b.close();
    })
}

struct UsageBarChartCanvas {
    entries: Vec<BarEntry>,
    cached_color: Color,
    uncached_color: Color,
    output_color: Color,
    grid_color: Color,
    label_color: Color,
    value_color: Color,
}

impl canvas::Program<Message> for UsageBarChartCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let has_sub_labels = self.entries.iter().any(|e| e.sub_label.is_some());
        let left_pad = 44.0_f32;
        let right_pad = 10.0_f32;
        let top_pad = 18.0_f32;
        let bottom_pad = if has_sub_labels { 32.0_f32 } else { 22.0_f32 };
        let plot_w = (bounds.width - left_pad - right_pad).max(40.0);
        let plot_h = (bounds.height - top_pad - bottom_pad).max(40.0);
        let baseline_y = top_pad + plot_h;

        let raw_max = self.entries.iter().map(|e| e.total).max().unwrap_or(0);
        let y_max = nice_axis_max(((raw_max as f64) * 1.15).ceil() as u64).max(1);

        // Horizontal gridlines & Y-axis ticks (0%, 33%, 67%, 100%).
        let ticks = 3usize;
        for t in 0..=ticks {
            let frac = t as f32 / ticks as f32;
            let y = baseline_y - plot_h * frac;
            let line = Path::line(Point::new(left_pad, y), Point::new(left_pad + plot_w, y));
            frame.stroke(&line, Stroke::default().with_width(1.0).with_color(self.grid_color));

            let tick_val = ((y_max as f64) * frac as f64).round() as u64;
            let label = if t == 0 {
                "0".to_owned()
            } else {
                format_axis_tokens(tick_val)
            };
            frame.fill_text(canvas::Text {
                content: label,
                position: Point::new(left_pad - 6.0, y),
                color: self.label_color,
                size: 10.0.into(),
                font: mono_font(),
                align_x: iced::widget::text::Alignment::Right,
                align_y: iced::alignment::Vertical::Center,
                ..canvas::Text::default()
            });
        }

        let count = self.entries.len().max(1);
        let slot_w = plot_w / count as f32;
        let dense = count > 12;
        let bar_w = if dense {
            (slot_w * 0.64).clamp(6.0, 14.0)
        } else {
            (slot_w * 0.54).clamp(14.0, 42.0)
        };
        let x_stride = if count > 16 {
            3usize
        } else if count > 10 {
            2usize
        } else {
            1usize
        };

        // Choose non-overlapping value label indices (prioritizing tallest bars so peaks stay labeled).
        let mut ranked: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.total > 0)
            .map(|(i, _)| i)
            .collect();
        ranked.sort_by(|&a, &b| self.entries[b].total.cmp(&self.entries[a].total));
        let mut label_shown = vec![false; count];
        let mut placed_x: Vec<f32> = Vec::new();
        let min_label_gap = if dense { 36.0 } else { 28.0 };
        for idx in ranked {
            let cx = left_pad + slot_w * (idx as f32 + 0.5);
            if !dense || placed_x.iter().all(|&px| (px - cx).abs() >= min_label_gap) {
                label_shown[idx] = true;
                placed_x.push(cx);
            }
        }

        for (idx, entry) in self.entries.iter().enumerate() {
            let center_x = left_pad + slot_w * (idx as f32 + 0.5);
            let bar_x = center_x - bar_w * 0.5;
            let total_h = ((entry.total as f64 / y_max as f64) as f32 * plot_h)
                .clamp(if entry.total > 0 { 4.0 } else { 0.0 }, plot_h);

            if entry.total > 0 {
                let denom = entry.total.max(1) as f64;
                let mut h_cached = (entry.cached as f64 / denom) as f32 * total_h;
                let mut h_uncached = (entry.uncached as f64 / denom) as f32 * total_h;
                let mut h_output = (entry.output as f64 / denom) as f32 * total_h;

                // Keep tiny non-zero output/uncached caps visible (>= 2.5px).
                let min_seg = 2.5_f32.min(total_h * 0.25);
                if entry.output > 0 && h_output < min_seg {
                    let delta = min_seg - h_output;
                    h_output = min_seg;
                    if h_cached > delta + min_seg {
                        h_cached -= delta;
                    } else if h_uncached > delta + min_seg {
                        h_uncached -= delta;
                    }
                }
                if entry.uncached > 0 && h_uncached < min_seg {
                    let delta = min_seg - h_uncached;
                    h_uncached = min_seg;
                    if h_cached > delta + min_seg {
                        h_cached -= delta;
                    }
                }

                // Draw stacked from bottom to top; top segment gets gentle rounded cap.
                let mut cur_bottom = baseline_y;
                let layers = [
                    (h_cached, self.cached_color),
                    (h_uncached, self.uncached_color),
                    (h_output, self.output_color),
                ];
                let top_idx = layers.iter().rposition(|(h, _)| *h > 0.2);
                let top_radius = if dense { 2.5 } else { 4.0 };

                for (layer_idx, (h, color)) in layers.into_iter().enumerate() {
                    if h <= 0.2 {
                        continue;
                    }
                    let y = (cur_bottom - h).max(top_pad);
                    let actual_h = (cur_bottom - y).max(0.5);
                    let radius = if Some(layer_idx) == top_idx {
                        iced::border::Radius {
                            top_left: top_radius,
                            top_right: top_radius,
                            bottom_right: 0.0,
                            bottom_left: 0.0,
                        }
                    } else {
                        0.0.into()
                    };
                    let rect = Path::rounded_rectangle(
                        Point::new(bar_x, y),
                        Size::new(bar_w, actual_h),
                        radius,
                    );
                    frame.fill(&rect, color);
                    cur_bottom = y;
                }

                // Actual usage value above bar (collision-free in dense hourly mode).
                if label_shown[idx] {
                    frame.fill_text(canvas::Text {
                        content: format_tokens_compact(entry.total),
                        position: Point::new(center_x, (baseline_y - total_h - 4.0).max(8.0)),
                        color: self.value_color,
                        size: if dense { 9.5 } else { 10.0 }.into(),
                        font: mono_font(),
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: iced::alignment::Vertical::Bottom,
                        ..canvas::Text::default()
                    });
                }
            }

            // X-axis label under bar (width-aware stride & clip + optional provider subtitle).
            let show_x_tick = idx % x_stride == 0;
            if show_x_tick {
                let max_label_chars = if dense {
                    6
                } else {
                    (((slot_w - 8.0) / 6.2).floor() as usize).clamp(8, 22)
                };
                frame.fill_text(canvas::Text {
                    content: clip_label(&entry.label, max_label_chars),
                    position: Point::new(center_x, baseline_y + 5.0),
                    color: self.label_color,
                    size: 10.0.into(),
                    font: mono_font(),
                    align_x: iced::widget::text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Top,
                    ..canvas::Text::default()
                });
                if let Some(sub) = &entry.sub_label {
                    frame.fill_text(canvas::Text {
                        content: clip_label(sub, max_label_chars),
                        position: Point::new(center_x, baseline_y + 18.0),
                        color: Color {
                            a: 0.78,
                            ..self.label_color
                        },
                        size: 9.0.into(),
                        font: mono_font(),
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: iced::alignment::Vertical::Top,
                        ..canvas::Text::default()
                    });
                }
            }
        }

        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_axis_max_rounds_cleanly_and_pie_slices_sum_to_100() {
        assert_eq!(nice_axis_max(0), 12);
        assert_eq!(nice_axis_max(68_738_400), 75_000_000);
        assert_eq!(nice_axis_max(103_312_900), 120_000_000);
        assert_eq!(nice_axis_max(869_240_500), 900_000_000);
        assert_eq!(nice_axis_max(1_000_000_000), 1_200_000_000);

        let demo = UsageStatsReport::demo_sample();
        let slices = build_pie_slices(
            &demo,
            UsagePieMode::ByModel,
            Color::WHITE,
            Color::WHITE,
            Color::WHITE,
            Color::WHITE,
        );
        let pct_sum: f64 = slices.iter().map(|s| s.pct).sum();
        assert!((pct_sum - 100.0).abs() < 0.01, "expected ~100%, got {pct_sum}");

        let comp = build_pie_slices(
            &demo,
            UsagePieMode::ByComposition,
            Color::WHITE,
            Color::WHITE,
            Color::WHITE,
            Color::WHITE,
        );
        let comp_sum: f64 = comp.iter().map(|s| s.pct).sum();
        assert!((comp_sum - 100.0).abs() < 0.01, "expected ~100%, got {comp_sum}");

        let bars = build_bar_entries(&demo, UsageBarMode::Daily);
        assert_eq!(bars.len(), demo.series.len());
        // Chronological order: oldest first, newest last.
        assert!(bars.first().unwrap().label < bars.last().unwrap().label);

        let today = UsageStatsReport::demo_sample_for(crate::kernel::UsageRange::Today);
        assert_eq!(today.bar_granularity_label(), "按小时");
        let hour_bars = build_bar_entries(&today, UsageBarMode::Daily);
        assert_eq!(hour_bars.len(), 24);
        assert_eq!(hour_bars[0].label, "00");
        assert_eq!(hour_bars[23].label, "23");

        let week30 = UsageStatsReport::demo_sample_for(crate::kernel::UsageRange::Last30Days);
        assert_eq!(week30.bar_granularity_label(), "按周");
        let all_months = UsageStatsReport::demo_sample_for(crate::kernel::UsageRange::All);
        assert_eq!(all_months.bar_granularity_label(), "按月");
    }
}

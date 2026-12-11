//! Model usage, token, cost, and KV-cache statistics panel inside `SettingsModal`
//! (`SettingsTab::Usage`).

use crate::kernel::{
    ModelUsageItem, UsageBucketItem, UsageRange, UsageStatsReport, format_costs_joined,
    format_hms_utc8, format_tokens_compact, format_u64_commas,
};
use crate::state::*;
use crate::theme::*;
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length, Padding};

pub(super) fn view_usage_stats_tab<'a>(
    app: &'a AppRuntime,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let coral = rgba(p.coral);
    let state = &app.usage_stats;

    let mut range_bar = row![].spacing(4).align_y(Alignment::Center);
    for range in UsageRange::ALL {
        let active = state.range == range;
        range_bar = range_bar.push(
            button(
                text(range.label())
                    .size(11.5)
                    .font(if active { semibold_font() } else { ui_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if active { ink1 } else { ink2 }),
            )
            .padding(Padding::from([5, 10]))
            .style(flat_button(
                if active { p.bg_paper } else { Color::TRANSPARENT },
                p.bg_tint_hover,
                ink1,
                8.0.into(),
            ))
            .on_press_maybe((!state.loading || !active).then_some(Message::SelectUsageRange(range))),
        );
    }
    let range_pill = container(range_bar)
        .padding(3)
        .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into()));

    let refresh_btn = button(
        text(if state.loading { "统计中…" } else { "刷新" })
            .size(12.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    )
    .padding(Padding::from([6, 12]))
    .style(flat_button(
        p.bg_tint_solid,
        p.bg_tint_hover,
        ink1,
        10.0.into(),
    ))
    .on_press_maybe((!state.loading).then_some(Message::RefreshUsageStats));

    let header = row![
        column![
            typo::title("模型用量与费用统计", TitleLevel::H2, p),
            typo::secondary(
                "按真实模型回执汇总各模型 Token 消耗、费用支出与全局 KV 缓存命中率。",
                p,
            ),
        ]
        .spacing(4)
        .width(Length::Fill),
        range_pill,
        refresh_btn,
    ]
    .align_y(Alignment::Center)
    .spacing(10);

    let mut body = column![header].spacing(14);

    if let Some(err) = &state.last_error {
        body = body.push(
            container(
                row![
                    leaf_dot(7.0, coral),
                    text(format!("加载用量统计失败：{err}"))
                        .size(12.0)
                        .shaping(text::Shaping::Advanced)
                        .color(coral),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([10, 14]))
            .style(move |_| flat_surface(p.coral_soft, 12.0.into())),
        );
    }

    if let Some(report) = &state.report {
        body = body.push(summary_kpi_row(report, p));
        body = body.push(super::usage_charts::view_usage_charts_row(
            report,
            state.pie_mode,
            state.bar_mode,
            p,
        ));
        body = body.push(models_breakdown_card(report, p));
        body = body.push(period_breakdown_card(report, p));
        if report.generated_at_ms > 0 {
            let mut footer_parts = vec![format!("统计时间 {}", format_hms_utc8(report.generated_at_ms))];
            if report.unpriced_requests > 0 {
                footer_parts.push(format!(
                    "其中 {} 次请求未配置单价，未计入费用",
                    format_u64_commas(report.unpriced_requests)
                ));
            }
            body = body.push(
                text(footer_parts.join(" · "))
                    .size(11.0)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            );
        }
    } else if state.loading {
        body = body.push(
            container(
                row![
                    leaf_dot(7.0, brand),
                    text("正在汇总本地会话库中的模型用量与费用记录…")
                        .size(12.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([16, 18]))
            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
        );
    } else {
        body = body.push(
            container(
                text("连接本地内核后将自动汇总模型 Token、费用与缓存命中率。")
                    .size(12.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            )
            .width(Length::Fill)
            .padding(Padding::from([16, 18]))
            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
        );
    }

    paper_scroll(body, p).height(Length::Fill).into()
}

fn cache_rate_color(pct: f64, p: Palette) -> Color {
    if pct >= 70.0 {
        rgba(p.brand)
    } else if pct >= 40.0 {
        rgba(p.ochre)
    } else {
        rgba(p.ink_2)
    }
}

fn summary_kpi_row<'a>(report: &'a UsageStatsReport, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let hit_color = cache_rate_color(report.cache_hit_pct, p);

    let tokens_card = kpi_card(
        "总 Token 消耗",
        format_tokens_compact(report.total_tokens),
        format!(
            "输入 {} · 输出 {}",
            format_tokens_compact(report.input_tokens),
            format_tokens_compact(report.output_tokens),
        ),
        ink1,
        ink2,
        None,
        p,
    );

    let cost_headline = format_costs_joined(&report.costs);
    let cost_sub = format!(
        "{} 次请求 · {} 个会话",
        format_u64_commas(report.request_count),
        format_u64_commas(report.session_count),
    );
    let cost_card = kpi_card(
        "累计花费",
        cost_headline,
        cost_sub,
        if report.costs.is_empty() { ink2 } else { ink1 },
        ink2,
        None,
        p,
    );

    let cache_ratio = (report.cache_hit_pct / 100.0).clamp(0.0, 1.0) as f32;
    let cache_card = kpi_card(
        "总缓存命中率",
        format!("{:.1}%", report.cache_hit_pct),
        format!(
            "命中 {} / 输入 {}",
            format_tokens_compact(report.cached_tokens),
            format_tokens_compact(report.input_tokens),
        ),
        hit_color,
        ink2,
        Some((cache_ratio, hit_color)),
        p,
    );

    let avg_output = if report.request_count == 0 {
        0
    } else {
        report.output_tokens / report.request_count
    };
    let output_sub = if report.reasoning_tokens > 0 {
        format!(
            "思考 {} · 均 {}/次",
            format_tokens_compact(report.reasoning_tokens),
            format_tokens_compact(avg_output),
        )
    } else {
        format!(
            "均 {}/次 · 占总 {:.1}%",
            format_tokens_compact(avg_output),
            if report.total_tokens == 0 {
                0.0
            } else {
                report.output_tokens as f64 / report.total_tokens as f64 * 100.0
            },
        )
    };
    let output_card = kpi_card(
        "输出 Token",
        format_tokens_compact(report.output_tokens),
        output_sub,
        rgba(p.ochre),
        ink2,
        None,
        p,
    );

    row![tokens_card, cost_card, cache_card, output_card]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

fn kpi_card<'a>(
    label: &'static str,
    value: String,
    sub: String,
    value_color: Color,
    sub_color: Color,
    bar: Option<(f32, Color)>,
    p: Palette,
) -> Element<'a, Message> {
    let value_len = value.chars().count();
    let value_size = if value_len <= 10 {
        18.0
    } else if value_len <= 16 {
        15.0
    } else {
        13.0
    };
    let mut col = column![
        text(label)
            .size(11.5)
            .shaping(text::Shaping::Advanced)
            .color(sub_color),
        text(value)
            .size(value_size)
            .font(mono_font())
            .shaping(text::Shaping::Advanced)
            .color(value_color),
    ]
    .spacing(5)
    .height(Length::Fill);

    if let Some((ratio, fill_color)) = bar {
        col = col.push(progress_bar(ratio, fill_color, p, 5.0));
    }

    col = col.push(space::vertical()).push(
        text(sub)
            .size(11.0)
            .font(mono_font())
            .shaping(text::Shaping::Advanced)
            .color(sub_color),
    );

    container(col)
        .width(Length::FillPortion(1))
        .height(Length::Fixed(102.0))
        .padding(Padding::from([12, 14]))
        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
        .into()
}

fn progress_bar<'a>(ratio: f32, fill: Color, p: Palette, height: f32) -> Element<'a, Message> {
    let filled = (ratio.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let empty = 1000u16.saturating_sub(filled);
    let mut bar = row![].width(Length::Fill).height(Length::Fixed(height));
    if filled > 0 {
        bar = bar.push(
            container(space::horizontal())
                .width(Length::FillPortion(filled))
                .height(Length::Fill)
                .style(move |_| flat_surface(fill, 999.0.into())),
        );
    }
    if empty > 0 {
        bar = bar.push(
            container(space::horizontal())
                .width(Length::FillPortion(empty))
                .height(Length::Fill),
        );
    }
    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .clip(true)
        .style(move |_| flat_surface(p.bg_paper, 999.0.into()))
        .into()
}

fn models_breakdown_card<'a>(report: &'a UsageStatsReport, p: Palette) -> Element<'a, Message> {
    let ink2 = rgba(p.ink_2);

    let mut col = column![
        row![
            typo::title("按模型分布", TitleLevel::H4, p),
            space::horizontal(),
            text(format!("共 {} 个模型路由", report.models.len()))
                .size(11.5)
                .font(mono_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(8);

    if report.models.is_empty() {
        col = col.push(
            text("当前时间范围内暂无模型用量记录。")
                .size(12.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    } else {
        for item in &report.models {
            col = col.push(model_usage_row(item, report.total_tokens, p));
        }
    }

    container(col)
        .width(Length::Fill)
        .padding(Padding::from([12, 14]))
        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
        .into()
}

fn model_usage_row<'a>(
    item: &'a ModelUsageItem,
    grand_total_tokens: u64,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let hit_color = cache_rate_color(item.cache_hit_pct, p);
    let share_pct = if grand_total_tokens == 0 {
        0.0
    } else {
        item.total_tokens as f64 / grand_total_tokens as f64 * 100.0
    };

    let left = column![
        row![
            text(item.model.clone())
                .size(13.0)
                .font(semibold_font())
                .color(ink1),
            container(
                text(item.provider.clone())
                    .size(10.5)
                    .font(mono_font())
                    .color(ink1),
            )
            .padding(Padding::from([2, 7]))
            .style(move |_| flat_surface(p.bg_tint_solid, 6.0.into())),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(format!(
            "{} 次请求 · {} 个会话 · 占比 {:.1}%",
            format_u64_commas(item.request_count),
            format_u64_commas(item.session_count),
            share_pct,
        ))
        .size(11.0)
        .font(mono_font())
        .shaping(text::Shaping::Advanced)
        .color(ink2),
    ]
    .spacing(3)
    .width(Length::FillPortion(5));

    let middle = column![
        text(format!(
            "总 {} · 输入 {} / 输出 {}",
            format_tokens_compact(item.total_tokens),
            format_tokens_compact(item.input_tokens),
            format_tokens_compact(item.output_tokens),
        ))
        .size(11.5)
        .font(mono_font())
        .shaping(text::Shaping::Advanced)
        .color(ink1),
        row![
            text(format!(
                "缓存 {:.1}%（命中 {}）",
                item.cache_hit_pct,
                format_tokens_compact(item.cached_tokens),
            ))
            .size(11.0)
            .font(mono_font())
            .shaping(text::Shaping::Advanced)
            .color(hit_color),
            if item.reasoning_tokens > 0 {
                text(format!("· 思考 {}", format_tokens_compact(item.reasoning_tokens)))
                    .size(11.0)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2)
            } else {
                text("").size(11.0)
            },
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(3)
    .width(Length::FillPortion(5));

    let right = column![
        text(format_costs_joined(&item.costs))
            .size(13.0)
            .font(mono_font())
            .color(if item.costs.is_empty() { ink2 } else { ink1 }),
        text(if item.unpriced_requests > 0 {
            format!("{} 次未计价", item.unpriced_requests)
        } else {
            "全部已计价".to_owned()
        })
        .size(10.5)
        .shaping(text::Shaping::Advanced)
        .color(ink2),
    ]
    .spacing(2)
    .align_x(Alignment::End)
    .width(Length::FillPortion(2));

    container(
        row![left, middle, right]
            .spacing(12)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([10, 12]))
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
    .into()
}

fn period_breakdown_card<'a>(report: &'a UsageStatsReport, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);

    // Prefer period-matched `series` (non-empty buckets newest-first); fall back to `daily`.
    let active_rows: Vec<UsageBucketItem> = if !report.series.is_empty() {
        report
            .series
            .iter()
            .rev()
            .filter(|b| b.request_count > 0 || b.total_tokens > 0)
            .cloned()
            .collect()
    } else {
        report
            .daily
            .iter()
            .map(|d| UsageBucketItem {
                key: d.date.clone(),
                label: d.date.clone(),
                short_label: d.date.clone(),
                request_count: d.request_count,
                input_tokens: d.input_tokens,
                cached_tokens: d.cached_tokens,
                output_tokens: d.output_tokens,
                total_tokens: d.total_tokens,
                cache_hit_pct: d.cache_hit_pct,
                costs: d.costs.clone(),
            })
            .collect()
    };

    let mut col = column![
        row![
            typo::title(report.series_section_title(), TitleLevel::H4, p),
            space::horizontal(),
            text(format!(
                "共 {} {}",
                active_rows.len(),
                report.series_active_unit(),
            ))
            .size(11.5)
            .font(mono_font())
            .shaping(text::Shaping::Advanced)
            .color(ink2),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(6);

    if active_rows.is_empty() {
        col = col.push(
            text("当前周期暂无分段统计数据。")
                .size(12.0)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    } else {
        col = col.push(
            row![
                text(report.series_column_header())
                    .size(11.0)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2)
                    .width(Length::FillPortion(2)),
                container(text("请求").size(11.0).shaping(text::Shaping::Advanced).color(ink2))
                    .width(Length::FillPortion(1))
                    .align_x(Alignment::End),
                container(text("输入 / 输出").size(11.0).shaping(text::Shaping::Advanced).color(ink2))
                    .width(Length::FillPortion(3))
                    .align_x(Alignment::End),
                container(text("缓存命中率").size(11.0).shaping(text::Shaping::Advanced).color(ink2))
                    .width(Length::FillPortion(2))
                    .align_x(Alignment::End),
                container(text("费用").size(11.0).shaping(text::Shaping::Advanced).color(ink2))
                    .width(Length::FillPortion(3))
                    .align_x(Alignment::End),
            ]
            .spacing(10)
            .padding(Padding::from([2, 10])),
        );
        for bucket in active_rows {
            col = col.push(period_usage_row(bucket, p, ink1, ink2));
        }
    }

    container(col)
        .width(Length::Fill)
        .padding(Padding::from([12, 14]))
        .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
        .into()
}

fn period_usage_row<'a>(
    bucket: UsageBucketItem,
    p: Palette,
    ink1: Color,
    ink2: Color,
) -> Element<'a, Message> {
    let hit_color = cache_rate_color(bucket.cache_hit_pct, p);
    container(
        row![
            text(bucket.label)
                .size(11.5)
                .font(mono_font())
                .color(ink1)
                .width(Length::FillPortion(2)),
            container(
                text(format_u64_commas(bucket.request_count))
                    .size(11.5)
                    .font(mono_font())
                    .color(ink2),
            )
            .width(Length::FillPortion(1))
            .align_x(Alignment::End),
            container(
                text(format!(
                    "{} / {}",
                    format_tokens_compact(bucket.input_tokens),
                    format_tokens_compact(bucket.output_tokens),
                ))
                .size(11.5)
                .font(mono_font())
                .color(ink2),
            )
            .width(Length::FillPortion(3))
            .align_x(Alignment::End),
            container(
                text(format!("{:.1}%", bucket.cache_hit_pct))
                    .size(11.5)
                    .font(mono_font())
                    .color(hit_color),
            )
            .width(Length::FillPortion(2))
            .align_x(Alignment::End),
            container(
                text(format_costs_joined(&bucket.costs))
                    .size(11.5)
                    .font(mono_font())
                    .color(ink1),
            )
            .width(Length::FillPortion(3))
            .align_x(Alignment::End),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([7, 10]))
    .style(move |_| flat_surface(p.bg_paper, 8.0.into()))
    .into()
}

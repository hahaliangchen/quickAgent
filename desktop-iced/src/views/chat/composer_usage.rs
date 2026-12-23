use crate::state::Message;
use crate::theme::{Palette, capsule_cut_radius, flat_surface, rgba};
use crate::views::mono_font;
use crate::widgets::context_ring;
use iced::widget::{container, row, text};
use iced::{Alignment, Color, Element};

use super::composer::composer_tip;

fn format_tokens_k(value: u64) -> String {
    if value >= 10_000 {
        format!("{}k", (value as f64 / 1000.0).round() as u64)
    } else if value >= 1_000 {
        format!("{:.1}k", value as f64 / 1000.0)
    } else {
        value.to_string()
    }
}

/// Shared Context Usage + Cache Hit + Session Billing pill (used by Main Composer, Side CodeChatDock, and Observer).
pub fn view_context_usage_pill<'a>(
    ctx: &crate::kernel::ContextUsageSummary,
    p: Palette,
    ring_track: Color,
    compact: bool,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand = rgba(p.brand);
    let coral = rgba(p.coral);
    let ochre = rgba(p.ochre);

    let ratio = if ctx.budget > 0 {
        ctx.used as f32 / ctx.budget as f32
    } else {
        ctx.percent as f32 / 100.0
    };
    let ring_color = if ratio >= 0.85 {
        coral
    } else if ratio >= 0.60 {
        ochre
    } else {
        brand
    };
    let mut tip_parts = vec![format!(
        "{} {} / {} tokens ({}%)",
        if ratio >= 0.85 {
            "上下文快满了：已用"
        } else {
            "上下文已用"
        },
        format_tokens_k(ctx.used),
        format_tokens_k(ctx.budget),
        ctx.percent
    )];
    if let Some(hit) = ctx.cache_hit_rate {
        tip_parts.push(format!("缓存命中 {hit}%"));
    }
    if ctx.cache_read_tokens > 0 {
        tip_parts.push(format!("缓存读取 {}", format_tokens_k(ctx.cache_read_tokens)));
    }
    if ctx.cache_write_tokens > 0 {
        tip_parts.push(format!("缓存写入 {}", format_tokens_k(ctx.cache_write_tokens)));
    }
    if ctx.input_tokens > 0 || ctx.output_tokens > 0 {
        tip_parts.push(format!(
            "输入 {} / 输出 {}",
            format_tokens_k(ctx.input_tokens),
            format_tokens_k(ctx.output_tokens)
        ));
    }
    if let Some(cost_str) = ctx.formatted_session_cost() {
        tip_parts.push(format!("会话累计费用 {cost_str}"));
        if ctx.retired_usd > 0.0 || ctx.retired_cny > 0.0 {
            tip_parts.push(format!("当前分支 {}（累计含回退前费用）", ctx.formatted_branch_cost().unwrap_or_else(|| "0".into())));
        }
    }
    if let Some(latest_str) = ctx.formatted_latest_cost() {
        tip_parts.push(format!("最近一步费用 {latest_str}"));
    }

    let pill_bg = if ratio >= 0.85 {
        p.coral_soft
    } else if ratio >= 0.60 {
        p.ochre_soft
    } else {
        p.bg_paper
    };
    let pct_color = if ratio >= 0.85 {
        coral
    } else if ratio >= 0.60 {
        ochre
    } else {
        ink1
    };
    let pct_display = if ctx.budget > 0 {
        (ratio.clamp(0.0, 1.0) * 100.0).round() as u8
    } else {
        ctx.percent.min(100)
    };
    let font_sz = if compact { 10.5 } else { 11.5 };

    let mut ctx_row = row![context_ring(ratio, ring_track, ring_color)]
        .spacing(if compact { 4 } else { 6 })
        .align_y(Alignment::Center);

    if !compact && ctx.cache_hit_rate.is_none() && ctx.formatted_session_cost().is_none() {
        ctx_row = ctx_row.push(
            text("上下文")
                .size(font_sz)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    }
    ctx_row = ctx_row.push(
        text(format!("{pct_display}%"))
            .size(font_sz)
            .font(mono_font())
            .color(pct_color),
    );
    if let Some(hit) = ctx.cache_hit_rate {
        ctx_row = ctx_row.push(text("·").size(font_sz).color(rgba(p.ink_4)));
        if compact {
            ctx_row = ctx_row.push(
                text(format!("{hit}%"))
                    .size(font_sz)
                    .font(mono_font())
                    .color(ink1),
            );
        } else {
            ctx_row = ctx_row.push(
                row![
                    text("缓存")
                        .size(font_sz)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                    text(format!("{hit}%"))
                        .size(font_sz)
                        .font(mono_font())
                        .color(ink1),
                ]
                .spacing(3)
                .align_y(Alignment::Center),
            );
        }
    }
    if let Some(cost_str) = ctx.formatted_session_cost() {
        ctx_row = ctx_row
            .push(text("·").size(font_sz).color(rgba(p.ink_4)))
            .push(
                text(cost_str)
                    .size(font_sz)
                    .font(mono_font())
                    .color(ink1),
            );
    }

    let ctx_pill = container(ctx_row)
        .padding(if compact { [3, 7] } else { [4, 9] })
        .style(move |_| flat_surface(pill_bg, capsule_cut_radius()));
    composer_tip(ctx_pill, tip_parts.join(" · "), p)
}

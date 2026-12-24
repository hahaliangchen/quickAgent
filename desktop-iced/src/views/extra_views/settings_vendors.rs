//! Fixed official vendor cards + relay-decoupled provider management for Settings -> Models.

use crate::kernel::{FullSettingsData, ModelPresetInfo, ProviderEntry};
use crate::state::{AppRuntime, EditableProvider, Message, ProviderField};
use crate::theme::{
    Palette, borderless_input, capsule_cut_radius, flat_button, flat_surface, paper_scroll,
    paper_scroll_x, rgba,
};
use crate::views::typography::{self as typo, TextTone, TitleLevel};
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

struct FixedVendorMeta {
    id: &'static str,
    label: &'static str,
    short: &'static str,
    default_url: &'static str,
}

const FIXED_VENDORS: [FixedVendorMeta; 6] = [
    FixedVendorMeta {
        id: "openai",
        label: "OpenAI (GPT)",
        short: "OpenAI",
        default_url: "https://api.openai.com/v1",
    },
    FixedVendorMeta {
        id: "deepseek",
        label: "DeepSeek",
        short: "DeepSeek",
        default_url: "https://api.deepseek.com/anthropic",
    },
    FixedVendorMeta {
        id: "google",
        label: "Google Gemini",
        short: "Gemini",
        default_url: "https://generativelanguage.googleapis.com/v1beta",
    },
    FixedVendorMeta {
        id: "anthropic",
        label: "Anthropic (Claude)",
        short: "Anthropic",
        default_url: "https://api.anthropic.com/v1",
    },
    FixedVendorMeta {
        id: "moonshot",
        label: "Moonshot (Kimi)",
        short: "Kimi",
        default_url: "https://api.moonshot.cn/v1",
    },
    FixedVendorMeta {
        id: "qwen",
        label: "Qwen (通义)",
        short: "Qwen",
        default_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    },
];

fn vendor_meta(vendor_id: &str) -> Option<&'static FixedVendorMeta> {
    FIXED_VENDORS
        .iter()
        .find(|v| v.id.eq_ignore_ascii_case(vendor_id))
}

fn official_url_for<'a>(fs: &'a FullSettingsData, vendor_id: &str) -> Option<&'a str> {
    fs.vendor_presets
        .iter()
        .find(|v| v.id.eq_ignore_ascii_case(vendor_id))
        .map(|v| v.default_base_url.as_str())
        .or_else(|| vendor_meta(vendor_id).map(|v| v.default_url))
}

fn url_host_key(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let (scheme, rest) = trimmed.split_once("://")?;
    let host_port = rest.split('/').next()?.trim();
    if host_port.is_empty() {
        return None;
    }
    Some((scheme.to_owned(), host_port.to_owned()))
}

fn is_url_relay(official_url: &str, actual_url: &str, vendor_id: &str) -> bool {
    let actual = actual_url.trim().trim_end_matches('/').to_ascii_lowercase();
    let official = official_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if actual.is_empty() || official.is_empty() {
        return false;
    }
    if vendor_id.eq_ignore_ascii_case("moonshot")
        && (actual.contains("api.moonshot.cn") || actual.contains("api.moonshot.ai"))
    {
        return false;
    }
    match (url_host_key(&actual), url_host_key(&official)) {
        (Some(a), Some(o)) => a != o,
        _ => actual != official,
    }
}

fn effective_vendor_id<'a>(pr: &'a EditableProvider, saved: Option<&'a ProviderEntry>) -> Option<&'a str> {
    let raw = pr.preset_vendor.trim();
    if raw.eq_ignore_ascii_case("custom") || raw.eq_ignore_ascii_case("none") {
        return None;
    }
    if !raw.is_empty() {
        return Some(raw);
    }
    saved.and_then(|s| s.preset_vendor.as_deref())
}

pub(super) fn format_ctx_short(tokens: usize) -> String {
    if tokens >= 1_000_000 {
        if tokens % 1_000_000 == 0 {
            format!("{}M", tokens / 1_000_000)
        } else {
            format!(
                "{}M",
                format!("{:.2}", tokens as f64 / 1_000_000.0)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
            )
        }
    } else if tokens >= 1_000 {
        format!("{}K", tokens / 1_000)
    } else {
        format!("{tokens}")
    }
}

pub(super) fn view_models_tab(app: &AppRuntime, p: Palette) -> Element<'_, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let mut mcol = column![
        row![
            column![
                typo::title("模型与提供商", TitleLevel::H2, p),
                typo::secondary(
                    "选择官方厂商即可自动对齐上下文、思考等级与参考单价；接口地址可自由改为中转站 URL。",
                    p,
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
            button(
                text("AI 补查计费")
                    .size(11.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([6, 11])
            .style(flat_button(
                p.bg_paper,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::SettingsResearchPricing(None)),
            button(
                text("+ 自定义提供商")
                    .size(11.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([6, 12])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::SettingsAddProvider),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ]
    .spacing(if app.settings_draft.editing_provider_idx.is_some() {
        12
    } else {
        18
    });

    if let Some(fs) = &app.full_settings {
        let orch_provider_label = fs
            .bundled_provider
            .as_ref()
            .filter(|bp| bp.id == fs.orchestrator_provider)
            .map(|bp| bp.display_name.as_str())
            .or_else(|| {
                fs.providers
                    .iter()
                    .find(|pr| pr.id == fs.orchestrator_provider)
                    .map(|pr| pr.display_name.as_str())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or(fs.orchestrator_provider.as_str());
        // 1. Active orchestrator banner
        mcol = mcol.push(
            container(
                row![
                    leaf_dot(7.5, brand),
                    column![
                        typo::eyebrow("当前默认编排模型", p),
                        typo::title(
                            format!("{orch_provider_label} · {}", fs.orchestrator_model),
                            TitleLevel::H4,
                            p,
                        ),
                    ]
                    .spacing(2),
                    space::horizontal(),
                    typo::status_pill(
                        format!(
                            "思考 {}",
                            if fs.reasoning_effort.is_empty() {
                                "默认"
                            } else {
                                fs.reasoning_effort.as_str()
                            }
                        ),
                        TextTone::Success,
                        p,
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([6, 0]))
            .width(Length::Fill)
            .style(move |_| super::modal_settings::settings_card(p, 14.0)),
        );
        if let Some(bp) = &fs.bundled_provider {
            let mut meta_parts = vec![bp.model.clone()];
            if bp.context_window > 0 {
                meta_parts.push(format!("上下文 {}", format_ctx_short(bp.context_window)));
            }
            if bp.max_output_tokens > 0 {
                meta_parts.push(format!("最大输出 {}", format_ctx_short(bp.max_output_tokens)));
            }
            meta_parts.push("开箱即用 · 无需配置 API Key".to_owned());
            mcol = mcol.push(
                container(
                    row![
                        leaf_dot(7.5, brand),
                        column![
                            typo::title(bp.display_name.clone(), TitleLevel::H4, p),
                            text(meta_parts.join(" · "))
                                .size(11.5)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        ]
                        .spacing(3),
                        space::horizontal(),
                        typo::status_pill("内置模型", TextTone::Success, p),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([10, 14]))
                .width(Length::Fill)
                .style(move |_| super::modal_settings::settings_card(p, 14.0)),
            );
        }

        // 2. Fixed official vendors: full 3x2 grid when browsing; sleek single-row bar when editing
        // so the expanded editor & model directory stay immediately visible without scrolling.
        if app.settings_draft.editing_provider_idx.is_some() {
            mcol = mcol.push(official_vendors_compact_bar(app, fs, p));
        } else {
            mcol = mcol.push(official_vendors_grid(app, fs, p));
        }

        // 3. Configured providers list
        if !app.settings_draft.providers.is_empty() && app.settings_draft.editing_provider_idx.is_none() {
            mcol = mcol.push(typo::eyebrow(
                format!("已配置的提供商（{}）", app.settings_draft.providers.len()),
                p,
            ));
        }

        for (idx, pr) in app.settings_draft.providers.iter().enumerate() {
            mcol = mcol.push(provider_card(app, fs, idx, pr, p, ink1, ink2, ink3, brand, brand_deep, coral));
        }
    } else {
        mcol = mcol.push(
            text("正在读取模型与提供商配置…")
                .size(12.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }

    let padded = container(mcol)
        .padding(Padding {
            top: 4.0,
            right: 14.0,
            bottom: 18.0,
            left: 10.0,
        })
        .width(Length::Fill);

    paper_scroll(padded, p).height(Length::Fill).into()
}

fn official_vendors_grid<'a>(
    app: &'a AppRuntime,
    fs: &'a FullSettingsData,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let mut grid = column![
        row![
            typo::eyebrow("固定官方厂商（点击配置或编辑 · 接口可改中转站）", p),
            space::horizontal(),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(7);

    for chunk in FIXED_VENDORS.chunks(3) {
        let mut r = row![].spacing(10).padding(Padding::from([3, 4]));
        for v in chunk {
            let matched = app
                .settings_draft
                .providers
                .iter()
                .enumerate()
                .find(|(_, pr)| {
                    let saved = fs.providers.iter().find(|s| s.id == pr.id);
                    effective_vendor_id(pr, saved)
                        .is_some_and(|vid| vid.eq_ignore_ascii_case(v.id))
                        || pr.id.eq_ignore_ascii_case(v.id)
                });
            let (is_configured, is_editing, is_relay, subline) = if let Some((midx, pr)) = matched {
                let official = official_url_for(fs, v.id).unwrap_or(v.default_url);
                let relay = is_url_relay(official, &pr.url, v.id);
                let has_key = pr.has_api_key || !pr.api_key_input.is_empty();
                let key_str = if has_key { "Key 已配" } else { "待填 Key" };
                let sub = format!("{} 个模型 · {}", pr.models.len(), key_str);
                (
                    true,
                    app.settings_draft.editing_provider_idx == Some(midx),
                    relay,
                    sub,
                )
            } else {
                (false, false, false, "官方规格 · 支持中转站".to_owned())
            };

            let (badge_text, badge_tone) = if !is_configured {
                ("点击配置", TextTone::Secondary)
            } else if is_relay {
                ("中转·官方规格", TextTone::Success)
            } else {
                ("官方直连", TextTone::Success)
            };

            let card = button(
                column![
                    row![
                        text(v.label)
                            .size(12.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(if is_editing { brand_deep } else { ink1 }),
                        space::horizontal(),
                        typo::status_pill(badge_text, badge_tone, p),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(subline)
                        .size(10.5)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                ]
                .spacing(5)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(Padding::from([10, 12]))
            .style(super::modal_settings::choice_card_button_style(
                p,
                is_editing,
                12.0,
            ))
            .on_press(Message::SettingsActivateVendor(v.id.to_owned()));

            r = r.push(card);
        }
        grid = grid.push(r);
    }

    grid.into()
}

fn official_vendors_compact_bar<'a>(
    app: &'a AppRuntime,
    fs: &'a FullSettingsData,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);

    let mut pills = row![typo::eyebrow("官方厂商", p)]
        .spacing(6)
        .align_y(Alignment::Center);
    for v in &FIXED_VENDORS {
        let matched = app
            .settings_draft
            .providers
            .iter()
            .enumerate()
            .find(|(_, pr)| {
                let saved = fs.providers.iter().find(|s| s.id == pr.id);
                effective_vendor_id(pr, saved).is_some_and(|vid| vid.eq_ignore_ascii_case(v.id))
                    || pr.id.eq_ignore_ascii_case(v.id)
            });
        let (configured, editing) = match matched {
            Some((midx, _)) => (true, app.settings_draft.editing_provider_idx == Some(midx)),
            None => (false, false),
        };
        let label = if configured {
            format!("{} ✓", v.short)
        } else {
            v.short.to_owned()
        };
        let bg = if editing {
            p.brand_soft
        } else if configured {
            p.brand_mist
        } else {
            p.bg_tint_solid
        };
        pills = pills.push(
            button(
                text(label)
                    .size(11.0)
                    .font(if editing { bold_font() } else { semibold_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if editing { brand_deep } else { ink2 }),
            )
            .padding([4, 9])
            .style(flat_button(bg, p.bg_tint_hover, ink1, 999.0.into()))
            .on_press(Message::SettingsActivateVendor(v.id.to_owned())),
        );
    }
    paper_scroll_x(pills, p).into()
}

#[allow(clippy::too_many_arguments)]
fn provider_card<'a>(
    app: &'a AppRuntime,
    fs: &'a FullSettingsData,
    idx: usize,
    pr: &'a EditableProvider,
    p: Palette,
    ink1: iced::Color,
    ink2: iced::Color,
    ink3: iced::Color,
    brand: iced::Color,
    brand_deep: iced::Color,
    coral: iced::Color,
) -> Element<'a, Message> {
    let any_editing = app.settings_draft.editing_provider_idx.is_some();
    let is_editing = app.settings_draft.editing_provider_idx == Some(idx);
    let is_dimmed = any_editing && !is_editing;
    let proto = match pr.api_type.as_str() {
        "anthropic-messages" => "Anthropic",
        "openai-responses" => "Responses",
        "google-gemini" => "Gemini 原生",
        _ => "Chat",
    };

    let saved_provider = fs.providers.iter().find(|saved| saved.id == pr.id);
    let bound_vendor_id = effective_vendor_id(pr, saved_provider);
    let bound_vendor_label = bound_vendor_id.map(|vid| {
        vendor_meta(vid)
            .map(|v| v.short)
            .unwrap_or(vid)
    });
    let official_url = bound_vendor_id.and_then(|vid| official_url_for(fs, vid));
    let is_relay = match (bound_vendor_id, official_url) {
        (Some(vid), Some(off)) => is_url_relay(off, &pr.url, vid),
        _ => false,
    };

    let saved_models: Vec<&String> = pr
        .models
        .iter()
        .filter(|id| saved_provider.is_some_and(|s| s.models.contains(id)))
        .collect();
    let priced_count = saved_provider
        .map(|s| {
            saved_models
                .iter()
                .filter(|id| s.model_costs.contains_key(id.as_str()))
                .count()
        })
        .unwrap_or(0);
    let total_saved = saved_models.len();
    let pricing_badge = if total_saved == 0 {
        "待保存模型".to_string()
    } else if priced_count == total_saved {
        format!("规格/计费 {priced_count}/{total_saved}")
    } else if priced_count > 0 {
        format!("计费 {priced_count}/{total_saved}")
    } else {
        "未配计费".to_string()
    };
    let pricing_tone = if total_saved > 0 && priced_count == total_saved {
        TextTone::Success
    } else {
        TextTone::Secondary
    };

    let has_key = pr.has_api_key || !pr.api_key_input.is_empty();
    let title_label = if pr.display_name.is_empty() {
        pr.id.clone()
    } else {
        pr.display_name.clone()
    };
    let mut header = if is_editing {
        row![
            leaf_dot(7.5, brand),
            typo::title(title_label, TitleLevel::H4, p),
            typo::status_pill("正在编辑", TextTone::Success, p),
            typo::inline_code(proto, p),
        ]
    } else if is_dimmed {
        row![
            text(title_label)
                .size(13.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
            typo::inline_code(proto, p),
        ]
    } else {
        row![
            typo::title(title_label, TitleLevel::H4, p),
            typo::inline_code(proto, p),
        ]
    }
    .spacing(7)
    .align_y(Alignment::Center);

    if let Some(vlabel) = bound_vendor_label {
        let tag = if is_relay {
            format!("中转 · 对齐 {vlabel} 官方")
        } else {
            format!("{vlabel} 官方")
        };
        header = header.push(typo::status_pill(tag, TextTone::Success, p));
    }

    let mult_val = pr
        .cost_multiplier_input
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0 && (*v - 1.0).abs() >= 1e-6);
    if let Some(m) = mult_val {
        header = header.push(typo::inline_code(format!("{m}×"), p));
    }

    header = header
        .push(space::horizontal())
        .push(typo::status_pill(pricing_badge, pricing_tone, p))
        .push(typo::status_pill(
            if has_key { "Key 已配置" } else { "未配置 Key" },
            if has_key {
                TextTone::Success
            } else {
                TextTone::Secondary
            },
            p,
        ))
        .push(
            button(
                text(if is_editing { "收起" } else { "编辑" })
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(if is_editing { brand_deep } else { ink2 }),
            )
            .padding([3, 10])
            .style(flat_button(
                if is_editing { p.brand_soft } else { p.bg_tint_solid },
                p.bg_tint_hover,
                ink1,
                999.0.into(),
            ))
            .on_press(Message::SettingsEditProvider(if is_editing {
                None
            } else {
                Some(idx)
            })),
        );

    let mut card_col = column![header].spacing(if is_editing { 7 } else { 10 });
    if !is_editing {
        card_col = card_col.push(
            text(pr.url.clone())
                .size(11.0)
                .font(mono_font())
                .color(ink3),
        );
    }

    if !is_editing && !pr.models.is_empty() {
        let mut model_chips = row![].spacing(6).align_y(Alignment::Center);
        for mid in saved_models.iter().take(10) {
            let is_cur = pr.id == fs.orchestrator_provider && **mid == fs.orchestrator_model;
            model_chips = model_chips.push(
                button(
                    text((*mid).clone())
                        .size(11.0)
                        .font(if is_cur { semibold_font() } else { mono_font() })
                        .color(if is_cur { p.brand_ink } else { ink2 }),
                )
                .padding([4, 9])
                .style(flat_button(
                    if is_cur { brand } else { p.bg_tint_solid },
                    p.bg_tint_hover,
                    ink1,
                    capsule_cut_radius(),
                ))
                .on_press(Message::SelectModel(pr.id.clone(), (*mid).clone())),
            );
        }
        if !saved_models.is_empty() {
            card_col = card_col.push(paper_scroll_x(model_chips, p));
        }

        if let Some(sp) = saved_provider {
            let mut priced_rows = column![].spacing(4);
            let mut shown = 0usize;
            for mid in &saved_models {
                if let Some(cost) = sp.model_costs.get(mid.as_str()) {
                    if shown < 6 {
                        let cap_brief = sp.model_capabilities.get(mid.as_str()).map(|cap| {
                            let mut parts = Vec::new();
                            if let Some(cw) = cap.context_window {
                                parts.push(format!("{} ctx", format_ctx_short(cw)));
                            }
                            if !cap.reasoning_efforts.is_empty() {
                                parts.push(format!("{}档思考", cap.reasoning_efforts.len()));
                            }
                            parts.join(" · ")
                        });
                        let src_badge = match sp.model_spec_sources.get(mid.as_str()).map(String::as_str) {
                            Some("official") => "官方",
                            Some("official-family") => "同系列继承",
                            Some("vendor-shared") => "复用厂商价",
                            Some("custom") => "自定义",
                            _ => "",
                        };
                        let mut r = row![
                            text((*mid).clone())
                                .size(10.5)
                                .font(mono_font())
                                .color(ink2),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center);
                        if let Some(brief) = cap_brief.filter(|s| !s.is_empty()) {
                            r = r.push(
                                text(brief)
                                    .size(10.0)
                                    .font(ui_font())
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                            );
                        }
                        if !src_badge.is_empty() {
                            r = r.push(typo::inline_code(src_badge, p));
                        }
                        r = r.push(space::horizontal()).push(
                            text(cost.compact_rate_summary())
                                .size(10.5)
                                .font(mono_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        );
                        priced_rows = priced_rows.push(r);
                    }
                    shown += 1;
                }
            }
            if shown > 0 {
                if shown > 6 {
                    priced_rows = priced_rows.push(
                        text(format!("另有 {} 个模型已自动匹配规格与计费参考", shown - 6))
                            .size(10.0)
                            .shaping(text::Shaping::Advanced)
                            .color(ink3),
                    );
                }
                let ref_title = if let Some(vlabel) = bound_vendor_label {
                    if let Some(m) = mult_val {
                        format!("规格与计费参考（对齐 {vlabel} 官方 · 已按 {m}× 倍率换算）")
                    } else {
                        format!("规格与计费参考（统一按 {vlabel} 官方计费，自动复用已存价格）")
                    }
                } else {
                    "规格与计费参考".to_owned()
                };
                card_col = card_col.push(
                    container(
                        column![
                            text(ref_title)
                                .size(10.5)
                                .font(semibold_font())
                                .shaping(text::Shaping::Advanced)
                                .color(ink2),
                            priced_rows,
                        ]
                        .spacing(4),
                    )
                    .padding(Padding::from([7, 10]))
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 10.0.into())),
                );
            } else if total_saved > 0 {
                card_col = card_col.push(
                    text("当前模型不在内置官方目录中 · 可绑定官方厂商或点击「AI 补查计费」自动识别")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                );
            }
        }
    }

    if is_editing {
        let dark = p.bg_paper.r < 0.5;
        let div_c = rgba(p.brand).scale_alpha(if dark { 0.24 } else { 0.16 });
        card_col = card_col.push(
            container(space::horizontal())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| iced::widget::container::Style {
                    background: Some(div_c.into()),
                    ..Default::default()
                }),
        );
        card_col = card_col.push(provider_editor(
            app,
            fs,
            idx,
            pr,
            saved_provider,
            bound_vendor_id,
            bound_vendor_label,
            official_url,
            is_relay,
            p,
            ink1,
            ink2,
            ink3,
            brand_deep,
            coral,
        ));
    }

    if is_editing {
        container(card_col)
            .padding(Padding::from([11, 15]))
            .width(Length::Fill)
            .style(move |_| elevated_editing_card(p))
            .into()
    } else if is_dimmed {
        container(card_col)
            .padding(Padding::from([9, 13]))
            .width(Length::Fill)
            .style(move |_| dimmed_sibling_card(p))
            .into()
    } else {
        container(card_col)
            .padding(Padding::from([11, 14]))
            .width(Length::Fill)
            .style(move |_| browse_provider_card(p))
            .into()
    }
}

fn elevated_editing_card(p: Palette) -> iced::widget::container::Style {
    let dark = p.bg_paper.r < 0.5;
    let bg = if dark {
        Color::from_rgb(
            (p.bg_paper.r + 0.045).min(1.0),
            (p.bg_paper.g + 0.052).min(1.0),
            (p.bg_paper.b + 0.050).min(1.0),
        )
    } else {
        Color::WHITE
    };
    iced::widget::container::Style {
        background: Some(bg.into()),
        border: Border {
            color: rgba(p.brand).scale_alpha(if dark { 0.52 } else { 0.36 }),
            width: 1.25,
            radius: 14.0.into(),
        },
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(if dark { 0.50 } else { 0.13 }),
            offset: Vector::new(0.0, if dark { 8.0 } else { 6.0 }),
            blur_radius: if dark { 24.0 } else { 20.0 },
        },
        ..Default::default()
    }
}

fn dimmed_sibling_card(p: Palette) -> iced::widget::container::Style {
    let dark = p.bg_paper.r < 0.5;
    iced::widget::container::Style {
        background: Some(
            p.bg_tint_solid
                .scale_alpha(if dark { 0.42 } else { 0.62 })
                .into(),
        ),
        border: Border {
            color: rgba(p.ink_4).scale_alpha(if dark { 0.14 } else { 0.16 }),
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

fn browse_provider_card(p: Palette) -> iced::widget::container::Style {
    let dark = p.bg_paper.r < 0.5;
    iced::widget::container::Style {
        background: Some(
            if dark {
                p.bg_tint_solid.scale_alpha(0.55)
            } else {
                p.bg_paper
            }
            .into(),
        ),
        border: Border {
            color: rgba(p.ink_4).scale_alpha(if dark { 0.22 } else { 0.18 }),
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(if dark { 0.22 } else { 0.045 }),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 6.0,
        },
        ..Default::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn provider_editor<'a>(
    app: &'a AppRuntime,
    fs: &'a FullSettingsData,
    idx: usize,
    pr: &'a EditableProvider,
    saved_provider: Option<&'a ProviderEntry>,
    bound_vendor_id: Option<&'a str>,
    bound_vendor_label: Option<&'a str>,
    official_url: Option<&'a str>,
    is_relay: bool,
    p: Palette,
    ink1: iced::Color,
    ink2: iced::Color,
    ink3: iced::Color,
    brand_deep: iced::Color,
    coral: iced::Color,
) -> Element<'a, Message> {
    let proto_pill = |label: &'static str, code: &'static str| {
        let active = pr.api_type == code;
        button(
            text(label)
                .size(11.0)
                .font(if active { bold_font() } else { semibold_font() })
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink3 }),
        )
        .padding([4, 9])
        .style(flat_button(
            if active { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::SettingsProviderField(
            idx,
            ProviderField::ApiType,
            code.into(),
        ))
    };

    let mut vendor_pills = row![typo::field_label("官方规格对齐", p)]
        .spacing(5)
        .align_y(Alignment::Center);
    for v in &FIXED_VENDORS {
        let active = bound_vendor_id.is_some_and(|vid| vid.eq_ignore_ascii_case(v.id));
        vendor_pills = vendor_pills.push(
            button(
                text(v.short)
                    .size(10.5)
                    .font(if active { bold_font() } else { semibold_font() })
                    .shaping(text::Shaping::Advanced)
                    .color(if active { brand_deep } else { ink3 }),
            )
            .padding([3, 8])
            .style(flat_button(
                if active { p.brand_soft } else { p.bg_tint_solid },
                p.bg_tint_hover,
                ink1,
                999.0.into(),
            ))
            .on_press(Message::SettingsProviderField(
                idx,
                ProviderField::PresetVendor,
                v.id.into(),
            )),
        );
    }
    let custom_active = bound_vendor_id.is_none();
    vendor_pills = vendor_pills.push(
        button(
            text("自定义")
                .size(10.5)
                .font(if custom_active { bold_font() } else { semibold_font() })
                .shaping(text::Shaping::Advanced)
                .color(if custom_active { brand_deep } else { ink3 }),
        )
        .padding([3, 8])
        .style(flat_button(
            if custom_active { p.brand_soft } else { p.bg_tint_solid },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::SettingsProviderField(
            idx,
            ProviderField::PresetVendor,
            "custom".into(),
        )),
    );

    let vendor_hint = if let Some(vlabel) = bound_vendor_label {
        format!(
            "已绑定 {vlabel} 官方规格：上下文、思考等级与参考单价自动对齐官方（含同系列新模型）；下方接口地址可任意填写中转站。"
        )
    } else {
        "自定义模式：不强制绑定官方厂商，适合私有部署或聚合网关。".to_owned()
    };

    let mut url_label_row = row![
        typo::field_label("接口地址（Base URL · 默认官方，可改中转站）", p),
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if is_relay && official_url.is_some() {
        url_label_row = url_label_row.push(
            button(
                text("恢复官方地址")
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([2, 8])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                999.0.into(),
            ))
            .on_press(Message::SettingsResetVendorUrl(idx)),
        );
    }

    let model_presets_map: &std::collections::HashMap<String, ModelPresetInfo> = &fs.model_presets;

    container(
        column![
            column![
                paper_scroll_x(vendor_pills, p),
                text(vendor_hint)
                    .size(10.5)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .spacing(7),
            row![
                column![
                    typo::field_label("显示名称", p),
                    container(
                        text_input("例如：OpenAI / DeepSeek", &pr.display_name)
                            .on_input(move |v| Message::SettingsProviderField(
                                idx,
                                ProviderField::DisplayName,
                                v
                            ))
                            .size(12.0)
                            .padding([8, 11])
                            .style(borderless_input(p)),
                    )
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
                ]
                .spacing(6)
                .width(Length::Fill),
                column![
                    typo::field_label("提供商 ID", p),
                    container(
                        text_input("provider_id", &pr.id)
                            .on_input(move |v| Message::SettingsProviderField(
                                idx,
                                ProviderField::Id,
                                v
                            ))
                            .size(12.0)
                            .font(mono_font())
                            .padding([8, 11])
                            .style(borderless_input(p)),
                    )
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(14),
            paper_scroll_x(
                row![
                    typo::field_label("接口协议", p),
                    proto_pill("OpenAI Chat", "openai-completions"),
                    proto_pill("OpenAI Responses", "openai-responses"),
                    proto_pill("Anthropic Messages", "anthropic-messages"),
                    proto_pill("Gemini 原生", "google-gemini"),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                p,
            ),
            column![
                url_label_row,
                container(
                    text_input(
                        official_url.unwrap_or("https://api.openai.com/v1"),
                        &pr.url,
                    )
                    .on_input(move |v| Message::SettingsProviderField(
                        idx,
                        ProviderField::Url,
                        v
                    ))
                    .size(12.0)
                    .font(mono_font())
                    .padding([8, 11])
                    .style(borderless_input(p)),
                )
                .width(Length::Fill)
                .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
            ]
            .spacing(6),
            row![
                column![
                    typo::field_label(
                        if pr.has_api_key {
                            "API Key（已配置，留空保持不变）"
                        } else {
                            "API Key"
                        },
                        p,
                    ),
                    container(
                        text_input("sk-...", &pr.api_key_input)
                            .on_input(move |v| Message::SettingsProviderField(
                                idx,
                                ProviderField::ApiKey,
                                v
                            ))
                            .secure(true)
                            .size(12.0)
                            .font(mono_font())
                            .padding([8, 11])
                            .style(borderless_input(p)),
                    )
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
                ]
                .spacing(6)
                .width(Length::FillPortion(3)),
                column![
                    typo::field_label("中转倍率（默认 1.0）", p),
                    container(
                        text_input("1.0", &pr.cost_multiplier_input)
                            .on_input(move |v| Message::SettingsProviderField(
                                idx,
                                ProviderField::CostMultiplier,
                                v
                            ))
                            .size(12.0)
                            .font(mono_font())
                            .padding([8, 11])
                            .style(borderless_input(p)),
                    )
                    .width(Length::Fill)
                    .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
                ]
                .spacing(6)
                .width(Length::FillPortion(1)),
            ]
            .spacing(14),
            container(
                super::settings_model_directory::model_directory(
                    pr,
                    idx,
                    (pr.id == fs.orchestrator_provider).then_some(fs.orchestrator_model.as_str()),
                    model_presets_map,
                    saved_provider,
                    app.settings_draft.saving,
                    p,
                ),
            )
            .padding(Padding { top: 8.0, ..Padding::ZERO })
            .width(Length::Fill),
            container(
                row![
                    button(
                        text("AI 补查此提供商计费/能力")
                            .size(11.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    )
                    .padding([6, 12])
                    .style(flat_button(p.bg_tint_solid, p.bg_tint_hover, ink1, 999.0.into()))
                    .on_press(Message::SettingsResearchPricing(Some(pr.id.clone()))),
                    space::horizontal(),
                    button(
                        text("删除此提供商")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(coral),
                    )
                    .padding([6, 12])
                    .style(flat_button(p.coral_soft, p.bg_tint_hover, coral, 999.0.into()))
                    .on_press(Message::SettingsDeleteProvider(idx)),
                    button(
                        text("完成收起")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    )
                    .padding([6, 12])
                    .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 999.0.into()))
                    .on_press(Message::SettingsEditProvider(None)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(Padding { top: 8.0, ..Padding::ZERO })
            .width(Length::Fill),
        ]
        .spacing(11),
    )
    .width(Length::Fill)
    .padding(Padding { top: 2.0, right: 0.0, bottom: 2.0, left: 0.0 })
    .style(|_| iced::widget::container::Style::default())
    .into()
}

//! Redesigned `专用模型` (Special Models & Web Search) settings tab.
//!
//! Pure-Paper custom selectors replacing raw native `pick_list` borders/triangles:
//! - Calm recessed segmented control (`跟随主模型（默认）` vs `指定专用模型`)
//! - Custom cascading `服务提供商` + `模型` Pure-Paper trigger cards with inline searchable
//!   selector drawers showing *all* configured providers & models (no truncation)
//! - Clean DeepSeek official web-search credential selector cards matching
//!   `src/server/ai_proxy.rs::web_provider_route`, plus clear missing-key guidance.

use crate::icons::{UiIcon, ui_icon};
use crate::kernel::FullSettingsData;
use crate::state::*;
use crate::theme::*;
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{mono_font, semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProviderChoice {
    id: String,
    label: String,
}

impl fmt::Display for ProviderChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Matches `src/server/ai_proxy.rs::web_provider_route`:
/// official DeepSeek HTTPS endpoint on default port 443 with no userinfo.
pub(crate) fn is_official_deepseek_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    host.eq_ignore_ascii_case("api.deepseek.com") && matches!(port, None | Some("443"))
}

fn infer_vendor_hint(
    fs: &FullSettingsData,
    providers: &[EditableProvider],
    provider_id: &str,
    model_id: &str,
) -> Option<String> {
    let pid = provider_id.trim();
    if !pid.is_empty() {
        if let Some(ep) = providers.iter().find(|p| p.id.trim() == pid) {
            let pv = ep.preset_vendor.trim();
            if !pv.is_empty() && !pv.eq_ignore_ascii_case("custom") {
                return Some(pv.to_ascii_lowercase());
            }
        }
        if let Some(sp) = fs.providers.iter().find(|p| p.id.trim() == pid) {
            if let Some(pv) = sp
                .explicit_preset_vendor
                .as_deref()
                .or(sp.preset_vendor.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("custom"))
            {
                return Some(pv.to_ascii_lowercase());
            }
        }
    }
    let lower = model_id.trim().to_ascii_lowercase();
    if lower.starts_with("deepseek") {
        Some("deepseek".into())
    } else if lower.starts_with("gpt-") || lower.starts_with("o1") || lower.starts_with("o3") || lower.starts_with("o4") {
        Some("openai".into())
    } else if lower.starts_with("claude") {
        Some("anthropic".into())
    } else if lower.starts_with("gemini") {
        Some("google".into())
    } else if lower.starts_with("kimi") || lower.starts_with("moonshot") {
        Some("kimi".into())
    } else if lower.starts_with("qwen") {
        Some("qwen".into())
    } else {
        None
    }
}

/// Look up supported reasoning effort levels for `(provider_id, model_id)` from
/// saved provider capabilities, exact model presets, or vendor/family presets.
/// Returns empty vec when the model has no declared reasoning effort options.
pub(crate) fn supported_efforts_for_model(
    fs: Option<&FullSettingsData>,
    provider_id: &str,
    model_id: &str,
) -> Vec<String> {
    supported_efforts_for_draft_model(fs, &[], provider_id, model_id)
}

pub(crate) fn supported_efforts_for_draft_model(
    fs: Option<&FullSettingsData>,
    providers: &[EditableProvider],
    provider_id: &str,
    model_id: &str,
) -> Vec<String> {
    let Some(fs) = fs else {
        return Vec::new();
    };
    let pid = provider_id.trim();
    let mid = model_id.trim();
    if mid.is_empty() {
        return Vec::new();
    }
    if !pid.is_empty()
        && let Some(bp) = fs.bundled_provider.as_ref()
        && bp.id == pid
        && bp.model == mid
        && !bp.reasoning_efforts.is_empty()
    {
        return bp.reasoning_efforts.clone();
    }
    if !pid.is_empty()
        && let Some(prov) = fs.providers.iter().find(|p| p.id.trim() == pid)
        && let Some(cap) = prov.model_capabilities.get(mid)
        && !cap.reasoning_efforts.is_empty()
    {
        return cap.reasoning_efforts.clone();
    }
    if let Some(preset) = fs.model_presets.get(mid)
        && !preset.reasoning_efforts.is_empty()
    {
        return preset.reasoning_efforts.clone();
    }
    // Fall back to vendor + model-family preset (handles relay aliases like
    // `deepseek-v4.1-flash-1214` or newly selected providers before saving).
    if let Some(vendor) = infer_vendor_hint(fs, providers, pid, mid) {
        let mid_lower = mid.to_ascii_lowercase();
        let mut vendor_presets: Vec<&crate::kernel::ModelPresetInfo> = fs
            .model_presets
            .values()
            .filter(|p| {
                p.vendor_id.eq_ignore_ascii_case(&vendor) && !p.reasoning_efforts.is_empty()
            })
            .collect();
        vendor_presets.sort_by(|a, b| a.id.cmp(&b.id));
        // Prefer preset sharing a distinguishing token (flash/pro/astra/sol/terra/sonnet/opus/haiku)
        for family in [
            "flash", "terra", "luna", "sol", "astra", "opus", "sonnet", "haiku", "pro", "mini",
        ] {
            if mid_lower.contains(family)
                && let Some(p) = vendor_presets
                    .iter()
                    .find(|p| p.id.to_ascii_lowercase().contains(family))
            {
                return p.reasoning_efforts.clone();
            }
        }
        if let Some(p) = vendor_presets.first() {
            return p.reasoning_efforts.clone();
        }
    }
    Vec::new()
}

fn effort_button_label(level: &str) -> &'static str {
    match level {
        "none" => "关闭",
        "low" => "低 low",
        "medium" => "中 medium",
        "high" => "高 high",
        "xhigh" => "超高 xhigh",
        "max" => "最大 max",
        _ => "默认",
    }
}

/// Returns `Some(levels)` only when the reasoning-effort selector should be shown:
/// - Hidden initially in automatic mode unless a non-empty effort was already saved.
/// - Shown when a specific model is selected and that model/vendor exposes reasoning levels
///   (or when a previously saved effort needs to remain visible to reset).
fn archivist_effort_choices(
    fs: Option<&FullSettingsData>,
    providers: &[EditableProvider],
    provider_id: &str,
    model_id: &str,
    existing_effort: &str,
) -> Option<Vec<String>> {
    let has_saved = !existing_effort.trim().is_empty();
    let mid = model_id.trim();
    if mid.is_empty() {
        return has_saved.then(|| {
            vec![
                "none".to_owned(),
                "low".to_owned(),
                "medium".to_owned(),
                "high".to_owned(),
            ]
        });
    }
    let supported = supported_efforts_for_draft_model(fs, providers, provider_id, mid);
    if !supported.is_empty() {
        return Some(supported);
    }
    has_saved.then(|| {
        vec![
            "none".to_owned(),
            "low".to_owned(),
            "medium".to_owned(),
            "high".to_owned(),
        ]
    })
}

fn provider_choices(providers: &[EditableProvider], current_id: &str) -> Vec<ProviderChoice> {
    let mut out: Vec<ProviderChoice> = providers
        .iter()
        .filter(|pr| !pr.id.trim().is_empty())
        .map(|pr| {
            let name = pr.display_name.trim();
            let label = if name.is_empty() {
                pr.id.clone()
            } else if name.eq_ignore_ascii_case(&pr.id) {
                name.to_owned()
            } else {
                format!("{name} ({})", pr.id)
            };
            ProviderChoice {
                id: pr.id.clone(),
                label,
            }
        })
        .collect();
    if !current_id.is_empty() && !out.iter().any(|c| c.id == current_id) {
        out.push(ProviderChoice {
            id: current_id.to_owned(),
            label: format!("{current_id}（未在列表）"),
        });
    }
    out
}

#[cfg(test)]
fn models_for_provider(
    providers: &[EditableProvider],
    provider_id: &str,
    current_model: &str,
) -> Vec<String> {
    let mut models: Vec<String> = providers
        .iter()
        .find(|pr| pr.id == provider_id)
        .map(|pr| pr.models.clone())
        .unwrap_or_default();
    if !current_model.is_empty() && !models.iter().any(|m| m == current_model) {
        models.insert(0, current_model.to_owned());
    }
    models
}

struct ProviderModelGroup {
    provider_id: String,
    provider_label: String,
    key_ready: bool,
    models: Vec<String>,
}

/// Collect all configured models across *every* provider so users can pick any
/// model in one click inside `专用模型` without having to switch the provider dropdown first.
fn all_provider_model_groups(
    providers: &[EditableProvider],
    cur_prov: &str,
    cur_model: &str,
) -> Vec<ProviderModelGroup> {
    let mut groups: Vec<ProviderModelGroup> = Vec::new();
    let mut matched_cur_prov = false;
    for pr in providers {
        if pr.id.trim().is_empty() {
            continue;
        }
        let is_cur_prov = pr.id == cur_prov;
        let mut models: Vec<String> = pr
            .models
            .iter()
            .filter(|m| !m.trim().is_empty())
            .cloned()
            .collect();
        if is_cur_prov {
            matched_cur_prov = true;
            if !cur_model.trim().is_empty() && !models.iter().any(|m| m == cur_model) {
                models.insert(0, cur_model.to_owned());
            }
        }
        if models.is_empty() {
            continue;
        }
        let name = pr.display_name.trim();
        let label = if name.is_empty() {
            pr.id.clone()
        } else if name.eq_ignore_ascii_case(&pr.id) {
            name.to_owned()
        } else {
            format!("{name} ({})", pr.id)
        };
        groups.push(ProviderModelGroup {
            provider_id: pr.id.clone(),
            provider_label: label,
            key_ready: pr.has_api_key || !pr.api_key_input.trim().is_empty(),
            models,
        });
    }
    if !matched_cur_prov && !cur_prov.trim().is_empty() && !cur_model.trim().is_empty() {
        groups.insert(
            0,
            ProviderModelGroup {
                provider_id: cur_prov.to_owned(),
                provider_label: format!("{cur_prov}（未在列表）"),
                key_ready: false,
                models: vec![cur_model.to_owned()],
            },
        );
    }
    groups
}

fn first_available_pair(
    providers: &[EditableProvider],
    preferred: Option<(&str, &str)>,
) -> Option<(String, String)> {
    if let Some((pref_prov, pref_model)) = preferred {
        let pp = pref_prov.trim();
        let pm = pref_model.trim();
        if !pp.is_empty()
            && !pm.is_empty()
            && providers
                .iter()
                .any(|pr| pr.id == pp && pr.models.iter().any(|m| m == pm))
        {
            return Some((pp.to_owned(), pm.to_owned()));
        }
    }
    providers.iter().find_map(|pr| {
        pr.models
            .first()
            .filter(|m| !m.trim().is_empty())
            .map(|m| (pr.id.clone(), m.clone()))
    })
}

fn provider_display_label(providers: &[EditableProvider], provider_id: &str) -> String {
    providers
        .iter()
        .find(|pr| pr.id == provider_id)
        .map(|pr| {
            let name = pr.display_name.trim();
            if name.is_empty() {
                pr.id.clone()
            } else {
                name.to_owned()
            }
        })
        .unwrap_or_else(|| provider_id.to_owned())
}

fn status_badge<'a>(label: String, dot: Color, fg: Color, bg: Color) -> Element<'a, Message> {
    container(
        row![
            leaf_dot(5.5, dot),
            text(label)
                .size(11.0)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(fg),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .style(move |_| flat_surface(bg, 999.0.into()))
    .into()
}

fn picker_trigger<'a>(
    eyebrow: &'static str,
    value: String,
    meta: Option<String>,
    lead: Element<'a, Message>,
    mono_value: bool,
    is_open: bool,
    is_placeholder: bool,
    on_press: Message,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);

    let mut value_row = row![
        lead,
        text(value)
            .size(12.5)
            .font(if mono_value {
                mono_font()
            } else {
                semibold_font()
            })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(if is_placeholder { ink3 } else { ink1 }),
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(m) = meta {
        value_row = value_row.push(
            text(m)
                .size(10.5)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    }

    let inner = row![
        column![
            text(eyebrow)
                .size(10.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(if is_open { brand } else { ink3 }),
            value_row,
        ]
        .spacing(4)
        .width(Length::Fill),
        container(ui_icon(
            UiIcon::ChevronDown,
            11.5,
            if is_open { brand } else { ink3 },
        ))
        .width(Length::Fixed(22.0))
        .height(Length::Fixed(22.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| {
            flat_surface(
                if is_open {
                    p.brand_soft
                } else {
                    p.bg_tint_solid
                },
                7.0.into(),
            )
        }),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    button(inner)
        .width(Length::Fill)
        .padding([9, 12])
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(
                    if is_open {
                        p.brand_mist
                    } else if hovered {
                        p.bg_tint_hover
                    } else {
                        p.bg_paper
                    }
                    .into(),
                ),
                text_color: ink1,
                border: Border {
                    color: if is_open {
                        brand
                    } else if hovered {
                        p.bg_tint_hover
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if is_open { 1.25 } else { 0.0 },
                    radius: 11.0.into(),
                },
                ..button::Style::default()
            }
        })
        .on_press(on_press)
        .into()
}

pub(super) fn view_special_models_tab<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let ink4 = rgba(p.ink_4);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);

    let mut scol = column![
        column![
            typo::title("专用模型与联网", TitleLevel::H2, p),
            typo::secondary(
                "给子代理并发、蓝图归档、观察者陪跑、寄居蟹记忆老师与联网检索单独指定通道；不指定时默认复用主模型或纯本地运行。",
                p,
            ),
        ]
        .spacing(4),
    ]
    .spacing(14);

    if app.full_settings.is_none() {
        scol = scol.push(
            text("正在读取专用模型配置…")
                .size(12.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
        return paper_scroll(scol, p).height(Length::Fill).into();
    }

    let providers = &app.settings_draft.providers;
    let open_slot = app.settings_draft.special_picker_open;
    let picker_filter = &app.settings_draft.special_picker_filter;
    let main_orch = app
        .full_settings
        .as_ref()
        .map(|s| (s.orchestrator_provider.as_str(), s.orchestrator_model.as_str()));
    let fallback_pair = first_available_pair(providers, main_orch);

    let has_terra_model = providers.iter().any(|pr| {
        pr.models
            .iter()
            .any(|m| m.eq_ignore_ascii_case("gpt-6.1-terra"))
    });

    // Recessed segmented button helper shared by role cards & blueprint archivist controls
    let make_seg_btn = |label: &'static str, active: bool, on_press: Option<Message>| {
        let mut inner = row![].spacing(6).align_y(Alignment::Center);
        if active {
            inner = inner.push(leaf_dot(5.5, brand));
        }
        inner = inner.push(
            text(label)
                .size(11.5)
                .font(if active { semibold_font() } else { ui_font() })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(if active { ink1 } else { ink2 }),
        );
        let mut btn = button(inner)
            .padding([6, 12])
            .style(flat_button(
                if active { p.bg_paper } else { Color::TRANSPARENT },
                if active { p.bg_paper } else { p.bg_tint_solid },
                ink1,
                8.0.into(),
            ));
        if let Some(msg) = on_press {
            btn = btn.on_press(msg);
        }
        btn
    };

    let render_role_card = |title: &'static str,
                            desc: &'static str,
                            tip: &'static str,
                            role: SpecialModelRole,
                            prov_slot: SpecialPickerSlot,
                            model_slot: SpecialPickerSlot,
                            cur_prov: &str,
                            cur_model: &str,
                            follow_label: &'static str,
                            follow_badge: String,
                            pill_override: Option<Element<'a, Message>>,
                            show_model_selector: bool,
                            top_extra: Option<Element<'a, Message>>,
                            bottom_extra: Option<Element<'a, Message>>|
     -> Element<'a, Message> {
        let is_follow = cur_model.trim().is_empty();
        let pill = if let Some(custom_pill) = pill_override {
            custom_pill
        } else if is_follow {
            status_badge(follow_badge, ink4, ink3, p.bg_paper)
        } else {
            let prov_label = provider_display_label(providers, cur_prov);
            status_badge(
                format!("{prov_label} / {cur_model}"),
                brand,
                brand_deep,
                p.brand_soft,
            )
        };

        let follow_btn = make_seg_btn(
            follow_label,
            is_follow,
            Some(Message::SettingsSetSpecialModel(
                role,
                String::new(),
                String::new(),
            )),
        );
        let custom_btn = make_seg_btn(
            "指定专用模型",
            !is_follow,
            if !is_follow {
                None
            } else {
                fallback_pair
                    .clone()
                    .map(|(fp, fm)| Message::SettingsSetSpecialModel(role, fp, fm))
            },
        );

        let mode_seg = container(
            row![follow_btn, custom_btn]
                .spacing(3)
                .align_y(Alignment::Center),
        )
        .padding(3)
        .style(move |_| flat_surface(p.bg_tint_hover, 10.5.into()));

        let mut card = column![
            row![
                column![
                    typo::title(title, TitleLevel::H4, p),
                    typo::secondary(desc, p),
                ]
                .spacing(2)
                .width(Length::Fill),
                pill,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(11);

        let has_top_extra = top_extra.is_some();
        if let Some(extra) = top_extra {
            card = card.push(extra);
        }

        if show_model_selector {
            if has_top_extra {
                card = card.push(
                    row![
                        text("模型路由")
                            .size(11.5)
                            .font(semibold_font())
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                        mode_seg,
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            } else {
                card = card.push(mode_seg);
            }
        }

        if show_model_selector && !is_follow {
            let prov_open = open_slot == Some(prov_slot);
            let model_open = open_slot == Some(model_slot);

            let p_choices = provider_choices(providers, cur_prov);
            let all_groups = all_provider_model_groups(providers, cur_prov, cur_model);
            let total_all_models: usize = all_groups.iter().map(|g| g.models.len()).sum();

            let cur_prov_entry = providers.iter().find(|pr| pr.id == cur_prov);
            let prov_key_ready = cur_prov_entry
                .is_some_and(|pr| pr.has_api_key || !pr.api_key_input.trim().is_empty());
            let prov_label = if cur_prov.is_empty() {
                "选择提供商…".to_owned()
            } else {
                provider_display_label(providers, cur_prov)
            };
            let prov_meta = cur_prov_entry.map(|pr| format!("{} 个模型", pr.models.len()));

            let prov_trigger = picker_trigger(
                "1. 服务提供商",
                prov_label,
                prov_meta,
                leaf_dot(
                    6.5,
                    if cur_prov.is_empty() {
                        ink4
                    } else if prov_key_ready {
                        brand
                    } else {
                        coral
                    },
                )
                .into(),
                false,
                prov_open,
                cur_prov.is_empty(),
                Message::SettingsToggleSpecialPicker(prov_slot),
                p,
            );

            let model_label = if cur_model.is_empty() {
                "选择模型…".to_owned()
            } else {
                cur_model.to_owned()
            };
            let model_trigger = picker_trigger(
                "2. 模型（全部提供商可选）",
                model_label,
                (total_all_models > 0).then(|| format!("共 {total_all_models} 个")),
                ui_icon(
                    UiIcon::Code,
                    13.5,
                    if cur_model.is_empty() { ink4 } else { brand },
                ),
                true,
                model_open,
                cur_model.is_empty(),
                Message::SettingsToggleSpecialPicker(model_slot),
                p,
            );

            let selectors = row![
                container(prov_trigger).width(Length::FillPortion(4)),
                container(model_trigger).width(Length::FillPortion(6)),
            ]
            .spacing(10)
            .width(Length::Fill);

            card = card.push(selectors);

            // Inline Pure-Paper Custom Dropdown Panel (replaces ugly native pick_list overlay)
            if prov_open {
                let mut rows = column![].spacing(3).width(Length::Fill);
                for choice in &p_choices {
                    let is_cur = choice.id == cur_prov;
                    let pr_opt = providers.iter().find(|pr| pr.id == choice.id);
                    let key_ready = pr_opt
                        .is_some_and(|pr| pr.has_api_key || !pr.api_key_input.trim().is_empty());
                    let next_model = pr_opt
                        .and_then(|pr| pr.models.first().cloned())
                        .unwrap_or_default();
                    let count_str = pr_opt
                        .map(|pr| format!("{} 个模型", pr.models.len()))
                        .unwrap_or_else(|| "未在列表".into());

                    let mut r = row![
                        leaf_dot(6.0, if key_ready { brand } else { coral }),
                        text(choice.label.clone())
                            .size(12.5)
                            .font(if is_cur { semibold_font() } else { ui_font() })
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced)
                            .color(if is_cur { brand_deep } else { ink1 }),
                        space::horizontal(),
                        container(
                            text(count_str)
                                .size(10.5)
                                .font(mono_font())
                                .color(if is_cur { brand_deep } else { ink3 }),
                        )
                        .padding([2, 7])
                        .style(move |_| {
                            flat_surface(
                                if is_cur {
                                    p.bg_paper
                                } else {
                                    p.bg_tint_solid
                                },
                                999.0.into(),
                            )
                        }),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill);

                    if is_cur {
                        r = r.push(ui_icon(UiIcon::Check, 13.5, brand));
                    }

                    rows = rows.push(
                        button(r)
                            .width(Length::Fill)
                            .padding([8, 10])
                            .style(flat_button(
                                if is_cur {
                                    p.brand_soft
                                } else {
                                    Color::TRANSPARENT
                                },
                                p.bg_tint_hover,
                                ink1,
                                9.0.into(),
                            ))
                            .on_press(Message::SettingsSetSpecialModel(
                                role,
                                choice.id.clone(),
                                next_model,
                            )),
                    );
                }

                let panel = column![
                    row![
                        text("选择服务提供商")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                        text(format!("共 {} 家", p_choices.len()))
                            .size(11.0)
                            .font(mono_font())
                            .color(ink3),
                        space::horizontal(),
                        button(ui_icon(UiIcon::Close, 12.5, ink3))
                            .padding(2)
                            .style(ghost_button(ink3, ink1))
                            .on_press(Message::SettingsToggleSpecialPicker(prov_slot)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    container(paper_scroll(rows, p))
                        .max_height(210.0)
                        .width(Length::Fill),
                ]
                .spacing(8);

                card = card.push(
                    container(panel)
                        .width(Length::Fill)
                        .padding(Padding::from([10, 12]))
                        .style(move |_| {
                            flat_surface(p.bg_paper, 12.0.into()).border(Border {
                                color: p.bg_tint_hover,
                                width: 1.0,
                                radius: 12.0.into(),
                            })
                        }),
                );
            } else if model_open {
                let needle = picker_filter.trim().to_lowercase();
                let filtered_groups: Vec<(&ProviderModelGroup, Vec<&String>)> = all_groups
                    .iter()
                    .filter_map(|g| {
                        let prov_matches = !needle.is_empty()
                            && (g.provider_label.to_lowercase().contains(&needle)
                                || g.provider_id.to_lowercase().contains(&needle));
                        let models: Vec<&String> = g
                            .models
                            .iter()
                            .filter(|m| {
                                needle.is_empty()
                                    || prov_matches
                                    || m.to_lowercase().contains(&needle)
                            })
                            .collect();
                        (!models.is_empty()).then_some((g, models))
                    })
                    .collect();
                let filtered_total: usize =
                    filtered_groups.iter().map(|(_, ms)| ms.len()).sum();

                let mut panel = column![
                    row![
                        text("选择模型 · 全部已配置提供商")
                            .size(11.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                        text(format!(
                            "共 {} 家 / {} 个",
                            filtered_groups.len(),
                            filtered_total
                        ))
                        .size(11.0)
                        .font(mono_font())
                        .color(ink3),
                        space::horizontal(),
                        button(ui_icon(UiIcon::Close, 12.5, ink3))
                            .padding(2)
                            .style(ghost_button(ink3, ink1))
                            .on_press(Message::SettingsToggleSpecialPicker(model_slot)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(8);

                if total_all_models > 5 {
                    let mut srow = row![
                        ui_icon(UiIcon::Search, 13.0, ink3),
                        text_input("按模型名或提供商名筛选…", picker_filter)
                            .size(12.0)
                            .padding([5, 2])
                            .width(Length::Fill)
                            .style(borderless_input(p))
                            .on_input(Message::SettingsSpecialPickerFilter),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center);
                    if !picker_filter.is_empty() {
                        srow = srow.push(
                            button(ui_icon(UiIcon::Close, 11.5, ink3))
                                .padding([2, 4])
                                .style(ghost_button(ink3, ink1))
                                .on_press(Message::SettingsSpecialPickerFilter(String::new())),
                        );
                    }
                    panel = panel.push(
                        container(srow)
                            .width(Length::Fill)
                            .padding([2, 10])
                            .style(move |_| flat_surface(p.bg_tint_solid, 9.0.into())),
                    );
                }

                let mut rows = column![].spacing(2).width(Length::Fill);
                if filtered_groups.is_empty() {
                    rows = rows.push(
                        container(
                            text("没有匹配的模型")
                                .size(12.0)
                                .shaping(text::Shaping::Advanced)
                                .color(ink3),
                        )
                        .padding([10, 8]),
                    );
                } else {
                    for (g_idx, (group, models)) in filtered_groups.into_iter().enumerate() {
                        let prov_entry = providers.iter().find(|pr| pr.id == group.provider_id);
                        let header_row = container(
                            row![
                                leaf_dot(5.5, if group.key_ready { brand } else { coral }),
                                text(group.provider_label.clone())
                                    .size(11.0)
                                    .font(semibold_font())
                                    .wrapping(text::Wrapping::None)
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink3),
                                space::horizontal(),
                                text(format!("{} 个模型", models.len()))
                                    .size(10.0)
                                    .font(mono_font())
                                    .color(ink4),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        )
                        .padding(Padding {
                            top: if g_idx == 0 { 2.0 } else { 8.0 },
                            right: 6.0,
                            bottom: 2.0,
                            left: 6.0,
                        });
                        rows = rows.push(header_row);

                        for model in models {
                            let is_cur =
                                group.provider_id == cur_prov && model == cur_model;
                            let is_main = main_orch
                                == Some((group.provider_id.as_str(), model.as_str()));
                            let unlisted = prov_entry
                                .is_some_and(|pr| !pr.models.iter().any(|m| m == model));
                            let mut r = row![
                                text(model.clone())
                                    .size(12.0)
                                    .font(mono_font())
                                    .wrapping(text::Wrapping::None)
                                    .shaping(text::Shaping::Advanced)
                                    .color(if is_cur { brand_deep } else { ink1 }),
                                space::horizontal(),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .width(Length::Fill);

                            if is_main {
                                r = r.push(
                                    container(
                                        text("当前主模型")
                                            .size(10.0)
                                            .font(semibold_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(ink3),
                                    )
                                    .padding([2, 7])
                                    .style(move |_| flat_surface(p.bg_tint_solid, 999.0.into())),
                                );
                            } else if unlisted {
                                r = r.push(
                                    container(
                                        text("未在列表")
                                            .size(10.0)
                                            .font(semibold_font())
                                            .shaping(text::Shaping::Advanced)
                                            .color(rgba(p.ochre)),
                                    )
                                    .padding([2, 7])
                                    .style(move |_| flat_surface(p.ochre_soft, 999.0.into())),
                                );
                            }
                            if is_cur {
                                r = r.push(ui_icon(UiIcon::Check, 13.5, brand));
                            }

                            rows = rows.push(
                                button(r)
                                    .width(Length::Fill)
                                    .padding([7, 10])
                                    .style(flat_button(
                                        if is_cur {
                                            p.brand_soft
                                        } else {
                                            Color::TRANSPARENT
                                        },
                                        p.bg_tint_hover,
                                        ink1,
                                        8.0.into(),
                                    ))
                                    .on_press(Message::SettingsSetSpecialModel(
                                        role,
                                        group.provider_id.clone(),
                                        model.clone(),
                                    )),
                            );
                        }
                    }
                }

                panel = panel.push(
                    container(paper_scroll(rows, p))
                        .max_height(280.0)
                        .width(Length::Fill),
                );

                card = card.push(
                    container(panel)
                        .width(Length::Fill)
                        .padding(Padding::from([10, 12]))
                        .style(move |_| {
                            flat_surface(p.bg_paper, 12.0.into()).border(Border {
                                color: p.bg_tint_hover,
                                width: 1.0,
                                radius: 12.0.into(),
                            })
                        }),
                );
            }
        } else if show_model_selector && fallback_pair.is_none() {
            card = card.push(
                text("尚未配置可用提供商模型，请先在「模型与提供商」中添加。")
                    .size(11.5)
                    .shaping(text::Shaping::Advanced)
                    .color(coral),
            );
        }

        if let Some(extra) = bottom_extra {
            card = card.push(extra);
        }

        card = card.push(
            text(tip)
                .size(11.2)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );

        container(card)
            .padding(Padding::from([14, 16]))
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into()))
            .into()
    };

    let archivist_mode = match app.settings_draft.blueprint_archivist_mode.trim() {
        "always" => "always",
        "off" => "off",
        _ => "existing_only",
    };
    let archivist_enabled = archivist_mode != "off";
    let raw_archivist_effort = app.settings_draft.blueprint_archivist_effort.trim();
    let archivist_effort_choices_opt = archivist_effort_choices(
        app.full_settings.as_ref(),
        providers,
        &app.settings_draft.blueprint_archivist_provider,
        &app.settings_draft.blueprint_archivist_model,
        raw_archivist_effort,
    );
    let archivist_effort = match &archivist_effort_choices_opt {
        Some(list)
            if !raw_archivist_effort.is_empty()
                && list.iter().any(|e| e == raw_archivist_effort) =>
        {
            raw_archivist_effort
        }
        _ => "",
    };
    let archivist_trigger_row: Element<'a, Message> = row![
        text("触发策略")
            .size(11.5)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink2),
        container(
            row![
                make_seg_btn(
                    "仅已有蓝图（默认）",
                    archivist_mode == "existing_only",
                    Some(Message::SettingsSetBlueprintArchivistMode(
                        "existing_only".into()
                    )),
                ),
                make_seg_btn(
                    "始终开启",
                    archivist_mode == "always",
                    Some(Message::SettingsSetBlueprintArchivistMode("always".into())),
                ),
                make_seg_btn(
                    "已关闭",
                    archivist_mode == "off",
                    Some(Message::SettingsSetBlueprintArchivistMode("off".into())),
                ),
            ]
            .spacing(3)
            .align_y(Alignment::Center),
        )
        .padding(3)
        .style(move |_| flat_surface(p.bg_tint_hover, 10.5.into())),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into();

    let archivist_effort_row: Option<Element<'a, Message>> = if archivist_enabled
        && let Some(levels) = &archivist_effort_choices_opt
    {
        let mut effort_btns = row![make_seg_btn(
            "默认",
            archivist_effort.is_empty(),
            Some(Message::SettingsSetBlueprintArchivistEffort(String::new())),
        )]
        .spacing(3)
        .align_y(Alignment::Center);
        for level in levels {
            effort_btns = effort_btns.push(make_seg_btn(
                effort_button_label(level),
                archivist_effort == level.as_str(),
                Some(Message::SettingsSetBlueprintArchivistEffort(level.clone())),
            ));
        }
        Some(
            row![
                text("思考强度")
                    .size(11.5)
                    .font(semibold_font())
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                container(effort_btns)
                    .padding(3)
                    .style(move |_| flat_surface(p.bg_tint_hover, 10.5.into())),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
        )
    } else {
        None
    };

    let archivist_follow_badge = if has_terra_model {
        let eff = if archivist_effort.is_empty() {
            "medium"
        } else {
            archivist_effort
        };
        format!("自动 · gpt-6.1-terra ({eff})")
    } else {
        let eff = if archivist_effort.is_empty() {
            "low"
        } else {
            archivist_effort
        };
        format!("自动降级 · {eff} 档")
    };
    let archivist_pill_override = if !archivist_enabled {
        Some(status_badge("已关闭".into(), ink4, ink3, p.bg_paper))
    } else if !app.settings_draft.blueprint_archivist_model.trim().is_empty() {
        let prov_label =
            provider_display_label(providers, &app.settings_draft.blueprint_archivist_provider);
        let eff_suffix = if archivist_effort.is_empty() {
            String::new()
        } else {
            format!(" · {archivist_effort}")
        };
        Some(status_badge(
            format!(
                "{prov_label} / {}{eff_suffix}",
                app.settings_draft.blueprint_archivist_model
            ),
            brand,
            brand_deep,
            p.brand_soft,
        ))
    } else {
        Some(status_badge(
            archivist_follow_badge.clone(),
            brand,
            brand_deep,
            p.brand_soft,
        ))
    };

    scol = scol
        .push(render_role_card(
            "子代理委派模型",
            "主 Agent 通过 host.delegate / @virtual 并发派发子任务时调用",
            "提示：想兼顾速度与成本可指定轻量快模型（如 Flash 系列），实现「强主模型编排 + 快模型并发探路」。",
            SpecialModelRole::Delegate,
            SpecialPickerSlot::DelegateProvider,
            SpecialPickerSlot::DelegateModel,
            &app.settings_draft.delegate_provider,
            &app.settings_draft.delegate_model,
            "跟随主模型（默认）",
            "跟随主模型".into(),
            None,
            true,
            None,
            None,
        ))
        .push(render_role_card(
            "蓝图归档模型",
            "每轮对话结束后后台增量更新项目蓝图（KnowledgeGraphArchivist）；无蓝图工作区默认不触发",
            "提示：默认仅在存在 .quickagent/blueprint 的工作区运行，自动优先 gpt-6.1-terra（中档思考、关闭 Fast）或降级至 low 档以节省缓存与费用；也可指定本地轻量模型（如 qwen4 35b）。",
            SpecialModelRole::BlueprintArchivist,
            SpecialPickerSlot::BlueprintArchivistProvider,
            SpecialPickerSlot::BlueprintArchivistModel,
            &app.settings_draft.blueprint_archivist_provider,
            &app.settings_draft.blueprint_archivist_model,
            "自动轻量（优先 gpt-6.1-terra）",
            archivist_follow_badge,
            archivist_pill_override,
            archivist_enabled,
            Some(archivist_trigger_row),
            archivist_effort_row,
        ));

    // Card 2.5 · Observer Model Selector (persisted globally to blueprint_observer_config)
    let raw_obs_effort = app.settings_draft.observer_effort.trim();
    let obs_effort_choices_opt = archivist_effort_choices(
        app.full_settings.as_ref(),
        providers,
        &app.settings_draft.observer_provider,
        &app.settings_draft.observer_model,
        raw_obs_effort,
    );
    let obs_effort = match &obs_effort_choices_opt {
        Some(list) if !raw_obs_effort.is_empty() && list.iter().any(|e| e == raw_obs_effort) => {
            raw_obs_effort
        }
        _ => "",
    };
    let obs_has_custom_model = !app.settings_draft.observer_model.trim().is_empty();
    let obs_pill_override = if obs_has_custom_model {
        let prov_label = provider_display_label(providers, &app.settings_draft.observer_provider);
        let eff_suffix = if obs_effort.is_empty() {
            String::new()
        } else {
            format!(" · {obs_effort}")
        };
        let fast_suffix = if app.settings_draft.observer_fast_mode {
            " · Fast"
        } else {
            ""
        };
        Some(status_badge(
            format!(
                "{prov_label} / {}{eff_suffix}{fast_suffix}",
                app.settings_draft.observer_model
            ),
            brand,
            brand_deep,
            p.brand_soft,
        ))
    } else {
        None
    };
    let obs_bottom_extra: Option<Element<'a, Message>> = if obs_has_custom_model {
        let mut extra_row = row![].spacing(12).align_y(Alignment::Center);
        if let Some(levels) = &obs_effort_choices_opt {
            let mut effort_btns = row![make_seg_btn(
                "默认",
                obs_effort.is_empty(),
                Some(Message::SettingsSetObserverEffort(String::new())),
            )]
            .spacing(3)
            .align_y(Alignment::Center);
            for level in levels {
                effort_btns = effort_btns.push(make_seg_btn(
                    effort_button_label(level),
                    obs_effort == level.as_str(),
                    Some(Message::SettingsSetObserverEffort(level.clone())),
                ));
            }
            extra_row = extra_row
                .push(
                    text("思考强度")
                        .size(11.5)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                )
                .push(
                    container(effort_btns)
                        .padding(3)
                        .style(move |_| flat_surface(p.bg_tint_hover, 10.5.into())),
                );
        }
        extra_row = extra_row.push(
            container(make_seg_btn(
                "Fast 模式",
                app.settings_draft.observer_fast_mode,
                Some(Message::SettingsToggleObserverFastMode),
            ))
            .padding(3)
            .style(move |_| flat_surface(p.bg_tint_hover, 10.5.into())),
        );
        Some(extra_row.into())
    } else {
        None
    };

    scol = scol.push(render_role_card(
        "观察者模型",
        "后台观察者（Observer）审阅每轮成果、发现盲区与自动驱动下一步目标时调用；全局生效于所有新会话",
        "提示：与右侧观察者面板的模型选择双向同步；推荐指定高性价比强推理模型（如 DeepSeek），在主模型专注编码时持续把关验收。",
        SpecialModelRole::Observer,
        SpecialPickerSlot::ObserverProvider,
        SpecialPickerSlot::ObserverModel,
        &app.settings_draft.observer_provider,
        &app.settings_draft.observer_model,
        "跟随主会话（默认）",
        "跟随主会话".into(),
        obs_pill_override,
        true,
        None,
        obs_bottom_extra,
    ));

    // Card 2.75 · HermitCrab Memory Engine & Teacher Model
    let hc_mode = match app.settings_draft.hermitcrab_teacher_mode.trim() {
        "off" => "off",
        _ => "ask_when_uncertain",
    };
    let hc_teacher_enabled = hc_mode != "off";
    let hc_trigger_row: Element<'a, Message> = row![
        text("提问策略")
            .size(11.5)
            .font(semibold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink2),
        container(
            row![
                make_seg_btn(
                    "自知不懂时提问（推荐）",
                    hc_mode == "ask_when_uncertain",
                    Some(Message::SettingsSetHermitCrabTeacherMode(
                        "ask_when_uncertain".into()
                    )),
                ),
                make_seg_btn(
                    "已关闭（纯本地）",
                    hc_mode == "off",
                    Some(Message::SettingsSetHermitCrabTeacherMode("off".into())),
                ),
            ]
            .spacing(3)
            .align_y(Alignment::Center),
        )
        .padding(3)
        .style(move |_| flat_surface(p.bg_tint_hover, 10.5.into())),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into();

    let hc_pill_override = if !hc_teacher_enabled {
        Some(status_badge("已关闭 · 纯本地".into(), ink4, ink3, p.bg_paper))
    } else if !app.settings_draft.hermitcrab_teacher_model.trim().is_empty() {
        let prov_label =
            provider_display_label(providers, &app.settings_draft.hermitcrab_teacher_provider);
        Some(status_badge(
            format!(
                "{prov_label} / {} · 按需提问",
                app.settings_draft.hermitcrab_teacher_model
            ),
            brand,
            brand_deep,
            p.brand_soft,
        ))
    } else {
        Some(status_badge(
            "纯本地运行（未指定老师）".into(),
            ink4,
            ink3,
            p.bg_paper,
        ))
    };

    scol = scol.push(render_role_card(
        "寄居蟹记忆引擎 · 老师模型",
        "本地纯 CPU 寄居蟹记忆引擎平时独立检索（0 LLM 调用）；仅在遇到生词盲区、低置信度或未解四方 V-冲突时异步向老师请教并本地自验落盘",
        "提示：推荐指定内网本地大模型（如 201 的 qwen4-35b-a3b，零数据外发、零费用）或 DeepSeek；保存后自动下发给寄居蟹引擎生效。",
        SpecialModelRole::HermitCrabTeacher,
        SpecialPickerSlot::HermitCrabTeacherProvider,
        SpecialPickerSlot::HermitCrabTeacherModel,
        &app.settings_draft.hermitcrab_teacher_provider,
        &app.settings_draft.hermitcrab_teacher_model,
        "仅本地运行（不请老师）",
        "纯本地运行".into(),
        hc_pill_override,
        hc_teacher_enabled,
        Some(hc_trigger_row),
        None,
    ));

    // Card 3 · Real Web Search Credential Selector (official DeepSeek providers only)
    let cur_ws = app.settings_draft.web_search_provider.trim();
    let eligible_ds: Vec<&EditableProvider> = providers
        .iter()
        .filter(|pr| !pr.id.trim().is_empty() && is_official_deepseek_url(&pr.url))
        .collect();
    let matched_ds = eligible_ds.iter().copied().find(|pr| pr.id == cur_ws);
    let has_invalid_saved_ws = !cur_ws.is_empty() && matched_ds.is_none();

    let ws_pill = if cur_ws.is_empty() {
        status_badge("内置免费搜索".into(), brand, brand_deep, p.brand_soft)
    } else if let Some(pr) = matched_ds {
        let key_ready = pr.has_api_key || !pr.api_key_input.trim().is_empty();
        if key_ready {
            status_badge(
                format!("已启用 · {}", provider_display_label(providers, &pr.id)),
                brand,
                brand_deep,
                p.brand_soft,
            )
        } else {
            status_badge(
                format!("缺少 API Key · {}", pr.id),
                coral,
                coral,
                p.coral_soft,
            )
        }
    } else {
        status_badge(format!("配置无效 · {cur_ws}"), coral, coral, p.coral_soft)
    };

    let ws_option_card = |active: bool,
                          dot: Color,
                          title_str: String,
                          sub_str: String,
                          mono_sub: bool,
                          badge_opt: Option<(&'static str, Color, Color)>,
                          msg: Message|
     -> Element<'a, Message> {
        let mut r = row![
            leaf_dot(6.5, dot),
            column![
                text(title_str)
                    .size(12.5)
                    .font(if active { semibold_font() } else { ui_font() })
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(if active { brand_deep } else { ink1 }),
                text(sub_str)
                    .size(if mono_sub { 10.8 } else { 11.2 })
                    .font(if mono_sub { mono_font() } else { ui_font() })
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(9)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if let Some((b_text, b_fg, b_bg)) = badge_opt {
            r = r.push(
                container(
                    text(b_text)
                        .size(10.0)
                        .font(semibold_font())
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(b_fg),
                )
                .padding([2, 8])
                .style(move |_| flat_surface(b_bg, 999.0.into())),
            );
        }
        if active {
            r = r.push(ui_icon(UiIcon::Check, 13.5, brand));
        }

        button(r)
            .width(Length::Fill)
            .padding([9, 12])
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(
                        if active {
                            p.brand_soft
                        } else if hovered {
                            p.bg_tint_hover
                        } else {
                            p.bg_paper
                        }
                        .into(),
                    ),
                    text_color: ink1,
                    border: Border {
                        color: if active { brand } else { Color::TRANSPARENT },
                        width: if active { 1.0 } else { 0.0 },
                        radius: 11.0.into(),
                    },
                    ..button::Style::default()
                }
            })
            .on_press(msg)
            .into()
    };

    let mut ws_options = column![ws_option_card(
        cur_ws.is_empty(),
        if cur_ws.is_empty() { brand } else { ink4 },
        "内置免费搜索（默认 · 免 Key）".into(),
        "未选择 DeepSeek 凭据时，自动使用 Bing 免 Key 检索与网页直连抓取".into(),
        false,
        Some((
            "免 Key",
            brand_deep,
            if cur_ws.is_empty() { p.bg_paper } else { p.brand_soft },
        )),
        Message::SettingsSetWebSearch(String::new()),
    )]
    .spacing(6)
    .width(Length::Fill);

    for pr in &eligible_ds {
        let active = cur_ws == pr.id;
        let key_ready = pr.has_api_key || !pr.api_key_input.trim().is_empty();
        ws_options = ws_options.push(ws_option_card(
            active,
            if key_ready { brand } else { coral },
            provider_display_label(providers, &pr.id),
            format!("{} · {}", pr.id, pr.url.trim()),
            true,
            Some(if key_ready {
                ("已配 Key", brand_deep, if active { p.bg_paper } else { p.brand_soft })
            } else {
                ("未填 Key", coral, p.coral_soft)
            }),
            Message::SettingsSetWebSearch(pr.id.clone()),
        ));
    }

    let mut ws_card = column![
        row![
            column![
                typo::title("联网搜索凭据", TitleLevel::H4, p),
                typo::secondary(
                    "默认已启用免 Key 内置搜索（Bing）；选择下方官方 DeepSeek 凭据（api.deepseek.com）可升级为 DeepSeek 搜索与抓取服务",
                    p,
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
            ws_pill,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        ws_options,
    ]
    .spacing(11);

    if has_invalid_saved_ws {
        ws_card = ws_card.push(
            text(format!(
                "当前保存的「{cur_ws}」不是有效的官方 DeepSeek 提供商，联网搜索将无法调用；请选择上方有效凭据或关闭。"
            ))
            .size(11.5)
            .shaping(text::Shaping::Advanced)
            .color(coral),
        );
    }

    if eligible_ds.is_empty()
        || matched_ds.is_some_and(|pr| !pr.has_api_key && pr.api_key_input.trim().is_empty())
    {
        let hint = if eligible_ds.is_empty() {
            "未检测到官方 DeepSeek 提供商（URL 需为 https://api.deepseek.com）。"
        } else {
            "当前选中的 DeepSeek 提供商尚未填写 API Key，联网搜索前请先补全。"
        };
        ws_card = ws_card.push(
            row![
                text(hint)
                    .size(11.2)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2)
                    .width(Length::Fill),
                button(
                    text("去「模型与提供商」配置 →")
                        .size(11.2)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(brand_deep),
                )
                .padding([5, 11])
                .style(flat_button(p.brand_soft, p.bg_tint_hover, brand_deep, 8.0.into()))
                .on_press(Message::SelectSettingsTab(SettingsTab::Models)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    scol = scol.push(
        container(ws_card)
            .padding(Padding::from([14, 16]))
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 14.0.into())),
    );

    paper_scroll(scol, p).height(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{ModelCapSummary, ProviderEntry};

    #[test]
    fn official_deepseek_url_matcher_matches_backend_route_rules() {
        assert!(is_official_deepseek_url("https://api.deepseek.com"));
        assert!(is_official_deepseek_url("https://api.deepseek.com/v1"));
        assert!(is_official_deepseek_url("https://API.DEEPSEEK.COM:443/v1"));
        assert!(!is_official_deepseek_url("http://api.deepseek.com/v1"));
        assert!(!is_official_deepseek_url("https://api.deepseek.com:8443/v1"));
        assert!(!is_official_deepseek_url("https://user:pass@api.deepseek.com/v1"));
        assert!(!is_official_deepseek_url("https://proxy.example.com/v1"));
    }

    #[test]
    fn special_model_pickers_expose_all_providers_and_preserve_unlisted_selection() {
        let providers = vec![
            EditableProvider {
                id: "deepseek".into(),
                display_name: "DeepSeek".into(),
                url: "https://api.deepseek.com/v1".into(),
                models: (1..=15).map(|i| format!("ds-m{i}")).collect(),
                has_api_key: true,
                ..EditableProvider::default()
            },
            EditableProvider {
                id: "subapi".into(),
                display_name: "SubAPI 中转".into(),
                url: "https://sub.example.com/v1".into(),
                models: vec!["gpt-6.1-sol".into(), "gpt-6.2-sol".into()],
                has_api_key: true,
                ..EditableProvider::default()
            },
        ];
        let p_choices = provider_choices(&providers, "subapi");
        assert_eq!(p_choices.len(), 2);
        assert_eq!(p_choices[0].label, "DeepSeek");
        assert_eq!(p_choices[1].label, "SubAPI 中转 (subapi)");

        let ds_models = models_for_provider(&providers, "deepseek", "");
        assert_eq!(ds_models.len(), 15, "must not truncate at 12 models");

        let sub_models = models_for_provider(&providers, "subapi", "custom-vision-v1");
        assert_eq!(sub_models[0], "custom-vision-v1");
        assert_eq!(sub_models.len(), 3);

        let all_groups = all_provider_model_groups(&providers, "subapi", "gpt-6.2-sol");
        assert_eq!(all_groups.len(), 2, "must list every configured provider");
        assert_eq!(all_groups[0].models.len(), 15);
        assert_eq!(all_groups[1].models.len(), 2);
        assert_eq!(
            first_available_pair(&providers, Some(("subapi", "gpt-6.2-sol"))),
            Some(("subapi".into(), "gpt-6.2-sol".into()))
        );
    }

    #[test]
    fn archivist_effort_choices_follow_selected_model_capabilities() {
        let mut caps = std::collections::HashMap::new();
        caps.insert(
            "deepseek-flash".to_owned(),
            ModelCapSummary {
                reasoning_efforts: vec!["low".into(), "high".into(), "max".into()],
                ..ModelCapSummary::default()
            },
        );
        let mut presets = std::collections::HashMap::new();
        presets.insert(
            "deepseek-flash".to_owned(),
            crate::kernel::ModelPresetInfo {
                id: "deepseek-flash".into(),
                vendor_id: "deepseek".into(),
                reasoning_efforts: vec!["low".into(), "high".into(), "max".into()],
                ..Default::default()
            },
        );
        presets.insert(
            "gpt-6.3-astra".to_owned(),
            crate::kernel::ModelPresetInfo {
                id: "gpt-6.3-astra".into(),
                vendor_id: "openai".into(),
                reasoning_efforts: vec![
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                    "xhigh".into(),
                    "max".into(),
                ],
                ..Default::default()
            },
        );
        let fs = FullSettingsData {
            providers: vec![ProviderEntry {
                id: "deepseek-self".into(),
                models: vec!["deepseek-flash".into()],
                model_capabilities: caps,
                ..ProviderEntry::default()
            }],
            model_presets: presets,
            ..FullSettingsData::default()
        };
        let draft_providers = vec![EditableProvider {
            id: "deepseek-relay".into(),
            preset_vendor: "deepseek".into(),
            models: vec!["deepseek-v4.1-flash-1214".into()],
            ..EditableProvider::default()
        }];
        // Hidden initially in automatic mode when no effort was previously chosen.
        assert_eq!(archivist_effort_choices(Some(&fs), &draft_providers, "", "", ""), None);
        // Shown if an effort was previously saved in automatic mode so user can reset it.
        assert!(archivist_effort_choices(Some(&fs), &draft_providers, "", "", "low").is_some());
        // Switches dynamically per selected vendor/model (including relay aliases).
        assert_eq!(
            archivist_effort_choices(
                Some(&fs),
                &draft_providers,
                "deepseek-relay",
                "deepseek-v4.1-flash-1214",
                ""
            ),
            Some(vec!["low".into(), "high".into(), "max".into()])
        );
        assert_eq!(
            archivist_effort_choices(Some(&fs), &draft_providers, "openai", "gpt-6.3-astra", ""),
            Some(vec![
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
                "max".into()
            ])
        );
        // Hidden for unknown model with no declared thinking levels unless previously set.
        assert_eq!(
            archivist_effort_choices(Some(&fs), &draft_providers, "custom", "plain-text-v1", ""),
            None
        );
    }
}

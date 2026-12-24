//! Settings save payload sanitization helpers.
//!
//! Ensures deleting/renaming providers, changing protocols, switching vendor
//! presets, or holding stale reasoning efforts on dedicated/main models never
//! deadlocks saving unrelated settings with HTTP 400.

use crate::kernel::FullSettingsData;
use crate::state::EditableProvider;
use serde_json::json;

pub(super) fn is_agent_api_type(api_type: &str) -> bool {
    matches!(
        api_type.trim(),
        "openai-completions" | "openai-responses" | "anthropic-messages" | "google-gemini"
    )
}

pub(super) fn apply_orchestrator_fallback(
    root: &mut serde_json::Map<String, serde_json::Value>,
    current_provider: &str,
    current_model: &str,
    providers: &[EditableProvider],
) {
    let cur_p = current_provider.trim();
    let cur_m = current_model.trim();
    let cur_valid = !cur_p.is_empty()
        && !cur_m.is_empty()
        && (cur_p.starts_with("builtin-")
            || providers.iter().any(|p| {
                p.id.trim() == cur_p
                    && is_agent_api_type(&p.api_type)
                    && p.models.iter().any(|m| m.trim() == cur_m)
            }));
    if cur_valid {
        return;
    }
    let fallback = providers.iter().find_map(|p| {
        let pid = p.id.trim();
        if pid.is_empty() || !is_agent_api_type(&p.api_type) {
            return None;
        }
        let model = p.models.iter().map(|m| m.trim()).find(|m| !m.is_empty())?;
        Some((pid.to_owned(), model.to_owned()))
    });
    match fallback {
        Some((provider, model)) => {
            root.insert("orchestrator_provider".into(), json!(provider));
            root.insert("orchestrator_model".into(), json!(model));
        }
        None => {
            root.insert("orchestrator_provider".into(), serde_json::Value::Null);
            root.insert("orchestrator_model".into(), serde_json::Value::Null);
        }
    }
    root.insert("reasoning_effort".into(), json!(""));
    root.insert("fast_mode".into(), json!(false));
}

/// Prune dangling `plugin_models` entries whose provider/model no longer exists in the
/// saved catalog. When a plugin's previously non-empty whitelist becomes empty after pruning,
/// remove the plugin key so it falls back to following the global/default models instead of
/// becoming denied or deadlocking SettingsSave.
pub(super) fn prune_stale_plugin_models(
    root: &mut serde_json::Map<String, serde_json::Value>,
    providers: &[EditableProvider],
) {
    let Some(plugin_models) = root.get_mut("plugin_models").and_then(|v| v.as_object_mut()) else {
        return;
    };
    let mut keys_to_remove = Vec::new();
    for (plugin, val) in plugin_models.iter_mut() {
        let Some(arr) = val.as_array_mut() else {
            continue;
        };
        if arr.is_empty() {
            // Preserve explicit deny policies (`[]`).
            continue;
        }
        arr.retain(|entry| {
            let pid = entry
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let mid = entry
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            !pid.is_empty()
                && !mid.is_empty()
                && providers.iter().any(|p| {
                    p.id.trim() == pid
                        && is_agent_api_type(&p.api_type)
                        && p.models.iter().any(|m| m.trim() == mid)
                })
        });
        if arr.is_empty() {
            keys_to_remove.push(plugin.clone());
        }
    }
    for key in keys_to_remove {
        plugin_models.remove(&key);
    }
}

/// If a dedicated task model (`visual_tool`, `delegate_agent`, `blueprint_archivist`) points to
/// a provider or model that was removed/renamed from the catalog, clear it so it falls back to
/// following the default orchestrator model instead of blocking settings save with HTTP 400.
pub(super) fn sanitize_special_model_ref(
    provider: &str,
    model: &str,
    orch_provider: &str,
    orch_model: &str,
    providers: &[EditableProvider],
) -> (String, String) {
    let p = provider.trim();
    let m = model.trim();
    if p.is_empty() && m.is_empty() {
        return (String::new(), String::new());
    }
    let effective_p = if p.is_empty() {
        orch_provider.trim()
    } else {
        p
    };
    let effective_m = if m.is_empty() { orch_model.trim() } else { m };
    let valid = !effective_p.is_empty()
        && !effective_m.is_empty()
        && (effective_p.starts_with("builtin-")
            || providers.iter().any(|prov| {
                prov.id.trim() == effective_p
                    && is_agent_api_type(&prov.api_type)
                    && prov.models.iter().any(|item| item.trim() == effective_m)
            }));
    if valid {
        (p.to_owned(), m.to_owned())
    } else {
        (String::new(), String::new())
    }
}

pub(super) fn merge_special_model_settings(
    existing: Option<&serde_json::Value>,
    provider: &str,
    model: &str,
) -> serde_json::Value {
    let mut obj = existing
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let prev_provider = obj
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let prev_model = obj
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let next_provider = provider.trim();
    let next_model = model.trim();
    if prev_provider != next_provider || prev_model != next_model {
        obj.remove("reasoning_effort");
    }
    obj.insert("provider".into(), json!(next_provider));
    obj.insert("model".into(), json!(next_model));
    serde_json::Value::Object(obj)
}

pub(super) fn sanitize_web_search_provider(
    selected: &str,
    providers: &[EditableProvider],
) -> String {
    let id = selected.trim();
    if id.is_empty() {
        return String::new();
    }
    let valid = providers.iter().any(|p| {
        p.id.trim() == id
            && crate::views::extra_views::settings_special_models::is_official_deepseek_url(&p.url)
    });
    if valid {
        id.to_owned()
    } else {
        String::new()
    }
}

pub(super) fn sanitize_image_generation(
    root: &mut serde_json::Map<String, serde_json::Value>,
    providers: &[EditableProvider],
) {
    let Some(img) = root.get("image_generation").and_then(|v| v.as_object()) else {
        return;
    };
    let pid = img
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if pid.is_empty() {
        return;
    }
    let valid = providers.iter().any(|p| {
        p.id.trim() == pid
            && matches!(
                p.api_type.trim(),
                "openai-completions" | "openai-responses"
            )
    });
    if !valid {
        root.insert("image_generation".into(), json!({}));
    }
}

pub(super) fn sanitize_model_effort(
    effort: &str,
    fs: Option<&FullSettingsData>,
    provider: &str,
    model: &str,
) -> String {
    let e = effort.trim();
    if e.is_empty() {
        return String::new();
    }
    let supported = crate::views::extra_views::settings_special_models::supported_efforts_for_model(
        fs, provider, model,
    );
    if !supported.is_empty() && !supported.iter().any(|s| s == e) {
        String::new()
    } else {
        e.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{ModelCapSummary, ProviderEntry};
    use std::collections::HashMap;

    fn make_provider(id: &str, url: &str, api_type: &str, models: &[&str]) -> EditableProvider {
        EditableProvider {
            id: id.to_owned(),
            url: url.to_owned(),
            api_type: api_type.to_owned(),
            models: models.iter().map(|m| (*m).to_owned()).collect(),
            ..EditableProvider::default()
        }
    }

    #[test]
    fn web_search_and_image_generation_sanitize_stale_providers() {
        let providers = vec![
            make_provider(
                "ds-relay",
                "http://192.168.99.122:8082/v1",
                "anthropic-messages",
                &["deepseek-flash"],
            ),
            make_provider(
                "ds-official",
                "https://api.deepseek.com/anthropic",
                "anthropic-messages",
                &["deepseek-flash"],
            ),
        ];
        assert_eq!(sanitize_web_search_provider("ds-official", &providers), "ds-official");
        assert_eq!(sanitize_web_search_provider("ds-relay", &providers), "");
        assert_eq!(sanitize_web_search_provider("deleted-ds", &providers), "");

        let mut root = json!({
            "image_generation": {"provider": "ds-relay", "model": "gpt-image-2"}
        });
        sanitize_image_generation(root.as_object_mut().unwrap(), &providers);
        assert_eq!(root["image_generation"], json!({}));
    }

    #[test]
    fn model_effort_sanitizes_against_supported_levels() {
        let mut caps = HashMap::new();
        caps.insert(
            "deepseek-flash".to_owned(),
            ModelCapSummary {
                reasoning_efforts: vec!["low".into(), "high".into(), "max".into()],
                ..ModelCapSummary::default()
            },
        );
        let fs = FullSettingsData {
            providers: vec![ProviderEntry {
                id: "ds".into(),
                models: vec!["deepseek-flash".into()],
                model_capabilities: caps,
                ..ProviderEntry::default()
            }],
            ..FullSettingsData::default()
        };
        assert_eq!(sanitize_model_effort("medium", Some(&fs), "ds", "deepseek-flash"), "");
        assert_eq!(sanitize_model_effort("none", Some(&fs), "ds", "deepseek-flash"), "");
        assert_eq!(sanitize_model_effort("high", Some(&fs), "ds", "deepseek-flash"), "high");
        assert_eq!(sanitize_model_effort("max", Some(&fs), "ds", "deepseek-flash"), "max");
    }
}

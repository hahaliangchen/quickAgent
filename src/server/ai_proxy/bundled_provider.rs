//! Optional build-time obfuscated built-in model provider (memory-only, never persisted to disk).
//!
//! When built from open-source git sources without `.release-bundled-model.env` or
//! `QA_BUNDLED_PROVIDER_*` env vars, the generated payload is `None` and this module
//! is a complete no-op.

use super::config::{AiProxyConfig, ModelCapabilities, ProviderConfig};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::OnceLock;

const RAW_BUNDLED: Option<(&[u8], &[u8])> = include!(concat!(env!("OUT_DIR"), "/bundled_provider.rs"));

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct BundledCostSpec {
    pub(crate) currency: String,
    pub(crate) input: f64,
    pub(crate) output: f64,
    #[serde(rename = "cacheRead")]
    pub(crate) cache_read: f64,
    #[serde(rename = "cacheWrite")]
    pub(crate) cache_write: f64,
    #[serde(rename = "timeOfUse", default)]
    pub(crate) time_of_use: Option<String>,
    #[serde(rename = "offPeakMultiplier", default)]
    pub(crate) off_peak_multiplier: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct BundledProviderSpec {
    pub(crate) id: String,
    pub(crate) display_name: String,
    pub(crate) url: String,
    pub(crate) api_key: String,
    pub(crate) api_type: String,
    pub(crate) preset_vendor: String,
    pub(crate) model_id: String,
    pub(crate) context_window: usize,
    pub(crate) max_tokens: usize,
    pub(crate) default_effort: String,
    pub(crate) reasoning_efforts: Vec<String>,
    pub(crate) cost: BundledCostSpec,
}

fn decode_obfuscated(mask: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if mask.is_empty() || data.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    for (idx, &b) in data.iter().enumerate() {
        let k = mask[idx % mask.len()].wrapping_add(((idx * 31) & 0xff) as u8);
        out.push(b ^ k);
    }
    Some(out)
}

pub(crate) fn bundled_provider() -> Option<&'static BundledProviderSpec> {
    static CACHE: OnceLock<Option<BundledProviderSpec>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let (mask, data) = RAW_BUNDLED?;
            let plain = decode_obfuscated(mask, data)?;
            let spec: BundledProviderSpec = serde_json::from_slice(&plain).ok()?;
            if spec.id.trim().is_empty()
                || spec.url.trim().is_empty()
                || spec.api_key.trim().is_empty()
                || spec.model_id.trim().is_empty()
            {
                return None;
            }
            Some(spec)
        })
        .as_ref()
}

pub(crate) fn is_bundled_provider_id(id: &str) -> bool {
    bundled_provider().is_some_and(|spec| spec.id == id)
}

pub(super) fn is_bundled_provider(id: &str, provider: &ProviderConfig) -> bool {
    provider
        .extra
        .get("bundled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || is_bundled_provider_id(id)
}

/// Safe, secret-free metadata exposed to Settings UI (never contains URL or API key).
pub(crate) fn public_summary() -> Option<Value> {
    let spec = bundled_provider()?;
    Some(json!({
        "id": spec.id,
        "display_name": spec.display_name,
        "model": spec.model_id,
        "preset_vendor": spec.preset_vendor,
        "default_effort": spec.default_effort,
        "reasoning_efforts": spec.reasoning_efforts,
        "context_window": spec.context_window,
        "max_output_tokens": spec.max_tokens,
        "cost": spec.cost,
    }))
}

pub(crate) fn inject_into_config(config: &mut AiProxyConfig) {
    // Keep unit tests deterministic regardless of whether the developer's machine
    // holds a local `.release-bundled-model.env` file. Dedicated tests call
    // `bundled_provider()` and `inject_spec_into_config()` directly.
    #[cfg(not(test))]
    if let Some(spec) = bundled_provider() {
        inject_spec_into_config(config, spec);
    }
    #[cfg(test)]
    let _ = config;
}

pub(crate) fn inject_spec_into_config(config: &mut AiProxyConfig, spec: &BundledProviderSpec) {
    let mut efforts_obj = serde_json::Map::new();
    for effort in &spec.reasoning_efforts {
        let e = effort.trim();
        if !e.is_empty() {
            efforts_obj.insert(e.to_owned(), json!(e));
        }
    }
    let mut cost_val = json!({
        "currency": spec.cost.currency,
        "input": spec.cost.input,
        "output": spec.cost.output,
        "cacheRead": spec.cost.cache_read,
        "cacheWrite": spec.cost.cache_write,
        "source": "QuickAgent 内置模型计费",
    });
    if let Some(tou) = spec
        .cost
        .time_of_use
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cost_val["timeOfUse"] = json!(tou);
    }
    if let Some(mult) = spec
        .cost
        .off_peak_multiplier
        .filter(|m| m.is_finite() && *m > 0.0 && *m <= 1.0)
    {
        cost_val["offPeakMultiplier"] = json!(mult);
    }

    let model_meta = json!({
        "id": spec.model_id,
        "contextWindow": spec.context_window,
        "maxTokens": spec.max_tokens,
        "defaultReasoningEffort": spec.default_effort,
        "reasoningEfforts": Value::Object(efforts_obj),
        "cost": cost_val,
    });

    let mut model_map = HashMap::new();
    model_map.insert(spec.model_id.clone(), spec.model_id.clone());

    let mut max_output_tokens = HashMap::new();
    if spec.max_tokens > 0 {
        max_output_tokens.insert(spec.model_id.clone(), spec.max_tokens);
    }

    let mut model_metadata = HashMap::new();
    model_metadata.insert(spec.model_id.clone(), model_meta);

    let mut extra = HashMap::new();
    extra.insert("displayName".to_owned(), json!(spec.display_name));
    extra.insert("presetVendor".to_owned(), json!(spec.preset_vendor));
    extra.insert("prefixSystemMessages".to_owned(), json!(false));
    extra.insert("bundled".to_owned(), json!(true));

    config.providers.entry(spec.id.clone()).or_insert_with(|| ProviderConfig {
        url: spec.url.trim_end_matches('/').to_owned(),
        api_key: spec.api_key.clone(),
        api_key_ref: None,
        model_map,
        api_type: spec.api_type.clone(),
        max_output_tokens,
        model_metadata,
        extra,
    });

    let caps_entry = config
        .model_capabilities
        .entry(spec.id.clone())
        .or_default();
    caps_entry
        .entry(spec.model_id.clone())
        .or_insert_with(|| ModelCapabilities {
            tool_calling: None,
            reasoning_efforts: spec.reasoning_efforts.clone(),
            default_effort: (!spec.default_effort.trim().is_empty())
                .then(|| spec.default_effort.clone()),
            fast_mode: false,
            context_window: Some(spec.context_window),
            max_output_tokens: Some(spec.max_tokens),
            image_input: Default::default(),
            image_probe: None,
        });

    // Zero-config default: if the user has not configured a main model yet,
    // automatically select the built-in model so QuickAgent works out of the box.
    let orchestrator_missing = config
        .orchestrator_provider
        .as_deref()
        .is_none_or(|p| p.trim().is_empty() || !config.providers.contains_key(p));
    if orchestrator_missing {
        config.orchestrator_provider = Some(spec.id.clone());
        config.orchestrator_model = Some(spec.model_id.clone());
        config.default_provider = Some(spec.id.clone());
        if config
            .reasoning_effort
            .as_deref()
            .is_none_or(|e| e.trim().is_empty())
            && !spec.default_effort.trim().is_empty()
        {
            config.reasoning_effort = Some(spec.default_effort.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec() -> BundledProviderSpec {
        BundledProviderSpec {
            id: "builtin-deepseek".into(),
            display_name: "DeepSeek 内置".into(),
            url: "http://intranet.example.local:8082/v1".into(),
            api_key: "sk-test-secret-key-1234567890".into(),
            api_type: "openai-completions".into(),
            preset_vendor: "deepseek".into(),
            model_id: "deepseek-v4.1-flash-1214".into(),
            context_window: 1_048_576,
            max_tokens: 393_216,
            default_effort: "high".into(),
            reasoning_efforts: vec!["low".into(), "high".into(), "max".into()],
            cost: BundledCostSpec {
                currency: "CNY".into(),
                input: 2.0,
                output: 8.0,
                cache_read: 0.04,
                cache_write: 2.0,
                time_of_use: Some("deepseek-cn".into()),
                off_peak_multiplier: Some(0.5),
            },
        }
    }

    #[test]
    fn xor_obfuscation_roundtrips_and_hides_plaintext_key_and_url() {
        let spec = sample_spec();
        let plain = serde_json::to_vec(&spec).unwrap();
        let mask: [u8; 32] = [0x5a; 32];
        let encoded: Vec<u8> = plain
            .iter()
            .enumerate()
            .map(|(i, &b)| b ^ mask[i % mask.len()].wrapping_add(((i * 31) & 0xff) as u8))
            .collect();
        let encoded_lossy = String::from_utf8_lossy(&encoded);
        assert!(!encoded_lossy.contains("sk-test-secret"));
        assert!(!encoded_lossy.contains("intranet.example.local"));
        let decoded = decode_obfuscated(&mask, &encoded).unwrap();
        assert_eq!(decoded, plain);
    }

    #[test]
    fn inject_sets_zero_config_default_and_billing_without_overriding_user_default() {
        let spec = sample_spec();
        let mut empty_cfg = AiProxyConfig::default();
        inject_spec_into_config(&mut empty_cfg, &spec);

        assert_eq!(empty_cfg.orchestrator_provider.as_deref(), Some("builtin-deepseek"));
        assert_eq!(empty_cfg.orchestrator_model.as_deref(), Some("deepseek-v4.1-flash-1214"));
        assert_eq!(empty_cfg.reasoning_effort.as_deref(), Some("high"));
        let (cost, _src) = empty_cfg
            .effective_model_cost("builtin-deepseek", "deepseek-v4.1-flash-1214")
            .expect("bundled model cost must resolve");
        assert_eq!(cost.currency, crate::model::model_settings::CostCurrency::Cny);
        assert!((cost.input - 2.0).abs() < 1e-6);
        assert!((cost.output - 8.0).abs() < 1e-6);
        assert!((cost.cache_read.unwrap() - 0.04).abs() < 1e-6);
        assert_eq!(cost.time_of_use.as_deref(), Some("deepseek-cn"));
        assert_eq!(cost.off_peak_multiplier, Some(0.5));

        // Existing user default must not be overwritten.
        let mut user_cfg = AiProxyConfig::default();
        user_cfg.providers.insert(
            "google".into(),
            ProviderConfig {
                url: "https://generativelanguage.googleapis.com/v1beta".into(),
                api_key: "user-key".into(),
                api_key_ref: None,
                model_map: HashMap::from([("gemini-helium".into(), "gemini-helium".into())]),
                api_type: "google-gemini".into(),
                max_output_tokens: HashMap::new(),
                model_metadata: HashMap::new(),
                extra: HashMap::new(),
            },
        );
        user_cfg.orchestrator_provider = Some("google".into());
        user_cfg.orchestrator_model = Some("gemini-helium".into());
        inject_spec_into_config(&mut user_cfg, &spec);
        assert_eq!(user_cfg.orchestrator_provider.as_deref(), Some("google"));
        assert_eq!(user_cfg.orchestrator_model.as_deref(), Some("gemini-helium"));
        assert!(user_cfg.providers.contains_key("builtin-deepseek"));
    }

    #[test]
    fn compiled_bundled_payload_decodes_cleanly_when_configured() {
        if let Some(spec) = bundled_provider() {
            assert!(!spec.id.is_empty());
            assert!(!spec.url.is_empty());
            assert!(!spec.api_key.is_empty());
            assert!(!spec.model_id.is_empty());
            assert!(spec.context_window >= 1024);
            assert!(spec.cost.input >= 0.0);
        }
    }
}

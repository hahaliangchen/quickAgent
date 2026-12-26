//! Provider/model configuration, capability metadata, YAML persistence, and pricing catalog.

use anyhow::Context as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::Path;

use crate::server::external_models;

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ProviderConfig {
    pub(super) url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) api_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) api_key_ref: Option<String>,
    #[serde(default)]
    pub(super) model_map: HashMap<String, String>,
    /// "openai" (default) or "anthropic".  Anthropic-type providers receive
    /// raw pass-through — no request/response format conversion.
    #[serde(default = "default_api_type")]
    pub(super) api_type: String,
    /// Upstream model id -> declared `maxTokens` in the DSH model entry.
    #[serde(skip)]
    pub(super) max_output_tokens: HashMap<String, usize>,
    #[serde(skip)]
    pub(super) model_metadata: HashMap<String, Value>,
    #[serde(flatten)]
    pub(super) extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct ModelCapabilities {
    #[serde(default)]
    pub(super) tool_calling: Option<bool>,
    #[serde(default)]
    pub(super) reasoning_efforts: Vec<String>,
    #[serde(default)]
    pub(super) default_effort: Option<String>,
    #[serde(default)]
    pub(super) fast_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) context_window: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) max_output_tokens: Option<usize>,
    #[serde(default)]
    pub(super) image_input: crate::media::visual_artifacts::ImageCapability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) image_probe: Option<Value>,
}

impl ProviderConfig {
    pub(super) fn explicit_preset_vendor(&self) -> Option<&str> {
        self.extra
            .get("presetVendor")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub(super) fn preset_vendor(&self, provider_id: &str) -> Option<&'static str> {
        match self.explicit_preset_vendor() {
            Some(v) if v.eq_ignore_ascii_case("custom") || v.eq_ignore_ascii_case("none") => None,
            Some(v) => crate::model::model_presets::canonical_vendor_id(v),
            None => {
                let models: Vec<String> = self.model_map.keys().cloned().collect();
                crate::model::model_presets::infer_vendor_id(provider_id, &self.url, &models)
            }
        }
    }

    pub(super) fn cost_multiplier(&self) -> f64 {
        self.extra
            .get("costMultiplier")
            .and_then(Value::as_f64)
            .filter(|m| m.is_finite() && *m > 0.0 && *m <= 100.0)
            .unwrap_or(1.0)
    }

    pub(super) fn resolve_official_preset(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Option<crate::model::model_presets::ResolvedPreset> {
        let vendor_hint = self.preset_vendor(provider_id);
        let upstream = self
            .model_map
            .get(model_id)
            .map(String::as_str)
            .unwrap_or(model_id);
        crate::model::model_presets::lookup_preset_resolved(vendor_hint, upstream)
            .or_else(|| crate::model::model_presets::lookup_preset_resolved(vendor_hint, model_id))
    }

    /// Resolve effective model cost: explicit per-model override in `providers.yml`
    /// takes precedence; otherwise falls back to official vendor preset pricing
    /// scaled by `cost_multiplier`.
    pub(super) fn effective_model_cost(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Option<(crate::model::model_settings::ModelCost, &'static str)> {
        if let Some(cost) = self
            .model_metadata
            .get(model_id)
            .and_then(|m| m.get("cost"))
            .and_then(|c| serde_json::from_value::<crate::model::model_settings::ModelCost>(c.clone()).ok())
        {
            return Some((cost, "custom"));
        }
        let resolved = self.resolve_official_preset(provider_id, model_id)?;
        let mut cost = resolved.preset.cost.clone()?.scaled(self.cost_multiplier());
        if cost.source.is_none() {
            let vendor_name = crate::model::model_presets::vendor_preset(resolved.vendor_id)
                .map(|v| v.name.as_str())
                .unwrap_or(resolved.vendor_id);
            let label = match resolved.match_kind {
                crate::model::model_presets::PresetMatchKind::Exact => {
                    format!("{vendor_name} 官方规格")
                }
                crate::model::model_presets::PresetMatchKind::FamilyInherited => {
                    format!("{vendor_name} 官方同系列 ({})", resolved.matched_model_id)
                }
            };
            cost.source = Some(label);
        }
        Some((cost, resolved.match_kind.as_source_tag()))
    }
}

pub(super) fn built_in_capabilities_for_vendor(
    vendor_hint: Option<&str>,
    model: &str,
) -> ModelCapabilities {
    if let Some(resolved) = crate::model::model_presets::lookup_preset_resolved(vendor_hint, model) {
        let preset = resolved.preset;
        ModelCapabilities {
            tool_calling: None,
            reasoning_efforts: preset.reasoning_efforts.clone(),
            default_effort: preset.default_effort.clone(),
            fast_mode: preset.fast_mode,
            context_window: Some(preset.context_window),
            max_output_tokens: Some(preset.max_output_tokens),
            image_input: Default::default(),
            image_probe: None,
        }
    } else {
        ModelCapabilities::default()
    }
}

pub(super) fn effective_context_window(
    provider: &ProviderConfig,
    provider_id: &str,
    capability: Option<&ModelCapabilities>,
    id: &str,
) -> Option<usize> {
    let declared = provider
        .model_metadata
        .get(id)
        .and_then(|m| m.get("contextWindow"))
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0);
    let from_cap = capability
        .and_then(|cap| cap.context_window)
        .filter(|n| *n > 0);
    declared.or(from_cap).or_else(|| {
        provider
            .resolve_official_preset(provider_id, id)
            .map(|resolved| resolved.preset.context_window)
    })
}

pub(super) fn effective_max_output_tokens(
    provider: &ProviderConfig,
    provider_id: &str,
    capability: Option<&ModelCapabilities>,
    id: &str,
) -> Option<usize> {
    let declared = provider
        .max_output_tokens
        .get(id)
        .copied()
        .filter(|n| *n > 0);
    let from_cap = capability
        .and_then(|cap| cap.max_output_tokens)
        .filter(|n| *n > 0);
    declared.or(from_cap).or_else(|| {
        provider
            .resolve_official_preset(provider_id, id)
            .map(|resolved| resolved.preset.max_output_tokens)
    })
}

pub(crate) fn default_api_type() -> String {
    "openai-completions".to_owned()
}

/// Reasoning levels a DSH model entry declares through `reasoningEfforts`.
/// Keys are folded onto the levels the host accepts (`false`/`off` mean "no
/// reasoning", `minimal` is the same wire level as `low`), unknown keys are
/// dropped, and the canonical order keeps the picker stable whatever the file
/// order. A declared level is therefore always one settings can save.
pub(super) fn declared_reasoning_efforts(metadata: &Value) -> Vec<String> {
    let Some(levels) = metadata.get("reasoningEfforts").and_then(Value::as_object) else {
        return Vec::new();
    };
    crate::model::model_settings::canonical_efforts(&levels.keys().cloned().collect::<Vec<_>>())
}
/// The provider APIs the agent speaks: Chat Completions, Responses as Codex
/// uses it, native Anthropic Messages, and native Google Gemini.
pub(crate) fn agent_api(api_type: &str) -> bool {
    matches!(
        api_type,
        "openai-completions" | "openai-responses" | "anthropic-messages" | "google-gemini"
    )
}

pub(crate) const DEFAULT_BLUEPRINT_ARCHIVIST_MODE: &str = "existing_only";
pub(crate) const DEFAULT_HERMITCRAB_TEACHER_MODE: &str = "ask_when_uncertain";

pub(crate) fn default_blueprint_archivist_mode() -> String {
    DEFAULT_BLUEPRINT_ARCHIVIST_MODE.to_owned()
}

pub(crate) fn effective_blueprint_archivist_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "always" => "always",
        "off" => "off",
        _ => DEFAULT_BLUEPRINT_ARCHIVIST_MODE,
    }
}

pub(crate) fn normalize_blueprint_archivist_mode(raw: Option<&str>) -> anyhow::Result<String> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.is_empty() {
        return Ok(default_blueprint_archivist_mode());
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "existing_only" => Ok("existing_only".to_owned()),
        "always" => Ok("always".to_owned()),
        "off" => Ok("off".to_owned()),
        other => anyhow::bail!(
            "unsupported blueprint_archivist_mode `{other}` (expected existing_only, always, or off)"
        ),
    }
}

pub(crate) fn default_hermitcrab_teacher_mode() -> String {
    DEFAULT_HERMITCRAB_TEACHER_MODE.to_owned()
}

pub(crate) fn effective_hermitcrab_teacher_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => "off",
        _ => DEFAULT_HERMITCRAB_TEACHER_MODE,
    }
}

pub(crate) fn normalize_hermitcrab_teacher_mode(raw: Option<&str>) -> anyhow::Result<String> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.is_empty() {
        return Ok(default_hermitcrab_teacher_mode());
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "ask_when_uncertain" => Ok("ask_when_uncertain".to_owned()),
        "off" => Ok("off".to_owned()),
        other => anyhow::bail!(
            "unsupported hermitcrab_teacher_mode `{other}` (expected ask_when_uncertain or off)"
        ),
    }
}

/// Resolved OpenAI-compatible Teacher LLM route for the HermitCrab memory engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HermitCrabTeacherRoute {
    pub url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub mode: String,
}

static CURRENT_HERMITCRAB_TEACHER: std::sync::LazyLock<
    std::sync::RwLock<Option<HermitCrabTeacherRoute>>,
> = std::sync::LazyLock::new(|| std::sync::RwLock::new(None));

pub(crate) fn current_hermitcrab_teacher_route() -> Option<HermitCrabTeacherRoute> {
    CURRENT_HERMITCRAB_TEACHER
        .read()
        .ok()
        .and_then(|g| g.clone())
}

pub(crate) fn resolve_hermitcrab_teacher_route(
    config: &AiProxyConfig,
) -> Option<HermitCrabTeacherRoute> {
    let mode = effective_hermitcrab_teacher_mode(&config.hermitcrab_teacher_mode);
    if mode == "off" {
        return None;
    }
    let provider_id = config
        .hermitcrab_teacher
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let model_id = config
        .hermitcrab_teacher
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let provider = config.providers.get(provider_id)?;
    let url = provider.url.trim();
    if url.is_empty() {
        return None;
    }
    let resolved_model = provider
        .model_map
        .get(model_id)
        .map(String::as_str)
        .unwrap_or(model_id)
        .trim();
    if resolved_model.is_empty() {
        return None;
    }
    let api_key = (!provider.api_key.trim().is_empty()).then(|| provider.api_key.trim().to_owned());
    Some(HermitCrabTeacherRoute {
        url: url.to_owned(),
        model: resolved_model.to_owned(),
        api_key,
        mode: mode.to_owned(),
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct AiProxyConfig {
    #[serde(default)]
    pub(super) bash_path: Option<std::path::PathBuf>,
    #[serde(default)]
    pub(super) pwsh_path: Option<std::path::PathBuf>,
    #[serde(default)]
    pub(super) default_provider: Option<String>,
    #[serde(default)]
    pub(super) orchestrator_provider: Option<String>,
    #[serde(default)]
    pub(super) orchestrator_model: Option<String>,
    #[serde(default)]
    pub(super) reasoning_effort: Option<String>,
    #[serde(default)]
    pub(super) fast_mode: bool,
    #[serde(default)]
    pub(super) model_capabilities: HashMap<String, HashMap<String, ModelCapabilities>>,
    #[serde(default)]
    pub(super) visual_tool: crate::model::model_settings::ModelSettings,
    #[serde(default)]
    pub(super) image_generation: crate::model::model_settings::ModelSettings,
    /// Task delegates; empty fields inherit the conversation's model.
    #[serde(default)]
    pub(super) delegate_agent: crate::model::model_settings::ModelSettings,
    /// Background blueprint archivist model; empty fields auto-prefer `gpt-6.1-terra` or low-effort fallback.
    #[serde(default)]
    pub(super) blueprint_archivist: crate::model::model_settings::ModelSettings,
    /// Trigger mode for background blueprint archiving: `"existing_only"` (default), `"always"`, or `"off"`.
    #[serde(default = "default_blueprint_archivist_mode")]
    pub(super) blueprint_archivist_mode: String,
    /// Optional Teacher LLM for the HermitCrab memory engine (empty = pure local CPU mode).
    #[serde(default)]
    pub(super) hermitcrab_teacher: crate::model::model_settings::ModelSettings,
    /// Trigger mode for HermitCrab teacher queries: `"ask_when_uncertain"` (default) or `"off"`.
    #[serde(default = "default_hermitcrab_teacher_mode")]
    pub(super) hermitcrab_teacher_mode: String,
    #[serde(default)]
    pub(super) plugin_models: HashMap<String, Vec<crate::model::model_catalog::ModelRef>>,
    #[serde(default)]
    pub(super) plugin_generation: HashMap<String, crate::model::model_settings::PluginGeneration>,
    #[serde(skip)]
    pub(super) external_provider: Option<String>,
    #[serde(default)]
    pub(super) providers: HashMap<String, ProviderConfig>,
    #[serde(default)]
    pub(super) web_search_provider: Option<String>,
    #[serde(flatten)]
    pub(super) extra: HashMap<String, Value>,
}

impl AiProxyConfig {
    /// Look up pricing already saved (e.g. by the agent via `pricing.update`) on
    /// another provider bound to the same official vendor, preferring non-relay
    /// official endpoints first. Ensures newly added relays immediately inherit
    /// official pricing configured anywhere in this workspace.
    pub(super) fn shared_vendor_model_cost(
        &self,
        provider_id: &str,
        vendor_id: &str,
        model_id: &str,
    ) -> Option<(crate::model::model_settings::ModelCost, String)> {
        let target_norm = crate::model::model_presets::normalize_model_id(model_id);
        let mut peers: Vec<(&String, &ProviderConfig, bool)> = self
            .providers
            .iter()
            .filter(|(pid, p)| {
                pid.as_str() != provider_id && p.preset_vendor(pid) == Some(vendor_id)
            })
            .map(|(pid, p)| {
                let is_relay = crate::model::model_presets::is_relay_url(vendor_id, &p.url);
                (pid, p, is_relay)
            })
            .collect();
        peers.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(b.0)));

        for (pid, peer, _) in peers {
            let found_meta = peer.model_metadata.get(model_id).or_else(|| {
                peer.model_metadata.iter().find_map(|(k, v)| {
                    (crate::model::model_presets::normalize_model_id(k) == target_norm)
                        .then_some(v)
                })
            });
            if let Some(cost) = found_meta
                .and_then(|m| m.get("cost"))
                .and_then(|c| {
                    serde_json::from_value::<crate::model::model_settings::ModelCost>(c.clone())
                        .ok()
                })
            {
                return Some((cost, pid.clone()));
            }
        }
        None
    }

    /// Look up capability metadata (reasoning efforts, context window, max output)
    /// already saved on another provider of the same official vendor.
    pub(super) fn shared_vendor_model_capabilities(
        &self,
        exclude_provider_id: &str,
        vendor_id: &str,
        model_id: &str,
    ) -> Option<ModelCapabilities> {
        let target_norm = crate::model::model_presets::normalize_model_id(model_id);
        let mut peers: Vec<(&String, &ProviderConfig, bool)> = self
            .providers
            .iter()
            .filter(|(pid, p)| {
                pid.as_str() != exclude_provider_id && p.preset_vendor(pid) == Some(vendor_id)
            })
            .map(|(pid, p)| {
                let is_relay = crate::model::model_presets::is_relay_url(vendor_id, &p.url);
                (pid, p, is_relay)
            })
            .collect();
        peers.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(b.0)));

        for (pid, peer, _) in peers {
            if let Some(caps_map) = self.model_capabilities.get(pid) {
                let found_cap = caps_map.get(model_id).or_else(|| {
                    caps_map.iter().find_map(|(k, v)| {
                        (crate::model::model_presets::normalize_model_id(k) == target_norm)
                            .then_some(v)
                    })
                });
                if let Some(cap) = found_cap
                    && (!cap.reasoning_efforts.is_empty()
                        || cap.context_window.is_some()
                        || cap.max_output_tokens.is_some())
                {
                    let mut out = cap.clone();
                    out.image_input = Default::default();
                    out.image_probe = None;
                    return Some(out);
                }
            }
            let found_meta = peer.model_metadata.get(model_id).or_else(|| {
                peer.model_metadata.iter().find_map(|(k, v)| {
                    (crate::model::model_presets::normalize_model_id(k) == target_norm)
                        .then_some(v)
                })
            });
            if let Some(meta) = found_meta {
                let cw = meta
                    .get("contextWindow")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n > 0);
                let mt = meta
                    .get("maxTokens")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n > 0);
                let efforts = declared_reasoning_efforts(meta);
                if cw.is_some() || mt.is_some() || !efforts.is_empty() {
                    return Some(ModelCapabilities {
                        reasoning_efforts: efforts,
                        default_effort: meta
                            .get("defaultReasoningEffort")
                            .and_then(Value::as_str)
                            .and_then(crate::model::model_settings::canonical_effort)
                            .map(str::to_owned),
                        context_window: cw,
                        max_output_tokens: mt,
                        ..ModelCapabilities::default()
                    });
                }
            }
        }
        None
    }

    /// Resolve effective model cost with 3-tier priority:
    /// 1. Explicit per-model override on this provider (`custom`).
    /// 2. Official pricing saved by agent/user on another provider of the same vendor (`vendor-shared`).
    /// 3. Compiled-in official vendor presets (`official` / `official-family`).
    pub(super) fn effective_model_cost(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Option<(crate::model::model_settings::ModelCost, &'static str)> {
        let provider = self.providers.get(provider_id)?;
        if let Some(cost) = provider
            .model_metadata
            .get(model_id)
            .and_then(|m| m.get("cost"))
            .and_then(|c| {
                serde_json::from_value::<crate::model::model_settings::ModelCost>(c.clone()).ok()
            })
        {
            return Some((cost, "custom"));
        }
        if let Some(vid) = provider.preset_vendor(provider_id)
            && let Some((shared, _peer_id)) = self.shared_vendor_model_cost(provider_id, vid, model_id)
        {
            let mut cost = shared.scaled(provider.cost_multiplier());
            if cost.source.is_none() {
                let vendor_name = crate::model::model_presets::vendor_preset(vid)
                    .map(|v| v.name.as_str())
                    .unwrap_or(vid);
                cost.source = Some(format!("复用 {vendor_name} 已配置官方单价"));
            }
            return Some((cost, "vendor-shared"));
        }
        provider.effective_model_cost(provider_id, model_id)
    }
}

pub(crate) fn apply_agent_config(
    state: &mut crate::server::agent_service::AgentServiceState,
    config: &AiProxyConfig,
) {
    state.visual_tool_settings = config.visual_tool.clone();
    state.image_generation_settings = config.image_generation.clone();
    state.delegate_agent_settings = config.delegate_agent.clone();
    state.blueprint_archivist_settings = config.blueprint_archivist.clone();
    state.blueprint_archivist_mode =
        effective_blueprint_archivist_mode(&config.blueprint_archivist_mode).to_owned();
    if let Ok(mut guard) = CURRENT_HERMITCRAB_TEACHER.write() {
        *guard = resolve_hermitcrab_teacher_route(config);
    }
    let main_name = config
        .orchestrator_provider
        .as_deref()
        .or(config.default_provider.as_deref())
        .unwrap_or("");
    let main = config
        .providers
        .get(main_name)
        .filter(|provider| agent_api(&provider.api_type));
    state.provider_name = main.map(|_| main_name.to_owned()).unwrap_or_default();
    state.provider_routes = config
        .providers
        .iter()
        .filter(|(_, provider)| agent_api(&provider.api_type))
        .map(|(name, provider)| {
            (
                name.clone(),
                crate::server::agent_service::AgentProviderRoute {
                    responses: provider.api_type == "openai-responses",
                    messages: provider.api_type == "anthropic-messages",
                    gemini: provider.api_type == "google-gemini",
                    messages_capabilities: provider
                        .model_metadata
                        .iter()
                        .filter_map(|(id, metadata)| {
                            let capabilities =
                                crate::model::anthropic_messages::Capabilities::from_metadata(metadata);
                            capabilities.declared().then(|| (id.clone(), capabilities))
                        })
                        .collect(),
                    url: provider.url.clone(),
                    api_key: provider.api_key.clone(),
                    models: provider.model_map.clone(),
                    max_output_tokens: {
                        let mut limits = provider.max_output_tokens.clone();
                        for (id, upstream) in &provider.model_map {
                            let cap = config
                                .model_capabilities
                                .get(name)
                                .and_then(|models| models.get(id));
                            if let Some(tokens) = effective_max_output_tokens(provider, name, cap, id) {
                                limits.entry(upstream.clone()).or_insert(tokens);
                            }
                        }
                        limits
                    },
                    context_windows: {
                        let mut windows: HashMap<String, usize> = provider
                            .model_metadata
                            .iter()
                            .filter_map(|(id, metadata)| {
                                let tokens = metadata["contextWindow"]
                                    .as_u64()
                                    .and_then(|n| usize::try_from(n).ok())?;
                                (tokens > 0).then(|| {
                                    (
                                        provider
                                            .model_map
                                            .get(id)
                                            .cloned()
                                            .unwrap_or_else(|| id.clone()),
                                        tokens,
                                    )
                                })
                            })
                            .collect();
                        for (id, upstream) in &provider.model_map {
                            let cap = config
                                .model_capabilities
                                .get(name)
                                .and_then(|models| models.get(id));
                            if let Some(tokens) = effective_context_window(provider, name, cap, id) {
                                windows.entry(upstream.clone()).or_insert(tokens);
                            }
                        }
                        windows
                    },
                    model_costs: {
                        let mut costs: HashMap<String, crate::model::model_settings::ModelCost> =
                            provider
                                .model_metadata
                                .iter()
                                .filter_map(|(id, metadata)| {
                                    let cost =
                                        serde_json::from_value(metadata.get("cost")?.clone())
                                            .ok()?;
                                    Some((id.clone(), cost))
                                })
                                .collect();
                        for (id, upstream) in &provider.model_map {
                            if !costs.contains_key(id) && !costs.contains_key(upstream) {
                                if let Some((cost, _)) = config.effective_model_cost(name, id) {
                                    costs.insert(id.clone(), cost);
                                }
                            }
                        }
                        costs
                    },
                    long_context_thresholds: {
                        let mut thresholds: HashMap<String, usize> = provider
                            .model_metadata
                            .iter()
                            .filter_map(|(id, metadata)| {
                                let threshold = metadata
                                    .pointer("/cost/longContextThreshold")
                                    .and_then(Value::as_u64)
                                    .and_then(|n| usize::try_from(n).ok())?;
                                (threshold > 0).then(|| {
                                    (
                                        provider
                                            .model_map
                                            .get(id)
                                            .cloned()
                                            .unwrap_or_else(|| id.clone()),
                                        threshold,
                                    )
                                })
                            })
                            .collect();
                        for (id, upstream) in &provider.model_map {
                            if let Some(threshold) = provider
                                .resolve_official_preset(name, id)
                                .and_then(|resolved| resolved.preset.long_context_threshold)
                            {
                                thresholds.entry(upstream.clone()).or_insert(threshold);
                            }
                        }
                        thresholds
                    },
                },
            )
        })
        .collect();
    state.provider_url = main.map(|p| p.url.clone()).unwrap_or_default();
    state.api_key = main.map(|p| p.api_key.clone()).unwrap_or_default();
    state.model_map = main.map(|p| p.model_map.clone()).unwrap_or_default();
    state.reasoning_effort = config.reasoning_effort.clone();
    state.fast_mode = config.fast_mode;
    state.default_model = config
        .orchestrator_model
        .clone()
        .or_else(|| main.and_then(|p| p.model_map.values().next().cloned()))
        .unwrap_or_default();
    state.visual.capabilities = config
        .model_capabilities
        .iter()
        .map(|(provider, models)| {
            (
                provider.clone(),
                models
                    .iter()
                    .flat_map(|(model, cap)| {
                        let mapped = config
                            .providers
                            .get(provider)
                            .and_then(|p| p.model_map.get(model))
                            .cloned()
                            .unwrap_or_else(|| model.clone());
                        [(model.clone(), cap.image_input), (mapped, cap.image_input)]
                    })
                    .collect(),
            )
        })
        .collect();
}

/// The app's own configuration directory: `GROW_CONFIG_DIR`, else `grow`
/// under the platform's configuration directory (`%APPDATA%` on Windows,
/// `$XDG_CONFIG_HOME` or `~/.config` elsewhere).
pub(crate) fn config_dir() -> std::path::PathBuf {
    config_dir_from(|name| std::env::var_os(name), cfg!(windows))
}

pub(super) fn config_dir_from(var: impl Fn(&str) -> Option<std::ffi::OsString>, windows: bool) -> std::path::PathBuf {
    let set = |name: &str| var(name).filter(|value| !value.is_empty()).map(std::path::PathBuf::from);
    if let Some(dir) = set("GROW_CONFIG_DIR") {
        return dir;
    }
    let base = if windows {
        set("APPDATA").or_else(|| set("USERPROFILE").map(|home| home.join("AppData").join("Roaming")))
    } else {
        set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|home| home.join(".config")))
    };
    base.unwrap_or_else(|| std::path::PathBuf::from(".config")).join("grow")
}

/// Model providers: `providers.yml` in the configuration directory. Its
/// generation settings, skill packages and credentials sit beside it.
pub(crate) fn config_path() -> std::path::PathBuf {
    config_dir().join("providers.yml")
}

pub(super) fn credentials_path(config_path: &Path) -> std::path::PathBuf {
    config_path.with_file_name("credentials.yaml")
}

/// Copy a configuration made by DSH (`~/.dsh`, or `DSH_HOME`) into the app's
/// own directory, once, when the app has none yet. The DSH files are left
/// untouched and are never read again afterwards.
pub(crate) fn import_dsh_config(target: &Path) -> anyhow::Result<Option<std::path::PathBuf>> {
    match dsh_home() {
        Some(home) => import_dsh_config_from(target, &home),
        None => Ok(None),
    }
}

pub(super) fn dsh_home() -> Option<std::path::PathBuf> {
    std::env::var_os("DSH_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|home| std::path::PathBuf::from(home).join(".dsh")))
}

/// Files that hold API keys and other secrets: the app's own and the DSH ones
/// it imports from. Source-file tools never open them; the host reads them
/// itself, so a model never needs their contents.
pub(crate) fn secret_files() -> Vec<std::path::PathBuf> {
    let config = config_dir();
    let mut files = vec![
        credentials_path(&config_path()),
        config.join(".env"),
        config.join("local_api_token"),
    ];
    if let Some(home) = dsh_home() {
        files.extend([home.join(".credentials.yaml"), home.join(".env")]);
    }
    files
}

pub(super) fn import_dsh_config_from(target: &Path, home: &Path) -> anyhow::Result<Option<std::path::PathBuf>> {
    let providers = target.join("providers.yml");
    let profile = home.join("profiles").join("web");
    let source = profile.join("cordis.patch.yml");
    if providers.exists() || !source.is_file() {
        return Ok(None);
    }
    std::fs::create_dir_all(target)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o700))?;
    }
    let files = [
        (profile.join("agent-generation.yml"), "agent-generation.yml"),
        (profile.join("skill-packages.json"), "skill-packages.json"),
        (home.join(".credentials.yaml"), "credentials.yaml"),
        (home.join(".env"), ".env"),
        // Copied last: its presence marks a complete import.
        (source, "providers.yml"),
    ];
    for (from, name) in files {
        let to = target.join(name);
        if !from.is_file() || to.exists() {
            continue;
        }
        let temporary = target.join(format!(".{name}.import.tmp"));
        std::fs::copy(&from, &temporary)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&temporary, &to)?;
    }
    Ok(Some(home.to_path_buf()))
}

pub(super) fn generation_settings_path(config_path: &Path) -> std::path::PathBuf {
    config_path.with_file_name("agent-generation.yml")
}

pub(super) fn read_yaml(path: &Path, fallback: Value) -> anyhow::Result<Value> {
    match std::fs::read_to_string(path) {
        Ok(raw) => Ok(serde_yaml::from_str(&raw)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(fallback),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn write_yaml_atomic(path: &Path, value: &Value) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("configuration path has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let suffix = format!(
        "{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    );
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        suffix
    ));
    let result = (|| -> anyhow::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(serde_yaml::to_string(value)?.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

pub(super) fn plugin_config<'a>(patch: &'a Value, id: &str) -> Option<&'a Value> {
    patch
        .as_array()?
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))?
        .get("config")
}

pub(super) fn set_plugin_config(patch: &mut Value, id: &str, config: Value) -> anyhow::Result<()> {
    let entries = patch
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("DSH profile patch must be a YAML sequence"))?;
    if let Some(entry) = entries
        .iter_mut()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
    {
        entry
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("DSH plugin entry is not a mapping"))?
            .insert("config".into(), config);
    } else {
        entries.push(json!({"id":id,"config":config}));
    }
    Ok(())
}

pub(super) fn dotenv_value(path: &Path, reference: &str) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    for line in raw.lines() {
        let line = line.trim().strip_prefix("export ").unwrap_or(line.trim());
        if line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != reference {
            continue;
        }
        let value = value.trim();
        let value = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

pub(super) fn credential_value(credentials: &Value, config_path: &Path, reference: &str) -> String {
    std::env::var(reference)
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            credentials
                .pointer(&format!("/refs/{reference}"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|dir| dotenv_value(&dir.join(".env"), reference))
        })
        .or_else(|| {
            dotenv_value(
                &credentials_path(config_path).with_file_name(".env"),
                reference,
            )
        })
        .unwrap_or_default()
}

pub(crate) fn load_config(config_path: &Path) -> anyhow::Result<AiProxyConfig> {
    let patch = read_yaml(config_path, json!([]))?;
    anyhow::ensure!(
        patch.is_array(),
        "DSH profile patch must be a YAML sequence"
    );
    let credentials = read_yaml(
        &credentials_path(config_path),
        json!({"version":1,"refs":{},"records":{}}),
    )?;
    let mut config = AiProxyConfig::default();
    if let Some(providers) = plugin_config(&patch, "llm-pi-ai")
        .and_then(|v| v.get("providers"))
        .and_then(Value::as_object)
    {
        for (id, entry) in providers {
            let Some(url) = entry.get("baseURL").and_then(Value::as_str) else {
                continue;
            };
            let Some(models) = entry.get("models").and_then(Value::as_array) else {
                continue;
            };
            let model_map = models
                .iter()
                .filter_map(|v| {
                    v.get("id")
                        .and_then(Value::as_str)
                        .map(|id| (id.to_owned(), id.to_owned()))
                })
                .collect();
            let max_output_tokens = models
                .iter()
                .filter_map(|v| {
                    Some((
                        v.get("id")?.as_str()?.to_owned(),
                        usize::try_from(v.get("maxTokens")?.as_u64()?).ok()?,
                    ))
                })
                .filter(|(_, n)| *n > 0)
                .collect();
            let reference = entry
                .get("apiKeyEnv")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let api_key = reference
                .as_deref()
                .map(|r| credential_value(&credentials, config_path, r))
                .unwrap_or_default();
            config.providers.insert(
                id.clone(),
                ProviderConfig {
                    url: url.to_owned(),
                    api_key,
                    api_key_ref: reference,
                    model_map,
                    api_type: entry
                        .get("api")
                        .and_then(Value::as_str)
                        .unwrap_or("openai-completions")
                        .to_owned(),
                    max_output_tokens,
                    model_metadata: models
                        .iter()
                        .filter_map(|m| Some((m["id"].as_str()?.to_owned(), m.clone())))
                        .collect(),
                    extra: [
                        "displayName",
                        "prefixSystemMessages",
                        "contextRequestOptions",
                        "presetVendor",
                        "costMultiplier",
                    ]
                    .into_iter()
                    .filter_map(|key| Some((key.to_owned(), entry.get(key)?.clone())))
                    .collect(),
                },
            );
        }
    }
    if let Some(main) = plugin_config(&patch, "agent-default-model") {
        config.orchestrator_provider = main
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_owned);
        config.orchestrator_model = main.get("model").and_then(Value::as_str).map(str::to_owned);
        config.default_provider = config.orchestrator_provider.clone();
    }
    let generation = read_yaml(&generation_settings_path(config_path), json!({}))?;
    config.web_search_provider = generation["web_search_provider"].as_str()
        .filter(|id| !id.trim().is_empty()).map(str::to_owned);
    let shell = crate::tools::shell_environment::read_settings(config_path)?;
    config.bash_path = shell.bash_path;
    config.pwsh_path = shell.pwsh_path;
    for (id, provider) in &mut config.providers {
        if let Some(prefix) =
            generation["provider_compatibility"][id]["prefix_system_messages"].as_bool()
        {
            provider
                .extra
                .insert("prefixSystemMessages".into(), json!(prefix));
        }
    }
    config.reasoning_effort = generation
        .get("reasoning_effort")
        .and_then(Value::as_str)
        .map(str::to_owned);
    config.fast_mode = generation
        .get("fast_mode")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    config.visual_tool =
        serde_json::from_value(generation.get("visual_tool").cloned().unwrap_or(json!({})))?;
    config.image_generation = serde_json::from_value(
        generation.get("image_generation").cloned().unwrap_or(json!({})),
    )?;
    config.delegate_agent = serde_json::from_value(
        generation
            .get("delegate_agent")
            .cloned()
            .unwrap_or(json!({})),
    )?;
    config.blueprint_archivist = serde_json::from_value(
        generation
            .get("blueprint_archivist")
            .cloned()
            .unwrap_or(json!({})),
    )?;
    config.blueprint_archivist_mode = normalize_blueprint_archivist_mode(
        generation
            .get("blueprint_archivist_mode")
            .and_then(Value::as_str),
    )?;
    config.hermitcrab_teacher = serde_json::from_value(
        generation
            .get("hermitcrab_teacher")
            .cloned()
            .unwrap_or(json!({})),
    )?;
    config.hermitcrab_teacher_mode = normalize_hermitcrab_teacher_mode(
        generation
            .get("hermitcrab_teacher_mode")
            .and_then(Value::as_str),
    )?;
    config.visual_tool.normalize()?;
    config.image_generation.normalize()?;
    config.delegate_agent.normalize()?;
    config.blueprint_archivist.normalize()?;
    config.hermitcrab_teacher.normalize()?;
    config.plugin_models = serde_json::from_value(
        generation
            .get("plugin_models")
            .cloned()
            .unwrap_or(json!({})),
    )?;
    config.plugin_generation = serde_json::from_value(
        generation
            .get("plugin_generation")
            .cloned()
            .unwrap_or(json!({})),
    )?;
    for policy in config.plugin_generation.values_mut() {
        policy.normalize()?;
    }
    config.model_capabilities = generation
        .get("model_capabilities")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    for (provider_id, provider) in &config.providers {
        let vendor_hint = provider.preset_vendor(provider_id);
        let models = config
            .model_capabilities
            .entry(provider_id.clone())
            .or_default();
        for model_id in provider.model_map.keys() {
            if !models.contains_key(model_id) {
                let builtin = built_in_capabilities_for_vendor(vendor_hint, model_id);
                models.insert(
                    model_id.clone(),
                    ModelCapabilities {
                        reasoning_efforts: Vec::new(),
                        ..builtin
                    },
                );
            }
        }
        for (model, capability) in models {
            // Precedence: explicit generation settings > explicit model entry
            // `reasoningEfforts` > built-in official vendor presets.
            if capability.reasoning_efforts.is_empty() {
                if let Some(metadata) = provider.model_metadata.get(model) {
                    capability.reasoning_efforts = declared_reasoning_efforts(metadata);
                }
                if capability.reasoning_efforts.is_empty() {
                    let builtin = built_in_capabilities_for_vendor(vendor_hint, model);
                    if !builtin.reasoning_efforts.is_empty() {
                        capability.reasoning_efforts = builtin.reasoning_efforts;
                        if capability.default_effort.is_none() {
                            capability.default_effort = builtin.default_effort;
                        }
                        if !capability.fast_mode {
                            capability.fast_mode = builtin.fast_mode;
                        }
                    }
                }
            }
            if capability.default_effort.is_none() {
                if let Some(metadata) = provider.model_metadata.get(model) {
                    capability.default_effort = metadata
                        .get("defaultReasoningEffort")
                        .and_then(Value::as_str)
                        .and_then(crate::model::model_settings::canonical_effort)
                        .filter(|level| capability.reasoning_efforts.iter().any(|own| own == level))
                        .map(str::to_owned);
                }
            }
            capability.context_window =
                effective_context_window(provider, provider_id, Some(capability), model);
            capability.max_output_tokens =
                effective_max_output_tokens(provider, provider_id, Some(capability), model);
            // A level written by hand in the generation settings is folded onto
            // one the host can save, so the settings screen never offers a level
            // its own save would reject.
            capability.reasoning_efforts =
                crate::model::model_settings::canonical_efforts(&capability.reasoning_efforts);
            // A default that folding removed falls back to "model default".
            if capability.default_effort.as_deref().is_some_and(|default| {
                !capability
                    .reasoning_efforts
                    .iter()
                    .any(|own| own == default)
            }) {
                capability.default_effort = None;
            }
            if capability.image_probe.as_ref().is_some_and(|probe| {
                provider.api_type != "openai-completions"
                    || probe["route_fingerprint"]
                        != crate::media::visual_probe::route_fingerprint(&provider.url, model)
            }) {
                capability.image_input = crate::media::visual_artifacts::ImageCapability::Unknown;
            }
            if capability.image_input == crate::media::visual_artifacts::ImageCapability::Supported
                && (provider.api_type != "openai-completions"
                    || !super::settings_api::verified_image_support(capability, &provider.url, model))
            {
                capability.image_input = crate::media::visual_artifacts::ImageCapability::Unknown;
            }
        }
    }
    super::bundled_provider::inject_into_config(&mut config);
    Ok(config)
}

pub(super) fn disk_revision(config_path: &Path) -> anyhow::Result<String> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for path in [
        config_path.to_path_buf(),
        credentials_path(config_path),
        generation_settings_path(config_path),
    ] {
        match std::fs::read(path) {
            Ok(bytes) => bytes.hash(&mut hasher),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0u8.hash(&mut hasher),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(format!("{:016x}", hasher.finish()))
}

pub(super) fn web_provider_route(config: &AiProxyConfig) -> anyhow::Result<(&str, &ProviderConfig)> {
    let id = config.web_search_provider.as_deref()
        .context("WEB_NOT_CONFIGURED: choose a DeepSeek credential in Settings (设置) > 专用模型 > 联网搜索 > 搜索凭据")?;
    let provider = config.providers.get(id)
        .context("WEB_NOT_CONFIGURED: the selected web search provider no longer exists")?;
    let url = reqwest::Url::parse(&provider.url)?;
    anyhow::ensure!(url.scheme() == "https" && url.host_str() == Some("api.deepseek.com")
        && url.port_or_known_default() == Some(443) && url.username().is_empty() && url.password().is_none(),
        "WEB_PROVIDER_UNSUPPORTED: web search currently requires an official DeepSeek provider");
    Ok((id, provider))
}

pub(super) fn web_provider(config: &AiProxyConfig) -> anyhow::Result<(&str, &ProviderConfig)> {
    let (id, provider) = web_provider_route(config)?;
    anyhow::ensure!(!provider.api_key.is_empty(), "WEB_NOT_CONFIGURED: add an API key to the selected DeepSeek provider");
    Ok((id, provider))
}

/// Resolve credentials inside the host. No key is accepted in tool arguments or results.
pub(crate) fn web_search_credentials(config_path: &Path) -> anyhow::Result<(String, String)> {
    let config = load_config(config_path)
        .map_err(|_| anyhow::anyhow!("WEB_CONFIGURATION_ERROR: cannot load the saved provider settings"))?;
    let (id, provider) = web_provider(&config)?;
    Ok((id.to_owned(), provider.api_key.clone()))
}

pub(super) fn settings_view(config: &AiProxyConfig, revision: String) -> Value {
    let mut providers: Vec<_> = config
        .providers
        .iter()
        .filter(|(id, provider)| !super::bundled_provider::is_bundled_provider(id, provider))
        .map(|(id, provider)| {
            let preset_vendor = provider.preset_vendor(id);
            let official_base_url = preset_vendor
                .and_then(crate::model::model_presets::vendor_preset)
                .map(|v| v.default_base_url.as_str());
            let is_relay = preset_vendor
                .is_some_and(|vid| crate::model::model_presets::is_relay_url(vid, &provider.url));
            let cost_multiplier = provider.cost_multiplier();
            let mut model_costs = serde_json::Map::new();
            let mut model_spec_sources = serde_json::Map::new();
            for model_id in provider.model_map.keys() {
                if let Some((cost, source_tag)) = config.effective_model_cost(id, model_id) {
                    if let Ok(val) = serde_json::to_value(cost) {
                        model_costs.insert(model_id.clone(), val);
                    }
                    model_spec_sources.insert(model_id.clone(), json!(source_tag));
                } else if let Some(resolved) = provider.resolve_official_preset(id, model_id) {
                    model_spec_sources.insert(
                        model_id.clone(),
                        json!(resolved.match_kind.as_source_tag()),
                    );
                }
            }
            json!({
                "id": id, "url": provider.url, "api_type": provider.api_type,
                "prefix_system_messages":provider.extra.get("prefixSystemMessages").and_then(Value::as_bool).unwrap_or(false),
                "display_name": provider.extra.get("displayName").and_then(Value::as_str),
                "preset_vendor": preset_vendor,
                "explicit_preset_vendor": provider.explicit_preset_vendor(),
                "official_base_url": official_base_url,
                "is_relay": is_relay,
                "cost_multiplier": cost_multiplier,
                "api_key_env": provider.api_key_ref,
                "models": provider.model_map.keys().collect::<Vec<_>>(), "has_api_key": !provider.api_key.is_empty(),
                "model_capabilities": config.model_capabilities.get(id).cloned().unwrap_or_default(),
                "model_costs": Value::Object(model_costs),
                "model_spec_sources": Value::Object(model_spec_sources),
            })
        })
        .collect();
    providers.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    json!({
        "revision": revision,
        "bash_path": config.bash_path,
        "pwsh_path": config.pwsh_path,
        "shell_environment": crate::tools::shell_environment::cached_description(if cfg!(windows) { config.pwsh_path.as_deref() } else { config.bash_path.as_deref() }),
        "providers": providers,
        "bundled_provider": super::bundled_provider::public_summary(),
        "orchestrator_provider": config.orchestrator_provider,
        "orchestrator_model": config.orchestrator_model,
        "reasoning_effort": config.reasoning_effort,
        "fast_mode": config.fast_mode,
                "visual_tool":config.visual_tool,"image_generation":config.image_generation,"delegate_agent":config.delegate_agent,
        "blueprint_archivist":config.blueprint_archivist,"blueprint_archivist_mode":effective_blueprint_archivist_mode(&config.blueprint_archivist_mode),
        "hermitcrab_teacher":config.hermitcrab_teacher,"hermitcrab_teacher_mode":effective_hermitcrab_teacher_mode(&config.hermitcrab_teacher_mode),
        "plugin_models":config.plugin_models,"plugin_generation":config.plugin_generation,
        "web_search_provider":config.web_search_provider,
        "model_presets": crate::model::model_presets::presets_view(),
    })
}

pub(super) fn pricing_write_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ModelReferenceUpdate {
    pub model_id: String,
    /// `Some(Some(cost))` writes/replaces `cost`; `Some(None)` removes `cost`; `None` preserves existing `cost`.
    pub cost: Option<Option<crate::model::model_settings::ModelCost>>,
    /// `Some(levels)` replaces `reasoningEfforts` (canonicalized; empty clears it); `None` preserves existing levels.
    pub reasoning_efforts: Option<Vec<String>>,
    /// `Some(Some(effort))` sets `defaultReasoningEffort`; `Some(None)` clears it; `None` preserves existing default.
    pub default_effort: Option<Option<String>>,
    /// `Some(tokens)` sets `contextWindow`; `None` preserves existing value.
    pub context_window: Option<usize>,
    /// `Some(tokens)` sets `maxTokens`; `None` preserves existing value.
    pub max_output_tokens: Option<usize>,
}

/// Sanitized read-only inventory of configured providers, models, saved pricing metadata,
/// and effective capabilities (reasoning efforts, context window, max output tokens).
/// Never exposes API keys or credential references.
pub(crate) fn list_provider_pricing(
    config_path: &Path,
    provider_filter: Option<&str>,
) -> anyhow::Result<Value> {
    let config = load_config(config_path)?;
    let filter = provider_filter.map(str::trim).filter(|s| !s.is_empty());
    let mut providers = Vec::new();
    for (id, provider) in &config.providers {
        if let Some(f) = filter
            && !id.eq_ignore_ascii_case(f)
            && !provider
                .extra
                .get("displayName")
                .and_then(Value::as_str)
                .is_some_and(|dn| dn.eq_ignore_ascii_case(f))
        {
            continue;
        }
        let vendor_hint = provider.preset_vendor(id);
        let is_relay = vendor_hint
            .is_some_and(|vid| crate::model::model_presets::is_relay_url(vid, &provider.url));
        let mut model_ids: Vec<&String> = provider.model_map.keys().collect();
        model_ids.sort();
        let mut configured_count = 0usize;
        let models: Vec<Value> = model_ids
            .into_iter()
            .map(|mid| {
                let effective_cost = config.effective_model_cost(id, mid);
                let spec_source = effective_cost
                    .as_ref()
                    .map(|(_, tag)| *tag)
                    .or_else(|| {
                        provider
                            .resolve_official_preset(id, mid)
                            .map(|r| r.match_kind.as_source_tag())
                    });
                let cost = effective_cost
                    .and_then(|(c, _)| serde_json::to_value(c).ok());
                if cost.is_some() {
                    configured_count += 1;
                }
                let cap = config
                    .model_capabilities
                    .get(id)
                    .and_then(|m| m.get(mid))
                    .cloned()
                    .unwrap_or_else(|| built_in_capabilities_for_vendor(vendor_hint, mid));
                let context_window = effective_context_window(provider, id, Some(&cap), mid);
                let max_output_tokens = effective_max_output_tokens(provider, id, Some(&cap), mid);
                json!({
                    "id": mid,
                    "configured": cost.is_some(),
                    "spec_source": spec_source,
                    "cost": cost,
                    "reasoning_efforts": cap.reasoning_efforts,
                    "default_effort": cap.default_effort,
                    "context_window": context_window,
                    "max_output_tokens": max_output_tokens,
                })
            })
            .collect();
        providers.push(json!({
            "id": id,
            "display_name": provider.extra.get("displayName").and_then(Value::as_str).unwrap_or(id),
            "preset_vendor": vendor_hint,
            "is_relay": is_relay,
            "cost_multiplier": provider.cost_multiplier(),
            "url": provider.url,
            "api_type": provider.api_type,
            "configured_count": configured_count,
            "total_models": models.len(),
            "models": models,
        }));
    }
    providers.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(json!({
        "orchestrator_provider": config.orchestrator_provider,
        "orchestrator_model": config.orchestrator_model,
        "providers": providers,
    }))
}

/// Atomically persist validated per-model `cost` and capability metadata (`reasoningEfforts`,
/// `defaultReasoningEffort`, `contextWindow`, `maxTokens`) onto an existing provider in
/// `config_path`, syncing any explicit overrides in `agent-generation.yml` and returning the
/// reloaded `AiProxyConfig` (for immediate hot-reload) plus a structured summary.
pub(crate) fn update_provider_pricing(
    config_path: &Path,
    provider_id: &str,
    updates: &[ModelReferenceUpdate],
) -> anyhow::Result<(AiProxyConfig, Value)> {
    let _guard = pricing_write_lock()
        .lock()
        .map_err(|_| anyhow::anyhow!("pricing write lock poisoned"))?;
    let mut patch = read_yaml(config_path, json!([]))?;
    anyhow::ensure!(
        patch.is_array(),
        "provider settings file must be a YAML sequence"
    );
    let mut llm_cfg = plugin_config(&patch, "llm-pi-ai")
        .cloned()
        .unwrap_or_else(|| json!({"providers": {}}));
    let providers_map = llm_cfg
        .get_mut("providers")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow::anyhow!("no providers configured in settings yet"))?;

    let matched_provider_id = if providers_map.contains_key(provider_id) {
        provider_id.to_owned()
    } else {
        providers_map
            .iter()
            .find(|(k, v)| {
                k.eq_ignore_ascii_case(provider_id)
                    || v.get("displayName")
                        .and_then(Value::as_str)
                        .is_some_and(|dn| dn.eq_ignore_ascii_case(provider_id))
            })
            .map(|(k, _)| k.clone())
            .ok_or_else(|| {
                let mut valid: Vec<&str> = providers_map.keys().map(String::as_str).collect();
                valid.sort();
                anyhow::anyhow!(
                    "provider '{}' not found; configured providers: [{}]",
                    provider_id,
                    valid.join(", ")
                )
            })?
    };

    let provider_entry = providers_map
        .get_mut(&matched_provider_id)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow::anyhow!("provider '{}' entry is not an object", matched_provider_id))?;
    let models_arr = provider_entry
        .get_mut("models")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "provider '{}' has no registered models; add models in Settings first",
                matched_provider_id
            )
        })?;

    let generation_path = generation_settings_path(config_path);
    let mut generation = read_yaml(&generation_path, json!({}))?;
    let mut generation_dirty = false;

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let mut updated_models = Vec::new();
    let mut removed_models = Vec::new();

    for update in updates {
        let model_id = update.model_id.trim();
        anyhow::ensure!(!model_id.is_empty(), "model_id must not be empty");
        let target_idx = models_arr
            .iter()
            .position(|m| m.get("id").and_then(Value::as_str) == Some(model_id))
            .or_else(|| {
                models_arr.iter().position(|m| {
                    m.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.eq_ignore_ascii_case(model_id))
                })
            });
        let Some(entry) = target_idx.and_then(|i| models_arr[i].as_object_mut()) else {
            let valid: Vec<&str> = models_arr
                .iter()
                .filter_map(|m| m.get("id").and_then(Value::as_str))
                .collect();
            anyhow::bail!(
                "model '{}' is not registered on provider '{}'; registered models: [{}]",
                model_id,
                matched_provider_id,
                valid.join(", ")
            );
        };
        let canonical_id = entry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or(model_id)
            .to_owned();

        let mut summary_item = serde_json::Map::new();
        summary_item.insert("model_id".into(), json!(canonical_id));
        let mut modified = false;

        if let Some(cost_opt) = &update.cost {
            if let Some(mut cost) = cost_opt.clone() {
                cost.validate()?;
                if cost
                    .updated_at
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
                {
                    cost.updated_at = Some(today.clone());
                }
                if let Some(src) = cost.source.as_mut() {
                    *src = src.trim().to_owned();
                    if src.is_empty() {
                        cost.source = None;
                    }
                }
                let cost_val = serde_json::to_value(&cost)?;
                entry.insert("cost".into(), cost_val.clone());
                summary_item.insert("cost".into(), cost_val);
                modified = true;
            } else {
                entry.remove("cost");
                removed_models.push(canonical_id.clone());
            }
        }

        if let Some(raw_efforts) = &update.reasoning_efforts {
            let canonical = crate::model::model_settings::canonical_efforts(raw_efforts);
            if canonical.is_empty() {
                entry.remove("reasoningEfforts");
                entry.remove("defaultReasoningEffort");
            } else {
                let mut map = serde_json::Map::new();
                for level in &canonical {
                    map.insert(level.clone(), Value::String(level.clone()));
                }
                entry.insert("reasoningEfforts".into(), Value::Object(map));
                // Drop stale defaultReasoningEffort if no longer in the new set.
                if let Some(existing_default) = entry
                    .get("defaultReasoningEffort")
                    .and_then(Value::as_str)
                    .and_then(crate::model::model_settings::canonical_effort)
                    && !canonical.iter().any(|l| l == existing_default)
                {
                    entry.remove("defaultReasoningEffort");
                }
            }
            summary_item.insert("reasoning_efforts".into(), json!(canonical));
            modified = true;

            // Keep agent-generation.yml in sync if an explicit model_capabilities entry exists
            // so stale overrides never shadow the newly persisted reasoning efforts.
            if let Some(cap_obj) = generation
                .get_mut("model_capabilities")
                .and_then(Value::as_object_mut)
                .and_then(|providers| providers.get_mut(&matched_provider_id))
                .and_then(Value::as_object_mut)
                .and_then(|models| models.get_mut(&canonical_id))
                .and_then(Value::as_object_mut)
            {
                cap_obj.insert("reasoning_efforts".into(), json!(canonical));
                if let Some(existing_default) = cap_obj
                    .get("default_effort")
                    .and_then(Value::as_str)
                    .and_then(crate::model::model_settings::canonical_effort)
                    && !canonical.iter().any(|l| l == existing_default)
                {
                    cap_obj.insert("default_effort".into(), Value::Null);
                }
                generation_dirty = true;
            }
        }

        if let Some(default_opt) = &update.default_effort {
            match default_opt {
                Some(raw_default) => {
                    let level = crate::model::model_settings::canonical_effort(raw_default)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "invalid default_effort '{}' for model '{}' (expected one of: {})",
                                raw_default,
                                canonical_id,
                                crate::model::model_settings::REASONING_EFFORTS.join(", ")
                            )
                        })?;
                    let declared = declared_reasoning_efforts(&Value::Object(entry.clone()));
                    if !declared.is_empty() && !declared.iter().any(|l| l == level) {
                        anyhow::bail!(
                            "default_effort '{}' is not in reasoning_efforts [{}] for model '{}'",
                            level,
                            declared.join(", "),
                            canonical_id
                        );
                    }
                    entry.insert("defaultReasoningEffort".into(), Value::String(level.to_owned()));
                    summary_item.insert("default_effort".into(), json!(level));
                    if let Some(cap_obj) = generation
                        .get_mut("model_capabilities")
                        .and_then(Value::as_object_mut)
                        .and_then(|providers| providers.get_mut(&matched_provider_id))
                        .and_then(Value::as_object_mut)
                        .and_then(|models| models.get_mut(&canonical_id))
                        .and_then(Value::as_object_mut)
                    {
                        cap_obj.insert("default_effort".into(), json!(level));
                        generation_dirty = true;
                    }
                    modified = true;
                }
                None => {
                    entry.remove("defaultReasoningEffort");
                    summary_item.insert("default_effort".into(), Value::Null);
                    if let Some(cap_obj) = generation
                        .get_mut("model_capabilities")
                        .and_then(Value::as_object_mut)
                        .and_then(|providers| providers.get_mut(&matched_provider_id))
                        .and_then(Value::as_object_mut)
                        .and_then(|models| models.get_mut(&canonical_id))
                        .and_then(Value::as_object_mut)
                    {
                        cap_obj.insert("default_effort".into(), Value::Null);
                        generation_dirty = true;
                    }
                    modified = true;
                }
            }
        }

        if let Some(cw) = update.context_window {
            anyhow::ensure!(
                (1..=crate::model::model_settings::MAX_CONTEXT_WINDOW).contains(&cw),
                "context_window ({cw}) for model '{canonical_id}' must be in 1..={}",
                crate::model::model_settings::MAX_CONTEXT_WINDOW
            );
            entry.insert("contextWindow".into(), json!(cw));
            summary_item.insert("context_window".into(), json!(cw));
            if let Some(cap_obj) = generation
                .get_mut("model_capabilities")
                .and_then(Value::as_object_mut)
                .and_then(|providers| providers.get_mut(&matched_provider_id))
                .and_then(Value::as_object_mut)
                .and_then(|models| models.get_mut(&canonical_id))
                .and_then(Value::as_object_mut)
            {
                cap_obj.insert("context_window".into(), json!(cw));
                generation_dirty = true;
            }
            modified = true;
        }

        if let Some(mt) = update.max_output_tokens {
            anyhow::ensure!(
                (1..=crate::model::model_settings::MAX_CONTEXT_WINDOW).contains(&mt),
                "max_output_tokens ({mt}) for model '{canonical_id}' must be in 1..={}",
                crate::model::model_settings::MAX_CONTEXT_WINDOW
            );
            entry.insert("maxTokens".into(), json!(mt));
            summary_item.insert("max_output_tokens".into(), json!(mt));
            if let Some(cap_obj) = generation
                .get_mut("model_capabilities")
                .and_then(Value::as_object_mut)
                .and_then(|providers| providers.get_mut(&matched_provider_id))
                .and_then(Value::as_object_mut)
                .and_then(|models| models.get_mut(&canonical_id))
                .and_then(Value::as_object_mut)
            {
                cap_obj.insert("max_output_tokens".into(), json!(mt));
                generation_dirty = true;
            }
            modified = true;
        }

        if modified {
            updated_models.push(Value::Object(summary_item));
        }
    }

    set_plugin_config(&mut patch, "llm-pi-ai", llm_cfg)?;
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_yaml_atomic(config_path, &patch)?;
    if generation_dirty {
        write_yaml_atomic(&generation_path, &generation)?;
    }
    let reloaded = load_config(config_path)?;
    let summary = json!({
        "ok": true,
        "provider": matched_provider_id,
        "updated": updated_models,
        "removed": removed_models,
        "applied_immediately": true,
    });
    Ok((reloaded, summary))
}

/// Explicit projection: never expose URLs, credentials or raw probe responses.
pub(crate) fn catalog_view(config: &AiProxyConfig) -> Value {
    catalog_with_external(config, external_models::registry().catalog_only())
}

pub(super) fn catalog_with_external(
    config: &AiProxyConfig,
    external: Option<&external_models::ExternalModelProvider>,
) -> Value {
    let Some(provider) = external else { return scoped_catalog_view(config) };
    let id = provider.id("");
    if config.providers.contains_key(&id) {
        return scoped_catalog_view(config);
    }
    let mut catalog = config.clone();
    catalog.insert_external(id.clone(), provider);
    let mut view = scoped_catalog_view(&catalog);
    // This entry is informational only; it is not a route for the host or plugins.
    if let Some(models) = view["models"].as_array_mut() {
        for model in models.iter_mut().filter(|model| model["provider"] == id) {
            model["available_for_agent"] = json!(false);
        }
    }
    view
}

pub(crate) fn scoped_catalog_view(config: &AiProxyConfig) -> Value {
    let mut models = Vec::new();
    for (provider, route) in &config.providers {
        for id in route.model_map.keys() {
            let cap = config
                .model_capabilities
                .get(provider)
                .and_then(|m| m.get(id))
                .cloned()
                .unwrap_or_else(|| {
                    built_in_capabilities_for_vendor(route.preset_vendor(provider), id)
                });
            let metadata = route.model_metadata.get(id);
            let probe = cap.image_probe.as_ref().filter(|p| {
                route.api_type == "openai-completions"
                    && p["route_fingerprint"]
                        == crate::media::visual_probe::route_fingerprint(&route.url, id)
            });
            models.push(json!({
                "provider":provider, "id":id,
                "name":metadata.and_then(|m|m["name"].as_str()).unwrap_or(id),
                "provider_name":route.extra.get("displayName").and_then(Value::as_str).unwrap_or(provider),
                "enabled":true, "available_for_agent":agent_api(&route.api_type),
                "api_type":route.api_type,
                "context_window":effective_context_window(route, provider, Some(&cap), id),
                "max_output_tokens":effective_max_output_tokens(route, provider, Some(&cap), id),
                "capabilities":{
                    "image_input":cap.image_input, "tool_calling":cap.tool_calling,
                    "reasoning_efforts":cap.reasoning_efforts, "default_effort":cap.default_effort,
                    "fast_mode":cap.fast_mode,
                },
                "verification":{
                    "image_input":probe.and_then(|p|p["status"].as_str()).unwrap_or("unverified"),
                    "checked_at":probe.and_then(|p|p["checked_at"].as_u64()),
                },
            }));
        }
    }
    models.sort_by(|a, b| {
        (a["provider"].as_str(), a["id"].as_str()).cmp(&(b["provider"].as_str(), b["id"].as_str()))
    });
    json!({"version":1,"models":models,"defaults":{
        "agent":{"provider":config.orchestrator_provider,"model":config.orchestrator_model},
        "visual_tool":config.visual_tool,"image_generation":config.image_generation,"delegate_agent":config.delegate_agent,"blueprint_archivist":config.blueprint_archivist,"blueprint_archivist_mode":effective_blueprint_archivist_mode(&config.blueprint_archivist_mode),"hermitcrab_teacher":config.hermitcrab_teacher,"hermitcrab_teacher_mode":effective_hermitcrab_teacher_mode(&config.hermitcrab_teacher_mode),"plugin_generation":config.plugin_generation,
    }})
}

impl AiProxyConfig {
    pub(crate) fn uses_external_provider(&self, id: &str) -> bool {
        self.external_provider.as_deref() == Some(id)
    }

    fn insert_external(&mut self, id: String, provider: &external_models::ExternalModelProvider) {
        // A host provider with the same ID is only shadowed in this clone.
        self.model_capabilities.remove(&id);
        self.providers.insert(id, ProviderConfig {
            url: provider.url.clone(),
            api_key: provider.api_key.clone(),
            api_key_ref: None,
            model_map: HashMap::from([(provider.model.clone(), provider.model.clone())]),
            api_type: provider.protocol.clone(),
            max_output_tokens: HashMap::new(),
            model_metadata: HashMap::new(),
            extra: HashMap::new(),
        });
    }
}

pub(crate) fn restricted_config(
    config: &AiProxyConfig,
    plugin: &str,
) -> anyhow::Result<AiProxyConfig> {
    restrict_with_external(config, plugin, external_models::registry())
}

pub(super) fn restrict_with_external(
    config: &AiProxyConfig,
    plugin: &str,
    registry: &external_models::ExternalProviderRegistry,
) -> anyhow::Result<AiProxyConfig> {
    let mut config = config.clone();
    if let Some(provider) = registry.for_plugin(plugin) {
        let id = provider.id(plugin);
        config.insert_external(id.clone(), &provider);
        config.external_provider = Some(id.clone());
        config.plugin_models.insert(plugin.to_owned(), vec![crate::model::model_catalog::ModelRef {
            provider: id,
            model: provider.model,
        }]);
    }
    if let Some(policy) = config.plugin_generation.get(plugin) {
        if let Some(effort) = &policy.reasoning_effort {
            config.reasoning_effort = Some(effort.clone());
        }
        if let Some(effort) = &policy.visual_reasoning_effort {
            config.visual_tool.reasoning_effort = Some(effort.clone());
        }
    }
    let config = &config;
    let Some(allowed) = config.plugin_models.get(plugin) else {
        return Ok(config.clone());
    };
    let permits = |provider: &str, model: &str| {
        allowed
            .iter()
            .any(|r| r.provider == provider && r.model == model)
    };
    let mut scoped = config.clone();
    scoped.providers.retain(|id, p| {
        p.model_map.retain(|model, _| permits(id, model));
        !p.model_map.is_empty() && agent_api(&p.api_type)
    });
    let selected = config
        .orchestrator_provider
        .as_deref()
        .zip(config.orchestrator_model.as_deref())
        .filter(|(p, m)| {
            scoped
                .providers
                .get(*p)
                .is_some_and(|r| r.model_map.contains_key(*m))
        })
        .map(|(p, m)| crate::model::model_catalog::ModelRef {
            provider: p.into(),
            model: m.into(),
        })
        .or_else(|| {
            allowed
                .iter()
                .find(|r| {
                    scoped
                        .providers
                        .get(&r.provider)
                        .is_some_and(|p| p.model_map.contains_key(&r.model))
                })
                .cloned()
        })
        .context("插件没有可用的授权模型，请在宿主设置中配置")?;
    scoped.orchestrator_provider = Some(selected.provider.clone());
    scoped.orchestrator_model = Some(selected.model.clone());
    scoped.default_provider = Some(selected.provider.clone());
    for role in [
        &mut scoped.visual_tool,
        &mut scoped.delegate_agent,
        &mut scoped.blueprint_archivist,
        &mut scoped.hermitcrab_teacher,
    ] {
        if role.provider.is_some() || role.model.is_some() {
            let p = role
                .provider
                .as_ref()
                .or(config.orchestrator_provider.as_ref());
            let m = role.model.as_ref().or(config.orchestrator_model.as_ref());
            if p.zip(m).is_none_or(|(p, m)| {
                !scoped
                    .providers
                    .get(p)
                    .is_some_and(|r| r.model_map.contains_key(m))
            }) {
                *role = Default::default();
            } else {
                role.provider = p.cloned();
                role.model = m.cloned();
            }
        }
    }
    let cap = scoped
        .model_capabilities
        .get(&selected.provider)
        .and_then(|m| m.get(&selected.model));
    scoped.reasoning_effort = config
        .reasoning_effort
        .clone()
        .filter(|e| cap.is_some_and(|c| c.reasoning_efforts.contains(e)));
    if let Some(effort) = config
        .plugin_generation
        .get(plugin)
        .and_then(|p| p.visual_reasoning_effort.clone())
    {
        scoped.visual_tool.reasoning_effort = Some(effort);
    }
    scoped.fast_mode = config.fast_mode && cap.is_some_and(|c| c.fast_mode);
    Ok(scoped)
}

pub(crate) fn plugin_catalog_view(config: &AiProxyConfig, plugin: &str) -> Value {
    plugin_catalog_with_external(config, plugin, external_models::registry())
}

pub(super) fn plugin_catalog_with_external(
    config: &AiProxyConfig,
    plugin: &str,
    registry: &external_models::ExternalProviderRegistry,
) -> Value {
    match restrict_with_external(config, plugin, registry) {
        Ok(scoped) => scoped_catalog_view(&scoped),
        Err(_) => json!({"version":1,"models":[],"defaults":{}}),
    }
}

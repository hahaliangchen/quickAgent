//! Session-wide counters shared by the history endpoint and desktop event projection.
//! Only aggregates cross the pagination boundary, never the omitted message payloads.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct HistoryMetrics {
    pub turn_start_time: Option<i64>,
    pub turn_end_time: Option<i64>,
    pub context: Option<ContextUsageSummary>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Currency {
    USD,
    CNY,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct ContextUsageSummary {
    pub used: u64,
    pub budget: u64,
    pub percent: u8,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_hit_rate: Option<u8>,
    pub cost_cny: f64,
    pub cost_usd: f64,
    #[serde(default)]
    pub retired_usd: f64,
    #[serde(default)]
    pub retired_cny: f64,
    pub latest_cost: Option<(Currency, f64)>,
    pub turns_counted: usize,
}

pub fn format_usage_cost(currency: &str, amount: f64) -> String {
    let symbol = if currency.eq_ignore_ascii_case("CNY") {
        "¥"
    } else {
        "$"
    };
    if amount < 0.1 {
        format!("{symbol}{amount:.4}")
    } else {
        format!("{symbol}{amount:.2}")
    }
}

impl ContextUsageSummary {
    pub fn formatted_session_cost(&self) -> Option<String> {
        let mut total = *self;
        total.cost_usd += self.retired_usd;
        total.cost_cny += self.retired_cny;
        total.formatted_branch_cost()
    }

    pub fn formatted_branch_cost(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.cost_cny > 0.0 {
            parts.push(format_usage_cost("CNY", self.cost_cny));
        }
        if self.cost_usd > 0.0 {
            parts.push(format_usage_cost("USD", self.cost_usd));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" / "))
        }
    }

    pub fn formatted_latest_cost(&self) -> Option<String> {
        self.latest_cost
            .as_ref()
            .filter(|(_, amt)| *amt > 0.0)
            .map(|(cur, amt)| {
                format_usage_cost(
                    match cur {
                        Currency::USD => "USD",
                        Currency::CNY => "CNY",
                    },
                    *amt,
                )
            })
    }
}

pub fn compute_cache_hit_rate(cache_read_tokens: u64, total_input_tokens: u64) -> Option<u8> {
    if cache_read_tokens > 0 && total_input_tokens > 0 {
        Some(
            ((cache_read_tokens as f64 / total_input_tokens as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
        )
    } else {
        None
    }
}

fn extract_nested_usage_tokens(u: &Value) -> (u64, u64, u64, u64) {
    let read = u["cache_read_input_tokens"]
        .as_u64()
        .or_else(|| u["cached_tokens"].as_u64())
        .or_else(|| u["cache_read_tokens"].as_u64())
        .unwrap_or(0);
    let write = u["cache_creation_input_tokens"]
        .as_u64()
        .or_else(|| u["cache_write_tokens"].as_u64())
        .unwrap_or(0);
    let out = u["output_tokens"]
        .as_u64()
        .or_else(|| u["completion_tokens"].as_u64())
        .unwrap_or(0);
    let is_anthropic_shape = u.get("cache_read_input_tokens").is_some()
        || u.get("cache_creation_input_tokens").is_some();
    let total_in = if is_anthropic_shape {
        let uncached = u["input_tokens"].as_u64().unwrap_or(0);
        u["prompt_tokens"]
            .as_u64()
            .unwrap_or_else(|| uncached.saturating_add(read).saturating_add(write))
    } else {
        u["input_tokens"]
            .as_u64()
            .or_else(|| u["prompt_tokens"].as_u64())
            .unwrap_or(0)
            .max(read.saturating_add(write))
    };
    (total_in, out, read, write)
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct UsageAccumulator {
    actual: Option<(u64, u64)>,
    estimate: Option<(u64, u64)>,
    totals: ContextUsageSummary,
}

impl UsageAccumulator {
    pub fn observe(&mut self, kind: &str, data: &Value) {
        match kind {
            "context/usage" => {
                let used = data["estimated_input_tokens"]
                    .as_u64()
                    .or_else(|| data["input_tokens"].as_u64());
                let budget = data["input_budget"]
                    .as_u64()
                    .or_else(|| data["context_window"].as_u64());
                let provider = data["source"] == "provider_usage";
                if (data["actor"].is_null() || data["actor"] == "agent")
                    && let (Some(u), Some(b)) = (used, budget)
                    && b > 0
                {
                    if provider {
                        self.actual = Some((u, b));
                    } else {
                        self.estimate = Some((u, b));
                    }
                }
                if let Some(u) = data.get("usage").filter(|u| u.is_object()) {
                    self.add_nested(u);
                } else if provider {
                    let read = data["cache_read_tokens"]
                        .as_u64()
                        .or_else(|| data["cached_tokens"].as_u64())
                        .unwrap_or(0);
                    let write = data["cache_write_tokens"].as_u64().unwrap_or(0);
                    let cached = read.saturating_add(write);
                    let total = if let Some(uncached) = data["uncached_input_tokens"].as_u64() {
                        used.unwrap_or(0).max(uncached.saturating_add(cached))
                    } else if let Some(reported) = used {
                        // Older Messages providers reported only uncached input here.
                        if read > reported {
                            reported.saturating_add(cached)
                        } else {
                            reported
                        }
                    } else {
                        cached
                    };
                    self.add_tokens(
                        total,
                        data["output_tokens"].as_u64().unwrap_or(0),
                        read,
                        write,
                    );
                }
                self.add_cost(data);
            }
            "turn/end" => {
                self.totals.turns_counted += 1;
                if let Some(u) = data.get("usage").filter(|u| u.is_object()) {
                    if self.totals.input_tokens == 0 {
                        self.add_nested(u);
                    }
                    if let Some(cost) = amount(&u["cost_usd"]) {
                        self.record_cost(Currency::USD, cost);
                    }
                }
                self.add_cost(data);
            }
            _ => {}
        }
    }
    fn add_nested(&mut self, u: &Value) {
        let (input, output, read, write) = extract_nested_usage_tokens(u);
        self.add_tokens(input, output, read, write);
    }
    fn add_tokens(&mut self, input: u64, output: u64, read: u64, write: u64) {
        let t = &mut self.totals;
        t.input_tokens = t.input_tokens.saturating_add(input);
        t.output_tokens = t.output_tokens.saturating_add(output);
        t.cache_read_tokens = t.cache_read_tokens.saturating_add(read);
        t.cache_write_tokens = t.cache_write_tokens.saturating_add(write);
    }
    fn add_cost(&mut self, data: &Value) {
        if let (Some(cur), Some(value)) =
            (data["cost_currency"].as_str(), amount(&data["cost_amount"]))
        {
            if cur.eq_ignore_ascii_case("USD") {
                self.record_cost(Currency::USD, value);
            } else if cur.eq_ignore_ascii_case("CNY") {
                self.record_cost(Currency::CNY, value);
            }
        } else if let Some(value) = amount(&data["cost_usd"]) {
            self.record_cost(Currency::USD, value);
        }
    }
    fn record_cost(&mut self, currency: Currency, value: f64) {
        match currency {
            Currency::USD => self.totals.cost_usd += value,
            Currency::CNY => self.totals.cost_cny += value,
        }
        self.totals.latest_cost = Some((currency, value));
    }
    pub fn finish(self) -> Option<ContextUsageSummary> {
        let mut t = self.totals;
        if let Some((used, budget)) = self.actual.or(self.estimate) {
            t.used = used;
            t.budget = budget;
            t.percent = (used.saturating_mul(100) / budget).min(100) as u8;
        } else if t.input_tokens == 0
            && t.output_tokens == 0
            && t.cache_read_tokens == 0
            && t.cache_write_tokens == 0
            && t.cost_usd == 0.0
            && t.cost_cny == 0.0
        {
            return None;
        }
        t.cache_hit_rate = compute_cache_hit_rate(t.cache_read_tokens, t.input_tokens);
        Some(t)
    }
}
fn amount(value: &Value) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite() && *v >= 0.)
}

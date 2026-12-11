//! Aggregated model usage, cost, and KV-cache telemetry for Settings (`GET /agent/settings/usage`).

use crate::server::agent_service::{AgentServiceState, open_db};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Deserialize, Default)]
pub struct UsageStatsQuery {
    #[serde(default)]
    pub range: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CurrencyCost {
    pub currency: String,
    pub amount: f64,
    pub request_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelUsageRow {
    pub provider: String,
    pub model: String,
    pub request_count: u64,
    pub session_count: u64,
    pub input_tokens: u64,
    pub uncached_input_tokens: u64,
    pub cached_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    pub costs: Vec<CurrencyCost>,
    pub unpriced_requests: u64,
    pub last_used_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailyUsageRow {
    pub date: String,
    pub request_count: u64,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    pub costs: Vec<CurrencyCost>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageBucketRow {
    pub key: String,
    pub label: String,
    pub short_label: String,
    pub request_count: u64,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    pub costs: Vec<CurrencyCost>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageStatsReport {
    pub range: String,
    pub bucket_granularity: String,
    pub generated_at_ms: i64,
    pub request_count: u64,
    pub session_count: u64,
    pub input_tokens: u64,
    pub uncached_input_tokens: u64,
    pub cached_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    pub costs: Vec<CurrencyCost>,
    pub unpriced_requests: u64,
    pub first_timestamp_ms: Option<i64>,
    pub last_timestamp_ms: Option<i64>,
    pub models: Vec<ModelUsageRow>,
    pub series: Vec<UsageBucketRow>,
    pub daily: Vec<DailyUsageRow>,
}

#[derive(Default)]
struct CostBucket {
    amount: f64,
    request_count: u64,
}

#[derive(Default)]
struct ModelAcc {
    request_count: u64,
    sessions: HashSet<String>,
    input_tokens: u64,
    uncached_input_tokens: u64,
    cached_tokens: u64,
    cache_write_tokens: u64,
    output_tokens: u64,
    reasoning_tokens: u64,
    costs: BTreeMap<String, CostBucket>,
    unpriced_requests: u64,
    last_used_ms: i64,
}

#[derive(Default)]
struct BucketAcc {
    label: String,
    short_label: String,
    request_count: u64,
    input_tokens: u64,
    cached_tokens: u64,
    output_tokens: u64,
    costs: BTreeMap<String, CostBucket>,
}

fn round_pct(cached: u64, input: u64) -> f64 {
    if input == 0 {
        0.0
    } else {
        (cached as f64 / input as f64 * 1000.0).round() / 10.0
    }
}

fn finalize_costs(map: BTreeMap<String, CostBucket>) -> Vec<CurrencyCost> {
    let mut out: Vec<CurrencyCost> = map
        .into_iter()
        .map(|(currency, bucket)| CurrencyCost {
            currency,
            amount: (bucket.amount * 1_000_000.0).round() / 1_000_000.0,
            request_count: bucket.request_count,
        })
        .collect();
    out.sort_by(|a, b| {
        let rank = |c: &str| match c {
            "USD" => 0,
            "CNY" => 1,
            _ => 2,
        };
        rank(&a.currency)
            .cmp(&rank(&b.currency))
            .then_with(|| a.currency.cmp(&b.currency))
    });
    out
}

fn normalize_range(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim).unwrap_or("all") {
        "today" => "today",
        "7d" => "7d",
        "30d" => "30d",
        _ => "all",
    }
}

fn granularity_for_range(range: &str) -> &'static str {
    match range {
        "today" => "hour",
        "7d" => "day",
        "30d" => "week",
        _ => "month",
    }
}

fn local_midnight_ms(date: NaiveDate) -> Option<i64> {
    let naive = date.and_hms_opt(0, 0, 0)?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp_millis())
}

fn range_since_ms(range: &str, now_ms: i64) -> Option<i64> {
    let today = Local.timestamp_millis_opt(now_ms).single()?.date_naive();
    match range {
        "today" => local_midnight_ms(today),
        "7d" => local_midnight_ms(today - Duration::days(6)),
        "30d" => local_midnight_ms(today - Duration::days(29)),
        _ => None,
    }
}

fn week_monday(date: NaiveDate) -> NaiveDate {
    let days_from_mon = i64::from(date.weekday().num_days_from_monday());
    date - Duration::days(days_from_mon)
}

fn seed_period_buckets(range: &str, now_ms: i64) -> BTreeMap<String, BucketAcc> {
    let mut map = BTreeMap::new();
    let Some(now_dt) = Local.timestamp_millis_opt(now_ms).single() else {
        return map;
    };
    let today = now_dt.date_naive();
    match range {
        "today" => {
            for hour in 0u32..24 {
                let key = format!("{hour:02}");
                let next_hour = hour + 1;
                map.insert(
                    key.clone(),
                    BucketAcc {
                        label: format!("{hour:02}:00 - {next_hour:02}:00"),
                        short_label: key,
                        ..BucketAcc::default()
                    },
                );
            }
        }
        "7d" => {
            for offset in (0..7).rev() {
                let d = today - Duration::days(offset);
                let key = d.format("%Y-%m-%d").to_string();
                let short_label = d.format("%m-%d").to_string();
                map.insert(
                    key.clone(),
                    BucketAcc {
                        label: key,
                        short_label,
                        ..BucketAcc::default()
                    },
                );
            }
        }
        "30d" => {
            let window_start = today - Duration::days(29);
            let mut cursor = week_monday(window_start);
            let last_monday = week_monday(today);
            while cursor <= last_monday {
                let bucket_start = cursor.max(window_start);
                let bucket_end = (cursor + Duration::days(6)).min(today);
                let key = cursor.format("%Y-%m-%d").to_string();
                let short_label = bucket_start.format("%m-%d").to_string();
                let label = if bucket_start == bucket_end {
                    bucket_start.format("%m-%d").to_string()
                } else {
                    format!(
                        "{} ~ {}",
                        bucket_start.format("%m-%d"),
                        bucket_end.format("%m-%d")
                    )
                };
                map.insert(
                    key,
                    BucketAcc {
                        label,
                        short_label,
                        ..BucketAcc::default()
                    },
                );
                cursor += Duration::days(7);
            }
        }
        _ => {}
    }
    map
}

fn bucket_key_for_ts(range: &str, ts_ms: i64, now_ms: i64) -> Option<(String, String, String)> {
    if ts_ms <= 0 {
        return None;
    }
    let dt = Local.timestamp_millis_opt(ts_ms).single()?;
    let d = dt.date_naive();
    match range {
        "today" => {
            let hour = dt.hour();
            let key = format!("{hour:02}");
            let label = format!("{hour:02}:00 - {:02}:00", hour + 1);
            Some((key.clone(), label, key))
        }
        "7d" => {
            let key = d.format("%Y-%m-%d").to_string();
            let short = d.format("%m-%d").to_string();
            Some((key.clone(), key, short))
        }
        "30d" => {
            let today = Local.timestamp_millis_opt(now_ms).single()?.date_naive();
            let window_start = today - Duration::days(29);
            let mon = week_monday(d);
            let bucket_start = mon.max(window_start);
            let bucket_end = (mon + Duration::days(6)).min(today);
            let key = mon.format("%Y-%m-%d").to_string();
            let short = bucket_start.format("%m-%d").to_string();
            let label = if bucket_start == bucket_end {
                bucket_start.format("%m-%d").to_string()
            } else {
                format!(
                    "{} ~ {}",
                    bucket_start.format("%m-%d"),
                    bucket_end.format("%m-%d")
                )
            };
            Some((key, label, short))
        }
        _ => {
            let key = format!("{:04}-{:02}", d.year(), d.month());
            Some((key.clone(), key.clone(), key))
        }
    }
}

fn fill_missing_months(map: &mut BTreeMap<String, BucketAcc>) {
    let (Some(first_key), Some(last_key)) = (
        map.keys().next().cloned(),
        map.keys().next_back().cloned(),
    ) else {
        return;
    };
    let parse_ym = |k: &str| -> Option<(i32, u32)> {
        let (y, m) = k.split_once('-')?;
        Some((y.parse().ok()?, m.parse().ok()?))
    };
    let (Some((mut y, mut m)), Some((ey, em))) = (parse_ym(&first_key), parse_ym(&last_key)) else {
        return;
    };
    let span = (ey - y) * 12 + (em as i32 - m as i32);
    if span <= 0 || span > 24 {
        return;
    }
    while (y, m) <= (ey, em) {
        let key = format!("{y:04}-{m:02}");
        map.entry(key.clone()).or_insert_with(|| BucketAcc {
            label: key.clone(),
            short_label: key,
            ..BucketAcc::default()
        });
        if m == 12 {
            y += 1;
            m = 1;
        } else {
            m += 1;
        }
    }
}

fn local_date_key(ts_ms: i64) -> Option<String> {
    if ts_ms <= 0 {
        return None;
    }
    let dt = Local.timestamp_millis_opt(ts_ms).single()?;
    Some(dt.format("%Y-%m-%d").to_string())
}

fn add_cost(map: &mut BTreeMap<String, CostBucket>, currency: &str, amount: f64) {
    let entry = map.entry(currency.to_owned()).or_default();
    entry.amount += amount;
    entry.request_count = entry.request_count.saturating_add(1);
}

pub fn query_usage_stats_from_conn(
    conn: &Connection,
    range_raw: Option<&str>,
    now_ms: i64,
) -> anyhow::Result<UsageStatsReport> {
    let range = normalize_range(range_raw);
    let granularity = granularity_for_range(range);
    let since_ms = range_since_ms(range, now_ms);

    let mut stmt = if since_ms.is_some() {
        conn.prepare(
            "SELECT task_id, timestamp, data FROM agent_task_events \
             WHERE kind = 'context/usage' AND timestamp >= ?1",
        )?
    } else {
        conn.prepare(
            "SELECT task_id, timestamp, data FROM agent_task_events \
             WHERE kind = 'context/usage'",
        )?
    };

    let mut total_requests = 0u64;
    let mut all_sessions = HashSet::<String>::new();
    let mut total_input = 0u64;
    let mut total_uncached = 0u64;
    let mut total_cached = 0u64;
    let mut total_cache_write = 0u64;
    let mut total_output = 0u64;
    let mut total_reasoning = 0u64;
    let mut total_costs = BTreeMap::<String, CostBucket>::new();
    let mut total_unpriced = 0u64;
    let mut first_ts: Option<i64> = None;
    let mut last_ts: Option<i64> = None;
    let mut by_model = BTreeMap::<(String, String), ModelAcc>::new();
    let mut by_day = BTreeMap::<String, BucketAcc>::new();
    let mut by_bucket = seed_period_buckets(range, now_ms);

    let mut process_row = |task_id: String, ts: i64, data_str: String| {
        let Ok(v) = serde_json::from_str::<Value>(&data_str) else {
            return;
        };
        let is_provider_usage = v["source"].as_str() == Some("provider_usage")
            || v.get("output_tokens").is_some()
            || v.get("cost_amount").is_some();
        if !is_provider_usage {
            return;
        }

        let est_input = v["estimated_input_tokens"].as_u64().unwrap_or(0);
        let cached = v["cached_tokens"].as_u64().unwrap_or(0);
        let uncached = v["uncached_input_tokens"].as_u64().unwrap_or(0);
        let cache_write = v["cache_write_tokens"].as_u64().unwrap_or(0);
        let input = est_input.max(cached.saturating_add(uncached).saturating_add(cache_write));
        let uncached_effective = if uncached > 0 || input == 0 {
            uncached
        } else {
            input.saturating_sub(cached).saturating_sub(cache_write)
        };
        let output = v["output_tokens"].as_u64().unwrap_or(0);
        let reasoning = v["reasoning_tokens"].as_u64().unwrap_or(0);
        let cost_pair = v["cost_amount"]
            .as_f64()
            .filter(|c| c.is_finite() && *c >= 0.0)
            .map(|amount| {
                let currency = v["cost_currency"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("USD")
                    .to_ascii_uppercase();
                (currency, amount)
            });

        let provider = v["provider"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_owned();
        let model = v["model"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_owned();

        total_requests = total_requests.saturating_add(1);
        all_sessions.insert(task_id.clone());
        total_input = total_input.saturating_add(input);
        total_uncached = total_uncached.saturating_add(uncached_effective);
        total_cached = total_cached.saturating_add(cached);
        total_cache_write = total_cache_write.saturating_add(cache_write);
        total_output = total_output.saturating_add(output);
        total_reasoning = total_reasoning.saturating_add(reasoning);
        if ts > 0 {
            first_ts = Some(first_ts.map_or(ts, |cur| cur.min(ts)));
            last_ts = Some(last_ts.map_or(ts, |cur| cur.max(ts)));
        }

        let m = by_model.entry((provider, model)).or_default();
        m.request_count = m.request_count.saturating_add(1);
        m.sessions.insert(task_id);
        m.input_tokens = m.input_tokens.saturating_add(input);
        m.uncached_input_tokens = m.uncached_input_tokens.saturating_add(uncached_effective);
        m.cached_tokens = m.cached_tokens.saturating_add(cached);
        m.cache_write_tokens = m.cache_write_tokens.saturating_add(cache_write);
        m.output_tokens = m.output_tokens.saturating_add(output);
        m.reasoning_tokens = m.reasoning_tokens.saturating_add(reasoning);
        m.last_used_ms = m.last_used_ms.max(ts);

        if let Some((ref currency, amount)) = cost_pair {
            add_cost(&mut total_costs, currency, amount);
            add_cost(&mut m.costs, currency, amount);
        } else {
            total_unpriced = total_unpriced.saturating_add(1);
            m.unpriced_requests = m.unpriced_requests.saturating_add(1);
        }

        if let Some(date_key) = local_date_key(ts) {
            let d = by_day.entry(date_key).or_default();
            d.request_count = d.request_count.saturating_add(1);
            d.input_tokens = d.input_tokens.saturating_add(input);
            d.cached_tokens = d.cached_tokens.saturating_add(cached);
            d.output_tokens = d.output_tokens.saturating_add(output);
            if let Some((ref currency, amount)) = cost_pair {
                add_cost(&mut d.costs, currency, amount);
            }
        }

        if let Some((bkey, blabel, bshort)) = bucket_key_for_ts(range, ts, now_ms) {
            let b = by_bucket.entry(bkey).or_insert_with(|| BucketAcc {
                label: blabel,
                short_label: bshort,
                ..BucketAcc::default()
            });
            b.request_count = b.request_count.saturating_add(1);
            b.input_tokens = b.input_tokens.saturating_add(input);
            b.cached_tokens = b.cached_tokens.saturating_add(cached);
            b.output_tokens = b.output_tokens.saturating_add(output);
            if let Some((ref currency, amount)) = cost_pair {
                add_cost(&mut b.costs, currency, amount);
            }
        }
    };

    if let Some(cutoff) = since_ms {
        let mut rows = stmt.query([cutoff])?;
        while let Some(row) = rows.next()? {
            process_row(row.get(0)?, row.get(1)?, row.get(2)?);
        }
    } else {
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            process_row(row.get(0)?, row.get(1)?, row.get(2)?);
        }
    }

    if range == "all" {
        fill_missing_months(&mut by_bucket);
    }

    let mut models: Vec<ModelUsageRow> = by_model
        .into_iter()
        .map(|((provider, model), acc)| {
            let total_tokens = acc.input_tokens.saturating_add(acc.output_tokens);
            ModelUsageRow {
                provider,
                model,
                request_count: acc.request_count,
                session_count: acc.sessions.len() as u64,
                input_tokens: acc.input_tokens,
                uncached_input_tokens: acc.uncached_input_tokens,
                cached_tokens: acc.cached_tokens,
                cache_write_tokens: acc.cache_write_tokens,
                output_tokens: acc.output_tokens,
                reasoning_tokens: acc.reasoning_tokens,
                total_tokens,
                cache_hit_pct: round_pct(acc.cached_tokens, acc.input_tokens),
                costs: finalize_costs(acc.costs),
                unpriced_requests: acc.unpriced_requests,
                last_used_ms: acc.last_used_ms,
            }
        })
        .collect();
    models.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| b.request_count.cmp(&a.request_count))
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.provider.cmp(&b.provider))
    });

    let series: Vec<UsageBucketRow> = by_bucket
        .into_iter()
        .map(|(key, acc)| UsageBucketRow {
            key,
            label: acc.label,
            short_label: acc.short_label,
            request_count: acc.request_count,
            input_tokens: acc.input_tokens,
            cached_tokens: acc.cached_tokens,
            output_tokens: acc.output_tokens,
            total_tokens: acc.input_tokens.saturating_add(acc.output_tokens),
            cache_hit_pct: round_pct(acc.cached_tokens, acc.input_tokens),
            costs: finalize_costs(acc.costs),
        })
        .collect();

    let daily: Vec<DailyUsageRow> = by_day
        .into_iter()
        .rev()
        .take(14)
        .map(|(date, acc)| DailyUsageRow {
            date,
            request_count: acc.request_count,
            input_tokens: acc.input_tokens,
            cached_tokens: acc.cached_tokens,
            output_tokens: acc.output_tokens,
            total_tokens: acc.input_tokens.saturating_add(acc.output_tokens),
            cache_hit_pct: round_pct(acc.cached_tokens, acc.input_tokens),
            costs: finalize_costs(acc.costs),
        })
        .collect();

    Ok(UsageStatsReport {
        range: range.to_owned(),
        bucket_granularity: granularity.to_owned(),
        generated_at_ms: now_ms,
        request_count: total_requests,
        session_count: all_sessions.len() as u64,
        input_tokens: total_input,
        uncached_input_tokens: total_uncached,
        cached_tokens: total_cached,
        cache_write_tokens: total_cache_write,
        output_tokens: total_output,
        reasoning_tokens: total_reasoning,
        total_tokens: total_input.saturating_add(total_output),
        cache_hit_pct: round_pct(total_cached, total_input),
        costs: finalize_costs(total_costs),
        unpriced_requests: total_unpriced,
        first_timestamp_ms: first_ts,
        last_timestamp_ms: last_ts,
        models,
        series,
        daily,
    })
}

pub async fn usage_stats_handler(
    State(agent_state): State<AgentServiceState>,
    Query(query): Query<UsageStatsQuery>,
) -> impl IntoResponse {
    let root = agent_state.workspace.root().to_path_buf();
    let range = query.range;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let result = tokio::task::spawn_blocking(move || {
        let conn = open_db(&root)?;
        query_usage_stats_from_conn(&conn, range.as_deref(), now_ms)
    })
    .await;

    match result {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(err)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("failed to aggregate usage stats: {err:#}") })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("usage stats worker failed: {err}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn setup_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE agent_task_events (
                task_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                timestamp INTEGER NOT NULL,
                kind TEXT NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY (task_id, seq)
            );",
        )
        .unwrap();
        conn
    }

    fn insert_event(conn: &Connection, task_id: &str, seq: i64, ts: i64, kind: &str, data: Value) {
        conn.execute(
            "INSERT INTO agent_task_events(task_id, seq, timestamp, kind, data) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![task_id, seq, ts, kind, data.to_string()],
        )
        .unwrap();
    }

    #[test]
    fn aggregates_tokens_multi_currency_costs_and_period_granularities() {
        let conn = setup_db();
        let base_date = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let now_ms = Local
            .from_local_datetime(&base_date.and_hms_opt(15, 30, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp_millis();
        let today_09_ms = Local
            .from_local_datetime(&base_date.and_hms_opt(9, 15, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp_millis();
        let today_14_ms = Local
            .from_local_datetime(&base_date.and_hms_opt(14, 20, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp_millis();
        let ten_days_ago_ms = now_ms - 10 * 86_400_000;

        // Pre-call estimate row (must be ignored).
        insert_event(
            &conn,
            "t1",
            1,
            today_09_ms - 1_000,
            "context/usage",
            json!({
                "actor": "agent",
                "estimated_input_tokens": 99_999,
                "input_budget": 200_000,
                "step": 1,
                "turn": 1
            }),
        );
        // Today 09:15 (USD).
        insert_event(
            &conn,
            "t1",
            2,
            today_09_ms,
            "context/usage",
            json!({
                "source": "provider_usage",
                "provider": "subapi",
                "model": "gpt-6.2-sol",
                "estimated_input_tokens": 10_000,
                "cached_tokens": 8_000,
                "uncached_input_tokens": 2_000,
                "cache_write_tokens": 0,
                "output_tokens": 500,
                "reasoning_tokens": 120,
                "cost_amount": 0.125,
                "cost_currency": "USD"
            }),
        );
        // 10 days ago (CNY, Nov 30).
        insert_event(
            &conn,
            "t2",
            1,
            ten_days_ago_ms,
            "context/usage",
            json!({
                "source": "provider_usage",
                "provider": "deepseek",
                "model": "deepseek-flash",
                "estimated_input_tokens": 2_000,
                "cached_tokens": 1_000,
                "uncached_input_tokens": 1_000,
                "cache_write_tokens": 0,
                "output_tokens": 300,
                "reasoning_tokens": 0,
                "cost_amount": 0.45,
                "cost_currency": "CNY"
            }),
        );
        // Today 14:20 (unpriced).
        insert_event(
            &conn,
            "t1",
            3,
            today_14_ms,
            "context/usage",
            json!({
                "source": "provider_usage",
                "provider": "subapi",
                "model": "gpt-6.2-sol",
                "estimated_input_tokens": 8_000,
                "cached_tokens": 7_000,
                "uncached_input_tokens": 500,
                "cache_write_tokens": 500,
                "output_tokens": 200,
                "reasoning_tokens": 80
            }),
        );

        // 1. All -> monthly buckets (2026-11 & 2026-12).
        let all = query_usage_stats_from_conn(&conn, Some("all"), now_ms).unwrap();
        assert_eq!(all.range, "all");
        assert_eq!(all.bucket_granularity, "month");
        assert_eq!(all.request_count, 3);
        assert_eq!(all.session_count, 2);
        assert_eq!(all.input_tokens, 20_000);
        assert_eq!(all.cached_tokens, 16_000);
        assert_eq!(all.cache_hit_pct, 80.0);
        assert_eq!(all.costs.len(), 2);
        assert_eq!(all.series.len(), 2);
        assert_eq!(all.series[0].key, "2026-11");
        assert_eq!(all.series[1].key, "2026-12");

        // 2. Today -> 24 hourly buckets (00..23), with hits at 09 and 14.
        let today = query_usage_stats_from_conn(&conn, Some("today"), now_ms).unwrap();
        assert_eq!(today.bucket_granularity, "hour");
        assert_eq!(today.series.len(), 24);
        assert_eq!(today.series[9].key, "09");
        assert_eq!(today.series[9].total_tokens, 10_500);
        assert_eq!(today.series[14].key, "14");
        assert_eq!(today.series[14].total_tokens, 8_200);
        assert_eq!(today.series[0].total_tokens, 0);

        // 3. 7d -> 7 continuous daily buckets ending 2026-12-10, excluding 10-day-old row.
        let week = query_usage_stats_from_conn(&conn, Some("7d"), now_ms).unwrap();
        assert_eq!(week.bucket_granularity, "day");
        assert_eq!(week.series.len(), 7);
        assert_eq!(week.series[0].key, "2026-12-04");
        assert_eq!(week.series[6].key, "2026-12-10");
        assert_eq!(week.series[6].total_tokens, 18_700);
        assert_eq!(week.request_count, 2);

        // 4. 30d -> weekly buckets covering 30 days (including both 10-day-old and today).
        let month = query_usage_stats_from_conn(&conn, Some("30d"), now_ms).unwrap();
        assert_eq!(month.bucket_granularity, "week");
        assert!(month.series.len() >= 4 && month.series.len() <= 6);
        assert_eq!(month.request_count, 3);
        let series_total: u64 = month.series.iter().map(|b| b.total_tokens).sum();
        assert_eq!(series_total, month.total_tokens);
    }
}

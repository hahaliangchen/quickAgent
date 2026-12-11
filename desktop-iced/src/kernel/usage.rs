//! Typed client bindings, state, and formatting helpers for model usage statistics
//! (`GET /agent/settings/usage`).

use super::KernelClient;
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UsageRange {
    #[default]
    All,
    Today,
    Last7Days,
    Last30Days,
}

impl UsageRange {
    pub const ALL: [UsageRange; 4] = [
        UsageRange::Today,
        UsageRange::Last7Days,
        UsageRange::Last30Days,
        UsageRange::All,
    ];

    pub fn as_query(self) -> &'static str {
        match self {
            UsageRange::All => "all",
            UsageRange::Today => "today",
            UsageRange::Last7Days => "7d",
            UsageRange::Last30Days => "30d",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UsageRange::Today => "今日",
            UsageRange::Last7Days => "近 7 天",
            UsageRange::Last30Days => "近 30 天",
            UsageRange::All => "全部",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct UsageCurrencyCost {
    pub currency: String,
    pub amount: f64,
    #[serde(default)]
    pub request_count: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ModelUsageItem {
    pub provider: String,
    pub model: String,
    pub request_count: u64,
    pub session_count: u64,
    pub input_tokens: u64,
    #[serde(default)]
    pub uncached_input_tokens: u64,
    pub cached_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    #[serde(default)]
    pub costs: Vec<UsageCurrencyCost>,
    #[serde(default)]
    pub unpriced_requests: u64,
    #[serde(default)]
    pub last_used_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DailyUsageItem {
    pub date: String,
    pub request_count: u64,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    #[serde(default)]
    pub costs: Vec<UsageCurrencyCost>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct UsageBucketItem {
    pub key: String,
    pub label: String,
    pub short_label: String,
    pub request_count: u64,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    #[serde(default)]
    pub costs: Vec<UsageCurrencyCost>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct UsageStatsReport {
    pub range: String,
    #[serde(default)]
    pub bucket_granularity: String,
    #[serde(default)]
    pub generated_at_ms: i64,
    pub request_count: u64,
    pub session_count: u64,
    pub input_tokens: u64,
    #[serde(default)]
    pub uncached_input_tokens: u64,
    pub cached_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_pct: f64,
    #[serde(default)]
    pub costs: Vec<UsageCurrencyCost>,
    #[serde(default)]
    pub unpriced_requests: u64,
    #[serde(default)]
    pub first_timestamp_ms: Option<i64>,
    #[serde(default)]
    pub last_timestamp_ms: Option<i64>,
    #[serde(default)]
    pub models: Vec<ModelUsageItem>,
    #[serde(default)]
    pub series: Vec<UsageBucketItem>,
    #[serde(default)]
    pub daily: Vec<DailyUsageItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UsagePieMode {
    #[default]
    ByModel,
    ByComposition,
}

impl UsagePieMode {
    pub const ALL: [UsagePieMode; 2] = [UsagePieMode::ByModel, UsagePieMode::ByComposition];

    pub fn label(self) -> &'static str {
        match self {
            UsagePieMode::ByModel => "按模型",
            UsagePieMode::ByComposition => "Token 构成",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UsageBarMode {
    #[default]
    Daily,
    ByModel,
}

impl UsageBarMode {
    pub const ALL: [UsageBarMode; 2] = [UsageBarMode::Daily, UsageBarMode::ByModel];

    pub fn label(self) -> &'static str {
        match self {
            UsageBarMode::Daily => "按时间",
            UsageBarMode::ByModel => "按模型",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct UsageStatsState {
    pub range: UsageRange,
    pub pie_mode: UsagePieMode,
    pub bar_mode: UsageBarMode,
    pub report: Option<UsageStatsReport>,
    pub loading: bool,
    pub last_error: Option<String>,
}

impl UsageStatsReport {
    pub fn effective_granularity(&self) -> &str {
        if !self.bucket_granularity.is_empty() {
            self.bucket_granularity.as_str()
        } else {
            match self.range.as_str() {
                "today" => "hour",
                "7d" => "day",
                "30d" => "week",
                _ => "day",
            }
        }
    }

    pub fn bar_granularity_label(&self) -> &'static str {
        match self.effective_granularity() {
            "hour" => "按小时",
            "week" => "按周",
            "month" => "按月",
            _ => "按天",
        }
    }

    pub fn series_section_title(&self) -> &'static str {
        match self.effective_granularity() {
            "hour" => "今日按小时明细",
            "week" => "近期按周明细",
            "month" => "历史按月明细",
            _ => "近期按日明细",
        }
    }

    pub fn series_column_header(&self) -> &'static str {
        match self.effective_granularity() {
            "hour" => "时段",
            "week" => "周区间",
            "month" => "月份",
            _ => "日期",
        }
    }

    pub fn series_active_unit(&self) -> &'static str {
        match self.effective_granularity() {
            "hour" => "个活跃时段",
            "week" => "个活跃周",
            "month" => "个活跃月",
            _ => "个活跃日",
        }
    }

    pub fn demo_sample() -> Self {
        Self::demo_sample_for(UsageRange::Last7Days)
    }

    pub fn demo_sample_for(range: UsageRange) -> Self {
        let mut base = Self {
            range: "7d".into(),
            bucket_granularity: "day".into(),
            generated_at_ms: 1_796_867_085_000,
            request_count: 7_645,
            session_count: 64,
            input_tokens: 1_000_442_897,
            uncached_input_tokens: 123_015_697,
            cached_tokens: 877_427_200,
            cache_write_tokens: 0,
            output_tokens: 5_041_124,
            reasoning_tokens: 830_859,
            total_tokens: 1_005_484_021,
            cache_hit_pct: 87.7,
            costs: vec![
                UsageCurrencyCost {
                    currency: "USD".into(),
                    amount: 341.8674,
                    request_count: 5_776,
                },
                UsageCurrencyCost {
                    currency: "CNY".into(),
                    amount: 19.8143,
                    request_count: 1_861,
                },
            ],
            unpriced_requests: 8,
            first_timestamp_ms: Some(1_795_330_932_986),
            last_timestamp_ms: Some(1_796_867_085_098),
            models: vec![
                ModelUsageItem {
                    provider: "subapi".into(),
                    model: "gpt-6.2-sol".into(),
                    request_count: 5_776,
                    session_count: 48,
                    input_tokens: 865_120_000,
                    uncached_input_tokens: 89_400_000,
                    cached_tokens: 775_720_000,
                    cache_write_tokens: 0,
                    output_tokens: 4_120_500,
                    reasoning_tokens: 830_859,
                    total_tokens: 869_240_500,
                    cache_hit_pct: 89.7,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 341.8674,
                        request_count: 5_776,
                    }],
                    unpriced_requests: 0,
                    last_used_ms: 1_796_867_085_098,
                },
                ModelUsageItem {
                    provider: "deepseek-self".into(),
                    model: "deepseek-flash".into(),
                    request_count: 1_803,
                    session_count: 19,
                    input_tokens: 130_420_000,
                    uncached_input_tokens: 31_620_000,
                    cached_tokens: 98_800_000,
                    cache_write_tokens: 0,
                    output_tokens: 890_100,
                    reasoning_tokens: 0,
                    total_tokens: 131_310_100,
                    cache_hit_pct: 75.8,
                    costs: vec![UsageCurrencyCost {
                        currency: "CNY".into(),
                        amount: 19.1243,
                        request_count: 1_803,
                    }],
                    unpriced_requests: 0,
                    last_used_ms: 1_796_700_000_000,
                },
                ModelUsageItem {
                    provider: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    request_count: 66,
                    session_count: 5,
                    input_tokens: 4_902_897,
                    uncached_input_tokens: 1_995_697,
                    cached_tokens: 2_907_200,
                    cache_write_tokens: 0,
                    output_tokens: 30_524,
                    reasoning_tokens: 0,
                    total_tokens: 4_933_421,
                    cache_hit_pct: 59.3,
                    costs: vec![UsageCurrencyCost {
                        currency: "CNY".into(),
                        amount: 0.6900,
                        request_count: 58,
                    }],
                    unpriced_requests: 8,
                    last_used_ms: 1_796_600_000_000,
                },
            ],
            series: vec![
                UsageBucketItem {
                    key: "2026-12-04".into(),
                    label: "2026-12-04".into(),
                    short_label: "12-04".into(),
                    request_count: 520,
                    input_tokens: 78_200_000,
                    cached_tokens: 68_034_000,
                    output_tokens: 390_000,
                    total_tokens: 78_590_000,
                    cache_hit_pct: 87.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 27.40,
                        request_count: 520,
                    }],
                },
                UsageBucketItem {
                    key: "2026-12-05".into(),
                    label: "2026-12-05".into(),
                    short_label: "12-05".into(),
                    request_count: 460,
                    input_tokens: 72_100_000,
                    cached_tokens: 62_006_000,
                    output_tokens: 355_000,
                    total_tokens: 72_455_000,
                    cache_hit_pct: 86.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 25.04,
                        request_count: 460,
                    }],
                },
                UsageBucketItem {
                    key: "2026-12-06".into(),
                    label: "2026-12-06".into(),
                    short_label: "12-06".into(),
                    request_count: 790,
                    input_tokens: 118_400_000,
                    cached_tokens: 105_376_000,
                    output_tokens: 610_000,
                    total_tokens: 119_010_000,
                    cache_hit_pct: 89.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 41.28,
                        request_count: 790,
                    }],
                },
                UsageBucketItem {
                    key: "2026-12-07".into(),
                    label: "2026-12-07".into(),
                    short_label: "12-07".into(),
                    request_count: 310,
                    input_tokens: 46_500_000,
                    cached_tokens: 38_130_000,
                    output_tokens: 245_000,
                    total_tokens: 46_745_000,
                    cache_hit_pct: 82.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "CNY".into(),
                        amount: 5.42,
                        request_count: 310,
                    }],
                },
                UsageBucketItem {
                    key: "2026-12-08".into(),
                    label: "2026-12-08".into(),
                    short_label: "12-08".into(),
                    request_count: 540,
                    input_tokens: 84_200_000,
                    cached_tokens: 74_096_000,
                    output_tokens: 420_000,
                    total_tokens: 84_620_000,
                    cache_hit_pct: 88.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 29.10,
                        request_count: 540,
                    }],
                },
                UsageBucketItem {
                    key: "2026-12-09".into(),
                    label: "2026-12-09".into(),
                    short_label: "12-09".into(),
                    request_count: 685,
                    input_tokens: 102_800_000,
                    cached_tokens: 88_408_000,
                    output_tokens: 512_900,
                    total_tokens: 103_312_900,
                    cache_hit_pct: 86.0,
                    costs: vec![
                        UsageCurrencyCost {
                            currency: "USD".into(),
                            amount: 36.15,
                            request_count: 510,
                        },
                        UsageCurrencyCost {
                            currency: "CNY".into(),
                            amount: 2.84,
                            request_count: 175,
                        },
                    ],
                },
                UsageBucketItem {
                    key: "2026-12-10".into(),
                    label: "2026-12-10".into(),
                    short_label: "12-10".into(),
                    request_count: 412,
                    input_tokens: 68_420_000,
                    cached_tokens: 61_578_000,
                    output_tokens: 318_400,
                    total_tokens: 68_738_400,
                    cache_hit_pct: 90.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 24.62,
                        request_count: 412,
                    }],
                },
            ],
            daily: vec![
                DailyUsageItem {
                    date: "2026-12-10".into(),
                    request_count: 412,
                    input_tokens: 68_420_000,
                    cached_tokens: 61_578_000,
                    output_tokens: 318_400,
                    total_tokens: 68_738_400,
                    cache_hit_pct: 90.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 24.62,
                        request_count: 412,
                    }],
                },
                DailyUsageItem {
                    date: "2026-12-09".into(),
                    request_count: 685,
                    input_tokens: 102_800_000,
                    cached_tokens: 88_408_000,
                    output_tokens: 512_900,
                    total_tokens: 103_312_900,
                    cache_hit_pct: 86.0,
                    costs: vec![
                        UsageCurrencyCost {
                            currency: "USD".into(),
                            amount: 36.15,
                            request_count: 510,
                        },
                        UsageCurrencyCost {
                            currency: "CNY".into(),
                            amount: 2.84,
                            request_count: 175,
                        },
                    ],
                },
                DailyUsageItem {
                    date: "2026-12-08".into(),
                    request_count: 540,
                    input_tokens: 84_200_000,
                    cached_tokens: 74_096_000,
                    output_tokens: 420_000,
                    total_tokens: 84_620_000,
                    cache_hit_pct: 88.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 29.10,
                        request_count: 540,
                    }],
                },
                DailyUsageItem {
                    date: "2026-12-07".into(),
                    request_count: 310,
                    input_tokens: 46_500_000,
                    cached_tokens: 38_130_000,
                    output_tokens: 245_000,
                    total_tokens: 46_745_000,
                    cache_hit_pct: 82.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "CNY".into(),
                        amount: 5.42,
                        request_count: 310,
                    }],
                },
                DailyUsageItem {
                    date: "2026-12-06".into(),
                    request_count: 790,
                    input_tokens: 118_400_000,
                    cached_tokens: 105_376_000,
                    output_tokens: 610_000,
                    total_tokens: 119_010_000,
                    cache_hit_pct: 89.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 41.28,
                        request_count: 790,
                    }],
                },
                DailyUsageItem {
                    date: "2026-12-05".into(),
                    request_count: 460,
                    input_tokens: 72_100_000,
                    cached_tokens: 62_006_000,
                    output_tokens: 355_000,
                    total_tokens: 72_455_000,
                    cache_hit_pct: 86.0,
                    costs: vec![UsageCurrencyCost {
                        currency: "USD".into(),
                        amount: 25.04,
                        request_count: 460,
                    }],
                },
            ],
        };

        match range {
            UsageRange::Today => {
                base.range = "today".into();
                base.bucket_granularity = "hour".into();
                let active_hours: [(u32, u64, u64, u64, u64, f64); 6] = [
                    (8, 89, 14_200_000, 12_780_000, 74_000, 4.92),
                    (9, 112, 22_800_000, 20_520_000, 118_000, 7.85),
                    (10, 64, 11_400_000, 9_690_000, 62_000, 4.10),
                    (14, 95, 19_600_000, 17_444_000, 96_000, 6.70),
                    (15, 78, 15_100_000, 13_439_000, 81_000, 5.18),
                    (17, 42, 7_900_000, 6_715_000, 44_000, 2.75),
                ];
                base.series = (0u32..24)
                    .map(|h| {
                        let key = format!("{h:02}");
                        let label = format!("{h:02}:00 - {:02}:00", h + 1);
                        if let Some(&(_, reqs, inp, cached, out, usd)) =
                            active_hours.iter().find(|x| x.0 == h)
                        {
                            UsageBucketItem {
                                key: key.clone(),
                                label,
                                short_label: key,
                                request_count: reqs,
                                input_tokens: inp,
                                cached_tokens: cached,
                                output_tokens: out,
                                total_tokens: inp + out,
                                cache_hit_pct: ((cached as f64 / inp as f64) * 1000.0).round() / 10.0,
                                costs: vec![UsageCurrencyCost {
                                    currency: "USD".into(),
                                    amount: usd,
                                    request_count: reqs,
                                }],
                            }
                        } else {
                            UsageBucketItem {
                                key: key.clone(),
                                label,
                                short_label: key,
                                ..UsageBucketItem::default()
                            }
                        }
                    })
                    .collect();
                base
            }
            UsageRange::Last7Days => base,
            UsageRange::Last30Days => {
                base.range = "30d".into();
                base.bucket_granularity = "week".into();
                base.series = vec![
                    UsageBucketItem {
                        key: "2026-11-16".into(),
                        label: "11-16 ~ 11-22".into(),
                        short_label: "11-16".into(),
                        request_count: 927,
                        input_tokens: 142_000_000,
                        cached_tokens: 120_700_000,
                        output_tokens: 710_000,
                        total_tokens: 142_710_000,
                        cache_hit_pct: 85.0,
                        costs: vec![UsageCurrencyCost {
                            currency: "USD".into(),
                            amount: 49.80,
                            request_count: 927,
                        }],
                    },
                    UsageBucketItem {
                        key: "2026-11-23".into(),
                        label: "11-23 ~ 11-29".into(),
                        short_label: "11-23".into(),
                        request_count: 3_716,
                        input_tokens: 468_000_000,
                        cached_tokens: 411_840_000,
                        output_tokens: 2_320_000,
                        total_tokens: 470_320_000,
                        cache_hit_pct: 88.0,
                        costs: vec![UsageCurrencyCost {
                            currency: "USD".into(),
                            amount: 158.40,
                            request_count: 3_716,
                        }],
                    },
                    UsageBucketItem {
                        key: "2026-11-30".into(),
                        label: "11-30 ~ 12-06".into(),
                        short_label: "11-30".into(),
                        request_count: 2_144,
                        input_tokens: 274_000_000,
                        cached_tokens: 243_860_000,
                        output_tokens: 1_380_000,
                        total_tokens: 275_380_000,
                        cache_hit_pct: 89.0,
                        costs: vec![UsageCurrencyCost {
                            currency: "USD".into(),
                            amount: 94.12,
                            request_count: 2_144,
                        }],
                    },
                    UsageBucketItem {
                        key: "2026-12-07".into(),
                        label: "12-07 ~ 12-10".into(),
                        short_label: "12-07".into(),
                        request_count: 858,
                        input_tokens: 116_442_897,
                        cached_tokens: 101_027_200,
                        output_tokens: 631_124,
                        total_tokens: 117_074_021,
                        cache_hit_pct: 86.8,
                        costs: vec![
                            UsageCurrencyCost {
                                currency: "USD".into(),
                                amount: 39.55,
                                request_count: 580,
                            },
                            UsageCurrencyCost {
                                currency: "CNY".into(),
                                amount: 19.81,
                                request_count: 278,
                            },
                        ],
                    },
                ];
                base
            }
            UsageRange::All => {
                base.range = "all".into();
                base.bucket_granularity = "month".into();
                base.series = vec![
                    UsageBucketItem {
                        key: "2026-11".into(),
                        label: "2026-11".into(),
                        short_label: "2026-11".into(),
                        request_count: 4_643,
                        input_tokens: 610_000_000,
                        cached_tokens: 532_540_000,
                        output_tokens: 3_030_000,
                        total_tokens: 613_030_000,
                        cache_hit_pct: 87.3,
                        costs: vec![UsageCurrencyCost {
                            currency: "USD".into(),
                            amount: 208.20,
                            request_count: 4_643,
                        }],
                    },
                    UsageBucketItem {
                        key: "2026-12".into(),
                        label: "2026-12".into(),
                        short_label: "2026-12".into(),
                        request_count: 3_002,
                        input_tokens: 390_442_897,
                        cached_tokens: 344_887_200,
                        output_tokens: 2_011_124,
                        total_tokens: 392_454_021,
                        cache_hit_pct: 88.3,
                        costs: vec![
                            UsageCurrencyCost {
                                currency: "USD".into(),
                                amount: 133.67,
                                request_count: 1_133,
                            },
                            UsageCurrencyCost {
                                currency: "CNY".into(),
                                amount: 19.81,
                                request_count: 1_861,
                            },
                        ],
                    },
                ];
                base
            }
        }
    }
}

impl KernelClient {
    pub fn fetch_usage_stats(&self, range: UsageRange) -> Result<UsageStatsReport> {
        let path = format!("/agent/settings/usage?range={}", range.as_query());
        self.get_json(&path, true)
    }
}

pub fn format_tokens_compact(value: u64) -> String {
    if value >= 1_000_000_000 {
        format!("{:.2}B", value as f64 / 1_000_000_000.0)
    } else if value >= 100_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000_000 {
        format!("{:.2}M", value as f64 / 1_000_000.0)
    } else if value >= 10_000 {
        format!("{:.1}K", value as f64 / 1_000.0)
    } else if value >= 1_000 {
        format!("{:.2}K", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

pub fn format_u64_commas(value: u64) -> String {
    let raw = value.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (idx, ch) in raw.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_currency_amount(currency: &str, amount: f64) -> String {
    let sym = match currency {
        "USD" => "$",
        "CNY" | "RMB" => "¥",
        "EUR" => "€",
        _ => "",
    };
    let num = if amount >= 0.01 || amount == 0.0 {
        format!("{amount:.2}")
    } else {
        format!("{amount:.4}")
    };
    if sym.is_empty() {
        format!("{num} {currency}")
    } else {
        format!("{sym}{num}")
    }
}

pub fn format_costs_joined(costs: &[UsageCurrencyCost]) -> String {
    if costs.is_empty() {
        return "—".to_owned();
    }
    costs
        .iter()
        .map(|c| format_currency_amount(&c.currency, c.amount))
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_tokens_and_multi_currency_costs_cleanly() {
        assert_eq!(format_tokens_compact(832), "832");
        assert_eq!(format_tokens_compact(1_250), "1.25K");
        assert_eq!(format_tokens_compact(45_600), "45.6K");
        assert_eq!(format_tokens_compact(5_041_124), "5.04M");
        assert_eq!(format_tokens_compact(1_000_442_897), "1.00B");
        assert_eq!(format_u64_commas(1_000_442_897), "1,000,442,897");

        let costs = vec![
            UsageCurrencyCost {
                currency: "USD".into(),
                amount: 341.8674,
                request_count: 5776,
            },
            UsageCurrencyCost {
                currency: "CNY".into(),
                amount: 19.8143,
                request_count: 1861,
            },
        ];
        assert_eq!(format_costs_joined(&costs), "$341.87 + ¥19.81");
        assert_eq!(format_currency_amount("USD", 0.0042), "$0.0042");
        assert_eq!(format_costs_joined(&[]), "—");
    }
}

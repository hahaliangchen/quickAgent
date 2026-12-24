//! Build script for `codex-workspace-mcp`:
//! 1. Ships curated portrait domain blueprint modules (public rules only, provenance stripped).
//! 2. Optionally embeds a build-time obfuscated built-in model provider when local
//!    `.release-bundled-model.env` or `QA_BUNDLED_PROVIDER_*` env vars are supplied.
//!    Open-source builds without those inputs compile to `None` with zero private data.
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

fn input(path: &str) -> String {
    println!("cargo:rerun-if-changed={path}");
    fs::read_to_string(path).unwrap_or_else(|err| panic!("portrait-flow-sketch: {path}: {err}"))
}

fn emit_portrait_modules(out: &Path) {
    let names = input(".agents/skills/portrait-flow-sketch/blueprints.txt");
    let mut seen = BTreeSet::new();
    let mut output = String::from("&[\n");
    for name in names.lines().map(str::trim).filter(|s| !s.is_empty()) {
        assert!(
            name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') && seen.insert(name),
            "invalid or duplicate portrait module: {name}"
        );
        let raw = input(&format!(".quickagent/blueprint/modules/domain/{name}.js"));
        // The observer writes one provenance field per class. Omit it before embedding,
        // not at runtime, so task identifiers do not end up in the distributed binary.
        let public = raw
            .lines()
            .filter(|line| !line.trim_start().starts_with("static provenance = ["))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            public.contains("export class ")
                && !public.contains("task_id")
                && !public.contains("static provenance"),
            "check module format and private metadata in {name}"
        );
        output.push_str(&format!("    (\"domain.{name}\", {public:?}),\n"));
    }
    assert!(!seen.is_empty(), "portrait blueprint list is empty");
    output.push_str("]\n");
    fs::write(out.join("portrait_modules.rs"), output).unwrap();
}

fn parse_env_file(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim).unwrap_or(line);
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let mut val = v.trim();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = &val[1..val.len() - 1];
        }
        if !key.is_empty() {
            map.insert(key.to_owned(), val.to_owned());
        }
    }
    map
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn derive_mask(payload: &[u8]) -> [u8; 32] {
    let mut state: u64 = 0xcbf2_9ce4_8422_2325 ^ (payload.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for &b in payload {
        state ^= u64::from(b);
        state = state.wrapping_mul(0x1000_0000_01b3);
    }
    let mut mask = [0u8; 32];
    for chunk in mask.chunks_mut(8) {
        state ^= state >> 30;
        state = state.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        state ^= state >> 27;
        state = state.wrapping_mul(0x94d0_49bb_1331_11eb);
        state ^= state >> 31;
        chunk.copy_from_slice(&state.to_le_bytes());
    }
    mask
}

fn emit_bundled_provider(out: &Path) {
    const ENV_FILE: &str = ".release-bundled-model.env";
    println!("cargo:rerun-if-changed={ENV_FILE}");
    let keys = [
        "QA_BUNDLED_PROVIDER_ID",
        "QA_BUNDLED_PROVIDER_NAME",
        "QA_BUNDLED_PROVIDER_URL",
        "QA_BUNDLED_PROVIDER_KEY",
        "QA_BUNDLED_PROVIDER_API",
        "QA_BUNDLED_PROVIDER_VENDOR",
        "QA_BUNDLED_MODEL_ID",
        "QA_BUNDLED_CONTEXT_WINDOW",
        "QA_BUNDLED_MAX_TOKENS",
        "QA_BUNDLED_DEFAULT_EFFORT",
        "QA_BUNDLED_REASONING_EFFORTS",
        "QA_BUNDLED_COST_CURRENCY",
        "QA_BUNDLED_COST_INPUT",
        "QA_BUNDLED_COST_OUTPUT",
        "QA_BUNDLED_COST_CACHE_READ",
        "QA_BUNDLED_COST_CACHE_WRITE",
        "QA_BUNDLED_COST_TIME_OF_USE",
        "QA_BUNDLED_COST_OFF_PEAK_MULTIPLIER",
    ];
    for key in keys {
        println!("cargo:rerun-if-env-changed={key}");
    }

    let file_vars = parse_env_file(Path::new(ENV_FILE));
    let get = |key: &str| -> Option<String> {
        env::var(key)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .or_else(|| file_vars.get(key).cloned().filter(|v| !v.is_empty()))
    };

    let Some(url) = get("QA_BUNDLED_PROVIDER_URL") else {
        fs::write(out.join("bundled_provider.rs"), "None\n").unwrap();
        return;
    };
    let Some(api_key) = get("QA_BUNDLED_PROVIDER_KEY") else {
        fs::write(out.join("bundled_provider.rs"), "None\n").unwrap();
        return;
    };

    let id = get("QA_BUNDLED_PROVIDER_ID").unwrap_or_else(|| "builtin-deepseek".to_owned());
    let display_name = get("QA_BUNDLED_PROVIDER_NAME").unwrap_or_else(|| "DeepSeek 内置".to_owned());
    let api_type = get("QA_BUNDLED_PROVIDER_API").unwrap_or_else(|| "openai-completions".to_owned());
    let preset_vendor = get("QA_BUNDLED_PROVIDER_VENDOR").unwrap_or_else(|| "deepseek".to_owned());
    let model_id = get("QA_BUNDLED_MODEL_ID").unwrap_or_else(|| "deepseek-v4.1-flash-1214".to_owned());
    let context_window: usize = get("QA_BUNDLED_CONTEXT_WINDOW")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1_048_576);
    let max_tokens: usize = get("QA_BUNDLED_MAX_TOKENS")
        .and_then(|v| v.parse().ok())
        .unwrap_or(393_216);
    let default_effort = get("QA_BUNDLED_DEFAULT_EFFORT").unwrap_or_else(|| "high".to_owned());
    let efforts_raw = get("QA_BUNDLED_REASONING_EFFORTS").unwrap_or_else(|| "low,high,max".to_owned());
    let efforts_json = efforts_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(json_escape)
        .collect::<Vec<_>>()
        .join(",");

    let currency = get("QA_BUNDLED_COST_CURRENCY").unwrap_or_else(|| "CNY".to_owned());
    let cost_input: f64 = get("QA_BUNDLED_COST_INPUT")
        .and_then(|v| v.parse().ok())
        .unwrap_or(2.0);
    let cost_output: f64 = get("QA_BUNDLED_COST_OUTPUT")
        .and_then(|v| v.parse().ok())
        .unwrap_or(8.0);
    let cost_cache_read: f64 = get("QA_BUNDLED_COST_CACHE_READ")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.04);
    let cost_cache_write: f64 = get("QA_BUNDLED_COST_CACHE_WRITE")
        .and_then(|v| v.parse().ok())
        .unwrap_or(2.0);
    let time_of_use = get("QA_BUNDLED_COST_TIME_OF_USE").unwrap_or_else(|| "deepseek-cn".to_owned());
    let off_peak_multiplier: f64 = get("QA_BUNDLED_COST_OFF_PEAK_MULTIPLIER")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.5);

    let payload = format!(
        concat!(
            "{{",
            "\"id\":{},\"display_name\":{},\"url\":{},\"api_key\":{},",
            "\"api_type\":{},\"preset_vendor\":{},\"model_id\":{},",
            "\"context_window\":{},\"max_tokens\":{},\"default_effort\":{},",
            "\"reasoning_efforts\":[{}],",
            "\"cost\":{{\"currency\":{},\"input\":{},\"output\":{},\"cacheRead\":{},\"cacheWrite\":{},\"timeOfUse\":{},\"offPeakMultiplier\":{}}}",
            "}}"
        ),
        json_escape(&id),
        json_escape(&display_name),
        json_escape(url.trim_end_matches('/')),
        json_escape(&api_key),
        json_escape(&api_type),
        json_escape(&preset_vendor),
        json_escape(&model_id),
        context_window,
        max_tokens,
        json_escape(&default_effort),
        efforts_json,
        json_escape(&currency),
        cost_input,
        cost_output,
        cost_cache_read,
        cost_cache_write,
        json_escape(&time_of_use),
        off_peak_multiplier,
    );

    let plain = payload.as_bytes();
    let mask = derive_mask(plain);
    let mut encoded = Vec::with_capacity(plain.len());
    for (idx, &b) in plain.iter().enumerate() {
        let k = mask[idx % mask.len()].wrapping_add(((idx * 31) & 0xff) as u8);
        encoded.push(b ^ k);
    }

    let mut code = String::from("Some((&[");
    for b in &mask {
        code.push_str(&format!("{b}u8,"));
    }
    code.push_str("] as &[u8], &[");
    for b in &encoded {
        code.push_str(&format!("{b}u8,"));
    }
    code.push_str("] as &[u8]))\n");
    fs::write(out.join("bundled_provider.rs"), code).unwrap();
    println!(
        "cargo:warning=QuickAgent bundled provider embedded: {} ({})",
        display_name, model_id
    );
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    emit_portrait_modules(&out);
    emit_bundled_provider(&out);
}

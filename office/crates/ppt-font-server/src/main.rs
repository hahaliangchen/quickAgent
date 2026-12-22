use axum::{
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use fontdb::{Database, Source};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::fs;
use tower_http::cors::{Any, CorsLayer};

struct AppState {
    db: Database,
    face_count: usize,
}

fn build_app(shared_state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/health", get(get_health))
        .route("/api/fonts", get(get_fonts))
        .route("/api/font", get(get_font_file))
        .layer(cors)
        .with_state(shared_state)
}

#[tokio::main]
async fn main() {
    let mut db = Database::new();
    println!("Scanning system fonts...");
    db.load_system_fonts();
    let face_count = db.faces().count();
    println!("Scan complete. Found {} font faces.", face_count);

    let shared_state = Arc::new(AppState { db, face_count });
    let app = build_app(shared_state);

    let bind = std::env::var("BIND")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::var("PORT")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|port| format!("127.0.0.1:{}", port.trim()))
        })
        .unwrap_or_else(|| "127.0.0.1:8080".to_owned());
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .unwrap_or_else(|err| panic!("failed to bind {bind}: {err}"));
    println!(
        "Rust Font Backend running on http://{}",
        listener.local_addr().unwrap()
    );
    axum::serve(listener, app).await.unwrap();
}

async fn get_health(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(json!({
        "ok": true,
        "service": "ppt-font-server",
        "font_faces": state.face_count
    }))
}

async fn get_fonts(State(state): State<Arc<AppState>>) -> Json<Vec<String>> {
    let mut families = HashSet::new();
    for face in state.db.faces() {
        for (name, _lang) in &face.families {
            families.insert(name.clone());
        }
    }
    let mut families_vec: Vec<String> = families.into_iter().collect();
    families_vec.sort();
    Json(families_vec)
}

#[derive(Deserialize)]
struct FontQuery {
    family: String,
    weight: Option<u16>,
    italic: Option<bool>,
}

const CJK_SANS_FALLBACKS: &[&str] = &[
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "Source Han Sans CN",
    "WenQuanYi Micro Hei",
    "WenQuanYi Zen Hei",
    "Droid Sans Fallback",
    "Noto Serif CJK SC",
];

const CJK_SERIF_FALLBACKS: &[&str] = &[
    "Noto Serif CJK SC",
    "Source Han Serif SC",
    "Source Han Serif CN",
    "AR PL UMing CN",
    "AR PL UKai CN",
    "Noto Sans CJK SC",
    "WenQuanYi Zen Hei",
    "WenQuanYi Micro Hei",
    "Droid Sans Fallback",
];

fn fallback_families(requested: &str) -> Vec<&'static str> {
    let key = requested
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_lowercase();
    match key.as_str() {
        "微软雅黑"
        | "微软雅黑 light"
        | "microsoft yahei"
        | "microsoft yahei ui"
        | "黑体"
        | "simhei"
        | "等线"
        | "等线 light"
        | "dengxian"
        | "思源黑体"
        | "思源黑体 cn"
        | "pingfang sc"
        | "hiragino sans gb"
        | "华文黑体"
        | "stxihei"
        | "stheiti"
        | "幼圆"
        | "youyuan"
        | "方正黑体"
        | "方正兰亭黑"
        | "microsoft jhenghei"
        | "microsoft jhenghei ui"
        | "微軟正黑體"
        | "新細明體"
        | "細明體"
        | "pmingliu"
        | "mingliu"
        | "맑은 고딕"
        | "굴림"
        | "돋움" => CJK_SANS_FALLBACKS.to_vec(),
        "宋体"
        | "新宋体"
        | "simsun"
        | "nsimsun"
        | "仿宋"
        | "仿宋_gb2312"
        | "fangsong"
        | "fangsong_gb2312"
        | "楷体"
        | "楷体_gb2312"
        | "kaiti"
        | "kaiti_gb2312"
        | "华文宋体"
        | "stsong"
        | "华文仿宋"
        | "stfangsong"
        | "华文楷体"
        | "stkaiti"
        | "华文中宋"
        | "stzhongsong"
        | "思源宋体"
        | "思源宋体 cn"
        | "方正小标宋"
        | "方正小标宋简体" => CJK_SERIF_FALLBACKS.to_vec(),
        "calibri" | "calibri light" | "arial" | "arial black" | "segoe ui" | "helvetica"
        | "tahoma" | "verdana" | "baskerville old face" | "broadway" => {
            vec!["Liberation Sans", "DejaVu Sans", "Noto Sans", "Ubuntu"]
        }
        "times new roman" | "cambria" | "cambria math" | "georgia" | "garamond" => {
            vec!["Liberation Serif", "DejaVu Serif", "Noto Serif"]
        }
        "consolas" | "courier new" | "menlo" => {
            vec!["Liberation Mono", "DejaVu Sans Mono", "Ubuntu Mono"]
        }
        _ => {
            let has_cjk = requested.chars().any(|c| {
                matches!(
                    c,
                    '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{323AF}'
                )
            });
            if has_cjk {
                if key.contains("宋") || key.contains("楷") || key.contains("仿") {
                    CJK_SERIF_FALLBACKS.to_vec()
                } else {
                    CJK_SANS_FALLBACKS.to_vec()
                }
            } else {
                Vec::new()
            }
        }
    }
}

fn resolve_font_id(db: &Database, query: &FontQuery) -> Option<(fontdb::ID, String)> {
    let weight = fontdb::Weight(query.weight.unwrap_or(400));
    let style = if query.italic.unwrap_or(false) {
        fontdb::Style::Italic
    } else {
        fontdb::Style::Normal
    };
    let requested = query.family.trim();
    let direct = fontdb::Query {
        families: &[fontdb::Family::Name(requested)],
        weight,
        style,
        ..Default::default()
    };
    if let Some(id) = db.query(&direct) {
        return Some((id, requested.to_owned()));
    }
    for alias in fallback_families(requested) {
        let q = fontdb::Query {
            families: &[fontdb::Family::Name(alias)],
            weight,
            style,
            ..Default::default()
        };
        if let Some(id) = db.query(&q) {
            return Some((id, alias.to_owned()));
        }
    }
    None
}

async fn get_font_file(
    State(state): State<Arc<AppState>>,
    Query(query): Query<FontQuery>,
) -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(
        "Cache-Control",
        HeaderValue::from_static("public, max-age=3600"),
    );

    if let Some((id, resolved)) = resolve_font_id(&state.db, &query) {
        if let Ok(val) = HeaderValue::from_str(&resolved) {
            headers.insert("X-Resolved-Font-Family", val);
        }
        if let Some(face) = state.db.face(id) {
            let path_opt = match &face.source {
                Source::File(path) => Some(path.clone()),
                Source::SharedFile(path, _) => Some(path.clone()),
                _ => None,
            };

            if let Some(path) = path_opt {
                let content_type = match path.extension().and_then(|extension| extension.to_str()) {
                    Some("otf") => "font/otf",
                    Some("ttc") | Some("otc") => "font/collection",
                    Some("woff") => "font/woff",
                    Some("woff2") => "font/woff2",
                    _ => "font/ttf",
                };
                headers.insert("Content-Type", HeaderValue::from_static(content_type));
                match fs::read(&path).await {
                    Ok(bytes) => return (StatusCode::OK, headers, bytes).into_response(),
                    Err(e) => {
                        eprintln!("Failed to read font file at {:?}: {}", path, e);
                    }
                }
            } else if let Source::Binary(bytes) = &face.source {
                headers.insert("Content-Type", HeaderValue::from_static("font/ttf"));
                let data = bytes.as_ref().as_ref().to_vec();
                return (StatusCode::OK, headers, data).into_response();
            }
        }
    }

    (StatusCode::NOT_FOUND, "Font not found").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_chinese_aliases_map_to_linux_cjk_fallbacks() {
        assert!(fallback_families("微软雅黑").contains(&"Noto Sans CJK SC"));
        assert!(fallback_families("Microsoft YaHei").contains(&"Noto Sans CJK SC"));
        assert!(fallback_families("SimHei").contains(&"Noto Sans CJK SC"));
        assert!(fallback_families("宋体").contains(&"Noto Serif CJK SC"));
        assert!(fallback_families("SimSun").contains(&"Noto Serif CJK SC"));
        assert!(fallback_families("仿宋_GB2312").contains(&"Noto Serif CJK SC"));
        assert!(fallback_families("楷体").contains(&"Noto Serif CJK SC"));
    }
}

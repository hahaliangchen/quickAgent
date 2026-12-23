use axum::{
    Json, Router,
    extract::{Path, Query},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::workspace::global_workspace;

#[derive(Debug, Deserialize)]
pub struct ImageQuery {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub hud: Option<bool>,
    pub draft: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct TagQuery {
    pub filter: Option<String>,
}

pub fn router() -> Router {
    Router::new()
        .route("/agent/medical/state", get(get_state))
        .route("/agent/medical/action", post(post_action))
        .route("/agent/medical/viewport/{index}/image", get(get_viewport_image))
        .route("/agent/medical/viewport/{index}/rgba", get(get_viewport_rgba))
        .route("/agent/medical/series/{series_id}/thumbnail", get(get_series_thumb))
        .route("/agent/medical/tags/{series_id}/{slice}", get(get_tags))
}

async fn get_state() -> impl IntoResponse {
    Json(global_workspace().snapshot())
}

async fn post_action(Json(payload): Json<Value>) -> Response {
    let result = tokio::task::spawn_blocking(move || global_workspace().apply_action(payload))
        .await
        .map_err(|e| anyhow::anyhow!("medical action task join error: {e}"))
        .and_then(|r| r);
    match result {
        Ok(val) => (StatusCode::OK, Json(val)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn get_viewport_image(
    Path(index): Path<usize>,
    Query(q): Query<ImageQuery>,
) -> Response {
    let w = q.width.unwrap_or(512).clamp(64, 1536);
    let h = q.height.unwrap_or(512).clamp(64, 1536);
    let hud = q.hud.unwrap_or(false);
    let result = tokio::task::spawn_blocking(move || {
        global_workspace().render_viewport_png(index, w, h, hud)
    })
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
    .and_then(|r| r);
    match result {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn get_viewport_rgba(
    Path(index): Path<usize>,
    Query(q): Query<ImageQuery>,
) -> Response {
    let w = q.width.unwrap_or(512).clamp(64, 1536);
    let h = q.height.unwrap_or(512).clamp(64, 1536);
    let hud = q.hud.unwrap_or(false);
    let draft = q.draft.unwrap_or(false);
    let result = tokio::task::spawn_blocking(move || {
        global_workspace().render_viewport_rgba(index, w, h, hud, draft)
    })
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
    .and_then(|r| r);
    match result {
        Ok((rw, rh, rev, bytes)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
                (
                    header::HeaderName::from_static("x-medical-width"),
                    rw.to_string(),
                ),
                (
                    header::HeaderName::from_static("x-medical-height"),
                    rh.to_string(),
                ),
                (
                    header::HeaderName::from_static("x-medical-rev"),
                    rev.to_string(),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn get_series_thumb(Path(series_id): Path<String>) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        global_workspace().render_series_thumbnail_png(&series_id, 96)
    })
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
    .and_then(|r| r);
    match result {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn get_tags(
    Path((series_id, slice)): Path<(String, usize)>,
    Query(q): Query<TagQuery>,
) -> Response {
    let filter = q.filter;
    let result = tokio::task::spawn_blocking(move || {
        global_workspace().inspect_series_tags(&series_id, slice, filter.as_deref())
    })
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
    .and_then(|r| r);
    match result {
        Ok(tags) => (
            StatusCode::OK,
            Json(json!({ "count": tags.len(), "tags": tags })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

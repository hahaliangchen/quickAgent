//! Axum HTTP routes for SoulsMod Studio (`/api/soulsmod/*`).

use axum::{
    Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};

use crate::workspace::global_workspace;

pub fn router() -> Router {
    Router::new()
        .route("/api/soulsmod/state", get(get_state))
        .route("/api/soulsmod/action", post(post_action))
}

async fn get_state() -> Json<Value> {
    let snap = global_workspace().snapshot();
    Json(serde_json::to_value(snap).unwrap_or_else(|e| json!({ "error": e.to_string() })))
}

async fn post_action(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    match global_workspace().apply_action(body) {
        Ok(val) => (StatusCode::OK, Json(val)),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

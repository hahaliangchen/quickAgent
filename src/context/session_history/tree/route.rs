use crate::server::agent_service::AgentServiceState;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(serde::Deserialize, serde::Serialize)]
pub(crate) struct Page {
    tree_id: Option<String>,
    after_seq: Option<i64>,
    snapshot_seq: Option<i64>,
    limit: Option<usize>,
}

pub(crate) async fn get(
    State(state): State<AgentServiceState>,
    Path(task): Path<String>,
    Query(query): Query<Page>,
) -> Response {
    let mut args = json!(query);
    args["view"] = json!("tree");
    match super::super::read(state.workspace.root(), &task, &args).await {
        Ok(page) => Json(page).into_response(),
        Err(error) => {
            tracing::warn!(%error,"event tree read failed");
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"Cannot read this session tree snapshot"})),
            )
                .into_response()
        }
    }
}

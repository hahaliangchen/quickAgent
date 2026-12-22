//! Axum HTTP + WebSocket routes for the Retro NES Console (`/agent/nes/*`).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::ws::{Message as WsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::console::NesConsole;
use crate::pad_html::MOBILE_PAD_HTML;

static NEXT_WS_PEER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize)]
struct InputPayload {
    #[serde(default = "default_p1")]
    player: u8,
    #[serde(default = "default_source")]
    source: String,
    #[serde(default)]
    mask: u16,
}

fn default_p1() -> u8 {
    1
}
fn default_source() -> String {
    "local".into()
}

pub fn router() -> Router {
    Router::new().nest("/agent/nes", nes_router(crate::console::global_console().clone()))
}

pub fn nes_router(console: NesConsole) -> Router {
    let shared = Arc::new(console);
    Router::new()
        .route("/state", get(get_state))
        .route("/library", get(get_library))
        .route("/action", post(post_action))
        .route("/input", post(post_input))
        .route("/frame.png", get(get_frame_png))
        .route("/frame.rgba", get(get_frame_rgba))
        .route("/pad", get(get_mobile_pad))
        .route("/ws", get(ws_netplay))
        .with_state(shared)
}

async fn get_state(State(console): State<Arc<NesConsole>>) -> Json<Value> {
    Json(serde_json::to_value(console.snapshot()).unwrap_or_else(|_| json!({})))
}

async fn get_library(State(console): State<Arc<NesConsole>>) -> Json<Value> {
    let lib = tokio::task::spawn_blocking(move || console.library_snapshot())
        .await
        .unwrap_or_default();
    Json(serde_json::to_value(lib).unwrap_or_else(|_| json!({ "dir": null, "roms": [] })))
}

async fn post_action(
    State(console): State<Arc<NesConsole>>,
    Json(payload): Json<Value>,
) -> Response {
    match tokio::task::spawn_blocking(move || console.apply_action(payload)).await {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err.to_string() }))).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("nes worker error: {err}") })),
        )
            .into_response(),
    }
}

async fn post_input(
    State(console): State<Arc<NesConsole>>,
    Json(payload): Json<InputPayload>,
) -> Response {
    console.set_pad_source(payload.player, &payload.source, payload.mask);
    StatusCode::NO_CONTENT.into_response()
}

async fn get_frame_png(State(console): State<Arc<NesConsole>>) -> Response {
    match console.render_frame_png() {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

async fn get_frame_rgba(State(console): State<Arc<NesConsole>>) -> Response {
    let (seq, width, height, rgba) = console.latest_frame_rgba();
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (
                header::HeaderName::from_static("x-nes-frame-seq"),
                seq.to_string(),
            ),
            (
                header::HeaderName::from_static("x-nes-frame-width"),
                width.to_string(),
            ),
            (
                header::HeaderName::from_static("x-nes-frame-height"),
                height.to_string(),
            ),
        ],
        rgba.as_ref().clone(),
    )
        .into_response()
}

async fn get_mobile_pad() -> Html<&'static str> {
    Html(MOBILE_PAD_HTML)
}

async fn ws_netplay(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    State(console): State<Arc<NesConsole>>,
) -> Response {
    let player: u8 = q
        .get("player")
        .and_then(|s| s.parse::<u8>().ok())
        .map(|p| if p == 1 { 1 } else { 2 })
        .unwrap_or(2);
    ws.on_upgrade(move |socket| handle_ws_peer(socket, console, player))
}

async fn handle_ws_peer(socket: WebSocket, console: Arc<NesConsole>, initial_player: u8) {
    let peer_id = format!("ws:{}", NEXT_WS_PEER_ID.fetch_add(1, Ordering::Relaxed));
    let mut cur_player = initial_player;
    console.set_pad_source(cur_player, &peer_id, 0);

    let (mut sender, mut receiver) = socket.split();
    let mut rx_frames = console.subscribe_ws_frames();

    // Immediately push current frame so newly joined phone sees the game right away
    if let Ok(png) = console.render_frame_png() {
        let _ = sender.send(WsMsg::Binary(png.into())).await;
    }

    let send_task = tokio::spawn(async move {
        while let Ok(frame_png) = rx_frames.recv().await {
            if sender
                .send(WsMsg::Binary(frame_png.as_ref().clone().into()))
                .await
                .is_err()
            {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            WsMsg::Text(txt) => {
                if let Ok(val) = serde_json::from_str::<Value>(&txt) {
                    let p = val["player"]
                        .as_u64()
                        .map(|n| if n == 1 { 1 } else { 2 })
                        .unwrap_or(cur_player);
                    if p != cur_player {
                        console.remove_pad_source(cur_player, &peer_id);
                        cur_player = p;
                    }
                    let mask = val["mask"].as_u64().unwrap_or(0) as u16;
                    console.set_pad_source(cur_player, &peer_id, mask);
                }
            }
            WsMsg::Close(_) => break,
            _ => {}
        }
    }

    send_task.abort();
    console.remove_pad_source(cur_player, &peer_id);
}

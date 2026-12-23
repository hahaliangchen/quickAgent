use crate::{
    diagnostics::{self, Category, Phase},
    service::{Output, Service},
};
use axum::{
    Json, Router,
    body::{Bytes, HttpBody},
    extract::{DefaultBodyLimit, Path, Query, Request, State, rejection::JsonRejection},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, net::SocketAddr};
use uuid::Uuid;

pub fn router(state: Service) -> Router {
    Router::new()
        .route(
            "/api/health",
            get(|| async {
                Json(json!({"ok":true,"engine":"rust-db","drivers":["sqlite","mysql","postgres"]}))
            }),
        )
        .route("/api/connections", get(list).post(save))
        .route("/api/connections/test", post(test))
        .route("/api/connections/{id}", axum::routing::delete(delete))
        .route("/api/schema", get(schema))
        .route("/api/sqlite/attachment", post(attach))
        .route("/api/studio", post(studio))
        .route("/api/query", post(query))
        .route("/api/query/cancel", post(cancel_query))
        .route("/api/execute", post(execute))
        .route("/api/explain", post(explain))
        .route("/api/xlsx/export", post(export))
        .route("/api/xlsx/import", post(import))
        .layer(DefaultBodyLimit::max(46 * 1024 * 1024))
        .layer(middleware::from_fn(require_local_browser))
        .with_state(state)
}
async fn require_local_browser(req: Request, next: Next) -> Response {
    if req
        .headers()
        .get("sec-fetch-site")
        .is_some_and(|v| v == "cross-site")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}
async fn attach(State(s): State<Service>, headers: axum::http::HeaderMap, body: Bytes) -> Response {
    if headers
        .get(header::CONTENT_TYPE)
        .is_none_or(|t| t != "application/octet-stream")
    {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    response(s.attach(&body).map(Output::Json))
}
fn response(answer: anyhow::Result<Output>) -> Response {
    response_with_id(answer, None)
}
fn response_with_id(answer: anyhow::Result<Output>, id: Option<Uuid>) -> Response {
    match answer {
        Ok(Output::Json(mut value)) => {
            if let (Some(id), Some(object)) = (id, value.as_object_mut()) {
                object.insert("diagnostic_id".into(), json!(id));
            }
            ([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response()
        }
        Ok(Output::Xlsx(data)) => (
            [
                (
                    header::CONTENT_TYPE,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"query-result.xlsx\"",
                ),
                (header::CACHE_CONTROL, "no-store"),
            ],
            data,
        )
            .into_response(),
        Err(error) => {
            let message = format!("{error:#}").chars().take(1500).collect::<String>();
            let mut value = json!({"error":message});
            if let Some(id) = id {
                value["diagnostic_id"] = json!(id);
            }
            (
                StatusCode::BAD_REQUEST,
                [(header::CACHE_CONTROL, "no-store")],
                Json(value),
            )
                .into_response()
        }
    }
}
fn timed_response(answer: anyhow::Result<Output>, id: Option<Uuid>) -> Response {
    diagnostics::phase(Phase::Encode);
    let mut answer = response_with_id(answer, id);
    if let Some(id) = id {
        set_diagnostic_header(&mut answer, id);
    }
    diagnostics::response_bytes(answer.body().size_hint().exact());
    answer
}

fn set_diagnostic_header(answer: &mut Response, id: Uuid) {
    if let Ok(value) = header::HeaderValue::from_str(&id.to_string()) {
        answer.headers_mut().insert("x-db-diagnostic-id", value);
    }
}

async fn json_action(
    s: Service,
    action: &str,
    extracted: Result<Json<Value>, JsonRejection>,
) -> Response {
    let id = matches!(action, "query" | "execute" | "explain").then(|| {
        let supplied = extracted
            .as_ref()
            .ok()
            .and_then(|Json(body)| body.get("diagnostic_id"))
            .and_then(Value::as_str);
        diagnostics::request_id(supplied)
    });
    s.observe(action, id, async {
        let Json(mut body) = match extracted {
            Ok(body) => body,
            Err(rejection) => {
                diagnostics::fail(Category::InvalidRequest);
                diagnostics::phase(Phase::Encode);
                let mut answer = rejection.into_response();
                if let Some(id) = id {
                    set_diagnostic_header(&mut answer, id);
                }
                diagnostics::response_bytes(answer.body().size_hint().exact());
                return answer;
            }
        };
        let root = body
            .as_object_mut()
            .and_then(|map| map.remove("workspace_root"));
        if root.as_ref().is_some_and(|root| !root.is_string()) {
            diagnostics::fail(Category::InvalidRequest);
            return timed_response(Err(anyhow::anyhow!("workspace_root must be a string")), id);
        }
        let result = s
            .call_inner_with_id(
                action,
                root.as_ref().and_then(Value::as_str),
                body,
                false,
                id,
            )
            .await;
        timed_response(result, id)
    })
    .await
}

async fn cancel_query(
    State(s): State<Service>,
    extracted: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Json(body) = match extracted {
        Ok(body) => body,
        Err(rejection) => return rejection.into_response(),
    };
    let Some(id) = body
        .get("diagnostic_id")
        .and_then(Value::as_str)
        .and_then(diagnostics::parse_request_id)
    else {
        return response(Err(anyhow::anyhow!(
            "diagnostic_id must be a canonical UUID"
        )));
    };
    let status = s.cancel_query(id, body["allow_early"].as_bool().unwrap_or(false));
    response(Ok(Output::Json(
        json!({"diagnostic_id":id,"status":status}),
    )))
}

macro_rules! json_route {
    ($($path:ident=>$action:literal),*) => {$(
        async fn $path(State(s): State<Service>, body: Result<Json<Value>, JsonRejection>) -> Response {
            json_action(s, $action, body).await
        }
    )*};
}
json_route!(studio=>"studio_action",save=>"save_connection",test=>"test_connection",query=>"query",execute=>"execute",explain=>"explain",export=>"export_xlsx",import=>"import_xlsx");
async fn from_query(s: Service, action: &str, mut q: BTreeMap<String, String>) -> Response {
    let id = q.remove("diagnostic_id").as_deref().and_then(diagnostics::parse_request_id);
    s.observe(action, id, async {
        let root = q.remove("workspace_root");
        let pairs = q
            .into_iter()
            .map(|(k, v)| -> anyhow::Result<_> {
                let v = match k.as_str() {
                    "offset" | "limit" | "fragment_offset" => json!(v.parse::<usize>()?),
                    "include_ddl" | "include_workspace_sqlite" => json!(v.parse::<bool>()?),
                    _ => json!(v),
                };
                Ok((k, v))
            })
            .collect::<anyhow::Result<serde_json::Map<String, Value>>>();
        let result = match pairs {
            Ok(p) => {
                s.call_inner_with_id(action, root.as_deref(), Value::Object(p), false, id)
                    .await
            }
            Err(e) => {
                diagnostics::fail(Category::InvalidRequest);
                Err(e)
            }
        };
        timed_response(result, id)
    })
    .await
}
async fn list(State(s): State<Service>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    from_query(s, "list_connections", q).await
}
async fn schema(State(s): State<Service>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    from_query(s, "inspect_schema", q).await
}
async fn delete(
    State(s): State<Service>,
    Path(id): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Response {
    response(
        s.delete(q.get("workspace_root").map(String::as_str), &id)
            .map(Output::Json),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_query_can_be_cancelled_with_its_supplied_diagnostic_id() {
        use sqlx::Connection;

        let dir = tempfile::tempdir().unwrap();
        let mut conn = sqlx::SqliteConnection::connect_with(
            &sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.path().join("cancel.sqlite"))
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::query("CREATE TABLE example (id INTEGER PRIMARY KEY)")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();

        let service = Service::new().unwrap().with_test_diagnostics(dir.path());
        let id = Uuid::new_v4();
        let cancel_body = json!({"diagnostic_id":id});
        let job = tokio::spawn(query(
            State(service.clone()),
            Ok(Json(json!({
                "workspace_root": dir.path(),
                "sqlite_path": "cancel.sqlite",
                "diagnostic_id": id,
                "sql": "WITH RECURSIVE seq(x) AS (VALUES(0) UNION ALL SELECT x + 1 FROM seq WHERE x < 1000000000) SELECT sum(x) FROM seq",
            }))),
        ));
        let cancel = || cancel_query(State(service.clone()), Ok(Json(cancel_body.clone())));
        let as_json = async |response: Response| -> Value {
            let bytes = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            serde_json::from_slice(&bytes).unwrap()
        };
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let response = cancel().await;
                assert_eq!(response.status(), StatusCode::OK);
                assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
                let body = as_json(response).await;
                assert_eq!(body["diagnostic_id"], json!(id));
                if body["status"] == "registered" {
                    break;
                }
                assert_eq!(body["status"], "finished");
                assert!(
                    !job.is_finished(),
                    "query unexpectedly finished before cancellation"
                );
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let response = tokio::time::timeout(std::time::Duration::from_secs(3), job)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response.headers()["x-db-diagnostic-id"].to_str().unwrap(),
            id.to_string()
        );
        let body = as_json(response).await;
        assert_eq!(body["error"], "query cancelled");
        assert_eq!(body["diagnostic_id"], json!(id));
        assert_eq!(as_json(cancel().await).await["status"], "finished");
        let invalid =
            cancel_query(State(service), Ok(Json(json!({"diagnostic_id":"invalid"})))).await;
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn explain_error_keeps_client_diagnostic_id() {
        let service = Service::new().unwrap();
        let id = Uuid::new_v4();
        let result = json_action(
            service,
            "explain",
            Ok(Json(json!({"diagnostic_id":id, "sql":""}))),
        )
        .await;
        assert_eq!(result.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            result.headers()["x-db-diagnostic-id"].to_str().unwrap(),
            id.to_string()
        );
        let bytes = axum::body::to_bytes(result.into_body(), 8192)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["diagnostic_id"],
            json!(id)
        );
    }

    #[tokio::test]
    async fn query_and_execute_responses_can_carry_a_diagnostic_id() {
        let id = Uuid::new_v4();
        for (answer, status) in [
            (Ok(Output::Json(json!({"rows":[]}))), StatusCode::OK),
            (
                Err(anyhow::anyhow!("invalid request")),
                StatusCode::BAD_REQUEST,
            ),
        ] {
            let answer = timed_response(answer, Some(id));
            assert_eq!(answer.status(), status);
            assert_eq!(
                answer.headers()["x-db-diagnostic-id"].to_str().unwrap(),
                id.to_string()
            );
            let body = axum::body::to_bytes(answer.into_body(), 1024)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["diagnostic_id"],
                json!(id)
            );
        }
    }
}

pub async fn serve() -> anyhow::Result<()> {
    let raw = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:41902".into());
    let address: SocketAddr = raw.parse()?;
    anyhow::ensure!(
        address.ip().is_loopback(),
        "BIND must be a loopback address"
    );
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("db-server listening on http://{}", listener.local_addr()?);
    axum::serve(listener, router(Service::new()?)).await?;
    Ok(())
}

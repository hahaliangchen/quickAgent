use super::super::*;
use tokio_util::sync::CancellationToken;

#[test]
fn compact_only_tool_results_on_all_request_formats() {
    let large = "原始结果🚲".repeat(2400);
    let mut cases = [
        (
            json!({"messages":[{"role":"system","content":"system"},{"role":"user","content":large},{"role":"tool","tool_call_id":"a","content":large}]}),
            "/messages/2/content",
        ),
        (
            json!({"instructions":"system","input":[{"type":"function_call_output","call_id":"b","output":large}]}),
            "/input/0/output",
        ),
        (
            json!({"system":[{"type":"text","text":"system"}],"messages":[{"role":"user","content":[{"type":"tool_result","content":[{"type":"text","text":large}]}]}]}),
            "/messages/0/content/0/content/0/text",
        ),
        (
            json!({"systemInstruction":{"parts":[{"text":"system"}]},"contents":[{"parts":[{"functionResponse":{"response":{"output":large}}}]}]}),
            "/contents/0/parts/0/functionResponse/response/output",
        ),
    ];
    for (body, path) in &mut cases {
        assert_eq!(super::prepare(body, false), 0);
        assert_eq!(body.pointer(path).unwrap(), &large);
        assert!(body.to_string().contains("[Recovery]"));
        assert_eq!(super::prepare(body, true), 1);
        let text = body.pointer(path).unwrap().as_str().unwrap();
        assert!(text.contains("bytes omitted") && text.len() < 8192);
    }
    assert_eq!(cases[0].0["messages"][1]["content"], large);
    assert_eq!(cases[0].0["messages"][2]["tool_call_id"], "a");
}

// Use the actual stream decoder and request loop, not synthetic error strings.
async fn exercise(failures: usize, cancel_after_first: bool) {
    use axum::{Json, Router, routing::post};
    use std::sync::{Arc, Mutex};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let received = calls.clone();
    let cancel = CancellationToken::new();
    let signal = cancel.clone();
    let router = Router::new().fallback(post(move |Json(request): Json<Value>| {
        let received = received.clone();
        let signal = signal.clone();
        async move {
            let attempt = {
                let mut requests = received.lock().unwrap();
                requests.push(request);
                requests.len()
            };
            let delta = if attempt > failures {
                json!({"content":"recovered"})
            } else if attempt == 2 {
                json!({"content":"xyz".repeat(2048)})
            } else {
                json!({"tool_calls":[{"index":0,"id":"discard-me","type":"function","function":{"name":"run_js","arguments":"abc".repeat(2048)}}]})
            };
            let data = json!({"choices":[{"index":0,"delta":delta,"finish_reason":null}]});
            if cancel_after_first { signal.cancel(); }
            let done = json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
            // Send a visible delta first, in a separate chunk. Otherwise a failure
            // on the very first chunk also passes the old pre-output retry policy.
            let first = json!({"choices":[{"index":0,"delta":{"content":"partial"},"finish_reason":null}]});
            let payload = format!("data: {data}\n\ndata: {done}\n\ndata: [DONE]\n\n");
            let stream = futures::stream::unfold((attempt <= failures, Some(payload)), move |(prefix, payload)| {
                let first = first.clone();
                async move {
                    if prefix {
                        return Some((Ok::<_,std::io::Error>(format!("data: {first}\n\n")),(false,payload)));
                    }
                    let payload = payload?;
                    tokio::time::sleep(Duration::from_millis(12)).await;
                    Some((Ok(payload),(false,None)))
                }
            });
            ([("content-type","text/event-stream")],axum::body::Body::from_stream(stream))
        }
    }));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let root = std::env::temp_dir().join(format!("recover-{}", agent_service::uuid_like()));
    std::fs::create_dir_all(&root).unwrap();
    let conn = agent_service::open_db(&root).unwrap();
    conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('t','hello','test-model','running',0,0)",[]).unwrap();
    let state = agent_service::tests::test_state(&root, addr);
    let s = Session {
        state: &state,
        task: "t",
        model: "test-model",
        turn: 1,
        cancel: &cancel,
        scope: "main".into(),
        parent: None,
        agent_id: None,
        task_node_id: None,
        plugin: None,
        ban_execution: false,
        input_budget: 100_000,
    };
    let body = json!({"model":"test-model","stream":true,"messages":[
        {"role":"system","content":"system"}, {"role":"user","content":"continue"},
        {"role":"assistant","tool_calls":[{"id":"completed","type":"function","function":{"name":"run_js","arguments":"{}"}}]},
        {"role":"tool","tool_call_id":"completed","content":"receipt".repeat(2000)}]});
    let result = send_model_request(&s, None, body, "step_1_4", 4, "agent", None, None).await;
    server.abort();
    let requests = calls.lock().unwrap();
    let retries: usize = conn
        .query_row(
            "SELECT count(*) FROM agent_task_events WHERE kind='model/retry'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if cancel_after_first {
        assert!(result.is_err());
        assert_eq!((requests.len(), retries), (1, 0));
    } else {
        let counts: (usize,usize,usize) = conn.query_row(
            "SELECT count(*) FILTER (WHERE kind='assistant/delta' AND json_extract(data,'$.reset')=1),
                    count(*) FILTER (WHERE kind='assistant/delta' AND json_extract(data,'$.text')='partial'),
                    count(*) FILTER (WHERE kind='tool/call') FROM agent_task_events",
            [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).unwrap();
        assert_eq!(counts, (failures.min(3), failures.min(3), 0));
        if failures >= 3 {
            let err = result.err().expect("must stop after three attempts");
            assert_eq!(
                crate::model::model_stream::stream_error_code(&err),
                Some("REPETITION_LOOP")
            );
            assert!(err.to_string().contains("切换模型"));
        } else {
            let reply = result.unwrap();
            assert_eq!(reply.content, "recovered");
            assert!(reply.tool_calls.is_empty());
        }
        assert_eq!(
            (requests.len(), retries),
            ((failures + 1).min(3), failures.min(2))
        );
        for (i, req) in requests.iter().enumerate() {
            assert_eq!(req["messages"][2]["tool_calls"][0]["id"], "completed");
            assert!(!req.to_string().contains("discard-me"));
            assert_eq!(req.to_string().contains("bytes omitted"), i == 2);
        }
    }
    drop(conn);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn repetition_retry_recovers_and_bounds_attempts() {
    exercise(1, false).await;
    exercise(2, false).await;
    exercise(3, false).await;
    exercise(1, true).await;
}

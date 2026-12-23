use super::*;
use iced::Size;
use serde_json::json;

fn event(seq: i64, time: i64, kind: &str, data: serde_json::Value) -> AgentEventItem {
    AgentEventItem {
        seq,
        time,
        event_type: kind.into(),
        data,
    }
}

#[test]
fn session_metrics_match_after_switch_prepend_duplicate_delta_and_rewind() {
    let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
    let id = "long".to_owned();
    let usage = |seq, time, amount| {
        event(
            seq,
            time,
            "context/usage",
            json!({
                "actor":"agent", "source":"provider_usage", "cost_amount":amount, "cost_currency":"USD",
                "estimated_input_tokens":100,"input_budget":1000,"cached_tokens":75
            }),
        )
    };
    let older = vec![
        event(
            1,
            100,
            "context/usage",
            json!({"cost_currency":"CNY","cost_amount":0.5}),
        ),
        event(
            2,
            1000,
            "user/message",
            json!({"turn":2,"text":"long turn"}),
        ),
        usage(3, 2_000, 3.54),
    ];
    let tail = vec![
        event(300, 759_000, "step/start", json!({"turn":2})),
        usage(301, 1_280_000, 3.19),
        event(302, 1_290_000, "turn/end", json!({"turn":2})),
        event(303, 1_295_000, "blueprint/archivist_status", json!({})),
    ];
    let all = [older.clone(), tail.clone()].concat();
    let _ = app.update(Message::SelectTask(id.clone()));
    let _ = app.update(Message::TaskEventsLoaded {
        task_id: id.clone(),
        events: all.clone(),
    });
    let expected = app.state.cached_context.unwrap();
    assert_eq!(
        expected.formatted_session_cost().as_deref(),
        Some("¥0.50 / $6.73")
    );
    let page = EventsPage {
        events: tail,
        metrics: Some(HistoryMetrics {
            turn_start_time: Some(1000),
            turn_end_time: Some(1_290_000),
            context: Some(expected),
        }),
        has_more: true,
        oldest_seq: Some(300),
        high_water: Some(303),
        reset: false,
    };
    let _ = app.update(Message::SelectTask("other".into()));
    let _ = app.update(Message::TaskEventsPageLoaded {
        task_id: id.clone(),
        page: page.clone(),
    });
    assert!(app.state.cached_context.is_none());
    let _ = app.update(Message::SelectTask(id.clone()));
    app.state.code_chat.open = true;
    app.state.code_chat.task_id = Some(id.clone());
    let _ = app.update(Message::TaskEventsPageLoaded {
        task_id: id.clone(),
        page: page.clone(),
    });
    assert_eq!(app.state.events.head, Some(300));
    assert_eq!(app.state.events.turn_start_time, Some(1000));
    assert_eq!(app.state.events.turn_end_time, Some(1_290_000));
    assert_eq!(
        app.state.code_chat.cached_context.unwrap().input_tokens,
        200
    );
    let _ = app.update(Message::EarlierTaskEventsLoaded {
        task_id: id.clone(),
        page: EventsPage {
            events: older,
            ..Default::default()
        },
    });
    let ctx = app.state.cached_context.unwrap();
    assert_eq!(
        ctx.formatted_session_cost(),
        expected.formatted_session_cost()
    );
    assert_eq!(ctx.input_tokens, 200);
    assert_eq!(ctx.cache_hit_rate, Some(75));
    for _ in 0..2 {
        let _ = app.update(Message::TaskEventsDelta {
            task_id: id.clone(),
            task: None,
            reset: false,
            high_water: Some(305),
            events: vec![
                event(304, 1_400_000, "turn/start", json!({"turn":3})),
                usage(305, 1_410_000, 0.25),
            ],
        });
    }
    let _ = app.update(Message::TaskEventsPageLoaded {
        task_id: id.clone(),
        page,
    });
    assert_eq!(app.state.events.turn_start_time, Some(1_400_000));
    assert_eq!(app.state.events.turn_end_time, None);
    assert_eq!(
        app.state
            .cached_context
            .unwrap()
            .formatted_session_cost()
            .as_deref(),
        Some("¥0.50 / $6.98")
    );
    let _ = app.update(Message::TaskEventsDelta {
        task_id: id,
        task: None,
        reset: true,
        high_water: Some(1),
        events: vec![all[0].clone()],
    });
    assert_eq!(
        app.state
            .cached_context
            .unwrap()
            .formatted_session_cost()
            .as_deref(),
        Some("¥0.50")
    );
    assert_eq!(app.state.events.turn_start_time, None);
}

#[test]
fn session_metrics_legacy_pages_recover_boundaries_and_count_only_unseen_usage() {
    let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
    app.state.apply_chat_events(vec![
        event(3, 500, "context/usage", json!({"cost_usd":1.0})),
        event(4, 600, "turn/end", json!({})),
    ]);
    assert!(app.state.events.turn_start_time.is_none());
    let earlier = vec![
        event(1, 100, "turn/start", json!({})),
        event(2, 300, "context/usage", json!({"cost_usd":2.0})),
    ];
    for _ in 0..2 {
        app.state
            .prepend_earlier_chat_events(earlier.clone(), false, Some(1));
    }
    assert_eq!(app.state.events.turn_start_time, Some(100));
    assert_eq!(app.state.events.turn_end_time, Some(600));
    let ctx = app.state.cached_context.unwrap();
    assert_eq!(ctx.formatted_session_cost().as_deref(), Some("$3.00"));
    assert_eq!(ctx.formatted_latest_cost().as_deref(), Some("$1.00"));
}

use super::{
    impact::{self, ImpactQuery},
    model::*,
    observer_blueprint::*,
    package::{graph_view, playbook_view},
    store::Store,
    verify,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[tokio::test]
#[ignore = "Playwright starts this isolated loopback fixture"]
async fn blueprint_playwright_fixture() -> anyhow::Result<()> {
    let root = Workspace::new();
    let mut source = "// fixture\n".repeat(15);
    source.push_str("export function onSubmit() { return 'blueprint fixture' }\n");
    fs::write(root.0.join("app.ts"), source)?;
    anyhow::ensure!(
        std::env::var_os("GROW_CONFIG_DIR").is_some(),
        "isolated config is required"
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let workspace = std::sync::Arc::new(crate::tools::Workspace::new(root.0.clone())?);
    println!(
        "BLUEPRINT_E2E_READY {}",
        serde_json::json!({"url":format!("http://{}",listener.local_addr()?),"root":root.0})
    );
    crate::server::ai_proxy::run(
        listener,
        &crate::server::ai_proxy::config_dir().join("config.yml"),
        workspace,
    )
    .await
}

struct Workspace(std::path::PathBuf);
impl Workspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "blueprint-test-{}",
            crate::server::agent_service::uuid_like()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn open(&self) -> Store {
        Store::open(&self.0).unwrap()
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn update(store: &Store, payload: Value) {
    store
        .upsert_entities(serde_json::from_value(payload).unwrap())
        .unwrap();
}
fn graph(store: &Store, id: &str, payload: Value) -> BlueprintGraph {
    store
        .upsert_graph(id, serde_json::from_value(payload).unwrap())
        .unwrap()
}
fn entity(id: &str, kind: &str) -> Value {
    json!({"id":id,"name":id,"kind":kind,"ports":[{"id":"p","name":"port","direction":"both","kind":"method"}]})
}
fn edge(id: &str, from: &str, to: &str) -> Value {
    json!({"id":id,"source_entity":from,"source_port":"p","target_entity":to,"target_port":"p","relation":"calls","severity":"critical","invariant":"keep guard"})
}
#[test]
fn blueprint_crud_preserves_layout_and_cascades_port_and_entity_removal() {
    let root = Workspace::new();
    let store = root.open();
    update(
        &store,
        json!({"entities":[entity("ui","trigger_ui"),entity("db","store")]}),
    );
    graph(
        &store,
        "save",
        json!({"nodes":[{"entity_id":"ui","x":45,"y":90},{"entity_id":"db"}]}),
    );
    store
        .save_layout(
            "save",
            serde_json::from_value(json!([{"entity_id":"ui","x":250,"y":185}])).unwrap(),
        )
        .unwrap();
    let g = graph(
        &store,
        "save",
        json!({"nodes":[{"entity_id":"ui"},{"entity_id":"db"}],"edges":[edge("a","ui","db")]}),
    );
    assert_eq!((g.nodes[0].x, g.nodes[0].y), (Some(250.), Some(185.)));
    assert!(g.nodes[1].x.unwrap() > g.nodes[0].x.unwrap());
    assert!(
        graph_view(&store, "save", false).unwrap()["graph"]
            .get("nodes")
            .is_none()
    );
    for file in ["manifest.json", "entities.json", "graphs/save.json"] {
        assert!(
            root.0.join(".quickagent/blueprint").join(file).is_file(),
            "{file}"
        );
    }
    let raw = fs::read_to_string(root.0.join(".quickagent/blueprint/manifest.json")).unwrap();
    assert!(raw.starts_with("{\n  \"graphs\""));
    drop(store);
    let store = root.open();
    assert_eq!(store.graph("save").unwrap().unwrap().edges.len(), 1);
    let mut ui = entity("ui", "trigger_ui");
    ui["ports"][0]["id"] = json!("new");
    update(&store, json!({"entities":[ui.clone()]}));
    assert_eq!(store.entities().unwrap().entities[1].ports.len(), 2);
    update(&store, json!({"entities":[ui],"replace_ports":true}));
    assert!(store.graph("save").unwrap().unwrap().edges.is_empty());
    update(&store, json!({"remove_entity_ids":["db"]}));
    assert_eq!(store.graph("save").unwrap().unwrap().nodes.len(), 1);
    store.delete_graph("save").unwrap();
    assert!(store.graph("save").unwrap().is_none());
    assert!(store.manifest().unwrap().unwrap().graphs.is_empty());
}
fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}
#[test]
fn blueprint_verify_distinguishes_matching_moved_changed_and_missing_anchors() {
    let root = Workspace::new();
    git(&root.0, &["init", "-q"]);
    fs::write(
        root.0.join("src.rs"),
        "fn stable() {}\nfn moved() {}\nfn removed() {}\n",
    )
    .unwrap();
    fs::write(root.0.join("deleted.rs"), "fn gone() {}\n").unwrap();
    git(&root.0, &["add", "."]);
    git(
        &root.0,
        &[
            "-c",
            "user.name=Blueprint",
            "-c",
            "user.email=blueprint@example.test",
            "commit",
            "-qm",
            "baseline",
        ],
    );
    let baseline = git(&root.0, &["rev-parse", "HEAD"]);
    fs::write(
        root.0.join("src.rs"),
        format!("fn stable() {{}}\n{}fn moved() {{}}\n", "\n".repeat(11)),
    )
    .unwrap();
    git(&root.0, &["add", "src.rs"]);
    git(
        &root.0,
        &[
            "-c",
            "user.name=Blueprint",
            "-c",
            "user.email=blueprint@example.test",
            "commit",
            "-qm",
            "move symbol",
        ],
    );
    fs::remove_file(root.0.join("deleted.rs")).unwrap();
    let store = root.open();
    let ports = [("ok",Some("stable"),1),("moved",Some("moved"),2),("range",None,1),("removed",Some("removed"),3)]
        .map(|(id,symbol,line)| json!({"id":id,"name":id,"direction":"both","kind":"method","symbol":symbol,"line_start":line}));
    update(
        &store,
        json!({"last_synced_commit":baseline,"entities":[{"id":"source","name":"Source","kind":"service","file_path":"src.rs","ports":ports},{"id":"gone","name":"Gone","kind":"service","file_path":"deleted.rs","ports":entity("gone","service")["ports"]}]}),
    );
    graph(&store, "save", json!({"nodes":[{"entity_id":"source"}]}));
    let manifest = store.manifest().unwrap().unwrap();
    let report = verify::verify(
        &store,
        Some(&manifest),
        &store.entities().unwrap().entities,
        &store.all_graphs(&manifest).unwrap(),
        &store.all_playbooks(&manifest).unwrap(),
    );
    assert_eq!(
        (report.ok_ports, report.drifted_ports, report.missing_ports),
        (1, 2, 2)
    );
    assert_eq!(
        report.entities["source"].ports["moved"].suggested_line,
        Some(13)
    );
    assert_eq!(report.entities["gone"].status, PortStatus::Missing);
    assert_eq!(report.changed_files, ["deleted.rs", "src.rs"]);
    assert_eq!(report.affected_graphs, ["save"]);
    assert!(report.stale);
    assert_eq!(
        verify::read_source_snippet(&store, "src.rs", 13, 13, 0)
            .unwrap()
            .lines[0]
            .line,
        13
    );
}
#[test]
fn blueprint_impact_walks_both_directions_across_canvases() {
    let root = Workspace::new();
    let store = root.open();
    update(
        &store,
        json!({"entities":[entity("ui","trigger_ui"),entity("service","service"),entity("db","store"),entity("test","test_guard")]}),
    );
    graph(
        &store,
        "ui",
        json!({"invariants":["keep guard","canvas rule"],"nodes":[{"entity_id":"ui"},{"entity_id":"service"}],"edges":[edge("a","ui","service")]}),
    );
    graph(
        &store,
        "backend",
        json!({"nodes":[{"entity_id":"service"},{"entity_id":"db"},{"entity_id":"test"}],"edges":[edge("b","service","db"),edge("c","db","test")]}),
    );
    let query = || ImpactQuery {
        entity_id: Some("service".into()),
        file_path: None,
        port_id: Some("p".into()),
        depth: None,
    };
    let report = impact::impact(&store, query()).unwrap();
    assert_eq!(report.matches[0].graphs, ["backend", "ui"]);
    assert_eq!(report.upstream[0].entity_id, "ui");
    assert_eq!(report.downstream[0].entity_id, "db");
    assert_eq!(report.test_guards[0].id, "test");
    assert_eq!(report.invariants.len(), 2);
    assert_eq!(report.invariants[0].severity, Severity::Critical);
    assert!(
        impact::impact(
            &store,
            ImpactQuery {
                depth: Some(1),
                ..query()
            }
        )
        .unwrap()
        .test_guards
        .is_empty()
    );
}
#[test]
fn blueprint_checks_paths_and_does_not_initialize_on_read() {
    let root = Workspace::new();
    assert!(super::workspace_blueprint_hint(&root.0).is_none());
    {
        let store = root.open();
        assert!(
            store
                .upsert_graph("../invalid", GraphUpdate::default())
                .is_err()
        );
        assert!(verify::read_source_snippet(&store, "../../outside.txt", 1, 1, 0).is_err());
        assert!(store.manifest().unwrap().is_none());
        assert!(!root.0.join(".quickagent").exists());
        graph(&store, "api", json!({"entry_kind":"service_api"}));
    }
    let hint = super::workspace_blueprint_hint(&root.0).unwrap();
    assert!(hint.contains("1 graphs") && hint.lines().count() == 1);
}
#[cfg(unix)]
#[test]
fn blueprint_refuses_out_of_scope_symlinks() {
    let root = Workspace::new();
    let outside = Workspace::new();
    fs::write(outside.0.join("marker.txt"), "outside workspace").unwrap();
    std::os::unix::fs::symlink(&outside.0, root.0.join("link")).unwrap();
    std::os::unix::fs::symlink(&outside.0, root.0.join(".quickagent")).unwrap();
    let store = root.open();
    assert!(store.source("link/marker.txt").is_err());
    assert!(store.upsert_graph("test", GraphUpdate::default()).is_err());
    assert!(!outside.0.join("blueprint").exists());
}
#[test]
fn blueprint_projects_endpoint_reports_unbuilt_synced_and_stale() {
    let unbuilt = Workspace::new();
    let built = Workspace::new();
    let stale = Workspace::new();
    fs::write(built.0.join("app.ts"), "export function okFn() {}\n").unwrap();
    fs::write(stale.0.join("app.ts"), "export function missingLater() {}\n").unwrap();
    {
        let s = built.open();
        s.upsert_entities(
            serde_json::from_value(json!({"entities":[{
                "id":"ui.app","name":"App","kind":"trigger_ui","file_path":"app.ts",
                "ports":[{"id":"p1","name":"ok","direction":"out","kind":"event","symbol":"okFn","line_start":1,"line_end":1}]
            }]})).unwrap(),
        ).unwrap();
        graph(&s, "main", json!({"entry_kind":"ui_page","nodes":[{"entity_id":"ui.app"}]}));
    }
    {
        let s = stale.open();
        s.upsert_entities(
            serde_json::from_value(json!({"entities":[{
                "id":"ui.app","name":"App","kind":"trigger_ui","file_path":"app.ts",
                "ports":[{"id":"p1","name":"gone","direction":"out","kind":"event","symbol":"missingLater","line_start":1,"line_end":1}]
            }]})).unwrap(),
        ).unwrap();
        graph(&s, "main", json!({"entry_kind":"ui_page","nodes":[{"entity_id":"ui.app"}]}));
        fs::write(stale.0.join("app.ts"), "export function renamed() {}\n").unwrap();
    }
    let parsed = super::routes::scan_project_statuses(vec![
        unbuilt.0.clone(),
        built.0.clone(),
        stale.0.clone(),
        built.0.clone(),
    ]);
    let items = parsed["projects"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["status"], "unbuilt");
    assert_eq!(items[0]["exists"], false);
    assert!(!unbuilt.0.join(".quickagent").exists());
    assert_eq!(items[1]["status"], "synced");
    assert_eq!(items[1]["graph_count"], 1);
    assert!(items[1]["updated_at"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(items[2]["status"], "stale");
    assert_eq!(items[2]["missing_ports"], 1);
}

#[test]
fn blueprint_playbook_crud_and_anchor_drift_verification() {
    let root = Workspace::new();
    git(&root.0, &["init", "-q"]);
    fs::write(root.0.join("src.rs"), "pub fn run() {}\n").unwrap();
    fs::write(root.0.join("gone.rs"), "pub fn legacy() {}\n").unwrap();
    git(&root.0, &["add", "."]);
    git(
        &root.0,
        &[
            "-c",
            "user.name=Blueprint",
            "-c",
            "user.email=blueprint@example.test",
            "commit",
            "-qm",
            "baseline",
        ],
    );
    let baseline = git(&root.0, &["rev-parse", "HEAD"]);
    {
        let store = root.open();

        // Upsert playbook and verify manifest/file/view
        let created = store
            .upsert_playbook(
                "release-path",
                serde_json::from_value(json!({
                    "title": "桌面端打包最短路径",
                    "trigger": "修改后端并重启桌面端前",
                    "summary": "省去试错，直接构建带 daily-report 的 Release 并同步二进制",
                    "code": "// 1. cargo build --release --features internal-daily-report\n// 2. sync desktop binaries",
                    "anchor_files": ["src.rs", "gone.rs"],
                    "related_graphs": ["main"],
                    "verify_commands": ["cargo test -- blueprint"],
                    "environment": ["201 验证端口 18133 必须使用 venv/bin/python (3.12)"],
                    "pitfalls": ["不要漏掉 internal-daily-report feature"],
                    "source_tasks": ["task-123"],
                    "last_synced_commit": baseline
                }))
                .unwrap(),
            )
            .unwrap();
        assert_eq!(created.id, "release-path");
        assert_eq!(created.anchor_files, ["gone.rs", "src.rs"]);
        assert!(
            root.0
                .join(".quickagent/blueprint/playbooks/release-path.json")
                .is_file()
        );

        // Clean baseline -> ok
        let view = playbook_view(&store, "release-path").unwrap();
        assert_eq!(view["status"]["status"], "ok");

        // Modify one anchor -> drifted
        fs::write(root.0.join("src.rs"), "pub fn run() { /* changed */ }\n").unwrap();
        let manifest = store.manifest().unwrap().unwrap();
        let report = verify::verify(
            &store,
            Some(&manifest),
            &[],
            &[],
            &store.all_playbooks(&manifest).unwrap(),
        );
        assert_eq!(report.drifted_playbooks, 1);
        assert_eq!(report.missing_playbooks, 0);
        assert_eq!(report.affected_playbooks, ["release-path"]);
        assert_eq!(report.playbooks["release-path"].status, PortStatus::Drifted);
        assert_eq!(report.playbooks["release-path"].changed_files, ["src.rs"]);
        assert!(report.stale);

        // Delete another anchor -> missing
        fs::remove_file(root.0.join("gone.rs")).unwrap();
        let view_missing = playbook_view(&store, "release-path").unwrap();
        assert_eq!(view_missing["status"]["status"], "missing");
        assert_eq!(view_missing["status"]["missing_files"], json!(["gone.rs"]));

        // Reject invalid path traversal in anchor_files
        assert!(
            store
                .upsert_playbook(
                    "bad",
                    serde_json::from_value(json!({"anchor_files": ["../outside.rs"]})).unwrap(),
                )
                .is_err()
        );
    }

    // Hint & tail reminders & project scanner reopen Store internally, so run after dropping store guard.
    let hint = super::workspace_blueprint_hint(&root.0).unwrap();
    assert!(hint.contains("0 graphs, 1 playbooks") && hint.lines().count() == 1);
    let tail = super::workspace_blueprint_tail(&root.0).unwrap();
    assert!(tail.contains("Blueprint Environment & Pitfall Reminders"), "{tail}");
    assert!(tail.contains("201 验证端口 18133 必须使用 venv/bin/python (3.12)"), "{tail}");
    assert!(tail.contains("不要漏掉 internal-daily-report feature"), "{tail}");
    assert!(tail.contains("cargo test -- blueprint"), "{tail}");

    let scan = super::routes::scan_project_statuses(vec![root.0.clone()]);
    let item = &scan["projects"][0];
    assert_eq!(item["playbook_count"], 1);
    assert_eq!(item["missing_playbooks"], 1);
    assert_eq!(item["status"], "stale");

    // Delete playbook cleans up file & manifest
    {
        let store = root.open();
        store.delete_playbook("release-path").unwrap();
        assert!(store.playbook("release-path").unwrap().is_none());
        assert!(store.manifest().unwrap().unwrap().playbooks.is_empty());
    }
}

#[test]
fn blueprint_inspect_session_aggregates_sqlite_dossier() {
    let root = Workspace::new();
    let conn = crate::server::agent_service::open_db(&root.0).unwrap();
    conn.execute(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,provider_name)
         VALUES ('task-panoramic','Deploy 201 isolation without touching prod 7002','gpt-6.2-sol','completed',1000,61000,'subapi')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_session_meta(task_id,title,workspace) VALUES ('task-panoramic','201 隔离部署','/repo/rag-go')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_task_plans(task_id,turn,steps_json,updated_at) VALUES ('task-panoramic',1,?1,2000)",
        [json!([{"id":"s1","title":"Deploy 201","status":"done"}]).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_task_pinned_facts(task_id,turn,facts_json,updated_at) VALUES ('task-panoramic',1,?1,2000)",
        [json!(["18133 uses Python 3.12 venv"]).to_string()],
    )
    .unwrap();
    let events = [
        (1, "step/start", json!({"step":1})),
        (2, "program/start", json!({"step":1,"source":"io.edit(...)"})),
        (3, "tool/call", json!({"step":1,"callId":"c1","name":"apply_edits","arguments":json!({"files":[{"path":"test_kg.py"}]}).to_string()})),
        (4, "tool/result", json!({"step":1,"message":{"toolCallId":"c1","isError":true},"meta":{"result":{"error":"old_text not found"}}})),
        (5, "step/start", json!({"step":2})),
        (6, "tool/call", json!({"step":2,"callId":"c2","name":"apply_edits","arguments":json!({"files":[{"path":"test_kg.py"}]}).to_string()})),
        (7, "tool/result", json!({"step":2,"message":{"toolCallId":"c2","isError":true},"meta":{"result":{"error":"old_text not found"}}})),
        (8, "tool/call", json!({"step":2,"callId":"c3","name":"edit_file","arguments":json!({"path":"test_kg.py"}).to_string()})),
        (9, "tool/result", json!({"step":2,"message":{"toolCallId":"c3","isError":false},"meta":{"result":{"path":"test_kg.py","changed":true}}})),
        (10, "tool/call", json!({"step":3,"callId":"c4","name":"ssh__edit_file","arguments":json!({"server_id":"srv-201","path":"/opt/rag/.env"}).to_string()})),
        (11, "tool/result", json!({"step":3,"message":{"toolCallId":"c4","isError":false},"meta":{"result":{"changed":true}}})),
        (12, "tool/call", json!({"step":4,"callId":"c5","name":"ssh__exec","arguments":json!({"server_id":"srv-201","cwd":"/opt/rag","command":"python3 main.py"}).to_string()})),
        (13, "tool/result", json!({"step":4,"message":{"toolCallId":"c5","isError":false},"meta":{"result":{"exit_code":1,"stderr":"ModuleNotFoundError: No module named 'rapidocr'"}}})),
        (14, "tool/call", json!({"step":5,"callId":"c6","name":"ssh__exec","arguments":json!({"server_id":"srv-201","cwd":"/opt/rag","command":"/opt/anydoc/venv/bin/python main.py"}).to_string()})),
        (15, "tool/result", json!({"step":5,"message":{"toolCallId":"c6","isError":false},"meta":{"result":{"exit_code":0,"stdout":"started on 127.0.0.1:18133"}}})),
        (16, "context/usage", json!({"step":5,"cost_amount":0.25})),
        (17, "assistant/message", json!({"step":5,"message":{"content":"All 201 checks passed."}})),
    ];
    for (seq, kind, data) in events {
        conn.execute(
            "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES ('task-panoramic',?1,?2,?3,?4)",
            rusqlite::params![seq, seq * 1000, kind, data.to_string()],
        )
        .unwrap();
    }
    drop(conn);

    let dossier = super::session_dossier::inspect_session(
        &root.0,
        &json!({"task_id": "task-panoramic"}),
    )
    .unwrap();
    assert_eq!(dossier["task"]["status"], "completed");
    assert_eq!(dossier["task"]["duration_sec"], 60);
    assert_eq!(dossier["task"]["estimated_cost_usd"], 0.25);
    assert_eq!(dossier["plan"]["pinned_facts"], json!(["18133 uses Python 3.12 venv"]));
    assert_eq!(dossier["changed_files"]["local"], json!(["test_kg.py"]));
    assert_eq!(dossier["changed_files"]["remote"][0]["path"], "/opt/rag/.env");
    assert_eq!(dossier["failure_clusters"][0]["tool"], "apply_edits");
    assert_eq!(dossier["failure_clusters"][0]["count"], 2);
    assert_eq!(dossier["environment_signals"]["env_files_touched"], json!(["/opt/rag/.env"]));
    assert!(
        dossier["environment_signals"]["cues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("venv/bin/python"))
    );
    assert_eq!(dossier["winning_commands"][0]["scope"], "remote");
    assert_eq!(dossier["final_outcome"], "All 201 checks passed.");
    assert_eq!(dossier["task"]["latest_seq"], 17);
    let tail = dossier["recent_tail"].as_array().unwrap();
    assert!(!tail.is_empty());
    assert_eq!(tail.last().unwrap()["seq"], 17);
    assert_eq!(tail.last().unwrap()["kind"], "assistant/message");

    // Verify `max_recent` bounds the returned tail slice to the newest events.
    let bounded = super::session_dossier::inspect_session(
        &root.0,
        &json!({"task_id": "task-panoramic", "max_recent": 2}),
    )
    .unwrap();
    let bounded_tail = bounded["recent_tail"].as_array().unwrap();
    assert_eq!(bounded_tail.len(), 2);
    assert_eq!(bounded_tail[0]["seq"], 15);
    assert_eq!(bounded_tail[1]["seq"], 17);
}

#[test]
fn blueprint_inspect_session_tracks_user_instructions_timeline_and_in_flight_tails() {
    let root = Workspace::new();
    let conn = crate::server::agent_service::open_db(&root.0).unwrap();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let task_id = format!("task-live-{}", crate::server::agent_service::uuid_like());
    conn.execute(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at,provider_name)
         VALUES (?1,'第1轮：不要改代码，也不要重启服务','gpt-6.2-sol','running',?2,?3,'subapi')",
        rusqlite::params![task_id, now_ms - 600_000, now_ms],
    )
    .unwrap();

    let long_turn1 = format!("第1轮红线不要改代码 {}", "甲".repeat(1200));
    let long_turn3 = format!("第3轮授权修复 anydoc_image_vlm.go 并仅重启 9005 {}", "乙".repeat(1200));
    let events = [
        (1, now_ms - 500_000, "turn/start", json!({"turn": 1})),
        (2, now_ms - 499_000, "user/message", json!({"turn": 1, "message": {"role": "user", "content": long_turn1}})),
        (3, now_ms - 450_000, "turn/end", json!({"turn": 1, "reason": {"kind": "completed"}})),
        (4, now_ms - 400_000, "turn/start", json!({"turn": 2})),
        (5, now_ms - 399_000, "user/message", json!({"turn": 2, "message": {"role": "user", "content": [{"type": "text", "text": "第2轮：先排查日志原因"}]}})),
        (6, now_ms - 350_000, "turn/end", json!({"turn": 2, "reason": {"kind": "completed"}})),
        (7, now_ms - 300_000, "turn/start", json!({"turn": 3})),
        (8, now_ms - 299_000, "user/message", json!({"turn": 3, "message": {"role": "user", "content": long_turn3}})),
        (9, now_ms - 250_000, "user/interjection", json!({"text": "补充授权：如果 9005 报错 422 立即停下来查代码"})),
        // Completed call should NOT appear in in_flight_tools.
        (10, now_ms - 240_000, "tool/call", json!({"step": 25, "callId": "call_done", "name": "read_file", "arguments": json!({"path": "anydoc_image_vlm.go"}).to_string()})),
        (11, now_ms - 239_000, "tool/result", json!({"step": 25, "message": {"toolCallId": "call_done", "isError": false}, "meta": {"result": {"ok": true}}})),
        // In-flight SSH call (reads live tail from ssh::live).
        (12, now_ms - 200_000, "tool/call", json!({"step": 26, "callId": "call_26", "name": "ssh__exec", "arguments": json!({"server_id": "srv-201", "command": "bash verify.sh"}).to_string()})),
        // In-flight local shell call with streaming shell/output lines.
        (13, now_ms - 90_000, "tool/call", json!({"step": 27, "callId": "call_27", "name": "exec_command", "arguments": json!({"cmd": "cargo test"}).to_string()})),
        (14, now_ms - 30_000, "shell/output", json!({"callId": "call_27", "text": "running 2 tests\nFAIL: assertion failed\n"})),
    ];
    for (seq, ts, kind, data) in events {
        conn.execute(
            "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES (?1,?2,?3,?4,?5)",
            rusqlite::params![task_id, seq, ts, kind, data.to_string()],
        )
        .unwrap();
    }
    drop(conn);

    // Seed SSH live terminal ring buffer with >30 lines and ANSI color codes.
    let mut ssh_stream = String::new();
    for i in 1..=35 {
        ssh_stream.push_str(&format!("\x1b[32mline-{i}\x1b[0m\r\n"));
    }
    ssh_stream.push_str("\x1b[31mHTTP 422: selected document does not exist\x1b[0m\r\n");
    crate::server::builtin_plugins::ssh::live::emit_test_chunk(
        &task_id,
        "srv-201",
        ssh_stream.as_bytes(),
    );

    let dossier = super::session_dossier::inspect_session(
        &root.0,
        &json!({"task_id": task_id}),
    )
    .unwrap();

    // Verify user_instructions timeline & latest_user_instruction.
    let instructions = dossier["user_instructions"].as_array().unwrap();
    assert_eq!(instructions.len(), 4);
    assert_eq!(instructions[0]["turn"], 1);
    assert_eq!(instructions[0]["kind"], "user/message");
    // Turn 1 is an older turn (turns 2 and 3 are the latest 2 turns), clipped to <= 800 chars + ellipsis.
    assert!(instructions[0]["text"].as_str().unwrap().chars().count() <= 801);
    assert_eq!(instructions[1]["turn"], 2);
    assert_eq!(instructions[2]["turn"], 3);
    // Turn 3 is within the latest 2 turns, retains > 1000 chars without aggressive truncation.
    assert!(instructions[2]["text"].as_str().unwrap().chars().count() > 1000);
    assert_eq!(instructions[3]["turn"], 3);
    assert_eq!(instructions[3]["kind"], "user/interjection");
    assert_eq!(dossier["latest_user_instruction"], instructions[3]);
    assert!(
        dossier["latest_user_instruction"]["text"]
            .as_str()
            .unwrap()
            .contains("422")
    );

    // Verify in_flight_tools captures both SSH live tail (capped at 30 lines, ANSI stripped) and local shell/output.
    let in_flight = dossier["in_flight_tools"].as_array().unwrap();
    assert_eq!(in_flight.len(), 2);

    let ssh_call = &in_flight[0];
    assert_eq!(ssh_call["call_id"], "call_26");
    assert_eq!(ssh_call["step"], 26);
    assert_eq!(ssh_call["tool"], "ssh__exec");
    assert!(ssh_call["target"].as_str().unwrap().contains("srv-201"));
    assert!(ssh_call["elapsed_sec"].as_i64().unwrap() >= 190);
    let ssh_tail = ssh_call["tail_lines"].as_array().unwrap();
    assert_eq!(ssh_tail.len(), 30);
    assert_eq!(
        ssh_tail.last().unwrap().as_str().unwrap(),
        "HTTP 422: selected document does not exist"
    );

    let local_call = &in_flight[1];
    assert_eq!(local_call["call_id"], "call_27");
    assert_eq!(local_call["tool"], "exec_command");
    assert!(local_call["elapsed_sec"].as_i64().unwrap() >= 85);
    assert!(local_call["idle_sec"].as_i64().unwrap() >= 25);
    assert_eq!(
        local_call["tail_lines"],
        json!(["running 2 tests", "FAIL: assertion failed"])
    );
}

#[test]
fn observer_session_meta_resolves_watched_task_only_for_observer_kind() {
    let root = Workspace::new();
    let conn = crate::server::agent_service::open_db(&root.0).unwrap();
    conn.execute(
        "INSERT INTO agent_session_meta(task_id,archived,workspace,kind,watched_task_id)
         VALUES ('obs-1',1,'/repo','observer','main-123'),('code-1',0,'/repo','code','main-123')",
        [],
    )
    .unwrap();
    drop(conn);

    assert_eq!(
        crate::context::session_browser::observer_watched_task(&root.0, "obs-1").unwrap(),
        Some("main-123".to_owned())
    );
    assert_eq!(
        crate::context::session_browser::observer_watched_task(&root.0, "code-1").unwrap(),
        None
    );
    assert_eq!(
        crate::context::session_browser::observer_watched_task(&root.0, "missing").unwrap(),
        None
    );
}

#[test]
fn observer_inbox_submit_dedup_status_and_delete() {
    let root = Workspace::new();
    let store = root.open();
    let first = store
        .submit_observer_note(ObserverSubmissionCreate {
            id: None,
            source_task_id: "task-battle-1".into(),
            source_task_title: "部署 201 验证端口".into(),
            observer_task_id: Some("obs-1".into()),
            source_seq: Some(42),
            title: "201 端口 3002 升级避坑".into(),
            trigger: "升级 201 QuickAgent 时".into(),
            summary: "必须同步更新 builtin_plugins 清单且不碰 3001".into(),
            anchor_files: vec![r"src\server\skill_packages.rs".into(), "src/server/skill_packages.rs".into()],
            environment: vec!["201 :3002 为验证实例，:3001 为生产".into()],
            pitfalls: vec!["不要漏更新 resources/src/server/builtin_plugins".into()],
            verify_commands: vec!["curl -s http://127.0.0.1:3002/agent/skill-packages".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(first.status, ObserverSubmissionStatus::Pending);
    assert_eq!(first.anchor_files, vec!["src/server/skill_packages.rs"]);

    // A same-sequence retry keeps the original proposal and does not create a duplicate.
    let updated = store
        .submit_observer_note(ObserverSubmissionCreate {
            id: None,
            source_task_id: "task-battle-1".into(),
            source_task_title: "部署 201 验证端口".into(),
            observer_task_id: Some("obs-1".into()),
            source_seq: Some(42),
            title: "201 端口 3002 升级完整避坑".into(),
            trigger: "升级 201 QuickAgent 时".into(),
            summary: "同步清单 + 校验 glibc loader".into(),
            anchor_files: vec!["src/server/skill_packages.rs".into()],
            environment: vec![],
            pitfalls: vec![],
            verify_commands: vec![],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(updated.id, first.id);
    assert_eq!(updated.title, first.title);
    assert_eq!(store.inbox().unwrap().len(), 1);

    let merged = store
        .update_observer_note_status(
            &first.id,
            ObserverSubmissionPatch {
                status: ObserverSubmissionStatus::Merged,
                merged_playbook_id: Some("deploy-201-3002".into()),
            },
        )
        .unwrap();
    assert_eq!(merged.status, ObserverSubmissionStatus::Merged);
    assert_eq!(merged.merged_playbook_id.as_deref(), Some("deploy-201-3002"));

    store.delete_observer_note(&first.id).unwrap();
    assert!(store.inbox().unwrap().is_empty());
}

#[test]
fn blueprint_class_properties_and_live_run_js_method_chaining() {
    let root = Workspace::new();
    fs::create_dir_all(root.0.join("src/ssh")).unwrap();
    fs::write(root.0.join("src/ssh/ui.tsx"), "export function addServer() {}\n").unwrap();
    fs::write(root.0.join("src/ssh/routes.rs"), "pub fn post_servers() {}\n").unwrap();
    fs::write(root.0.join("src/ssh/store.rs"), "pub fn save_credential() {}\n").unwrap();
    fs::write(root.0.join("src/ssh/audit.rs"), "pub fn record_audit() {}\n").unwrap();

    let store = root.open();
    // Use Windows-style backslashes to verify cross-platform POSIX normalization on properties & file_path.
    update(
        &store,
        json!({
            "entities": [
                {
                    "id": "ui.ssh_workbench",
                    "name": "SshWorkbench",
                    "kind": "trigger_ui",
                    "file_path": r"src\ssh\ui.tsx",
                    "summary": "SSH 主机管理界面",
                    "properties": [
                        {"id": "source", "name": "source", "kind": "file", "value": r"src\ssh\ui.tsx"},
                        {"id": "ui_rule", "name": "mask_rule", "kind": "rule", "value": "界面不得明文回显密码"}
                    ],
                    "ports": [
                        {"id": "add_server", "name": "添加服务器", "symbol": "addServer", "reads": ["source", "mask_rule"]}
                    ]
                },
                {
                    "id": "api.ssh_routes",
                    "name": "SshApi",
                    "kind": "trigger_api",
                    "file_path": "src/ssh/routes.rs",
                    "summary": "SSH HTTP 接口",
                    "properties": [
                        {"id": "route_src", "name": "source", "kind": "file", "value": "src/ssh/routes.rs"},
                        {"id": "sym", "name": "handler", "kind": "symbol", "value": "src/ssh/routes.rs#post_servers"}
                    ],
                    "ports": [
                        {"id": "post_servers", "name": "POST /api/ssh/servers", "symbol": "post_servers", "reads": ["source"]}
                    ]
                },
                {
                    "id": "store.cred",
                    "name": "CredentialStore",
                    "kind": "store",
                    "file_path": "src/ssh/store.rs",
                    "summary": "0600 凭据库",
                    "properties": [
                        {"id": "store_src", "name": "source", "kind": "file", "value": "src/ssh/store.rs"},
                        {"id": "perm", "name": "perm_rule", "kind": "rule", "value": "凭据文件权限必须为 0600"}
                    ],
                    "ports": [
                        {"id": "save_cred", "name": "保存凭据", "symbol": "save_credential", "reads": ["source", "perm_rule"]}
                    ]
                },
                {
                    "id": "svc.audit",
                    "name": "AuditLog",
                    "kind": "service",
                    "file_path": "src/ssh/audit.rs",
                    "summary": "审计日志",
                    "properties": [
                        {"id": "audit_src", "name": "source", "kind": "file", "value": "src/ssh/audit.rs"}
                    ],
                    "ports": [
                        {"id": "record", "name": "记录审计", "symbol": "record_audit", "reads": ["source"]}
                    ]
                }
            ]
        }),
    );

    // Reject Windows drive prefix & traversal in properties and file_path.
    assert!(
        store
            .upsert_entities(
                serde_json::from_value(json!({
                    "entities": [{
                        "id": "bad.win",
                        "name": "BadWin",
                        "kind": "service",
                        "properties": [{"id": "p", "name": "p", "kind": "file", "value": r"C:\Windows\win.ini"}]
                    }]
                }))
                .unwrap()
            )
            .is_err()
    );
    assert!(
        store
            .upsert_entities(
                serde_json::from_value(json!({
                    "entities": [{
                        "id": "bad.rel",
                        "name": "BadRel",
                        "kind": "service",
                        "properties": [{"id": "p", "name": "p", "kind": "file", "value": r"src\..\..\etc\passwd"}]
                    }]
                }))
                .unwrap()
            )
            .is_err()
    );

    graph(
        &store,
        "ssh-add",
        json!({
            "title": "SSH 添加主机",
            "entry_kind": "ui_page",
            "nodes": [
                {"entity_id": "ui.ssh_workbench"},
                {"entity_id": "api.ssh_routes"},
                {"entity_id": "store.cred"},
                {"entity_id": "svc.audit"}
            ],
            "edges": [
                {
                    "id": "e1",
                    "source_entity": "ui.ssh_workbench",
                    "source_port": "add_server",
                    "target_entity": "api.ssh_routes",
                    "target_port": "post_servers",
                    "relation": "http",
                    "label": "POST /api/ssh/servers",
                    "severity": "critical",
                    "invariant": "prod 写入强制 once_only 审批"
                },
                {
                    "id": "e1b",
                    "source_entity": "ui.ssh_workbench",
                    "source_port": "add_server",
                    "target_entity": "svc.audit",
                    "target_port": "record",
                    "relation": "calls",
                    "label": "审计记录"
                },
                {
                    "id": "e2",
                    "source_entity": "api.ssh_routes",
                    "source_port": "post_servers",
                    "target_entity": "store.cred",
                    "target_port": "save_cred",
                    "relation": "writes",
                    "label": "写入凭据库"
                }
            ]
        }),
    );

    // Check normalized POSIX paths stored on disk.
    let saved_ui = store
        .entities()
        .unwrap()
        .entities
        .into_iter()
        .find(|e| e.id == "ui.ssh_workbench")
        .unwrap();
    assert_eq!(saved_ui.file_path.as_deref(), Some("src/ssh/ui.tsx"));
    assert_eq!(saved_ui.properties[0].value, "src/ssh/ui.tsx");

    // Verify graph_view includes computed method chains.
    let view = graph_view(&store, "ssh-add", true).unwrap();
    assert!(view["chains"].as_array().unwrap().len() >= 2);

    // Execute live class & method-chain navigation inside the real agent_program JS VM!
    let runtime_payload = super::runtime_graph::build_runtime_graph(&store, Some("ssh-add")).unwrap();
    let mut libs = crate::runtime::agent_program::libraries::builtin();
    libs.entry("blueprint".into())
        .or_default()
        .insert("open".into(), "blueprint__open".into());

    let mut vm = crate::runtime::agent_program::Runtime::new_repl(libs.clone()).unwrap();
    let mut state = vm
        .append_segment(
            r#"
        const bp = blueprint.open({ graph_id: "ssh-add" });
        const end = bp.SshWorkbench.addServer().post_servers().save_credential();
        const alt = bp.SshWorkbench.addServer("AuditLog").record_audit();
        const foundRule = bp.find("0600");
        const foundChainFromRule = foundRule.classes[0].save_credential();
        const foundInvariant = bp.find("once_only");
        return {
            propSource: bp.SshWorkbench.properties.source,
            trace: end.trace(),
            anchors: end.anchors(),
            invariants: end.invariants(),
            altTrace: alt.trace(),
            chains: bp.chains(),
            files: bp.files(),
            foundClassName: foundRule.classes[0].name,
            foundRuleTrace: foundChainFromRule.trace(),
            foundInvariantChains: foundInvariant.chains.length,
        };
        "#,
            libs,
            true,
        )
        .unwrap();

    let output = loop {
        match state {
            crate::runtime::agent_program::State::Action(action) => match action.kind {
                crate::runtime::agent_program::runtime::ActionKind::Tool { name, .. }
                    if name == "blueprint__open" =>
                {
                    vm.resume_action(&action.id, runtime_payload.clone(), false)
                        .unwrap();
                    state = vm.next();
                }
                other => panic!("unexpected action: {other:?}"),
            },
            crate::runtime::agent_program::State::Returned(val) => break val,
            other => panic!("unexpected VM state: {other:?}"),
        }
    };

    assert_eq!(output["propSource"], "src/ssh/ui.tsx");
    let trace = output["trace"].as_array().unwrap();
    assert_eq!(trace.len(), 3);
    assert!(trace[0].as_str().unwrap().contains("SshWorkbench.addServer"));
    assert!(trace[0].as_str().unwrap().contains("SshApi.post_servers"));
    assert!(trace[1].as_str().unwrap().contains("CredentialStore.save_credential"));
    let anchors = output["anchors"].as_array().unwrap();
    assert!(anchors.contains(&json!("src/ssh/ui.tsx")));
    assert!(anchors.contains(&json!("src/ssh/routes.rs")));
    assert!(anchors.contains(&json!("src/ssh/store.rs")));
    let invariants = output["invariants"].as_array().unwrap();
    assert!(
        invariants
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("once_only"))
    );
    assert!(
        invariants
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("0600"))
    );
    let alt_trace = output["altTrace"].as_array().unwrap();
    assert!(alt_trace[0].as_str().unwrap().contains("AuditLog.record_audit"));
    assert_eq!(output["files"].as_array().unwrap().len(), 4);
    assert!(output["chains"].as_array().unwrap().len() >= 2);
    assert_eq!(output["foundClassName"], "CredentialStore");
    assert_eq!(output["foundRuleTrace"], json!(["CredentialStore.save_credential"]));
    assert!(output["foundInvariantChains"].as_u64().unwrap() >= 1);

    // Confirm legacy `memory.*` tools are retired from ToolRegistry & default SDK declarations.
    assert!(
        crate::tools::tool_registry::ToolRegistry::all()
            .iter()
            .all(|spec| spec.library != "memory"),
        "legacy memory tools should no longer be exposed in ToolRegistry"
    );
    let builtin_libs = crate::runtime::agent_program::libraries::builtin();
    assert!(!builtin_libs.contains_key("memory"));
    let header = crate::runtime::agent_program::declarations::static_library_header(&builtin_libs);
    assert!(!header.contains("record_work_memory"));
    assert!(!header.contains("record_architecture_memory"));
    assert!(!header.contains("record_symbol_business_context"));
}

#[test]
fn blueprint_verify_detects_missing_base_commit_and_windows_playbook_anchors() {
    let root = Workspace::new();
    git(&root.0, &["init", "-q"]);
    fs::create_dir_all(root.0.join("src")).unwrap();
    fs::write(root.0.join("src/mod.rs"), "pub fn init() {}\n").unwrap();
    git(&root.0, &["add", "."]);
    git(
        &root.0,
        &[
            "-c",
            "user.name=Blueprint",
            "-c",
            "user.email=blueprint@example.test",
            "commit",
            "-qm",
            "init",
        ],
    );
    let store = root.open();
    // Save playbook with Windows-style anchor path & unreachable base commit (simulating rebase).
    store
        .upsert_playbook(
            "win-path",
            serde_json::from_value(json!({
                "title": "Windows anchor test",
                "anchor_files": [r"src\mod.rs"],
                "last_synced_commit": "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef"
            }))
            .unwrap(),
        )
        .unwrap();
    fs::write(root.0.join("src/mod.rs"), "pub fn init() { /* edited */ }\n").unwrap();
    let manifest = store.manifest().unwrap().unwrap();
    let report = verify::verify(
        &store,
        Some(&manifest),
        &[],
        &[],
        &store.all_playbooks(&manifest).unwrap(),
    );
    assert!(report.base_commit_missing);
    assert!(report.stale);
    assert_eq!(report.drifted_playbooks, 1);
    assert_eq!(report.playbooks["win-path"].changed_files, ["src/mod.rs"]);
}

#[test]
fn blueprint_impact_includes_related_playbooks_and_scopes_port_chains() {
    let root = Workspace::new();
    fs::create_dir_all(root.0.join("src")).unwrap();
    fs::write(root.0.join("src/hub.rs"), "pub fn a() {}\npub fn b() {}\n").unwrap();
    let store = root.open();
    update(
        &store,
        json!({
            "entities": [
                {"id": "entry_a", "name": "EntryA", "kind": "trigger_ui", "ports": [{"id": "go", "name": "go"}]},
                {"id": "hub", "name": "Hub", "kind": "service", "file_path": "src/hub.rs", "ports": [{"id": "a", "name": "a"}, {"id": "b", "name": "b"}]},
                {"id": "leaf_a", "name": "LeafA", "kind": "store", "ports": [{"id": "save", "name": "save"}]},
                {"id": "leaf_b", "name": "LeafB", "kind": "store", "ports": [{"id": "save", "name": "save"}]}
            ]
        }),
    );
    graph(
        &store,
        "g1",
        json!({
            "nodes": [{"entity_id": "entry_a"}, {"entity_id": "hub"}, {"entity_id": "leaf_a"}, {"entity_id": "leaf_b"}],
            "edges": [
                {"id": "e1", "source_entity": "entry_a", "source_port": "go", "target_entity": "hub", "target_port": "a", "relation": "calls"},
                {"id": "e2", "source_entity": "hub", "source_port": "a", "target_entity": "leaf_a", "target_port": "save", "relation": "writes"},
                {"id": "e3", "source_entity": "hub", "source_port": "b", "target_entity": "leaf_b", "target_port": "save", "relation": "writes"}
            ]
        }),
    );
    store
        .upsert_playbook(
            "hub-pb",
            serde_json::from_value(json!({
                "title": "Hub Path",
                "anchor_files": ["src/hub.rs"],
                "related_entities": ["hub"],
                "related_graphs": ["g1"]
            }))
            .unwrap(),
        )
        .unwrap();

    // Port-scoped impact from EntryA:go should reach hub:a -> leaf_a:save, NOT unrelated leaf_b!
    let report = impact::impact(
        &store,
        ImpactQuery {
            entity_id: Some("entry_a".into()),
            file_path: None,
            port_id: Some("go".into()),
            depth: Some(4),
        },
    )
    .unwrap();
    let down_ids: Vec<&str> = report.downstream.iter().map(|r| r.entity_id.as_str()).collect();
    assert!(down_ids.contains(&"hub"));
    assert!(down_ids.contains(&"leaf_a"));
    assert!(!down_ids.contains(&"leaf_b"), "port-scoped chain leaked into unrelated hub port: {down_ids:?}");
    assert_eq!(report.playbooks.len(), 1);
    assert_eq!(report.playbooks[0].id, "hub-pb");

    // Deleting graph cascades removal from playbook.related_graphs.
    store.delete_graph("g1").unwrap();
    assert!(store.playbook("hub-pb").unwrap().unwrap().related_graphs.is_empty());
}

#[test]
#[ignore = "reads local desktop QuickAgent codex_state.db read-only to inspect real session extraction"]
fn blueprint_extract_from_real_desktop_session() {
    let state_root = std::path::PathBuf::from(
        "/home/goodtime/.local/share/com.grow.agent/workspace",
    );
    let task_id = std::env::var("BLUEPRINT_TEST_TASK_ID")
        .unwrap_or_else(|_| "task_f216a5583b46fda028f3aef4904b7f8f".into());
    let dossier =
        super::session_dossier::inspect_session(&state_root, &json!({ "task_id": task_id }))
            .expect("inspect real desktop session");

    println!("=== TASK SUMMARY ===");
    println!("{}", serde_json::to_string_pretty(&dossier["task"]).unwrap());
    println!("=== CLASS CANDIDATES ({}) ===", dossier["class_candidates"].as_array().map_or(0, Vec::len));
    println!("{}", serde_json::to_string_pretty(&dossier["class_candidates"]).unwrap());
    println!("=== CANDIDATE CHAINS ({}) ===", dossier["candidate_chains"].as_array().map_or(0, Vec::len));
    println!("{}", serde_json::to_string_pretty(&dossier["candidate_chains"]).unwrap());
    println!("=== ENV SIGNALS ===");
    println!("{}", serde_json::to_string_pretty(&dossier["environment_signals"]).unwrap());
    println!("=== WINNING COMMANDS ({}) ===", dossier["winning_commands"].as_array().map_or(0, Vec::len));
    println!("{}", serde_json::to_string_pretty(&dossier["winning_commands"]).unwrap());

    assert!(!dossier["class_candidates"].as_array().unwrap().is_empty());
}

#[test]
fn executable_js_classes_build_knowledge_graph_and_run_chained_methods_in_vm() {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(dir.path()).unwrap();

    // 1. Base classes in `base.devices`
    store
        .upsert_js_module(
            "base.devices",
            r#"
// Base electric vehicle contract
export class ElectricVehicle {
  static anchors = ['ev/battery.ts'];
  static rules = ['禁止跳过 BMS 安全校验'];
  batteryPct = 88;
  chargeStatus() {
    return { kind: 'ev', batteryPct: this.batteryPct };
  }
}

// Base smartphone contract
export class Smartphone {
  static anchors = ['mobile/modem.ts'];
  signalDbm = -72;
  networkStatus() {
    return { kind: 'phone', signalDbm: this.signalDbm };
  }
}
"#,
        )
        .expect("base.devices module should parse & save");

    // 2. Concrete subclasses + Aggregate class in `xiaomi.eco`
    store
        .upsert_js_module(
            "xiaomi.eco",
            r#"
import { ElectricVehicle, Smartphone } from '../base/devices.js';

export class XiaomiSU7 extends ElectricVehicle {
  static anchors = ['ev/su7_drive.ts'];
  model = 'SU7 Max';
  evSummary() {
    return { model: this.model, status: this.chargeStatus() };
  }
}

export class Xiaomi15 extends Smartphone {
  static anchors = ['mobile/xm15.ts'];
  model = 'Xiaomi 15';
  phoneSummary() {
    return { model: this.model, status: this.networkStatus() };
  }
}

// Aggregate class combining EV and Phone via composition properties
export class Xiaomi {
  ev = new XiaomiSU7();
  phone = new Xiaomi15();

  // Cross-class chained query method
  inspectEcosystem() {
    return {
      ev: this.ev.evSummary(),
      phone: this.phone.phoneSummary(),
    };
  }
}
"#,
        )
        .expect("xiaomi.eco module should parse & save");

    // 3. Reject invalid JS syntax cleanly via SWC
    let bad = store.upsert_js_module("broken.mod", "export class Broken { bad( { }");
    assert!(bad.is_err(), "invalid JS syntax must be rejected");

    // 4. Verify Knowledge Graph extraction: namespaces, EXTENDS, COMPOSES, CALLS
    let kg = super::knowledge_graph::build_knowledge_graph(&store).unwrap();
    assert!(kg.namespaces.contains(&"base.devices".to_string()));
    assert!(kg.namespaces.contains(&"xiaomi.eco".to_string()));
    assert_eq!(kg.nodes.len(), 5);
    assert!(kg.edges.iter().any(|e| {
        e.relation == Relation::Extends
            && e.source_entity == "js:xiaomi.eco.XiaomiSU7"
            && e.target_entity == "js:base.devices.ElectricVehicle"
    }));
    assert!(kg.edges.iter().any(|e| {
        e.relation == Relation::Composes
            && e.source_entity == "js:xiaomi.eco.Xiaomi"
            && e.target_entity == "js:xiaomi.eco.XiaomiSU7"
            && e.source_port == "prop:ev"
    }));
    assert!(kg.edges.iter().any(|e| {
        e.relation == Relation::Calls
            && e.source_entity == "js:xiaomi.eco.Xiaomi"
            && e.source_port == "inspectEcosystem"
            && e.target_entity == "js:xiaomi.eco.XiaomiSU7"
            && e.target_port == "evSummary"
    }));

    // 5. Verify Knowledge Graph search & BFS shortest path (`Xiaomi` -> `ElectricVehicle` = 2 hops)
    let search = super::knowledge_graph::search_knowledge_graph(
        &store,
        Some("Xiaomi"),
        None,
        None,
        10,
    )
    .unwrap();
    assert!(search["classes"].as_array().unwrap().len() >= 3);
    let path = super::knowledge_graph::shortest_path(&store, "Xiaomi", "ElectricVehicle", 6).unwrap();
    assert_eq!(path["found"], json!(true));
    assert_eq!(path["hops"], json!(2));

    // 6. Execute bundled pure-JS blueprint classes LIVE in `agent_program::Runtime`!
    let bundle = super::workspace_blueprint_vm_bundle(dir.path()).expect("bundle should exist");
    let libs = crate::runtime::agent_program::libraries::builtin();
    let mut repl = crate::runtime::agent_program::Runtime::new_repl(libs.clone()).unwrap();
    repl.prepare_segment(&bundle, libs.clone(), false).unwrap();
    let boot = repl.next();
    assert!(matches!(boot, crate::runtime::agent_program::State::Returned(_)));

    repl.prepare_segment(
        "const xm = new BP.xiaomi.eco.Xiaomi(); return xm.inspectEcosystem();",
        libs,
        false,
    )
    .unwrap();
    let out = match repl.next() {
        crate::runtime::agent_program::State::Returned(val) => val,
        other => panic!("expected Returned, got {other:?}"),
    };
    assert_eq!(out["ev"]["model"], json!("SU7 Max"));
    assert_eq!(out["ev"]["status"]["batteryPct"], json!(88));
    assert_eq!(out["phone"]["model"], json!("Xiaomi 15"));
    assert_eq!(out["phone"]["status"]["signalDbm"], json!(-72));

    // 7. Context tail surfaces executable BP SDK and static rules
    let tail = super::workspace_blueprint_tail(dir.path()).expect("tail should be present");
    assert!(tail.contains("BP.xiaomi.eco.Xiaomi"));
    assert!(tail.contains("禁止跳过 BMS 安全校验"));
}

#[test]
fn apply_observer_note_dedups_cleans_paths_and_supports_safe_undo() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("web")).unwrap();
    std::fs::write(dir.path().join("web/index.html"), "<html></html>").unwrap();
    let store = Store::open(dir.path()).unwrap();

    // First auto-apply creates playbook + JS module + cleans Windows/line-suffixed/temp anchors
    let first = store
        .apply_observer_note(ObserverSubmissionCreate {
            id: Some("obs-001".into()),
            source_task_id: "task-1".into(),
            source_task_title: "更新 web/index.html".into(),
            observer_task_id: Some("obs-sess-1".into()),
            source_seq: Some(12),
            title: "rag-go 前端热更最短路径".into(),
            trigger: "更新 web/index.html 时".into(),
            summary: "loadRuntimeAsset 优先读取磁盘 web/index.html".into(),
            anchor_files: vec![
                r"web\index.html:42".into(),
                "tmp/temp.part-1".into(),
                r"C:\Windows\win.ini".into(),
                "../escape.txt".into(),
            ],
            environment: vec!["201 :9005 隔离端口".into()],
            pitfalls: vec!["无需重编 53MB 二进制".into()],
            verify_commands: vec!["curl -s http://127.0.0.1:9005/".into()],
            modules: vec![ObserverModulePayload {
                namespace: "web.assets".into(),
                code: "export class WebAssets { static anchors = ['web/index.html']; check() { return true; } }".into(),
                summary: "web asset loader".into(),
            }],
            relations: Vec::new(),
        })
        .expect("first apply should succeed");

    assert_eq!(first["created"], json!(true));
    let pb_id = first["playbook"]["id"].as_str().unwrap().to_owned();
    assert_eq!(first["playbook"]["anchor_files"], json!(["web/index.html"]));
    assert!(store.read_js_module("web.assets").unwrap().is_some());

    // Second auto-apply from another task with same anchor_files merges into existing playbook (no duplicate!)
    let second = store
        .apply_observer_note(ObserverSubmissionCreate {
            id: Some("obs-002".into()),
            source_task_id: "task-2".into(),
            source_task_title: "再次更新前端".into(),
            observer_task_id: None,
            source_seq: Some(25),
            title: "不同的中文标题：热更 201 静态页".into(),
            trigger: "修改前端页面".into(),
            summary: "补充静态缓存说明".into(),
            anchor_files: vec!["web/index.html#L10".into()],
            environment: vec!["上传后即生效".into()],
            pitfalls: vec!["别误操作 :9000 生产口".into()],
            verify_commands: Vec::new(),
            modules: Vec::new(),
            relations: Vec::new(),
        })
        .expect("second apply should merge");

    assert_eq!(second["created"], json!(false));
    assert_eq!(second["playbook"]["id"], json!(pb_id));
    let merged_pb = store.playbook(&pb_id).unwrap().unwrap();
    assert_eq!(merged_pb.pitfalls.len(), 2);

    // Undo second submission restores first playbook state cleanly without deleting the playbook!
    let undone_second = store.undo_observer_note("obs-002").unwrap();
    assert_eq!(undone_second.status, ObserverSubmissionStatus::Dismissed);
    let restored_pb = store.playbook(&pb_id).unwrap().unwrap();
    assert_eq!(restored_pb.pitfalls.len(), 1);

    // Undo first submission removes newly created playbook & newly created JS module.
    store.undo_observer_note("obs-001").unwrap();
    assert!(store.playbook(&pb_id).unwrap().is_none());
    assert!(store.read_js_module("web.assets").unwrap().is_none());
}

#[test]
fn js_module_parses_object_anchors_windows_paths_and_clear_item_id_errors() {
    let code = r#"
export class QuickWorkbench {
  static anchors = [
    { file: 'frontend\\src\\App.tsx', symbol: 'App' },
    { path: 'frontend/src/api.ts', name: 'request' },
    'src\\main.rs#build_app',
    `src/server/mcp.rs`,
    { file: '\\\\?\\C:\\Windows\\win.ini', symbol: 'bad' },
    '../escape.rs',
  ];
  static rules = [
    '规则一',
    { rule: '规则二' },
  ];
  inspect() { return true; }
}
"#;
    let parsed = super::js_modules::parse_js_module("workbench.test", code).unwrap();
    assert_eq!(parsed.classes.len(), 1);
    let cls = &parsed.classes[0];
    assert_eq!(
        cls.anchors,
        vec![
            "frontend/src/App.tsx",
            "frontend/src/api.ts",
            "src/main.rs",
            "src/server/mcp.rs",
        ]
    );
    assert_eq!(cls.rules, vec!["规则一", "规则二"]);
    assert!(cls.properties.iter().any(|p| {
        p.kind == PropertyKind::Symbol && p.value == "frontend/src/App.tsx#App"
    }));
    assert!(cls.properties.iter().any(|p| {
        p.kind == PropertyKind::Symbol && p.value == "src/main.rs#build_app"
    }));

    let err = super::model::item_id("api:AgentApi").unwrap_err().to_string();
    assert!(err.contains("api:AgentApi"));
    assert!(err.contains("':'"));

    // Tolerant Observer relation & severity deserialization (never 422 on LLM aliases like `traces` / `warn`)
    let rel: ObserverRelationPayload = serde_json::from_value(json!({
        "source_entity": "js:quickagent.architecture.QuickAgentArchitecture",
        "source_port": "callGraph",
        "target_entity": "rust.AgentService",
        "target_port": "handleAgentRequest",
        "relation": "traces",
        "severity": "warn",
        "label": "后端 Agent 请求主链路"
    }))
    .expect("LLM relation alias should deserialize cleanly");
    assert_eq!(rel.relation, Relation::Calls);
    assert_eq!(rel.severity, Severity::Warning);

    // Pure-JS sequential call order + inline/leading comment become KG edge labels (zero JSON enum needed!)
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .upsert_js_module(
            "feature.flow",
            r#"
export class AgentService {
  handleAgentRequest() { return { ok: true }; }
}
export class QuickAgentArch {
  agentService = new AgentService();
  callGraph() { return ['entry']; }
  traceFlow() {
    const g = this.callGraph(); // 梳理整体调用图
    // 追踪后端 AgentService
    const b = this.agentService.handleAgentRequest();
    return { g, b };
  }
}
"#,
        )
        .unwrap();
    let kg = super::knowledge_graph::build_knowledge_graph(&store).unwrap();
    let call_edges: Vec<_> = kg
        .edges
        .iter()
        .filter(|e| e.source_entity == "js:feature.flow.QuickAgentArch" && e.relation == Relation::Calls)
        .collect();
    assert_eq!(call_edges.len(), 2);
    assert!(call_edges.iter().any(|e| e.label == "#1 梳理整体调用图"));
    assert!(call_edges.iter().any(|e| e.label == "#2 追踪后端 AgentService"));
}

#[test]
fn kernel_observer_daemon_persists_config_parses_pure_js_and_auto_applies_without_frontend() {
    let state_dir = tempfile::TempDir::new().unwrap();
    let project_dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(project_dir.path().join("src")).unwrap();
    std::fs::write(project_dir.path().join("src/app.rs"), "fn main() {}\n").unwrap();

    // 1. Durable SQLite config (zero localStorage)
    let default_cfg = super::observer_daemon::load_config(state_dir.path()).unwrap();
    assert!(!default_cfg.enabled);
    assert!(default_cfg.auto_inspect);
    assert!(!default_cfg.auto_apply_blueprint);

    let updated_cfg = super::observer_daemon::update_config(
        state_dir.path(),
        super::observer_daemon::ObserverConfigPatch {
            enabled: Some(true),
            auto_inspect: Some(true),
            auto_apply_blueprint: Some(true),
            provider: Some(Some("gpt-proxy".into())),
            model: Some(Some("gpt-6.2-sol".into())),
            reasoning_effort: None,
            fast_mode: Some(true),
        },
    )
    .unwrap();
    assert!(updated_cfg.enabled);
    assert_eq!(updated_cfg.provider.as_deref(), Some("gpt-proxy"));
    assert_eq!(updated_cfg.model.as_deref(), Some("gpt-6.2-sol"));

    // 2. Seed a main task + linked observer task + observer assistant reply with pure blueprint-js
    let conn = crate::server::agent_service::open_db(state_dir.path()).unwrap();
    conn.execute(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('task_main_1','分析应用','gpt-6.2-sol','completed','2026-11-29T00:00:00Z','2026-11-29T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_session_meta(task_id,title,archived,workspace,kind) VALUES ('task_main_1','分析应用',0,?1,'code')",
        [project_dir.path().to_string_lossy().as_ref()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('task_obs_1','复盘','gpt-6.2-sol','completed','2026-11-29T00:00:01Z','2026-11-29T00:00:01Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_session_meta(task_id,title,archived,workspace,kind,watched_task_id) VALUES ('task_obs_1','[观察者] 分析应用',1,?1,'observer','task_main_1')",
        [project_dir.path().to_string_lossy().as_ref()],
    )
    .unwrap();
    let observer_reply = r#"主会话已完成分析。

```observer-suggestion
{"should_interject":true,"action":"interject","severity":"warn","title":"检查并发锁","reason":"发现未持锁","interject":"补上 mutex.lock()"}
```

```blueprint-js namespace=kernel.demo
/** 内核自动落盘示例 */
export class AppEntry {
  static anchors = ['src/app.rs'];
  static rules = ['禁止跳过路径校验'];
  inspect() { return io.read('src/app.rs'); }
}
export class KernelFlow {
  app = new AppEntry();
  trace() {
    return this.app.inspect(); // 追踪主入口源码
  }
}
```"#;
    let ev_data = serde_json::json!({
        "message": { "role": "assistant", "content": [{ "type": "text", "text": observer_reply }] }
    });
    conn.execute(
        "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES ('task_obs_1',12,1700000000,'assistant/message',?1)",
        [ev_data.to_string()],
    )
    .unwrap();
    drop(conn);

    // 3. Kernel processes finished Observer turn directly:
    //    persists observer-suggestion for live interjection, while NOT applying or
    //    submitting blueprint-js payloads (blueprint summarization is decoupled from Observer).
    let notice = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_1",
        "task_main_1",
    )
    .unwrap();
    assert!(notice.is_none());

    // Verify observer reply did NOT write .quickagent/blueprint/modules/kernel/demo.js or inbox notes
    let store = Store::open(project_dir.path()).unwrap();
    assert!(store.read_js_module("kernel.demo").unwrap().is_none());
    assert!(store.inbox().unwrap().is_empty());

    // Verify suggestion still persisted in SQLite
    let link = super::observer_daemon::load_link(state_dir.path(), "task_main_1").unwrap();
    assert_eq!(link.last_applied_seq, 0);
    assert_eq!(link.latest_suggestion.as_ref().unwrap().title, "检查并发锁");

    // Re-running on same seq remains a clean no-op
    let second = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_1",
        "task_main_1",
    )
    .unwrap();
    assert!(second.is_none());

    // Dismiss persists in SQLite
    let dismissed = super::observer_daemon::dismiss_suggestion(
        state_dir.path(),
        "task_main_1",
        &link.latest_suggestion.unwrap().id,
        Some("检查并发锁"),
    )
    .unwrap();
    assert_eq!(dismissed.dismissed_titles, vec!["检查并发锁"]);
}

#[test]
fn js_modules_support_default_namespace_imports_exports_and_bundle_cache() {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(dir.path()).unwrap();

    // 1. Module exporting default class + named alias
    store
        .upsert_js_module(
            "core.base",
            r#"
export default class BaseStore {
  static anchors = ['src/store.rs'];
  readKey() { return 'base-ok'; }
}
const helper = () => 42;
export { helper as getAnswer };
"#,
        )
        .unwrap();

    // 2. Module exporting default expression
    store
        .upsert_js_module(
            "core.config",
            r#"
export default { version: 3, mode: 'strict' };
"#,
        )
        .unwrap();

    // 3. Consumer using default import + namespace import + class extension
    store
        .upsert_js_module(
            "app.routes",
            r#"
import BaseStore from '../core/base.js';
import * as baseNs from '../core/base.js';
import cfg from '../core/config.js';

export class ApiRoutes extends BaseStore {
  static anchors = ['src/routes.rs'];
  inspect() {
    return `${this.readKey()}:${baseNs.getAnswer()}:${cfg.version}:${cfg.mode}`;
  }
}
"#,
        )
        .unwrap();

    // Verify EntityKind inference distinguishes Store / TriggerApi
    let kg = super::knowledge_graph::build_knowledge_graph(&store).unwrap();
    let base_node = kg.nodes.iter().find(|n| n.name == "BaseStore").unwrap();
    assert_eq!(base_node.kind, EntityKind::Store);
    let route_node = kg.nodes.iter().find(|n| n.name == "ApiRoutes").unwrap();
    assert_eq!(route_node.kind, EntityKind::TriggerApi);

    // Bundle & execute inside real JS VM
    let bundle_1 = super::workspace_blueprint_vm_bundle(dir.path()).expect("bundle present");
    let bundle_2 = super::workspace_blueprint_vm_bundle(dir.path()).expect("cached bundle");
    assert_eq!(bundle_1, bundle_2);

    let libs = crate::runtime::agent_program::libraries::builtin();
    let mut vm = crate::runtime::agent_program::Runtime::new_repl(libs.clone()).unwrap();
    vm.prepare_segment(&bundle_1, libs.clone(), false).unwrap();
    assert!(matches!(
        vm.next(),
        crate::runtime::agent_program::State::Returned(_)
    ));

    let state = vm
        .append_segment(
            r#"
            const r = new BP.app.routes.ApiRoutes();
            return {
                val: r.inspect(),
                ver: BP.core.config.default.version,
                ans: BP.core.base.getAnswer(),
            };
            "#,
            libs,
            true,
        )
        .unwrap();
    match state {
        crate::runtime::agent_program::State::Returned(val) => {
            assert_eq!(val["val"], "base-ok:42:3:strict");
            assert_eq!(val["ver"], 3);
            assert_eq!(val["ans"], 42);
        }
        other => panic!("unexpected VM state: {other:?}"),
    }

    // Mutating a module must invalidate the VM bundle cache immediately.
    store
        .upsert_js_module(
            "core.config",
            r#"
export default { version: 4, mode: 'turbo' };
"#,
        )
        .unwrap();
    let bundle_3 = super::workspace_blueprint_vm_bundle(dir.path()).expect("rebuilt bundle");
    assert_ne!(bundle_1, bundle_3);
    assert!(bundle_3.contains("turbo"));
}
#[test]
fn class_metadata_patch_preserves_bytes_and_rejects_stale_versions() {
    let workspace = Workspace::new();
    let store = workspace.open();
    let old = concat!(
        "// 蓝图\r\nexport default class Service {\r\n",
        "  static rules = ['删' /* comma, comment */, '保留',];\r\n",
        "  static summary = '旧';\r\n",
        "  check() { return '原样'; }\r\n}\r\n",
        "export class Other { static rules = ['不要改']; }\r\n",
    );
    store.upsert_js_module("app.core", old).unwrap();
    let patch = |hash: &str| serde_json::from_value(json!({
        "namespace": "app/core", "class_name": "Service", "expected_code_hash": hash,
        "remove_rules": ["删"], "add_rules": ["新增", "新增"], "summary": "用户登录",
    })).unwrap();
    let old_hash = super::ast_patch::code_hash(old);
    let result = store.patch_class_metadata(patch(&old_hash)).unwrap();
    let saved = store.read_js_module("app.core").unwrap().unwrap().code;
    let expected = old.replace("'删' /* comma, comment */,", " /* comma, comment */")
        .replace("'保留',", "'保留', \"新增\",")
        .replace("'旧'", "\"用户登录\"");
    assert_eq!(saved, expected);
    let result = serde_json::to_value(result).unwrap();
    assert_eq!(result["changed"], true);
    let fresh_hash = result["code_hash"].as_str().unwrap();
    assert!(store.patch_class_metadata(patch(&old_hash)).is_err());
    assert_eq!(serde_json::to_value(store.patch_class_metadata(patch(fresh_hash)).unwrap()).unwrap()["changed"], false);
    let parsed = super::js_modules::parse_js_module("app.core", &saved).unwrap();
    assert_eq!(parsed.classes[0].summary, "用户登录");
    assert_eq!(parsed.classes[0].rules, ["保留", "新增"]);
}

#[test]
fn class_metadata_patch_adds_missing_fields_and_never_rewrites_dynamic_values() {
    let workspace = Workspace::new();
    let store = workspace.open();
    let code = "export class A { run() { return 1; } }\nexport class B { static rules = [...items]; }\n";
    store.upsert_js_module("module", code).unwrap();
    let patch = |name, hash| serde_json::from_value(json!({
        "namespace": "module", "class_name": name, "expected_code_hash": hash,
        "add_rules": ["a rule"], "add_anchors": ["src/main.rs"],
    })).unwrap();
    let hash = super::ast_patch::code_hash(code);
    assert!(store.patch_class_metadata(patch("B", &hash)).is_err());
    assert_eq!(store.read_js_module("module").unwrap().unwrap().code, code);
    store.patch_class_metadata(patch("A", &hash)).unwrap();
    let saved = store.read_js_module("module").unwrap().unwrap().code;
    assert!(saved.contains("run() { return 1; }"));
    assert!(saved.contains("export class B { static rules = [...items]; }"));
    let parsed = super::js_modules::parse_js_module("module", &saved).unwrap();
    assert_eq!(parsed.classes[0].rules, ["a rule"]);
    assert_eq!(parsed.classes[0].anchors, ["src/main.rs"]);
}

#[test]
fn search_ranks_exact_cjk_before_mixed_token_matches() {
    let workspace = Workspace::new();
    let store = workspace.open();
    store.upsert_js_module("auth", r#"
        export class APartial { static summary = '用户登录与 Token 校验'; }
        export class ZExact { static summary = '登录鉴权失败'; }
        export class Irrelevant { static summary = '财务报告'; }
    "#).unwrap();
    let hits = |query| super::knowledge_graph::search_knowledge_graph(&store, Some(query), None, None, 10).unwrap();
    let ranked = hits("登录鉴权失败");
    let classes = ranked["classes"].as_array().unwrap();
    assert_eq!(classes.iter().map(|class| class["name"].as_str().unwrap()).collect::<Vec<_>>(), ["ZExact", "APartial"]);
    assert_eq!(hits("登录Token") ["classes"][0]["name"], "APartial");
    assert_eq!(hits("账") ["classes"].as_array().unwrap().len(), 0);
    assert_eq!(hits("登") ["classes"].as_array().unwrap().len(), 2);
}

#[test]
fn graph_resolves_import_exports_without_cross_namespace_bare_fallback() {
    let workspace = Workspace::new();
    let store = workspace.open();
    for (ns, code) in [
        ("auth", "export default class Store {} export { Store as Backend };"),
        ("order", "export class Store {} export class Missing {}"),
        ("consumer", r#"
            import DefaultStore from './auth.js';
            import { Backend as NamedStore } from './auth.js';
            import * as Order from './order.js';
            export class Consumer extends DefaultStore { auth = new NamedStore(); orders = new Order.Store(); }
            export class Unresolved { x = new BP.auth.Missing(); y = new Missing(); }
        "#),
    ] {
        store.upsert_js_module(ns, code).unwrap();
    }
    let graph = super::knowledge_graph::build_knowledge_graph(&store).unwrap();
    let edges = graph.edges.iter().filter(|edge| edge.origin == "ast").collect::<Vec<_>>();
    assert_eq!(edges.len(), 3);
    assert!(edges.iter().any(|edge| edge.relation == Relation::Extends && edge.target_entity == "js:auth.Store"));
    assert!(edges.iter().any(|edge| edge.source_port == "prop:auth" && edge.target_entity == "js:auth.Store"));
    assert!(edges.iter().any(|edge| edge.source_port == "prop:orders" && edge.target_entity == "js:order.Store"));
}

fn ast_edit_args(namespace: &str, class: &str, old: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut args = json!({
        "namespace": namespace, "class_name": class,
        "expected_code_hash": super::ast_patch::code_hash(old),
    });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    args
}

fn ast_module_code(store: &Store, namespace: &str) -> String {
    store.read_js_module(namespace).unwrap().unwrap().code
}

#[test]
fn class_metadata_patch_array_tail_and_remove_all_preserve_separators() {
    let workspace = Workspace::new();
    let store = workspace.open();
    for (before, remove, add, after) in [
        (r#"["a", "b"]"#, json!(["b"]), json!([]), r#"["a"]"#),
        (r#"["a", "b"]"#, json!(["b"]), json!(["c"]), r#"["a", "c"]"#),
        (r#"["a", "b"]"#, json!(["a", "b"]), json!(["c"]), r#"["c"]"#),
        (r#"["a", "b"]"#, json!(["a", "b"]), json!([]), "[]"),
        (r#"["a", "b", "c"]"#, json!(["b", "c"]), json!([]), r#"["a"]"#),
        (r#"["a", "b", "c"]"#, json!(["b"]), json!([]), r#"["a", "c"]"#),
        (r#"["a" /* keep , */, "b",]"#, json!(["b"]), json!([]), r#"["a" /* keep , */]"#),
    ] {
        let old = format!("export class A {{ static rules = {before}; }}\n");
        store.upsert_js_module("arrays", &old).unwrap();
        let args = ast_edit_args("arrays", "A", &old, json!({"remove_rules": remove, "add_rules": add}));
        store.patch_class_metadata(serde_json::from_value(args).unwrap()).unwrap();
        assert_eq!(ast_module_code(&store, "arrays"), old.replace(before, after));
    }
}

#[test]
fn class_metadata_patch_normalizes_anchor_add_dedup_and_remove() {
    let workspace = Workspace::new();
    let store = workspace.open();
    let before = "export class A { static anchors = []; }\n";
    store.upsert_js_module("anchors", before).unwrap();
    let patch = |source: &str, extra| {
        let args = ast_edit_args("anchors", "A", source, extra);
        serde_json::to_value(store.patch_class_metadata(serde_json::from_value(args).unwrap()).unwrap()).unwrap()
    };
    assert_eq!(patch(before, json!({"add_anchors": [r".\src\foo.rs"]}))["changed"], true);
    let after = before.replace("[]", r#"["src/foo.rs"]"#);
    assert_eq!(ast_module_code(&store, "anchors"), after);
    assert_eq!(patch(&after, json!({"add_anchors": ["src/foo.rs"]}))["changed"], false);
    let legacy = before.replace("[]", r#"[".\\src\\foo.rs"]"#);
    store.upsert_js_module("anchors", &legacy).unwrap();
    assert_eq!(patch(&legacy, json!({"add_anchors": ["src/foo.rs"]}))["changed"], false);
    assert_eq!(patch(&legacy, json!({"remove_anchors": ["src/foo.rs"]}))["changed"], true);
    assert_eq!(ast_module_code(&store, "anchors"), before);
    for path in [r"C:\src\foo.rs", r"\\?\C:\src\foo.rs", "../foo.rs"] {
        let args = ast_edit_args("anchors", "A", before, json!({"add_anchors": [path]}));
        assert!(store.patch_class_metadata(serde_json::from_value(args).unwrap()).is_err());
    }
}

#[test]
fn class_method_patch_inserts_and_replaces_only_targeted_bytes() {
    let workspace = Workspace::new();
    let store = workspace.open();
    let old = concat!(
        "// unchanged\r\nexport class A {\r\n",
        "\t// old\r\n\tasync run /* keep */(x) { return x; }\r\n",
        "\t/** other */\r\n\tother() { return 3; }\r\n}\r\n",
    );
    store.upsert_js_module("methods", old).unwrap();
    let edit = |source: &str, extra| {
        let args = ast_edit_args("methods", "A", source, extra);
        store.upsert_class_method(serde_json::from_value(args).unwrap()).map(|r| serde_json::to_value(r).unwrap())
    };
    let run = json!({"method_name": "run", "body": "return 2;", "summary": "updated"});
    assert_eq!(edit(old, run.clone()).unwrap()["changed"], true);
    let replaced = old.replace("// old", "// updated").replace(
        "async run /* keep */(x) { return x; }", "run /* keep */() {\r\n\t\treturn 2;\r\n\t}",
    );
    assert_eq!(ast_module_code(&store, "methods"), replaced);
    assert_eq!(edit(&replaced, run.clone()).unwrap()["changed"], false);
    assert!(edit(old, run).unwrap_err().to_string().contains("read it again"));
    let add = json!({"method_name": "fetch", "is_static": true, "is_async": true,
        "params": ["arg", "...rest"], "body": "return await arg;", "summary": "fetch it"});
    assert_eq!(edit(&replaced, add).unwrap()["changed"], true);
    let expected = replaced.replace("\r\n}\r\n", concat!(
        "\r\n\t// fetch it\r\n\tstatic async fetch(arg, ...rest) {\r\n",
        "\t\treturn await arg;\r\n\t}\r\n}\r\n",
    ));
    assert_eq!(ast_module_code(&store, "methods"), expected);
    for extra in [
        json!({"method_name": "run", "is_static": true, "body": ""}),
        json!({"method_name": "bad-name", "body": ""}),
        json!({"method_name": "constructor", "body": ""}),
        json!({"method_name": "run", "body": "} } export class Escaped { run() {"}),
        json!({"method_name": "run", "params": ["x, y"], "body": "return x;"}),
        json!({"method_name": "run", "body": "", "summary": "summary\ncode"}),
    ] {
        assert!(edit(&expected, extra).is_err());
        assert_eq!(ast_module_code(&store, "methods"), expected);
    }
}

fn ast_relation_edit(store: &Store, ns: &str, code: &str, extra: serde_json::Value) -> anyhow::Result<serde_json::Value> {
    let args = ast_edit_args(ns, "Child", code, extra);
    store.set_class_relation(serde_json::from_value(args)?).map(|result| serde_json::to_value(result).unwrap())
}

#[test]
fn class_relation_patch_extends_add_replace_remove_and_refuse_dynamic() {
    let workspace = Workspace::new();
    let store = workspace.open();
    let old = "class Base {}\nclass Second {}\nexport class Child /* keep */ {}\n";
    store.upsert_js_module("usage", old).unwrap();
    let edit = |source: &str, target| ast_relation_edit(&store, "usage", source, json!({"kind": "extends", "target_class": target}));
    edit(old, json!("Base")).unwrap();
    let added = old.replace("Child", "Child extends Base");
    assert_eq!(ast_module_code(&store, "usage"), added);
    assert!(edit(old, json!("Second")).unwrap_err().to_string().contains("read it again"));
    edit(&added, json!("Second")).unwrap();
    let changed = added.replace("extends Base", "extends Second");
    assert_eq!(ast_module_code(&store, "usage"), changed);
    edit(&changed, json!(null)).unwrap();
    assert_eq!(ast_module_code(&store, "usage"), old);
    assert_eq!(edit(old, json!("")).unwrap()["changed"], false);
    let annotated = old.replace("Child", "Child /*a*/ extends /*b*/ Base");
    store.upsert_js_module("usage", &annotated).unwrap();
    edit(&annotated, json!(null)).unwrap();
    assert_eq!(ast_module_code(&store, "usage"), annotated.replace("extends", "").replace("Base /* keep */", " /* keep */"));
    let dynamic = old.replace("Child", "Child extends choose(Base)");
    store.upsert_js_module("usage", &dynamic).unwrap();
    assert!(edit(&dynamic, json!(null)).is_err());
    assert_eq!(ast_module_code(&store, "usage"), dynamic);
}

#[test]
fn class_relation_patch_adds_merges_reuses_and_preserves_imports_on_removal() {
    let workspace = Workspace::new();
    let store = workspace.open();
    store.upsert_js_module("xiaomi.battery", "export class Battery {}\nexport class Spare {}\n").unwrap();
    let ns = "xiaomi.ev.car";
    let old = "'use strict';\r\n// class docs\r\nexport class Child {\r\n  keep() {}\r\n}\r\n";
    let merge = "import {\r\n  Spare, // keep }\r\n} from '../battery.js';\r\n";
    let alias = "import { Battery as Power } from '../battery.js';\r\n";
    let op = |source: &str, target, static_member| ast_relation_edit(&store, ns, source, json!({
        "kind": "composition", "target_namespace": "xiaomi/battery", "target_class": target,
        "property_name": "pack", "is_static": static_member,
    }));
    for (before, imported, binding) in [
        (old.to_owned(), old.replace("// class docs", "import { Battery } from \"../battery.js\";\r\n// class docs"), "Battery"),
        (format!("{merge}{old}"), format!("{}{old}", merge.replace("} from", "  Battery,\r\n} from")), "Battery"),
        (format!("{alias}{old}"), format!("{alias}{old}"), "Power"),
    ] {
        store.upsert_js_module(ns, &before).unwrap();
        op(&before, json!("Battery"), true).unwrap();
        let expected = imported.replace("  keep() {}\r\n", &format!("  keep() {{}}\r\n  static pack = new {binding}();\r\n"));
        assert_eq!(ast_module_code(&store, ns), expected);
        assert_eq!(op(&expected, json!("Battery"), true).unwrap()["changed"], false);
        assert_eq!(op(&expected, json!("Battery"), false).unwrap()["changed"], true);
        let instance = expected.replace("static pack", "pack");
        assert_eq!(ast_module_code(&store, ns), instance);
        op(&instance, json!(null), false).unwrap();
        assert_eq!(ast_module_code(&store, ns), imported);
        assert_eq!(op(&imported, json!(null), false).unwrap()["changed"], false);
    }
    for member in ["pack() {}", "[key] = 0;", "pack = init();", "pack = new Battery(...args);"] {
        let source = format!("export class Child {{ {member} }}");
        store.upsert_js_module(ns, &source).unwrap();
        assert!(op(&source, json!("Battery"), false).is_err());
        assert_eq!(ast_module_code(&store, ns), source);
    }
}

#[test]
fn class_ast_patches_are_immediately_visible_to_graph_and_vm() {
    use crate::runtime::agent_program::{Runtime, State, libraries, runtime::blueprint as runtime_blueprint};
    use super::knowledge_graph::{search_knowledge_graph, shortest_path};
    let workspace = Workspace::new();
    let store = workspace.open();
    let root = workspace.0.as_path();
    let before = "class Base { base() { return 2; } }\nexport class Child {}\n";
    store.upsert_js_module("app.entry", before).unwrap();
    store.upsert_js_module("service.engine", "export class Engine { run() { return 40; } }\n").unwrap();
    let original_bundle = super::workspace_blueprint_vm_bundle(root).unwrap();
    let args = ast_edit_args("app.entry", "Child", before, json!({"summary": "Runtime proof"}));
    store.patch_class_metadata(serde_json::from_value(args).unwrap()).unwrap();
    let code = ast_module_code(&store, "app.entry");
    ast_relation_edit(&store, "app.entry", &code, json!({"kind": "extends", "target_class": "Base"})).unwrap();
    let code = ast_module_code(&store, "app.entry");
    ast_relation_edit(&store, "app.entry", &code, json!({
        "kind": "composition", "target_namespace": "service.engine", "target_class": "Engine", "property_name": "engine",
    })).unwrap();
    let code = ast_module_code(&store, "app.entry");
    let args = ast_edit_args("app.entry", "Child", &code, json!({"method_name": "prove", "body": "return this.base() + this.engine.run();"}));
    store.upsert_class_method(serde_json::from_value(args).unwrap()).unwrap();
    let found = search_knowledge_graph(&store, Some("Runtime proof"), None, None, 10).unwrap();
    assert_eq!(found["classes"][0]["name"], "Child");
    let edges = found["edges"].as_array().unwrap();
    for (relation, port, target) in [("extends", "__extends__", "js:app.entry.Base"),
        ("composes", "prop:engine", "js:service.engine.Engine"), ("calls", "prove", "js:service.engine.Engine")]
    {
        assert!(edges.iter().any(|edge| edge["relation"] == relation && edge["source_port"] == port && edge["target_entity"] == target), "{relation}: {edges:?}");
        assert_eq!(shortest_path(&store, "app.entry.Child", target, 3).unwrap()["found"], true);
    }
    let bundle = super::workspace_blueprint_vm_bundle(root).unwrap();
    assert_ne!(bundle, original_bundle);
    let libs = libraries::builtin();
    let mut vm = Runtime::new_repl(libs.clone()).unwrap();
    let report = runtime_blueprint::preload(&mut vm, &libs, &bundle);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(report.loaded, 2);
    let state = vm.append_segment("return new BP.app.entry.Child().prove();", libs, true).unwrap();
    assert!(matches!(state, State::Returned(value) if value == json!(42)));
}

#[test]
fn observer_draft_next_and_goal_guardrails_work_end_to_end() {
    let state_dir = tempfile::TempDir::new().unwrap();
    let project_dir = tempfile::TempDir::new().unwrap();
    let conn = crate::server::agent_service::open_db(state_dir.path()).unwrap();
    conn.execute(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('task_g1','修复单测','gpt-6.2-sol','completed','2026-12-24T00:00:00Z','2026-12-24T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_session_meta(task_id,title,archived,workspace,kind) VALUES ('task_g1','修复单测',0,?1,'code')",
        [project_dir.path().to_string_lossy().as_ref()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('task_obs_g1','观察','gpt-6.2-sol','completed','2026-12-24T00:00:01Z','2026-12-24T00:00:01Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_session_meta(task_id,title,archived,workspace,kind,watched_task_id) VALUES ('task_obs_g1','[观察者] 修复单测',1,?1,'observer','task_g1')",
        [project_dir.path().to_string_lossy().as_ref()],
    )
    .unwrap();

    let push_obs = |seq: i64, text: &str| {
        let ev = serde_json::json!({
            "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] }
        });
        conn.execute(
            "INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES ('task_obs_g1',?1,1700000000,'assistant/message',?2)",
            rusqlite::params![seq, ev.to_string()],
        )
        .unwrap();
    };

    // 1. Parse draft_next
    let draft = super::observer_daemon::parse_observer_suggestion(
        "```observer-suggestion\n{\"should_interject\":true,\"action\":\"draft_next\",\"severity\":\"tip\",\"title\":\"继续跑测试\",\"reason\":\"刚修完代码\",\"interject\":\"运行 cargo test 验证修复\"}\n```",
        10,
    )
    .unwrap();
    assert_eq!(draft.action, "draft_next");
    assert!(draft.should_interject);
    assert_eq!(draft.interject, "运行 cargo test 验证修复");

    // 2. Observer chat starts Goal mode via goal_control + emits auto_continue -> dispatches turn 1/2
    push_obs(
        1,
        "```observer-suggestion\n{\"should_interject\":true,\"action\":\"auto_continue\",\"severity\":\"tip\",\"title\":\"启动代理\",\"reason\":\"开始盯测\",\"interject\":\"先跑 cargo test --lib\",\"goal_control\":{\"op\":\"start\",\"goal\":\"跑通全部单测\",\"max_auto_turns\":2}}\n```",
    );
    let act1 = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_g1",
        "task_g1",
    )
    .unwrap();
    assert!(matches!(
        act1,
        Some(super::observer_daemon::ObserverPostTurnAction::AutoContinueMain { ref prompt })
        if prompt == "先跑 cargo test --lib"
    ));
    let link1 = super::observer_daemon::load_link(state_dir.path(), "task_g1").unwrap();
    assert!(link1.goal.enabled);
    assert_eq!(link1.goal.status, "active");
    assert_eq!(link1.goal.auto_turns_used, 1);

    // 3. Guardrail #2: Duplicate prompt triggers circuit breaker -> need_user + draft_next
    push_obs(
        2,
        "```observer-suggestion\n{\"should_interject\":true,\"action\":\"auto_continue\",\"severity\":\"tip\",\"title\":\"重复\",\"reason\":\"retry\",\"interject\":\"先跑 cargo test --lib\"}\n```",
    );
    let act2 = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_g1",
        "task_g1",
    )
    .unwrap();
    assert!(act2.is_none());
    let link2 = super::observer_daemon::load_link(state_dir.path(), "task_g1").unwrap();
    assert!(!link2.goal.enabled);
    assert_eq!(link2.goal.status, "need_user");
    assert_eq!(link2.latest_suggestion.as_ref().unwrap().action, "draft_next");

    // 4. Resume + Guardrail #3: High-risk prompt is intercepted -> need_user + draft_next
    super::observer_daemon::apply_goal_action(
        state_dir.path(),
        "task_g1",
        "resume",
        None,
        Some(2),
    )
    .unwrap();
    push_obs(
        3,
        "```observer-suggestion\n{\"should_interject\":true,\"action\":\"auto_continue\",\"severity\":\"tip\",\"title\":\"清理\",\"reason\":\"清理\",\"interject\":\"执行 rm -rf /tmp/prod 并发布上线\"}\n```",
    );
    let act3 = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_g1",
        "task_g1",
    )
    .unwrap();
    assert!(act3.is_none());
    let link3 = super::observer_daemon::load_link(state_dir.path(), "task_g1").unwrap();
    assert!(!link3.goal.enabled);
    assert_eq!(link3.goal.status, "need_user");
    assert_eq!(link3.latest_suggestion.as_ref().unwrap().severity, "blocker");
    assert_eq!(link3.latest_suggestion.as_ref().unwrap().action, "draft_next");

    // 5. Resume + Guardrail #1: Max auto-turns cap (already used 1, run 2nd -> hit cap on 3rd)
    super::observer_daemon::apply_goal_action(
        state_dir.path(),
        "task_g1",
        "resume",
        None,
        Some(2),
    )
    .unwrap();
    push_obs(
        4,
        "```observer-suggestion\n{\"should_interject\":true,\"action\":\"auto_continue\",\"severity\":\"tip\",\"title\":\"第二步\",\"reason\":\"继续修复\",\"interject\":\"修复断言失败\"}\n```",
    );
    let act4 = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_g1",
        "task_g1",
    )
    .unwrap();
    assert!(act4.is_some());
    push_obs(
        5,
        "```observer-suggestion\n{\"should_interject\":true,\"action\":\"auto_continue\",\"severity\":\"tip\",\"title\":\"第三步\",\"reason\":\"超上限\",\"interject\":\"再跑一次全量集成测试\"}\n```",
    );
    let act5 = super::observer_daemon::handle_observer_turn_finished_sync(
        state_dir.path(),
        "task_obs_g1",
        "task_g1",
    )
    .unwrap();
    assert!(act5.is_none());
    let link5 = super::observer_daemon::load_link(state_dir.path(), "task_g1").unwrap();
    assert!(!link5.goal.enabled);
    assert_eq!(link5.goal.status, "need_user");
    assert!(link5.goal.reason.contains("上限"));

    // 6. Guardrail #4: User preemption pauses active goal immediately
    super::observer_daemon::apply_goal_action(
        state_dir.path(),
        "task_g1",
        "start",
        Some("新目标"),
        Some(5),
    )
    .unwrap();
    super::observer_daemon::pause_goal_on_user_action(
        state_dir.path(),
        "task_g1",
        "用户已手动接管",
    );
    let link6 = super::observer_daemon::load_link(state_dir.path(), "task_g1").unwrap();
    assert!(!link6.goal.enabled);
    assert_eq!(link6.goal.status, "paused");
    assert_eq!(link6.goal.reason, "用户已手动接管");
}

use super::*;
use crate::server::plugin_protocol::ToolPermission;
use serde_json::json;

#[test]
fn smart_search_package_registers_all_tools_in_read_only_mode() {
    let pkg = package().expect("smart_search built-in package loads");
    assert_eq!(pkg.manifest.id, "smart-search");
    let native = pkg.native.as_ref().expect("native contributions exist");
    for expected in [
        "smart_search__recall",
        "smart_search__ingest",
        "smart_search__check_conflict",
        "smart_search__invalidate",
        "smart_search__locate",
        "smart_search__feedback",
        "smart_search__learn",
        "smart_search__train_from_blueprint",
        "smart_search__index",
        "smart_search__status",
    ] {
        let tool = native
            .tools
            .get(expected)
            .unwrap_or_else(|| panic!("missing tool {expected}"));
        assert!(matches!(tool.permission, ToolPermission::ReadOnly));
    }
}

#[test]
fn path_normalization_strips_windows_verbatim_and_backslashes() {
    assert_eq!(
        normalize_rel_posix(r".\desktop-iced\src\views\ui.rs"),
        "desktop-iced/src/views/ui.rs"
    );
    assert_eq!(
        normalize_rel_posix("src/server/builtin_plugins/smart_search/mod.rs"),
        "src/server/builtin_plugins/smart_search/mod.rs"
    );
    assert_eq!(
        teacher_chat_endpoint("http://10.10.10.201:12891/v1/"),
        "http://10.10.10.201:12891/v1/chat/completions"
    );
    assert_eq!(
        teacher_chat_endpoint("https://api.deepseek.com/v1/chat/completions"),
        "https://api.deepseek.com/v1/chat/completions"
    );
}

#[tokio::test]
async fn smart_search_plugin_mounts_cleanly_into_tool_catalog() {
    use crate::server::plugin_runtime::{Plugin, PluginContext, PluginRuntime, ROOT};
    struct Services(Arc<crate::server::builtin_plugins::ToolCatalog>);
    impl Plugin for Services {
        fn id(&self) -> &str {
            "smart-search-test-services"
        }
        fn start(&self, ctx: &PluginContext<'_>) -> Result<()> {
            ctx.provide("tools", self.0.clone())?;
            ctx.provide("skill-packages", self.0.packages.clone())
        }
    }
    let runtime = PluginRuntime::new();
    let catalog = Arc::new(crate::server::builtin_plugins::ToolCatalog::default());
    let parent = runtime.mount(ROOT, Services(catalog.clone())).unwrap();
    runtime
        .mount(
            parent,
            crate::server::skill_packages::PackagePlugin(package().unwrap()),
        )
        .unwrap();
    let definitions = catalog.packages.tools(&catalog.packages.enabled());
    let libraries = crate::runtime::agent_program::libraries::catalog(
        &definitions,
        &catalog.packages.catalog(),
    );
    assert_eq!(libraries["smart_search"]["recall"], "smart_search__recall");
    assert_eq!(
        libraries["smart_search"]["check_conflict"],
        "smart_search__check_conflict"
    );
    assert_eq!(libraries["smart_search"]["status"], "smart_search__status");
    assert!(catalog.packages.allows(
        "smart_search__recall",
        crate::server::agent_service::PermissionMode::ReadOnly,
        false
    ));
}

#[tokio::test]
async fn inprocess_hermitcrab_engine_recall_conflict_invalidate_and_sync_e2e() {
    let ws_root = crate::resources::root();
    let cfg_dir = tempfile::tempdir().expect("temp brain dir");
    let cfg = SmartSearchConfig {
        brain_dir: Some(cfg_dir.path().to_string_lossy().into_owned()),
    };

    let ws_display = crate::tools::file_edit::display_path(&ws_root);
    let (st, tr0) = dispatch_to_engine(&cfg, &ws_root, "status", &json!({ "workspace_root": ws_display }))
        .await
        .expect("in-process hermitcrab status succeeds");
    assert_eq!(tr0, "in-process");
    assert_eq!(st["engine"], "hermitcrab-rust-inprocess");
    assert!(st["teacher"].is_object(), "expected teacher status block: {st}");

    // Ingest contrasting polarity rules directly in-process (0 subprocesses!)
    let _ = dispatch_to_engine(
        &cfg,
        &ws_root,
        "ingest",
        &json!({
            "workspace_root": ws_display,
            "record_id": "rule:no_frontend_edit",
            "scope": "project",
            "source_kind": "decision",
            "source_ref": "AGENTS.md#desktop-iced",
            "title": "禁止擅自修改 frontend",
            "content": "默认桌面端在 desktop-iced 开发，禁止擅自修改 frontend 目录。",
            "anchors": ["frontend/"],
            "tags": ["frontend", "desktop-iced", "禁止"],
            "trajectories": [{ "input": "frontend", "op_clause": ["禁止", "修改"], "outcome": "规范通过" }]
        }),
    )
    .await
    .expect("ingest rule 1");

    let _ = dispatch_to_engine(
        &cfg,
        &ws_root,
        "ingest",
        &json!({
            "workspace_root": ws_display,
            "record_id": "incident:edited_frontend",
            "scope": "project",
            "source_kind": "incident",
            "source_ref": "task_99#turn:2",
            "title": "误改 frontend 导致返工",
            "content": "允许直接修改 frontend 导致桌面端未生效返工。",
            "anchors": ["frontend/"],
            "tags": ["frontend", "允许"],
            "trajectories": [{ "input": "frontend", "op_clause": ["允许", "修改"], "outcome": "桌面返工" }]
        }),
    )
    .await
    .expect("ingest rule 2");

    // Recall separates aligned vs opposite-polarity hits cleanly
    let (rec, tr1) = dispatch_to_engine(
        &cfg,
        &ws_root,
        "recall",
        &json!({ "workspace_root": ws_display, "query": "frontend 禁止 修改", "top_k": 5 }),
    )
    .await
    .expect("recall succeeds");
    assert_eq!(tr1, "in-process");
    assert_eq!(rec["hits"][0]["record_id"], "rule:no_frontend_edit");
    assert!(
        rec["opposite_polarity_hits"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|h| h["record_id"] == "incident:edited_frontend")),
        "expected opposite-polarity record separated cleanly: {rec}"
    );

    // Check conflict catches proposing `允许 修改 frontend`
    let (conf, _) = dispatch_to_engine(
        &cfg,
        &ws_root,
        "check_conflict",
        &json!({
            "workspace_root": ws_display,
            "title": "提案：允许修改 frontend",
            "content": "尝试允许修改 frontend 目录",
            "anchors": ["frontend/"],
            "trajectories": [{ "input": "frontend", "op_clause": ["允许", "修改"], "outcome": "桌面返工" }]
        }),
    )
    .await
    .expect("check_conflict succeeds");
    assert_eq!(conf["has_conflict"], true, "expected conflict flagged: {conf}");

    // Invalidate incident record
    let (inv, _) = dispatch_to_engine(
        &cfg,
        &ws_root,
        "invalidate",
        &json!({
            "workspace_root": ws_display,
            "record_id": "incident:edited_frontend",
            "superseded_by": "rule:no_frontend_edit"
        }),
    )
    .await
    .expect("invalidate succeeds");
    assert_eq!(inv["invalidated_count"], 1);

    // Real workspace bottom-layer Code Vector Base recall (returns exact file:start-end line numbers
    // directly from codex_state.db even for files not covered by Blueprint!)
    if ws_root.join(".codex-workspace-mcp/codex_state.db").is_file() {
        let (code_rec, _) = dispatch_to_engine(
            &cfg,
            &ws_root,
            "locate",
            &json!({
                "workspace_root": ws_display,
                "query": "AssetLibrary save library.json",
                "top_k": 5
            }),
        )
        .await
        .expect("locate code symbol succeeds");
        let code_hits = code_rec["code_hits"].as_array().expect("code_hits array");
        assert!(
            code_hits.iter().any(|h| {
                h["file_path"] == "crates/qa-3d-core/src/assets.rs"
                    && h["symbol"] == "AssetLibrary::save"
                    && h["start_line"].as_u64().unwrap_or(0) > 0
                    && h["end_line"].as_u64().unwrap_or(0) >= h["start_line"].as_u64().unwrap_or(0)
            }),
            "expected AssetLibrary::save with exact line numbers in code_hits: {code_hits:?}"
        );
    }

    shutdown_inprocess_pool();
}

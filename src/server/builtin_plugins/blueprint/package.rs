use super::{
    impact, js_modules, knowledge_graph, model::*, observer_blueprint::*, runtime_graph,
    store::Store, verify,
};
use crate::server::{
    builtin_plugins::ToolHandler,
    plugin_protocol::{NativeContributions, NativeTool, ToolPermission},
    skill_packages::Package,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path},
    sync::Arc,
};

pub(super) fn definitions() -> Vec<Value> {
    serde_json::from_str(include_str!("tool.json")).expect("compiled blueprint tool definitions")
}
pub(super) fn graph_view(store: &Store, id: &str, canvas: bool) -> Result<Value> {
    let graph = store.graph(id)?.context("graph not found")?;
    let ids = graph
        .nodes
        .iter()
        .map(|n| n.entity_id.as_str())
        .collect::<BTreeSet<_>>();
    let entities = store
        .entities()?
        .entities
        .into_iter()
        .filter(|e| ids.contains(e.id.as_str()))
        .collect::<Vec<_>>();
    let manifest = store.manifest()?;
    let verification = verify::verify(
        store,
        manifest.as_ref(),
        &entities,
        std::slice::from_ref(&graph),
        &[],
    );
    let chains = runtime_graph::compute_chains(std::slice::from_ref(&graph), &entities);
    let mut value = serde_json::to_value(graph)?;
    if !canvas {
        value.as_object_mut().unwrap().remove("nodes");
    }
    Ok(json!({"graph":value,"entities":entities,"statuses":verification.entities,"chains":chains}))
}

pub(super) fn playbook_view(store: &Store, id: &str) -> Result<Value> {
    let playbook = store.playbook(id)?.context("playbook not found")?;
    let manifest = store.manifest()?;
    let verification = verify::verify(
        store,
        manifest.as_ref(),
        &[],
        &[],
        std::slice::from_ref(&playbook),
    );
    let status = verification
        .playbooks
        .get(&playbook.id)
        .cloned()
        .unwrap_or_default();
    Ok(json!({"playbook": playbook, "status": status}))
}

fn accepts_workspace_write(name: &str) -> bool {
    name.starts_with("blueprint__upsert_")
        || matches!(
            name,
            "blueprint__resolve_inbox"
                | "blueprint__patch_class_metadata"
                | "blueprint__set_class_relation"
                | "blueprint__prune_stale"
        )
}

fn execute(workspace: &Path, name: &str, args: Value) -> Result<Value> {
    let writable = accepts_workspace_write(name);
    ensure!(
        !writable || args.get("workspace_root").is_none(),
        "blueprint writes are limited to the current workspace"
    );
    let selected = args["workspace_root"]
        .as_str()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(Path::new)
        .unwrap_or(workspace);
    let root = if selected.is_absolute() {
        selected.to_owned()
    } else {
        workspace.join(selected)
    };
    let store = Store::open(&root)?;
    Ok(match name {
        "blueprint__overview" => {
            let manifest = store.manifest()?;
            let pending_inbox = store
                .inbox()
                .unwrap_or_default()
                .into_iter()
                .filter(|item| item.status == ObserverSubmissionStatus::Pending)
                .count();
            let liveness_summary = knowledge_graph::build_knowledge_graph(&store)
                .ok()
                .filter(|kg| !kg.nodes.is_empty() || !kg.edges.is_empty())
                .map(|kg| {
                    let snap = verify::inspect_kg_top_down(&store, &kg, None);
                    json!({
                        "has_live_workspace_code": snap.has_live_workspace_code,
                        "missing_entities": snap.pruned_entities.len(),
                        "drifted_entities": snap.drifted_entities.len(),
                        "pruned_relations": snap.pruned_relations.len(),
                        "drifted_relations": snap.drifted_relations.len(),
                        "minimal_update_count": snap.minimal_updates.len(),
                        "needs_repair": snap.has_live_workspace_code && !snap.minimal_updates.is_empty()
                    })
                });
            json!({
                "exists": manifest.is_some(),
                "manifest": manifest,
                "pending_inbox": pending_inbox,
                "liveness": liveness_summary
            })
        }
        "blueprint__open" => {
            runtime_graph::build_runtime_graph(&store, args["graph_id"].as_str())?
        }
        "blueprint__search" => knowledge_graph::search_knowledge_graph(
            &store,
            args["query"].as_str(),
            args["namespace"].as_str(),
            args["file_path"].as_str(),
            args["limit"].as_u64().unwrap_or(12) as usize,
        )?,
        "blueprint__graph_path" => knowledge_graph::shortest_path(
            &store,
            args["from"].as_str().context("from class is required")?,
            args["to"].as_str().context("to class is required")?,
            args["max_depth"].as_u64().unwrap_or(6) as usize,
        )?,
        "blueprint__read_module" => {
            let ns = args["namespace"].as_str().context("namespace is required")?;
            let module = store
                .read_js_module(ns)?
                .with_context(|| format!("blueprint module `{ns}` not found"))?;
            let parsed = js_modules::parse_js_module(&module.namespace, &module.code)?;
            super::ast_patch::module_value(parsed)?
        }
        "blueprint__patch_class_metadata" => {
            serde_json::to_value(store.patch_class_metadata(serde_json::from_value(args)?)?)?
        }
        "blueprint__upsert_class_method" => {
            let patch: super::ast_patch::MethodPatch = serde_json::from_value(args)?;
            serde_json::to_value(store.upsert_class_method(patch)?)?
        }
        "blueprint__set_class_relation" => {
            let patch: super::ast_patch::RelationPatch = serde_json::from_value(args)?;
            serde_json::to_value(store.set_class_relation(patch)?)?
        }
        "blueprint__upsert_module" => {
            let ns = args["namespace"].as_str().context("namespace is required")?;
            let code = args["code"].as_str().context("code is required")?;
            let parsed = store.upsert_js_module(ns, code)?;
            json!({
                "namespace": parsed.namespace,
                "rel_file": parsed.rel_file,
                "classes": parsed.classes.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
                "class_count": parsed.classes.len()
            })
        }
        "blueprint__upsert_relations" => {
            let incoming: Vec<SemanticRelation> =
                serde_json::from_value(args["relations"].clone()).unwrap_or_default();
            let replace_all = args["replace_all"].as_bool().unwrap_or(false);
            let stored = store.upsert_relations(incoming, replace_all)?;
            json!({ "relation_count": stored.relations.len() })
        }
        "blueprint__read_graph" => graph_view(
            &store,
            args["graph_id"].as_str().context("graph_id is required")?,
            false,
        )?,
        "blueprint__read_playbook" => playbook_view(
            &store,
            args["playbook_id"]
                .as_str()
                .context("playbook_id is required")?,
        )?,
        "blueprint__recall_turn" => {
            ensure!(workspace.join(".codex-workspace-mcp/codex_state.db").is_file(), "blueprint__recall_turn requires host state database context");
            let task = args["task_id"].as_str().context("task_id is required")?;
            let turn = args["turn"].as_u64().context("turn is required")? as usize;
            let project_workspace = crate::context::session_browser::task_workspace(workspace, task)
                .unwrap_or_else(|_| workspace.to_path_buf());
            let conn = crate::server::agent_service::open_db(workspace)?;
            serde_json::to_value(super::turn_evidence::read_or_extract(&conn, &project_workspace, task, turn)?)?
        }
        "blueprint__inspect_session" => {
            ensure!(
                workspace.join(".codex-workspace-mcp/codex_state.db").is_file(),
                "blueprint__inspect_session requires host state database context"
            );
            super::session_dossier::inspect_session(workspace, &args)?
        }
        "blueprint__list_inbox" => {
            let status_filter = args["status"].as_str().map(str::trim).filter(|s| !s.is_empty());
            let items: Vec<ObserverSubmission> = store
                .inbox()?
                .into_iter()
                .filter(|item| match status_filter {
                    Some("pending") => item.status == ObserverSubmissionStatus::Pending,
                    Some("merged") => item.status == ObserverSubmissionStatus::Merged,
                    Some("dismissed") => item.status == ObserverSubmissionStatus::Dismissed,
                    _ => true,
                })
                .collect();
            json!({"submissions": items, "count": items.len()})
        }
        "blueprint__resolve_inbox" => {
            let id = args["id"].as_str().context("id is required")?;
            let patch: ObserverSubmissionPatch = serde_json::from_value(args.clone())?;
            let updated = store.update_observer_note_status(id, patch)?;
            serde_json::to_value(updated)?
        }
        "blueprint__impact" => {
            serde_json::to_value(impact::impact(&store, serde_json::from_value(args)?)?)?
        }
        "blueprint__verify_sync" => {
            let manifest = store.manifest()?;
            let graphs = manifest
                .as_ref()
                .map(|m| store.all_graphs(m))
                .transpose()?
                .unwrap_or_default();
            let playbooks = manifest
                .as_ref()
                .map(|m| store.all_playbooks(m))
                .transpose()?
                .unwrap_or_default();
            let entities = if manifest.is_some() {
                store.entities()?.entities
            } else {
                Vec::new()
            };
            serde_json::to_value(verify::verify(
                &store,
                manifest.as_ref(),
                &entities,
                &graphs,
                &playbooks,
            ))?
        }
        "blueprint__prune_stale" => {
            let dry_run = args["dry_run"].as_bool().unwrap_or(false);
            serde_json::to_value(verify::prune_stale(&store, dry_run)?)?
        }
        "blueprint__upsert_entities" => {
            let all = store.upsert_entities(serde_json::from_value(args)?)?;
            json!({"entity_count":all.entities.len()})
        }
        "blueprint__upsert_graph" => {
            let update: GraphUpdate = serde_json::from_value(args)?;
            let id = update.id.clone().context("id is required")?;
            let graph = store.upsert_graph(&id, update)?;
            json!({"id":id,"node_count":graph.nodes.len(),"edge_count":graph.edges.len()})
        }
        "blueprint__upsert_playbook" => {
            let update: PlaybookUpdate = serde_json::from_value(args)?;
            let id = update.id.clone().context("id is required")?;
            let playbook = store.upsert_playbook(&id, update)?;
            json!({
                "id": playbook.id,
                "title": playbook.title,
                "anchor_count": playbook.anchor_files.len(),
                "related_graphs": playbook.related_graphs.len()
            })
        }
        _ => anyhow::bail!("unknown blueprint tool"),
    })
}

pub(in crate::server::builtin_plugins) fn package() -> Result<Package> {
    let tools = definitions()
        .into_iter()
        .map(|definition| {
            let name = definition["name"]
                .as_str()
                .expect("blueprint tool name")
                .to_owned();
            let permission =
                if accepts_workspace_write(&name) {
                    ToolPermission::WorkspaceWrite
                } else {
                    ToolPermission::ReadOnly
                };
            let target = name.clone();
            let handler: ToolHandler = Arc::new(move |workspace, _, args| {
                let target = target.clone();
                Box::pin(async move {
                    #[cfg(all(not(test), feature = "experimental-smart-search"))]
                    let (ws_root, target_for_hook) = (workspace.root().to_path_buf(), target.clone());
                    let res = tokio::task::spawn_blocking(move || execute(workspace.root(), &target, args))
                        .await??;
                    #[cfg(all(not(test), feature = "experimental-smart-search"))]
                    if accepts_workspace_write(&target_for_hook) {
                        crate::server::builtin_plugins::smart_search::spawn_background_blueprint_train(ws_root);
                    }
                    Ok(res)
                })
            });
            (
                name,
                NativeTool {
                    definition,
                    handler,
                    permission,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let root = crate::resources::root();
    crate::server::skill_packages::load_builtin(
        &root.join("src/server/builtin_plugins/blueprint"),
        Arc::new(NativeContributions {
            tools,
            frontend_entries: vec!["blueprint.workbench".into()],
            on_unmount: None,
        }),
    )
}

#[cfg(test)]
mod metadata_tool_tests {
    use super::*;

    #[test]
    fn provenance_patch_is_idempotent_bounded_and_preserves_class_source() {
        let workspace = tempfile::TempDir::new().unwrap();
        let root = workspace.path();
        let source = "// file note\nexport class App {\n  // preserve method note\n  run() { return 7; }\n}\n";
        execute(root, "blueprint__upsert_module", json!({"namespace":"app","code":source})).unwrap();
        let mut module = execute(root, "blueprint__read_module", json!({"namespace":"app"})).unwrap();
        let patch = |hash: &Value, turn: usize, note: &str| json!({
            "namespace":"app", "class_name":"App", "expected_code_hash":hash,
            "add_provenance":{"task_id":"task-a","turn":turn,"seq":turn as i64,"note":note,"updated_at":format!("2026-01-{turn:02}")}
        });
        execute(root, "blueprint__patch_class_metadata", patch(&module["code_hash"], 1, "first")).unwrap();
        module = execute(root, "blueprint__read_module", json!({"namespace":"app"})).unwrap();
        execute(root, "blueprint__patch_class_metadata", patch(&module["code_hash"], 1, "updated")).unwrap();
        for turn in 2..=7 {
            module = execute(root, "blueprint__read_module", json!({"namespace":"app"})).unwrap();
            execute(root, "blueprint__patch_class_metadata", patch(&module["code_hash"], turn, "note")).unwrap();
        }
        module = execute(root, "blueprint__read_module", json!({"namespace":"app"})).unwrap();
        let provenance = module["classes"][0]["provenance"].as_array().unwrap();
        assert_eq!(provenance.len(), 5);
        assert!(provenance.iter().all(|item| item["turn"].as_u64().unwrap() >= 3));
        assert!(provenance.iter().any(|item| item["turn"] == 7));
        assert!(module["code"].as_str().unwrap().contains("// file note"));
        assert!(module["code"].as_str().unwrap().contains("// preserve method note\n  run() { return 7; }"));
    }

    #[test]
    fn recall_tool_reads_and_caches_a_historical_turn_card() {
        let workspace = tempfile::TempDir::new().unwrap();
        let conn = crate::server::agent_service::open_db(workspace.path()).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES ('historical','hello','fake','completed',0,0)", []).unwrap();
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data,node_id) VALUES ('historical',1,1,'user/message',?1,'request')",
            [json!({"turn":1,"message":{"content":"Explain architecture"}}).to_string()]).unwrap();
        drop(conn);
        let card = execute(workspace.path(), "blueprint__recall_turn", json!({"task_id":"historical","turn":1})).unwrap();
        assert_eq!(card["user_intent"], "Explain architecture");
        let conn = crate::server::agent_service::open_db(workspace.path()).unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM blueprint_turn_evidence WHERE task_id='historical' AND turn=1", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn knowledge_graph_exposes_class_and_relation_provenance() {
        let workspace = tempfile::TempDir::new().unwrap();
        let store = Store::open(workspace.path()).unwrap();
        store.upsert_js_module("app", "export class A { static provenance = [{task_id:'t',turn:2,note:'class',updated_at:'2026-02-02'}]; } export class B {}").unwrap();
        store.upsert_relations(vec![serde_json::from_value(json!({
            "id":"ab","source_entity":"app.A","target_entity":"app.B","relation":"calls",
            "provenance":[{"task_id":"t","turn":2,"note":"edge","updated_at":"2026-02-02"}]
        })).unwrap()], false).unwrap();
        let graph = knowledge_graph::build_knowledge_graph(&store).unwrap();
        assert_eq!(graph.nodes.iter().find(|node| node.name == "A").unwrap().provenance[0].turn, 2);
        assert_eq!(graph.edges.iter().find(|edge| edge.id == "ab").unwrap().provenance[0].note, "edge");
    }

    #[test]
    fn blueprint_metadata_tool_uses_read_hash_and_is_workspace_scoped() {
        let workspace = tempfile::TempDir::new().unwrap();
        let root = workspace.path();
        execute(root, "blueprint__upsert_module", json!({
            "namespace": "app", "code": "export class App {}",
        })).unwrap();
        let before = execute(root, "blueprint__read_module", json!({"namespace": "app"})).unwrap();
        let mut patch = json!({
            "namespace": "app", "class_name": "App", "summary": "Application",
            "expected_code_hash": before["code_hash"],
        });
        execute(root, "blueprint__patch_class_metadata", patch.clone()).unwrap();
        let after = execute(root, "blueprint__read_module", json!({"namespace": "app"})).unwrap();
        assert_ne!(after["code_hash"], before["code_hash"]);
        assert_eq!(after["classes"][0]["summary"], "Application");
        let stale = execute(root, "blueprint__patch_class_metadata", patch.clone()).unwrap_err();
        assert!(stale.to_string().contains("read it again"));
        patch["workspace_root"] = json!(root);
        let denied = execute(root, "blueprint__patch_class_metadata", patch).unwrap_err();
        assert!(denied.to_string().contains("current workspace"));
    }
}

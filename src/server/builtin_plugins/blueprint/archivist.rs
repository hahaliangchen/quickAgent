//! Background, workspace-serialized blueprint distillation for eligible main turns.
use super::turn_evidence::{self, TurnEvidenceCard};
use anyhow::Result;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::{collections::{HashMap, HashSet, VecDeque}, path::{Path, PathBuf}, sync::{LazyLock, Mutex}};

struct Job { state: crate::server::agent_service::AgentServiceState, task_id: String, turn: usize, project_workspace: PathBuf }
static PENDING: LazyLock<Mutex<HashMap<PathBuf, VecDeque<Job>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static RUNNING: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub(crate) fn on_main_turn_finished(state: crate::server::agent_service::AgentServiceState, task_id: String) {
    if state.plugin_cancel.is_cancelled() { return; }
    let root = state.workspace.root().to_path_buf();
    let task = task_id.clone();
    let state_for_job = state.clone();
    tokio::spawn(async move {
        let job_data = tokio::task::spawn_blocking(move || -> Result<Option<(usize, PathBuf)>> {
            let conn = crate::server::agent_service::open_db(&root)?;
            let task_kind: Option<(Option<String>, String, Option<String>)> = conn.query_row(
                "SELECT t.parent_task_id,t.status,m.kind FROM agent_tasks t LEFT JOIN agent_session_meta m ON m.task_id=t.id WHERE t.id=?1", [&task],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional()?;
            if !matches!(task_kind.as_ref(), Some((None, status, _)) if status == "completed" || status == "failed" || status == "cancelled") { return Ok(None); }
            if matches!(task_kind.as_ref().and_then(|row| row.2.as_deref()), Some("observer" | "blueprint" | "archivist"))
                || crate::server::builtin_plugins::blueprint::observer::is_observer_session(&root, "main", &task) { return Ok(None); }
            let project_workspace = crate::context::session_browser::task_workspace(&root, &task)
                .map_err(|error| anyhow::anyhow!("cannot resolve project workspace for {task}: {error}"))?;
            let project_workspace = normalize_project_workspace(&project_workspace);
            let turn: Option<i64> = conn.query_row(
                "SELECT MAX(CAST(json_extract(data,'$.turn') AS INTEGER)) FROM agent_task_events WHERE task_id=?1 AND kind='turn/end'", [&task], |row| row.get(0),
            )?;
            Ok(turn.and_then(|turn| usize::try_from(turn).ok()).filter(|turn| *turn > 0).map(|turn| (turn, project_workspace)))
        }).await.ok().and_then(Result::ok).flatten();
        let Some((turn, project_workspace)) = job_data else { return; };
        let key = project_workspace.clone();
        let should_start = {
            let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
            let queue = pending.entry(key.clone()).or_default();
            queue.retain(|job| job.task_id != task_id);
            queue.push_back(Job { state: state_for_job, task_id, turn, project_workspace });
            let mut running = RUNNING.lock().unwrap_or_else(|error| error.into_inner());
            running.insert(key.clone())
        };
        if should_start { tokio::spawn(run_workspace_queue(key)); }
    });
}

async fn run_workspace_queue(workspace: PathBuf) {
    loop {
        let job = {
            let mut queues = PENDING.lock().unwrap_or_else(|error| error.into_inner());
            match queues.get_mut(&workspace).and_then(VecDeque::pop_front) {
                Some(job) => Some(job),
                None => {
                    queues.remove(&workspace);
                    RUNNING.lock().unwrap_or_else(|error| error.into_inner()).remove(&workspace);
                    None
                }
            }
        };
        let Some(job) = job else { return; };
        if job.state.plugin_cancel.is_cancelled() { continue; }
        if let Err(error) = archive_turn(&job).await {
            tracing::warn!(task_id=%job.task_id, turn=job.turn, error=%error, "blueprint archivist failed");
            let _ = set_status(job.state.workspace.root(), &job.task_id, job.turn, "failed", json!({"error":clip(&error.to_string(), 300)})).await;
        }
    }
}

async fn archive_turn(job: &Job) -> Result<()> {
    let state_root = job.state.workspace.root().to_path_buf();
    let project_workspace = job.project_workspace.clone();
    let task = job.task_id.clone();
    let turn = job.turn;
    let card = tokio::task::spawn_blocking(move || {
        let conn = crate::server::agent_service::open_db(&state_root)?;
        turn_evidence::extract_turn_evidence(&conn, &project_workspace, &task, turn)
    }).await??;
    if !card.worth_archiving {
        return set_status(job.state.workspace.root(), &job.task_id, turn, "skipped", json!({})).await;
    }
    set_status(job.state.workspace.root(), &job.task_id, turn, "summarizing", json!({})).await?;
    let project_workspace = job.project_workspace.clone();
    let card_for_prompt = card.clone();
    let prompt = tokio::task::spawn_blocking(move || build_prompt(&project_workspace, &card_for_prompt)).await??;
    let (child, assistant_summary) = crate::server::agent_service::run_blueprint_archivist_child(
        job.state.clone(), job.task_id.clone(), turn, job.project_workspace.clone(), prompt,
    ).await?;
    let (nodes, edges) = child_touches(job.state.workspace.root(), &child)?;
    let status = if nodes.is_empty() && edges.is_empty() { "skipped" } else { "applied" };
    set_status(job.state.workspace.root(), &job.task_id, turn, status, json!({
        "summary":if assistant_summary.trim().is_empty() { "本轮无需更新蓝图".to_owned() } else { clip(&assistant_summary, 280) },
        "touched_nodes":nodes, "touched_edges":edges, "undo_id":null,
        "child_task_id":child,
    })).await
}

fn normalize_project_workspace(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let stripped = crate::tools::file_edit::strip_verbatim_prefix(&resolved);
    PathBuf::from(stripped.to_string_lossy().replace('\\', "/"))
}


fn build_prompt(root: &Path, card: &TurnEvidenceCard) -> Result<String> {
    let store = super::store::Store::open(root)?;
    let query = card.user_intent.chars().take(220).collect::<String>();
    let related = super::knowledge_graph::search_knowledge_graph(&store, Some(&query), None, None, 8).unwrap_or_else(|_| json!({"nodes":[],"edges":[]}));
    Ok(format!("你是 KnowledgeGraphArchivist（通用知识图谱归档器），把已完成会话轮次沉淀为可复用知识图谱。\n严格规则：依据领域选择 code.*、domain.*、docs.*、data.*、ops.*、decision.* 命名空间，使用 static kind 与 static tags 标注实体；纯知识实体记录 summary、rules、anchors 与关系，不要写空方法；只依据 evidence 与相关图谱事实；先调用 blueprint.search/read_module 查证并合并现有类；若相关图谱中发现 `liveness: \"missing\"`、`pruned_edges` 或 `minimal_updates`（说明项目在其他地方被改动导致实体或边失效），先调用 `blueprint.prune_stale({{}})` 自动清理悬空关系，并仅针对最小脏点增量修补（切勿全量重写未受影响的模块）；绝不触碰业务源码、shell、网络、Git 或其他项目数据；只使用已开放的 blueprint 增量写工具。无稳定、可复用的知识且无需修补漂移时回答“本轮无需更新知识图谱”且不写入。写入类元数据时用 patch_class_metadata；显式关系用 upsert_relations。所有写入均由宿主强制标注来源 task_id={}、turn={}、seq={}，note 写简短事实。完成后用简短结论结束。\n\n本轮证据卡：\n{}\n\n已有相关蓝图（仅查证线索）：\n{}", serde_json::to_string(&card.task_id)?, card.turn, card.end_seq, serde_json::to_string(card)?, serde_json::to_string(&related)?))
}

fn child_touches(root: &Path, child: &str) -> Result<(Vec<String>, Vec<String>)> {
    let conn = crate::server::agent_service::open_db(root)?;
    let mut stmt = conn.prepare("SELECT kind,data FROM agent_task_events WHERE task_id=?1 AND kind IN ('tool/call','tool/result') ORDER BY seq")?;
    let rows = stmt.query_map([child], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)))?;
    let mut calls=HashMap::<String,(String,Value)>::new();
    let mut succeeded=HashMap::<String,Value>::new();
    for row in rows {
        let (kind,raw)=row?;
        let Ok(data)=serde_json::from_str::<Value>(&raw) else {continue};
        if kind=="tool/call" {
            let Some(id)=data["callId"].as_str() else {continue};
            let args=data["arguments"].as_str().and_then(|raw|serde_json::from_str(raw).ok()).unwrap_or_else(||data["arguments"].clone());
            calls.insert(id.to_owned(),(data["name"].as_str().unwrap_or_default().to_owned(),args));
        } else if data.pointer("/message/isError")!=Some(&Value::Bool(true))
            && let Some(id)=data.pointer("/message/toolCallId").and_then(Value::as_str) {
            let result = data.pointer("/meta/result").cloned().unwrap_or(Value::Null);
            succeeded.insert(id.to_owned(), result);
        }
    }
    let mut nodes=HashSet::new();
    let mut edges=HashSet::new();
    for (id,(name,args)) in calls {
        let Some(result) = succeeded.get(&id) else {continue;};
        if name.ends_with("patch_class_metadata") {
            nodes.insert(format!("{}.{}",args["namespace"].as_str().unwrap_or(""),args["class_name"].as_str().unwrap_or("")));
        }
        if name.ends_with("upsert_relations") {
            for relation in args["relations"].as_array().into_iter().flatten() {
                edges.insert(relation["id"].as_str().map(str::to_owned).unwrap_or_else(||format!("{}->{}",relation["source_entity"].as_str().unwrap_or(""),relation["target_entity"].as_str().unwrap_or(""))));
            }
        }
        if name.ends_with("upsert_class_method") || name.ends_with("set_class_relation") || name.ends_with("upsert_module") {
            if let Some(namespace)=args["namespace"].as_str() { nodes.insert(namespace.to_owned()); }
        }
        if name.ends_with("prune_stale") && args["dry_run"] != Value::Bool(true) {
            for pruned_rel in result["pruned_semantic_relations"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                edges.insert(format!("pruned:{pruned_rel}"));
            }
            for pruned_ent in result["pruned_legacy_entities"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                nodes.insert(format!("pruned:{pruned_ent}"));
            }
        }
    }
    Ok((nodes.into_iter().collect(),edges.into_iter().collect()))
}

async fn set_status(root: &Path, task: &str, turn: usize, status: &str, details: Value) -> Result<()> {
    let root=root.to_path_buf(); let task=task.to_owned(); let status=status.to_owned();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let conn=crate::server::agent_service::open_db(&root)?;
        turn_evidence::ensure_schema(&conn)?;
        conn.execute("UPDATE blueprint_turn_evidence SET archivist_status=?3,touched_blueprint_json=?4,undo_id=json_extract(?4,'$.undo_id'),assistant_summary=COALESCE(NULLIF(json_extract(?4,'$.summary'),''),assistant_summary),updated_at=CURRENT_TIMESTAMP WHERE task_id=?1 AND turn=?2",rusqlite::params![task,turn as i64,status,details.to_string()])?;
        let seq:i64=conn.query_row("SELECT COALESCE(MAX(seq),0)+1 FROM agent_task_events WHERE task_id=?1",[&task],|row|row.get(0))?;
        let event=json!({"turn":turn,"status":status,"details":details});
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES(?1,?2,?3,'blueprint/archivist_status',?4)",rusqlite::params![task,seq,chrono::Utc::now().timestamp_millis(),event.to_string()])?;
        Ok(())
    }).await??;
    Ok(())
}

pub(crate) fn enforce_write_provenance(root:&Path, child:&str, tool:&str, args:&mut Value)->Result<()> {
    let Some(tool)=tool.strip_prefix("mcp_") else {return Ok(())};
    if !matches!(tool,"blueprint__patch_class_metadata"|"blueprint__upsert_relations") {return Ok(())}
    let conn=crate::server::agent_service::open_db(root)?;
    let (parent,turn):(String,i64)=conn.query_row("SELECT parent_task_id,turn FROM blueprint_archivist_tasks WHERE child_task_id=?1",[child],|row|Ok((row.get(0)?,row.get(1)?)))?;
    let seq:Option<i64>=conn.query_row("SELECT end_seq FROM blueprint_turn_evidence WHERE task_id=?1 AND turn=?2",rusqlite::params![parent,turn],|row|row.get(0)).optional()?;
    let note = |value: &Value| value.as_str().map(str::trim).filter(|note| !note.is_empty())
        .map(|note| clip(note, 160)).unwrap_or_else(|| "archivist update".to_owned());
    let provenance = |note: String| json!({"task_id":parent,"turn":turn,"seq":seq,"note":note,"updated_at":chrono::Utc::now().to_rfc3339()});
    if tool=="blueprint__patch_class_metadata" {
        let note = note(&args["add_provenance"]["note"]);
        args["add_provenance"] = provenance(note);
    } else if let Some(relations)=args["relations"].as_array_mut() {
        for relation in relations {
            let saved_note = relation["provenance"][0]["note"].as_str()
                .or_else(|| relation["note"].as_str()).map(str::trim)
                .filter(|note| !note.is_empty()).map(|note| clip(note, 160))
                .unwrap_or_else(|| "archivist update".to_owned());
            relation["provenance"] = json!([provenance(saved_note)]);
        }
    }
    Ok(())
}

pub(crate) fn is_archivist_session(root:&Path, scope:&str, task:&str)->bool {
    if scope.starts_with("virtual:") { return false; }
    crate::server::agent_service::open_db(root).ok().and_then(|conn| conn.query_row("SELECT 1 FROM blueprint_archivist_tasks WHERE child_task_id=?1",[task],|row|row.get::<_,i64>(0)).ok()).is_some()
}

pub(crate) fn filter_libraries(libs:&mut crate::runtime::agent_program::libraries::Libraries) {
    libs.retain(|library,methods| match library.as_str() {
        "blueprint" => { methods.retain(|method,_| matches!(method.as_str(),"search"|"read_module"|"read_graph"|"read_playbook"|"overview"|"recall_turn"|"verify_sync"|"prune_stale"|"patch_class_metadata"|"upsert_class_method"|"set_class_relation"|"upsert_relations"|"upsert_module")); !methods.is_empty() }
        "io" => { methods.retain(|method,_| matches!(method.as_str(),"read"|"read_lines"|"read_chunk"|"search"|"stat")); !methods.is_empty() }
        _=>false,
    });
}

fn clip(raw:&str,max:usize)->String { raw.chars().take(max).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn child_touches_counts_only_successful_blueprint_writes() {
        let root=std::env::temp_dir().join(format!("archivist-touches-{}",crate::server::agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let conn=crate::server::agent_service::open_db(&root).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES('child','p','m','completed',0,0)",[]).unwrap();
        let call=|seq:i64,id:&str,class:&str| conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES('child',?1,0,'tool/call',?2)",rusqlite::params![seq,json!({"name":"mcp_blueprint__patch_class_metadata","callId":id,"arguments":{"namespace":"app","class_name":class}}).to_string()]).unwrap();
        call(1,"ok","A"); call(3,"failed","B");
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES('child',2,0,'tool/result',?1)",[json!({"message":{"toolCallId":"ok","isError":false}}).to_string()]).unwrap();
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data) VALUES('child',4,0,'tool/result',?1)",[json!({"message":{"toolCallId":"failed","isError":true}}).to_string()]).unwrap();
        drop(conn);
        let (nodes,edges)=child_touches(&root,"child").unwrap();
        assert_eq!(nodes,vec!["app.A"]); assert!(edges.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn write_provenance_is_forced_to_the_parent_turn() {
        let root=std::env::temp_dir().join(format!("archivist-provenance-{}",crate::server::agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let conn=crate::server::agent_service::open_db(&root).unwrap();
        turn_evidence::ensure_schema(&conn).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES('parent','p','m','completed',0,0)",[]).unwrap();
        conn.execute("INSERT INTO blueprint_archivist_tasks(child_task_id,parent_task_id,turn) VALUES('child','parent',4)",[]).unwrap();
        conn.execute("INSERT INTO blueprint_turn_evidence(task_id,turn,workspace,start_seq,end_seq) VALUES('parent',4,'/w',1,9)",[]).unwrap();
        let mut args=json!({"namespace":"app","class_name":"A","add_provenance":{"task_id":"forged","turn":99,"note":"  merge verified auth flow  "}});
        enforce_write_provenance(&root,"child","mcp_blueprint__patch_class_metadata",&mut args).unwrap();
        assert_eq!(args["add_provenance"]["task_id"],"parent");
        assert_eq!(args["add_provenance"]["turn"],4);
        assert_eq!(args["add_provenance"]["seq"],9);
        assert_eq!(args["add_provenance"]["note"],"merge verified auth flow");
        let mut relations=json!({"relations":[{"id":"r1","note":"document API edge"},{"id":"r2","provenance":[{"note":"  "}]}]});
        enforce_write_provenance(&root,"child","mcp_blueprint__upsert_relations",&mut relations).unwrap();
        assert_eq!(relations["relations"][0]["provenance"][0]["note"],"document API edge");
        assert_eq!(relations["relations"][1]["provenance"][0]["note"],"archivist update");
        drop(conn); std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_workspace_normalization_handles_windows_verbatim_and_separators() {
        assert_eq!(normalize_project_workspace(Path::new(r"\\?\C:\Projects\App")).to_string_lossy(), "C:/Projects/App");
        let existing = tempfile::TempDir::new().unwrap();
        let normalized = normalize_project_workspace(existing.path()).to_string_lossy().into_owned();
        assert!(!normalized.starts_with(r"\\?\"));
        assert!(!normalized.contains('\\'));
    }

    #[tokio::test]
    async fn status_persists_real_summary_and_touched_items_for_both_readers() {
        let state = tempfile::TempDir::new().unwrap();
        let project = tempfile::TempDir::new().unwrap();
        let conn = crate::server::agent_service::open_db(state.path()).unwrap();
        turn_evidence::ensure_schema(&conn).unwrap();
        conn.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES('parent','p','m','completed',0,0)", []).unwrap();
        conn.execute("INSERT INTO agent_task_events(task_id,seq,timestamp,kind,data,node_id) VALUES('parent',1,1,'user/message',?1,'request')", [json!({"turn":1,"message":{"content":"update design"}}).to_string()]).unwrap();
        turn_evidence::extract_turn_evidence(&conn, project.path(), "parent", 1).unwrap();
        drop(conn);
        set_status(state.path(), "parent", 1, "applied", json!({"summary":"Merged verified architecture facts","touched_nodes":["app.Auth"],"touched_edges":["auth->store"]})).await.unwrap();
        let conn = crate::server::agent_service::open_db(state.path()).unwrap();
        let card = turn_evidence::read_or_extract(&conn, project.path(), "parent", 1).unwrap();
        let turns = turn_evidence::task_turns(&conn, "parent").unwrap();
        assert_eq!(card.assistant_summary, "Merged verified architecture facts");
        assert!(card.touched_blueprint.contains(&"app.Auth".to_owned()));
        assert_eq!(turns["turns"][0]["touched_edges"][0], "auth->store");
        assert!(!project.path().join(".codex-workspace-mcp").exists());
    }

    #[test]
    fn archivist_tool_scope_excludes_shell_and_general_writes() {
        let mut libs=crate::runtime::agent_program::libraries::builtin();
        libs.insert("blueprint".into(),["search","verify_sync","prune_stale","patch_class_metadata","upsert_relations","upsert_entities"].into_iter().map(|m|(m.into(),format!("blueprint__{m}"))).collect());
        filter_libraries(&mut libs);
        assert_eq!(libs.keys().map(String::as_str).collect::<Vec<_>>(),vec!["blueprint","io"]);
        assert!(libs["blueprint"].contains_key("verify_sync"));
        assert!(libs["blueprint"].contains_key("prune_stale"));
        assert!(libs["blueprint"].contains_key("patch_class_metadata"));
        assert!(!libs["blueprint"].contains_key("upsert_entities"));
        assert!(!libs["io"].contains_key("write"));
        assert!(!libs.contains_key("process"));
    }
}

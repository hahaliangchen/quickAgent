//! Observer companion and Blueprint knowledge graph / playbook / inbox workbench handlers.

use crate::QuickAgentApp;
use crate::kernel::*;
use crate::state::*;
use iced::Task;
use serde_json::json;

impl QuickAgentApp {
    pub(super) fn update_blueprint(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::ObserverStateLoaded(Ok(obs)) => {
                self.state.observer.loading = false;
                if !obs.link.watched_task_id.is_empty()
                    && self.state.active_task_id.as_deref()
                        != Some(obs.link.watched_task_id.as_str())
                {
                    return Task::none();
                }
                if !self.state.settings_draft.saving && !self.state.settings_draft.observer_dirty {
                    self.state.settings_draft.load_observer_config(&obs.config);
                }
                let obs_tid = obs.link.observer_task_id.clone();
                if let Some(tid) = self.state.active_task_id.clone()
                    && AppRuntime::observer_session_is_active(&obs)
                    && !self.state.observer.enabled_sessions.contains_key(&tid)
                {
                    self.state.observer.enabled_sessions.insert(tid, true);
                }
                self.state.observer.state = Some(obs);
                if let (Some(client), Some(otid)) = (self.state.client.clone(), obs_tid) {
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let events = client.get_task_events(&otid).unwrap_or_default();
                                (otid, events)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        |(observer_task_id, events)| Message::ObserverEventsLoaded {
                            observer_task_id,
                            events,
                        },
                    );
                }
                self.state.observer.blocks.clear();
                self.state.observer.cached_context = None;
                Task::none()
            }
            Message::ObserverStateLoaded(Err(_)) => {
                self.state.observer.loading = false;
                Task::none()
            }
            Message::ObserverEventsLoaded {
                observer_task_id,
                events,
            } => {
                let current_obs_tid = self
                    .state
                    .observer
                    .state
                    .as_ref()
                    .and_then(|s| s.link.observer_task_id.as_deref());
                if current_obs_tid == Some(observer_task_id.as_str()) {
                    self.state.observer.blocks = build_transcript_blocks(&events);
                    self.state.observer.cached_context = extract_context_usage(&events);
                }
                Task::none()
            }
            Message::ObserverDraftChanged(v) => {
                self.state.observer.draft = v;
                Task::none()
            }
            Message::ObserverInspectNow => {
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                self.state.observer.sending = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let _ = client.patch_observer_config(json!({ "enabled": true }));
                            client
                                .trigger_observer_inspect(&tid, "manual")
                                .map(|_| "已触发蓝图观察者巡检".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::ObserverSendChat => {
                let prompt = self.state.observer.draft.trim().to_string();
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                if prompt.is_empty() || self.state.observer.sending {
                    return Task::none();
                }
                self.state.observer.draft.clear();
                self.state.observer.sending = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .send_observer_chat(&tid, &prompt)
                                .map(|_| "已向观察者发送指示".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::ObserverToggleAutoInspect => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let next = !self
                    .state
                    .observer
                    .state
                    .as_ref()
                    .map(|s| s.config.auto_inspect)
                    .unwrap_or(false);
                if let Some(st) = &mut self.state.observer.state {
                    st.config.auto_inspect = next;
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .patch_observer_config(json!({ "auto_inspect": next }))
                                .map(|_| {
                                    if next {
                                        "已开启观察者自动巡检".into()
                                    } else {
                                        "已关闭观察者自动巡检".into()
                                    }
                                })
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::ObserverAcceptGhost => {
                let Some(sug) = self.state.active_observer_ghost().cloned() else {
                    return Task::none();
                };
                let text = sug.interject.trim().to_owned();
                if text.is_empty() {
                    return Task::none();
                }
                self.state.draft = text.clone();
                self.state.draft_editor = iced::widget::text_editor::Content::with_text(&text);
                if let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                {
                    let sid = sug.id.clone();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                client
                                    .dismiss_observer_suggestion(&tid, &sid)
                                    .map(|_| "已采纳建议到输入框".into())
                                    .map_err(|e| format!("{e:#}"))
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("{e}")))
                        },
                        Message::ObserverActionDone,
                    );
                }
                Task::none()
            }
            Message::ObserverDismissGhost => {
                let Some(sug) = self.state.active_observer_ghost().cloned() else {
                    return Task::none();
                };
                self.update(Message::ObserverDismissSuggestion(sug.id))
            }
            Message::ObserverGoalAction {
                op,
                goal,
                max_auto_turns,
            } => {
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                let toast = match op.as_str() {
                    "pause" => "已暂停目标代理",
                    "resume" => "已恢复目标代理",
                    "clear" => "已清除代理目标",
                    _ => "已更新代理目标",
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .update_observer_goal(&tid, &op, goal.as_deref(), max_auto_turns)
                                .map(|_| toast.into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::ObserverDismissSuggestion(sid) => {
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .dismiss_observer_suggestion(&tid, &sid)
                                .map(|_| "已忽略该建议".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::ObserverInterjectSuggestion(text) => {
                let (Some(client), Some(tid)) =
                    (self.state.client.clone(), self.state.active_task_id.clone())
                else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .interject_task(&tid, &text)
                                .map(|_| "已将观察者纠偏注入主会话".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::ObserverActionDone,
                )
            }
            Message::ObserverActionDone(res) => {
                self.state.observer.sending = false;
                match res {
                    Ok(m) => Task::batch([
                        self.notify_toast(m, false),
                        self.load_observer_state(),
                        self.update(Message::RefreshTick),
                    ]),
                    Err(e) => self.notify_toast(e, true),
                }
            }

            Message::OpenBlueprintTurn { task_id, turn } => {
                self.state.blueprint.highlight_turn = Some(FlowBlueprintHighlight { task_id, turn });
                self.state.blueprint.highlight_enabled = true;
                self.state.blueprint.tab = Some(BlueprintTab::Canvas);
                self.state.blueprint.view_kg_mode = true;
                self.state.active_dock = ActiveDock::Workbench;
                self.state.workbench_mode = WorkbenchMode::Blueprint;
                self.update(Message::LoadBlueprint)
            }
            Message::ShowBlueprintTurn { task_id, turn } => {
                self.state.chat_sub_view = ChatSubView::Flow;
                self.state.active_dock = ActiveDock::Home;
                let select = self.update(Message::SelectTask(task_id));
                self.state.flow.selected_turn = Some(turn);
                self.state.flow.selected_frame_id = None;
                select
            }
            Message::ToggleBlueprintTurnHighlight => {
                if self.state.blueprint.highlight_turn.is_some() {
                    self.state.blueprint.highlight_enabled = !self.state.blueprint.highlight_enabled;
                }
                Task::none()
            }
            // Blueprint Workbench
            Message::SelectBlueprintTab(t) => {
                self.state.blueprint.tab = Some(t);
                if t == BlueprintTab::Modules
                    && self.state.blueprint.selected_module_ns.is_none()
                    && self.state.blueprint.module_ns.is_empty()
                {
                    if let Some(first_mod) = self
                        .state
                        .blueprint
                        .kg
                        .as_ref()
                        .and_then(|k| k.modules.first())
                        .cloned()
                    {
                        self.state.blueprint.selected_module_ns = Some(first_mod.namespace.clone());
                        self.state.blueprint.module_ns = first_mod.namespace;
                        self.state.blueprint.module_code = first_mod.code.clone();
                        self.state.blueprint.module_editor =
                            iced::widget::text_editor::Content::with_text(&first_mod.code);
                        self.state.blueprint.module_error.clear();
                    }
                }
                Task::none()
            }
            Message::LoadBlueprint => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let chat_ws = self.state.tasks.iter().find(|task| task.is_chat()).and_then(|task| task.workspace.clone());
                let ws = if !self.state.blueprint.workspace_root.trim().is_empty() {
                    self.state.blueprint.workspace_root.clone()
                } else if matches!(self.state.sidebar_mode, SidebarMode::Chat) {
                    chat_ws.unwrap_or_else(|| self.state.active_workspace())
                } else { self.state.active_workspace() };
                self.state.blueprint.loading = true;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let summary = client.get_blueprint_state(&ws)?;
                            let kg = client.get_blueprint_kg(&ws)?;
                            Ok((summary, kg))
                        })
                        .await
                        .map_err(|e| format!("{e}"))
                        .and_then(|r: anyhow::Result<_>| r.map_err(|e| format!("{e:#}")))
                    },
                    Message::BlueprintLoaded,
                )
            }
            Message::BlueprintSelectWorkspace(workspace_root) => {
                self.state.blueprint.workspace_root = workspace_root;
                self.state.blueprint.active_namespace.clear();
                self.state.blueprint.active_graph_id.clear();
                self.update(Message::LoadBlueprint)
            }
            Message::BlueprintLoaded(Ok((summary, mut kg))) => {
                self.state.blueprint.loading = false;
                if !self.state.blueprint.view_kg_mode && self.state.blueprint.active_graph_id.is_empty()
                {
                    if let Some((gid, _)) = summary.graphs.first() {
                        self.state.blueprint.active_graph_id = gid.clone();
                    }
                }
                if blueprint_nodes_need_layout(&kg.kg.nodes) {
                    let pos = auto_layout_blueprint_nodes(&kg.kg.nodes, &kg.kg.edges);
                    for n in &mut kg.kg.nodes {
                        if let Some(&(x, y)) = pos.get(&n.id) {
                            n.x = Some(x);
                            n.y = Some(y);
                        }
                    }
                    if kg.kg.nodes.len() >= 4 && (self.state.blueprint.zoom - 1.0).abs() < 0.01 {
                        self.state.blueprint.zoom = 0.78;
                        self.state.blueprint.pan_x = 16.0;
                        self.state.blueprint.pan_y = 16.0;
                    }
                }
                self.state.blueprint.summary = Some(summary);
                self.state.blueprint.kg = Some(kg);
                Task::none()
            }
            Message::BlueprintLoaded(Err(e)) => {
                self.state.blueprint.loading = false;
                self.notify_toast(format!("加载蓝图失败: {e}"), true)
            }
            Message::BlueprintSelectKg(ns) => {
                let need_reload = !self.state.blueprint.view_kg_mode;
                self.state.blueprint.tab = Some(BlueprintTab::Canvas);
                self.state.blueprint.view_kg_mode = true;
                self.state.blueprint.active_namespace = ns.clone();
                self.state.blueprint.scope_namespace = ns;
                self.state.blueprint.active_graph_id.clear();
                if need_reload {
                    self.update(Message::LoadBlueprint)
                } else {
                    Task::none()
                }
            }
            Message::SelectBlueprintGraph(gid) => {
                self.state.blueprint.tab = Some(BlueprintTab::Canvas);
                self.state.blueprint.view_kg_mode = false;
                self.state.blueprint.active_namespace.clear();
                self.state.blueprint.active_graph_id = gid.clone();
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .get_blueprint_graph(&ws, &gid)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintGraphLoaded,
                )
            }
            Message::BlueprintGraphLoaded(Ok(graph)) => {
                if let Some(kg) = &mut self.state.blueprint.kg {
                    kg.kg = graph;
                }
                Task::none()
            }
            Message::BlueprintGraphLoaded(Err(e)) => self.notify_toast(e, true),
            Message::SelectBlueprintNode(nid) => {
                self.state.blueprint.selected_node_id = nid.clone();
                let (Some(client), Some(id)) = (self.state.client.clone(), nid) else {
                    return Task::none();
                };
                let anchor = self
                    .state
                    .blueprint
                    .kg
                    .as_ref()
                    .and_then(|kg| kg.kg.nodes.iter().find(|n| n.id == id))
                    .and_then(|n| n.anchors.first().cloned());
                let Some(anchor_str) = anchor else {
                    self.state.blueprint.node_source = "该实体暂无绑定来源".into();
                    return Task::none();
                };
                if anchor_str.contains("://") {
                    self.state.blueprint.node_source = format!("知识来源：{anchor_str}");
                    return Task::none();
                }
                let (path, l1, l2) = parse_anchor_spec(&anchor_str);
                let ws = if self.state.blueprint.workspace_root.trim().is_empty() { self.state.active_workspace() } else { self.state.blueprint.workspace_root.clone() };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .get_blueprint_source(&ws, &path, l1, l2)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintNodeSourceLoaded,
                )
            }
            Message::BlueprintNodeSourceLoaded(Ok(src)) => {
                self.state.blueprint.node_source = src;
                Task::none()
            }
            Message::BlueprintNodeSourceLoaded(Err(e)) => {
                self.state.blueprint.node_source = e;
                Task::none()
            }
            Message::BlueprintAutoLayout => {
                if let Some(kg) = &mut self.state.blueprint.kg {
                    let pos = auto_layout_blueprint_nodes(&kg.kg.nodes, &kg.kg.edges);
                    for n in &mut kg.kg.nodes {
                        if let Some(&(x, y)) = pos.get(&n.id) {
                            n.x = Some(x);
                            n.y = Some(y);
                        }
                    }
                    self.state.blueprint.zoom = 0.85;
                    self.state.blueprint.pan_x = 18.0;
                    self.state.blueprint.pan_y = 18.0;
                }
                self.notify_toast("已完成防重叠分层排版", false)
            }
            Message::BlueprintZoom(z) => {
                self.state.blueprint.zoom = z.clamp(0.45, 2.0);
                Task::none()
            }
            Message::BlueprintPan(px, py) => {
                self.state.blueprint.pan_x = px.clamp(-1600.0, 1600.0);
                self.state.blueprint.pan_y = py.clamp(-1200.0, 1200.0);
                Task::none()
            }
            Message::BlueprintResetView => {
                self.state.blueprint.zoom = 1.0;
                self.state.blueprint.pan_x = 0.0;
                self.state.blueprint.pan_y = 0.0;
                Task::none()
            }
            Message::BlueprintMoveNode { id, x, y } => {
                if let Some(kg) = &mut self.state.blueprint.kg {
                    if let Some(node) = kg.kg.nodes.iter_mut().find(|n| n.id == id) {
                        node.x = Some(x);
                        node.y = Some(y);
                    }
                }
                Task::none()
            }
            Message::BlueprintCommitLayout => {
                let (Some(client), Some(kg)) =
                    (self.state.client.clone(), self.state.blueprint.kg.as_ref())
                else {
                    return Task::none();
                };
                let gid = if self.state.blueprint.active_graph_id.is_empty() {
                    "default".to_string()
                } else {
                    self.state.blueprint.active_graph_id.clone()
                };
                let ws = self.state.active_workspace();
                let nodes: Vec<(String, f32, f32)> = kg
                    .kg
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        (
                            n.id.clone(),
                            n.x.unwrap_or(36.0 + (i % 3) as f32 * 240.0),
                            n.y.unwrap_or(36.0 + (i / 3) as f32 * 124.0),
                        )
                    })
                    .collect();
                Task::perform(
                    async move {
                        let _ = tokio::task::spawn_blocking(move || {
                            client.save_blueprint_graph_layout(&ws, &gid, &nodes)
                        })
                        .await;
                    },
                    |_| Message::DismissToast(0),
                )
            }
            Message::BlueprintSetInspectorMode(mode) => {
                self.state.blueprint.inspector_mode = mode;
                // Pre-fill entity editor when entering EditEntity with a selected node
                if mode == BlueprintInspectorMode::EditEntity {
                    if let (Some(sid), Some(kg)) = (
                        self.state.blueprint.selected_node_id.clone(),
                        self.state.blueprint.kg.as_ref(),
                    ) {
                        if let Some(node) = kg.kg.nodes.iter().find(|n| n.id == sid) {
                            self.state.blueprint.entity_id = node.id.clone();
                            self.state.blueprint.entity_name = node.name.clone();
                            if self.state.blueprint.entity_kind.is_empty() {
                                self.state.blueprint.entity_kind = "service".into();
                            }
                            self.state.blueprint.entity_file =
                                node.anchors.first().cloned().unwrap_or_default();
                        }
                    }
                } else if mode == BlueprintInspectorMode::Impact {
                    if let Some(sid) = self.state.blueprint.selected_node_id.clone() {
                        if self.state.blueprint.impact_report.is_empty() {
                            return self.update(Message::BlueprintLoadImpact(sid));
                        }
                    }
                }
                Task::none()
            }
            Message::BlueprintFieldChanged(field, val) => {
                let bp = &mut self.state.blueprint;
                match field {
                    BlueprintField::EntityId => bp.entity_id = val,
                    BlueprintField::EntityName => bp.entity_name = val,
                    BlueprintField::EntityKind => bp.entity_kind = val,
                    BlueprintField::EntityFile => bp.entity_file = val,
                    BlueprintField::EntitySummary => bp.entity_summary = val,
                    BlueprintField::EdgeSource => bp.edge_source = val,
                    BlueprintField::EdgeTarget => bp.edge_target = val,
                    BlueprintField::EdgeRelation => bp.edge_relation = val,
                    BlueprintField::ScopeQuery => bp.scope_query = val,
                    BlueprintField::ScopeNamespace => bp.scope_namespace = val,
                    BlueprintField::PlaybookId => bp.pb_id = val,
                    BlueprintField::PlaybookTitle => bp.pb_title = val,
                    BlueprintField::PlaybookTrigger => bp.pb_trigger = val,
                    BlueprintField::PlaybookSummary => bp.pb_summary = val,
                    BlueprintField::PlaybookCode => bp.pb_code = val,
                    BlueprintField::ModuleNamespace => bp.module_ns = val,
                }
                Task::none()
            }
            Message::BlueprintSaveEntity => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let name = self.state.blueprint.entity_name.trim().to_string();
                if name.is_empty() {
                    return self.notify_toast("请填写实体名称", true);
                }
                let id = {
                    let raw = self.state.blueprint.entity_id.trim();
                    if raw.is_empty() {
                        name.to_lowercase().replace(' ', "-")
                    } else {
                        raw.to_string()
                    }
                };
                let kind = {
                    let k = self.state.blueprint.entity_kind.trim();
                    if k.is_empty() { "service".to_string() } else { k.to_string() }
                };
                let file = self.state.blueprint.entity_file.trim().to_string();
                let summary = self.state.blueprint.entity_summary.trim().to_string();
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let f = if file.is_empty() { None } else { Some(file.as_str()) };
                            client
                                .upsert_blueprint_entity(&ws, &id, &name, &kind, f, &summary)
                                .map(|_| format!("已保存蓝图实体「{name}」"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintAddEdge => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let src = self.state.blueprint.edge_source.trim().to_string();
                let dst = self.state.blueprint.edge_target.trim().to_string();
                if src.is_empty() || dst.is_empty() {
                    return self.notify_toast("请填写源实体与目标实体 ID", true);
                }
                let rel = {
                    let r = self.state.blueprint.edge_relation.trim();
                    if r.is_empty() { "calls".to_string() } else { r.to_string() }
                };
                let use_semantic = self.state.blueprint.view_kg_mode
                    || self.state.blueprint.active_graph_id.is_empty();
                let gid = self.state.blueprint.active_graph_id.clone();
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if use_semantic {
                                client
                                    .upsert_blueprint_relation(&ws, &src, &dst, &rel, &rel)
                                    .map(|_| format!("已添加语义关系 {src} → {dst} ({rel})"))
                                    .map_err(|e| format!("{e:#}"))
                            } else {
                                client
                                    .add_blueprint_edge(&ws, &gid, &src, &dst, &rel)
                                    .map(|_| format!("已添加画布连线 {src} → {dst} ({rel})"))
                                    .map_err(|e| format!("{e:#}"))
                            }
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintRemoveEdge(src, dst) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let gid = if self.state.blueprint.active_graph_id.is_empty() {
                    "default".to_string()
                } else {
                    self.state.blueprint.active_graph_id.clone()
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .remove_blueprint_edge(&ws, &gid, &src, &dst)
                                .map(|_| format!("已删除关系边 {src} → {dst}"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintDeleteRelation(rel_id) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .delete_blueprint_relation(&ws, &rel_id)
                                .map(|_| format!("已删除语义关系 {rel_id}"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintLoadImpact(entity_id) => {
                self.state.blueprint.inspector_mode = BlueprintInspectorMode::Impact;
                if entity_id.trim().is_empty() {
                    return Task::none();
                }
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                self.state.blueprint.impact_loading = true;
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .get_blueprint_impact(&ws, &entity_id)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintImpactLoaded,
                )
            }
            Message::BlueprintImpactLoaded(res) => {
                self.state.blueprint.impact_loading = false;
                match res {
                    Ok(report) => {
                        self.state.blueprint.impact_report = report;
                        Task::none()
                    }
                    Err(e) => self.notify_toast(format!("影响面分析失败: {e}"), true),
                }
            }
            Message::BlueprintSavePlaybook => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let title = self.state.blueprint.pb_title.trim().to_string();
                if title.is_empty() {
                    return self.notify_toast("请填写 Playbook 标题", true);
                }
                let id = {
                    let raw = self.state.blueprint.pb_id.trim();
                    if raw.is_empty() {
                        format!("pb-{}", title.to_lowercase().replace(' ', "-"))
                    } else {
                        raw.to_string()
                    }
                };
                let trigger = self.state.blueprint.pb_trigger.trim().to_string();
                let summary = self.state.blueprint.pb_summary.trim().to_string();
                let code = self.state.blueprint.pb_code.trim().to_string();
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .upsert_blueprint_playbook(&ws, &id, &title, &trigger, &summary, &code)
                                .map(|_| format!("已保存 Playbook「{title}」"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintOpenModule(opt_ns) => {
                self.state.blueprint.tab = Some(BlueprintTab::Modules);
                self.state.blueprint.module_error.clear();
                match opt_ns {
                    Some(ns) => {
                        let existing = self
                            .state
                            .blueprint
                            .kg
                            .as_ref()
                            .and_then(|k| k.modules.iter().find(|m| m.namespace == ns))
                            .cloned();
                        if let Some(m) = existing {
                            self.state.blueprint.selected_module_ns = Some(m.namespace.clone());
                            self.state.blueprint.module_ns = m.namespace;
                            self.state.blueprint.module_code = m.code.clone();
                            self.state.blueprint.module_editor =
                                iced::widget::text_editor::Content::with_text(&m.code);
                        } else {
                            let starter = format!(
                                "/**\n * 命名空间：{ns}\n */\nexport class NewService {{\n  static anchors = ['src/main.rs:1'];\n  static rules = [];\n\n  run() {{\n    return true;\n  }}\n}}\n"
                            );
                            self.state.blueprint.selected_module_ns = Some(ns.clone());
                            self.state.blueprint.module_ns = ns;
                            self.state.blueprint.module_code = starter.clone();
                            self.state.blueprint.module_editor =
                                iced::widget::text_editor::Content::with_text(&starter);
                        }
                    }
                    None => {
                        let starter = "/**\n * 可执行 JS 类蓝图（自动挂载为 BP.<namespace>.<Class>）\n */\nexport class ExampleService {\n  static anchors = ['src/main.rs:1'];\n  static rules = ['在此声明业务红线'];\n\n  execute() {\n    return { ok: true };\n  }\n}\n";
                        self.state.blueprint.selected_module_ns = None;
                        self.state.blueprint.module_ns = "core.example".into();
                        self.state.blueprint.module_code = starter.into();
                        self.state.blueprint.module_editor =
                            iced::widget::text_editor::Content::with_text(starter);
                    }
                }
                Task::none()
            }
            Message::BlueprintModuleEditorAction(action) => {
                self.state.blueprint.module_editor.perform(action);
                self.state.blueprint.module_code = self.state.blueprint.module_editor.text();
                Task::none()
            }
            Message::BlueprintSaveModule => {
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                let ns = self.state.blueprint.module_ns.trim().to_string();
                let editor_text = self.state.blueprint.module_editor.text();
                let code = if !editor_text.trim().is_empty() {
                    editor_text
                } else {
                    self.state.blueprint.module_code.clone()
                };
                if ns.is_empty() || code.trim().is_empty() {
                    return self.notify_toast("请填写命名空间与模块代码", true);
                }
                self.state.blueprint.module_saving = true;
                self.state.blueprint.module_error.clear();
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .save_blueprint_module(&ws, &ns, &code)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintModuleSaved,
                )
            }
            Message::BlueprintModuleSaved(res) => {
                self.state.blueprint.module_saving = false;
                match res {
                    Ok(saved) => {
                        self.state.blueprint.module_error.clear();
                        self.state.blueprint.selected_module_ns = Some(saved.namespace.clone());
                        let msg = format!(
                            "已通过 SWC 校验并保存模块 {}（解析出 {} 个类）",
                            saved.namespace,
                            saved.class_names.len()
                        );
                        self.state.blueprint.status_banner = msg.clone();
                        Task::batch([
                            self.notify_toast(msg, false),
                            self.update(Message::LoadBlueprint),
                        ])
                    }
                    Err(e) => {
                        self.state.blueprint.module_error = e.clone();
                        self.notify_toast(format!("保存模块失败：{e}"), true)
                    }
                }
            }
            Message::BlueprintToggleAgentDock => {
                self.state.blueprint.agent.open = !self.state.blueprint.agent.open;
                Task::none()
            }
            Message::BlueprintAgentDraftChanged(v) => {
                self.state.blueprint.agent.draft = v;
                Task::none()
            }
            Message::BlueprintAgentSend(override_prompt) => {
                let prompt = override_prompt
                    .unwrap_or_else(|| std::mem::take(&mut self.state.blueprint.agent.draft))
                    .trim()
                    .to_string();
                if prompt.is_empty() || self.state.blueprint.agent.sending {
                    return Task::none();
                }
                self.state.blueprint.agent.open = true;
                let Some(client) = self.state.client.clone() else {
                    return self.notify_toast("本地内核尚未连接", true);
                };
                self.state.blueprint.agent.sending = true;
                let existing = self.state.blueprint.agent.task_id.clone();
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let tid = match existing {
                                Some(id) => id,
                                None => {
                                    let id = match client.create_session(Some(&ws), "blueprint") {
                                        Ok(id) => id,
                                        Err(e) => {
                                            return (
                                                String::new(),
                                                Err(format!("创建蓝图助手会话失败: {e:#}")),
                                            )
                                        }
                                    };
                                    let _ = client.update_session(
                                        &id,
                                        json!({
                                            "title": format!("[蓝图] {}", workspace_basename(&ws)),
                                            "archived": true
                                        }),
                                    );
                                    id
                                }
                            };
                            let res = client
                                .send_prompt(&tid, &prompt, Some("auto_review"), Vec::new(), None, false)
                                .map_err(|e| format!("发送失败: {e:#}"));
                            (tid, res)
                        })
                        .await
                        .unwrap_or_else(|e| (String::new(), Err(format!("{e}"))))
                    },
                    |(task_id, result)| Message::BlueprintAgentSent { task_id, result },
                )
            }
            Message::BlueprintAgentSent { task_id, result } => {
                self.state.blueprint.agent.sending = false;
                match result {
                    Ok(()) => {
                        if !task_id.is_empty() {
                            self.state.blueprint.agent.task_id = Some(task_id);
                            self.state.blueprint.agent.running = true;
                        }
                        self.update(Message::RefreshTick)
                    }
                    Err(e) => self.notify_toast(e, true),
                }
            }
            Message::BlueprintAgentEventsLoaded {
                task_id,
                events,
                running,
            } => {
                if self.state.blueprint.agent.task_id.as_deref() == Some(task_id.as_str()) {
                    let was_running = self.state.blueprint.agent.running;
                    self.state.blueprint.agent.running = running;
                    self.state.blueprint.agent.blocks = build_transcript_blocks(&events);
                    if was_running && !running {
                        return Task::batch([
                            self.notify_toast("蓝图助手任务已完成，已刷新蓝图", false),
                            self.update(Message::LoadBlueprint),
                        ]);
                    }
                }
                Task::none()
            }
            Message::BlueprintAgentStop => {
                let (Some(client), Some(tid)) = (
                    self.state.client.clone(),
                    self.state.blueprint.agent.task_id.clone(),
                ) else {
                    return Task::none();
                };
                self.state.blueprint.agent.running = false;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .cancel_task(&tid)
                                .map(|_| "已停止蓝图助手任务".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintAgentReset => {
                self.state.blueprint.agent.task_id = None;
                self.state.blueprint.agent.blocks.clear();
                self.state.blueprint.agent.running = false;
                self.state.blueprint.agent.sending = false;
                self.notify_toast("已重置蓝图助手会话", false)
            }
            Message::BlueprintNewGraphTitleChanged(v) => {
                self.state.blueprint.new_graph_title = v;
                Task::none()
            }
            Message::BlueprintCreateGraph => {
                let title = self.state.blueprint.new_graph_title.trim().to_string();
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                if title.is_empty() {
                    return Task::none();
                }
                self.state.blueprint.new_graph_title.clear();
                let ws = self.state.active_workspace();
                let id = title.to_lowercase().replace(' ', "-");
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .create_blueprint_graph(&ws, &id, &title)
                                .map(|_| format!("已创建蓝图画布「{title}」"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintVerify => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .verify_blueprint(&ws)
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintSetInboxFilter(f) => {
                self.state.blueprint.inbox_filter = f;
                Task::none()
            }
            Message::BlueprintApplyAllInbox => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .apply_all_blueprint_inbox(&ws)
                                .map(|n| format!("已合入 {n} 条观察者发现"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintUndoInbox(id) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .undo_blueprint_inbox(&ws, &id)
                                .map(|_| "已撤销该条自动应用并恢复蓝图快照".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintSetInboxStatus(id, status) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                let label = match status.as_str() {
                    "dismissed" => "已忽略该条呈报",
                    "pending" => "已恢复为待处理",
                    _ => "已更新呈报状态",
                };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .update_blueprint_inbox_status(&ws, &id, &status)
                                .map(|_| label.to_owned())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintSaveInboxAsPlaybook(id) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let Some(item) = self
                    .state
                    .blueprint
                    .summary
                    .as_ref()
                    .and_then(|s| s.inbox.iter().find(|it| it.id == id))
                    .cloned()
                else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .save_inbox_as_playbook(&ws, &item)
                                .map(|pb_id| format!("已直接存为最短路径「{pb_id}」"))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintOpenInboxSession(task_id) => {
                self.state.active_dock = ActiveDock::Home;
                self.update(Message::SelectTask(task_id))
            }
            Message::BlueprintDeleteInbox(id) => {
                let Some(client) = self.state.client.clone() else {
                    return Task::none();
                };
                let ws = self.state.active_workspace();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            client
                                .delete_blueprint_inbox(&ws, &id)
                                .map(|_| "已移除收件箱条目".into())
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("{e}")))
                    },
                    Message::BlueprintActionDone,
                )
            }
            Message::BlueprintActionDone(res) => match res {
                Ok(msg) => {
                    self.state.blueprint.status_banner = msg.clone();
                    Task::batch([self.notify_toast(msg, false), self.update(Message::LoadBlueprint)])
                }
                Err(e) => self.notify_toast(e, true),
            },

            // Git Workbench
            _ => unreachable!("message routed to wrong domain handler"),
        }
    }

    pub(super) fn load_observer_state(&mut self) -> Task<Message> {
        let (Some(client), Some(tid)) = (
            self.state.client.clone(),
            self.state.active_task_id.clone(),
        ) else {
            return Task::none();
        };
        self.state.observer.loading = true;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    client
                        .get_observer_state(&tid)
                        .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|e| Err(format!("{e}")))
            },
            Message::ObserverStateLoaded,
        )
    }
}

#[cfg(test)]
mod observer_ui_tests {
    use super::*;
    use iced::Size;

    #[test]
    fn observer_state_loaded_lights_toggle_on_active_goal_and_respects_manual_off() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.hero_mode = false;
        app.state.active_task_id = Some("task_main_1".into());
        app.state.tasks.push(TaskItem {
            task_id: "task_main_1".into(),
            title: Some("Main Task".into()),
            status: "completed".into(),
            ..Default::default()
        });

        // Initial idle load must NOT poison `enabled_sessions` with `false`.
        let mut idle_obs = ObserverStateResponse::default();
        idle_obs.link.watched_task_id = "task_main_1".into();
        let _ = app.update(Message::ObserverStateLoaded(Ok(idle_obs)));
        assert!(!app.state.observer_enabled_for_active());
        assert!(!app.state.observer.enabled_sessions.contains_key("task_main_1"));

        // Later load with active goal automatically lights up the toggle.
        let mut goal_obs = ObserverStateResponse::default();
        goal_obs.link.watched_task_id = "task_main_1".into();
        goal_obs.link.observer_task_id = Some("task_obs_1".into());
        goal_obs.link.goal.enabled = true;
        goal_obs.link.goal.status = "active".into();
        goal_obs.observer_status = "running".into();
        let _ = app.update(Message::ObserverStateLoaded(Ok(goal_obs)));
        assert!(app.state.observer_enabled_for_active());
        assert!(app.state.observer_is_running());

        // Explicit user toggle OFF stays OFF even on subsequent state loads.
        let _ = app.update(Message::ObserverToggleSessionEnabled);
        assert!(!app.state.observer_enabled_for_active());
        let mut later_obs = ObserverStateResponse::default();
        later_obs.link.watched_task_id = "task_main_1".into();
        later_obs.link.goal.enabled = true;
        let _ = app.update(Message::ObserverStateLoaded(Ok(later_obs)));
        assert!(!app.state.observer_enabled_for_active());
    }

    #[test]
    fn settings_observer_model_controls_mark_draft_dirty_and_sync_config() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        let cfg = ObserverConfig {
            enabled: true,
            auto_inspect: true,
            auto_apply_blueprint: false,
            provider: Some("deepseek-design".into()),
            model: Some("deepseek-v4.1-flash-1214".into()),
            reasoning_effort: Some("high".into()),
            fast_mode: false,
        };
        let _ = app.update(Message::ObserverConfigLoaded(Ok(cfg)));
        assert_eq!(app.state.settings_draft.observer_provider, "deepseek-design");
        assert_eq!(
            app.state.settings_draft.observer_model,
            "deepseek-v4.1-flash-1214"
        );
        assert!(!app.state.settings_draft.dirty);

        let _ = app.update(Message::SettingsSetSpecialModel(
            SpecialModelRole::Observer,
            "openai".into(),
            "gpt-5".into(),
        ));
        assert!(app.state.settings_draft.dirty);
        assert!(app.state.settings_draft.observer_dirty);
        assert_eq!(app.state.settings_draft.observer_model, "gpt-5");
        assert!(app.state.settings_draft.observer_effort.is_empty());

        let _ = app.update(Message::SettingsSetObserverEffort("medium".into()));
        let _ = app.update(Message::SettingsToggleObserverFastMode);
        assert_eq!(app.state.settings_draft.observer_effort, "medium");
        assert!(app.state.settings_draft.observer_fast_mode);
    }

    #[test]
    fn settings_hermitcrab_teacher_controls_update_draft_and_close_picker_when_off() {
        let mut app = QuickAgentApp::boot_headless(Size::new(1280.0, 800.0), 1.0);
        app.state.settings_draft.hermitcrab_teacher_mode = "ask_when_uncertain".into();
        let _ = app.update(Message::SettingsSetSpecialModel(
            SpecialModelRole::HermitCrabTeacher,
            "local-201".into(),
            "qwen4-35b-a3b".into(),
        ));
        assert!(app.state.settings_draft.dirty);
        assert_eq!(app.state.settings_draft.hermitcrab_teacher_provider, "local-201");
        assert_eq!(app.state.settings_draft.hermitcrab_teacher_model, "qwen4-35b-a3b");

        app.state.settings_draft.special_picker_open =
            Some(SpecialPickerSlot::HermitCrabTeacherModel);
        let _ = app.update(Message::SettingsSetHermitCrabTeacherMode("off".into()));
        assert_eq!(app.state.settings_draft.hermitcrab_teacher_mode, "off");
        assert!(app.state.settings_draft.special_picker_open.is_none());
    }
}

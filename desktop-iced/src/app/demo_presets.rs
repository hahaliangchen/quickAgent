//! Headless & screenshot verification fixture presets (`QUICKAGENT_SHOT_STATE` / `--preset`).

use crate::QuickAgentApp;
use crate::{tool_format, views};
use crate::kernel::*;
use crate::state::*;
use crate::theme::PaperTone;
use iced::widget::{operation, scrollable, text_editor};
use iced::Task;
use serde_json::json;
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn apply_bootstrap_shot_preset(
        &mut self,
        shot_state: Option<&str>,
        tasks_out: &mut Vec<Task<Message>>,
    ) {
                match shot_state.as_deref() {
                    Some("hero") => {
                        self.state.hero_mode = true;
                        self.state.active_task_id = None;
                    }
                    Some("composer_multiline") => {
                        self.state.hero_mode = true;
                        self.state.active_task_id = None;
                        self.state.workspace_menu_open = true;
                        if self.state.projects.is_empty() {
                            self.state.projects = vec![
                                ProjectItem {
                                    path: "D:/enterpriseProject/codex-workspace-mcp".into(),
                                    title: "codex-workspace-mcp".into(),
                                },
                                ProjectItem {
                                    path: "D:/enterpriseProject/ai-ppt-server".into(),
                                    title: "ai-ppt-server".into(),
                                },
                                ProjectItem {
                                    path: "D:/enterpriseProject/rag-go".into(),
                                    title: "rag-go".into(),
                                },
                            ];
                        }
                        if self.state.selected_workspace.is_none() {
                            self.state.selected_workspace =
                                self.state.projects.first().map(|p| p.path.clone());
                        }
                        self.state.set_draft(
                            "请帮我梳理右侧文件预览和 Composer 输入体验的收口要点：\n1. 支持多行自适应高度与 Shift+Enter 换行\n2. 核对 Hero 态工作区快速切换菜单的留白与层次\n3. 验证跨平台 Ctrl+V 粘贴截图与文件附件胶囊",
                        );
                        self.state.composer_attachments = vec![
                            "desktop/icons/icon.png".into(),
                            "reports/Q4产品汇报.pptx".into(),
                            "metrics/营收明细.xlsx".into(),
                            "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                        ];
                    }
                    Some("search") => {
                        self.state.sidebar_search_open = true;
                        self.state.sidebar_search = "蓝图".into();
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
                    Some("chat_mode") => {
                        self.state.sidebar_mode = SidebarMode::Chat;
                        self.state.hero_mode = true;
                    }
                    Some("row_menu") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id.clone())));
                            self.state.open_row_menu = Some(RowMenuTarget::Session(id));
                        }
                    }
                    Some("dark") => {
                        self.state.tone = PaperTone::FlatInk;
                        self.text_cache
                            .sync_display(self.state.tone, self.state.scale_factor);
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
                    Some("plan_open") => {
                        if let Some(target) = self
                            .state
                            .tasks
                            .iter()
                            .find(|t| !t.archived && t.prompt.contains("391c419"))
                            .or_else(|| self.state.tasks.iter().find(|t| !t.archived))
                        {
                            let id = target.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.plan_expanded = Some(true);
                    }
                    Some("plan_chat") => {
                        if let Some(target) = self
                            .state
                            .tasks
                            .iter()
                            .find(|t| !t.archived && t.prompt.contains("391c419"))
                            .or_else(|| self.state.tasks.iter().find(|t| !t.archived))
                        {
                            let id = target.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.plan_expanded = Some(false);
                    }
                    Some("flow") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::SelectChatSubView(ChatSubView::Flow)));
                    }
                    Some("flow_blueprint") => {
                        const TASK: &str = "demo-blueprint-archive-flow";
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        self.state.active_task_id = Some(TASK.into());
                        self.state.tasks = vec![TaskItem {
                            task_id: TASK.into(),
                            prompt: "梳理认证与会话存储的调用链".into(),
                            status: "completed".into(),
                            ..Default::default()
                        }];
                        let event = |seq, event_type: &str, data| AgentEventItem {
                            seq, time: 0, event_type: event_type.into(), data,
                        };
                        self.state.apply_chat_events(vec![
                            event(1, "user/message", json!({"turn":1,"text":"梳理认证与会话存储的调用链"})),
                            event(2, "assistant/message", json!({"turn":1,"text":"认证边界由 AuthService 校验后写入 SessionStore。"})),
                        ]);
                        tasks_out.push(self.update(Message::SelectChatSubView(ChatSubView::Flow)));
                        self.state.flow.task_id = Some(TASK.into());
                        self.state.flow.turn_statuses = vec![BlueprintTurnStatus {
                            turn: 1,
                            status: "applied".into(),
                            worth_archiving: true,
                            touched_nodes: vec!["app.Auth".into(), "storage.Session".into()],
                            touched_edges: vec!["auth->session".into()],
                            undo_id: Some("undo-demo".into()),
                            summary: "合并并验证身份校验与会话持久化边界".into(),
                        }];
                    }
                    Some("flow_many_turns") => {
                        const TASK: &str = "demo-flow-many-turns";
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        self.state.active_task_id = Some(TASK.into());
                        self.state.tasks = vec![TaskItem {
                            task_id: TASK.into(),
                            prompt: "检查多轮任务的执行流程".into(),
                            status: "completed".into(),
                            ..Default::default()
                        }];
                        self.state.apply_chat_events((1..=24).flat_map(|turn| {
                            [
                                AgentEventItem {
                                    seq: turn * 2 - 1,
                                    time: 0,
                                    event_type: "user/message".into(),
                                    data: json!({"turn": turn, "text": format!("执行第 {turn} 轮检查")}),
                                },
                                AgentEventItem {
                                    seq: turn * 2,
                                    time: 0,
                                    event_type: "assistant/message".into(),
                                    data: json!({"turn": turn, "text": format!("第 {turn} 轮检查已通过。")}),
                                },
                            ]
                        }).collect());
                        tasks_out.push(self.update(Message::SelectChatSubView(ChatSubView::Flow)));
                    }
                    Some("flow_branches") => {
                        const TASK: &str = "demo-flow-branches";
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        self.state.active_task_id = Some(TASK.into());
                        self.state.tasks = vec![TaskItem {
                            task_id: TASK.into(),
                            prompt: "请先阅读仓库里的 AGENTS.md 和 docs/GRADE4_AI_TEACHER_HANDOFF.md，完成四年级训练并审计".into(),
                            status: "completed".into(),
                            ..Default::default()
                        }];
                        let event = |seq, event_type: &str, data| AgentEventItem {
                            seq, time: 0, event_type: event_type.into(), data,
                        };
                        self.state.apply_chat_events(vec![
                            event(1, "user/message", json!({"turn":1,"text":"请先阅读仓库里的 AGENTS.md 和 docs/GRADE4_AI_TEACHER_HANDOFF.md，完成四年级训练并审计"})),
                            event(2, "assistant/message", json!({"turn":1,"text":"我先读仓库铁律和四年级交接文档，再跑指定的三年级基线；确认继承和审计的要求后再动代码。"})),
                            event(3, "tool/call", json!({"callId":"p1","name":"plan_set","input":{"steps":[{"id":"read","title":"读铁律与四年级交接文档","status":"in_progress"},{"id":"baseline","title":"复现三年级基线与零遗忘边界","status":"pending"},{"id":"grade4","title":"实现四年级增量训练与联合审计","status":"pending"}]}})),
                            event(4, "tool/result", json!({"callId":"p1","name":"plan_set","ok":true,"output":{}})),
                            event(5, "tool/call", json!({"callId":"t1","name":"io.read","input":{"path":"AGENTS.md"}})),
                            event(6, "tool/result", json!({"callId":"t1","name":"io.read","ok":true,"output":{}})),
                            event(7, "tool/call", json!({"callId":"u1","name":"plan_update","input":{"id":"read","status":"done","note":"已确认零遗忘审计规则"}})),
                            event(8, "tool/result", json!({"callId":"u1","name":"plan_update","ok":true,"output":{}})),
                            event(9, "tool/call", json!({"callId":"u2","name":"plan_update","input":{"id":"baseline","status":"in_progress"}})),
                            event(10, "tool/result", json!({"callId":"u2","name":"plan_update","ok":true,"output":{}})),
                            event(11, "tool/call", json!({"callId":"t2","name":"exec_command","input":{"command":"cargo test school_grade3"}})),
                            event(12, "tool/result", json!({"callId":"t2","name":"exec_command","ok":true,"output":{}})),
                            event(13, "assistant/message", json!({"turn":1,"text":"三年级基线已跑通，低年级短查询召回各 5/6，准备切换四年级训练。"})),
                            event(14, "tool/call", json!({"callId":"u3","name":"plan_update","input":{"id":"baseline","status":"done"}})),
                            event(15, "tool/result", json!({"callId":"u3","name":"plan_update","ok":true,"output":{}})),
                            event(16, "tool/call", json!({"callId":"u4","name":"plan_update","input":{"id":"grade4","status":"in_progress"}})),
                            event(17, "tool/result", json!({"callId":"u4","name":"plan_update","ok":true,"output":{}})),
                            event(18, "tool/call", json!({"callId":"t3","name":"edit_file","input":{"path":"hermitcrab_rs/src/school_grade4.rs"}})),
                            event(19, "tool/result", json!({"callId":"t3","name":"edit_file","ok":true,"output":{}})),
                            event(20, "tool/call", json!({"callId":"u5","name":"plan_update","input":{"id":"grade4","status":"done","note":"联合零遗忘审计最大漂移 0.0000000000"}})),
                            event(21, "tool/result", json!({"callId":"u5","name":"plan_update","ok":true,"output":{}})),
                            event(22, "assistant/message", json!({"turn":1,"reasoning":"检查四年级增量与 1–3 年级联合复考边界，确认最大漂移严格为 0。","text":"`test-grade4` 已实现并提交为 `269360d`。**1–4 年级联合零遗忘审计通过**，最大漂移为 `0.0000000000`。\n\n### 已完成\n- 增量记忆从 `12,539` 房扩到 `21,471` 房\n- 复考使用旧课原题：C2、C3 各 60/60，C8 零样本 4/4\n\n### 主要文件\n- [school_grade4.rs](hermitcrab_rs/src/school_grade4.rs#L274)：四年级入口、评分和联合审计\n- [school_grade3.rs](hermitcrab_rs/src/school_grade3.rs#L730)：共享毕业入口"})),
                        ]);
                        tasks_out.push(self.update(Message::SelectChatSubView(ChatSubView::Flow)));
                        self.state.flow.selected_frame_id = Some("t1-reply-22".into());
                    }
                    Some("math_preview") => {
                        const TASK: &str = "demo-math-preview";
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        self.state.active_task_id = Some(TASK.into());
                        self.state.tasks = vec![TaskItem {
                            task_id: TASK.into(),
                            prompt: "在线训练 CausalActionRoom 公式验证".into(),
                            status: "completed".into(),
                            ..Default::default()
                        }];
                        let event = |seq, event_type: &str, data| AgentEventItem {
                            seq, time: 0, event_type: event_type.into(), data,
                        };
                        let katex_user = "与基础自然例一起在线训练 CausalActionRoom（\ns\n(\nA\n,\nV\n,\nB\n)\n=\n(\ne\nA\n×\ne\nB\n)\n·\nv\ns(A,V,B)=(e\nA\n\n×e\nB\n)⋅v），结合双极闭包 \n𝑇\n∗\nT\n∗\n) 一起验证。";
                        let math_reply = "已按给定公式完成校验：行内公式 $s(A, V, B) = (e_A \\times e_B) \\cdot v$ 与双极闭包 $T^*$ 均已正确排版（成本 \\$100 与 $200 不受影响）。\n\n$$\n\\mathcal{L}(\\theta) = \\frac{1}{N} \\sum_{i=1}^{N} \\left( s(A_i, V_i, B_i) - y_i \\right)^2 + \\lambda \\sqrt{\\alpha^2 + \\beta_1^2}\n$$\n\n- 支持行内公式 \\(\\forall x \\in \\mathbb{R},\\; x^2 \\ge 0\\) 与块级公式复制。";
                        self.state.apply_chat_events(vec![
                            event(1, "user/message", json!({"turn":1,"text":katex_user})),
                            event(2, "assistant/message", json!({"turn":1,"text":math_reply})),
                        ]);
                        tasks_out.push(self.update(Message::SelectChatSubView(ChatSubView::Transcript)));
                    }
                    Some("perm_menu") => {
                        self.state.perm_menu_open = true;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
                    Some("model_menu") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::OpenModelPicker(ModelPickerTarget::Main)));
                    }
                    Some("risk_confirm") => {
                        self.state.risk_confirm_target = Some((PermissionTarget::Main,
                            self.state.tasks.iter().find(|t| !t.archived).map(|t| t.task_id.clone())));
                        self.state.risk_acknowledged = false;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
                    Some("scroll_away") => {
                        if let Some(target) = self
                            .state
                            .tasks
                            .iter()
                            .find(|t| !t.archived && t.prompt.contains("391c419"))
                            .or_else(|| self.state.tasks.iter().find(|t| !t.archived))
                        {
                            let id = target.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.chat_scrolled_away = true;
                    }
                    Some("right_changes") => {
                        self.state.right_open = true;
                        self.state.inspector_tab = InspectorTab::Changes;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
                    Some("right_preview") => {
                        self.state.hero_mode = false;
                        self.state.right_open = true;
                        self.state.right_panel_width = 430.0;
                        self.state.inspector_tab = InspectorTab::Preview;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::LoadWorkspaceFiles));
                    }
                    Some("queued_messages") => {
                        let id = "demo-queue";
                        self.state.hero_mode = false;
                        self.state.active_task_id = Some(id.into());
                        self.state.tasks = vec![serde_json::from_value(json!({
                            "task_id":id,"status":"running","title":"排队消息验收"
                        })).unwrap()];
                        let events = [
                            AgentEventItem { seq:1, time:0, event_type:"user/message".into(), data:json!({"text":"先核对当前运行状态。"}) },
                            AgentEventItem { seq:2, time:0, event_type:"user/interjection".into(), data:json!({"text":"补充：保留当前日志。"}) },
                        ];
                        self.state.transcript_blocks = build_transcript_blocks(&events).into();
                        self.state.set_draft("**下一轮**请核对这个结果。\n\n- 第一项：核对生成的文件和日志，保留完整上下文。\n- 第二项：确认这一段正文没有被缩写或省略。");
                        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/icons/icon.png");
                        self.state.composer_attachments = vec![icon.to_string_lossy().into_owned()];
                        tasks_out.push(self.update(Message::QueuePrompt));
                    }
                    Some("copied_file_reference") => {
                        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
                        self.state.selected_workspace = Some(root.to_string_lossy().into_owned());
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.active_task_id = Some("demo-file-reference".into());
                        let reference = |file: &str| {
                            let abs = root.join(file).to_string_lossy().replace('\\', "/");
                            format!("[{}](file;file:///{})", workspace_basename(file), abs.trim_start_matches('/'))
                        };
                        tasks_out.push(self.update(Message::ComposerPasteResolved {
                            origin: self.state.composer_origin(PermissionTarget::Main),
                            files: Vec::new(), fallback_text: Some(reference("desktop-iced/Cargo.toml")),
                        }));
                        let text = format!("请核对这份文件。\n\n{}", reference("AGENTS.md"));
                        self.state.transcript_blocks = build_transcript_blocks(&[AgentEventItem {
                            seq: 1, time: 0, event_type: "user/message".into(), data: json!({"text": text}),
                        }]).into();
                    }
                    Some("user_attachment_message") => {
                        let task = "demo-user-attachments";
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.active_task_id = Some(task.into());
                        let image = Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/icons/icon.png");
                        let id = format!("sha256:{}", "f".repeat(64));
                        let events = [AgentEventItem { seq: 1, time: 0, event_type: "user/message".into(), data: json!({
                            "message":{"content":[
                                {"type":"text","text":"请核对这张图片和验收文件。"},
                                {"type":"image","attachment":{"name":"app-icon.png","attachmentId":id}},
                                {"type":"file","attachment":{"name":"验收清单.md","attachmentId":"file-1"}}
                            ]}
                        })}];
                        let attachments = extract_user_attachments(&events[0]);
                        self.state.user_attachment_paths.insert(attachments[0].download_url(task).unwrap(), Some(image));
                        self.state.transcript_blocks = build_transcript_blocks(&events).into();
                    }
                    Some("chat_disclosure_anchor") => {
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.active_task_id = Some("demo-disclosure-anchor".into());
                        self.state.chat_history_start = Some(16);
                        self.state.chat_scrolled_away = true;
                        self.state.expanded_process.clear();
                        let mut events = Vec::new();
                        for turn in 1..=21 {
                            events.push(json!({"type":"user/message","data":{"text":format!("历史问题 {turn:02}")}}));
                            if turn == 10 {
                                let details = (1..=48).map(|i| format!("第 {i} 项长过程明细\n\n")).collect::<String>();
                                events.push(json!({"type":"assistant/reasoning","data":{"delta":details}}));
                            }
                            events.push(json!({"type":"assistant/message","data":{"text":format!("历史答复 {turn:02}")}}));
                        }
                        let events = events.into_iter().enumerate().map(|(seq, mut event)| {
                            event["seq"] = json!(seq + 1);
                            serde_json::from_value(event).expect("headless disclosure event fixture")
                        }).collect::<Vec<AgentEventItem>>();
                        self.state.transcript_blocks = build_transcript_blocks(&events).into();
                        // Simulate reading near the oldest loaded message without paging back.
                        tasks_out.push(operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::END));
                    }
                    Some("chat_history_prepend") => {
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.active_task_id = Some("demo-history-prepend".into());
                        self.state.chat_history_start = None;
                        self.state.chat_scrolled_away = false;
                        self.state.expanded_process.clear();
                        let mut events = Vec::new();
                        for turn in 1..=28 {
                            let question = format!("历史问题 {turn:02}");
                            let answer = format!("历史答复 {turn:02}：完整保留本轮消息和执行过程。");
                            events.push(json!({"type":"user/message","data":{"text":question}}));
                            if turn == 28 {
                                for index in 0..96 {
                                    events.push(json!({"type":"tool/call","data":{"name":"io.read","callId":index.to_string(),"input":{"path":"desktop-iced/src/views/chat.rs"}}}));
                                }
                            }
                            events.push(json!({"type":"assistant/message","data":{"message":{"content":[{"type":"text","text":answer}]}}}));
                        }
                        let events = events.into_iter().enumerate().map(|(seq, mut event)| {
                            event["seq"] = json!(seq + 1);
                            serde_json::from_value(event).expect("headless history event fixture")
                        }).collect::<Vec<AgentEventItem>>();
                        self.state.transcript_blocks = build_transcript_blocks(&events).into();
                        tasks_out.push(operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START));
                    }
                    Some("chat_markdown_image" | "right_markdown_image") => {
                        let in_panel = shot_state.as_deref() == Some("right_markdown_image");
                        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
                        let workspace = root.to_string_lossy().into_owned();
                        self.state.selected_workspace = Some(workspace.clone());
                        self.state.hero_mode = false;
                        self.state.right_open = in_panel;
                        self.state.active_task_id = Some("demo-markdown-image".into());
                        self.state.tasks.push(serde_json::from_value(json!({
                            "task_id":"demo-markdown-image", "title":"Markdown 图片预览",
                            "status":"completed", "kind":"code", "workspace": workspace,
                        })).unwrap());
                        let markdown = "## Markdown 图片预览\n\n![聊天图片预览](desktop/icons/icon.png)\n\n![找不到文件](desktop/icons/not-found.png)";
                        self.state.apply_chat_events(vec![
                            AgentEventItem { seq:1,time:0,event_type:"user/message".into(),data:json!({"turn":1,"text":"展示 Markdown 图片。"}) },
                            AgentEventItem { seq:2,time:0,event_type:"assistant/message".into(),data:json!({"turn":1,"message":{"content":markdown}}) },
                        ]);
                        if in_panel {
                            self.state.right_panel_width = 430.0;
                            self.state.inspector_tab = InspectorTab::Preview;
                            let path = "docs/demo-image.md".to_owned();
                            let text = "## 文档相对路径\n\n![文档图片预览](../desktop/icons/icon.png)".to_owned();
                            self.state.open_preview_tabs = vec![OpenPreviewTab {
                                path: path.clone(),
                                doc: Some(WorkspaceDoc {
                                    path, version: "v1".into(), bytes: text.len(), line_ending: "lf".into(),
                                    truncated: false, binary: false, editable: true, text: text.clone(),
                                }),
                                editor_columns: Self::preview_columns(&text),
                                editor_viewport: Default::default(), highlight_lines: None,
                                is_image: false, is_svg: false, image_path: None, markdown_source: false,
                                editor: iced::widget::text_editor::Content::with_text(&text),
                                dirty: false, saving: false, loading: false, error: None,
                            }];
                            self.state.active_preview_idx = 0;
                        }
                    }
                    Some("chat_user_question") => {
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        let task = "demo-user-question";
                        self.state.active_task_id = Some(task.into());
                        self.state.tasks.push(serde_json::from_value(json!({
                            "task_id":task,"title":"确认预览布局","status":"completed","kind":"code",
                        })).unwrap());
                        let events = [
                            AgentEventItem { seq:1,time:0,event_type:"user/message".into(),data:json!({"turn":1,"text":"把工作区的文件预览整理一下。"}) },
                            AgentEventItem { seq:2,time:0,event_type:"assistant/message".into(),data:json!({
                                "turn":1,"message":{"content":"你希望文件预览默认怎么打开？"},
                                "user_question":{"question":"你希望文件预览默认怎么打开？","options":[
                                    {"label":"在右侧打开","description":"保留当前对话，方便同时查看代码和回复。","recommended":true},
                                    {"label":"打开编辑器全览","description":"给文件更多空间，适合连续阅读和修改。"},
                                    {"label":"沿用现有行为","description":"只整理布局，不改变默认打开方式。"}
                                ]}
                            }) },
                        ];
                        self.state.apply_chat_events(events.to_vec());
                    }
                    Some("shared_chat_main" | "shared_chat_side") => {
                        const TASK: &str = "demo-shared-chat";
                        let workspace = self.state.active_workspace();
                        let task = serde_json::from_value(json!({
                            "task_id": TASK, "status": "completed", "title": "共用聊天验收", "workspace": workspace,
                        })).expect("shared chat mock task");
                        self.state.tasks.push(task);
                        self.state.slash_commands = vec![("review".into(), "检查当前改动".into())];
                        let events: Vec<AgentEventItem> = [
                            json!({"seq":1,"type":"turn/start","data":{"turn":1}}),
                            json!({"seq":2,"type":"user/message","data":{"text":"请检查桌面聊天的代码和测试。"}}),
                            json!({"seq":3,"type":"tool/call","data":{"name":"io.read","callId":"read","input":{"path":"desktop-iced/src/views/chat/mod.rs"}}}),
                            json!({"seq":4,"type":"tool/result","data":{"callId":"read","output":"已读取聊天组件"}}),
                            json!({"seq":5,"type":"assistant/message","data":{"text":"## 聊天组件检查完成\n\n工具和计划使用同一套显示方式。"}}),
                            json!({"seq":6,"type":"workspace/changes","data":{"turn":1,"files":[{"path":"desktop-iced/src/views/chat/mod.rs","added":4,"removed":2}]}}),
                            json!({"seq":7,"type":"plan/updated","data":{"steps":[{"id":"review","title":"核对聊天组件","status":"done"}]}}),
                        ].into_iter().map(|event| serde_json::from_value(event).expect("shared chat mock event")).collect();
                        self.state.active_task_id = Some(TASK.into());
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.apply_chat_events(events);
                        if shot_state.as_deref() == Some("shared_chat_side") {
                            tasks_out.push(self.update(Message::SelectDock(ActiveDock::Git)));
                            self.state.code_chat.open = true;
                            self.state.right_panel_width = 350.0;
                            self.state.switch_side_draft(SidebarMode::Code, Some(TASK.into()));
                            self.state.sync_side_transcript_from_main(TASK, true);
                        }
                    }
                    Some("chat_process_tool" | "chat_process_reasoning") => {
                        const TASK: &str = "demo-compact-process";
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.active_task_id = Some(TASK.into());
                        self.state.tasks.retain(|task| task.task_id != TASK);
                        self.state.tasks.push(serde_json::from_value(json!({
                            "task_id": TASK, "status": "running", "title": "Markdown 与执行过程",
                        })).expect("headless task fixture"));
                        self.state.expanded_process.clear();
                        self.state.expanded_tools.clear();
                        self.state.cached_visuals.clear();
                        let markdown = "## 发布验收\n\n请检查 **离线构建** 和 `main.rs`。\n\n- [x] 核对配置\n- [ ] 验证改动\n\n```rust\nfn verify() {\n    assert!(true);\n}\n```";
                        let mut events = vec![
                            json!({"seq":1,"type":"user/message","data":{"text":markdown}}),
                            json!({"seq":2,"type":"assistant/reasoning","data":{"delta":"先核对当前工作区。\n确认离线构建能命中缓存。"}}),
                            json!({"seq":3,"type":"tool/call","data":{"name":"io.read","callId":"read","input":{"path":"desktop-iced/src/views/chat.rs"}}}),
                            json!({"seq":4,"type":"tool/result","data":{"callId":"read","output":"source loaded"}}),
                        ];
                        if shot_state.as_deref() == Some("chat_process_reasoning") {
                            events.push(json!({"seq":5,"type":"assistant/reasoning","data":{"delta":"当前要确认执行摘要不会遮住最终回复。接下来检查工具调用密集的历史会话，保证完整的上下文能随滚动及时出现；这段较长的思考文字应该自然换行，最后几个字也必须看得到。"}}));
                        } else {
                            events.push(json!({"seq":5,"type":"tool/call","data":{"name":"io.read","callId":"render","input":{"path":"desktop-iced/src/views/long-directory-for-the-running-step/another-long-directory-for-wrapping/historical-transcript-renderer-final-marker.rs"}}}));
                        }
                        let events = events.into_iter().map(|event| {
                            serde_json::from_value(event).expect("headless event fixture")
                        }).collect::<Vec<AgentEventItem>>();
                        self.state.transcript_blocks = build_transcript_blocks(&events).into();
                    }
                    Some("chat_visual_reasoning") => {
                        const TASK: &str = "demo-visual-reasoning";
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.active_task_id = Some(TASK.into());
                        let event = |seq, event_type: &str, data| AgentEventItem {
                            seq, time: 0, event_type: event_type.into(), data,
                        };
                        self.state.reset_chat_history();
                        self.state.apply_chat_events(vec![
                            event(1, "user/message", json!({"text":"请检查图片预览。"})),
                            event(2, "assistant/delta", json!({"reasoning":"**Inspecting UI API content**"})),
                            event(3, "assistant/delta", json!({"reasoning":"**Searching response handlers**\n- 核对 `artifact_id` 与调用记录。"})),
                            event(4, "tool/call", json!({"callId":"register","name":"register_image"})),
                            event(5, "tool/result", json!({"message":{"toolCallId":"register"},"meta":{"result":{"artifact_id":"preview.png"}}})),
                            event(6, "tool/call", json!({"callId":"analyze","name":"analyze_images","input":{"artifact_ids":["preview.png"]}})),
                            event(7, "tool/result", json!({"message":{"toolCallId":"analyze"},"meta":{"result":{"analysis":"图标清晰。"}}})),
                            event(8, "assistant/message", json!({"text":"已检查图片预览。"})),
                        ]);
                        self.state.expanded_process.clear();
                        self.state.expanded_tools.clear();
                        self.state.expanded_process.insert(2);
                        self.state.expanded_tools.insert(6);
                        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/icons/icon.png");
                        self.state.visual_cache_paths.insert(format!("{TASK}/preview.png"), path);
                        tasks_out.push(operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START));
                    }
                    Some("tool_json_and_table") => {
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        self.state.active_task_id = Some("demo-g09".into());
                        self.state.right_open = false;
                        let icon_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("../desktop/icons/icon.png");
                        let demo_args = json!({
                            "target": "desktop-iced",
                            "include_metrics": true
                        });
                        let demo_res = json!({
                            "status": "passed",
                            "duration_ms": 1420,
                            "zero_warnings": true,
                            "deprecated_api": null,
                            "modules": {
                                "right_panel": "G07 multi-tab + #L highlight",
                                "composer": "G08 multiline + paste",
                                "tool_format": "G09 JsonTree + VisualEvidence"
                            },
                            "checks": [
                                "cargo test --offline",
                                "cargo build --offline",
                                "wgpu screenshot verify"
                            ]
                        });
                        let full_res = serde_json::to_string_pretty(&demo_res).unwrap_or_default();
                        let meta = tool_format::classify_tool(
                            "browser_screenshot",
                            &demo_args,
                            &demo_res,
                            "done",
                            Some(1420),
                        );
                        self.state.transcript_blocks = vec![
                            TranscriptBlock::User {
                                seq: 1,
                                turn: 1,
                                text: "请检查 G09 的 JSON Tree 折叠树、视觉证据缩略条以及 Markdown GFM 表格渲染效果。".into(),
                                studio_badge: None,
                                attachments: Vec::new(),
                                interjection: false,
                            },
                            TranscriptBlock::Tool {
                                seq: 2,
                                call_id: "call-g09-demo".into(),
                                name: "browser_screenshot".into(),
                                meta,
                                status: "done".into(),
                                full_args: r#"{"target":"desktop-iced","include_metrics":true}"#.to_owned().into(),
                                full_result: full_res.clone().into(),
                                detail_seq: None,
                                result_preview: full_res,
                            },
                            TranscriptBlock::Assistant {
                                seq: 3,
                                turn: 1,
                                text: "已完成 **G09** 三项核心组件升级，各模块实测状态如下：\n\n| 模块编号 | 组件名称 | 核心交互与视觉特性 | 当前状态 |\n| --- | --- | --- | --- |\n| G07 | FilePreviewPane | 多标签切换、等宽行号、#L 高亮自动定位 | 已验收 |\n| G08 | Multiline Composer | 44–180px 自适应高度、Hero 工作区切换、Ctrl+V 粘贴 | 已验收 |\n| G09 | JsonTree & GFM Table | 语法着色可折叠树、无边框斑马纹表格、缩略条直入灯箱 | 实机审图中 |\n| G10 | Blueprint Canvas | 节点点选拖拽缩放 + 9 模式检查抽屉 + 蓝图助手 | 待推进 |\n".into(),
                                reasoning: String::new(),
                                streaming: false,
                                tool_progress: None,
                                question: None,
                            },
                        ].into();
                        self.state.expanded_process.insert(2);
                        self.state.expanded_tools.insert(2);
                        // Collapse `checks` array by default in demo so both collapsed badge `[… 3 items]`
                        // and expanded object `{ 3 }` plus full GFM table fit on one screen!
                        self.state.toggled_json_paths.insert("2.checks".into());
                        self.state.cached_visuals = vec![
                            VisualEvidenceItem {
                                task_id: "demo-g09".into(),
                                artifact_id: "shot-main.png".into(),
                                tool: "screenshot".into(),
                                call_id: Some("call-g09-demo".into()),
                            },
                            VisualEvidenceItem {
                                task_id: "demo-g09".into(),
                                artifact_id: "brand-2x.png".into(),
                                tool: "analyze".into(),
                                call_id: Some("call-g09-demo".into()),
                            },
                        ];
                        if icon_path.is_file() {
                            self.state.visual_cache_paths.insert(
                                "demo-g09/shot-main.png".into(),
                                icon_path.clone(),
                            );
                            self.state.visual_cache_paths.insert(
                                "demo-g09/brand-2x.png".into(),
                                icon_path,
                            );
                        }
                        tasks_out.push(operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START));
                    }
                    Some("right_large_diff") => {
                        self.state.hero_mode = false;
                        self.state.right_open = true;
                        self.state.right_panel_width = 570.0;
                        self.state.inspector_tab = InspectorTab::Changes;
                        let path = "desktop-iced/src/main.rs".to_owned();
                        let old: Vec<_> = (1..=7200).map(|i| format!("// original line {i}")).collect();
                        let mut new = old.clone();
                        new.splice(7197..7197, (1..=4).map(|i| format!("// bottom insertion {i}")));
                        new.splice(3..3, (1..=3).map(|i| format!("// top insertion {i}")));
                        self.state.active_diff = Some(FileDiff {
                            path: path.clone(), old_text: old.join("\n"), new_text: Some(new.join("\n")),
                            ..FileDiff::default()
                        });
                        self.state.selected_diff_path = path.clone();
                        self.state.cached_changes = vec![TurnChangeSummary { turn: 1,
                            files: vec![FileChangeEntry { path, added: 7, deleted: 0, reverted: false }],
                            undo_available: false,
                        }];
                    }
                    Some("right_preview_tabs") | Some("right_preview_image") | Some("right_preview_editor") => {
                        let show_image = shot_state.as_deref() == Some("right_preview_image");
                        self.state.hero_mode = false;
                        self.state.right_open = true;
                        self.state.right_panel_width = 430.0;
                        self.state.inspector_tab = InspectorTab::Preview;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        let sample_rs = [
                            "//! Right Tonal Inspector (`预览 | 变更`) + Multi-Tab Preview",
                            "use crate::kernel::{ParsedFileLink, parse_local_file_link};",
                            "use crate::state::{AppRuntime, Message, OpenPreviewTab};",
                            "use crate::theme::{Palette, flat_surface, paper_scroll};",
                            "use iced::{Alignment, Element, Length, Padding};",
                            "",
                            "pub const PREVIEW_CODE_LINE_HEIGHT: f32 = 19.0;",
                            "",
                            "/// Resolve local `#L15-L22` target and jump to the matching line.",
                            "pub fn open_preview_target(",
                            "    app: &mut AppRuntime,",
                            "    href: &str,",
                            ") -> Option<ParsedFileLink> {",
                            "    let ws = app.active_workspace();",
                            "    let parsed = parse_local_file_link(href, &ws)?;",
                            "    if let Some(idx) = app.open_preview_tabs.iter().position(|t| t.path == parsed.path) {",
                            "        app.active_preview_idx = idx;",
                            "        app.open_preview_tabs[idx].highlight_lines = parsed.lines;",
                            "    } else {",
                            "        app.open_preview_tabs.push(OpenPreviewTab::new(parsed.path.clone(), parsed.lines));",
                            "        app.active_preview_idx = app.open_preview_tabs.len() - 1;",
                            "    }",
                            "    Some(parsed)",
                            "}",
                            "",
                            "/// Keep line numbers right-aligned and vertically locked to code rows.",
                            "pub fn format_line_badge(range: (usize, usize)) -> String {",
                            "    if range.0 == range.1 {",
                            "        format!(\"L{}\", range.0)",
                            "    } else {",
                            "        format!(\"L{}-{}\", range.0, range.1)",
                            "    }",
                            "}",
                        ]
                        .join("\n");
                        let icon_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("../desktop/icons/icon.png");
                        let sample_editor = iced::widget::text_editor::Content::with_text(&sample_rs);
                        let md_text = "# QuickAgent Desktop Parity\n\n- **G07**: Multi-tab file preview & `#L` jump\n".to_string();
                        let md_editor = iced::widget::text_editor::Content::with_text(&md_text);
                        self.state.open_preview_tabs = vec![
                            OpenPreviewTab {
                                path: "desktop-iced/src/views/right_panel.rs".into(),
                                editor_columns: Self::preview_columns(&sample_rs),
                                editor_viewport: Default::default(),
                                doc: Some(WorkspaceDoc {
                                    path: "desktop-iced/src/views/right_panel.rs".into(),
                                    version: "v1".into(),
                                    bytes: sample_rs.len(),
                                    line_ending: "lf".into(),
                                    truncated: false,
                                    binary: false,
                                    editable: true,
                                    text: sample_rs,
                                }),
                                highlight_lines: Some((15, 22)),
                                is_image: false,
                                is_svg: false,
                                image_path: None,
                                markdown_source: false,

                                editor: sample_editor,
                                dirty: false,
                                saving: false,
                                loading: false,
                                error: None,
                            },
                            OpenPreviewTab {
                                path: "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                                editor_columns: Self::preview_columns(&md_text),
                                editor_viewport: Default::default(),
                                doc: Some(WorkspaceDoc {
                                    path: "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                                    version: "v1".into(),
                                    bytes: md_text.len(),
                                    line_ending: "lf".into(),
                                    truncated: false,
                                    binary: false,
                                    editable: true,
                                    text: md_text,
                                }),
                                highlight_lines: None,
                                is_image: false,
                                is_svg: false,
                                image_path: None,
                                markdown_source: false,
                                editor: md_editor,
                                dirty: false,
                                saving: false,
                                loading: false,
                                error: None,
                            },
                            OpenPreviewTab {
                                path: "desktop/icons/icon.png".into(),
                                editor_columns: 0,
                                editor_viewport: Default::default(),
                                doc: None,
                                highlight_lines: None,
                                is_image: true,
                                is_svg: false,
                                image_path: icon_path.is_file().then_some(icon_path),
                                markdown_source: false,
                                editor: iced::widget::text_editor::Content::new(),
                                dirty: false,
                                saving: false,
                                loading: false,
                                error: None,
                            },
                        ];
                        self.state.active_preview_idx = if show_image { 2 } else { 0 };
                        self.state.workspace_files_root = Some(self.state.active_workspace());
                        self.state.workspace_files = vec![
                            "desktop-iced/src/views/right_panel.rs".into(),
                            "frontend/src/App.tsx".into(),
                            "scripts/check.py".into(),
                            "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                            "desktop/icons/icon.png".into(),
                            "docs/architecture.pdf".into(),
                            "docs/quarterly-report.docx".into(),
                            "benchmarks/latency.xlsx".into(),
                            "docs/release-deck.pptx".into(),
                        ];
                        if !show_image {
                            let target_y = (15usize.saturating_sub(5) as f32)
                                * views::right_panel::PREVIEW_CODE_LINE_HEIGHT;
                            tasks_out.push(operation::scroll_to(
                                views::right_panel::preview_code_scroll_id(),
                                scrollable::AbsoluteOffset {
                                    x: 0.0,
                                    y: target_y,
                                },
                            ));
                        }
                    }
                    Some("settings_general") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.settings_tab = SettingsTab::General;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                    }
                    Some("settings_models") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.settings_tab = SettingsTab::Models;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                    }
                    Some("settings_usage") | Some("settings_usage_7d") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::Last7Days;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::Last7Days));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_usage_today") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::Today;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::Today));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_usage_30d") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::Last30Days;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::Last30Days));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_usage_all") => {
                        self.state.settings_tab = SettingsTab::Usage;
                        self.state.usage_stats.range = UsageRange::All;
                        self.state.usage_stats.report =
                            Some(UsageStatsReport::demo_sample_for(UsageRange::All));
                        self.state.active_modal = Some(ModalKind::Settings);
                    }
                    Some("settings_edit_provider") => {
                        self.state.settings_tab = SettingsTab::Models;
                        self.state.settings_draft.dirty = true;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                    }
                    Some("shell_setup") => {
                        self.state.shell_setup.manual_open = true;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::ShellSetup)));
                    }
                    Some("settings_model_directory") => {
                        let provider = ProviderEntry {
                            id: "example".into(),
                            display_name: "示例提供商".into(),
                            url: "https://models.example.test/v1".into(),
                            api_type: "openai-responses".into(),
                            models: vec!["gpt-4o".into()],
                            has_api_key: true,
                            model_costs: Default::default(),
                        };
                        let settings = FullSettingsData {
                            raw: json!({
                                "revision": "demo",
                                "providers": [{
                                    "id": provider.id, "display_name": provider.display_name,
                                    "url": provider.url, "api_type": provider.api_type,
                                    "models": provider.models, "has_api_key": provider.has_api_key,
                                }],
                                "orchestrator_provider": provider.id,
                                "orchestrator_model": "gpt-4o",
                            }),
                            orchestrator_provider: provider.id.clone(),
                            orchestrator_model: "gpt-4o".into(),
                            providers: vec![provider],
                            ..FullSettingsData::default()
                        };
                        self.state.settings_draft.load_from(&settings);
                        self.state.full_settings = Some(settings);
                        self.state.settings_draft.editing_provider_idx = Some(0);
                        self.state.settings_draft.providers[0].model_discovery =
                            ModelDiscovery::Ready(vec!["gpt-4.1".into(), "gpt-4o".into(), "o4-mini".into()]);
                        self.state.active_modal = Some(ModalKind::Settings);
                        self.state.settings_tab = SettingsTab::Models;
                    }
                    Some("settings_special") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        if self.state.full_settings.is_none() {
                            let providers = vec![
                                ProviderEntry {
                                    id: "deepseek".into(),
                                    display_name: "DeepSeek 官方".into(),
                                    url: "https://api.deepseek.com/v1".into(),
                                    api_type: "openai-chat".into(),
                                    models: vec!["deepseek-v4-pro".into(), "deepseek-flash".into()],
                                    has_api_key: true,
                                    model_costs: Default::default(),
                                },
                                ProviderEntry {
                                    id: "deepseek-self".into(),
                                    display_name: "DeepSeek 中转".into(),
                                    url: "https://proxy.example.test/v1".into(),
                                    api_type: "openai-chat".into(),
                                    models: vec!["deepseek-v4-pro".into(), "deepseek-flash".into()],
                                    has_api_key: true,
                                    model_costs: Default::default(),
                                },
                                ProviderEntry {
                                    id: "subapi".into(),
                                    display_name: "SubAPI".into(),
                                    url: "https://sub.example.test/v1".into(),
                                    api_type: "openai-responses".into(),
                                    models: vec!["gpt-6.1-sol".into(), "gpt-6.2-sol".into()],
                                    has_api_key: true,
                                    model_costs: Default::default(),
                                },
                            ];
                            let settings = FullSettingsData {
                                raw: json!({
                                    "revision": "demo",
                                    "orchestrator_provider": "subapi",
                                    "orchestrator_model": "gpt-6.2-sol",
                                    "visual_tool_provider": "subapi",
                                    "visual_tool_model": "gpt-6.1-sol",
                                    "web_search_provider": "deepseek",
                                }),
                                orchestrator_provider: "subapi".into(),
                                orchestrator_model: "gpt-6.2-sol".into(),
                                visual_provider: "subapi".into(),
                                visual_model: "gpt-6.1-sol".into(),
                                web_search_provider: "deepseek".into(),
                                providers,
                                ..FullSettingsData::default()
                            };
                            self.state.settings_draft.load_from(&settings);
                            self.state.full_settings = Some(settings);
                            self.state.active_modal = Some(ModalKind::Settings);
                            self.state.settings_tab = SettingsTab::SpecialModels;
                        } else {
                            self.state.settings_tab = SettingsTab::SpecialModels;
                            tasks_out.push(self.update(Message::OpenModal(ModalKind::Settings)));
                        }
                    }
                    Some("history_modal") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::History)));
                        tasks_out.push(self.update(Message::SearchHistorySubmit));
                    }
                    Some("history_dates") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.history_tab = HistoryTab::Dates;
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::History)));
                    }
                    Some("image_lightbox") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        let icon_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("../desktop/icons/icon.png");
                        self.state.lightbox = Some(LightboxState {
                            items: vec![
                                LightboxItem {
                                    title: "QuickAgent 四叶标识原图.png".into(),
                                    subtitle: "25 KB · 视觉证据预览".into(),
                                    path: icon_path.clone(),
                                    task_id: self.state.tasks.first().map(|t| t.task_id.clone()),
                                },
                                LightboxItem {
                                    title: "第二张示例图.png".into(),
                                    subtitle: "图集切换示例".into(),
                                    path: icon_path,
                                    task_id: None,
                                },
                            ],
                            index: 0,
                            zoom: 1.0,
                        });
                    }
                    Some("workspace_modal") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        tasks_out.push(self.update(Message::OpenModal(ModalKind::Workspace)));
                    }
                    Some("observer") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            self.state.observer.enabled_sessions.insert(id.clone(), true);
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.right_open = true;
                        self.state.inspector_tab = InspectorTab::Observer;
                        self.state.observer.open = true;
                        tasks_out.push(self.load_observer_state());
                        tasks_out.push(self.update(Message::OpenModelPicker(ModelPickerTarget::Observer)));
                    }
                    Some("observer_edge_tab") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            self.state.observer.enabled_sessions.insert(id.clone(), true);
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.right_open = false;
                        self.state.observer.open = false;
                    }
                    Some("code_chat_office") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Office)));
                        self.state.code_chat.open = true;
                        self.state.right_panel_width = 410.0;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            tasks_out.push(self.update(Message::CodeChatSelectTask(
                                first.task_id.clone(),
                            )));
                        }
                        tasks_out.push(self.update(Message::OpenModelPicker(ModelPickerTarget::CodeChat)));
                    }
                    Some("blueprint") => {
                        self.state.workbench_mode = WorkbenchMode::Blueprint;
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Workbench)));
                    }
                    Some("blueprint_inspector")
                    | Some("blueprint_agent")
                    | Some("blueprint_modules")
                    | Some("blueprint_inbox") => {
                        let mode_tag = shot_state.as_deref().unwrap_or("blueprint_inspector");
                        let show_agent = mode_tag == "blueprint_agent";
                        self.state.active_dock = ActiveDock::Workbench;
                        self.state.workbench_mode = WorkbenchMode::Blueprint;
                        self.state.blueprint.view_kg_mode = true;
                        self.state.blueprint.active_namespace.clear();
                        self.state.blueprint.tab = Some(match mode_tag {
                            "blueprint_modules" => BlueprintTab::Modules,
                            "blueprint_inbox" => BlueprintTab::Inbox,
                            _ => BlueprintTab::Canvas,
                        });
                        self.state.blueprint.active_graph_id.clear();
                        self.state.blueprint.zoom = 1.0;
                        self.state.blueprint.selected_node_id = Some("blueprint-store".into());
                        self.state.blueprint.inspector_mode = BlueprintInspectorMode::Entities;
                        self.state.blueprint.impact_report = "目标实体：blueprint-store\n\n上游调用方 (2)：\n  • agent-service:routes (1 跳 · calls)\n  • observer-daemon:apply (1 跳 · composes)\n\n下游依赖 (1)：\n  • knowledge-graph:index (1 跳 · guards)\n\n红线不变量 (1)：\n  ! 写入前必须通过 SWC 语法校验并保留 Undo 快照".into();
                        self.state.blueprint.node_source = "export class BlueprintStore extends WorkspaceStore {\n  static anchors = [\n    'src/server/builtin_plugins/blueprint/store.rs:18',\n    'src/server/builtin_plugins/blueprint/routes.rs:95',\n  ];\n  static rules = ['落盘前必须 SWC 校验并保留撤销快照'];\n  graph = new KnowledgeGraph();\n\n  async applyObserverNote(note) {\n    this.validateSwcModules(note.modules);\n    return this.graph.rebuild();\n  }\n}".into();
                        let sample_module_code = "import { WorkspaceStore } from './core/store.js';\nimport { KnowledgeGraph } from './plugin/kg.js';\n\n/**\n * 蓝图持久化与原子撤销仓库\n */\nexport class BlueprintStore extends WorkspaceStore {\n  static anchors = [\n    'src/server/builtin_plugins/blueprint/store.rs:18',\n    'src/server/builtin_plugins/blueprint/routes.rs:95',\n  ];\n  static rules = [\n    '落盘前必须通过 SWC 语法校验',\n    '自动应用观察者提案必须写入撤销快照',\n  ];\n\n  graph = new KnowledgeGraph();\n  schemaVersion = 2;\n\n  async applyObserverNote(note) {\n    // 验证模块语法后原子写入\n    return this.graph.indexModules(note.modules);\n  }\n\n  undoSubmission(id) {\n    return this.restoreSnapshot(id);\n  }\n}\n";
                        self.state.blueprint.selected_module_ns = Some("plugin.blueprint".into());
                        self.state.blueprint.module_ns = "plugin.blueprint".into();
                        self.state.blueprint.module_code = sample_module_code.into();
                        self.state.blueprint.module_editor =
                            iced::widget::text_editor::Content::with_text(sample_module_code);
                        self.state.blueprint.module_error.clear();
                        self.state.blueprint.summary = Some(BlueprintStateSummary {
                            graphs: vec![
                                ("core-arch".into(), "核心运行时与蓝图闭环".into()),
                                ("desktop-ui".into(), "Iced 纯纸桌面端渲染链路".into()),
                            ],
                            playbooks: vec![BlueprintPlaybookSummary {
                                id: "pb-iced-verify".into(),
                                title: "Iced 桌面端实机 GPU 截图验收路径".into(),
                                trigger: "修改 desktop-iced UI 或蓝图视图后".into(),
                                summary: "cargo test → cargo build → QUICKAGENT_SHOT_STATE 逐像素审图".into(),
                                steps_count: 4,
                                anchor_count: 3,
                                ..Default::default()
                            }],
                            inbox: vec![
                                BlueprintInboxItem {
                                    id: "obs-sub-001".into(),
                                    title: "蓝图路由强制同源 Sec-Fetch-Site 校验".into(),
                                    kind: "blueprint".into(),
                                    trigger: "在原生客户端新增 /api/blueprint/* 写接口调用时".into(),
                                    status: "applied".into(),
                                    summary: "所有 /api/blueprint/* 路由都挂了 local_browser 中间件，POST/PUT/DELETE 必须携带 Sec-Fetch-Site: same-origin，否则稳定返回 403。".into(),
                                    anchor_files: vec![
                                        "src/server/builtin_plugins/blueprint/routes.rs".into(),
                                        "desktop-iced/src/kernel.rs".into(),
                                    ],
                                    source_task_id: Some("task-bp-audit".into()),
                                    source_task_title: "核查蓝图与观察者客户端实现".into(),
                                    created_at: "2026-12-01T08:23:05+08:00".into(),
                                    merged_playbook_id: Some("pb-iced-verify".into()),
                                    environment: vec!["所有蓝图 HTTP 写请求必须开启 same_origin = true".into()],
                                    pitfalls: vec![
                                        "POST /api/blueprint/observer/chat 请求体字段名为 message 而非 prompt".into(),
                                        "ObserverLink 已忽略字段名为 dismissed_ids 而非 dismissed_suggestion_ids".into(),
                                    ],
                                    verify_commands: vec!["cd desktop-iced && cargo test".into()],
                                    modules_count: 1,
                                    relations_count: 2,
                                },
                                BlueprintInboxItem {
                                    id: "obs-sub-002".into(),
                                    title: "JS 类蓝图模块 SWC 语法校验与 VM 预加载约定".into(),
                                    kind: "module".into(),
                                    trigger: "新增或重构 .quickagent/blueprint/modules/*.js 类蓝图时".into(),
                                    status: "pending".into(),
                                    summary: "可执行 JS 模块按命名空间映射文件路径，支持 extends 与属性实例化组合（new ClassName()），并自动在 run_js VM 中挂载为 BP.<ns>.<Class>。".into(),
                                    anchor_files: vec![
                                        "src/server/builtin_plugins/blueprint/js_modules.rs".into(),
                                        "src/server/builtin_plugins/blueprint/knowledge_graph.rs".into(),
                                    ],
                                    source_task_id: Some("task-js-bp".into()),
                                    source_task_title: "可执行 JS 类蓝图与知识图谱升级".into(),
                                    created_at: "2026-12-01T08:15:00+08:00".into(),
                                    merged_playbook_id: None,
                                    environment: vec!["单模块大小上限 512 KB，仅允许纯 JS（ES2022）".into()],
                                    pitfalls: vec!["暂仅支持具名 import { A } from './...'，避免 default/namespace 导入".into()],
                                    verify_commands: vec!["cargo test blueprint".into()],
                                    modules_count: 2,
                                    relations_count: 1,
                                },
                            ],
                            drifted_playbooks: 0,
                            drifted_ports: 0,
                        });
                        self.state.blueprint.selected_node_id = Some("concept-pricing".into());
                        self.state.blueprint.node_source.clear();
                        self.state.blueprint.kg = Some(BlueprintKgResponse {
                            primary_graph_id: Some("core-arch".into()),
                            kg: KgGraph {
                                namespaces: vec![
                                    "server.routes".into(),
                                    "plugin.blueprint".into(),
                                    "plugin.observer".into(),
                                    "plugin.kg".into(),
                                ],
                                nodes: vec![
                                    KgNode {
                                        id: "agent-service".into(),
                                        name: "AgentService".into(),
                                        namespace: "server.routes".into(),
                                        kind: "service".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["runtime".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("server/routes.js".into()),
                                        extends: None,
                                        summary: "统一 HTTP/SSE 会话与工作区路由入口".into(),
                                        anchors: vec!["src/server/agent_service/routes.rs:42".into()],
                                        rules: Vec::new(),
                                        properties: vec![KgProperty {
                                            name: "store".into(),
                                            kind: "class_ref".into(),
                                            value: "new BlueprintStore()".into(),
                                            class_ref: Some("BlueprintStore".into()),
                                        }],
                                        ports: vec![KgPort {
                                            id: "dispatch".into(),
                                            name: "dispatch".into(),
                                            direction: "in".into(),
                                            signature: "dispatch(req)".into(),
                                            summary: "分发请求至内核服务".into(),
                                            line_start: 12,
                                            line_end: 28,
                                        }],
                                        provenance: Vec::new(),
                                        x: Some(36.0),
                                        y: Some(36.0),
                                    },
                                    KgNode {
                                        id: "blueprint-store".into(),
                                        name: "BlueprintStore".into(),
                                        namespace: "plugin.blueprint".into(),
                                        kind: "store".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["storage".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("plugin/blueprint.js".into()),
                                        extends: Some("WorkspaceStore".into()),
                                        summary: "蓝图持久化、JS 模块校验与撤销快照仓库".into(),
                                        anchors: vec![
                                            "src/server/builtin_plugins/blueprint/store.rs:18".into(),
                                            "src/server/builtin_plugins/blueprint/routes.rs:95".into(),
                                        ],
                                        rules: vec!["落盘前必须 SWC 校验并保留撤销快照".into()],
                                        properties: vec![
                                            KgProperty {
                                                name: "graph".into(),
                                                kind: "class_ref".into(),
                                                value: "new KnowledgeGraph()".into(),
                                                class_ref: Some("KnowledgeGraph".into()),
                                            },
                                            KgProperty {
                                                name: "schemaVersion".into(),
                                                kind: "value".into(),
                                                value: "2".into(),
                                                class_ref: None,
                                            },
                                        ],
                                        ports: vec![
                                            KgPort {
                                                id: "applyObserverNote".into(),
                                                name: "applyObserverNote".into(),
                                                direction: "both".into(),
                                                signature: "async applyObserverNote(note)".into(),
                                                summary: "校验并原子写入观察者提案".into(),
                                                line_start: 18,
                                                line_end: 24,
                                            },
                                            KgPort {
                                                id: "undoSubmission".into(),
                                                name: "undoSubmission".into(),
                                                direction: "both".into(),
                                                signature: "undoSubmission(id)".into(),
                                                summary: "按快照撤销自动应用".into(),
                                                line_start: 26,
                                                line_end: 30,
                                            },
                                        ],
                                        provenance: Vec::new(),
                                        x: Some(346.0),
                                        y: Some(92.0),
                                    },
                                    KgNode {
                                        id: "observer-daemon".into(),
                                        name: "ObserverDaemon".into(),
                                        namespace: "plugin.observer".into(),
                                        kind: "service".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["runtime".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("plugin/observer.js".into()),
                                        extends: None,
                                        summary: "内核常驻只读观察者守护进程".into(),
                                        anchors: vec!["src/server/builtin_plugins/blueprint/observer_daemon.rs:12".into()],
                                        rules: vec!["只读观察者严禁触发写工具".into()],
                                        properties: vec![KgProperty {
                                            name: "store".into(),
                                            kind: "class_ref".into(),
                                            value: "new BlueprintStore()".into(),
                                            class_ref: Some("BlueprintStore".into()),
                                        }],
                                        ports: vec![KgPort {
                                            id: "triggerInspect".into(),
                                            name: "triggerInspect".into(),
                                            direction: "in".into(),
                                            signature: "async triggerInspect(taskId)".into(),
                                            summary: "轮次结束后自动旁观巡检".into(),
                                            line_start: 10,
                                            line_end: 22,
                                        }],
                                        provenance: Vec::new(),
                                        x: Some(36.0),
                                        y: Some(218.0),
                                    },
                                    KgNode {
                                        id: "knowledge-graph".into(),
                                        name: "KnowledgeGraph".into(),
                                        namespace: "plugin.kg".into(),
                                        kind: "module".into(),
                                        entity_kind: Some("service".into()),
                                        tags: vec!["knowledge-graph".into()],
                                        domain: "code".into(),
                                        source_kind: "js".into(),
                                        module_file: Some("plugin/kg.js".into()),
                                        extends: None,
                                        summary: "SWC AST 类图、语义边与相似类检索索引".into(),
                                        anchors: vec!["src/server/builtin_plugins/blueprint/knowledge_graph.rs:1".into()],
                                        rules: Vec::new(),
                                        properties: Vec::new(),
                                        ports: vec![KgPort {
                                            id: "indexModules".into(),
                                            name: "indexModules".into(),
                                            direction: "in".into(),
                                            signature: "indexModules(modules)".into(),
                                            summary: "聚合 AST 与语义关系边".into(),
                                            line_start: 8,
                                            line_end: 19,
                                        }],
                                        provenance: Vec::new(),
                                        x: Some(346.0),
                                        y: Some(274.0),
                                    },
                                    KgNode { id: "concept-pricing".into(), name: "折扣规则".into(), namespace: "decision.pricing".into(), kind: "concept".into(), entity_kind: Some("policy".into()), tags: vec!["pricing".into(), "approval".into()], domain: "decision".into(), summary: "折扣超过阈值时需要负责人审批".into(), anchors: vec!["https://docs.example.test/discount-policy".into()], x: Some(36.0), y: Some(402.0), ..Default::default() },
                                    KgNode { id: "doc-contract".into(), name: "客户合同".into(), namespace: "docs.sales".into(), kind: "document".into(), entity_kind: Some("document".into()), tags: vec!["sales".into()], domain: "docs".into(), anchors: vec!["doc://contracts/customer-v2".into()], summary: "客户续约条款与折扣上限".into(), x: Some(346.0), y: Some(402.0), ..Default::default() },
                                    KgNode { id: "decision-discount".into(), name: "季度定价决策".into(), namespace: "decision.q4".into(), kind: "decision".into(), entity_kind: Some("decision".into()), tags: vec!["q4".into()], domain: "decision".into(), summary: "采用分级折扣并每季度复核".into(), anchors: vec!["https://example.test/pricing".into()], x: Some(36.0), y: Some(532.0), ..Default::default() },
                                ],
                                edges: vec![
                                    KgEdge {
                                        id: "e-calls-1".into(),
                                        source_entity: "agent-service".into(),
                                        source_port: "dispatch".into(),
                                        target_entity: "blueprint-store".into(),
                                        target_port: "applyObserverNote".into(),
                                        relation: "calls".into(),
                                        label: "calls".into(),
                                        invariant: None,
                                        severity: "info".into(),
                                        origin: "semantic".into(),
                                        provenance: Vec::new(),
                                    },
                                    KgEdge {
                                        id: "e-comp-1".into(),
                                        source_entity: "observer-daemon".into(),
                                        source_port: "store".into(),
                                        target_entity: "blueprint-store".into(),
                                        target_port: "".into(),
                                        relation: "composes".into(),
                                        label: "composes".into(),
                                        invariant: None,
                                        severity: "info".into(),
                                        origin: "ast".into(),
                                        provenance: Vec::new(),
                                    },
                                    KgEdge {
                                        id: "e-knowledge-1".into(), source_entity: "concept-pricing".into(), target_entity: "doc-contract".into(), relation: "references".into(), label: String::new(), ..Default::default()
                                    },
                                    KgEdge {
                                        id: "e-knowledge-2".into(), source_entity: "decision-discount".into(), target_entity: "concept-pricing".into(), relation: "defines".into(), label: String::new(), ..Default::default()
                                    },
                                    KgEdge {
                                        id: "e-guard-1".into(),
                                        source_entity: "blueprint-store".into(),
                                        source_port: "graph".into(),
                                        target_entity: "knowledge-graph".into(),
                                        target_port: "indexModules".into(),
                                        relation: "guards".into(),
                                        label: "guards".into(),
                                        invariant: Some("SWC 校验后才重建索引".into()),
                                        severity: "warn".into(),
                                        origin: "ast".into(),
                                        provenance: Vec::new(),
                                    },
                                ],
                                similar_pairs: vec![SimilarClassHint {
                                    a: "plugin.blueprint.BlueprintStore".into(),
                                    b: "plugin.observer.ObserverDaemon".into(),
                                    reason: "共享蓝图路由锚点文件，建议复查职责边界".into(),
                                    shared_anchors: vec!["src/server/builtin_plugins/blueprint/routes.rs".into()],
                                }],
                                module_count: 3,
                                playbook_count: 1,
                            },
                            modules: vec![
                                BlueprintModule {
                                    namespace: "plugin.blueprint".into(),
                                    rel_file: "plugin/blueprint.js".into(),
                                    code: sample_module_code.into(),
                                    class_names: vec!["BlueprintStore".into()],
                                },
                                BlueprintModule {
                                    namespace: "plugin.observer".into(),
                                    rel_file: "plugin/observer.js".into(),
                                    code: "import { BlueprintStore } from './blueprint.js';\n\nexport class ObserverDaemon {\n  static anchors = ['src/server/builtin_plugins/blueprint/observer_daemon.rs:12'];\n  static rules = ['只读观察者严禁触发写工具'];\n  store = new BlueprintStore();\n\n  async triggerInspect(taskId) {\n    return this.store.applyObserverNote({ taskId });\n  }\n}\n".into(),
                                    class_names: vec!["ObserverDaemon".into()],
                                },
                                BlueprintModule {
                                    namespace: "plugin.kg".into(),
                                    rel_file: "plugin/kg.js".into(),
                                    code: "export class KnowledgeGraph {\n  static anchors = ['src/server/builtin_plugins/blueprint/knowledge_graph.rs:1'];\n  indexModules(modules) {\n    return modules.length;\n  }\n}\n".into(),
                                    class_names: vec!["KnowledgeGraph".into()],
                                },
                            ],
                            module_errors: Vec::new(),
                        });
                        if show_agent {
                            self.state.blueprint.agent.open = true;
                            self.state.blueprint.agent.blocks = vec![
                                TranscriptBlock::User {
                                    seq: 1,
                                    turn: 1,
                                    text: "分析 BlueprintStore 的影响面，并校验所有红线约束是否完整。".into(),
                                    studio_badge: None,
                                    attachments: Vec::new(),
                                    interjection: false,
                                },
                                TranscriptBlock::Tool {
                                    seq: 2,
                                    call_id: "bp-c1".into(),
                                    name: "blueprint__search".into(),
                                    meta: tool_format::classify_tool(
                                        "blueprint__search",
                                        &json!({"query": "BlueprintStore"}),
                                        &json!({"ok": true}),
                                        "done",
                                        Some(38),
                                    ),
                                    status: "done".into(),
                                    full_args: Default::default(),
                                    full_result: Default::default(),
                                detail_seq: None,
                                    result_preview: String::new(),
                                },
                                TranscriptBlock::Assistant {
                                    seq: 3,
                                    turn: 1,
                                    text: "已核对 4 个可执行 JS 类实体与 3 条关系边：\n1. BlueprintStore 受 AgentService 与 ObserverDaemon 共同依赖；\n2. 下游 KnowledgeGraph 具备 guards 守卫边；\n3. 所有锚点文件均存在且无漂移，画布已同步更新。".into(),
                                    reasoning: String::new(),
                                    streaming: false,
                                    tool_progress: None,
                                    question: None,
                                },
                            ];
                        }
                    }
                    Some("skill_workbench") => {
                        self.state.workbench_mode = WorkbenchMode::Flows;
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Workbench)));
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SkillWbSelectTask(id)));
                        }
                    }
                    Some("skill_workbench_diff") => {
                        self.state.workbench_mode = WorkbenchMode::Flows;
                        self.state.active_dock = ActiveDock::Workbench;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            self.state.skill_wb.selected_task_id = Some(id.clone());
                            let orig = "const status = await git.status();\nconst diff = await git.diff();\nreturn { status, diff };";
                            let next = "const status = await git.status({ includeUntracked: true });\nconst diff = await git.diff({ staged: false });\nconst summary = summarizeChanges(status, diff);\nreturn { status, diff, summary };";
                            self.state.skill_wb.programs = vec![(1, orig.into())];
                            self.state.skill_wb.drafts = vec![WorkflowDraftItem {
                                id: "draft-preview-01".into(),
                                title: "Git 变更巡检技能草稿".into(),
                                summary: "提炼自历史会话编排".into(),
                                source_task: id,
                                chat_task: None,
                            }];
                            self.state.skill_wb.active_draft_id = Some("draft-preview-01".into());
                            self.state.skill_wb.draft_files = vec![WorkflowDraftFile {
                                path: "programs/program-1.js".into(),
                                status: "modified".into(),
                                original: Some(orig.into()),
                                current: next.into(),
                            }];
                            self.state.skill_wb.code_tab = SkillCodeTab::Diff;
                        }
                    }
                    Some("git") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Git)));
                    }
                    Some("git_code_chat") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Git)));
                        self.state.code_chat.open = true;
                        self.state.right_panel_width = 390.0;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::CodeChatSelectTask(id)));
                        }
                    }
                    Some("git_code_chat_sessions") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Git)));
                        self.state.code_chat.open = true;
                        self.state.code_chat.sessions_open = true;
                        self.state.right_panel_width = 390.0;
                    }
                    Some("git_branches") => {
                        self.state.git.tab = Some(GitTab::BranchesAndStash);
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Git)));
                    }
                    Some("ssh") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Ssh)));
                    }
                    Some("ssh_terminal" | "ssh_ai_terminal" | "ssh_server_modal") => {
                        let show_modal = shot_state.as_deref() == Some("ssh_server_modal");
                        self.state.active_dock = ActiveDock::Ssh;
                        self.state.ssh.tab = Some(SshTab::Terminal);
                        self.state.ssh.servers = vec![
                            SshServerItem {
                                id: "srv-prod-201".into(),
                                name: "prod-gpu-201".into(),
                                host: "10.0.12.201".into(),
                                port: 22,
                                username: "ops".into(),
                                auth_type: "key_file".into(),
                                env_tier: "prod".into(),
                                require_approval: true,
                                key_path: Some("~/.ssh/id_ed25519".into()),
                                default_dir: Some("/srv/rag-go".into()),
                                host_key_fingerprint: Some("SHA256:9xK2m...f8Q".into()),
                            },
                            SshServerItem {
                                id: "srv-dev-88".into(),
                                name: "dev-staging-88".into(),
                                host: "10.0.12.88".into(),
                                port: 2222,
                                username: "deploy".into(),
                                auth_type: "password".into(),
                                env_tier: "staging".into(),
                                require_approval: false,
                                key_path: None,
                                default_dir: Some("/opt/quickagent".into()),
                                host_key_fingerprint: None,
                            },
                        ];
                        self.state.ssh.selected_id = Some("srv-prod-201".into());
                        self.state.ssh.term_history = vec![
                            "uname -a".into(),
                            "systemctl status rag-api --no-pager".into(),
                        ];
                        self.state.ssh.term_lines = vec![
                            SshTermLine {
                                kind: SshTermLineKind::Info,
                                text: "已就绪 · prod-gpu-201 (ops@10.0.12.201:22 · key_file)".into(),
                            },
                            SshTermLine {
                                kind: SshTermLineKind::Prompt,
                                text: "ops@10.0.12.201:~$ uname -a".into(),
                            },
                            SshTermLine {
                                kind: SshTermLineKind::Output,
                                text: "Linux prod-gpu-201 6.8.0-49-generic #49-Ubuntu SMP x86_64 GNU/Linux".into(),
                            },
                            SshTermLine {
                                kind: SshTermLineKind::Prompt,
                                text: "ops@10.0.12.201:~$ systemctl status rag-api --no-pager".into(),
                            },
                            SshTermLine {
                                kind: SshTermLineKind::Output,
                                text: "● rag-api.service - QuickAgent RAG Go Backend\n   Loaded: loaded (/etc/systemd/system/rag-api.service; enabled)\n   Active: active (running) since Mon 2026-11-30 09:12:41 CST; 10h ago\n   Memory: 248.6M (peak: 312.0M)".into(),
                            },
                        ];
                        if shot_state == Some("ssh_ai_terminal") {
                            let task = "demo-ssh";
                            let server = "srv-prod-201";
                            let key = SshUiState::ai_tab_key(task, server);
                            self.state.ssh.ai_tab_order.push((key.clone(), task.into(), server.into()));
                            self.state.ssh.active_term_tab = Some(key.clone());
                            self.state.ssh.ai_cards_by_tab.insert(key, vec![SshCommandCard {
                                seq: 1, is_ai: true, tool_name: "ssh__exec".into(), server_id: server.into(),
                                host_label: "prod-gpu-201".into(), cwd: "/srv/rag-go".into(),
                                git_branch: Some("main".into()), git_dirty: true,
                                command: "target=notes.txt\nif [ -n \"$target\" ]; then\n    printf '%s\\n' \"$target\" # Print path\nfi".into(),
                                output_ansi: "\x1b[32m M src/main.rs\x1b[0m\n\n\x1b[36m?? notes.txt\x1b[0m\n".into(),
                                stderr_ansi: "warning: sample output\n".into(),
                                running: false, exit_code: Some(0), elapsed_ms: None,
                            }]);
                        }
                        if show_modal {
                            self.state.ssh.server_modal = Some(SshServerModalState {
                                editing_id: Some("srv-prod-201".into()),
                                name: "prod-gpu-201".into(),
                                host: "10.0.12.201".into(),
                                port: "22".into(),
                                username: "ops".into(),
                                auth_type: "key_file".into(),
                                key_path: "~/.ssh/id_ed25519".into(),
                                secret: String::new(),
                                env_tier: "prod".into(),
                                default_dir: "/srv/rag-go".into(),
                                notes: "华东生产 GPU 推理节点".into(),
                                saving: false,
                            });
                        }
                    }
                    Some("interrupted") => {
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        let tid = "task-interrupted-demo".to_owned();
                        self.state.active_task_id = Some(tid.clone());
                        self.state.tasks = vec![TaskItem {
                            task_id: tid.clone(),
                            status: "interrupted".into(),
                            title: Some("实现原生 word-iced 编辑器与 A4 排版".into()),
                            prompt: "请实现 word-iced 原生编辑器".into(),
                            workspace: Some(
                                "/home/goodtime/Documents/project/codex-workspace-mcp".into(),
                            ),
                            model: "gpt-6.2-sol".into(),
                            created_at: 1_796_197_400_000,
                            updated_at: 1_796_198_383_000,
                            pinned: false,
                            ..Default::default()
                        }];
                        self.state.apply_chat_events(vec![
                            AgentEventItem {
                                seq: 1,
                                event_type: "user/message".into(),
                                time: 1_796_197_400_000,
                                data: json!({ "text": "实现原生 word-iced 编辑器，完成后跑单测和无头截图自检。" }),
                            },
                            AgentEventItem {
                                seq: 2,
                                event_type: "assistant/message".into(),
                                time: 1_796_198_383_000,
                                data: json!({ "text": "已完成 `backend.rs`、`model.rs`、`ui.rs` 编写，准备执行最终测试…" }),
                            },
                        ]);
                        self.state.external_studio_context = Some(ExternalStudioContext {
                            plugin_id: "word".into(),
                            badge: "Word Studio".into(),
                            detail: "Fieldwork Report.docx · p_summary".into(),
                            prompt_text: "当前选中段落 p_summary".into(),
                            updated_at_ms: 1_796_198_390_000,
                        });
                    }
                    Some("office") => {
                        if self.state.plugins_inventory.is_none() {
                            self.state.studio_catalog = build_studio_catalog(&demo_office_studio_packages());
                        }
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Office)));
                    }
                    Some("office_g12") | Some("warm_cotton") => {
                        if shot_state.as_deref() == Some("warm_cotton") {
                            self.state.tone = PaperTone::WarmCotton;
                            self.text_cache
                                .sync_display(self.state.tone, self.state.scale_factor);
                        }
                        if self.state.plugins_inventory.is_none() {
                            self.state.studio_catalog = build_studio_catalog(&demo_office_studio_packages());
                        }
                        self.state.active_dock = ActiveDock::Office;
                        self.state.office_recents = vec![
                            OfficeRecentDoc {
                                path: "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                                name: "PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                                slot_id: "markdown".into(),
                                file_url: String::new(),
                            },
                            OfficeRecentDoc {
                                path: "docs/releases/QuickAgent-v2.0-Overview.pptx".into(),
                                name: "QuickAgent-v2.0-Overview.pptx".into(),
                                slot_id: "ppt".into(),
                                file_url: String::new(),
                            },
                            OfficeRecentDoc {
                                path: "docs/Q4-Architecture-Review.docx".into(),
                                name: "Q4-Architecture-Review.docx".into(),
                                slot_id: "word".into(),
                                file_url: String::new(),
                            },
                            OfficeRecentDoc {
                                path: "benchmarks/latency-matrix.xlsx".into(),
                                name: "latency-matrix.xlsx".into(),
                                slot_id: "excel".into(),
                                file_url: String::new(),
                            },
                        ];
                    }
                    Some("ppt_studio") => {
                        self.state.active_dock = ActiveDock::Ppt;
                        self.state.code_chat.open = false;
                        self.state.ppt_studio.files = vec![
                            PptFileEntry {
                                name: "QuickAgent-v2.0-Overview.pptx".into(),
                                rel_path: "docs/releases/QuickAgent-v2.0-Overview.pptx".into(),
                                abs_path: "docs/releases/QuickAgent-v2.0-Overview.pptx".into(),
                            },
                            PptFileEntry {
                                name: "Q3-Operating-Plan.pptx".into(),
                                rel_path: "decks/Q3-Operating-Plan.pptx".into(),
                                abs_path: "decks/Q3-Operating-Plan.pptx".into(),
                            },
                        ];
                        self.state.ppt_studio.apply_loaded(
                            LoadedPptPayload {
                                path: Some("docs/releases/QuickAgent-v2.0-Overview.pptx".into()),
                                deck: PptDeck::demo(),
                            },
                            false,
                        );
                    }
                    Some("pdf_studio") => {
                        self.state.active_dock = ActiveDock::Pdf;
                        self.state.code_chat.open = false;
                        self.state.pdf_studio.files = vec![
                            PdfFileEntry {
                                name: "Q4-Security-Audit.pdf".into(),
                                rel_path: "reports/Q4-Security-Audit.pdf".into(),
                                abs_path: "reports/Q4-Security-Audit.pdf".into(),
                            },
                            PdfFileEntry {
                                name: "Architecture-Whitepaper.pdf".into(),
                                rel_path: "docs/Architecture-Whitepaper.pdf".into(),
                                abs_path: "docs/Architecture-Whitepaper.pdf".into(),
                            },
                        ];
                        if let Ok(bytes) = rust_pdf::sample::generate()
                            && let Ok(payload) = inspect_pdf_bytes(
                                Some("reports/Q4-Security-Audit.pdf".into()),
                                bytes,
                                true,
                            )
                        {
                            self.state.pdf_studio.apply_loaded(payload, false);
                            self.state.pdf_studio.add_reading_note(
                                "第 1 页核心指标已核对，建议在季度评审会上同步。".into(),
                            );
                        }
                    }
                    Some("excel_studio") => {
                        self.state.active_dock = ActiveDock::Excel;
                        self.state.code_chat.open = false;
                        self.state.excel_studio.files = vec![
                            ExcelFileEntry {
                                name: "Q1-Revenue-Report.xlsx".into(),
                                rel_path: "finance/Q1-Revenue-Report.xlsx".into(),
                                abs_path: "finance/Q1-Revenue-Report.xlsx".into(),
                            },
                            ExcelFileEntry {
                                name: "latency-matrix.xlsx".into(),
                                rel_path: "benchmarks/latency-matrix.xlsx".into(),
                                abs_path: "benchmarks/latency-matrix.xlsx".into(),
                            },
                            ExcelFileEntry {
                                name: "2026-Roadmap-Hours.xlsx".into(),
                                rel_path: "pmo/2026-Roadmap-Hours.xlsx".into(),
                                abs_path: "pmo/2026-Roadmap-Hours.xlsx".into(),
                            },
                        ];
                        let wb = template_workbook(ExcelTemplate::RevenueReport);
                        self.state.excel_studio.load_workbook(
                            Some("finance/Q1-Revenue-Report.xlsx".into()),
                            wb,
                        );
                        self.state.excel_studio.selected =
                            excel_editor_engine::model::Coord { row: 4, col: 6 };
                        self.state.excel_studio.sync_formula_input();
                    }
                    Some("word_studio") => {
                        self.state.active_dock = ActiveDock::Word;
                        self.state.code_chat.open = false;
                        self.state.word_studio.files = vec![
                            WordFileEntry {
                                name: "Q4-Architecture-Review.docx".into(),
                                rel_path: "docs/Q4-Architecture-Review.docx".into(),
                                abs_path: "docs/Q4-Architecture-Review.docx".into(),
                            },
                            WordFileEntry {
                                name: "Product-Roadmap-2026.docx".into(),
                                rel_path: "docs/Product-Roadmap-2026.docx".into(),
                                abs_path: "docs/Product-Roadmap-2026.docx".into(),
                            },
                            WordFileEntry {
                                name: "Weekly-Sync-Notes.docx".into(),
                                rel_path: "notes/Weekly-Sync-Notes.docx".into(),
                                abs_path: "notes/Weekly-Sync-Notes.docx".into(),
                            },
                        ];
                        let doc = template_document(
                            WordTemplate::TechSpec,
                            "Q4 桌面端架构评审文档",
                        );
                        self.state.word_studio.load_document(
                            Some("docs/Q4-Architecture-Review.docx".into()),
                            doc,
                        );
                        self.state.word_studio.select_block(1);
                    }
                    Some("markdown_studio") => {
                        self.state.active_dock = ActiveDock::Markdown;
                        self.state.code_chat.open = false;
                        self.state.markdown_studio.workspace_files = vec![
                            "README.md".into(),
                            "AGENTS.md".into(),
                            "docs/PLAN_SUBSTEPS.md".into(),
                            "office/README.md".into(),
                            "prompts/single_agent.md".into(),
                        ];
                        let demo_md = "# QuickAgent 桌面端架构笔记\n\n本窗口内置 **Markdown 工作台**，支持三态视图切换、大纲导航与 GFM 表格实时渲染。\n\n## 核心模块\n\n| 模块 | 运行方式 | 状态 |\n| --- | --- | --- |\n| 数据库工作台 | 本窗口内置 | 已上线 |\n| Markdown 工作台 | 本窗口内置 | 已上线 |\n| Word / Excel / PDF / PPT | 本窗口重设计中 | 推进中 |\n\n## 待办清单\n\n- [x] Office 创作台升级为 3×2 卡片网格并去除 Web 入口\n- [x] Markdown 工作台收进本窗口\n- [ ] 重设计 Word / Excel / PDF / PPT 本窗口工作台\n\n```rust\npub fn hello_office() -> &'static str {\n    \"Pure Paper · In-Window First\"\n}\n```\n".to_owned();
                        self.state
                            .markdown_studio
                            .load_document(Some("docs/ARCHITECTURE_NOTES.md".into()), demo_md);
                    }
                    Some("db_studio_empty") => {
                        self.state.active_dock = ActiveDock::Database;
                        self.state.code_chat.open = false;
                        let db = &mut self.state.db;
                        *db = DbStudioState::default();
                        db.connections = vec![
                            DbConnection {
                                id: "demo-prod-long".into(),
                                name: "report_backend-prod-report-system".into(),
                                driver: "mysql".into(),
                                env: "prod".into(),
                                read_only: true,
                                database: "report_system".into(),
                            },
                            DbConnection {
                                id: "demo-dev-long".into(),
                                name: "report_backend-dev-report_system".into(),
                                driver: "mysql".into(),
                                env: "dev".into(),
                                read_only: true,
                                database: "report_system".into(),
                            },
                        ];
                        db.target = Some(DbTarget::Saved("demo-prod-long".into()));
                        db.selected_schema = "report_system".into();
                        db.schemas = vec!["report_system".into(), "information_schema".into()];
                        db.tables = [
                            "cmdb_server",
                            "cmdb_service",
                            "cmdb_service_access_url",
                            "cmdb_service_dependency",
                            "sj_retry_dead_letter",
                            "sj_retry_scene_config",
                            "sj_notify_recipient",
                        ]
                        .map(str::to_owned)
                        .into();
                    }
                    Some("db_studio" | "db_studio_context") => {
                        self.state.active_dock = ActiveDock::Database;
                        let context_preset = shot_state.as_deref() == Some("db_studio_context");
                        self.state.code_chat.open = context_preset;
                        if context_preset {
                            self.state.right_panel_width = 320.0;
                        }
                        let db = &mut self.state.db;
                        *db = DbStudioState::default();
                        db.connections = vec![
                            DbConnection {
                                id: "demo-prod".into(), name: "报表生产库".into(), driver: "postgres".into(),
                                env: "prod".into(), read_only: false, database: "report_system".into(),
                            },
                            DbConnection {
                                id: "demo-archive".into(), name: "归档数据库".into(), driver: "sqlite".into(),
                                env: "dev".into(), read_only: true, database: String::new(),
                            },
                        ];
                        db.target = Some(DbTarget::Saved("demo-prod".into()));
                        db.selected_schema = "report_system".into();
                        db.schemas = vec!["report_system".into(), "archive".into()];
                        db.tables = ["sys_config", "sys_user", "audit_log"].map(str::to_owned).into();
                        let columns: Vec<DbColumn> = serde_json::from_value(json!([
                            {"name":"config_id","type":"bigint","primary_key":true},
                            {"name":"config_name","type":"varchar"},
                            {"name":"config_value","type":"text","nullable":true},
                            {"name":"remark","type":"jsonb","nullable":true}
                        ])).unwrap();
                        let structure = DbStructure {
                            columns: columns.clone(),
                            ddl: Some(concat!(
                                "CREATE TABLE report_system.sys_config (\n",
                                "    config_id bigint PRIMARY KEY,\n    config_name varchar NOT NULL,\n",
                                "    config_value text,\n    remark jsonb\n);"
                            ).into()),
                            indexes: vec![json!({"name":"sys_config_pkey","columns":["config_id"],"unique":true})],
                        };
                        let table_name = if context_preset { "cmdb_server" } else { "sys_config" };
                        if context_preset {
                            db.tables.insert(0, table_name.into());
                        }
                        let table = db.open(DbTabKind::Table, table_name.into(), db.selected_schema.clone(), table_name.into());
                        db.open(DbTabKind::Sql, "SQL 查询".into(), String::new(), String::new());
                        db.tab_mut().unwrap().sql = text_editor::Content::with_text(
                            "SELECT config_name, config_value\nFROM report_system.sys_config\nORDER BY config_id;",
                        );
                        db.open(DbTabKind::Structure, format!("{table_name} · 结构"), db.selected_schema.clone(), table_name.into());
                        db.tab_mut().unwrap().structure = Some(structure.clone());
                        db.active_tab = Some(table);
                        let tab = db.tab_mut().unwrap();
                        tab.structure = Some(structure);
                        let mut rows = vec![
                            vec![json!(1), json!("主框架页-默认皮肤样式名称"), json!("清爽绿 — 默认主题配置"),
                                json!({"theme":"green","description":"中文与 JSON 示例"})],
                            vec![json!(2), json!("登录标题"), json!("QuickAgent"), json!({"locale":"zh-CN","active":true})],
                            vec![json!(3), json!("归档策略"), serde_json::Value::Null, json!({"retention_days":90})],
                            vec![json!(4), json!("通知文字"), json!("第一行：例行检查\n第二行：完成后发送通知"), serde_json::Value::Null],
                        ];
                        for n in 5..=16 {
                            rows.push(vec![json!(n), json!(format!("配置项 {n}")), json!("默认值"), serde_json::Value::Null]);
                        }
                        let total = Some(rows.len());
                        tab.grid.load(DbApiPage { columns, rows, next_offset: None, total }, None);
                        tab.grid.read_only_reason = None;
                        tab.grid.selection = Some(DbSelection::Cell(0, 3));
                    }
                    Some("plugins") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Plugins)));
                    }
                    Some("daily_report") => {
                        tasks_out.push(self.update(Message::SelectDock(ActiveDock::Plugins)));
                        self.state.active_plugin_page = Some("daily-report".into());
                    }
                    Some("daily_report_picker") | Some("daily_report_guide") => {
                        let is_guide = shot_state.as_deref() == Some("daily_report_guide");
                        self.state.active_dock = ActiveDock::Plugins;
                        self.state.active_plugin_page = Some("daily-report".into());
                        self.state.daily.tab = Some(if is_guide {
                            DailyReportTab::Guide
                        } else {
                            DailyReportTab::Compose
                        });
                        self.state.daily.project_picker_open = !is_guide;
                        self.state.daily.calendar_month = "2026-11".into();
                        self.state.daily.draft_date = "2026-11-30".into();
                        self.state.daily.draft_project = "QuickAgent 桌面端重构".into();
                        self.state.daily.project_filter = "Quick".into();
                        let work_txt = "1. 具体任务或功能：日报插件页面纯纸美学重绘与可搜索项目选择器\n2. 今日完成工作：完成顶栏统一、两栏表单+月历布局、可搜索项目下拉及写作规范实时预览\n3. 进度：100%";
                        self.state.daily.draft_work = work_txt.into();
                        self.state.daily.work_editor = text_editor::Content::with_text(work_txt);
                        let guide_txt = "# 日报写作规范\n\n- 按项目分段，每段写清 **任务 / 今日完成 / 进度%**\n- 仅记录已核实的提交与改动文件\n\n> 如当日整天请假（>= 8h），可直接跳过项目内容提交。";
                        self.state.daily.guide_text = guide_txt.into();
                        self.state.daily.guide_editor = text_editor::Content::with_text(guide_txt);
                        self.state.daily.snapshot = Some(DailyReportSnapshot {
                            logged_in: true,
                            nick_name: "研发工程师".into(),
                            base_url: "https://oa.internal.example".into(),
                            draft_date: "2026-11-30".into(),
                            draft_project: "QuickAgent 桌面端重构".into(),
                            draft_work: work_txt.into(),
                            sessions_count: 6,
                            files_count: 14,
                            commits_count: 3,
                            projects_catalog: vec![
                                DailyReportProjectOption { id: Some(101), name: "QuickAgent 桌面端重构".into() },
                                DailyReportProjectOption { id: Some(102), name: "QuickAgent 知识图谱蓝图".into() },
                                DailyReportProjectOption { id: Some(108), name: "QuickOffice 文档编辑引擎".into() },
                                DailyReportProjectOption { id: Some(215), name: "RAG 检索与评估平台".into() },
                            ],
                            reports: vec![
                                DailyReportHistoryRow {
                                    id: "r1".into(),
                                    report_date: "2026-11-27".into(),
                                    projects: vec![(Some(101), "QuickAgent 桌面端重构".into(), "完成侧边栏字重统一与滚动状态修复".into())],
                                    summary: "完成侧边栏字重统一与滚动状态修复".into(),
                                    ..Default::default()
                                },
                                DailyReportHistoryRow {
                                    id: "r2".into(),
                                    report_date: "2026-11-26".into(),
                                    projects: vec![(Some(102), "QuickAgent 知识图谱蓝图".into(), "补齐蓝图空态与实体检查抽屉".into())],
                                    summary: "补齐蓝图空态与实体检查抽屉".into(),
                                    ..Default::default()
                                },
                                DailyReportHistoryRow {
                                    id: "r3".into(),
                                    report_date: "2026-11-24".into(),
                                    projects: vec![(Some(108), "QuickOffice 文档编辑引擎".into(), "核对 WASM 预览与最近文件列表".into())],
                                    summary: "核对 WASM 预览与最近文件列表".into(),
                                    ..Default::default()
                                },
                            ],
                            guide_content: guide_txt.into(),
                            guide_path: "~/.codex-workspace/plugins/daily-report/guide.md".into(),
                            ..Default::default()
                        });
                    }
                    Some("collapsed") => {
                        self.state.sidebar_collapsed = true;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
                    _ => {
                        if self.state.active_task_id.is_none() {
                            if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                                let id = first.task_id.clone();
                                tasks_out.push(self.update(Message::SelectTask(id)));
                            }
                        }
                    }
                }
    }
}

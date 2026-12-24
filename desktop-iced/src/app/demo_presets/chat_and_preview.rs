//! Chat, flow, composer, and right-panel headless screenshot presets.

#[allow(unused_imports)]
use crate::QuickAgentApp;
#[allow(unused_imports)]
use crate::{tool_format, views};
#[allow(unused_imports)]
use crate::kernel::*;
#[allow(unused_imports)]
use crate::state::*;
#[allow(unused_imports)]
use crate::theme::PaperTone;
#[allow(unused_imports)]
use iced::widget::{operation, scrollable, text_editor};
use iced::Task;
#[allow(unused_imports)]
use serde_json::json;
#[allow(unused_imports)]
use std::path::Path;

impl QuickAgentApp {
    pub(super) fn try_apply_chat_and_preview_preset(
        &mut self,
        shot_state: Option<&str>,
        tasks_out: &mut Vec<Task<Message>>,
    ) -> bool {
        match shot_state {
                    Some("event_tree") => {
                        self.state.active_modal = Some(ModalKind::EventTree);
                        self.state.event_tree.task = "demo-session".into();
                        self.state.event_tree.page = json!({"snapshot_seq":602,
                            "node":{"kind":"session","events":603,"usage":{"cost_usd":6.73,"input_tokens":120300}},
                            "retired_usage":{"cost_usd":1.25},"entries":[
                                {"kind":"turn","label":1,"status":"completed","elapsed_ms":1289000,"events":590,"usage":{"cost_usd":6.27,"input_tokens":110000}},
                                {"kind":"turn","label":2,"status":"completed","elapsed_ms":76000,"events":13,"usage":{"cost_usd":0.46,"input_tokens":10300}}
                            ]});
                    }
                    Some("flow_blueprint_sky") => {
                        self.try_apply_chat_and_preview_preset(Some("flow_blueprint"), tasks_out);
                        self.state.weather.scene = crate::weather::Scene::Clear;
                        self.state.weather.ui.preview_minute = Some(720);
                    }
                    Some("chat_weather_blocks") => {
                        const TASK: &str = "demo-weather-blocks";
                        let workspace = self.state.active_workspace();
                        let task = serde_json::from_value(json!({
                            "task_id": TASK, "status": "completed", "title": "天气纸面排版验收", "workspace": workspace,
                        })).expect("weather blocks mock task");
                        self.state.tasks.push(task);
                        let body = "### 六、绘画经验现在可以按照形体比例复用\n\n现在的检索键：\n\n```text\n画风 → 对象 → 视角 → 比例特征 → 问题 → 绘画策略\n```\n\n例如以后遇到一只细长眼睛，可以这样检索：\n\n```javascript\ndesign.recall_strategies({\n  subject: \"eye\",\n  view: \"three_quarter\",\n  proportions: { eyeOpening: 0.28, irisOverEye: 0.36 },\n  include_evidence: true\n})\n```\n\n| 能力 | 实现情况 |\n| --- | --- |\n| 虚拟数位笔与逐点压感 | ✅ 已实现 |\n| 自主阶段验收与局部返工 | ✅ `Skill` 与蓝图已实现 |\n| 自动识别人脸解剖关键点 | 尚未实现，依赖视觉观察 |";
                        let events: Vec<AgentEventItem> = [
                            json!({"seq":1,"type":"turn/start","data":{"turn":1}}),
                            json!({"seq":2,"type":"user/message","data":{"text":"看看天气开启下的代码块和表格"}}),
                            json!({"seq":3,"type":"assistant/message","data":{"text":body}}),
                        ].into_iter().map(|event| serde_json::from_value(event).expect("weather blocks mock event")).collect();
                        self.state.active_task_id = Some(TASK.into());
                        self.state.hero_mode = false;
                        self.state.right_open = false;
                        self.state.weather.scene = crate::weather::Scene::Clear;
                        self.state.weather.ui.preview_minute = Some(720);
                        self.state.apply_chat_events(events);
                    }
                    Some(name @ ("sky_dawn" | "sky_day" | "sky_dusk" | "sky_night")) => {
                        self.try_apply_chat_and_preview_preset(Some("shared_chat_main"), tasks_out);
                        let weather = &mut self.state.weather;
                        weather.scene = crate::weather::Scene::Clear;
                        weather.ui.preview_minute = Some(match name {
                            "sky_dawn" => 360,
                            "sky_day" => 720,
                            "sky_dusk" => 1080,
                            _ => 1320,
                        });
                    }
                    Some(name @ ("rain_glass" | "rain_drying")) => {
                        self.state.hero_mode = true;
                        self.state.active_task_id = None;
                        let drying = name == "rain_drying";
                        self.state.weather.scene = if drying {
                            crate::weather::Scene::Clear
                        } else {
                            crate::weather::Scene::Rain
                        };
                        self.state.weather.ui.glass = crate::weather::WetGlass {
                            seconds: 1.2,
                            moisture: if drying { 0.22 } else { 1.0 },
                        };
                    }
                    Some("weather") => {
                        self.state.weather = crate::weather::Weather::sample();
                        self.state.active_modal = Some(ModalKind::Weather);
                    }
                    Some("hero") => {
                        self.state.hero_mode = true;
                        self.state.active_task_id = None;
                    }
                    Some(preset @ ("winter_snow" | "winter_snow_grow_early" | "winter_snow_grow_mid")) => {
                        self.state.hero_mode = false;
                        self.state.active_task_id = Some("demo-snow".into());
                        self.state.tasks = vec![TaskItem {
                            task_id: "demo-snow".into(),
                            prompt: "话说这个动态下雪效果如何实现的，iced 能实现出来么？".into(),
                            model: "gpt-6.2-sol".into(),
                            provider_name: Some("subapi".into()),
                            reasoning_effort: Some("high".into()),
                            status: "completed".into(),
                            workspace: Some("codex-workspace-mcp".into()),
                            created_at: 1_797_230_900,
                            updated_at: 1_797_230_960,
                            ..TaskItem::default()
                        }];
                        self.state.apply_chat_events(vec![
                            AgentEventItem {
                                seq: 1,
                                time: 1_797_230_900,
                                event_type: "user/message".into(),
                                data: json!({
                                    "turn": 1,
                                    "text": "话说这个动态下雪效果如何实现的，iced 能实现出来么？"
                                }),
                            },
                            AgentEventItem {
                                seq: 2,
                                time: 1_797_230_945,
                                event_type: "assistant/message".into(),
                                data: json!({
                                    "turn": 1,
                                    "message": {
                                        "role": "assistant",
                                        "content": "完全可以实现！整套冬季飘雪由三层轻量矢量画布构成：\n\n1. **三层景深飘雪粒子**：84 颗冰蓝半透明雪花叠加微风正弦摆动，100% 鼠标事件穿透。\n2. **输入框顶部动态积雪**：96 桶一维高度场实时承接落雪并做沙堆平滑，贴合圆角自然起伏。\n3. **四角窗花冰霜结晶**：程序化分形霜枝写入 `canvas::Cache` 零每帧重绘开销，右上角可随时一键隐藏。"
                                    }
                                }),
                            },
                            AgentEventItem {
                                seq: 3,
                                time: 1_797_230_950,
                                event_type: "turn/end".into(),
                                data: json!({ "turn": 1, "reason": "completed" }),
                            },
                        ]);
                        self.state.cached_context = Some(ContextUsageSummary {
                            used: 184_000,
                            budget: 1_050_000,
                            percent: 18,
                            cache_hit_rate: Some(92),
                            cost_usd: 1.24,
                            ..ContextUsageSummary::default()
                        });
                        self.state.snow.set_enabled(true);
                        self.state.snow.prewarm(240);
                        match preset {
                            "winter_snow_grow_early" => {
                                self.state.snow.set_frost_growth_snapshot(0.32, true);
                            }
                            "winter_snow_grow_mid" => {
                                self.state.snow.set_frost_growth_snapshot(0.60, true);
                            }
                            _ => {}
                        }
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
                            "desktop-iced/assets/icons/icon.png".into(),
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
                        if self.state.tasks.is_empty() {
                            let ws1 = "D:/enterpriseProject/codex-workspace-mcp".to_string();
                            let ws2 = "D:/enterpriseProject/rag-go".to_string();
                            self.state.projects = vec![
                                ProjectItem { path: ws1.clone(), title: "codex-workspace-mcp".into() },
                                ProjectItem { path: ws2.clone(), title: "rag-go".into() },
                            ];
                            self.state.selected_workspace = Some(ws1.clone());
                            self.state.tasks = vec![
                                TaskItem {
                                    task_id: "demo-pin-1".into(),
                                    prompt: "Code Agent Editor Design".into(),
                                    title: Some("Code Agent Editor Design".into()),
                                    model: "gpt-5.4".into(),
                                    status: "completed".into(),
                                    workspace: Some(ws1.clone()),
                                    kind: Some("code".into()),
                                    created_at: 1_760_000_000,
                                    updated_at: 1_760_000_900,
                                    ..TaskItem::default()
                                },
                                TaskItem {
                                    task_id: "demo-pin-2".into(),
                                    prompt: "UI 表格与排版优化设计".into(),
                                    title: Some("UI 表格与排版优化设计".into()),
                                    model: "gpt-5.4".into(),
                                    status: "completed".into(),
                                    workspace: Some(ws1),
                                    kind: Some("code".into()),
                                    created_at: 1_760_000_000,
                                    updated_at: 1_760_000_500,
                                    ..TaskItem::default()
                                },
                                TaskItem {
                                    task_id: "demo-pin-3".into(),
                                    prompt: "检查远程最新提交".into(),
                                    title: Some("检查远程最新提交".into()),
                                    model: "gpt-5.4".into(),
                                    status: "completed".into(),
                                    workspace: Some(ws2),
                                    kind: Some("code".into()),
                                    created_at: 1_760_000_000,
                                    updated_at: 1_760_000_300,
                                    ..TaskItem::default()
                                },
                            ];
                        }
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            self.state.hero_mode = false;
                            self.state.active_task_id = Some(id.clone());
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
                            .filter(|t| !t.archived && !t.task_id.starts_with("demo-plan-"))
                            .find(|t| t.prompt.contains("391c419"))
                            .or_else(|| {
                                self.state
                                    .tasks
                                    .iter()
                                    .find(|t| !t.archived && !t.task_id.starts_with("demo-plan-"))
                            })
                        {
                            let id = target.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        } else {
                            const TASK: &str = "demo-plan-open";
                            self.state.hero_mode = false;
                            self.state.active_dock = ActiveDock::Home;
                            self.state.active_task_id = Some(TASK.into());
                            self.state.tasks = vec![TaskItem {
                                task_id: TASK.into(),
                                prompt: "重设计桌面端任务计划面板并验证浅色与深色模式".into(),
                                status: "running".into(),
                                workspace: Some("d:/enterpriseProject/codex-workspace-mcp".into()),
                                ..Default::default()
                            }];
                            let event = |seq, time, event_type: &str, data| AgentEventItem {
                                seq, time, event_type: event_type.into(), data,
                            };
                            self.state.apply_chat_events(vec![
                                event(1, 1_000, "user/message", json!({"turn":1,"text":"任务面板这重设计一下"})),
                                event(2, 12_000, "assistant/message", json!({"turn":1,"text":"我已定位到 `desktop-iced` 中的任务计划面板渲染实现，正在按 Pure-Paper 卡片层级重构头部进度环、分段进度条与步骤时间轴。"})),
                                event(3, 84_000, "plan/updated", json!({"steps":[
                                    {"id":"locate","title":"定位任务计划面板渲染与调用入口","status":"done","note":"已核对 plan_and_media.rs、conversation.rs 与 transcript.rs。"},
                                    {"id":"design","title":"重构纯纸卡片头部、进度轨与步骤层级","status":"in_progress","note":"统一各状态左侧节点对齐并区分进行中/受阻/完成语义。","substeps":[
                                        {"id":"d1","title":"构建 24px 进度环与全宽分段进度条","status":"done"},
                                        {"id":"d2","title":"调整活跃步骤高亮卡与子步骤细线轨道","status":"in_progress","note":"兼容浅色纯白、暖棉纸与深色松墨三套主题"},
                                        {"id":"d3","title":"补齐窄屏侧边栏截断与溢出保护","status":"pending"}
                                    ]},
                                    {"id":"verify","title":"编译并通过无窗口 GPU 截图验收","status":"pending","note":"覆盖 1.0x 与 1.25x DPI、展开与折叠状态。"}
                                ]})),
                            ]);
                        }
                        self.state.plan_expanded = Some(true);
                    }
                    Some("plan_chat") => {
                        if let Some(target) = self
                            .state
                            .tasks
                            .iter()
                            .filter(|t| !t.archived && !t.task_id.starts_with("demo-plan-"))
                            .find(|t| t.prompt.contains("391c419"))
                            .or_else(|| {
                                self.state
                                    .tasks
                                    .iter()
                                    .find(|t| !t.archived && !t.task_id.starts_with("demo-plan-"))
                            })
                        {
                            let id = target.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        } else {
                            const TASK: &str = "demo-plan-done";
                            self.state.hero_mode = false;
                            self.state.active_dock = ActiveDock::Home;
                            self.state.active_task_id = Some(TASK.into());
                            self.state.tasks = vec![TaskItem {
                                task_id: TASK.into(),
                                prompt: "这个图标在 agent 中应该换种方式渲染".into(),
                                status: "completed".into(),
                                workspace: Some("d:/enterpriseProject/codex-workspace-mcp".into()),
                                ..Default::default()
                            }];
                            let event = |seq, time, event_type: &str, data| AgentEventItem {
                                seq, time, event_type: event_type.into(), data,
                            };
                            self.state.apply_chat_events(vec![
                                event(1, 1_000, "user/message", json!({"turn":1,"text":"这个图标在 agent 中应该换种方式渲染"})),
                                event(2, 150_000, "assistant/message", json!({"turn":1,"text":"已完成无底色前景图标方案并在浅色 1.0x / 深色 1.25x 下通过无窗口渲染验收。\n\n### 验证结果\n- `cargo build --offline --manifest-path desktop-iced/Cargo.toml` — 成功\n- Iced `wgpu` 无窗口截图 — 图标清晰、无底色"})),
                                event(3, 170_000, "plan/updated", json!({"steps":[
                                    {"id":"s1","title":"定位 Iced 前端欢迎页图标渲染代码","status":"done","note":"定位到 Iced 首页 Hero 用 design SVG（绿色圆角底+白色 Q），在 chat/mod.rs 直接渲染。"},
                                    {"id":"s2","title":"设计无背景且使用前景色的图标方案并实现","status":"done","note":"新增透明 SVG 与 Iced 渲染函数，Hero 使用调色板 ink_1 前景色，侧边栏原品牌图标保持不变。"},
                                    {"id":"s3","title":"构建并截图展示图标效果","status":"done","note":"使用 Iced --headless-repl + wgpu 在浅色 1.0x、深色 1.25x 渲染并审图通过，截图已保存。"}
                                ]})),
                            ]);
                            self.state.cached_changes = vec![TurnChangeSummary {
                                turn: 1,
                                files: vec![
                                    FileChangeEntry { path: "design/quickagent-q-leaf/agent-foreground.svg".into(), added: 5, deleted: 0, reverted: false },
                                    FileChangeEntry { path: "desktop-iced/src/views/chat/plan_and_media.rs".into(), added: 184, deleted: 92, reverted: false },
                                    FileChangeEntry { path: "desktop-iced/src/views/chat/conversation.rs".into(), added: 1, deleted: 1, reverted: false },
                                ],
                                undo_available: true,
                            }];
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
                        let math_reply = [math_reply, r"

分块矩阵与消元：

\[
\begin{bmatrix}
H_{ee}&H_{ei}\\
H_{ie}&H_{ii}
\end{bmatrix}
\begin{bmatrix}
X_e\\
X_i
\end{bmatrix}
=
\begin{bmatrix}
b_e\\
b_i
\end{bmatrix}
\]

\[
X_i=
H_{ii}^{-1}(b_i-H_{ie}X_e)
\]

\[
\boxed{
H_K=
H_{ee}-H_{ei}H_{ii}^{-1}H_{ie}
}
\]"].concat();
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
                    Some(name @ ("right_changes" | "right_large_diff")) => {
                        self.try_apply_chat_and_preview_preset(Some("right_preview_editor"), tasks_out);
                        let id = "demo-file-changes";
                        self.state.active_task_id = Some(id.into());
                        self.state.tasks = vec![serde_json::from_value(json!({
                            "task_id": id, "status": "completed", "kind": "code", "title": "文件更改预览"
                        })).unwrap()];
                        self.state.right_panel_width = 580.0;
                        self.state.right_open = true;
                        self.state.active_preview_idx = 0;
                        self.state.open_preview_tabs.truncate(1);
                        let tab = &mut self.state.open_preview_tabs[0];
                        let path = tab.path.clone();
                        let (old, new) = if name == "right_large_diff" {
                            let old: Vec<_> = (1..=7200).map(|i| format!("// original line {i}")).collect();
                            let mut new = old.clone();
                            new.splice(7197..7197, (1..=4).map(|i| format!("// bottom insertion {i}")));
                            new.splice(3..3, (1..=3).map(|i| format!("// top insertion {i}")));
                            (old.join("\n"), new.join("\n"))
                        } else {
                            let new = tab.code.text();
                            let old = new.replace("19.0", "17.0").replace("active_preview_idx = idx", "active_preview_idx = 0");
                            (old, new)
                        };
                        tab.code = qa_editor_core::CodeDocument::new(&tab.path, &new);
                        let doc = tab.doc.as_mut().unwrap();
                        doc.bytes = new.len();
                        doc.text = new;
                        let mut diff = PreviewDiff::pending(1);
                        diff.visible = name == "right_large_diff";
                        diff.result = Some(Ok(std::sync::Arc::new(compute_diff_render_lines(&old, &doc.text))));
                        tab.diff = Some(diff);
                        let mut files = vec![json!({"path":path, "added":2, "deleted":2})];
                        if name == "right_changes" {
                            files.extend((2..=17).map(|i| json!({
                                "path":format!("desktop-iced/src/views/component_{i:02}.rs"), "added":i, "deleted":1
                            })));
                        } else {
                            files[0] = json!({"path":path, "added":7, "deleted":0});
                        }
                        self.state.apply_chat_events(vec![
                            AgentEventItem { seq:1, time:0, event_type:"user/message".into(), data:json!({"turn":1,"text":"整理文件预览和变更列表。"}) },
                            AgentEventItem { seq:2, time:0, event_type:"assistant/message".into(), data:json!({"turn":1,"message":{"content":"已更新文件预览。点击文件名可以查看本轮更改。"}}) },
                            AgentEventItem { seq:3, time:0, event_type:"workspace/changes".into(), data:json!({"turn":1,"files":files,"undo_available":true}) },
                        ]);
                    }
                    Some("right_preview") => {
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.hero_mode = false;
                        self.state.right_open = true;
                        self.state.right_panel_width = 430.0;
                        self.state.inspector_tab = InspectorTab::Preview;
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
                        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/icon.png");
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
                        let image = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/icon.png");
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
                        let markdown = "## Markdown 图片预览\n\n![聊天图片预览](desktop-iced/assets/icons/icon.png)\n\n![找不到文件](desktop/icons/not-found.png)\n\n\
                            - [应用图标 PNG](desktop-iced/assets/icons/icon.png)\n\
                            - [Windows 图标 ICO](desktop-iced/assets/icons/icon.ico)";
                        self.state.apply_chat_events(vec![
                            AgentEventItem { seq:1,time:0,event_type:"user/message".into(),data:json!({"turn":1,"text":"展示 Markdown 图片。"}) },
                            AgentEventItem { seq:2,time:0,event_type:"assistant/message".into(),data:json!({"turn":1,"message":{"content":markdown}}) },
                        ]);
                        if in_panel {
                            self.state.right_panel_width = 430.0;
                            self.state.inspector_tab = InspectorTab::Preview;
                            let path = "docs/demo-image.md".to_owned();
                            let text = "## 文档相对路径\n\n<img alt='文档图片预览' width='180' src='../desktop-iced/assets/icons/icon.png'>".to_owned();
                            self.state.open_preview_tabs = vec![OpenPreviewTab {
                                id: iced::widget::Id::unique(),
                                diff: None,
                                path: path.clone(),
                                doc: Some(WorkspaceDoc {
                                    path: path.clone(), version: "v1".into(), bytes: text.len(), line_ending: "lf".into(),
                                    truncated: false, binary: false, editable: true, text: text.clone(),
                                }),
                                highlight_lines: None,
                                is_image: false, is_svg: false, image_path: None, markdown_source: false,
                                code: qa_editor_core::CodeDocument::new(&path, &text),
                                is_preview: false, disk_fingerprint: None, disk_conflict: None,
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
                            json!({"seq":1,"time":1000,"type":"turn/start","data":{"turn":1}}),
                            json!({"seq":2,"time":1500,"type":"user/message","data":{"text":"请检查桌面聊天的代码和测试。"}}),
                            json!({"seq":3,"time":5000,"type":"tool/call","data":{"name":"io.read","callId":"read","input":{"path":"desktop-iced/src/views/chat/mod.rs"}}}),
                            json!({"seq":4,"time":8000,"type":"tool/result","data":{"callId":"read","output":"已读取聊天组件"}}),
                            json!({"seq":5,"time":165000,"type":"assistant/message","data":{"text":"## 聊天组件检查完成\n\n工具和计划使用同一套显示方式。"}}),
                            json!({"seq":6,"time":168000,"type":"workspace/changes","data":{"turn":1,"files":[{"path":"desktop-iced/src/views/chat/mod.rs","added":4,"removed":2}]}}),
                            json!({"seq":7,"time":170000,"type":"plan/updated","data":{"steps":[{"id":"review","title":"核对聊天组件","status":"done"}]}}),
                            json!({"seq":8,"time":170000,"type":"turn/end","data":{"turn":1,"reason":{"kind":"completed"}}}),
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
                        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/icon.png");
                        self.state.visual_cache_paths.insert(format!("{TASK}/preview.png"), path);
                        tasks_out.push(operation::snap_to(views::chat::chat_scroll_id(), scrollable::RelativeOffset::START));
                    }
                    Some("tool_json_and_table") => {
                        self.state.hero_mode = false;
                        self.state.active_dock = ActiveDock::Home;
                        self.state.active_task_id = Some("demo-g09".into());
                        self.state.right_open = false;
                        let icon_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("assets/icons/icon.png");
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
                    Some(
                        "right_preview_tabs"
                        | "right_preview_image"
                        | "right_preview_editor"
                        | "right_workspace_tree"
                        | "editor_ide_overview"
                        | "cursor_editor_lsp"
                        | "cursor_editor_menu",
                    ) => {
                        let show_image = shot_state.as_deref() == Some("right_preview_image");
                        let show_tree_right = shot_state.as_deref() == Some("right_workspace_tree");
                        let show_menu = shot_state.as_deref() == Some("cursor_editor_menu");
                        let show_lsp = shot_state.as_deref() == Some("cursor_editor_lsp") || show_menu;
                        let show_ide = shot_state.as_deref() == Some("editor_ide_overview") || show_lsp;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                        self.state.hero_mode = false;
                        self.state.right_open = true;
                        self.state.editor_overview = show_ide;
                        self.state.right_panel_width = if show_ide { 380.0 } else { 430.0 };
                        self.state.inspector_tab = InspectorTab::Preview;
                        let sample_rs = [
                            "//! Workspace editor with per-file change review",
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
                            .join("assets/icons/icon.png");
                        let sample_code = qa_editor_core::CodeDocument::new(
                            "desktop-iced/src/views/right_panel.rs",
                            &sample_rs,
                        );
                        let md_text = "# QuickAgent Desktop Parity\n\n- **G07**: Multi-tab file preview & `#L` jump\n".to_string();
                        let md_code = qa_editor_core::CodeDocument::new(
                            "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md",
                            &md_text,
                        );
                        self.state.open_preview_tabs = vec![
                            OpenPreviewTab {
                                id: iced::widget::Id::unique(),
                                diff: None,
                                path: "desktop-iced/src/views/right_panel.rs".into(),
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
                                code: sample_code,
                                is_preview: false,
                                disk_fingerprint: None,
                                disk_conflict: None,
                                dirty: false,
                                saving: false,
                                loading: false,
                                error: None,
                            },
                            OpenPreviewTab {
                                id: iced::widget::Id::unique(),
                                diff: None,
                                path: "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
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
                                code: md_code,
                                is_preview: false,
                                disk_fingerprint: None,
                                disk_conflict: None,
                                dirty: false,
                                saving: false,
                                loading: false,
                                error: None,
                            },
                            OpenPreviewTab {
                                id: iced::widget::Id::unique(),
                                diff: None,
                                path: "desktop-iced/assets/icons/icon.png".into(),
                                doc: None,
                                highlight_lines: None,
                                is_image: true,
                                is_svg: false,
                                image_path: icon_path.is_file().then_some(icon_path),
                                markdown_source: false,
                                code: qa_editor_core::CodeDocument::default(),
                                is_preview: false,
                                disk_fingerprint: None,
                                disk_conflict: None,
                                dirty: false,
                                saving: false,
                                loading: false,
                                error: None,
                            },
                        ];
                        self.state.active_preview_idx = if show_image { 2 } else { 0 };
                        let ws_demo = self.state.active_workspace();
                        self.state.workspace_files_root = Some(ws_demo.clone());
                        self.state.workspace_files = vec![
                            "desktop-iced/src/views/right_panel.rs".into(),
                            "frontend/src/App.tsx".into(),
                            "scripts/check.py".into(),
                            "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md".into(),
                            "desktop-iced/assets/icons/icon.png".into(),
                            "docs/architecture.pdf".into(),
                            "docs/quarterly-report.docx".into(),
                            "benchmarks/latency.xlsx".into(),
                            "docs/release-deck.pptx".into(),
                        ];
                        // Populate realistic multi-level lazy directory tree for explorer demos
                        self.state.editor.reset_for_workspace(ws_demo);
                        self.state.editor.right_show_explorer = show_tree_right;
                        let mk = |name: &str, rel: &str, is_dir: bool| WorkspaceDirEntry {
                            name: name.into(),
                            rel_path: rel.into(),
                            is_dir,
                            size: if is_dir { 0 } else { 2048 },
                            git_ignored: false,
                        };
                        self.state.editor.dir_children.insert(
                            String::new(),
                            vec![
                                mk("desktop-iced", "desktop-iced", true),
                                mk("docs", "docs", true),
                                mk("office", "office", true),
                                mk("src", "src", true),
                                mk("Cargo.toml", "Cargo.toml", false),
                                mk("README.md", "README.md", false),
                            ],
                        );
                        self.state.editor.dir_children.insert(
                            "desktop-iced".into(),
                            vec![
                                mk("assets", "desktop-iced/assets", true),
                                mk("src", "desktop-iced/src", true),
                                mk("Cargo.toml", "desktop-iced/Cargo.toml", false),
                            ],
                        );
                        self.state.editor.dir_children.insert(
                            "desktop-iced/src".into(),
                            vec![
                                mk("app", "desktop-iced/src/app", true),
                                mk("kernel", "desktop-iced/src/kernel", true),
                                mk("state", "desktop-iced/src/state", true),
                                mk("views", "desktop-iced/src/views", true),
                                mk("main.rs", "desktop-iced/src/main.rs", false),
                            ],
                        );
                        self.state.editor.dir_children.insert(
                            "desktop-iced/src/views".into(),
                            vec![
                                mk("editor", "desktop-iced/src/views/editor", true),
                                mk("office", "desktop-iced/src/views/office", true),
                                mk("right_panel", "desktop-iced/src/views/right_panel", true),
                                mk("right_panel.rs", "desktop-iced/src/views/right_panel.rs", false),
                            ],
                        );
                        self.state.editor.dir_children.insert(
                            "desktop-iced/src/views/editor".into(),
                            vec![
                                mk("chrome.rs", "desktop-iced/src/views/editor/chrome.rs", false),
                                mk("explorer.rs", "desktop-iced/src/views/editor/explorer.rs", false),
                                mk("mod.rs", "desktop-iced/src/views/editor/mod.rs", false),
                            ],
                        );
                        self.state.editor.dir_children.insert(
                            "docs".into(),
                            vec![
                                mk("PLAN_DESKTOP_ICED_REACT_PARITY.md", "docs/PLAN_DESKTOP_ICED_REACT_PARITY.md", false),
                                mk("quarterly-report.docx", "docs/quarterly-report.docx", false),
                                mk("release-deck.pptx", "docs/release-deck.pptx", false),
                            ],
                        );
                        for dir in [
                            "",
                            "desktop-iced",
                            "desktop-iced/src",
                            "desktop-iced/src/views",
                            "desktop-iced/src/views/editor",
                            "docs",
                        ] {
                            self.state.editor.expanded_dirs.insert(dir.into());
                        }
                        self.state.editor.git_status.insert("desktop-iced".into(), 'm');
                        self.state.editor.git_status.insert("desktop-iced/src".into(), 'm');
                        self.state.editor.git_status.insert("desktop-iced/src/views".into(), 'm');
                        self.state.editor.git_status.insert("desktop-iced/src/views/editor".into(), 'm');
                        self.state.editor.git_status.insert("desktop-iced/src/views/editor/explorer.rs".into(), '?');
                        self.state.editor.git_status.insert("desktop-iced/src/views/editor/chrome.rs".into(), '?');
                        self.state.editor.git_status.insert("desktop-iced/src/views/right_panel.rs".into(), 'M');
                        self.state.editor.git_status.insert("desktop-iced/src/main.rs".into(), 'M');
                        if show_lsp {
                            self.state.editor.git_branch = Some("feat/vanilla-vscode".into());
                            self.state.editor.git_line_marks.insert(
                                "desktop-iced/src/views/right_panel.rs".into(),
                                vec![(7, 0), (14, 1), (15, 1), (19, 2)],
                            );
                            self.state.git.workspace = self.state.active_workspace();
                            self.state.git.snapshot = Some(GitSnapshot {
                                branch: "feat/vanilla-vscode".into(),
                                ahead: 2,
                                behind: 0,
                                branches: vec!["feat/vanilla-vscode".into(), "main".into()],
                                status: vec![
                                    GitStatusEntry {
                                        code: "M ".into(),
                                        path: "desktop-iced/src/views/right_panel.rs".into(),
                                        staged: true,
                                        unstaged: false,
                                    },
                                    GitStatusEntry {
                                        code: " M".into(),
                                        path: "desktop-iced/src/main.rs".into(),
                                        staged: false,
                                        unstaged: true,
                                    },
                                    GitStatusEntry {
                                        code: "??".into(),
                                        path: "desktop-iced/src/views/editor/scm_panel.rs".into(),
                                        staged: false,
                                        unstaged: true,
                                    },
                                ],
                                commits: Vec::new(),
                                stashes: Vec::new(),
                            });
                            self.state.editor.lsp_status.insert(
                                qa_lsp::LspServerKind::RustAnalyzer,
                                qa_lsp::LspServerStatus::Ready("rust-analyzer".into()),
                            );
                            self.state.editor.diagnostics.insert(
                                "desktop-iced/src/views/right_panel.rs".into(),
                                vec![
                                    qa_lsp::LspDiagnostic {
                                        path: "desktop-iced/src/views/right_panel.rs".into(),
                                        line: 14,
                                        col: 8,
                                        end_line: 14,
                                        end_col: 28,
                                        severity: qa_lsp::LspSeverity::Error,
                                        code: Some("E0308".into()),
                                        source: Some("rustc".into()),
                                        message: "mismatched types: expected `Option<ParsedFileLink>`, found `Result<_, _>`".into(),
                                    },
                                    qa_lsp::LspDiagnostic {
                                        path: "desktop-iced/src/views/right_panel.rs".into(),
                                        line: 27,
                                        col: 4,
                                        end_line: 27,
                                        end_col: 18,
                                        severity: qa_lsp::LspSeverity::Warning,
                                        code: Some("dead_code".into()),
                                        source: Some("rustc".into()),
                                        message: "function `format_line_badge` is never used".into(),
                                    },
                                ],
                            );
                            self.state.editor.hover_card = Some(qa_lsp::LspHover {
                                contents: "pub fn open_preview_target(app: &mut AppRuntime, href: &str) -> Option<ParsedFileLink>\n\nResolve local `#L15-L22` target and jump to the matching line.".into(),
                                line: 10,
                                col: 8,
                            });
                            self.state.editor.bottom_panel_open = true;
                            self.state.editor.bottom_tab = EditorBottomTab::Problems;
                            if show_menu {
                                self.state.image_menu_anchor = iced::Point::new(165.0, 445.0);
                                self.state.editor.tree_context_menu = Some(TreeContextMenuTarget {
                                    path: "desktop-iced/src/views/right_panel.rs".into(),
                                    is_dir: false,
                                });
                            }
                        } else if show_ide {
                            self.state.editor.find_open = true;
                            self.state.editor.find_query = "parse".into();
                            if let Some(code_snap) = self.state.open_preview_tabs.first().map(|t| t.code.clone()) {
                                self.state.editor.recompute_find_matches_for_doc(&code_snap);
                            }
                        }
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
            _ => return false,
        }
        true
    }
}
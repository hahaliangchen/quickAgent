//! Skill, Git, SSH, Office/DB Studio, plugin, and daily-report headless screenshot presets.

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
    pub(super) fn try_apply_workbenches_and_studios_preset(
        &mut self,
        shot_state: Option<&str>,
        tasks_out: &mut Vec<Task<Message>>,
    ) -> bool {
        match shot_state {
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
                    Some("ppt_studio" | "ppt_studio_rich" | "ppt_studio_menu") => {
                        let rich = matches!(
                            shot_state.as_deref(),
                            Some("ppt_studio_rich" | "ppt_studio_menu")
                        );
                        let show_menu = shot_state.as_deref() == Some("ppt_studio_menu");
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
                        let mut deck = PptDeck::demo();
                        if rich {
                            let mut s = PptSlide::from_layout(PptLayout::TitleBody, 1);
                            s.shapes[0].text = "QUICKAGENT OFFICE  ·  PARITY MATRIX".into();
                            s.shapes[1].text = "全内置 Office 四大工作台能力总览".into();
                            s.shapes.pop(); // replace default body with native table + arrow badge
                            s.shapes.push(PptShape::table_with_data(
                                "能力对比表",
                                vec![
                                    vec!["工作台".into(), "核心渲染与编辑".into(), "AI 实时操控".into()],
                                    vec!["Word".into(), "连续纸张 / 格式刷 / 插图".into(), "13 工具 + Ctrl+Z".into()],
                                    vec!["Excel".into(), "区域选区 / 冻结首行 / 公式".into(), "13 工具 + Ctrl+Z".into()],
                                    vec!["PDF".into(), "连续滚动 / 箭头 / 水印页码".into(), "12 工具 + Ctrl+Z".into()],
                                    vec!["PPT".into(), "7 版式 / 表格 / 主题 / 网格".into(), "12 工具 + Ctrl+Z".into()],
                                ],
                                [0.073, 0.34, 0.64, 0.48],
                                0x087164,
                            ));
                            let mut badge = PptShape::arrow_badge();
                            badge.text = "全栈就绪".into();
                            badge.xywh = [0.74, 0.40, 0.19, 0.12];
                            s.shapes.push(badge);
                            let mut card = PptShape::round_card();
                            card.text = "原生无损 OOXML\n表格 / 图片 / 边框\n均完整写回 .pptx".into();
                            card.xywh = [0.74, 0.56, 0.19, 0.26];
                            card.size = 13.5;
                            s.shapes.push(card);
                            s.notes = "展示 Word / Excel / PDF / PPT 四大原生工作台与 AI 实时操控闭环。".into();
                            deck.slides.insert(0, s);
                            ops::apply_footer_and_numbers(
                                &mut deck,
                                "QUICKAGENT OFFICE STUDIO · 2026",
                                true,
                            );
                        }
                        self.state.ppt_studio.apply_loaded(
                            LoadedPptPayload {
                                path: Some("docs/releases/QuickAgent-v2.0-Overview.pptx".into()),
                                deck,
                            },
                            false,
                        );
                        if rich {
                            // Select the native table so the interactive Table Cell Editor shows in the inspector!
                            self.state.ppt_studio.selected_shape = Some(2);
                            self.state.ppt_studio.sync_shape_editor_only();
                            self.state.ppt_studio.notice = Some(
                                "已升级 4 标签 Ribbon / 7 版式 / 原生表格 / 4 主题 / 悬浮菜单 / 12 个 AI 实时工具".into(),
                            );
                            if show_menu {
                                self.state.ppt_studio.context_menu = Some(PptContextMenu {
                                    shape_index: Some(1),
                                    x: 240.0,
                                    y: 120.0,
                                    stage_w: 760.0,
                                    stage_h: 428.0,
                                });
                            }
                        }
                    }
                    Some("pdf_studio" | "pdf_studio_rich") => {
                        let rich = shot_state.as_deref() == Some("pdf_studio_rich");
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
                            if rich {
                                self.state.pdf_studio.continuous_view = true;
                                self.state.pdf_studio.annot_kind = PdfAnnotKind::Arrow;
                                self.state.pdf_studio.annot_color = Some("#DC2626".into());
                                self.state.pdf_studio.add_reading_note(
                                    "第 2 页需加斜向 CONFIDENTIAL 水印并统一页脚页码。".into(),
                                );
                                self.state.pdf_studio.notice =
                                    Some("已开启连续滚动视图 · 支持水印/页码/箭头/AI 实时同步".into());
                            }
                        }
                    }
                    Some("excel_studio" | "excel_studio_rich" | "excel_studio_menu") => {
                        let rich = matches!(
                            shot_state.as_deref(),
                            Some("excel_studio_rich" | "excel_studio_menu")
                        );
                        let show_menu = shot_state.as_deref() == Some("excel_studio_menu");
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
                        if rich {
                            self.state.excel_studio.set_range_selection(
                                excel_editor_engine::model::Range {
                                    start: excel_editor_engine::model::Coord { row: 4, col: 4 },
                                    end: excel_editor_engine::model::Coord { row: 8, col: 6 },
                                },
                            );
                            if show_menu {
                                self.state.excel_studio.context_menu =
                                    Some(ExcelContextMenu { row: 5, col: 5 });
                            } else {
                                self.state.excel_studio.find_open = true;
                                self.state.excel_studio.find_query = "销售部".into();
                            }
                        } else {
                            self.state.excel_studio.set_single_selection(
                                excel_editor_engine::model::Coord { row: 4, col: 6 },
                            );
                        }
                    }
                    Some("word_studio" | "word_studio_rich" | "word_studio_context_menu") => {
                        let rich = matches!(
                            shot_state.as_deref(),
                            Some("word_studio_rich" | "word_studio_context_menu")
                        );
                        let show_ctx = shot_state.as_deref() == Some("word_studio_context_menu");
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
                        let mut doc = template_document(
                            WordTemplate::TechSpec,
                            "Q4 桌面端架构评审文档",
                        );
                        if rich {
                            // Open a secondary tab first so the multi-document tab bar is demonstrated
                            let notes = template_document(WordTemplate::MeetingNotes, "周会纪要");
                            self.state.word_studio.load_document(
                                Some("notes/Weekly-Sync-Notes.docx".into()),
                                notes,
                            );

                            doc.page.header_text = Some("QuickAgent 技术规范 · 内部评审稿".into());
                            doc.page.footer_text = Some("QuickAgent Office Studio · OOXML 原生引擎".into());
                            doc.page.show_page_numbers = true;
                            doc.page.watermark_text = Some("内部评审".into());
                            if let Some(p1) = doc.blocks.get_mut(1) {
                                let pid = p1.id().to_owned();
                                *p1.runs_mut().unwrap() = vec![
                                    rust_docx::ast::Run {
                                        text: "本窗口内置 Word 工作台采用现代 OOXML 引擎，支持 ".into(),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: "多标签 Ribbon、中文标准字号与样式卡片".into(),
                                        bold: Some(true),
                                        highlight: Some("#FEF08A".into()),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: "、一键自动目录、".into(),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: "原生批注与 AI 修订审阅".into(),
                                        bold: Some(true),
                                        color: Some("#0F766E".into()),
                                        highlight: Some("#BBF7D0".into()),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: "，详见 ".into(),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: "架构白皮书".into(),
                                        link: Some("https://quickagent.local/docs/ooxml".into()),
                                        underline: Some(true),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: " [1]".into(),
                                        vert_align: Some("superscript".into()),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                    rust_docx::ast::Run {
                                        text: "。".into(),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    },
                                ];
                                doc.block_styles.insert(
                                    pid.clone(),
                                    rust_docx::ast::BlockStyle {
                                        line_spacing: Some(1.5),
                                        first_line_indent_chars: Some(2.0),
                                        ..Default::default()
                                    },
                                );
                                doc.comments.push(rust_docx::ast::Comment {
                                    id: "c-1".into(),
                                    block_id: pid,
                                    author: "架构评审组".into(),
                                    text: "建议正文默认采用五号字体与 1.5 倍行距，并补充跨平台路径规范引用。".into(),
                                    created_at: "2026-12-13".into(),
                                    resolved: false,
                                });
                            }
                            // Add a styled quote callout block right after the summary paragraph
                            doc.blocks.insert(
                                2,
                                rust_docx::ast::Block::Paragraph {
                                    id: "q-callout".into(),
                                    align: rust_docx::ast::Align::Left,
                                    runs: vec![rust_docx::ast::Run {
                                        text: "设计原则：聚焦高频现代 OOXML 能力，抛弃老旧二进制 .doc / VBA 包袱，让排版与 AI 协同都轻量高效。".into(),
                                        font_size_pt: Some(10.5),
                                        ..Default::default()
                                    }],
                                },
                            );
                            doc.block_styles.insert(
                                "q-callout".into(),
                                rust_docx::ast::BlockStyle {
                                    border_left: Some("#3B82F6".into()),
                                    shading: Some("#F8FAFC".into()),
                                    space_before_pt: Some(4.0),
                                    space_after_pt: Some(8.0),
                                    ..Default::default()
                                },
                            );
                            // Auto-generate TOC from headings
                            rust_docx::ops::insert_or_update_toc(&mut doc);
                        }
                        self.state.word_studio.load_document(
                            Some("docs/Q4-Architecture-Review.docx".into()),
                            doc,
                        );
                        self.state.word_studio.select_block(1);
                        if rich {
                            // Simulate an AI edit diff so the Review panel showcases Accept/Reject cards!
                            let mut ai_doc = self.state.word_studio.document.clone();
                            if let Some(last_p) = ai_doc.blocks.last_mut()
                                && let Some(runs) = last_p.runs_mut()
                            {
                                runs[0].text = "所有 .docx 读写均遵循 Linux / Windows / macOS 跨平台规范，使用原子文件替换保障零数据损坏，并完整保留原生 word/comments.xml 批注。".into();
                            }
                            self.state.word_studio.apply_ai_synced_document(
                                "docs/Q4-Architecture-Review.docx".into(),
                                ai_doc,
                                None,
                                "word__update_block",
                            );
                            self.state.word_studio.review_panel_open = true;
                            self.state.word_studio.show_ruler = true;
                            self.state.word_studio.inspector_open = false;
                            if show_ctx {
                                self.state.word_studio.paper = WordSelection {
                                    anchor: WordCaret { block: 6, byte: 0 },
                                    caret: WordCaret { block: 6, byte: 36 },
                                };
                                self.state.word_studio.floating_menu = Some(WordFloatingMenu {
                                    kind: WordFloatingKind::ContextMenu,
                                    target: WordContextTarget::Text,
                                    x: 240.0,
                                    y: 260.0,
                                    canvas_w: 840.0,
                                    canvas_h: 680.0,
                                });
                            }
                        }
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
                    Some("db_diagnosis_ai_ppt") => {
                        self.state.active_dock = ActiveDock::Database;
                        let db = &mut self.state.db;
                        db.connections = vec![DbConnection {
                            id: "ai-ppt-prod".into(),
                            name: "ai-ppt-server (MySQL)".into(),
                            driver: "mysql".into(),
                            env: "prod".into(),
                            read_only: false,
                            database: "gva".into(),
                        }];
                        db.target = Some(DbTarget::Saved("ai-ppt-prod".into()));
                        db.schemas = vec!["gva".into()];
                        db.selected_schema = "gva".into();
                        db.tables = vec![
                            "sys_users".into(),
                            "sys_ppt_drafts".into(),
                            "sys_ppt_draft_slides".into(),
                            "sys_ppt_works".into(),
                            "sys_login_logs".into(),
                        ];
                        let diag_params = json!({
                            "title": "ai-ppt-server 库-码体检与脏数据诊治",
                            "summary": "发现 4 个已弃用僵尸列、8 个新版缺失列、114 行缺时间戳、13 行主子表页数失真，以及 6 张代码 0 引用僵尸表",
                            "mode": "hybrid",
                            "nodes": [
                                {
                                    "id": "users",
                                    "table": "sys_users",
                                    "schema": "gva",
                                    "record_label": "2 行",
                                    "health": "healthy",
                                    "row_count": 2,
                                    "badges": ["主键完整", "153 条草稿均有效关联"],
                                    "findings": [],
                                    "columns": [
                                        {"name": "id", "status": "active", "code_refs": ["model/system/sys_user.go"], "note": "主关联键"}
                                    ],
                                    "x": 182.0,
                                    "y": 16.0
                                },
                                {
                                    "id": "drafts",
                                    "table": "sys_ppt_drafts",
                                    "schema": "gva",
                                    "record_label": "153 行",
                                    "health": "broken",
                                    "row_count": 153,
                                    "badges": ["4 僵尸列: current_step / ai_context ...", "缺 8 新列: kind / storage_backend ...", "114 行缺时间戳 · 13 行页数失真"],
                                    "findings": [
                                        {
                                            "severity": "broken",
                                            "title": "13 行 total_pages (8~12) 与子表 0 行冲突",
                                            "detail": "id=2..19 停留在旧版 wait_outline，子表 sys_ppt_draft_slides 为空，新版 UI 判空异常",
                                            "code_ref": "model/system/sys_ppt.go:L26",
                                            "column": "total_pages",
                                            "find_value": "12"
                                        },
                                        {
                                            "severity": "drifted",
                                            "title": "114 / 153 行 created_at 为 NULL (74.5%)",
                                            "detail": "id=40..153 为旧脚本直接写入，按时间排序与归档策略失效",
                                            "code_ref": "model/system/sys_ppt.go:L11",
                                            "column": "created_at"
                                        },
                                        {
                                            "severity": "zombie",
                                            "title": "4 个僵尸列仍占大体积 (ai_context 121 行)",
                                            "detail": "current_step / ai_context / active_skill / pending_errors 已从 Go Model 移除且 0 引用",
                                            "code_ref": "model/system/sys_ppt.go:L7"
                                        }
                                    ],
                                    "columns": [
                                        {"name": "ai_context", "status": "zombie", "code_refs": [], "note": "121/153 行含旧对话 JSON，代码 0 引用"},
                                        {"name": "current_step", "status": "zombie", "code_refs": [], "note": "新版已取消状态机，153 行残留 init/wait_outline"},
                                        {"name": "kind", "status": "missing_in_db", "code_refs": ["model/system/sys_ppt.go:L27"], "note": "需补列并回填默认 'deck'"},
                                        {"name": "storage_backend", "status": "missing_in_db", "code_refs": ["model/system/sys_ppt.go:L18"], "note": "替代旧本地 project_path"}
                                    ],
                                    "x": 182.0,
                                    "y": 204.0
                                },
                                {
                                    "id": "draft_slides",
                                    "table": "sys_ppt_draft_slides",
                                    "schema": "gva",
                                    "record_label": "0 行",
                                    "health": "drifted",
                                    "row_count": 0,
                                    "badges": ["content 已弃用 (改走 content_path)", "缺 revision / source_hash"],
                                    "findings": [
                                        {
                                            "severity": "drifted",
                                            "title": "缺少新版 revision 与 source_hash 字段",
                                            "detail": "断点续传与版本指纹校验依赖这两列",
                                            "code_ref": "model/system/sys_ppt.go:L44"
                                        }
                                    ],
                                    "columns": [
                                        {"name": "content", "status": "deprecated", "code_refs": ["model/system/sys_ppt.go:L50"], "note": "SVG源码(弃用)"},
                                        {"name": "revision", "status": "missing_in_db", "code_refs": ["model/system/sys_ppt.go:L44"], "note": "新增乐观锁版本"}
                                    ],
                                    "x": 20.0,
                                    "y": 402.0
                                },
                                {
                                    "id": "works",
                                    "table": "sys_ppt_works",
                                    "schema": "gva",
                                    "record_label": "0 行",
                                    "health": "drifted",
                                    "row_count": 0,
                                    "badges": ["cover_image 全仓 0 引用", "缺 pptx_object_key / source_hash"],
                                    "findings": [],
                                    "columns": [
                                        {"name": "cover_image", "status": "zombie", "code_refs": [], "note": "Model 残留但 Service 0 引用"},
                                        {"name": "pptx_object_key", "status": "missing_in_db", "code_refs": ["model/system/sys_ppt.go:L75"], "note": "对象存储 Key"}
                                    ],
                                    "x": 344.0,
                                    "y": 402.0
                                },
                                {
                                    "id": "zombies",
                                    "table": "sys_login_logs",
                                    "schema": "gva",
                                    "record_label": "12 行 · 僵尸表",
                                    "health": "zombie",
                                    "row_count": 12,
                                    "badges": ["代码 0 引用 (Model 已移除)", "同批另有 5 张空僵尸表"],
                                    "findings": [
                                        {
                                            "severity": "zombie",
                                            "title": "6 张僵尸表建议软下线而非直接 DROP",
                                            "detail": "sys_login_logs(12行)、sys_api_tokens、exa_files 等均 0 引用，先 RENAME 观察 14 天",
                                            "code_ref": "initialize/gorm.go"
                                        }
                                    ],
                                    "columns": [],
                                    "x": 182.0,
                                    "y": 572.0
                                }
                            ],
                            "edges": [
                                {"from": "users", "to": "drafts", "label": "user_id = 1 (153 行)", "broken": false},
                                {"from": "drafts", "to": "draft_slides", "label": "draft_id · 13 行页数失真!", "broken": true},
                                {"from": "drafts", "to": "works", "label": "draft_id (0 成品)", "broken": false}
                            ],
                            "proposals": [
                                {
                                    "id": "fix-total-pages",
                                    "node_id": "drafts",
                                    "kind": "cell_update",
                                    "title": "归零 13 条无子页草稿的 total_pages",
                                    "table": "sys_ppt_drafts",
                                    "schema": "gva",
                                    "column": "total_pages",
                                    "previous": 12,
                                    "proposed": 0,
                                    "forward_sql": "UPDATE gva.sys_ppt_drafts SET total_pages = 0 WHERE id IN (2,3,4,5,6,7,8,9,11,12,13,18,19);",
                                    "rollback_sql": "UPDATE gva.sys_ppt_drafts SET total_pages = 10 WHERE id IN (2,3,13); UPDATE gva.sys_ppt_drafts SET total_pages = 12 WHERE id IN (4,5,6,7,9,11,18,19);",
                                    "code_ref": "model/system/sys_ppt.go:L26"
                                },
                                {
                                    "id": "archive-null-drafts",
                                    "node_id": "drafts",
                                    "kind": "soft_delete",
                                    "title": "软删 114 条缺时间戳空壳测试草稿",
                                    "table": "sys_ppt_drafts",
                                    "schema": "gva",
                                    "column": "deleted_at",
                                    "previous": null,
                                    "proposed": "2026-12-13 14:00:00",
                                    "forward_sql": "UPDATE gva.sys_ppt_drafts SET deleted_at = '2026-12-13 14:00:00' WHERE id BETWEEN 40 AND 153 AND created_at IS NULL;",
                                    "rollback_sql": "UPDATE gva.sys_ppt_drafts SET deleted_at = NULL WHERE id BETWEEN 40 AND 153 AND deleted_at = '2026-12-13 14:00:00';",
                                    "code_ref": "model/system/sys_ppt.go:L11"
                                },
                                {
                                    "id": "add-kind-col",
                                    "node_id": "drafts",
                                    "kind": "schema_migration",
                                    "title": "补齐新版 kind 列并回填默认 deck",
                                    "table": "sys_ppt_drafts",
                                    "schema": "gva",
                                    "forward_sql": "ALTER TABLE gva.sys_ppt_drafts ADD COLUMN kind VARCHAR(16) NOT NULL DEFAULT 'deck';",
                                    "rollback_sql": "ALTER TABLE gva.sys_ppt_drafts DROP COLUMN kind;",
                                    "code_ref": "model/system/sys_ppt.go:L27"
                                },
                                {
                                    "id": "rename-login-logs",
                                    "node_id": "zombies",
                                    "kind": "safe_rename_archive",
                                    "title": "软下线僵尸表 sys_login_logs (保留 12 行备份)",
                                    "table": "sys_login_logs",
                                    "schema": "gva",
                                    "forward_sql": "ALTER TABLE gva.sys_login_logs RENAME TO _deprecated_20261213_sys_login_logs;",
                                    "rollback_sql": "ALTER TABLE gva._deprecated_20261213_sys_login_logs RENAME TO sys_login_logs;"
                                }
                            ]
                        });
                        let _ = self.db_apply_diagnosis_action(&diag_params);
                    }
                    Some("plugins" | "plugins_market" | "plugins_mcp") => {
                        let preset_name = shot_state.unwrap_or("plugins");
                        self.state.active_dock = ActiveDock::Plugins;
                        self.state.plugins_inventory = Some(PluginsInventory {
                            daily_report_available: true,
                            packages: vec![
                                SkillPackageSummary {
                                    id: "daily-report".into(),
                                    name: "daily-report".into(),
                                    title: "工作日报".into(),
                                    description: "日历回顾、昨日内容继承、三段式表单编辑与远端提交".into(),
                                    enabled: true,
                                    origin: "builtin".into(),
                                    tools: vec!["daily_report_get".into(), "daily_report_submit".into()],
                                    ..Default::default()
                                },
                                SkillPackageSummary {
                                    id: "cad-sketch".into(),
                                    name: "cad-sketch".into(),
                                    title: "CAD 工程制图".into(),
                                    description: "参数化 2D/3D 工程制图、DXF 导出与零件库预览页".into(),
                                    enabled: true,
                                    origin: "workspace".into(),
                                    tools: vec!["cad_draw".into(), "cad_export_dxf".into()],
                                    pages: vec![SkillPageInfo {
                                        id: "studio".into(),
                                        title: "制图台".into(),
                                        renderer: "html".into(),
                                        available: true,
                                    }],
                                    ..Default::default()
                                },
                                SkillPackageSummary {
                                    id: "excel".into(),
                                    name: "excel".into(),
                                    title: "Excel 表格".into(),
                                    description: "多工作表网格、公式实时求值、排序筛选与无损导出".into(),
                                    enabled: true,
                                    origin: "builtin".into(),
                                    tools: vec!["excel_read".into(), "excel_edit".into()],
                                    pages: vec![
                                        SkillPageInfo { id: "studio".into(), title: "Excel 表格".into(), renderer: "html".into(), available: true },
                                        SkillPageInfo { id: "studio-iced".into(), title: "Excel 表格 (原生)".into(), renderer: "iced".into(), available: true },
                                    ],
                                    ..Default::default()
                                },
                            ],
                            mcp_servers: vec![
                                McpSummary {
                                    id: "quickagent".into(),
                                    name: "quickagent-mcp".into(),
                                    transport: "stdio".into(),
                                    status: "ready".into(),
                                    enabled: true,
                                    tool_count: 14,
                                    ..Default::default()
                                },
                                McpSummary {
                                    id: "postgres".into(),
                                    name: "postgres-readonly".into(),
                                    transport: "http".into(),
                                    status: "ready".into(),
                                    enabled: true,
                                    tool_count: 6,
                                    ..Default::default()
                                },
                            ],
                            plugins: vec![
                                PluginSummary {
                                    name: "blueprint".into(),
                                    status: "running".into(),
                                    dependencies: vec!["workspace".into()],
                                    slots: vec!["workbench".into()],
                                    ..Default::default()
                                },
                                PluginSummary {
                                    name: "design-studio".into(),
                                    status: "running".into(),
                                    dependencies: vec!["office".into()],
                                    slots: vec!["design".into()],
                                    ..Default::default()
                                },
                                PluginSummary {
                                    name: "headless-ui".into(),
                                    status: "running".into(),
                                    dependencies: vec!["iced-runtime".into()],
                                    slots: vec!["headless_ui.open".into(), "headless_ui.screenshot".into()],
                                    ..Default::default()
                                },
                            ],
                        });
                        let initial_tab = match preset_name {
                            "plugins_market" => SkillsHubTab::Market,
                            "plugins_mcp" => SkillsHubTab::Plugins,
                            _ => SkillsHubTab::Installed,
                        };
                        let initial_sel = match preset_name {
                            "plugins_market" => Some(SkillHubSelection::Market("mcp-builder".into())),
                            "plugins_mcp" => Some(SkillHubSelection::Package("cad-sketch".into())),
                            _ => Some(SkillHubSelection::Skill("~/.agents/skills/frontend-design".into())),
                        };
                        self.state.skill_market = SkillMarketUiState {
                            tab: initial_tab,
                            selected: initial_sel,
                            installed_skills: vec![
                                InstalledSkillEntry {
                                    name: "frontend-design".into(),
                                    title: "Frontend Design".into(),
                                    description: "创建高审美、非模板化的现代前端界面与排版组件规范，支持响应式布局。".into(),
                                    scope: "global".into(),
                                    source_label: "全局 (~/.agents/skills)".into(),
                                    path: "~/.agents/skills/frontend-design/SKILL.md".into(),
                                    skill_dir: "~/.agents/skills/frontend-design".into(),
                                    enabled: true,
                                    removable: true,
                                    repo_source: Some("Anthropic 官方 Skills".into()),
                                    preview: "# Frontend Design\n\n在构建界面与组件时自动生效：\n- 建立清晰的排版阶梯与留白节奏\n- 严守纯净纸面无硬边框与语义色板\n- 兼顾宽屏与窄屏视觉一致性".into(),
                                },
                                InstalledSkillEntry {
                                    name: "self-verify-iced".into(),
                                    title: "Self Verify Iced".into(),
                                    description: "零窗口离屏渲染与视觉验收 desktop-iced 界面改动，自动对比多套纸面主题。".into(),
                                    scope: "project".into(),
                                    source_label: "当前项目 (.agents/skills)".into(),
                                    path: ".agents/skills/self-verify-iced/SKILL.md".into(),
                                    skill_dir: ".agents/skills/self-verify-iced".into(),
                                    enabled: true,
                                    removable: true,
                                    repo_source: None,
                                    preview: "# Self Verify Iced\n\n使用 `--headless` 离屏渲染 `wgpu` 画面并在 `1.0x / 1.25x` DPI 下核验布局。".into(),
                                },
                                InstalledSkillEntry {
                                    name: "portrait-flow-sketch".into(),
                                    title: "Portrait Sketch".into(),
                                    description: "绘图工作台人像临摹与流线笔提按修整指南，涵盖五官校形与锯齿巡检。".into(),
                                    scope: "project".into(),
                                    source_label: "当前项目 (.agents/skills)".into(),
                                    path: ".agents/skills/portrait-flow-sketch/SKILL.md".into(),
                                    skill_dir: ".agents/skills/portrait-flow-sketch".into(),
                                    enabled: true,
                                    removable: true,
                                    repo_source: None,
                                    preview: "# Portrait Flow Sketch\n\n适用于铅笔人像局部修整与流线笔参数诊断。".into(),
                                },
                                InstalledSkillEntry {
                                    name: "quickagent-control".into(),
                                    title: "QuickAgent Control".into(),
                                    description: "通过 quickagent MCP 委派编码、PPT/Design 工作台、数据库与 SSH 任务。".into(),
                                    scope: "project".into(),
                                    source_label: "当前项目 (.agents/skills)".into(),
                                    path: ".agents/skills/quickagent-control/SKILL.md".into(),
                                    skill_dir: ".agents/skills/quickagent-control".into(),
                                    enabled: true,
                                    removable: true,
                                    repo_source: None,
                                    preview: "# QuickAgent Control\n\n在本地流式协同执行任务并回传实时进展。".into(),
                                },
                                InstalledSkillEntry {
                                    name: "webapp-testing".into(),
                                    title: "Webapp Testing".into(),
                                    description: "基于 Playwright 的本地 Web 应用自动化调试、交互录制与控制台日志校验。".into(),
                                    scope: "global".into(),
                                    source_label: "全局 (~/.agents/skills)".into(),
                                    path: "~/.agents/skills/webapp-testing/SKILL.md".into(),
                                    skill_dir: "~/.agents/skills/webapp-testing".into(),
                                    enabled: false,
                                    removable: true,
                                    repo_source: Some("Anthropic 官方 Skills".into()),
                                    preview: "# Webapp Testing\n\n支持自动起停本地服务并校验页面截图。".into(),
                                },
                                InstalledSkillEntry {
                                    name: "pr-closeout".into(),
                                    title: "PR Closeout".into(),
                                    description: "OpenClaw 社区 PR 代码审查收尾、测试覆盖率检查与风险汇总流程。".into(),
                                    scope: "external".into(),
                                    source_label: "OpenClaw (~/.openclaw/skills)".into(),
                                    path: "~/.openclaw/skills/pr-closeout/SKILL.md".into(),
                                    skill_dir: "~/.openclaw/skills/pr-closeout".into(),
                                    enabled: true,
                                    removable: false,
                                    repo_source: None,
                                    preview: "# PR Closeout\n\nCheck test coverage, review diff hunks, and summarize risks.".into(),
                                },
                            ],
                            sources: vec![
                                SkillMarketSource {
                                    id: "anthropic-official".into(),
                                    name: "Anthropic 官方 Skills".into(),
                                    url: "https://github.com/anthropics/skills".into(),
                                    branch: "main".into(),
                                    builtin: true,
                                    description: "Claude 官方标准 SKILL.md 仓库".into(),
                                },
                                SkillMarketSource {
                                    id: "openclaw-community".into(),
                                    name: "OpenClaw 社区 Skills".into(),
                                    url: "https://github.com/openclaw/agent-skills".into(),
                                    branch: "main".into(),
                                    builtin: true,
                                    description: "OpenClaw 开源社区通用 Agent 工作流与工程技能".into(),
                                },
                                SkillMarketSource {
                                    id: "openai-skills".into(),
                                    name: "OpenAI Codex Skills".into(),
                                    url: "https://github.com/openai/skills".into(),
                                    branch: "main".into(),
                                    builtin: true,
                                    description: "OpenAI 官方 Codex / Agent 标准技能合集".into(),
                                },
                            ],
                            active_source_id: "anthropic-official".into(),
                            market_items: vec![
                                MarketSkillItem {
                                    slug: "frontend-design".into(),
                                    name: "Frontend Design".into(),
                                    description: "创建高审美、非模板化的现代 Web 前端界面与排版组件".into(),
                                    source_id: "anthropic-official".into(),
                                    source_name: "Anthropic 官方 Skills".into(),
                                    repo_dir: "skills/frontend-design".into(),
                                    skill_md_path: "skills/frontend-design/SKILL.md".into(),
                                    html_url: Some("https://github.com/anthropics/skills/blob/main/skills/frontend-design/SKILL.md".into()),
                                    installed: true,
                                    installed_scope: Some("global".into()),
                                },
                                MarketSkillItem {
                                    slug: "mcp-builder".into(),
                                    name: "MCP Server Builder".into(),
                                    description: "按最佳实践设计、实现与自测 Model Context Protocol 服务端".into(),
                                    source_id: "anthropic-official".into(),
                                    source_name: "Anthropic 官方 Skills".into(),
                                    repo_dir: "skills/mcp-builder".into(),
                                    skill_md_path: "skills/mcp-builder/SKILL.md".into(),
                                    html_url: Some("https://github.com/anthropics/skills/blob/main/skills/mcp-builder/SKILL.md".into()),
                                    installed: false,
                                    installed_scope: None,
                                },
                                MarketSkillItem {
                                    slug: "webapp-testing".into(),
                                    name: "Webapp Testing".into(),
                                    description: "使用 Playwright 自动化调试、抓取日志与端到端验证本地 Web 应用".into(),
                                    source_id: "anthropic-official".into(),
                                    source_name: "Anthropic 官方 Skills".into(),
                                    repo_dir: "skills/webapp-testing".into(),
                                    skill_md_path: "skills/webapp-testing/SKILL.md".into(),
                                    html_url: Some("https://github.com/anthropics/skills/blob/main/skills/webapp-testing/SKILL.md".into()),
                                    installed: false,
                                    installed_scope: None,
                                },
                                MarketSkillItem {
                                    slug: "skill-creator".into(),
                                    name: "Skill Creator".into(),
                                    description: "引导编写、评估与打包高质量可复用 SKILL.md 技能规范".into(),
                                    source_id: "anthropic-official".into(),
                                    source_name: "Anthropic 官方 Skills".into(),
                                    repo_dir: "skills/skill-creator".into(),
                                    skill_md_path: "skills/skill-creator/SKILL.md".into(),
                                    html_url: Some("https://github.com/anthropics/skills/blob/main/skills/skill-creator/SKILL.md".into()),
                                    installed: false,
                                    installed_scope: None,
                                },
                            ],
                            ..SkillMarketUiState::default()
                        };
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
                    Some("nes_studio" | "nes_studio_cinema" | "nes_studio_netplay_host" | "nes_studio_arcade") => {
                        let cinema = shot_state == Some("nes_studio_cinema");
                        let demo_host = shot_state == Some("nes_studio_netplay_host");
                        let demo_arcade = shot_state == Some("nes_studio_arcade");
                        self.state.active_dock = ActiveDock::Nes;
                        let w = 240u32;
                        let h = 160u32;
                        let mut rgba = vec![0u8; (w * h * 4) as usize];
                        for y in 0..h {
                            for x in 0..w {
                                let idx = ((y * w + x) * 4) as usize;
                                let (r, g, b) = if y < 44 {
                                    // Crisp retro sky gradient
                                    let t = y as f32 / 44.0;
                                    (
                                        (88.0 + 70.0 * t) as u8,
                                        (176.0 + 48.0 * t) as u8,
                                        (235.0 - 20.0 * t) as u8,
                                    )
                                } else if y < 68 && ((x / 12 + y / 8) % 3 != 0) {
                                    // Distant cliffs / mountains
                                    (142, 114, 92)
                                } else if y < 126 {
                                    // Lush RPG grass field with checkerboard pixel tiles
                                    let tile = ((x / 8) + (y / 8)) % 2 == 0;
                                    if tile { (96, 198, 126) } else { (84, 184, 116) }
                                } else {
                                    // Classic teal RPG dialog box at bottom
                                    let border = y == 126 || y == 157 || x == 8 || x == 231;
                                    if x < 8 || x > 231 || y > 157 {
                                        (24, 34, 48)
                                    } else if border {
                                        (230, 238, 245)
                                    } else {
                                        (18, 92, 122)
                                    }
                                };
                                rgba[idx] = r;
                                rgba[idx + 1] = g;
                                rgba[idx + 2] = b;
                                rgba[idx + 3] = 255;
                            }
                        }
                        // Draw two crisp retro pixel heroes on the grass field
                        for (hx, hy, cloak) in [(76u32, 84u32, (230, 186, 58)), (152u32, 80u32, (74, 132, 232))] {
                            for dy in 0..22 {
                                for dx in 0..14 {
                                    let idx = (((hy + dy) * w + (hx + dx)) * 4) as usize;
                                    let col = if dy < 7 {
                                        (246, 212, 168)
                                    } else if dy < 16 {
                                        cloak
                                    } else {
                                        (62, 54, 72)
                                    };
                                    rgba[idx] = col.0;
                                    rgba[idx + 1] = col.1;
                                    rgba[idx + 2] = col.2;
                                    rgba[idx + 3] = 255;
                                }
                            }
                        }
                        let roms = vec![
                            NesRomEntry { name: "golden-sun-the-lost-age-cn".into(), path: "D:/gbaRoms/Binaries/golden-sun-the-lost-age-cn.gba".into(), system: "gba".into(), size_bytes: 16_777_216, mapper: 0, battery_backed: true, has_save: true },
                            NesRomEntry { name: "kirbymirror".into(), path: "D:/gbaRoms/Binaries/kirbymirror.gba".into(), system: "gba".into(), size_bytes: 8_388_608, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "kirbynightmare".into(), path: "D:/gbaRoms/Binaries/kirbynightmare.gba".into(), system: "gba".into(), size_bytes: 8_388_608, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "mariokart".into(), path: "D:/gbaRoms/Binaries/mariokart.gba".into(), system: "gba".into(), size_bytes: 4_194_304, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "marioland".into(), path: "D:/gbaRoms/Binaries/marioland.gba".into(), system: "gba".into(), size_bytes: 4_194_304, mapper: 0, battery_backed: false, has_save: false },
                            NesRomEntry { name: "marioparty".into(), path: "D:/gbaRoms/Binaries/marioparty.gba".into(), system: "gba".into(), size_bytes: 8_388_608, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "megaman_battle1".into(), path: "D:/gbaRoms/Binaries/megaman_battle1.gba".into(), system: "gba".into(), size_bytes: 8_388_608, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "megaman_battle2".into(), path: "D:/gbaRoms/Binaries/megaman_battle2.gba".into(), system: "gba".into(), size_bytes: 8_388_608, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "metroid_fusion".into(), path: "D:/gbaRoms/Binaries/metroid_fusion.gba".into(), system: "gba".into(), size_bytes: 8_388_608, mapper: 0, battery_backed: true, has_save: false },
                            NesRomEntry { name: "pokemon_emerald".into(), path: "D:/gbaRoms/Binaries/pokemon_emerald.gba".into(), system: "gba".into(), size_bytes: 16_777_216, mapper: 0, battery_backed: true, has_save: true },
                            NesRomEntry { name: "contra".into(), path: "D:/fcRoms/contra.nes".into(), system: "nes".into(), size_bytes: 131_088, mapper: 2, battery_backed: false, has_save: false },
                            NesRomEntry { name: "super_mario_bros".into(), path: "D:/fcRoms/super_mario_bros.nes".into(), system: "nes".into(), size_bytes: 40_976, mapper: 0, battery_backed: false, has_save: false },
                            NesRomEntry { name: "拳皇 97 (kof97)".into(), path: "D:/arcadeRoms/kof97.zip".into(), system: "arcade".into(), size_bytes: 28_400_000, mapper: 0, battery_backed: false, has_save: true },
                            NesRomEntry { name: "三国战纪·风云再起 (kovplus)".into(), path: "D:/arcadeRoms/kovplus.zip".into(), system: "arcade".into(), size_bytes: 33_500_000, mapper: 0, battery_backed: false, has_save: false },
                            NesRomEntry { name: "恐龙快打 (dino)".into(), path: "D:/arcadeRoms/dino.zip".into(), system: "arcade".into(), size_bytes: 5_200_000, mapper: 0, battery_backed: false, has_save: false },
                        ];
                        let lower = roms.iter().map(|r| r.name.to_lowercase()).collect();
                        self.state.nes_studio = NesStudioState {
                            snapshot: NesSnapshot {
                                loaded: true,
                                system: if demo_arcade { "arcade".into() } else { "gba".into() },
                                frame_width: w,
                                frame_height: h,
                                rom_name: if demo_arcade {
                                    "拳皇 97 (kof97)".into()
                                } else {
                                    "golden-sun-the-lost-age-cn.gba".into()
                                },
                                rom_path: Some(if demo_arcade {
                                    "D:/arcadeRoms/kof97.zip".into()
                                } else {
                                    "D:/gbaRoms/Binaries/golden-sun-the-lost-age-cn.gba".into()
                                }),
                                is_demo: false,
                                paused: false,
                                muted: false,
                                filter: if demo_arcade { "xbrz4x".into() } else { "pixellate".into() },
                                speed: 1.0,
                                frame_count: 1420,
                                p1_mask: NES_BTN_A,
                                p2_mask: 0,
                                remote_p1_count: 0,
                                remote_p2_count: 0,
                                save_slots: [true, false, false, false],
                                battery_backed: !demo_arcade,
                                save_dir: Some("~/.quickagent/nes-saves".into()),
                                audio_available: true,
                                notice: None,
                                arcade_core_available: demo_arcade,
                                p1_facing_right: true,
                                netplay: if demo_host {
                                    qa_iced_kernel::NetplayStatus {
                                        mode: "host".into(),
                                        port: 49321,
                                        pin: Some("4829".into()),
                                        max_players: 4,
                                        host_seat: 1,
                                        addresses: vec![
                                            qa_iced_kernel::NetplayAddress {
                                                ip: "10.10.10.120".into(),
                                                interface: "tunx".into(),
                                                kind: "vpn".into(),
                                                host_port: "10.10.10.120:49321".into(),
                                                pad_url: "http://10.10.10.120:49321/pad?pin=4829".into(),
                                            },
                                            qa_iced_kernel::NetplayAddress {
                                                ip: "10.234.252.140".into(),
                                                interface: "wlp194s0".into(),
                                                kind: "lan".into(),
                                                host_port: "10.234.252.140:49321".into(),
                                                pad_url: "http://10.234.252.140:49321/pad?pin=4829".into(),
                                            },
                                        ],
                                        peers: vec![
                                            qa_iced_kernel::NetplayPeerInfo {
                                                peer_id: "np:1".into(),
                                                name: "同事小王".into(),
                                                client_kind: "desktop".into(),
                                                seat: 2,
                                                remote_addr: "10.10.10.118".into(),
                                            },
                                            qa_iced_kernel::NetplayPeerInfo {
                                                peer_id: "np:2".into(),
                                                name: "网页观众".into(),
                                                client_kind: "browser".into(),
                                                seat: 0,
                                                remote_addr: "10.10.10.119".into(),
                                            },
                                        ],
                                        connection_state: "connected".into(),
                                        my_seat: 1,
                                        my_peer_id: Some("host".into()),
                                        ..Default::default()
                                    }
                                } else {
                                    Default::default()
                                },
                                ..NesSnapshot::default()
                            },
                            frame_handle: Some(iced::widget::image::Handle::from_rgba(w, h, rgba)),
                            library_gba_dir: Some("D:/gbaRoms/Binaries".into()),
                            library_arcade_dir: Some("D:/arcadeRoms".into()),
                            library_system_filter: if demo_arcade { "all".into() } else { "gba".into() },
                            library_roms: roms,
                            library_lower_names: lower,
                            library_open: true,
                            cinema_mode: cinema,
                            easy_combo_mode: demo_arcade,
                            ..NesStudioState::default()
                        };
                    }
                    Some("collapsed") => {
                        self.state.sidebar_collapsed = true;
                        if let Some(first) = self.state.tasks.iter().find(|t| !t.archived) {
                            let id = first.task_id.clone();
                            tasks_out.push(self.update(Message::SelectTask(id)));
                        }
                    }
            _ => return false,
        }
        true
    }
}
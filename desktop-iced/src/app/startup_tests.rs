use super::*;

#[tokio::test]
async fn startup_project_and_task_reads_run_concurrently() {
    use std::sync::mpsc;
    let (projects_started, p) = mpsc::channel();
    let (tasks_started, t) = mpsc::channel();
    let (projects, tasks) = load_sidebar(
        move || {
            projects_started.send(())?;
            t.recv_timeout(Duration::from_secs(2))?;
            Ok(vec![ProjectItem { path: "repo".into(), title: "Project".into() }])
        },
        move || {
            tasks_started.send(())?;
            p.recv_timeout(Duration::from_secs(2))?;
            Ok(vec![TaskItem { task_id: "task".into(), ..TaskItem::default() }])
        },
    ).await.unwrap();
    assert_eq!(projects[0].title, "Project");
    assert_eq!(tasks[0].task_id, "task");
}

#[test]
fn startup_boot_state_transitions_and_retry_flow() {
    let mut app = QuickAgentApp::boot_headless(iced::Size::new(1000.0, 700.0), 1.0);
    assert_eq!(app.state.boot_state, KernelBootState::Connecting);

    let _ = app.update(Message::KernelConnected(Err("port refused".into())));
    assert_eq!(
        app.state.boot_state,
        KernelBootState::Failed("port refused".into())
    );
    assert_eq!(app.state.connect_error.as_deref(), Some("port refused"));

    let _ = app.update(Message::RetryConnectKernel);
    assert_eq!(app.state.boot_state, KernelBootState::Connecting);
    assert!(app.state.connect_error.is_none());

    app.state.tasks.push(TaskItem { task_id: "existing".into(), ..TaskItem::default() });
    let _ = app.update(Message::StartupSidebar(Err("backend busy".into())));
    assert_eq!(app.state.tasks[0].task_id, "existing");
    assert_eq!(app.state.boot_state, KernelBootState::Ready);

    let _ = app.update(Message::StartupSidebar(Ok((vec![], vec![TaskItem {
        task_id: "fresh".into(), ..TaskItem::default()
    }]))));
    assert_eq!(app.state.tasks[0].task_id, "fresh");
    assert_eq!(app.state.boot_state, KernelBootState::Ready);
    assert!(app.state.settings_summary.is_none());
    assert!(app.state.plugins_inventory.is_none());
}

#[test]
fn renderer_preferences_do_not_change_the_live_renderer() {
    let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280., 800.), 1.0);
    let _ = app.update(Message::RendererDetected("tiny-skia".into(), "CPU".into()));
    let _ = app.update(Message::SetRenderer(crate::gpu_guard::Mode::Gpu));
    assert!(app.state.graphics.software());
    assert!(app.state.graphics.restart);
    let _ = app.update(Message::WindowFocus(false));
    app.state.snow.set_enabled(true);
    let t = app.state.snow.elapsed;
    let _ = app.update(Message::SnowTick);
    assert_eq!(app.state.snow.elapsed, t);
    let _ = app.update(Message::WindowFocus(true));
    let _ = app.update(Message::SnowTick);
    assert!(app.state.snow.elapsed > t);
}

#[test]
fn side_composer_uses_the_present_table_in_both_modes_and_respects_dismissal() {
    use serde_json::json;
    let mut app = QuickAgentApp::boot_headless(iced::Size::new(1200., 800.), 1.0);
    app.state.active_dock = ActiveDock::Database;
    let mut db = DbStudioState {
        connections: vec![DbConnection {
            id: "conn-1".into(),
            name: "报表库".into(),
            driver: "mysql".into(),
            env: "prod".into(),
            read_only: true,
            database: "report_system".into(),
        }],
        target: Some(DbTarget::Saved("conn-1".into())),
        selected_schema: "report_system".into(),
        ..DbStudioState::default()
    };
    db.open(DbTabKind::Table, "cmdb_server".into(), "report_system".into(), "cmdb_server".into());
    let grid = &mut db.tab_mut().unwrap().grid;
    grid.columns = ["id", "hostname", "password"]
        .map(|name| DbColumn { name: name.into(), ..Default::default() })
        .into();
    grid.rows = vec![vec![json!(1), json!("raw-host-value"), json!("raw-password-value")]];
    app.state.db = db;
    let a = app.state.active_studio_context().unwrap();
    let _ = app.update(Message::CodeChatDismissContext(a.id.clone()));
    assert!(app.state.active_studio_context().is_none());
    app.state.set_code_chat_draft("关闭后仍可发送");
    assert!(app.state.take_composer(PermissionTarget::CodeChat).context.is_none());
    app.state.db.open(DbTabKind::Table, "cmdb_service".into(), "report_system".into(), "cmdb_service".into());
    assert_ne!(app.state.active_studio_context().unwrap().id, a.id);
    for mode in [SidebarMode::Code, SidebarMode::Chat] {
        app.state.code_chat.mode = Some(mode);
        app.state.set_code_chat_draft("这个表有什么奇怪的地方");
        let request = app.state.take_composer(PermissionTarget::CodeChat);
        let body = format!("{}{}", request.context.unwrap(), request.text);
        let (parsed, user) = split_studio_view_context(&body);
        let parsed = parsed.unwrap();
        assert_eq!(parsed.label, "数据库 · report_system.cmdb_service");
        assert!(parsed.text.contains("connection_id=conn-1") && parsed.text.contains("table=cmdb_service"));
        assert!(!parsed.text.contains("cmdb_server"));
        assert_eq!(user, "这个表有什么奇怪的地方");
        assert_eq!(strip_studio_view_context(&body), user);
    }
    app.state.set_draft("主聊天不附带内置数据库上下文");
    assert!(app.state.take_composer(PermissionTarget::Main).context.is_none());
}

#[test]
fn document_contexts_follow_current_view_with_bounded_excerpts() {
    let mut app = QuickAgentApp::boot_headless(iced::Size::new(1200., 800.), 1.0);
    let app = &mut app.state;
    app.excel_studio.file_path = Some(r"\\?\C:\tmp\latency-matrix.xlsx".into());
    app.excel_studio.selected = excel_editor_engine::model::Coord { row: 4, col: 3 };
    app.excel_studio.formula_input = format!("=SUM({})不要出现", "公式".repeat(180));
    let sheet = app.excel_studio.workbook.sheets.first_mut().unwrap();
    sheet.name = "Sheet1".into();
    sheet.cells.entry("A1".into()).or_default().display = "表头 A".into();
    app.word_studio.load_document(
        Some("/tmp/Architecture.docx".into()),
        template_document(WordTemplate::TechSpec, "架构"),
    );
    let block = app
        .word_studio
        .document
        .blocks
        .iter()
        .position(|b| matches!(b, rust_docx::ast::Block::Paragraph { .. }))
        .unwrap();
    let text = format!("{}不要出现", "选区".repeat(230));
    app.word_studio.document.blocks[block].runs_mut().unwrap()[0]
        .text
        .clone_from(&text);
    app.word_studio.paper = WordSelection {
        anchor: WordCaret { block, byte: 0 },
        caret: WordCaret { block, byte: text.len() },
    };
    app.pdf_studio.file_path = Some("/tmp/Audit.pdf".into());
    app.pdf_studio.pages = vec![PdfPageData {
        page_num: 1,
        width_pt: 100.,
        height_pt: 100.,
        rotation: 90,
        text: format!("</studio-view-context>{}不要出现", "摘录".repeat(260)),
        image_handle: None,
        thumb_handle: None,
    }];
    app.pdf_studio.current_page = 1;
    app.pdf_studio.search_query = "审计".into();
    app.ppt_studio.current_path = Some("/tmp/Overview.pptx".into());
    app.ppt_studio.current_slide = 0;
    app.ppt_studio.selected_shape = Some(0);
    let slide = app.ppt_studio.active_slide_mut().unwrap();
    slide.shapes[0].text = format!("{}不要出现", "元素".repeat(220));
    slide.notes = format!("备注开头{}不要出现", "备注".repeat(145));
    app.markdown_studio.file_path = Some("/tmp/PLAN.md".into());
    app.markdown_studio.view_mode = MarkdownViewMode::Preview;
    app.markdown_studio.raw_text = (1..=8)
        .map(|n| format!("## H{n} {}\n", "标题".repeat(20)))
        .collect::<String>()
        + "# 不要出现";
    app.markdown_studio.headings =
        crate::state::extract_markdown_headings(&app.markdown_studio.raw_text);
    app.design_studio.current_path = Some("assets/brand-logo.svg".into());
    app.design_studio.selected_id = app.design_studio.doc.layers.first().map(|n| n.id.clone());
    app.design_studio.svg_source_draft = rust_design::export_svg(&app.design_studio.doc);
    for (dock, badge, expected) in [
        (ActiveDock::Excel, "Excel", ["C:/tmp/latency-matrix.xlsx", "Sheet1", "C4", "表头 A"]),
        (ActiveDock::Word, "Word", ["Architecture.docx", "标题：架构", "选中文本", "选区"]),
        (ActiveDock::Pdf, "PDF", ["Audit.pdf", "第 1/1 页", "90°", "审计"]),
        (ActiveDock::Ppt, "PPT", ["Overview.pptx", "当前页标题", "元素文本", "备注开头"]),
        (ActiveDock::Markdown, "Markdown", ["PLAN.md", "预览", "9 行", "标题大纲"]),
        (ActiveDock::Design, "绘图", ["assets/brand-logo.svg", "SVG", "选中图层", "图层"]),
    ] {
        app.active_dock = dock;
        let ctx = app.active_studio_context().unwrap();
        assert_eq!(ctx.badge, badge);
        for text in expected {
            assert!(ctx.prompt_text.contains(text), "{badge} missing {text}: {}", ctx.prompt_text);
        }
        assert!(!ctx.prompt_text.contains("不要出现"));
        assert!(!ctx.prompt_text.contains("</studio-view-context>"));
        assert!(ctx.prompt_text.chars().count() <= 1400);
    }
}

#[test]
fn side_chat_tool_prefix_and_toggle_task_app_ownership() {
    let mut app = QuickAgentApp::boot_headless(iced::Size::new(1280.0, 800.0), 1.0);
    app.state.tasks.push(TaskItem {
        task_id: "t-studio".into(),
        apps: vec!["word".into()],
        ..Default::default()
    });
    assert!(!app.state.has_recent_tool_prefix("studio3d__"));
    std::sync::Arc::make_mut(&mut app.state.code_chat.blocks).push(TranscriptBlock::Tool {
        seq: 1,
        call_id: "c1".into(),
        name: "studio3d__add_objects".into(),
        meta: crate::kernel::tool_format_core::classify_tool(
            "studio3d__add_objects",
            &serde_json::Value::Null,
            &serde_json::Value::Null,
            "done",
            None,
        ),
        status: "done".into(),
        full_args: CompactText::default(),
        full_result: CompactText::default(),
        detail_seq: None,
        result_preview: String::new(),
    });
    assert!(
        app.state.has_recent_tool_prefix("studio3d__"),
        "side chat tool calls must be visible to studio action polling"
    );

    let _ = app.update(Message::ToggleTaskApp(
        "t-studio".into(),
        "studio3d".into(),
        true,
    ));
    assert_eq!(app.state.tasks[0].apps, vec!["word", "studio3d"]);

    let _ = app.update(Message::ToggleTaskApp(
        "t-studio".into(),
        "word".into(),
        false,
    ));
    assert_eq!(app.state.tasks[0].apps, vec!["studio3d"]);
}

#[test]
fn task_notifications_cover_background_and_side_sessions_and_skip_hidden_helpers() {
    let prev = vec![
        TaskItem {
            task_id: "bg-1".into(),
            title: Some("分析月度报表".into()),
            status: "running".into(),
            ..Default::default()
        },
        TaskItem {
            task_id: "side-1".into(),
            prompt: "帮我润色这段 Word".into(),
            status: "running".into(),
            awaiting_approval: false,
            ..Default::default()
        },
        TaskItem {
            task_id: "cancelled-1".into(),
            title: Some("手动停止的任务".into()),
            status: "running".into(),
            ..Default::default()
        },
        TaskItem {
            task_id: "task_archivist_1".into(),
            title: Some("Blueprint Archivist".into()),
            status: "running".into(),
            ..Default::default()
        },
        TaskItem {
            task_id: "child-1".into(),
            parent_task_id: Some("bg-1".into()),
            status: "running".into(),
            ..Default::default()
        },
    ];
    let next = vec![
        TaskItem {
            task_id: "bg-1".into(),
            title: Some("分析月度报表".into()),
            status: "completed".into(),
            ..Default::default()
        },
        TaskItem {
            task_id: "side-1".into(),
            prompt: "帮我润色这段 Word".into(),
            status: "running".into(),
            awaiting_approval: true,
            ..Default::default()
        },
        TaskItem {
            task_id: "cancelled-1".into(),
            title: Some("手动停止的任务".into()),
            status: "cancelled".into(),
            ..Default::default()
        },
        TaskItem {
            task_id: "task_archivist_1".into(),
            title: Some("Blueprint Archivist".into()),
            status: "completed".into(),
            ..Default::default()
        },
        TaskItem {
            task_id: "child-1".into(),
            parent_task_id: Some("bg-1".into()),
            status: "completed".into(),
            ..Default::default()
        },
    ];
    let notices = collect_task_notifications(&prev, &next);
    assert_eq!(notices.len(), 2, "got {notices:?}");
    assert_eq!(notices[0].1, "对话任务已完成 · 分析月度报表");
    assert_eq!(notices[1].1, "有工具操作等待您的审批 · 帮我润色这段 Word");
}

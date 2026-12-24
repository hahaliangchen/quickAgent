use super::*;
use std::sync::Arc;



#[test]
fn studio3d_pointer_drag_numeric_entry_and_api_undo_share_the_document() {
    use crate::state::{Message, Studio3DMessage};
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(Size::new(1530., 970.), 1.0, Some("tiny-skia"), None, 0).await.unwrap();
        let _ = session.app.update(Message::OpenStudioHome("studio3d".into()));
        let _ = session.app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let st = &mut session.app.state.studio3d;
        st.scene.camera.target = [0., 0.5, 0.];
        st.scene.camera.yaw_deg = 0.;
        st.scene.camera.pitch_deg = 0.;
        let camera = st.scene.camera;
        let depth = st.undo_stack.len();
        let top = session.find_text_nodes("对象 /", false).remove(0);
        let bottom = session.find_text_nodes("Esc 取消", false).remove(0);
        let first_x = session.find_text_nodes("X", true).remove(0);
        // Position the camera target in the image center; grab the middle of the X shaft.
        let center_x = (top.x - 22. + first_x.cx - 37.) / 2.;
        let center_y = (top.cy + bottom.cy) / 2.;
        session.exec_action(HeadlessAction::Drag {
            from_x: center_x + 40., from_y: center_y,
            to_x: center_x + 85., to_y: center_y,
        }).await.unwrap();
        let st = &mut session.app.state.studio3d;
        assert_eq!(st.scene.camera, camera, "dragging an axis must not orbit");
        assert_eq!(st.undo_stack.len(), depth + 1, "six mouse moves should only commit once");
        assert!(st.preview.is_empty());
        let dragged = st.scene.selected_node().unwrap().transform.position[0];
        assert!(dragged > 0.0);
        session.exec_action(HeadlessAction::Click { x:first_x.cx + 60., y:first_x.cy, button:None }).await.unwrap();
        let key = |key: &str, command| HeadlessAction::Key {
            key:key.into(), ctrl:command && !cfg!(target_os="macos"), logo:command && cfg!(target_os="macos"),
            alt:false, shift:false,
        };
        session.exec_action(key("a", true)).await.unwrap();
        session.exec_action(HeadlessAction::Type { text:"0.625".into() }).await.unwrap();
        session.exec_action(key("Enter", false)).await.unwrap();
        let st = &mut session.app.state.studio3d;
        assert_eq!(st.scene.selected_node().unwrap().transform.position[0], 0.625);
        assert_eq!(st.undo_stack.len(), depth + 2);
        let request = serde_json::json!({"expected_revision":st.edit_revision,"commands":[{"op":"undo"}]});
        st.agent_tool("studio3d__edit", request).unwrap();
        assert_eq!(st.scene.selected_node().unwrap().transform.position[0], dragged);
    });
}

#[test]
fn studio3d_mesh_pointer_and_agent_share_element_ids() {
    use crate::state::{Message, Studio3DMessage};
    use qa_3d_core::{Edit, Element};
    use serde_json::json;
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(Size::new(1530., 970.), 1.0, Some("tiny-skia"), None, 0).await.unwrap();
        let _ = session.app.update(Message::OpenStudioHome("studio3d".into()));
        let _ = session.app.update(Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())));
        let st = &mut session.app.state.studio3d;
        st.scene.camera.target = [0., 0.5, 0.];
        st.scene.camera.yaw_deg = 0.;
        st.scene.camera.pitch_deg = 0.;
        st.edit(&[Edit::RemoveModifier { index: 0 }]).unwrap();
        let depth = st.undo_stack.len();
        let first_x = session.find_text_nodes("X", true).remove(0);
        session.app.state.studio3d.edit(&[Edit::MeshMode { mode: Some(Element::Face) }]).unwrap();
        let top = session.find_text_nodes("对象 /", false).remove(0);
        let bottom = session.find_text_nodes("Esc 取消", false).remove(0);
        let x = (top.x - 22. + first_x.cx - 37.) / 2.;
        let y = (top.cy + bottom.cy) / 2.;
        session.exec_action(HeadlessAction::Click { x: x+22., y: y+20., button: None }).await.unwrap();
        let st = &mut session.app.state.studio3d;
        let view = st.agent_tool("studio3d__get_scene", json!({})).unwrap();
        assert_eq!(view["mesh_edit"]["selected"], json!([0]));
        let req = json!({"expected_revision": st.edit_revision, "commands":[{"op":"expand_elements"}]});
        st.agent_tool("studio3d__edit", req).unwrap();
        assert_eq!(st.undo_stack.len(), depth);
        session.exec_action(HeadlessAction::Drag {
            from_x: x+38., from_y: y, to_x: x+60., to_y: y,
        }).await.unwrap();
        let st = &mut session.app.state.studio3d;
        assert_eq!(st.undo_stack.len(), depth+1);
        assert!(!st.dragging());
        assert_eq!(st.scene.nodes[0].transform.position, [0., 0.5, 0.]);
        assert!(st.scene.nodes[0].mesh.vertices[0].pos[0] > -0.5);
        let req = json!({"expected_revision": st.edit_revision, "commands":[{"op":"undo"}]});
        st.agent_tool("studio3d__edit", req).unwrap();
        assert_eq!(st.scene.nodes[0].mesh.vertices[0].pos[0], -0.5);
        assert_eq!(st.scene.mesh_edit.as_ref().unwrap().ids.len(), 2);
    });
}

#[test]
fn preview_fallback_directory_links_skip_the_document_tab() {
    use crate::state::Message;
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1360.0, 840.0), 1.0, Some("tiny-skia"), None, 0,
        ).await.unwrap();
        let root = tempfile::tempdir().unwrap();
        let folder = "dist/blueprint/QuickAgent-0.2.1-Linux-x86_64";
        std::fs::create_dir_all(root.path().join(folder)).unwrap();
        std::fs::create_dir(root.path().join("资料.pdf")).unwrap();
        session.app.state.active_task_id = None;
        session.app.state.selected_workspace = Some(root.path().to_string_lossy().into_owned());
        let count = session.app.state.open_preview_tabs.len();
        for target in [format!("{folder}/"), folder.to_owned(), "资料.pdf".to_owned()] {
            // Drop the returned task: verify routing without launching an external GUI.
            let action = session.app.update(Message::OpenLink(target));
            assert_eq!(session.app.state.open_preview_tabs.len(), count);
            assert!(action.units() > 0);
        }
    });
}

#[test]
fn preview_fallback_handles_binary_text_and_workspace_paths() {
    use crate::kernel::{WorkspaceDoc, parse_local_file_link, reveal_workspace_entry};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let folder = dir.path().join("dist");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("包.deb"), b"!<arch>\n\0\xff").unwrap();
    let link = parse_local_file_link(r"\\?\C:\项目\dist\包.deb", "C:/项目").unwrap();
    assert_eq!(link.path, "dist/包.deb");
    let binary = WorkspaceDoc::local_preview(root, r"dist\包.deb").unwrap();
    assert!(binary.binary && !binary.editable && binary.text.is_empty());
    assert_eq!(binary.bytes, 10);
    assert!(WorkspaceDoc::local_preview(root, "dist/missing").is_err());
    assert!(reveal_workspace_entry(root, "../outside.deb").is_err());

    let text = folder.join("notes.unknown");
    std::fs::write(&text, "说明\r\n").unwrap();
    let doc = WorkspaceDoc::local_preview(root, "dist/notes.unknown").unwrap();
    assert!(doc.editable && !doc.binary && !doc.truncated);
    assert_eq!(doc.text, "说明\r\n");
    assert_eq!(doc.line_ending, "crlf");
    let prefix = "a".repeat(512 * 1024 - 1);
    std::fs::write(&text, format!("{prefix}中")).unwrap();
    let doc = WorkspaceDoc::local_preview(root, "dist/notes.unknown").unwrap();
    assert!(doc.truncated && !doc.editable && !doc.binary);
    assert_eq!(doc.text, prefix);
}

#[test]
fn preview_fallback_shows_file_manager_only_for_unavailable_content() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1360.0, 840.0), 1.0, Some("tiny-skia"), None, 0,
        ).await.unwrap();
        session.exec_action(HeadlessAction::State { name: "right_preview_editor".into() }).await.unwrap();
        let label = "在系统文件管理器中显示";
        assert!(session.find_text_nodes(label, true).is_empty());
        let tab = session.app.state.active_preview_tab_mut().unwrap();
        tab.path = "dist/arcade/quickagent_0.2.1_amd64.deb".into();
        let doc = tab.doc.as_mut().unwrap();
        doc.binary = true;
        doc.editable = false;
        doc.bytes = 89_377_098;
        for overview in [false, true] {
            session.app.state.editor_overview = overview;
            assert_eq!(session.find_text_nodes(label, true).len(), 1);
            assert!(!session.find_text_nodes("85.2 MB", false).is_empty());
        }
        let tab = session.app.state.active_preview_tab_mut().unwrap();
        tab.doc = None;
        tab.error = Some("读取失败".into());
        assert_eq!(session.find_text_nodes(label, true).len(), 1);
        assert!(!session.find_text_nodes("读取失败", true).is_empty());
    });
}

#[test]
fn settings_model_cards_discover_and_save_only_selected_models() {
    use crate::state::{ModelDiscovery, ProviderField};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (expected, response) in [
            ("POST /agent/settings/discover", json!({"models":["gpt-4.1", "not-picked", "gpt-4.1"]})),
            ("PUT /agent/settings/data", json!(null)),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            assert!(header.starts_with(expected));
            let mut length = 0;
            loop {
                header.clear();
                assert_ne!(reader.read_line(&mut header).unwrap(), 0);
                if header == "\r\n" {
                    break;
                }
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            let response = if response.is_null() {
                assert_eq!(body["providers"][0]["models"], json!(["gpt-4.1"]));
                assert_eq!(body["orchestrator_model"], "gpt-4.1");
                body
            } else {
                assert_eq!(body, json!({
                    "id":"example", "url":"https://changed.example.test/v1", "api_type":"openai-responses", "api_key":"test-key",
                }));
                response
            }.to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
        }
    });

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(Size::new(1200.0, 950.0), 1.0, Some("tiny-skia"), None, 2000).await.unwrap();
        session.exec_action(HeadlessAction::State { name: "settings_model_directory".into() }).await.unwrap();
        let client = KernelClient::test_client_at(&base_url);
        session.app.state.client = Some(Arc::new(client));

        let _ = session.app.update(Message::SettingsProviderField(0, ProviderField::Url, "https://changed.example.test/v1".into()));
        assert!(session.app.state.settings_draft.providers[0].models.is_empty());
        let _ = session.app.update(Message::SettingsProviderField(0, ProviderField::ApiKey, "test-key".into()));
        let _ = session.app.update(Message::SettingsModelsDiscovered(0, 0, Ok(vec!["stale".into()])));
        assert!(matches!(session.app.state.settings_draft.providers[0].model_discovery, ModelDiscovery::Idle));
        session.exec_action(HeadlessAction::ClickText { text: "从端点拉取".into(), index: 0, exact: true }).await.unwrap();
        assert!(matches!(&session.app.state.settings_draft.providers[0].model_discovery, ModelDiscovery::Ready(ids) if ids == &["gpt-4.1", "not-picked"]));
        session.exec_action(HeadlessAction::ClickText { text: "gpt-4.1".into(), index: 0, exact: true }).await.unwrap();
        assert_eq!(session.app.state.settings_draft.providers[0].models, ["gpt-4.1"]);
        session.exec_action(HeadlessAction::ClickText { text: "保存设置".into(), index: 0, exact: true }).await.unwrap();
        assert!(!session.app.state.settings_draft.dirty);
    });
    server.join().unwrap();
}

#[test]
fn git_workbench_resizes_and_opens_diff_only_for_a_file() {
    use crate::kernel::{GitCommitDetail, GitCommitEntry, GitSnapshot};

    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1440.0, 900.0), 1.0, Some("tiny-skia"), None, 0,
        ).await.unwrap();
        let state = &mut session.app.state;
        state.active_dock = ActiveDock::Git;
        state.git.workspace = state.active_workspace();
        state.git.snapshot = Some(GitSnapshot {
            branch: "main".into(),
            commits: vec![GitCommitEntry {
                full_hash: "abc123456".into(),
                hash: "abc1234".into(),
                subject: "提交标题".into(),
                message: "提交标题\n\n完整提交说明".into(),
                on_upstream: true,
                ..GitCommitEntry::default()
            }],
            ..GitSnapshot::default()
        });
        fn node(session: &mut HeadlessSession, id: &str) -> Option<TreeNode> {
            session.collect_tree().into_iter().find(|n| n.id.as_deref().is_some_and(|actual| actual.contains(id)))
        }
        assert!(node(&mut session, "git-close-diff").is_none());
        let working = node(&mut session, "git-working-changes").unwrap();
        let history = node(&mut session, "git-commit-history").unwrap();
        let grip_y = (working.y + working.height + history.y) / 2.0;
        session.exec_action(HeadlessAction::Drag {
            from_x: working.cx, from_y: grip_y, to_x: working.cx, to_y: grip_y + 60.0,
        }).await.unwrap();
        assert!(node(&mut session, "git-working-changes").unwrap().height > working.height + 40.0);
        assert!(node(&mut session, "git-commit-history").unwrap().height < history.height - 40.0);

        let revision = session.app.state.git.selection_revision;
        let ws = session.app.state.active_workspace();
        let _ = session.app.update(Message::GitCommitDetailLoaded(revision, ws.clone(), Ok(GitCommitDetail {
            hash: "abc123456".into(),
            files: vec![("changed.txt".into(), 1, 0)],
            ..GitCommitDetail::default()
        })));
        assert!(node(&mut session, "git-close-diff").is_none());
        assert!(session.app.state.git.selected_commit.is_some());
        session.exec_action(HeadlessAction::ClickText {
            text: "changed.txt".into(), index: 0, exact: true,
        }).await.unwrap();
        let close = node(&mut session, "git-close-diff").unwrap();
        let revision = session.app.state.git.selection_revision;
        session.exec_action(HeadlessAction::Click { x: close.cx, y: close.cy, button: None }).await.unwrap();
        let _ = session.app.update(Message::GitDiffLoaded(revision, ws, "+stale result".into()));
        assert!(node(&mut session, "git-close-diff").is_none());
        assert!(session.app.state.git.active_diff_text.is_empty());
    });
}

#[test]
fn db_studio_index_designer_builds_a_structured_batch() {
    use crate::state::{DbMessage,DbStudioOp};
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session=HeadlessSession::new(Size::new(1440.,900.),1.,Some("tiny-skia"),None,0).await.unwrap();
        session.exec_action(HeadlessAction::State{name:"db_studio".into()}).await.unwrap();
        for label in ["SQL 查询","sys_config · 结构","新建索引"] {
            session.exec_action(HeadlessAction::ClickText{text:label.into(),index:0,exact:true}).await.unwrap();
            if label=="SQL 查询" { assert!(!session.find_text_nodes("执行全部",true).is_empty()); }
        }
        assert!(!session.find_text_nodes("预览变更",true).is_empty());
        for op in [DbStudioOp::Name("uk_name".into()),DbStudioOp::Flag(true),DbStudioOp::Pick("config_name".into()),DbStudioOp::AddItem,
                   DbStudioOp::Name("ix_value".into()),DbStudioOp::Pick("config_value".into()),DbStudioOp::Pick("config_id".into())] {
            let _=session.app.update(crate::state::Message::Db(DbMessage::Studio(op)));
        }
        let intent=session.app.state.db.designer.as_ref().unwrap().intent().unwrap();
        assert_eq!(intent["indexes"][0]["unique"],true);
        assert_eq!(intent["indexes"][1]["columns"],serde_json::json!(["config_value","config_id"]));
        assert!(intent.get("sql").is_none());
    });
}

#[test]
fn db_studio_drags_selects_copies_and_previews() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        use crate::state::{DbSelection, DbTabKind};

        let mut session = HeadlessSession::new(
            Size::new(1440.0, 900.0), 1.0, Some("tiny-skia"), None, 0,
        ).await.unwrap();
        session.exec_action(HeadlessAction::State { name: "db_studio".into() }).await.unwrap();
        fn node(session: &mut HeadlessSession, id: &str) -> TreeNode {
            session.collect_tree().into_iter().find(|n| n.id.as_deref()
                .is_some_and(|actual| actual.contains(id))).unwrap_or_else(|| panic!("missing {id}"))
        }
        async fn click(session: &mut HeadlessSession, text: &str, index: usize) {
            session.exec_action(HeadlessAction::ClickText { text: text.into(), index, exact: true }).await.unwrap();
        }
        async fn drag(session: &mut HeadlessSession, x: f32, y: f32, dx: f32, dy: f32) {
            session.exec_action(HeadlessAction::Drag {
                from_x: x, from_y: y, to_x: x + dx, to_y: y + dy,
            }).await.unwrap();
        }
        let grip = node(&mut session, "db-col-handle-1");
        let before = session.app.state.db.tab().unwrap().grid.col_widths[1];
        drag(&mut session, grip.cx, grip.cy, 55.0, 0.0).await;
        assert_eq!(session.app.state.db.tab().unwrap().grid.col_widths[1], before + 55.0);
        let grip = node(&mut session, "db-row-handle-0");
        drag(&mut session, grip.cx, grip.cy, 0.0, 18.0).await;
        assert_eq!(session.app.state.db.tab().unwrap().grid.row_height, 50.0);
        click(&mut session, "宽松 48", 0).await;
        assert_eq!(session.app.state.db.tab().unwrap().grid.row_height, 48.0);

        let label = session.find_text_nodes("QuickAgent", true).into_iter().next().unwrap();
        // The ASCII sample has ten glyphs; stop at the fifth glyph boundary.
        drag(&mut session, label.x + 0.5, label.cy, label.width * 0.49, 0.0).await;
        session.exec_action(HeadlessAction::Key {
            key: "c".into(), ctrl: !cfg!(target_os = "macos"), logo: cfg!(target_os = "macos"),
            shift: false, alt: false,
        }).await.unwrap();
        assert_eq!(crate::widgets::recent_internal_clipboard_copy().as_deref(), Some("Quick"));
        assert_eq!(session.app.state.db.tab().unwrap().grid.selection, Some(DbSelection::Cell(1, 2)));

        let header = node(&mut session, "db-col-handle-1");
        let body = node(&mut session, "db-vertical-1");
        session.exec_action(HeadlessAction::Scroll {
            x: body.x + 50.0, y: body.y + 50.0, dx: 0.0, dy: -210.0,
        }).await.unwrap();
        assert!(node(&mut session, "db-vertical-1").scroll_y.unwrap() > 0.0);
        assert_eq!(node(&mut session, "db-col-handle-1").y, header.y);

        click(&mut session, "SQL 查询", 0).await;
        assert_eq!(session.app.state.db.tab().unwrap().kind, DbTabKind::Sql);
        assert!(session.app.state.db.tab().unwrap().sql.text().contains("ORDER BY config_id"));
        click(&mut session, "sys_config · 结构", 0).await;
        assert_eq!(session.app.state.db.tab().unwrap().kind, DbTabKind::Structure);
        assert!(!session.find_text_nodes("建表 DDL", true).is_empty());
        click(&mut session, "sys_config", 1).await;
        assert_eq!(session.app.state.db.tab().unwrap().kind, DbTabKind::Table);
        click(&mut session, "编辑值", 0).await;
        assert!(session.app.state.db.tab().unwrap().grid.editing.is_some());
        click(&mut session, "设为 NULL", 0).await;
        click(&mut session, "提交更改 (1)", 0).await;
        assert!(!session.find_text_nodes("事务预览", true).is_empty());
        let commit = session.app.state.db.commit.as_ref().unwrap();
        assert!(commit.prod && !commit.confirmed);
        assert_eq!(commit.patches.len(), 1);
        let patch = &commit.patches[0];
        assert_eq!(patch.keys["config_id"], serde_json::json!(2));
        assert_eq!(patch.column, "config_value");
        assert_eq!(patch.previous, serde_json::json!("QuickAgent"));
        assert!(patch.value.is_null());
    });
}

#[test]
fn visual_reasoning_renders_markdown_and_opens_one_thumbnail() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1440.0, 900.0), 1.0, Some("tiny-skia"), None, 0,
        ).await.unwrap();
        session.exec_action(HeadlessAction::State { name: "chat_visual_reasoning".into() })
            .await.unwrap();
        let nodes = session.collect_tree();
        let find = |label| nodes.iter().find(|node| node.text.as_deref() == Some(label)).unwrap();
        assert!(find("Inspecting UI API content").y < find("Searching response handlers").y);
        assert!(!nodes.iter().any(|node| node.text.as_deref() == Some("加载图片…")));
        let thumbnail = |node: &&TreeNode| node.id.as_deref()
            .is_some_and(|id| id.contains("visual-evidence-thumbnail"));
        let thumbs: Vec<_> = nodes.iter().filter(thumbnail).collect();
        assert_eq!(thumbs.len(), 1);
        assert!(thumbs[0].y > find("分析了图片").y);
        session.exec_action(HeadlessAction::Click {
            x: thumbs[0].cx, y: thumbs[0].cy, button: None,
        }).await.unwrap();
        let lightbox = session.app.state.lightbox.take().expect("thumbnail opens lightbox");
        assert_eq!(lightbox.items[0].title, "preview.png");
        let _ = session.app.update(Message::ToggleProcessExpand(2));
        assert_eq!(session.collect_tree().iter().filter(thumbnail).count(), 1);
    });
}

#[test]
fn settings_modal_blocks_clicks_on_covered_thumbnail() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1440.0, 900.0), 1.0, Some("tiny-skia"), None, 80,
        ).await.unwrap();
        session.exec_action(HeadlessAction::State { name: "chat_visual_reasoning".into() })
            .await.unwrap();
        let thumb = session.collect_tree().into_iter().find(|node| {
            node.id.as_deref().is_some_and(|id| id.contains("visual-evidence-thumbnail"))
        }).expect("fixture thumbnail");

        session.exec_action(HeadlessAction::Modal { name: Some("settings".into()) })
            .await.unwrap();
        session.perform_click(Point::new(thumb.cx, thumb.cy), mouse::Button::Left).await;
        assert_eq!(session.app.state.active_modal, Some(ModalKind::Settings));
        assert!(session.app.state.lightbox.is_none(), "click reached the covered thumbnail");

        session.exec_action(HeadlessAction::ClickText {
            text: "模型与提供商".into(), index: 0, exact: true,
        }).await.unwrap();
        assert!(session.app.state.settings_tab == crate::state::SettingsTab::Models);

        session.exec_action(HeadlessAction::Modal { name: None }).await.unwrap();
        session.perform_click(Point::new(thumb.cx, thumb.cy), mouse::Button::Left).await;
        assert_eq!(session.app.state.lightbox.as_ref().unwrap().items[0].title, "preview.png");
    });
}

// Headless sessions share the process-wide text selection and clipboard mirror.
pub(super) static UI_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn ssh_ai_terminal_drags_and_copies_colored_output_across_lines() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1440.0, 900.0), 1.0, Some("tiny-skia"), None, 0,
        ).await.unwrap();
        session.exec_action(HeadlessAction::State { name: "ssh_ai_terminal".into() }).await.unwrap();
        let nodes = session.collect_tree();
        assert!(nodes.iter().any(|n| n.text.as_deref() == Some("➜ prod-gpu-201 /srv/rag-go git:(main) ✗ ❯")));
        let script = nodes.iter().find(|n| {
            n.text.as_deref().is_some_and(|s| s.starts_with("target=notes.txt\nif"))
        }).unwrap();
        session.exec_action(HeadlessAction::Drag {
            from_x: script.x + 18.0,
            from_y: script.y + script.height - 8.0,
            to_x: script.x + 0.5,
            to_y: script.y + 8.0,
        }).await.unwrap();
        session.exec_action(HeadlessAction::Key {
            key: "c".into(), ctrl: !cfg!(target_os = "macos"), logo: cfg!(target_os = "macos"),
            shift: false, alt: false,
        }).await.unwrap();
        assert_eq!(crate::widgets::recent_internal_clipboard_copy().as_deref(), script.text.as_deref(), "{script:?}");
        let output = nodes.iter().find(|n| {
            n.text.as_deref().is_some_and(|s| s.starts_with("M src/main.rs"))
        }).unwrap();
        session.exec_action(HeadlessAction::Drag {
            from_x: output.x + 0.5,
            from_y: output.y + 8.0,
            to_x: output.x + output.width - 0.5,
            to_y: output.y + output.height - 8.0,
        }).await.unwrap();
        session.exec_action(HeadlessAction::Key {
            key: "c".into(), ctrl: !cfg!(target_os = "macos"), logo: cfg!(target_os = "macos"),
            shift: false, alt: false,
        }).await.unwrap();
        assert_eq!(
            crate::widgets::recent_internal_clipboard_copy().as_deref(),
            Some(" M src/main.rs\n\n?? notes.txt\nwarning: sample output"),
        );
        session.exec_action(HeadlessAction::ClickText {
            text: "✦ 彩色提示符已启用".into(), index: 0, exact: true,
        }).await.unwrap();
        assert!(session.collect_tree().iter().any(|n| n.text.as_deref() == Some("prod-gpu-201:/srv/rag-go$")));
    });
}

#[test]
fn parses_cli_flags_and_action_scripts() {
    let args: Vec<String> = vec![
        "--headless",
        "--state",
        "tool_json_and_table",
        "--theme",
        "dark",
        "--size",
        "1280x720",
        "--scale",
        "1.5",
        "--crop",
        "10,20,300,200",
        "--zoom",
        "2",
        "--out",
        "out.png",
        "--dump-tree",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert!(should_intercept(&args));
    let cfg = parse_cli_args(&args).unwrap();
    assert_eq!(cfg.state.as_deref(), Some("tool_json_and_table"));
    assert_eq!(cfg.theme.as_deref(), Some("dark"));
    assert_eq!(cfg.size, Some(Size::new(1280.0, 720.0)));
    assert!((cfg.scale - 1.5).abs() < 0.001);
    assert_eq!(cfg.crop, Some([10.0, 20.0, 300.0, 200.0]));
    assert_eq!(cfg.zoom, 2);
    assert!(cfg.dump_tree);

    let json_arr = r#"[
        {"op":"state","name":"hero"},
        {"op":"click_text","text":"新会话"},
        {"op":"screenshot","out":"hero.png","zoom":2}
    ]"#;
    let parsed = parse_action_script(json_arr).unwrap();
    assert_eq!(parsed.len(), 3);

    let jsonl = "{\"op\":\"dock\",\"name\":\"git\"}\n{\"op\":\"dump_tree\"}\n";
    let parsed_jsonl = parse_action_script(jsonl).unwrap();
    assert_eq!(parsed_jsonl.len(), 2);
}

#[test]
fn crop_and_zoom_rgba_preserve_exact_pixels() {
    // 2x2 image: TL=red, TR=green, BL=blue, BR=white
    let src = vec![
        255, 0, 0, 255, 0, 255, 0, 255, // row 0
        0, 0, 255, 255, 255, 255, 255, 255, // row 1
    ];
    let (cw, ch, cropped) = crop_rgba(&src, 2, 2, 1, 0, 1, 2);
    assert_eq!((cw, ch), (1, 2));
    assert_eq!(&cropped[0..4], &[0, 255, 0, 255]);
    assert_eq!(&cropped[4..8], &[255, 255, 255, 255]);

    let (zw, zh, zoomed) = zoom_rgba_nearest(&cropped, cw, ch, 2);
    assert_eq!((zw, zh), (2, 4));
    // Top-left 2x2 block is green
    assert_eq!(&zoomed[0..4], &[0, 255, 0, 255]);
    assert_eq!(&zoomed[4..8], &[0, 255, 0, 255]);
    // Bottom-right pixel is white
    let last = zoomed.len() - 4;
    assert_eq!(&zoomed[last..], &[255, 255, 255, 255]);
}

#[test]
fn disclosure_preserves_the_reading_offset_and_only_upward_scroll_loads_history() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1320.0, 800.0), 1.0, Some("tiny-skia"), None, 220,
        ).await.unwrap();
        async fn reset(session: &mut HeadlessSession) {
            session.exec_action(HeadlessAction::State { name: "chat_disclosure_anchor".into() }).await.unwrap();
        }
        fn layout(session: &mut HeadlessSession) -> (TreeNode, TreeNode) {
            let nodes = session.collect_tree();
            let by_id = |id: &str| nodes.iter().find(|node| {
                node.id.as_deref().is_some_and(|value| value.contains(id))
            }).unwrap().clone();
            (by_id("chat_stream_scroll"), by_id("chat-process-21"))
        }
        async fn wheel(session: &mut HeadlessSession, dy: f32) {
            let (pane, _) = layout(session);
            session.exec_action(HeadlessAction::Scroll { x: pane.x + 90.0, y: pane.y + 240.0, dx: 0.0, dy }).await.unwrap();
        }
        async fn assert_toggle_cycle(session: &mut HeadlessSession) {
            let (pane, header) = layout(session);
            let top = pane.scroll_y.unwrap();
            let anchor_y = header.cy - top;
            let initial_height = pane.content_height.unwrap();
            let history_start = session.app.state.chat_history_start;
            for expanded in [true, false] {
                session.perform_click(Point::new(header.cx, anchor_y), mouse::Button::Left).await;
                let (pane, header) = layout(session);
                assert_eq!(pane.scroll_y, Some(top));
                assert!((header.cy - top - anchor_y).abs() < 0.5);
                if expanded {
                    assert!(pane.content_height.unwrap() > initial_height + 1000.0);
                } else {
                    assert_eq!(pane.content_height, Some(initial_height));
                }
                assert_eq!(session.app.state.chat_history_start, history_start);
            }
        }

        reset(&mut session).await;
        assert_eq!(session.app.state.chat_history_start, Some(16));
        assert_toggle_cycle(&mut session).await;
        wheel(&mut session, -200.0).await;
        assert_eq!(session.app.state.chat_history_start, Some(16));
        assert_toggle_cycle(&mut session).await;
        wheel(&mut session, 160.0).await;
        assert!(session.app.state.chat_history_start.unwrap() < 16);

        reset(&mut session).await;
        assert_eq!(layout(&mut session).0.scroll_y, Some(0.0));
        wheel(&mut session, 40.0).await;
        assert!(session.app.state.chat_history_start.unwrap() < 16);

        // Regression: prepending an earlier server page when `chat_history_start` is ALREADY `0`
        // must keep existing visible messages locked in place instead of jumping to the top of
        // the newly prepended page.
        session.app.state.reset_chat_history();
        session.app.state.active_task_id = Some("paged-session".into());
        session.app.state.hero_mode = false;
        let tail_events: Vec<crate::kernel::AgentEventItem> = (100..124)
            .map(|seq| crate::kernel::AgentEventItem {
                seq,
                time: seq,
                event_type: if seq % 2 == 0 { "user/message" } else { "assistant/message" }.into(),
                data: json!({ "text": format!("TailMarker-{seq}: existing message content line.") }),
            })
            .collect();
        session.app.state.apply_chat_events(tail_events);
        session.app.state.chat_history_start = Some(0);
        session.app.state.chat_has_more_history = true;
        session.app.state.chat_oldest_seq = Some(100);
        session.app.state.chat_scrolled_away = true;
        session.pump_task(
            iced::widget::operation::snap_to(
                crate::views::chat::chat_scroll_id(),
                iced::widget::scrollable::RelativeOffset::END,
            ),
            std::time::Duration::from_millis(200),
        ).await;
        let tree_before = session.collect_tree();
        let pane_before = tree_before
            .iter()
            .find(|n| n.id.as_deref().is_some_and(|v| v.contains("chat_stream_scroll")))
            .expect("chat scroll pane")
            .clone();
        let anchor_before = tree_before
            .iter()
            .find(|n| n.text.as_deref().is_some_and(|t| t.contains("TailMarker-100")))
            .expect("TailMarker-100 visible before prepend")
            .clone();
        let screen_y_before = anchor_before.cy - pane_before.scroll_y.unwrap_or(0.0);

        let older_events: Vec<crate::kernel::AgentEventItem> = (1..25)
            .map(|seq| crate::kernel::AgentEventItem {
                seq,
                time: seq,
                event_type: if seq % 2 == 0 { "user/message" } else { "assistant/message" }.into(),
                data: json!({ "text": format!("OlderPage-{seq}: prepended history block.") }),
            })
            .collect();
        session.app.state.prepend_earlier_chat_events(older_events, false, Some(1));
        assert_eq!(session.app.state.chat_history_start, Some(0));
        assert_eq!(session.app.state.events.head, Some(1));

        let tree_after = session.collect_tree();
        let pane_after = tree_after
            .iter()
            .find(|n| n.id.as_deref().is_some_and(|v| v.contains("chat_stream_scroll")))
            .expect("chat scroll pane after prepend")
            .clone();
        let anchor_after = tree_after
            .iter()
            .find(|n| n.text.as_deref().is_some_and(|t| t.contains("TailMarker-100")))
            .expect("TailMarker-100 still present after prepend")
            .clone();
        let added_h = pane_after.content_height.unwrap() - pane_before.content_height.unwrap();
        assert!(added_h > 400.0, "expected prepended page height > 400px, got {added_h}");
        let scroll_after = pane_after.scroll_y.unwrap_or(0.0);
        assert!(
            scroll_after > 300.0,
            "viewport must NOT jump to top of newly prepended page (scroll_y={scroll_after})"
        );
        let screen_y_after = anchor_after.cy - scroll_after;
        assert!(
            (screen_y_after - screen_y_before).abs() < 2.0,
            "TailMarker-100 screen Y shifted from {screen_y_before} to {screen_y_after}"
        );
    });
}

#[test]
fn follow_up_is_appended_before_the_network_task_runs() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        use crate::state::{PermissionTarget, TranscriptBlock};
        let mut session = HeadlessSession::new(
            Size::new(1320.0, 800.0), 1.0, Some("tiny-skia"), None, 80,
        ).await.unwrap();
        session.app.state.active_task_id = Some("existing".into());
        session.app.state.hero_mode = false;
        let old = crate::kernel::AgentEventItem { seq: 1, time: 0,
            event_type: "user/message".into(), data: json!({"text":"An earlier message"}) };
        session.app.state.apply_chat_events(vec![old.clone()]);
        // Seed a local client without ever polling the returned send task.
        let client = Arc::new(KernelClient::test_client());
        session.app.state.client = Some(client);
        session.app.state.set_draft("Instant follow-up");
        let _send = session.app.update(Message::SendPrompt);
        assert!(session.app.state.draft.is_empty());
        assert!(session.app.state.sending);
        assert_eq!(session.app.state.events.fingerprint().0, 1);
        fn bubbles(session: &mut HeadlessSession) -> Vec<TreeNode> {
            session.collect_tree().into_iter().filter(|node| {
                node.kind == "container" && node.id.as_deref().is_some_and(|id| id.contains("chat-user-"))
            }).collect()
        }
        let immediate = bubbles(&mut session);
        assert_eq!(immediate.len(), 2);
        assert!(immediate[0].id.as_deref().unwrap().contains("chat-user-1"));
        assert!(immediate[1].id.as_deref().unwrap().contains("chat-user-pending-"));
        assert!(immediate[1].y > immediate[0].y);
        let request_id = session.app.state.visible_pending(PermissionTarget::Main).next().unwrap().request_id.clone();
        let accepted = crate::kernel::AgentEventItem { seq: 2, time: 0,
            event_type: "user/message".into(), data: json!({"text":"Instant follow-up", "requestId":request_id}) };
        let _poll = session.app.update(Message::TaskPolled {
            task_id: "existing".into(), task: None, events: Some(vec![old, accepted]),
        });
        assert!(session.app.state.visible_pending(PermissionTarget::Main).next().is_none());
        assert!(matches!(session.app.state.transcript_blocks.last(), Some(TranscriptBlock::User { seq: 2, .. })));
        let confirmed = bubbles(&mut session);
        assert_eq!(confirmed.len(), 2);
        assert!(confirmed[1].id.as_deref().unwrap().contains("chat-user-2"));
        assert_eq!((immediate[0].y, immediate[1].y), (confirmed[0].y, confirmed[1].y));
    });
}

#[test]
fn headless_offscreen_render_produces_valid_png_and_widget_tree() {
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        // Use tiny-skia in unit tests so it runs deterministically even on headless CI without GPU.
        let mut session = HeadlessSession::new(
            Size::new(960.0, 640.0),
            1.0,
            Some("tiny-skia"),
            None,
            80,
        )
        .await
        .expect("headless tiny-skia session");

        let nodes = session.find_text_nodes("新会话", false);
        assert!(!nodes.is_empty(), "expected sidebar button text `新会话` in widget tree");

        let out = std::env::temp_dir().join("quickagent_iced_headless_smoke.png");
        let out_str = out.to_string_lossy().into_owned();
        let (w, h, bytes) = session.capture_png(&out_str, None, 1).unwrap();
        assert_eq!((w, h), (960, 640));
        assert!(bytes > 1024);
        let _ = std::fs::remove_file(&out);
    });
}

#[test]
fn db_diagnosis_graph_renders_checks_proposals_and_previews_rollback_sql() {
    use crate::state::DbMessage;
    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1440.0, 900.0),
            1.0,
            Some("tiny-skia"),
            None,
            0,
        )
        .await
        .expect("headless tiny-skia session");
        session
            .exec_action(HeadlessAction::State {
                name: "db_diagnosis_ai_ppt".into(),
            })
            .await
            .unwrap();

        let diag = session
            .app
            .state
            .db
            .diagnosis
            .as_ref()
            .expect("diagnosis loaded");
        assert_eq!(diag.nodes.len(), 5);
        assert!(diag.proposals.iter().all(|p| !p.checked));
        assert_eq!(diag.selected_node_id.as_deref(), Some("drafts"));

        // Verify key UI elements rendered into widget tree.
        assert!(!session.find_text_nodes("ai-ppt-server 库-码体检与脏数据诊治", false).is_empty());
        assert!(!session.find_text_nodes("字段代码血缘", false).is_empty());
        assert!(!session.find_text_nodes("推荐修正草案", false).is_empty());

        // Check two proposals and open the transaction preview dialog.
        let _ = session.app.update(Message::Db(DbMessage::ToggleDiagnosisProposal(
            "fix-total-pages".into(),
            true,
        )));
        let _ = session.app.update(Message::Db(DbMessage::ToggleDiagnosisProposal(
            "archive-null-drafts".into(),
            true,
        )));
        let _ = session.app.update(Message::Db(DbMessage::PreviewDiagnosisCommit));

        let preview = session
            .app
            .state
            .db
            .diagnosis_commit
            .as_ref()
            .expect("commit preview opened");
        assert!(preview.prod && !preview.confirmed);
        assert_eq!(preview.statements.len(), 2);
        assert!(preview.forward_sql.contains("SET total_pages = 0"));
        assert!(preview.rollback_sql.contains("SET deleted_at = NULL"));
        assert!(!session.find_text_nodes("反向回滚 SQL（Rollback）", false).is_empty());
    });
}

#[test]
fn inline_markdown_link_opens_lightbox_even_after_earlier_paragraphs() {
    use crate::kernel::{AgentEventItem, TaskItem};
    use serde_json::json;

    let _ui = UI_TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut session = HeadlessSession::new(
            Size::new(1280.0, 820.0),
            1.0,
            Some("tiny-skia"),
            None,
            0,
        )
        .await
        .expect("headless tiny-skia session");

        let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/icons/icon.png")
            .canonicalize()
            .unwrap();
        let tid = "task_inline_link_test".to_owned();
        let route = format!("/agent/tasks/{tid}/visual-artifacts/visual-42/image");
        session.app.state.hero_mode = false;
        session.app.state.active_dock = crate::state::ActiveDock::Home;
        session.app.state.active_task_id = Some(tid.clone());
        session.app.state.tasks = vec![TaskItem {
            task_id: tid.clone(),
            status: "completed".into(),
            title: Some("行内链接点击测试".into()),
            prompt: "给我原图".into(),
            ..Default::default()
        }];
        session
            .app
            .state
            .visual_cache_paths
            .insert(format!("{tid}/visual-42"), icon.clone());
        session.app.state.apply_chat_events(vec![
            AgentEventItem {
                seq: 1,
                event_type: "user/message".into(),
                time: 1_796_200_000_000,
                data: json!({ "text": "给我高清原图" }),
            },
            AgentEventItem {
                seq: 2,
                event_type: "assistant/message".into(),
                time: 1_796_200_001_000,
                data: json!({
                    "text": format!(
                        "第一段说明文字，用于确认前面的 SelectableRichText 不会吞掉后面段落的点击释放事件。\n\n[点击查看高清原图]({route})"
                    )
                }),
            },
        ]);

        assert!(session.app.state.lightbox.is_none());
        session
            .exec_action(HeadlessAction::ClickText {
                text: "点击查看高清原图".into(),
                index: 0,
                exact: false,
            })
            .await
            .expect("click inline markdown link");

        let lb = session
            .app
            .state
            .lightbox
            .as_ref()
            .expect("clicking inline markdown link must open Lightbox");
        assert_eq!(lb.items.len(), 1);
        assert_eq!(lb.items[0].path, icon);
        assert_eq!(lb.items[0].subtitle, route);
    });
}

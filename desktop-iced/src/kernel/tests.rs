//! Unit tests for kernel client, parsers, cross-platform paths, git graph, and diffing.

    use super::*;
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn compute_line_edits_handles_unchanged_replace_insert_delete() {
        assert!(compute_line_edits("a\nb\n", "a\r\nb\r\n").is_empty());

        let replace = compute_line_edits("a\nb\nc", "a\nB\nc");
        assert_eq!(replace.len(), 1);
        assert_eq!(replace[0].start_line, 1);
        assert_eq!(replace[0].end_line, 2);
        assert_eq!(replace[0].lines, vec!["B".to_owned()]);

        let insert = compute_line_edits("a\nc", "a\nb1\nb2\nc");
        assert_eq!(insert[0].start_line, 1);
        assert_eq!(insert[0].end_line, 1);
        assert_eq!(insert[0].lines, vec!["b1".to_owned(), "b2".to_owned()]);

        let delete = compute_line_edits("a\nb\nc", "a\nc");
        assert_eq!(delete[0].start_line, 1);
        assert_eq!(delete[0].end_line, 2);
        assert!(delete[0].lines.is_empty());
    }

    #[test]
    fn resume_payload_does_not_override_saved_generation_but_first_send_includes_selection() {
        let resume = prompt_payload("follow up", None, vec![], None, "req-1");
        assert_eq!(resume, json!({"prompt":"follow up","requestId":"req-1"}));
        let pick = ChatGeneration {
            provider: "deepseek".into(), model: "deepseek-flash".into(), effort: String::new(), fast: false,
        };
        let initial = prompt_payload("first", Some("ask"), vec![], Some(&pick), "req-2");
        assert_eq!(initial, json!({"prompt":"first","requestId":"req-2","permission_mode":"ask",
            "provider":"deepseek","model":"deepseek-flash","reasoning_effort":"","fast_mode":false}));
    }

    #[test]
    fn workspace_name_is_cross_platform_for_windows_verbatim_and_posix() {
        let mk = |ws: Option<&str>| TaskItem {
            task_id: "t1".into(),
            permission_mode: None,
            title: None,
            prompt: "hello".into(),
            status: "completed".into(),
            model: "openai/gpt-6.2-sol".into(),
            provider_name: None,
            reasoning_effort: None,
            fast_mode: false,
            workspace: ws.map(str::to_owned),
            archived: false,
            pinned: false,
            kind: None,
            plugin_id: None,
            parent_task_id: None,
            awaiting_approval: false,
            apps: Vec::new(),
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(
            mk(Some(r"\\?\D:\enterpriseProject\codex-workspace-mcp\")).workspace_name(),
            "codex-workspace-mcp"
        );
        assert_eq!(
            mk(Some(r"C:\Users\dev\my-app")).workspace_name(),
            "my-app"
        );
        assert_eq!(
            mk(Some("/home/dev/project/")).workspace_name(),
            "project"
        );
        assert_eq!(mk(None).workspace_name(), "通用对话");
        assert_eq!(mk(None).short_model(), "gpt-6.2-sol");
    }

    #[test]
    fn agent_event_message_text_skips_reasoning_parts() {
        let ev = AgentEventItem {
            seq: 1,
            event_type: "assistant/message".into(),
            time: 0,
            data: json!({
                "message": {
                    "content": [
                        { "type": "reasoning", "text": "internal thought" },
                        { "type": "text", "text": "visible " },
                        { "type": "text", "text": "answer" }
                    ]
                }
            }),
        };
        assert_eq!(ev.message_text(), "visible answer");
    }

    #[test]
    fn sanitize_markdown_strips_backticks_inside_links() {
        let input = "- [`src/server/routes.rs`](file:///d:/a/routes.rs)：核心路由\n- `plain_code`";
        let output = sanitize_markdown_links(input);
        assert_eq!(
            output,
            "- [src/server/routes.rs](file:///d:/a/routes.rs)：核心路由\n- `plain_code`"
        );
        assert_eq!(format_duration_ms(45_000), "45s");
        assert_eq!(format_duration_ms(125_000), "2m 5s");
    }

    #[test]
    fn myers_keeps_distant_insertions_in_separate_hunks_of_a_large_file() {
        let old: Vec<_> = (1..=7200).map(|i| format!("original line {i}")).collect();
        let mut new = old.clone();
        new.splice(7197..7197, (1..=4).map(|i| format!("bottom insertion {i}")));
        new.splice(3..3, (1..=3).map(|i| format!("top insertion {i}")));
        let diff = compute_diff_render_lines(&old.join("\r\n"), &new.join("\n"));
        let hunks: Vec<_> = diff.iter().filter(|l| l.kind == DiffLineKind::HunkHeader).collect();
        assert_eq!(hunks.len(), 2);
        let added: Vec<_> = diff.iter().filter(|l| l.kind == DiffLineKind::Added).collect();
        assert_eq!(added.len(), 7);
        assert_eq!(added[0].new_no, Some(4));
        assert_eq!(added[6].new_no, Some(7204));
        assert!(!diff.iter().any(|l| l.kind == DiffLineKind::Deleted));
        assert_eq!(diff.len(), 2 + 7 + 12);
        assert!(!diff.iter().any(|l| l.text.contains('\r')));
    }

    #[test]
    fn myers_limit_uses_actual_edit_distance() {
        let old = ["old"; 1001];
        let new = ["new"; 1001];
        assert!(myers_line_edits(&old[..1000], &new[..1000], 2000).is_some());
        assert!(myers_line_edits(&old, &new, 2000).is_none());
        let diff = compute_diff_render_lines(&old.join("\n"), &new.join("\n"));
        // A single hunk covering both complete files has no synthetic header.
        assert_eq!(diff.len(), 2002);
        assert!(diff[..1001].iter().all(|l| l.kind == DiffLineKind::Deleted));
        assert!(diff[1001..].iter().all(|l| l.kind == DiffLineKind::Added));
    }

    #[test]
    fn compute_diff_render_lines_produces_context_del_add() {
        let lines = compute_diff_render_lines("a\nb\nc\nd", "a\nB\nc\nd");
        assert!(lines.iter().any(|l| l.kind == DiffLineKind::Deleted && l.text == "b"));
        assert!(lines.iter().any(|l| l.kind == DiffLineKind::Added && l.text == "B"));
        assert!(lines.iter().any(|l| l.kind == DiffLineKind::Context && l.text == "a"));
    }

    #[test]
    fn extract_pending_approvals_filters_decided_calls() {
        let events = vec![
            AgentEventItem {
                seq: 1,
                event_type: "approval/request".into(),
                time: 0,
                data: json!({
                    "call_id": "call-1",
                    "tool": "exec_command",
                    "arguments": "{\"cmd\":\"cargo test\",\"workdir\":\"D:/repo\"}",
                    "project": "D:/repo"
                }),
            },
            AgentEventItem {
                seq: 2,
                event_type: "approval/request".into(),
                time: 0,
                data: json!({
                    "call_id": "call-2",
                    "tool": "write_file",
                    "arguments": "{\"path\":\"src/main.rs\"}"
                }),
            },
            AgentEventItem {
                seq: 3,
                event_type: "approval/decision".into(),
                time: 0,
                data: json!({ "call_id": "call-1", "decision": "once" }),
            },
        ];
        let pending = extract_pending_approvals(&events);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].call_id, "call-2");
        assert_eq!(pending[0].tool, "write_file");
        assert_eq!(pending[0].summary, "src/main.rs");
    }

    #[test]
    fn extract_latest_plan_and_context_usage_work() {
        let events = vec![
            AgentEventItem {
                seq: 1,
                event_type: "plan/updated".into(),
                time: 0,
                data: json!({
                    "steps": [
                        { "title": "Inspect", "status": "completed" },
                        { "title": "Implement", "status": "in_progress" }
                    ]
                }),
            },
            AgentEventItem {
                seq: 2,
                event_type: "context/usage".into(),
                time: 0,
                data: json!({
                    "actor": "agent",
                    "source": "estimate",
                    "estimated_input_tokens": 20_000,
                    "input_budget": 100_000
                }),
            },
            AgentEventItem {
                seq: 3,
                event_type: "context/usage".into(),
                time: 0,
                data: json!({
                    "actor": "agent",
                    "source": "provider_usage",
                    "estimated_input_tokens": 45_000,
                    "input_budget": 100_000
                }),
            },
        ];
        let plan = extract_latest_plan(&events);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].title, "Inspect");
        assert_eq!(plan[1].status, "in_progress");

        let usage = extract_context_usage(&events).expect("usage");
        assert_eq!(usage.used, 45_000);
        assert_eq!(usage.budget, 100_000);
        assert_eq!(usage.percent, 45);
    }

    #[test]
    fn studio_catalog_url_and_preview_module_match_react() {
        let packages = vec![
            SkillPackageSummary {
                id: "markdown".into(),
                name: "markdown".into(),
                title: "Markdown Studio".into(),
                description: "MD editor".into(),
                enabled: true,
                origin: "external".into(),
                scope: Some(7),
                remote: false,
                mcp: false,
                tools: vec!["md_read".into()],
                pages: vec![
                    SkillPageInfo {
                        id: "editor".into(),
                        title: "Markdown 编辑器".into(),
                        renderer: "html".into(),
                        available: true,
                    },
                    SkillPageInfo {
                        id: "studio-iced".into(),
                        title: "Markdown 编辑器（原生）".into(),
                        renderer: "iced".into(),
                        available: true,
                    },
                ],
            },
            SkillPackageSummary {
                id: "db".into(),
                name: "db".into(),
                title: "DB Studio".into(),
                description: "SQLite / PG".into(),
                enabled: true,
                origin: "external".into(),
                scope: Some(7),
                remote: false,
                mcp: false,
                tools: vec!["db_query".into()],
                pages: vec![
                    SkillPageInfo {
                        id: "main".into(),
                        title: "DB Studio".into(),
                        renderer: "html".into(),
                        available: true,
                    },
                    SkillPageInfo {
                        id: "studio-iced".into(),
                        title: "DB Studio（原生）".into(),
                        renderer: "iced".into(),
                        available: false,
                    },
                ],
            },
        ];
        let catalog = build_studio_catalog(&packages);
        assert!(catalog.iter().any(|c| {
            c.slot_id == "markdown"
                && c.ready
                && c.page.as_deref() == Some("editor")
                && c.native_page.as_deref() == Some("studio-iced")
        }));
        assert!(catalog.iter().any(|c| {
            c.slot_id == "db"
                && c.ready
                && c.page.as_deref() == Some("main")
                && c.native_page.is_none()
        }));
        assert!(catalog.iter().any(|c| c.slot_id == "ppt" && !c.ready));

        let found = find_preview_module(r"docs\guide.md", &packages);
        assert_eq!(found, Some(("markdown".into(), "editor".into())));
        assert_eq!(find_preview_module("src/main.rs", &packages), None);

        let url = build_studio_url(
            "http://127.0.0.1:41234",
            "markdown",
            "editor",
            Some("edit"),
            Some("/agent/tasks/t1/workspace-file?path=README.md"),
            Some("README.md"),
            Some("light"),
        );
        assert!(url.starts_with("http://127.0.0.1:41234/agent/skill-packages/markdown/pages/editor/index?"));
        assert!(url.contains("mode=edit"));
        assert!(url.contains("theme=light"));
    }

    #[test]
    fn copied_file_chips_split_prose_and_keep_local_targets_only() {
        let win = r"[doc](file;file:///C:/Work/a%20b.md#L12-L15)";
        let verbatim = r"[doc](file;file:///%5C%5C%3F%5CD:%5CWork%5Cnotes.md)";
        let unix = "[doc](file;file:///home/dev/plan.md)";
        let remote = "[doc](file;file://remote/share/plan.md)";
        let escaped = "[doc](file;file:///home/dev/bad%00.md)";
        let fenced = format!("```md\n{unix}\n```");
        let source = format!("{win} 请核对\r\n{verbatim}\n{unix}\n{fenced}\n{remote}\n{escaped}");
        let (body, links) = split_copied_file_links(&source);
        assert_eq!(body, format!("请核对\r\n{fenced}\n{remote}\n{escaped}"));
        assert_eq!(links, [win, verbatim, unix]);
        assert_eq!(copied_file_link(win).unwrap().1, ParsedFileLink {
            path: "C:/Work/a b.md".into(), lines: Some((12, 15)),
        });
        assert_eq!(copied_file_link(verbatim).unwrap().1.path, "D:/Work/notes.md");
        assert_eq!(copied_file_link(unix).unwrap().1.path, "/home/dev/plan.md");
    }

    #[test]
    fn uploaded_attachments_use_scoped_urls_and_legacy_paths_stay_separate() {
        let ev = AgentEventItem { seq: 1, time: 0, event_type: "user/message".into(), data: json!({
            "message":{"content":[
                {"type":"text","text":"check these"},
                {"type":"image","attachment":{"attachmentId":"sha256:abc","name":"image.png"}},
                {"type":"file","attachment":{"attachment_id":"r-2","name":"review.md"}}
            ]}
        })};
        let parts = extract_user_attachments(&ev);
        assert_eq!(parts.len(), 2);
        assert_eq!(ev.message_text(), "check these");
        assert_eq!(parts[0].download_url("session 1").as_deref(), Some("/agent/tasks/session%201/attachments/sha256%3Aabc"));
        assert!(parts[0].is_image && !parts[1].is_image);
        let mut unsafe_ref = parts[1].clone();
        unsafe_ref.attachment_id = "../secret".into();
        assert!(unsafe_ref.download_url("session 1").is_none());

        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/icon.png");
        let body = format!("check this\n@{}", icon.display());
        let (text, legacy) = split_legacy_user_attachments(body);
        assert_eq!(text, "check this");
        assert_eq!(legacy[0].local_path.as_ref(), Some(&icon));
        assert!(legacy[0].is_image);
        let mention = "plain @mention\n@src/main.rs".to_owned();
        assert_eq!(split_legacy_user_attachments(mention.clone()).0, mention);
    }

    #[test]
    fn preview_catalog_filters_runtime_and_ignored_paths_before_applying_limit() {
        let workspace = std::env::temp_dir().join(format!(
            "qa-preview-catalog-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        ));
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join(".gitignore"), "/private/\n").unwrap();
        for file in ["agent.db", "agent.db-wal", ".codex-workspace-mcp/state.json", "logs/run.log",
            "private/hidden.txt", "src/Target/generated.rs", "src/nested/main.rs", "docs/logs/notes.md"]
        {
            let path = workspace.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "contents").unwrap();
        }
        let all = list_preview_files(workspace.to_str().unwrap(), 300);
        let limited = list_preview_files(workspace.to_str().unwrap(), 2);
        std::fs::remove_dir_all(&workspace).unwrap();
        assert_eq!(all, [".gitignore", "docs/logs/notes.md", "src/nested/main.rs"]);
        assert_eq!(limited, [".gitignore", "docs/logs/notes.md"]);
    }

    #[test]
    fn image_path_note_proposals_and_attachments_work_cross_platform() {
        assert!(is_image_path(r"\\?\D:\assets\logo.PNG"));
        assert!(is_image_path("docs/arch.svg"));
        assert!(!is_image_path("src/main.rs"));

        let events = vec![
            AgentEventItem {
                seq: 1,
                event_type: "user/message".into(),
                time: 0,
                data: json!({
                    "message": {
                        "content": [
                            { "type": "image", "attachment": { "attachmentId": "att-1", "name": "shot.png" } },
                            { "type": "text", "text": "看看这张图" }
                        ]
                    }
                }),
            },
            AgentEventItem {
                seq: 2,
                event_type: "tool/call".into(),
                time: 0,
                data: json!({
                    "callId": "note-1",
                    "name": "propose_project_note",
                    "arguments": "{\"note\":\"发布前必须跑完跨平台单测\",\"reason\":\"防止回归\"}"
                }),
            },
        ];
        let atts = extract_user_attachments(&events[0]);
        assert_eq!(atts.len(), 1);
        assert_eq!(atts[0].name, "shot.png");
        assert!(atts[0].is_image);

        let notes = extract_note_proposals(&events);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].call_id, "note-1");
        assert_eq!(notes[0].note, "发布前必须跑完跨平台单测");
    }

    #[test]
    fn visual_evidence_keeps_each_call_and_reads_kernel_event_shapes() {
        let event = |seq, kind: &str, data| AgentEventItem {
            seq, time: 0, event_type: kind.into(), data,
        };
        let events = vec![
            event(1, "tool/call", json!({"callId":"reg","name":"register_image"})),
            event(2, "tool/result", json!({"message":{"toolCallId":"reg"},"meta":{"result":{"artifact_id":"one"}}})),
            event(3, "tool/call", json!({"callId":"batch","name":"headless_ui__act"})),
            event(4, "tool/result", json!({"call_id":"batch","results":[
                {"artifact_id":"two"},
                {"result":{"visual_artifact":{"artifact_id":"three","task_id":"child"}}},
                {"artifact_id":"two"}
            ]})),
            event(5, "tool/call", json!({"callId":"analysis","name":"analyze_images",
                "arguments":json!({"artifact_ids":["one","two","three"]}).to_string()})),
            event(6, "tool/result", json!({"message":{"toolCallId":"analysis","content":[
                {"type":"text","text":json!({"artifact_ids":["one","two","three"]}).to_string()}
            ]}})),
            event(7, "tool/call", json!({"call_id":"view","name":"vision.view_image","input":{"artifact_id":"three"}})),
            event(8, "tool/result", json!({"call_id":"legacy","output":{
                "image_artifact_id":"four","images":[{"id":"five"}],"artifacts":["six"]
            }})),
        ];
        let evidence = extract_visual_evidence(&events, "main");
        let by_call = |call| evidence.iter().filter(|item| item.call_id.as_deref() == Some(call))
            .map(|item| (item.task_id.as_str(), item.artifact_id.as_str())).collect::<Vec<_>>();
        assert_eq!(by_call("reg"), [("main", "one")]);
        assert_eq!(by_call("batch"), [("main", "two"), ("child", "three")]);
        assert_eq!(by_call("analysis"), [("main", "one"), ("main", "two"), ("child", "three")]);
        assert_eq!(by_call("view"), [("child", "three")]);
        assert_eq!(by_call("legacy"), [("main", "four"), ("main", "five"), ("main", "six")]);
    }

    #[test]
    fn visual_evidence_and_shell_status_parsing_work() {
        let events = vec![
            AgentEventItem {
                seq: 1,
                event_type: "tool/call".into(),
                time: 0,
                data: json!({ "callId": "v-1", "name": "browser_screenshot" }),
            },
            AgentEventItem {
                seq: 2,
                event_type: "tool/result".into(),
                time: 0,
                data: json!({
                    "callId": "v-1",
                    "content": "{\"visual_artifact\":{\"artifact_id\":\"art-01\"},\"artifact_ids\":[\"art-01\",{\"id\":\"art-02\",\"task_id\":\"task-sub\"}]}"
                }),
            },
        ];
        let items = extract_visual_evidence(&events, "task-main");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].task_id, "task-main");
        assert_eq!(items[0].artifact_id, "art-01");
        assert_eq!(items[0].tool, "browser_screenshot");
        assert_eq!(items[1].task_id, "task-sub");
        assert_eq!(items[1].artifact_id, "art-02");

        let sh = parse_shell_status(&json!({
            "available": true,
            "platform": { "os": "windows" },
            "executable": r"C:\Program Files\Git\bin\bash.exe",
            "version": "5.2.26"
        }));
        assert!(sh.available);
        assert_eq!(sh.os, "windows");
        assert!(sh.executable.ends_with("bash.exe"));
        assert_eq!(sh.version, "5.2.26");

        assert_eq!(
            workspace_basename(r"\\?\D:\enterpriseProject\codex-workspace-mcp\"),
            "codex-workspace-mcp"
        );
    }

    #[test]
    fn history_highlight_ranges_and_calendar_grid_work() {
        let s = "修复 WebSocket 断线重连和 websocket 心跳";
        let ranges = find_highlight_ranges(s, "websocket 重连");
        assert_eq!(ranges.len(), 3);
        assert_eq!(&s[ranges[0].clone()], "WebSocket");
        assert_eq!(&s[ranges[1].clone()], "重连");
        assert_eq!(&s[ranges[2].clone()], "websocket");

        assert_eq!(shift_calendar_month("2026-01", -1), "2025-12");
        assert_eq!(shift_calendar_month("2026-12", 1), "2027-01");

        let cells = build_calendar_month_cells("2024-02", &[("2024-02-29".into(), 5)]);
        assert_eq!(cells.iter().filter(|c| c.day > 0).count(), 29);
        assert_eq!(
            cells.iter().find(|c| c.date == "2024-02-29").map(|c| c.count),
            Some(5)
        );
    }

    #[test]
    fn edited_files_card_requires_a_terminal_task_and_filters_legacy_build_output() {
        for status in ["draft", "running", "cancelling", "queued", "in_progress", ""] {
            assert!(!show_finished_task_changes(status));
        }
        for status in ["completed", "cancelled", "interrupted", "failed", "max_steps"] {
            assert!(show_finished_task_changes(status));
        }
        let event = |seq, files| AgentEventItem {
            seq,
            event_type: "workspace/changes".into(),
            time: 0,
            data: json!({ "turn": 2, "files": files, "undo_available": true }),
        };
        let first = event(1, json!([
            {"path":"target/investigations/builds/debug/.cargo-build-lock","added":6805},
            {"path":r"frontend\node_modules\artifact.js","added":99},
            {"path":"src/lib.rs","added":3}
        ]));
        let changes = extract_turn_changes(std::slice::from_ref(&first));
        assert_eq!(changes[0].files.len(), 1);
        assert_eq!(changes[0].files[0].added, 3);
        assert!(changes[0].undo_available);
        assert!(extract_turn_changes(&[first, event(2, json!([]))]).is_empty());
    }

    #[test]
    fn cross_platform_paths_anchors_changes_and_shell_install_parse() {
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\Users\dev\repo"), r"C:\Users\dev\repo");
        assert_eq!(strip_verbatim_prefix(r"\\?\UNC\srv\share\a"), r"\\srv\share\a");
        assert_eq!(
            normalize_workspace_key(r"\\?\C:\Users\dev\repo\"),
            normalize_workspace_key("c:/Users/dev/repo")
        );
        assert_eq!(
            normalize_workspace_key("/home/user/repo/"),
            "/home/user/repo"
        );

        // Anchor parsing must preserve Windows drive letters
        assert_eq!(parse_anchor_path(r"C:\proj\src\main.rs:42"), r"C:\proj\src\main.rs");
        assert_eq!(parse_anchor_path(r"C:\proj\src\main.rs:10-25"), r"C:\proj\src\main.rs");
        assert_eq!(parse_anchor_path(r"C:\proj\src\main.rs"), r"C:\proj\src\main.rs");
        assert_eq!(parse_anchor_path("src/app.rs:120"), "src/app.rs");

        // Workspace grouping matches across Windows verbatim/slash/drive-case variants
        let projects = vec![ProjectItem {
            path: r"C:\work\app".into(),
            title: "app".into(),
        }];
        let tasks = vec![TaskItem {
            task_id: "t1".into(),
            permission_mode: None,
            prompt: "hi".into(),
            kind: Some("code".into()),
            title: None,
            status: "completed".into(),
            workspace: Some(r"\\?\c:/work/app/".into()),
            pinned: false,
            archived: false,
            updated_at: 1,
            created_at: 1,
            model: String::new(),
            provider_name: None,
            reasoning_effort: None,
            fast_mode: false,
            plugin_id: None,
            parent_task_id: None,
            awaiting_approval: false,
            apps: Vec::new(),
        }];
        let (groups, ungrouped) = group_projects(&projects, &tasks, "/default");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].tasks.len(), 1);
        assert!(ungrouped.is_empty());

        // workspace/changes event extraction
        let events = vec![AgentEventItem {
            seq: 5,
            event_type: "workspace/changes".into(),
            time: 0,
            data: json!({
                "turn": 2,
                "files": [{ "path": "src/lib.rs", "added": 12, "deleted": 3, "reverted": false }]
            }),
        }];
        let changes = extract_turn_changes(&events);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].turn, 2);
        assert_eq!(changes[0].files[0].path, "src/lib.rs");
        assert_eq!(changes[0].files[0].added, 12);

        // Shell InstallState backend schema alignment
        let st = parse_shell_install_state(&json!({
            "running": true,
            "status": "installing",
            "command": "winget install Microsoft.PowerShell",
            "stdout": "Downloading...\nInstalling PowerShell 7...",
            "stderr": "",
            "exit_code": null,
            "error": null
        }));
        assert!(st.running);
        assert_eq!(st.progress, 50);
        assert_eq!(st.command, "winget install Microsoft.PowerShell");
        assert_eq!(st.message, "Installing PowerShell 7...");

        // Settings summary parser from /agent/settings/data
        let summary = parse_settings_summary(&json!({
            "orchestrator_provider": "openai",
            "orchestrator_model": "gpt-5",
            "providers": [{
                "id": "openai",
                "display_name": "OpenAI",
                "models": ["gpt-5", "gpt-5-mini"]
            }],
            "bundled_provider": {
                "id": "builtin-deepseek",
                "display_name": "DeepSeek 内置",
                "model": "deepseek-v4.1-flash-1214",
                "default_effort": "high",
                "reasoning_efforts": ["low", "high", "max"]
            }
        }));
        assert_eq!(summary.orchestrator_provider, "openai");
        assert_eq!(summary.models.len(), 3);
        assert_eq!(summary.models[0].provider_id, "builtin-deepseek");
        assert_eq!(summary.models[0].provider_name, "DeepSeek 内置");
        assert_eq!(summary.models[0].model_id, "deepseek-v4.1-flash-1214");
        assert_eq!(summary.models[0].default_effort.as_deref(), Some("high"));
        assert_eq!(summary.models[0].reasoning_efforts, vec!["low", "high", "max"]);
        assert_eq!(summary.models[1].provider_name, "OpenAI");

        // StudioViewContext wire format round-trip
        let ctx = StudioViewContext {
            plugin: "excel".into(),
            id: "sheet1".into(),
            badge: "Excel".into(),
            detail: "Sheet1 · A1:C10".into(),
            text: "表格摘要内容".into(),
        };
        let encoded = format!("{}\n\n帮我汇总这一列", format_studio_view_context(&ctx));
        let (parsed, body) = split_studio_view_context(&encoded);
        let parsed = parsed.expect("studio context parsed");
        assert_eq!(parsed.label, "Excel · Sheet1 · A1:C10");
        assert_eq!(parsed.text, "表格摘要内容");
        assert_eq!(body, "帮我汇总这一列");
        assert_eq!(strip_studio_view_context(&encoded), "帮我汇总这一列");

        // Legacy bracket studio context formats also separate cleanly from user prose
        let legacy_ssh = "[当前视图上下文：SSH 运维]\n当前处于 SSH 运维页，选中服务器: 服务器3 A100 (root@192.0.2.201:22)，当前 SFTP 目录: /\n\n上这台服务器看看，rag-go 部署在哪？";
        let (parsed_ssh, ssh_body) = split_studio_view_context(legacy_ssh);
        let parsed_ssh = parsed_ssh.expect("legacy ssh context parsed");
        assert_eq!(parsed_ssh.label, "SSH 运维");
        assert!(parsed_ssh.text.contains("服务器3 A100"));
        assert_eq!(ssh_body, "上这台服务器看看，rag-go 部署在哪？");
        assert_eq!(
            strip_studio_view_context(legacy_ssh),
            "上这台服务器看看，rag-go 部署在哪？"
        );

        let legacy_ext = "[外部原生工作台上下文 · Word 编辑器]\n文档: report.docx\n\n帮我润色第 2 段";
        let (parsed_ext, ext_body) = split_studio_view_context(legacy_ext);
        assert_eq!(parsed_ext.unwrap().label, "Word 编辑器");
        assert_eq!(ext_body, "帮我润色第 2 段");

        let legacy_web = "[当前工作台视图上下文 — 数据库工作台]\n当前表: users\n\n统计活跃用户";
        let (parsed_web, web_body) = split_studio_view_context(legacy_web);
        assert_eq!(parsed_web.unwrap().label, "数据库工作台");
        assert_eq!(web_body, "统计活跃用户");

        // Multi-hunk diff separates distant edits with @@ hunk headers
        let old_doc = (1..=20).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let new_doc = (1..=20)
            .map(|i| {
                if i == 2 {
                    "line 2 changed".to_owned()
                } else if i == 19 {
                    "line 19 changed".to_owned()
                } else {
                    format!("line {i}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let multi = compute_diff_render_lines(&old_doc, &new_doc);
        let hunks = multi
            .iter()
            .filter(|l| l.kind == DiffLineKind::HunkHeader)
            .count();
        assert_eq!(hunks, 2, "two distant edits must split into 2 hunks");
        assert!(
            multi.len() < 20,
            "unchanged middle lines must be omitted between hunks"
        );

        // Structured 3-part daily report formatting
        let formatted = format_structured_work_item("修复登录 Bug", "完成鉴权逻辑与回归测试", 100);
        assert!(formatted.contains("1. 具体任务或功能：修复登录 Bug"));
        assert!(formatted.contains("2. 今日完成工作：完成鉴权逻辑与回归测试"));
        assert!(formatted.contains("3. 进度：100%"));
    }

    #[test]
    fn git_graph_layout_anchor_spec_and_mcp_summary_work() {
        // Git commit graph with a merge commit branching into 2 lanes and converging
        let commits = vec![
            GitCommitEntry {
                full_hash: "c3".into(),
                hash: "c3".into(),
                parents: vec!["c2".into(), "b1".into()],
                refs: vec!["HEAD -> main".into()],
                subject: "Merge branch feat".into(),
                relative_time: "1m".into(),
                author: "dev".into(),
                ..GitCommitEntry::default()
            },
            GitCommitEntry {
                full_hash: "b1".into(),
                hash: "b1".into(),
                parents: vec!["c1".into()],
                refs: vec!["feat".into()],
                subject: "Feature commit".into(),
                relative_time: "2m".into(),
                author: "dev".into(),
                ..GitCommitEntry::default()
            },
            GitCommitEntry {
                full_hash: "c2".into(),
                hash: "c2".into(),
                parents: vec!["c1".into()],
                refs: vec![],
                subject: "Main commit".into(),
                relative_time: "3m".into(),
                author: "dev".into(),
                ..GitCommitEntry::default()
            },
            GitCommitEntry {
                full_hash: "c1".into(),
                hash: "c1".into(),
                parents: vec![],
                refs: vec![],
                subject: "Initial".into(),
                relative_time: "4m".into(),
                author: "dev".into(),
                ..GitCommitEntry::default()
            },
        ];
        let rows = layout_git_graph(&commits);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].column, 0);
        assert!(rows[0].width >= 2, "merge commit should allocate a second lane");
        assert_eq!(rows[1].column, 1, "side branch commit stays on lane 1");
        assert_eq!(rows[2].column, 0, "mainline commit stays on lane 0");
        assert!(
            rows[2].bottom.contains(&(0, 1)),
            "mainline commit should converge into existing parent lane"
        );
        assert_eq!(rows[3].column, 1, "base commit occupies converged lane");

        // Cross-platform anchor spec parsing
        assert_eq!(
            parse_anchor_spec(r"C:\work\src\main.rs:15-40"),
            ("C:/work/src/main.rs".to_owned(), 15, 40)
        );
        assert_eq!(
            parse_anchor_spec("src/app.rs:42"),
            ("src/app.rs".to_owned(), 42, 54)
        );
        assert_eq!(
            parse_anchor_spec("src/lib.rs"),
            ("src/lib.rs".to_owned(), 1, 24)
        );

        // McpSummary parsing
        let mcp: McpSummary = serde_json::from_value(json!({
            "id": "fs-server",
            "name": "Filesystem MCP",
            "enabled": true,
            "status": "connected",
            "library": "filesystem",
            "tool_count": 6,
            "last_error": null
        }))
        .expect("parse McpSummary");
        assert_eq!(mcp.id, "fs-server");
        assert!(mcp.enabled);
        assert_eq!(mcp.status, "connected");
        assert_eq!(mcp.tool_count, 6);

        // ContextUsageSummary cache hit rate + cost + nested plan substeps
        let ctx_events = vec![
            AgentEventItem {
                seq: 1,
                time: 0,
                event_type: "context/usage".into(),
                data: json!({
                    "actor": "agent",
                    "source": "provider_usage",
                    "estimated_input_tokens": 20000,
                    "input_budget": 100000,
                    "usage": {
                        "input_tokens": 10000,
                        "output_tokens": 1500,
                        "cache_read_input_tokens": 10000,
                        "cache_creation_input_tokens": 500
                    },
                    "cost_usd": 0.0125
                }),
            },
            AgentEventItem {
                seq: 2,
                time: 0,
                event_type: "plan/updated".into(),
                data: json!({
                    "steps": [{
                        "title": "阶段一",
                        "status": "in_progress",
                        "substeps": [
                            { "title": "子步骤 A", "status": "done" },
                            { "title": "子步骤 B", "status": "pending" }
                        ]
                    }]
                }),
            },
        ];
        let usage = extract_context_usage(&ctx_events).expect("usage summary");
        assert_eq!(usage.percent, 20);
        assert_eq!(usage.input_tokens, 20_500);
        assert_eq!(usage.cache_read_tokens, 10_000);
        assert_eq!(usage.cache_hit_rate, Some(49)); // round(10000 / (10000 + 10000 + 500) * 100)
        assert!((usage.cost_usd - 0.0125).abs() < 1e-6);
        assert_eq!(usage.formatted_session_cost().as_deref(), Some("$0.0125"));

        // CNY provider billing (`cost_currency` + `cost_amount`) matching React `contextUsage.ts`
        let cny_events = vec![
            AgentEventItem {
                seq: 1,
                time: 0,
                event_type: "context/usage".into(),
                data: json!({
                    "actor": "agent",
                    "source": "provider_usage",
                    "estimated_input_tokens": 50000,
                    "input_budget": 200000,
                    "cached_tokens": 45000,
                    "uncached_input_tokens": 5000,
                    "output_tokens": 1200,
                    "cost_currency": "CNY",
                    "cost_amount": 0.145
                }),
            },
        ];
        let cny_usage = extract_context_usage(&cny_events).expect("cny usage");
        assert_eq!(cny_usage.input_tokens, 50_000);
        assert_eq!(cny_usage.cache_read_tokens, 45_000);
        assert_eq!(cny_usage.cache_hit_rate, Some(90));
        assert!((cny_usage.cost_cny - 0.145).abs() < 1e-6);
        assert_eq!(cny_usage.formatted_session_cost().as_deref(), Some("¥0.14"));
        assert_eq!(cny_usage.formatted_latest_cost().as_deref(), Some("¥0.14"));

        // Incremental SSE merge must match full replay:
        // 1) pre-request estimate events must never inflate input_tokens / cache denominator;
        // 2) virtual sub-agent provider_usage deltas must still accumulate tokens & cost without changing main ring.
        let stream_events = vec![
            AgentEventItem {
                seq: 1,
                time: 0,
                event_type: "context/usage".into(),
                data: json!({
                    "actor": "agent",
                    "estimated_input_tokens": 60_000,
                    "input_budget": 1_000_000
                }),
            },
            AgentEventItem {
                seq: 2,
                time: 0,
                event_type: "context/usage".into(),
                data: json!({
                    "actor": "agent",
                    "source": "provider_usage",
                    "estimated_input_tokens": 50_000,
                    "uncached_input_tokens": 10_000,
                    "cached_tokens": 40_000,
                    "output_tokens": 500,
                    "input_budget": 1_000_000,
                    "cost_currency": "USD",
                    "cost_amount": 0.05
                }),
            },
            AgentEventItem {
                seq: 3,
                time: 0,
                event_type: "context/usage".into(),
                data: json!({
                    "actor": "virtual",
                    "source": "provider_usage",
                    "estimated_input_tokens": 30_000,
                    "uncached_input_tokens": 5_000,
                    "cached_tokens": 25_000,
                    "output_tokens": 300,
                    "input_budget": 200_000,
                    "cost_currency": "USD",
                    "cost_amount": 0.03
                }),
            },
            AgentEventItem {
                seq: 4,
                time: 0,
                event_type: "context/usage".into(),
                data: json!({
                    "actor": "agent",
                    "estimated_input_tokens": 70_000,
                    "input_budget": 1_000_000
                }),
            },
        ];
        let full = extract_context_usage(&stream_events).expect("full replay");
        let mut live: Option<ContextUsageSummary> = None;
        for ev in &stream_events {
            if let Some(delta) = extract_context_usage(std::slice::from_ref(ev)) {
                live = Some(crate::state::merge_context_usage(live, delta));
            }
        }
        let live = live.expect("live merged");
        assert_eq!(full.input_tokens, 80_000);
        assert_eq!(full.cache_read_tokens, 65_000);
        assert_eq!(full.output_tokens, 800);
        assert_eq!(full.cache_hit_rate, Some(81)); // round(65000 / 80000 * 100)
        assert!((full.cost_usd - 0.08).abs() < 1e-9);
        assert_eq!(live.input_tokens, full.input_tokens);
        assert_eq!(live.cache_read_tokens, full.cache_read_tokens);
        assert_eq!(live.output_tokens, full.output_tokens);
        assert_eq!(live.cache_hit_rate, full.cache_hit_rate);
        assert!((live.cost_usd - full.cost_usd).abs() < 1e-9);
        // Main context ring was NOT overwritten by the virtual sub-agent's 200k budget.
        assert_eq!(live.budget, 1_000_000);
        assert_eq!(full.budget, 1_000_000);

        // Per-model reasoning_efforts & resolve_effort parity with React `reasoningEffort.ts`
        let raw_settings = json!({
            "orchestrator_provider": "deepseek",
            "orchestrator_model": "deepseek-flash",
            "reasoning_effort": "high",
            "fast_mode": false,
            "providers": [
                {
                    "id": "deepseek",
                    "display_name": "DeepSeek",
                    "models": ["deepseek-flash", "qwen-local"],
                    "model_capabilities": {
                        "deepseek-flash": {
                            "reasoning_efforts": ["none", "low", "high", "max"],
                            "default_effort": "high",
                            "fast_mode": false
                        },
                        "qwen-local": {
                            "reasoning_efforts": [],
                            "default_effort": null,
                            "fast_mode": false
                        }
                    }
                },
                {
                    "id": "openai",
                    "display_name": "OpenAI",
                    "models": ["gpt-6.2-sol"],
                    "model_capabilities": {
                        "gpt-6.2-sol": {
                            "reasoning_efforts": ["low", "medium", "high", "xhigh", "max"],
                            "default_effort": "medium",
                            "fast_mode": true
                        }
                    }
                }
            ]
        });
        let summary = parse_settings_summary(&raw_settings);
        let flash = summary.find_model("deepseek", "deepseek-flash").unwrap();
        assert_eq!(available_efforts(&flash.reasoning_efforts), vec!["low", "high", "max"]);
        assert_eq!(resolve_effort(Some("medium"), &flash.reasoning_efforts, flash.default_effort.as_deref()), "high");
        assert_eq!(resolve_effort(Some("max"), &flash.reasoning_efforts, flash.default_effort.as_deref()), "max");

        let sol = summary.find_model("openai", "gpt-6.2-sol").unwrap();
        assert_eq!(available_efforts(&sol.reasoning_efforts), vec!["low", "medium", "high", "xhigh", "max"]);
        assert!(sol.fast_mode);
        assert_eq!(resolve_effort(None, &sol.reasoning_efforts, sol.default_effort.as_deref()), "medium");

        let qwen = summary.find_model("deepseek", "qwen-local").unwrap();
        assert!(available_efforts(&qwen.reasoning_efforts).is_empty());
        assert_eq!(resolve_effort(Some("high"), &qwen.reasoning_efforts, qwen.default_effort.as_deref()), "");

        let plan = extract_latest_plan(&ctx_events);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].substeps.len(), 2);
        assert_eq!(plan[0].substeps[0].title, "子步骤 A");
    }


    #[test]
    fn blueprint_parser_preserves_node_edge_turn_provenance() {
        let raw = json!({
            "kg": {
                "namespaces": ["app"],
                "nodes": [{
                    "id": "app.Auth", "name": "Auth", "namespace": "app", "source_kind": "js",
                    "entity_kind":"policy", "tags":["pricing","security"], "domain":"decision",
                    "provenance": [{"task_id":"task-a","turn":3,"seq":17,"note":"auth flow"}]
                }],
                "edges": [{
                    "id":"auth-store","source_entity":"app.Auth","target_entity":"app.Store",
                    "relation":"depends_on", "label":"依赖",
                    "provenance": [{"task_id":"task-a","turn":3,"seq":18,"note":"storage relation"}]
                }]
            }
        });
        let parsed = parse_blueprint_kg_response(&raw, &std::collections::HashMap::new(), None);
        assert_eq!(parsed.kg.nodes[0].entity_kind.as_deref(), Some("policy"));
        assert_eq!(parsed.kg.nodes[0].tags, ["pricing", "security"]);
        assert_eq!(parsed.kg.nodes[0].domain, "decision");
        assert_eq!(parsed.kg.nodes[0].provenance[0].turn, 3);
        assert_eq!(parsed.kg.nodes[0].provenance[0].seq, Some(17));
        assert_eq!(parsed.kg.edges[0].relation, "depends_on");
        assert_eq!(parsed.kg.edges[0].label, "依赖");
        assert_eq!(kg_kind_label(parsed.kg.nodes[0].entity_kind.as_deref().unwrap()), "规则");
        assert_eq!(kg_relation_label(&parsed.kg.edges[0].relation), "依赖");
        assert_eq!(parsed.kg.edges[0].provenance[0].task_id, "task-a");
    }

    #[test]
    fn blueprint_auto_layout_git_stash_ahead_behind_and_ui_prefs_work() {
        // 1. Topological layered auto-layout: A -> B -> C should place y(A) < y(B) < y(C)
        let mk_node = |id: &str| KgNode {
            id: id.into(),
            name: id.into(),
            namespace: "core".into(),
            ..Default::default()
        };
        let nodes = vec![mk_node("A"), mk_node("B"), mk_node("C")];
        let edges = vec![
            KgEdge {
                source_entity: "A".into(),
                source_port: "out".into(),
                target_entity: "B".into(),
                target_port: "in".into(),
                relation: "calls".into(),
                label: "calls".into(),
                ..Default::default()
            },
            KgEdge {
                source_entity: "B".into(),
                source_port: "out".into(),
                target_entity: "C".into(),
                target_port: "in".into(),
                relation: "calls".into(),
                label: "calls".into(),
                ..Default::default()
            },
        ];
        let pos = auto_layout_blueprint_nodes(&nodes, &edges);
        assert!(pos["A"].1 < pos["B"].1);
        assert!(pos["B"].1 < pos["C"].1);

        // 2. Git ahead/behind & stash list parsing
        assert_eq!(parse_ahead_behind("2\t5\n"), (5, 2));
        assert_eq!(parse_ahead_behind("0\t0"), (0, 0));
        let stashes = parse_git_stash_list(
            "stash@{0}\tWIP on main: abc123 fix\nstash@{1}\tOn feat: wip draft\n",
        );
        assert_eq!(stashes.len(), 2);
        assert_eq!(stashes[0].index, "stash@{0}");
        assert_eq!(stashes[1].message, "On feat: wip draft");

        // 3. UiPrefs JSON round-trip with Paper theme & local Office recents
        let prefs = UiPrefs {
            dark: false,
            theme_choice: "paper".into(),
            sidebar_collapsed: true,
            sidebar_width: 280.0,
            right_panel_width: 1040.0,
            prefer_left_panel: true,
            active_workspace: Some("C:/Projects/demo".into()),
            office_recent_local: vec!["/docs/plan.md".into(), "D:\\notes\\spec.docx".into()],
            notifications_enabled: false,
            download_dir: Some("D:\\Exports\\QuickAgent".into()),
            snow_enabled: true,
            ..UiPrefs::default()
        };
        let encoded = serde_json::to_string(&prefs).expect("serialize UiPrefs");
        let decoded: UiPrefs = serde_json::from_str(&encoded).expect("deserialize UiPrefs");
        assert_eq!(decoded.theme_choice, "paper");
        assert_eq!(decoded.right_panel_width, 1040.0);
        assert!(decoded.prefer_left_panel);
        assert_eq!(decoded.office_recent_local.len(), 2);
        assert!(!decoded.notifications_enabled);
        assert_eq!(decoded.download_dir.as_deref(), Some("D:\\Exports\\QuickAgent"));
    }

    #[test]
    fn parse_local_file_link_handles_windows_posix_verbatim_and_line_ranges() {
        // Windows file:/// URI with uppercase/lowercase drive + #L range
        assert_eq!(
            parse_local_file_link(
                "file:///C:/Users/Admin/repo/src/views/right_panel.rs#L15-L22",
                r"\\?\c:\Users\Admin\repo"
            ),
            Some(ParsedFileLink {
                path: "src/views/right_panel.rs".into(),
                lines: Some((15, 22)),
            })
        );

        // Percent-encoded Windows file URI with spaces
        assert_eq!(
            parse_local_file_link(
                "file:///D:/my%20proj/docs/hello%20world.md#L8",
                r"D:\my proj\"
            ),
            Some(ParsedFileLink {
                path: "docs/hello world.md".into(),
                lines: Some((8, 8)),
            })
        );

        // POSIX file:// URI
        assert_eq!(
            parse_local_file_link("file:///home/dev/app/src/main.rs#L42", "/home/dev/app"),
            Some(ParsedFileLink {
                path: "src/main.rs".into(),
                lines: Some((42, 42)),
            })
        );

        // Relative POSIX & Windows backslash paths with #L and :line-line
        assert_eq!(
            parse_local_file_link("./src/main.rs#L10-L25", "/home/dev/app"),
            Some(ParsedFileLink {
                path: "src/main.rs".into(),
                lines: Some((10, 25)),
            })
        );
        assert_eq!(
            parse_local_file_link(r"src\views\chat.rs:30-45", r"C:\repo"),
            Some(ParsedFileLink {
                path: "src/views/chat.rs".into(),
                lines: Some((30, 45)),
            })
        );
        assert_eq!(
            parse_local_file_link(r"C:\other\dir\file.rs:12:4", r"D:\repo"),
            Some(ParsedFileLink {
                path: "C:/other/dir/file.rs".into(),
                lines: Some((12, 12)),
            })
        );

        // External URLs and pure hash anchors must return None
        assert_eq!(parse_local_file_link("https://example.com/a.rs#L1", "/repo"), None);
        assert_eq!(parse_local_file_link("http://localhost:8080", "/repo"), None);
        assert_eq!(parse_local_file_link("#section-1", "/repo"), None);

        // Clipboard file URI list parsing (Windows file:///, GNOME copy header, comments, raw paths)
        let uri_list = "copy\n# comment\nfile:///C:/Users/Admin/My%20Doc.pdf\nfile:///home/dev/shot.png\n\\\\?\\D:\\work\\notes.md\n";
        assert_eq!(
            parse_clipboard_file_uri_list(uri_list),
            vec![
                "C:/Users/Admin/My Doc.pdf".to_string(),
                "/home/dev/shot.png".to_string(),
                "D:/work/notes.md".to_string(),
            ]
        );

        // SSH ANSI escape stripping & POSIX remote path helpers
        assert_eq!(
            strip_ansi_escapes("\x1b[1;32mactive\x1b[0m\r\n\x1b]0;title\x07ok"),
            "active\nok"
        );
        assert_eq!(join_remote_posix("/var/log/", r"nginx\access.log"), "/var/log/nginx/access.log");
        assert_eq!(join_remote_posix("/", "etc"), "/etc");
        assert_eq!(parent_remote_posix("/var/log/nginx/"), "/var/log");
        assert_eq!(parent_remote_posix("/etc"), "/");
    }

    #[test]
    fn parse_blueprint_kg_extracts_js_classes_modules_and_auto_layout() {
        let raw = json!({
            "kg": {
                "namespaces": ["core.auth", "plugin.bp"],
                "nodes": [
                    {
                        "id": "core.auth.AuthService",
                        "namespace": "core.auth",
                        "name": "AuthService",
                        "kind": "service",
                        "source_kind": "js",
                        "module_file": "core/auth.js",
                        "extends": "BaseService",
                        "summary": "JWT token verification",
                        "anchors": ["src/auth.rs:10"],
                        "rules": ["Never log raw tokens"],
                        "properties": [
                            { "name": "store", "kind": "class_ref", "value": "new Store()", "class_ref": "Store" }
                        ],
                        "ports": [
                            { "id": "verify", "name": "verify", "direction": "in", "signature": "verify(tok)", "summary": "Verify JWT", "line_start": 5, "line_end": 12 }
                        ]
                    },
                    {
                        "id": "plugin.bp.Store",
                        "namespace": "plugin.bp",
                        "name": "Store",
                        "kind": "store",
                        "source_kind": "js",
                        "anchors": ["src/store.rs:1"],
                        "rules": []
                    }
                ],
                "edges": [
                    {
                        "id": "e1",
                        "source_entity": "core.auth.AuthService",
                        "target_entity": "plugin.bp.Store",
                        "relation": "composes",
                        "label": "store",
                        "origin": "ast"
                    }
                ],
                "similar_pairs": [
                    { "a": "A", "b": "B", "reason": "shared anchor", "shared_anchors": ["src/a.rs"] }
                ],
                "module_count": 1,
                "playbook_count": 2
            },
            "modules": [
                {
                    "namespace": "core.auth",
                    "rel_file": "core/auth.js",
                    "code": "export class AuthService {}",
                    "classes": [{ "name": "AuthService" }]
                }
            ],
            "module_errors": ["broken.js: syntax error"]
        });

        let parsed = parse_blueprint_kg_response(&raw, &std::collections::HashMap::new(), None);
        assert_eq!(parsed.kg.namespaces, vec!["core.auth", "plugin.bp"]);
        assert_eq!(parsed.kg.nodes.len(), 2);
        let auth = &parsed.kg.nodes[0];
        assert_eq!(auth.source_kind, "js");
        assert_eq!(auth.extends.as_deref(), Some("BaseService"));
        assert_eq!(auth.properties.len(), 1);
        assert_eq!(auth.properties[0].class_ref.as_deref(), Some("Store"));
        assert_eq!(auth.ports.len(), 1);
        assert!(auth.x.is_some() && auth.y.is_some());
        assert_eq!(parsed.kg.edges.len(), 1);
        assert_eq!(parsed.kg.edges[0].origin, "ast");
        assert_eq!(parsed.kg.similar_pairs.len(), 1);
        assert_eq!(parsed.modules.len(), 1);
        assert_eq!(parsed.modules[0].class_names, vec!["AuthService"]);
        assert_eq!(parsed.module_errors, vec!["broken.js: syntax error"]);
    }

    #[test]
    fn observer_link_deserializes_backend_dismissed_ids_field() {
        let raw = json!({
            "observer_task_id": "obs-1",
            "last_apply_notice": "已应用",
            "latest_suggestion": null,
            "dismissed_ids": ["sug-1", "sug-2"],
            "dismissed_titles": ["Old warning"]
        });
        let link: ObserverLink = serde_json::from_value(raw).expect("deserialize ObserverLink");
        assert_eq!(link.observer_task_id.as_deref(), Some("obs-1"));
        assert_eq!(link.dismissed_suggestion_ids, vec!["sug-1", "sug-2"]);
        assert_eq!(link.dismissed_titles, vec!["Old warning"]);
    }

    #[test]
    fn classify_file_open_kind_routes_code_images_and_office_plugins_cross_platform() {
        assert_eq!(
            classify_file_open_kind("desktop-iced/src/main.rs#L12-L20"),
            FileOpenKind::Code { is_markdown: false }
        );
        assert_eq!(
            classify_file_open_kind(r"C:\repo\docs\README.md"),
            FileOpenKind::Code { is_markdown: true }
        );
        assert_eq!(
            classify_file_open_kind("shots/hero.png"),
            FileOpenKind::Image { is_svg: false }
        );
        assert_eq!(
            classify_file_open_kind(r"\\?\D:\assets\logo.SVG"),
            FileOpenKind::Image { is_svg: true }
        );
        assert_eq!(
            classify_file_open_kind("docs/spec.PDF"),
            FileOpenKind::Plugin { slot_id: "pdf" }
        );
        assert_eq!(
            classify_file_open_kind("reports/q4.docx"),
            FileOpenKind::Plugin { slot_id: "word" }
        );
        assert_eq!(
            classify_file_open_kind("benchmarks/matrix.xlsx"),
            FileOpenKind::Plugin { slot_id: "excel" }
        );
        assert_eq!(
            classify_file_open_kind("slides/deck.pptx"),
            FileOpenKind::Plugin { slot_id: "ppt" }
        );
        assert_eq!(
            classify_file_open_kind("data/app.sqlite3"),
            FileOpenKind::Plugin { slot_id: "database" }
        );
    }

    #[test]
    fn windows_clipboard_dib_decoder_and_no_powershell_ui_calls() {
        // 1. Bottom-up 2x2 24-bit BGR DIB (row stride padded to 8 bytes).
        let mut dib24 = vec![0u8; 40 + 16];
        dib24[0..4].copy_from_slice(&40u32.to_le_bytes()); // biSize
        dib24[4..8].copy_from_slice(&2i32.to_le_bytes()); // biWidth = 2
        dib24[8..12].copy_from_slice(&2i32.to_le_bytes()); // biHeight = +2 (bottom-up)
        dib24[12..14].copy_from_slice(&1u16.to_le_bytes()); // biPlanes = 1
        dib24[14..16].copy_from_slice(&24u16.to_le_bytes()); // biBitCount = 24
        // Bottom row (y=1): pixel (0,1)=Blue(255,0,0 BGR), pixel (1,1)=Green(0,255,0 BGR)
        dib24[40..46].copy_from_slice(&[255, 0, 0, 0, 255, 0]);
        // Top row (y=0): pixel (0,0)=Red(0,0,255 BGR), pixel (1,0)=White(255,255,255 BGR)
        dib24[48..54].copy_from_slice(&[0, 0, 255, 255, 255, 255]);
        let (w, h, rgba) = decode_win32_dib_to_rgba(&dib24).expect("decode 24-bit DIB");
        assert_eq!((w, h), (2, 2));
        assert_eq!(&rgba[0..8], &[255, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(&rgba[8..16], &[0, 0, 255, 255, 0, 255, 0, 255]);

        // 2. Top-down 1x1 32-bit BGRA DIB with zero alpha is promoted to opaque.
        let mut dib32 = vec![0u8; 40 + 4];
        dib32[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib32[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib32[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        dib32[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib32[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib32[40..44].copy_from_slice(&[10, 20, 30, 0]);
        let (_, _, rgba32) = decode_win32_dib_to_rgba(&dib32).expect("decode 32-bit DIB");
        assert_eq!(rgba32, vec![30, 20, 10, 255]);

        // 3. Guardrail: desktop-iced kernel must NEVER spawn powershell.exe (triggers AV/Huorong).
        let kernel_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/kernel");
        for file in ["os_and_paths.rs", "links_and_diff.rs"] {
            let src = std::fs::read_to_string(kernel_dir.join(file)).expect("read kernel source");
            assert!(
                !src.contains(r#"Command::new("powershell")"#),
                "{file} must use native Win32 APIs instead of spawning powershell"
            );
        }
        assert_eq!(workspace_basename(r"D:\中文目录\behance项目"), "behance项目");

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let resolved = resolve_linux_clipboard_bin("sh");
            assert!(resolved.is_file(), "expected sh to resolve: {}", resolved.display());
        }
    }

    #[test]
    fn file_diff_accepts_null_old_text_for_newly_created_and_binary_files() {
        let created_json = serde_json::to_string(&json!({
            "path": "docs/new_report.md",
            "oldText": null,
            "newText": "# Fresh file\nline 2\n",
            "binary": false,
            "unavailable": false
        }))
        .unwrap();
        let diff: FileDiff =
            serde_json::from_str(&created_json).expect("deserialize FileDiff with null oldText");
        assert_eq!(diff.path, "docs/new_report.md");
        assert_eq!(diff.old_text, "");
        assert_eq!(diff.new_text.as_deref(), Some("# Fresh file\nline 2\n"));
        assert!(!diff.binary);

        let binary_json = serde_json::to_string(&json!({
            "path": "assets/out.png",
            "oldText": null,
            "newText": null,
            "binary": true,
            "unavailable": false
        }))
        .unwrap();
        let bdiff: FileDiff =
            serde_json::from_str(&binary_json).expect("deserialize binary FileDiff");
        assert_eq!(bdiff.old_text, "");
        assert!(bdiff.new_text.is_none());
        assert!(bdiff.binary);
    }

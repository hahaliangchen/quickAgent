use super::*;
struct Fixture {
    root: PathBuf,
    state: AgentServiceState,
}
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("attachments-{}", agent_service::uuid_like()));
        std::fs::create_dir_all(&root).unwrap();
        let state = agent_service::tests::test_state(&root, "127.0.0.1:9".parse().unwrap());
        let c = agent_service::open_db(&root).unwrap();
        for task in ["a", "b"] {
            c.execute("INSERT INTO agent_tasks(id,prompt,model,status,created_at,updated_at) VALUES (?1,'','fake','draft',0,0)",[task]).unwrap();
        }
        Self { root, state }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        20,
        10,
        image::Rgb([255, 0, 0]),
    ))
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}
#[test]
fn a_message_admitted_before_shutdown_does_not_block_the_next_turn() {
    let f = Fixture::new();
    {
        let mut c = agent_service::open_db(&f.root).unwrap();
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
        admit(&tx, &f.root, "a", 1, "first", &[], Some("request-1"), None).unwrap();
        // The second message was admitted but no turn/start was emitted.
        admit(&tx, &f.root, "a", 2, "accepted before shutdown", &[], Some("request-2"), None).unwrap();
        tx.commit().unwrap();
    }
    let mut c = agent_service::open_db(&f.root).unwrap();
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
    assert!(already(&tx, "a", "request-2", "accepted before shutdown", &[]).unwrap());
    let turn = next_turn(&tx, "a", 1).unwrap();
    assert_eq!(turn, 3);
    admit(&tx, &f.root, "a", turn, "continue after restart", &[], Some("request-3"), None).unwrap();
    assert_eq!(next_turn(&tx, "b", 0).unwrap(), 1, "turns are conversation scoped");
    assert_eq!(next_turn(&tx, "a", 8).unwrap(), 9, "event-only older sessions keep their numbering");
    tx.commit().unwrap();
    assert_eq!(admitted(&f.root, "a", 2).unwrap()[0]["text"], "accepted before shutdown");
    let (parts, request_id) = admitted_message(&f.root, "a", 3).unwrap();
    assert_eq!(parts[0]["text"], "continue after restart");
    assert_eq!(request_id.as_deref(), Some("request-3"));
    assert_eq!(admitted_message(&f.root, "b", 3).unwrap(), (Vec::new(), None));
}

#[test]
fn extracted_document_json_is_codepage_independent_and_emoji_pages_are_scalar_safe() {
    let f = Fixture::new();
    let input = f.root.join("encoding-regression.txt");
    let text = format!("{}😀中文\\uDC00", "a".repeat(11_999));
    std::fs::write(&input, text.as_bytes()).unwrap();
    let output = python_command()
        .arg("-c").arg(include_str!("read_document.py"))
        .arg(&input).arg("encoding-regression.txt")
        .env("PYTHONIOENCODING", "cp936").env("PYTHONUTF8", "0")
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stdout.is_ascii(), "extractor transport must not use the console code page");
    let extracted: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(extracted["text"], text);
    let text = extracted["text"].as_str().unwrap();
    let first: String = text.chars().take(12_000).collect();
    let rest: String = text.chars().skip(12_000).collect();
    assert!(first.ends_with('😀'));
    assert_eq!(format!("{first}{rest}"), text);
    let encoded = serde_json::to_vec(&json!({"first": first, "rest": rest})).unwrap();
    assert!(serde_json::from_slice::<Value>(&encoded).is_ok());
}

#[tokio::test]
async fn attachments_receipts_are_scoped_transactional_and_durable() {
    let f = Fixture::new();
    let uploaded = store(
        &f.state,
        "a",
        "../../brief.md",
        "第一段内容\n第二段材料".as_bytes(),
    )
    .unwrap();
    assert_eq!(uploaded["file"]["name"], "brief.md");
    let parts = vec![json!({"type":"file","receiptId":uploaded["receiptId"]})];
    let mut c = agent_service::open_db(&f.root).unwrap();
    {
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        assert!(admit(&tx, &f.root, "b", 1, "读材料", &parts, None, None).is_err());
    }
    {
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let bad = vec![
            parts[0].clone(),
            json!({"type":"file","receiptId":"missing"}),
        ];
        assert!(admit(&tx, &f.root, "a", 1, "读材料", &bad, None, None).is_err());
    }
    {
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let saved = admit(
            &tx,
            &f.root,
            "a",
            1,
            "读材料",
            &parts,
            Some("request-1"),
            None,
        )
        .unwrap();
        assert_eq!(saved[1]["attachment"], uploaded["file"]);
        tx.commit().unwrap();
    }
    assert!(already(&c, "a", "request-1", "读材料", &parts).unwrap());
    assert!(already(&c, "a", "request-1", "不同内容", &parts).is_err());
    {
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        assert!(admit(&tx, &f.root, "a", 2, "再发", &parts, None, None).is_err());
    }
    let restored = admitted(&f.root, "a", 1).unwrap();
    assert_eq!(restored.len(), 2);
    assert!(
        !serde_json::to_string(&restored)
            .unwrap()
            .contains("receiptId")
    );
    let result = read(
        &f.state,
        "a",
        &json!({"attachment_id":uploaded["file"]["attachmentId"],"max_chars":3}),
    )
    .await
    .unwrap();
    assert_eq!(result["content"], "第一段");
    assert_eq!(result["next_char_offset"], 3);
    assert!(
        read(
            &f.state,
            "b",
            &json!({"attachment_id":uploaded["file"]["attachmentId"]})
        )
        .await
        .is_err()
    );
}
#[test]
fn attachments_images_use_dsh_admission_and_owned_visual_references() {
    let f = Fixture::new();
    let bytes = png();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let part =
        json!({"type":"image","mediaType":"image/png","name":"reference.png","data":encoded});
    let mut c = agent_service::open_db(&f.root).unwrap();
    {
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let content = admit(&tx, &f.root, "a", 1, "看图", &[part], None, None).unwrap();
        assert_eq!(content[1]["attachment"]["width"], 20);
        assert!(!content[1].to_string().contains("data"));
        tx.commit().unwrap();
    }
    let first = model_content(&f.root, "a", 1, "看图").unwrap();
    let second = model_content(&f.root, "a", 1, "看图").unwrap();
    assert_eq!(first, second, "reference remains stable after replay");
    let ids = crate::media::visual_artifacts::task_artifact_ids(&f.root, "a").unwrap();
    assert_eq!(ids.len(), 1);
    assert!(
        crate::media::visual_artifacts::task_artifact_ids(&f.root, "b")
            .unwrap()
            .is_empty()
    );
    let context = crate::media::visual_artifacts::VisualContext {
        identity: json!({"task_id":"a","request_id":2,"runtime":"single_agent"}),
        allowed_artifact_ids: ids.clone(),
        ..Default::default()
    };
    assert!(crate::media::visual_artifacts::image_block(&f.root, &context, &ids[0], true).is_ok());
    let history = admitted(&f.root, "a", 1).unwrap();
    assert_eq!(
        std::fs::read(
            path(
                &f.root,
                history[1]["attachment"]["attachmentId"].as_str().unwrap()
            )
            .unwrap()
        )
        .unwrap(),
        bytes
    );
}
fn sample_pptx() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/media/attachments/fixtures/sample.pptx")
}
#[test]
fn pptx_attachments_are_accepted_by_content_and_extension() {
    let allowed = DOCUMENT_EXTENSIONS
        .iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>();
    let bytes = std::fs::read(sample_pptx()).unwrap();
    assert_eq!(
        check(&bytes, "deck.pptx", Some(&allowed)).unwrap(),
        PPTX_MEDIA
    );
    assert!(check(b"not a zip", "deck.pptx", Some(&allowed)).is_err());
}
#[test]
fn pptx_text_covers_titles_bullets_tables_charts_notes_and_picture_ids() {
    let extracted = run_pptx_script(&sample_pptx(), "text", None).unwrap();
    let text = extracted["text"].as_str().unwrap();
    for expected in [
        "共 2 页",
        "年度汇报",
        "- 收入增长 20%",
        "| Q1 | 12 |",
        "bar；类别：Q1、Q2",
        "系列「收入」：12, 15",
        "强调增长来自老客户",
        "图片 s1p1：公司标志",
    ] {
        assert!(text.contains(expected), "missing {expected}\n{text}");
    }
}
#[tokio::test]
async fn extracting_attachment_pictures_does_not_require_a_plugin_project() {
    let f = Fixture::new();
    let result = read_pptx(
        &f.state,
        "a",
        &json!({"slide":1}),
        &sample_pptx(),
        json!({"id":"source"}),
        None,
    )
    .await
    .unwrap();
    assert_eq!(result["skipped"].as_array().unwrap().len(), 0);
    assert_eq!(result["pictures"].as_array().unwrap().len(), 1);
    let picture = &result["pictures"][0];
    assert_eq!(picture["width_px"], 40);
    assert_eq!(picture["height_px"], 20);
    assert!(picture.get("src").is_none());
    let id = picture["artifact_id"].as_str().unwrap();
    assert!(crate::media::visual_artifacts::metadata(&f.root, "a", id).is_ok());
    assert!(crate::media::visual_artifacts::metadata(&f.root, "b", id).is_err());
    let conn = agent_service::open_db(&f.root).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name LIKE 'ppt_%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 0,
        "ordinary attachment reads must not initialize plugin business tables"
    );
}

#[test]
fn pptx_pictures_are_listed_by_slide_or_id_and_converted_for_the_project() {
    let by_slide = run_pptx_script(&sample_pptx(), "pictures", Some("1")).unwrap();
    assert_eq!(by_slide["pictures"].as_array().unwrap().len(), 1);
    let one = run_pptx_script(&sample_pptx(), "pictures", Some("s1p1")).unwrap();
    let picture = &one["pictures"][0];
    let raw = base64::engine::general_purpose::STANDARD
        .decode(picture["data"].as_str().unwrap())
        .unwrap();
    let (ext, media, _, w, h) =
        portable_picture(picture["format"].as_str().unwrap(), raw).unwrap();
    assert_eq!((ext.as_str(), media, w, h), ("png", "image/png", 40, 20));
    assert!(run_pptx_script(&sample_pptx(), "pictures", Some("s1p9")).is_err());
    assert!(run_pptx_script(&sample_pptx(), "pictures", Some("7")).is_err());
    assert!(portable_picture("emf", vec![1, 2, 3]).is_err());
    assert_eq!(
        picture_file_name("s1p1", "公司 标志!", "png"),
        "s1p1_公司_标志.png"
    );
}
#[test]
fn attachments_svg_edition_rejects_future_types_and_spoofed_images() {
    let allowed = DOCUMENT_EXTENSIONS
        .iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>();
    for ext in ["xlsx", "csv", "svg", "gif", "zip"] {
        assert!(
            check(b"hello", &format!("file.{ext}"), Some(&allowed)).is_err(),
            "{ext}"
        );
    }
    assert!(check(b"not png", "file.png", Some(&allowed)).is_err());
    assert!(check(&png(), "file.png", Some(&allowed)).is_ok());
    let f = Fixture::new();
    let up = store(&f.state, "a", "report.csv", b"a,b\n1,2").unwrap();
    let mut c = agent_service::open_db(&f.root).unwrap();
    let tx = c
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    assert!(
        admit(
            &tx,
            &f.root,
            "a",
            1,
            "",
            &[json!({"type":"file","receiptId":up["receiptId"]})],
            None,
            Some(&allowed)
        )
        .is_err(),
        "policy is rechecked at submission"
    );
}
fn pdf() -> Vec<u8> {
    let stream = "BT /F1 18 Tf 40 100 Td (Attachment hello) Tj ET";
    let objects=vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned(),"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),format!("<< /Length {} >>\nstream\n{stream}\nendstream",stream.len())];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![0];
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{obj}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).bytes());
    for offset in &offsets[1..] {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            offsets.len()
        )
        .bytes(),
    );
    out
}
#[tokio::test]
async fn attachments_docx_text_and_large_image_normalization() {
    let f = Fixture::new();
    let output=python_command().arg("-c").arg(r#"import io,zipfile,sys
b=io.BytesIO()
with zipfile.ZipFile(b,'w') as z:z.writestr('word/document.xml','<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>需求正文</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>表格资料</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>')
sys.stdout.buffer.write(b.getvalue())"#).output().unwrap();
    assert!(output.status.success());
    let up = store(&f.state, "a", "资料.docx", &output.stdout).unwrap();
    let mut c = agent_service::open_db(&f.root).unwrap();
    let tx = c
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    admit(
        &tx,
        &f.root,
        "a",
        1,
        "",
        &[json!({"type":"file","receiptId":up["receiptId"]})],
        None,
        None,
    )
    .unwrap();
    tx.commit().unwrap();
    let read = read(
        &f.state,
        "a",
        &json!({"attachment_id":up["file"]["attachmentId"]}),
    )
    .await
    .unwrap();
    let text = read["content"].as_str().unwrap_or("");
    assert_eq!(read["parser"], "rust-ooxml-docx");
    let p_pos = text.find("需求正文").expect("paragraph text extracted");
    let t_pos = text.find("| 表格资料 |").expect("table rendered as markdown");
    assert!(p_pos < t_pos, "paragraph must precede table: {text}");
    let mut source = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2048, 2048)
        .write_to(&mut source, image::ImageFormat::Png)
        .unwrap();
    let (copy, meta) = vision_copy(&source.into_inner()).unwrap();
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(copy))
        .with_guessed_format()
        .unwrap()
        .into_dimensions()
        .unwrap();
    assert!(u64::from(w) * u64::from(h) <= crate::media::visual_artifacts::MAX_INPUT_PIXELS);
    assert_eq!(meta["resized"], true);
    let name = leaf(&format!("{}.docx", "中文".repeat(150)));
    assert!(name.len() <= 180 && name.ends_with(".docx"));
}
#[tokio::test]
async fn attachments_pdf_text_and_visual_pages_share_the_same_source() {
    let f = Fixture::new();
    let up = store(&f.state, "a", "brief.pdf", &pdf()).unwrap();
    let id = up["file"]["attachmentId"].clone();
    let mut c = agent_service::open_db(&f.root).unwrap();
    {
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        admit(
            &tx,
            &f.root,
            "a",
            1,
            "阅读",
            &[json!({"type":"file","receiptId":up["receiptId"]})],
            None,
            None,
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let text = read(&f.state, "a", &json!({"attachment_id":id}))
        .await
        .unwrap();
    assert!(
        text["content"]
            .as_str()
            .unwrap()
            .contains("Attachment hello")
    );
    let page = read(&f.state, "a", &json!({"attachment_id":id,"page_index":1}))
        .await
        .unwrap();
    assert!(page["artifact_id"].is_string());
    assert!(
        read(&f.state, "a", &json!({"attachment_id":id,"page_index":2}))
            .await
            .is_err()
    );
}

#[test]
fn model_content_keeps_part_only_text_and_names_the_v2_js_calls() {
    let f = Fixture::new();
    let encoded = base64::engine::general_purpose::STANDARD.encode(png());
    let up = store(&f.state, "a", "brief.md", "材料正文".as_bytes()).unwrap();
    let mut c = agent_service::open_db(&f.root).unwrap();
    let tx = c
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    admit(
        &tx,
        &f.root,
        "a",
        1,
        "",
        &[
            json!({"type":"text","text":"只存在于部件里的文本"}),
            json!({"type":"image","mediaType":"image/png","name":"image.png","data":encoded}),
            json!({"type":"file","receiptId":up["receiptId"]}),
        ],
        None,
        None,
    )
    .unwrap();
    tx.commit().unwrap();
    let parts = model_content(&f.root, "a", 1, "").unwrap();
    let text = parts
        .iter()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("只存在于部件里的文本"),
        "text that only arrived as a content part must still reach the model: {text}"
    );
    let line = |needle: &str| {
        text.lines()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("missing {needle} in {text}"))
            .to_owned()
    };
    let image = line("image_artifact_id");
    assert!(image.contains("vision.view_image"), "{image}");
    assert!(image.contains("\"library\":\"attachments\""), "{image}");
    assert!(image.contains("\"name\":\"read_attachment\""), "{image}");
    let file = line("brief.md");
    assert!(file.contains("attachments.read_attachment"), "{file}");
    assert!(
        file.contains(up["file"]["attachmentId"].as_str().unwrap()),
        "{file}"
    );
    // Growing the prompt later (for example the managed-file note) must not
    // duplicate the user's own text.
    let grown = model_content(
        &f.root,
        "a",
        1,
        "只存在于部件里的文本\n\n[Files changed between turns: x.md]",
    )
    .unwrap();
    let grown = grown
        .iter()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(grown.matches("只存在于部件里的文本").count(), 1, "{grown}");
}

#[test]
fn attachments_total_limit_is_100_mib() {
    assert_eq!(MAX_BYTES, 100 * 1024 * 1024);
    assert_eq!(MAX_TOTAL_BYTES, 100 * 1024 * 1024);
    let f = Fixture::new();
    let part_a = vec![b'a'; 60 * 1024 * 1024];
    let part_b = vec![b'b'; 40 * 1024 * 1024];
    let part_c = vec![b'c'; 1024 * 1024];
    let up_a = store(&f.state, "a", "a.txt", &part_a).unwrap();
    let up_b = store(&f.state, "a", "b.txt", &part_b).unwrap();
    let up_c = store(&f.state, "a", "c.txt", &part_c).unwrap();
    let mut conn = agent_service::open_db(&f.root).unwrap();
    let tx = conn.transaction().unwrap();
    let err = admit(
        &tx,
        &f.root,
        "a",
        1,
        "too large",
        &[
            json!({"type":"file","receiptId":up_a["receiptId"]}),
            json!({"type":"file","receiptId":up_b["receiptId"]}),
            json!({"type":"file","receiptId":up_c["receiptId"]}),
        ],
        None,
        None,
    )
    .unwrap_err();
    assert!(err.to_string().contains("附件总量超过 100 MiB"), "{err:#}");
    tx.rollback().unwrap();

    let tx2 = conn.transaction().unwrap();
    admit(
        &tx2,
        &f.root,
        "a",
        1,
        "within limit",
        &[
            json!({"type":"file","receiptId":up_a["receiptId"]}),
            json!({"type":"file","receiptId":up_b["receiptId"]}),
        ],
        None,
        None,
    )
    .unwrap();
    tx2.commit().unwrap();
}

#[tokio::test]
async fn pptx_text_includes_conversion_notice_and_model_content_hints_page_index() {
    let f = Fixture::new();
    let bytes = std::fs::read(sample_pptx()).unwrap();
    let up = store(&f.state, "a", "ref.pptx", &bytes).unwrap();
    let mut conn = agent_service::open_db(&f.root).unwrap();
    let tx = conn.transaction().unwrap();
    admit(
        &tx,
        &f.root,
        "a",
        1,
        "按这个PPT样式生成",
        &[json!({"type":"file","receiptId":up["receiptId"]})],
        None,
        None,
    )
    .unwrap();
    tx.commit().unwrap();

    let mc = model_content(&f.root, "a", 1, "").unwrap();
    let prompt = mc
        .iter()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(prompt.contains("\"source_kind\":\"user_pptx\""), "{prompt}");
    assert!(prompt.contains("page_index"), "{prompt}");

    let out = read(&f.state, "a", &json!({"attachment_id": up["file"]["attachmentId"]}))
        .await
        .unwrap();
    assert_eq!(out["source_kind"], "converted_from_pptx");
    assert!(out["notice"].as_str().unwrap().contains("PPTX"));
    assert!(out["content"].as_str().unwrap().contains("来源说明"));
    assert!(out["content"].as_str().unwrap().contains("page_index"));
}

#[tokio::test]
async fn pptx_page_index_renders_screenshot_artifact_via_render_server() {
    use axum::{Router, extract::Query, routing::post};
    let f = Fixture::new();
    let mut img = Vec::new();
    image::DynamicImage::new_rgb8(64, 36)
        .write_to(&mut std::io::Cursor::new(&mut img), image::ImageFormat::Png)
        .unwrap();
    let app = Router::new().route(
        "/render",
        post(move |Query(q): Query<std::collections::HashMap<String, String>>, body: axum::body::Bytes| {
            let img = img.clone();
            async move {
                assert!(!body.is_empty());
                if q.get("page").map(String::as_str) == Some("1") {
                    (StatusCode::OK, [("content-type", "image/png")], img).into_response()
                } else {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":{"code":"BAD_PARAMETER","message":"没有该页"}})),
                    )
                        .into_response()
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let render_url = format!("http://{addr}");
    let res = render_pptx_slide_artifact(
        &f.root,
        "a",
        &json!({"attachmentId":"sha256:test","name":"ref.pptx"}),
        &sample_pptx(),
        1,
        &render_url,
        Some(("rcpt-1".into(), 1)),
    )
    .await
    .unwrap();
    assert_eq!(res["page_index"], 1);
    assert_eq!(res["source_kind"], "pptx_rendered_screenshot");
    assert!(res["notice"].as_str().unwrap().contains("PPTX"));
    let id = res["artifact_id"].as_str().unwrap();
    let meta = crate::media::visual_artifacts::metadata(&f.root, "a", id).unwrap();
    assert_eq!(meta["source"], "user_pptx");
    assert_eq!(meta["converted_from"], "pptx");
    assert_eq!(meta["page_index"], 1);

    assert!(
        render_pptx_slide_artifact(
            &f.root,
            "a",
            &json!({"name":"ref.pptx"}),
            &sample_pptx(),
            0,
            &render_url,
            None,
        )
        .await
        .is_err()
    );
    assert!(
        render_pptx_slide_artifact(
            &f.root,
            "a",
            &json!({"name":"ref.pptx"}),
            &sample_pptx(),
            99,
            &render_url,
            None,
        )
        .await
        .is_err()
    );
    srv.abort();
}

#[tokio::test]
async fn markdown_attachment_caches_on_disk_and_supports_outline_search_and_range() {
    let f = Fixture::new();
    let md = b"# \xE6\xA6\x82\xE8\xBF\xB0\n\xE9\x9B\x85\xE7\xA0\xBB\xE6\xB1\x9F\xE7\x9F\xA5\xE8\xAF\x86\xE5\xB9\xB3\xE5\x8F\xB0\xE4\xBB\x8B\xE7\xBB\x8D\n## \xE6\x9E\xB6\xE6\x9E\x84\xE8\xAE\xBE\xE8\xAE\xA1\n\xE8\xBD\xBB\xE9\x87\x8F\xE5\xA4\x9A\xE6\xA8\xA1\xE6\x80\x81\xE7\x9F\xA5\xE8\xAF\x86\xE5\x9B\xBE\xE8\xB0\xB1\xE5\xBC\x95\xE6\x93\x8E\n## \xE8\x90\xBD\xE5\x9C\xB0\xE6\x95\x88\xE6\x9E\x9C\n\xE6\x9F\xA5\xE8\xAF\xA2\xE6\x8F\x90\xE9\x80\x9F 10 \xE5\x80\x8D\n";
    let uploaded = store(&f.state, "a", "proposal.md", md).unwrap();
    let receipt = uploaded["receiptId"].as_str().unwrap().to_owned();
    let id = uploaded["file"]["attachmentId"].as_str().unwrap().to_owned();
    let db = agent_service::open_db(&f.root).unwrap();
    admit(
        &db,
        &f.root,
        "a",
        1,
        "生成 PPT",
        &[json!({"type":"file","receiptId":receipt})],
        None,
        None,
    )
    .unwrap();

    // model_content immediately includes compact outline_preview for fast pure-Rust docs
    let mc = model_content(&f.root, "a", 1, "生成 PPT").unwrap();
    let joined: String = mc
        .iter()
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("outline_preview"), "{joined}");
    assert!(joined.contains("架构设计"), "{joined}");

    // outline mode hits disk cache written by pre-warm or preview
    let outline = read(
        &f.state,
        "a",
        &json!({"attachment_id": id, "mode": "outline"}),
    )
    .await
    .unwrap();
    assert_eq!(outline["format"], "markdown");
    assert_eq!(outline["parser"], "rust-markdown");
    assert_eq!(outline["cached"], true);
    assert_eq!(outline["section_count"], 3);

    // search mode locates exact section
    let search = read(
        &f.state,
        "a",
        &json!({"attachment_id": id, "mode": "search", "query": "多模态知识图谱"}),
    )
    .await
    .unwrap();
    assert_eq!(search["hit_count"], 1);
    assert_eq!(search["hits"][0]["index"], 2);

    // range mode returns only requested section
    let ranged = read(
        &f.state,
        "a",
        &json!({"attachment_id": id, "range": "3"}),
    )
    .await
    .unwrap();
    let content = ranged["content"].as_str().unwrap();
    assert!(content.contains("查询提速 10 倍"));
    assert!(!content.contains("雅砻江知识平台介绍"));
}

#[tokio::test]
async fn docx_embedded_pictures_are_indexed_and_extracted_as_visual_artifacts() {
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    let make_zip = |entries: &[(&str, &[u8])]| -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in entries {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(data).unwrap();
            let comp = enc.finish().unwrap();
            let local_off = out.len() as u32;
            let nb = name.as_bytes();
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(nb);
            out.extend_from_slice(&comp);

            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&8u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(nb);
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    };

    let mut png_buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(320, 160)
        .write_to(&mut png_buf, image::ImageFormat::Png)
        .unwrap();
    let png_bytes = png_buf.into_inner();

    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>
</w:styles>"#
        .as_bytes();
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId5" Target="media/arch.png"/>
</Relationships>"#
        .as_bytes();
    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
        xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>一、总体架构</w:t></w:r></w:p>
<w:p>
  <w:r><w:t>下图展示整体架构：</w:t></w:r>
  <w:r><w:drawing><wp:inline><wp:docPr id="1" name="系统架构图" descr="多模态知识图谱架构"/><a:graphic><a:graphicData><a:blip r:embed="rId5"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>
</w:p>
  </w:body>
</w:document>"#
        .as_bytes();

    let docx_bytes = make_zip(&[
        ("word/styles.xml", styles),
        ("word/_rels/document.xml.rels", rels),
        ("word/document.xml", doc_xml),
        ("word/media/arch.png", &png_bytes),
    ]);

    let f = Fixture::new();
    let up = store(&f.state, "a", "arch.docx", &docx_bytes).unwrap();
    let id = up["file"]["attachmentId"].as_str().unwrap().to_owned();
    let db = agent_service::open_db(&f.root).unwrap();
    admit(
        &db,
        &f.root,
        "a",
        1,
        "根据方案做PPT",
        &[json!({"type":"file","receiptId": up["receiptId"]})],
        None,
        None,
    )
    .unwrap();

    let mc = model_content(&f.root, "a", 1, "根据方案做PPT").unwrap();
    let mc_text: String = mc.iter().filter_map(|v| v["text"].as_str()).collect();
    assert!(mc_text.contains("\"picture_count\":1"), "{mc_text}");
    assert!(mc_text.contains("\"img1\""), "{mc_text}");

    let text_read = read(&f.state, "a", &json!({"attachment_id": id}))
        .await
        .unwrap();
    assert!(
        text_read["content"]
            .as_str()
            .unwrap()
            .contains("[内嵌图片 img1: 系统架构图（多模态知识图谱架构）]")
    );
    assert_eq!(text_read["picture_count"], 1);

    let pic_res = read(
        &f.state,
        "a",
        &json!({"attachment_id": id, "picture": "img1"}),
    )
    .await
    .unwrap();
    let pics = pic_res["pictures"].as_array().unwrap();
    assert_eq!(pics.len(), 1);
    assert_eq!(pics[0]["id"], "img1");
    assert_eq!(pics[0]["name"], "系统架构图");
    assert_eq!(pics[0]["alt"], "多模态知识图谱架构");
    assert_eq!(pics[0]["section_index"], 1);
    assert_eq!(pics[0]["width_px"], 320);
    assert_eq!(pics[0]["height_px"], 160);
    assert_eq!(pics[0]["aspect_ratio"], 2.0);
    let art_id = pics[0]["artifact_id"].as_str().unwrap();
    let meta = crate::media::visual_artifacts::metadata(&f.root, "a", art_id).unwrap();
    assert_eq!(meta["converted_from"], "docx");
    assert_eq!(meta["picture_id"], "img1");
}

#[tokio::test]
async fn read_attachment_save_to_exports_image_into_workspace_and_blocks_escape() {
    let f = Fixture::new();
    let img_bytes = png();
    let up = store(&f.state, "a", "portrait.png", &img_bytes).unwrap();
    let id = up["file"]["attachmentId"].as_str().unwrap().to_owned();
    let db = agent_service::open_db(&f.root).unwrap();
    admit(
        &db,
        &f.root,
        "a",
        1,
        "用素描画出来",
        &[json!({"type":"file","receiptId": up["receiptId"]})],
        None,
        None,
    )
    .unwrap();

    // Model prompt hint must tell the agent about save_to instead of guessing internal paths.
    let mc = model_content(&f.root, "a", 1, "用素描画出来").unwrap();
    let mc_text: String = mc.iter().filter_map(|v| v["text"].as_str()).collect();
    assert!(mc_text.contains("save_to"), "image attachment hint should mention save_to: {mc_text}");

    // Exporting inside workspace succeeds and returns POSIX relative + clean abs paths.
    let res = read(
        &f.state,
        "a",
        &json!({"attachment_id": id, "save_to": "refs/portrait.png"}),
    )
    .await
    .unwrap();
    assert_eq!(res["saved_path"].as_str(), Some("refs/portrait.png"));
    let abs = res["abs_path"].as_str().unwrap();
    assert!(!abs.starts_with(r"\\?\"), "abs_path must strip verbatim prefix: {abs}");
    assert!(std::path::Path::new(abs).is_file());
    assert_eq!(std::fs::read(abs).unwrap(), img_bytes);
    assert!(res["artifact_id"].as_str().is_some());

    // Escaping outside workspace must fail cleanly.
    let escaped = read(
        &f.state,
        "a",
        &json!({"attachment_id": id, "save_to": "../outside.png"}),
    )
    .await;
    assert!(escaped.is_err(), "parent traversal in save_to must be rejected");
}

#[test]
fn small_docs_inline_full_text_while_large_and_overflow_docs_fall_back_to_tool() {
    let f = Fixture::new();
    let small_body = "# 项目周报\n\n本周完成了 1MB 以内小文档直读优化，首轮直接看到全文。";
    let large_body = "长文档段落内容。\n".repeat(5_000); // ~45k chars > INLINE_DOC_MAX_CHARS (32768)
    let up_small = store(&f.state, "a", "weekly.md", small_body.as_bytes()).unwrap();
    let up_large = store(&f.state, "a", "book.md", large_body.as_bytes()).unwrap();

    let db = agent_service::open_db(&f.root).unwrap();
    admit(
        &db,
        &f.root,
        "a",
        1,
        "帮我分析这两份文档",
        &[
            json!({"type":"file","receiptId": up_small["receiptId"]}),
            json!({"type":"file","receiptId": up_large["receiptId"]}),
        ],
        None,
        None,
    )
    .unwrap();

    let parts = model_content(&f.root, "a", 1, "帮我分析这两份文档").unwrap();
    let small_part = parts
        .iter()
        .filter_map(|v| v["text"].as_str())
        .find(|t| t.contains("weekly.md"))
        .expect("missing weekly.md part");
    let large_part = parts
        .iter()
        .filter_map(|v| v["text"].as_str())
        .find(|t| t.contains("book.md"))
        .expect("missing book.md part");

    assert!(small_part.contains("\"inline_content_included\":true"), "{small_part}");
    assert!(small_part.contains("<attachment_content "), "{small_part}");
    assert!(
        small_part.contains("本周完成了 1MB 以内小文档直读优化"),
        "{small_part}"
    );
    assert!(
        small_part.contains("without calling attachments.read_attachment"),
        "{small_part}"
    );

    assert!(!large_part.contains("\"inline_content_included\":true"), "{large_part}");
    assert!(!large_part.contains("<attachment_content "), "{large_part}");
    assert!(large_part.contains("outline_preview"), "{large_part}");
    assert!(
        large_part.contains("Call attachments.read_attachment({ attachment_id })"),
        "{large_part}"
    );
}

#[test]
fn turn_inline_budget_caps_total_inlined_chars_across_multiple_files() {
    let f = Fixture::new();
    // Each file is ~26k chars (fits single-file 32k limit, but 2 together exceed 48k turn budget).
    let doc1 = format!("# Doc1\n{}", "A".repeat(26_000));
    let doc2 = format!("# Doc2\n{}", "B".repeat(26_000));
    let up1 = store(&f.state, "a", "one.md", doc1.as_bytes()).unwrap();
    let up2 = store(&f.state, "a", "two.md", doc2.as_bytes()).unwrap();

    let db = agent_service::open_db(&f.root).unwrap();
    admit(
        &db,
        &f.root,
        "a",
        1,
        "一起分析",
        &[
            json!({"type":"file","receiptId": up1["receiptId"]}),
            json!({"type":"file","receiptId": up2["receiptId"]}),
        ],
        None,
        None,
    )
    .unwrap();

    let parts = model_content(&f.root, "a", 1, "一起分析").unwrap();
    let p1 = parts
        .iter()
        .filter_map(|v| v["text"].as_str())
        .find(|t| t.contains("one.md"))
        .unwrap();
    let p2 = parts
        .iter()
        .filter_map(|v| v["text"].as_str())
        .find(|t| t.contains("two.md"))
        .unwrap();

    assert!(p1.contains("\"inline_content_included\":true"));
    assert!(p1.contains("<attachment_content "));
    assert!(!p2.contains("\"inline_content_included\":true"));
    assert!(!p2.contains("<attachment_content "));
}

#[test]
fn mostly_scanned_pdf_does_not_claim_complete_inline_text() {
    let scanned = doc_index::ParsedDocument {
        version: 2,
        format: "pdf".into(),
        parser: "python-pdf-cached".into(),
        total_chars: 120,
        warnings: vec![],
        sections: vec![
            doc_index::DocSection {
                index: 1,
                kind: "page".into(),
                level: 1,
                title: "第 1 页 · （扫描页/低文字页）".into(),
                char_offset: 0,
                char_len: 60,
                meta: Some(json!({"page": 1, "needs_vision": true})),
            },
            doc_index::DocSection {
                index: 2,
                kind: "page".into(),
                level: 1,
                title: "第 2 页 · （扫描页/低文字页）".into(),
                char_offset: 60,
                char_len: 60,
                meta: Some(json!({"page": 2, "needs_vision": true})),
            },
        ],
        pictures: vec![],
        full_text: "=== 第 1 页 ===\n（本页无提取文字）\n=== 第 2 页 ===\n（本页无提取文字）\n".into(),
    };
    assert!(scanned.has_low_text_pages());
    assert!(scanned.is_mostly_scanned());
}

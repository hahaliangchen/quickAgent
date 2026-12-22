use base64::{engine::general_purpose::STANDARD, Engine};
use lopdf::{
    content::{Content, Operation},
    dictionary, Object, Stream,
};
use rust_pdf::{
    annotate::{self, Annotation, Mark},
    inspect, render, sample, server,
    tool_rpc::OUTPUT_LIMIT,
    transform::{self, PageOp},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn sample() -> Vec<u8> {
    sample::generate().unwrap()
}
fn doc(bytes: &[u8]) -> lopdf::Document {
    rust_pdf::load(bytes).unwrap()
}
fn saved(pdf: lopdf::Document) -> lopdf::Document {
    doc(&rust_pdf::save(pdf).unwrap())
}
fn text(doc: &lopdf::Document, page: u32) -> String {
    doc.extract_text(&[page]).unwrap()
}

#[test]
fn sample_inspection_and_paginated_text_search() {
    let pdf = doc(&sample());
    let info = inspect::inspect(&pdf);
    assert_eq!(info.page_count, 3);
    assert_eq!(info.title.as_deref(), Some("The Paper Trail"));
    assert_eq!(info.author.as_deref(), Some("PDF Studio"));
    assert_eq!(
        (
            info.pages[0].width,
            info.pages[0].height,
            info.pages[0].rotation
        ),
        (612.0, 792.0, 0)
    );
    assert_eq!(
        info.outline
            .iter()
            .map(|x| x.page.unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let mut got = String::new();
    let (mut page, mut offset) = (1, 0);
    loop {
        let chunk = inspect::read_pages(&pdf, page, Some(2), offset, 41).unwrap();
        for p in chunk.pages {
            got.push_str(&p.text);
        }
        let Some(next) = chunk.next_page else {
            break;
        };
        page = next;
        offset = chunk.next_char_offset;
    }
    assert_eq!(got, format!("{}{}", text(&pdf, 1), text(&pdf, 2)));
    assert!(inspect::search(&pdf, "KEYWORD", true, 1, 0, 20)
        .unwrap()
        .matches
        .is_empty());
    let hits = inspect::search(&pdf, "KEYWORD", false, 1, 0, 1).unwrap();
    assert_eq!(hits.matches[0].page, 1);
    assert_eq!(hits.next_page, Some(2));
    let tail = inspect::search(&pdf, "KEYWORD", false, 2, hits.next_char_offset, 20).unwrap();
    assert_eq!(
        tail.matches.iter().map(|v| v.page).collect::<Vec<_>>(),
        vec![2, 3]
    );
}

#[test]
fn page_operations_preserve_content_and_inherited_resources() {
    let bytes = sample();
    let original = doc(&bytes);
    let mut edited = doc(&bytes);
    transform::modify(
        &mut edited,
        &[
            PageOp {
                page: 3,
                rotation: 90,
            },
            PageOp {
                page: 1,
                rotation: 0,
            },
        ],
    )
    .unwrap();
    let edited = saved(edited);
    let info = inspect::inspect(&edited);
    assert_eq!(info.page_count, 2);
    assert_eq!(info.pages[0].rotation, 90);
    assert_eq!(
        edited.get_page_content(edited.get_pages()[&1]).unwrap(),
        original.get_page_content(original.get_pages()[&3]).unwrap()
    );
    assert_eq!(text(&edited, 1), text(&original, 3));
    assert_eq!(text(&edited, 2), text(&original, 1));
    assert_eq!(info.outline[0].page, Some(2));
    let removed = original.get_pages()[&2];
    assert!(!edited.objects.contains_key(&removed));
    for stream in original.get_page_contents(removed) {
        assert!(!edited.objects.contains_key(&stream));
    }
    let merged = saved(transform::merge(vec![doc(&bytes), doc(&bytes)]).unwrap());
    assert_eq!(merged.get_pages().len(), 6);
    assert!(
        inspect::inspect(&merged).outline.len() >= 2,
        "merged PDF should keep outlines from all source documents"
    );
    for p in 1..=6 {
        assert_eq!(text(&merged, p), text(&original, (p - 1) % 3 + 1));
    }
    let mut split = merged;
    transform::split(&mut split, "1,3").unwrap();
    let split = saved(split);
    assert_eq!(split.get_pages().len(), 2);
    assert_eq!(text(&split, 2), text(&original, 3));
    for ranges in ["0", "2-1", "1,1", "1,", "1-4"] {
        assert!(transform::parse_ranges(ranges, 3).is_err());
    }
}

fn png() -> String {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let img = image::RgbaImage::from_fn(100, 40, |x, y| {
        image::Rgba([15, 78, 63, if x > 10 && y > 5 { 255 } else { 0 }])
    });
    img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    STANDARD.encode(bytes.into_inner())
}

#[test]
fn vector_and_rgba_appearances_are_non_destructive() {
    let bytes = sample();
    let mut pdf = doc(&bytes);
    let marks = [
        Mark::Highlight {
            rect: [56.0, 423.0, 220.0, 16.0],
            color: None,
        },
        Mark::Box {
            rect: [56.0, 350.0, 130.0, 90.0],
            color: None,
        },
        Mark::Arrow {
            from: [100.0, 100.0],
            to: [140.0, 130.0],
            color: None,
        },
        Mark::Pen {
            points: vec![[80.0, 100.0], [90.0, 130.0]],
            color: None,
        },
        Mark::Png {
            png_base64: png(),
            matrix: [50.0, 0.0, 0.0, 20.0, 60.0, 300.0],
        },
    ]
    .map(|mark| Annotation { page: 1, mark });
    annotate::add(&mut pdf, &marks).unwrap();
    let pdf = saved(pdf);
    let original = doc(&bytes);
    assert_eq!(text(&pdf, 1).trim_end(), text(&original, 1).trim_end());
    let page = pdf.get_pages()[&1];
    let original_page = original.get_pages()[&1];
    let streams = pdf.get_page_contents(page);
    assert_eq!(streams.len(), 3);
    assert_eq!(
        pdf.get_object(streams[1])
            .unwrap()
            .as_stream()
            .unwrap()
            .content,
        original
            .get_object(original.get_page_contents(original_page)[0])
            .unwrap()
            .as_stream()
            .unwrap()
            .content
    );
    let appearance = pdf.get_object(streams[2]).unwrap().as_stream().unwrap();
    let operations = Content::decode(&appearance.content).unwrap().operations;
    for op in ["gs", "re", "S", "Do"] {
        assert!(operations.iter().any(|o| o.operator == op));
    }
    let image = pdf
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .find(|s| s.dict.has(b"SMask"))
        .unwrap();
    assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), 100);
    let mask = pdf
        .get_object(image.dict.get(b"SMask").unwrap().as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap()
        .get_plain_content()
        .unwrap();
    assert_eq!((mask[0], mask[1000 + 15]), (0, 255));
    let annotated = rust_pdf::save(pdf).unwrap();
    assert!(render::pages(&annotated, &[1], 90).unwrap()[0]
        .1
        .starts_with(render::PNG_HEADER));
}

#[test]
fn render_real_png_and_validate_selection() {
    let images = render::pages(&sample(), &[3, 1], 96).unwrap();
    assert_eq!(images.iter().map(|i| i.0).collect::<Vec<_>>(), [3, 1]);
    for (_, bytes) in images {
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (816, 1056));
    }
    assert!(render::pages(&sample(), &[0], 96).is_err());
    assert!(render::pages(&sample(), &[1, 1], 96).is_err());
}

fn rpc_in(root: &Path, claim: &Path, method: &str, tool: &str, args: Value) -> Value {
    rpc_with_limit(root, claim, method, tool, args, None)
}
fn rpc_with_limit(
    root: &Path,
    claim: &Path,
    method: &str,
    tool: &str,
    args: Value,
    limit: Option<u64>,
) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pdf-server"));
    cmd.arg("--tool")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(limit) = limit {
        cmd.env("PDF_MAX_BYTES", limit.to_string());
    }
    let mut child = cmd.spawn().unwrap();
    writeln!(child.stdin.take().unwrap(),"{}",json!({"jsonrpc":"2.0","id":29,"method":method,"params":{"name":tool,"arguments":args,"workspace_root":claim}})).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stdout.len() <= OUTPUT_LIMIT);
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["id"], 29);
    assert_eq!(value["jsonrpc"], "2.0");
    value
}
fn rpc(root: &Path, tool: &str, args: Value) -> Value {
    rpc_in(root, root, "tools/call", &format!("pdf__{tool}"), args)
}

#[test]
fn all_eight_stdio_tools_and_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("sample.pdf"), sample()).unwrap();
    for (tool, args, field, expected) in [
        (
            "inspect",
            json!({"path":"sample.pdf"}),
            "page_count",
            json!(3),
        ),
        (
            "read_pages",
            json!({"path":"sample.pdf","max_chars":20}),
            "next_page",
            json!(1),
        ),
        (
            "search",
            json!({"path":"sample.pdf","query":"KEYWORD","limit":1}),
            "next_page",
            json!(2),
        ),
        (
            "merge",
            json!({"paths":["sample.pdf","sample.pdf"],"output_path":"merged.pdf"}),
            "page_count",
            json!(6),
        ),
        (
            "split",
            json!({"path":"sample.pdf","ranges":"1,3","output_path":"split.pdf"}),
            "page_count",
            json!(2),
        ),
        (
            "modify_pages",
            json!({"path":"sample.pdf","page_ops":[{"page":3,"rotation":90}],"output_path":"edited.pdf"}),
            "page_count",
            json!(1),
        ),
        (
            "add_annotations",
            json!({"path":"sample.pdf","annotations":[{"page":1,"kind":"text","at":[56,250],"text":"Reviewed"},{"page":1,"kind":"png","matrix":[50,0,0,20,60,300],"pngBase64":png()}],"output_path":"marked.pdf"}),
            "page_count",
            json!(3),
        ),
        (
            "render_pages",
            json!({"path":"sample.pdf","pages":[2],"output_dir":"images","dpi":96}),
            "dpi",
            json!(96),
        ),
    ] {
        let value = rpc(root, tool, args);
        assert_eq!(value["result"][field], expected, "{tool}: {value}");
    }
    assert!(fs::read(root.join("images/page-2.png"))
        .unwrap()
        .starts_with(render::PNG_HEADER));
    assert!(text(&doc(&fs::read(root.join("marked.pdf")).unwrap()), 1).contains("Reviewed"));
    assert_eq!(
        inspect::inspect(&doc(&fs::read(root.join("edited.pdf")).unwrap())).pages[0].rotation,
        90
    );
}

#[test]
fn workspace_rejects_traversal_symlinks_and_accidental_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let other = tempfile::tempdir().unwrap();
    fs::write(root.join("sample.pdf"), sample()).unwrap();
    let outside = other.path().join("other.pdf");
    fs::write(&outside, sample()).unwrap();
    for path in [
        "../sample.pdf",
        "nested/../../sample.pdf",
        "sample.png",
        outside.to_str().unwrap(),
    ] {
        assert!(rpc(root, "inspect", json!({"path":path}))["error"].is_object());
    }
    assert!(rpc_in(
        root,
        Path::new("relative-workspace"),
        "tools/call",
        "pdf__inspect",
        json!({"path":"sample.pdf"})
    )["error"]
        .is_object());
    assert!(rpc_in(
        root,
        &other.path().join("missing-workspace"),
        "tools/call",
        "pdf__inspect",
        json!({"path":"sample.pdf"})
    )["error"]
        .is_object());
    // QuickAgent launches package command tools with current_dir = plugin_root while
    // passing the active user workspace in params.workspace_root.
    assert_eq!(
        rpc_in(
            other.path(),
            root,
            "tools/call",
            "pdf__inspect",
            json!({"path":"sample.pdf"})
        )["result"]["page_count"],
        3
    );
    assert!(rpc_in(
        other.path(),
        root,
        "tools/call",
        "pdf__inspect",
        json!({"path":"other.pdf"})
    )["error"]
        .is_object());
    assert_eq!(
        rpc_in(root, root, "not/a/method", "pdf__inspect", json!({}))["error"]["code"],
        -32601
    );
    let original = fs::read(root.join("sample.pdf")).unwrap();
    assert!(rpc(
        root,
        "split",
        json!({"path":"sample.pdf","ranges":"1","output_path":"sample.pdf"})
    )["error"]
        .is_object());
    assert_eq!(fs::read(root.join("sample.pdf")).unwrap(), original);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("outside.pdf")).unwrap();
        std::os::unix::fs::symlink(other.path(), root.join("outside")).unwrap();
        assert!(rpc(root, "inspect", json!({"path":"outside.pdf"}))["error"].is_object());
        for path in ["outside/fresh.pdf", "outside.pdf"] {
            assert!(rpc(
                root,
                "split",
                json!({"path":"sample.pdf","ranges":"1","output_path":path,"overwrite":true})
            )["error"]
                .is_object());
        }
        assert!(rpc(
            root,
            "render_pages",
            json!({"path":"sample.pdf","pages":[1],"output_dir":"outside/nested"})
        )["error"]
            .is_object());
        assert!(!other.path().join("nested").exists());
        assert!(!other.path().join("fresh.pdf").exists());
        assert_eq!(fs::read(&outside).unwrap(), original);
    }
    assert_eq!(
        rpc(
            root,
            "split",
            json!({"path":"sample.pdf","ranges":"1","output_path":"sample.pdf","overwrite":true})
        )["result"]["page_count"],
        1
    );
}

#[test]
fn long_single_page_continues_without_losing_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut pdf = doc(&sample());
    let original_id = pdf.get_pages()[&1];
    let long = "abcdefghij".repeat(11_489);
    let content = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec![Object::Name(b"F1".to_vec()), 13.into()]),
            Operation::new("Tj", vec![Object::string_literal(long)]),
            Operation::new("ET", vec![]),
        ],
    };
    let stream = pdf.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    pdf.get_dictionary_mut(original_id)
        .unwrap()
        .set("Contents", stream);
    let original = text(&pdf, 1);
    assert!(original.len() > 100_000);
    fs::write(root.join("long.pdf"), rust_pdf::save(pdf).unwrap()).unwrap();
    let mut offset = 0;
    let mut got = String::new();
    let mut calls = 0;
    loop {
        let value = rpc(
            root,
            "read_pages",
            json!({"path":"long.pdf","end_page":1,"char_offset":offset,"max_chars":1_000_000}),
        );
        let data = &value["result"];
        assert!(data.is_object(), "{value}");
        got.push_str(data["pages"][0]["text"].as_str().unwrap());
        calls += 1;
        if data["next_page"].is_null() {
            break;
        }
        assert_eq!(data["next_page"], 1);
        offset = data["next_char_offset"].as_u64().unwrap();
        assert!(calls <= 5);
    }
    assert_eq!(calls, 4);
    assert_eq!(got, original);
}

#[test]
fn accepts_quickagent_bind_address() {
    assert_eq!(
        server::bind_address(Some("127.0.0.1:34567"), Some("bad"))
            .unwrap()
            .to_string(),
        "127.0.0.1:34567"
    );
    assert_eq!(
        server::bind_address(None, None).unwrap().to_string(),
        "127.0.0.1:8082"
    );
    assert_eq!(
        server::bind_address(Some("::1"), Some("9080"))
            .unwrap()
            .to_string(),
        "[::1]:9080"
    );
    assert!(server::bind_address(Some("invalid"), None).is_err());
}

const MIB: usize = 1024 * 1024;

// Three searchable pages: a lightweight cover followed by two pages with
// genuine 4096×3072 RGB raster data; no unreferenced or trailing padding.
fn scan_fixture(path: &Path) {
    let mut pdf = doc(&sample());
    let mut seed = 0x1234_5678u32;
    for (&number, &id) in pdf.get_pages().iter().skip(1) {
        let mut data = vec![0; 36 * MIB];
        for word in data.chunks_exact_mut(4) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            word.copy_from_slice(&seed.to_le_bytes());
        }
        let raster = pdf.add_object(Stream::new(
            dictionary! {
                "Type"=>"XObject", "Subtype"=>"Image", "Width"=>4096, "Height"=>3072,
                "ColorSpace"=>"DeviceRGB", "BitsPerComponent"=>8
            },
            data,
        ));
        let parent = pdf
            .get_dictionary(id)
            .unwrap()
            .get(b"Parent")
            .unwrap()
            .as_reference()
            .unwrap();
        let resource = pdf
            .get_dictionary(parent)
            .unwrap()
            .get(b"Resources")
            .unwrap()
            .as_reference()
            .unwrap();
        let mut resources = pdf.get_dictionary(resource).unwrap().clone();
        resources.set("XObject", dictionary! {"Scan"=>raster});
        pdf.get_dictionary_mut(id)
            .unwrap()
            .set("Resources", resources);
        let original = pdf.get_page_contents(id);
        let paint = pdf.add_object(Stream::new(
            dictionary! {},
            b"q 470 0 0 160 68 255 cm /Scan Do Q".to_vec(),
        ));
        pdf.get_dictionary_mut(id).unwrap().set(
            "Contents",
            original
                .into_iter()
                .chain([paint])
                .map(Object::Reference)
                .collect::<Vec<_>>(),
        );
        assert!(number == 2 || number == 3);
    }
    let mut writer = std::io::BufWriter::new(fs::File::create(path).unwrap());
    rust_pdf::save_to_writer(pdf, &mut writer).unwrap();
    writer.flush().unwrap();
    assert!(fs::metadata(path).unwrap().len() > (72 * MIB) as u64);
}

#[test]
fn large_scan_all_eight_tools_and_input_limit() {
    let workspace = tempfile::tempdir().unwrap();
    let plugin = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let input = root.join("scan.pdf");
    scan_fixture(&input);
    if let Some(fixture) = std::env::var_os("PDF_TEST_FIXTURE") {
        fs::copy(&input, fixture).unwrap();
    }
    fs::write(root.join("small.pdf"), sample()).unwrap();
    let call = |tool: &str, args| {
        rpc_in(
            plugin.path(),
            root,
            "tools/call",
            &format!("pdf__{tool}"),
            args,
        )
    };
    for (tool, args, field, expected) in [
        ("inspect", json!({"path":"scan.pdf"}), "page_count", 3),
        (
            "read_pages",
            json!({"path":"scan.pdf","max_chars":20}),
            "next_page",
            1,
        ),
        (
            "search",
            json!({"path":"scan.pdf","query":"KEYWORD","limit":1}),
            "next_page",
            2,
        ),
        (
            "merge",
            json!({"paths":["scan.pdf","small.pdf"],"output_path":"merged.pdf"}),
            "page_count",
            6,
        ),
        (
            "split",
            json!({"path":"scan.pdf","ranges":"2,1","output_path":"split.pdf"}),
            "page_count",
            2,
        ),
        (
            "modify_pages",
            json!({"path":"scan.pdf","page_ops":[{"page":3,"rotation":90}],"output_path":"rotated.pdf"}),
            "page_count",
            1,
        ),
        (
            "add_annotations",
            json!({"path":"scan.pdf","annotations":[{"page":1,"kind":"text","at":[56,250],"text":"Reviewed"}],"output_path":"marked.pdf"}),
            "page_count",
            3,
        ),
        (
            "render_pages",
            json!({"path":"scan.pdf","pages":[2],"output_dir":"images","dpi":96}),
            "dpi",
            96,
        ),
    ] {
        let reply = call(tool, args);
        assert_eq!(reply["result"][field], expected, "{tool}: {reply}");
    }
    let bytes = fs::read(root.join("images/page-2.png")).unwrap();
    assert!(bytes.starts_with(render::PNG_HEADER));
    assert!(text(&rust_pdf::load_file(&root.join("marked.pdf")).unwrap(), 1).contains("Reviewed"));
    assert_eq!(
        inspect::inspect(&rust_pdf::load_file(&root.join("rotated.pdf")).unwrap()).pages[0]
            .rotation,
        90
    );
    let denied = rpc_with_limit(
        plugin.path(),
        root,
        "tools/call",
        "pdf__inspect",
        json!({"path":"scan.pdf"}),
        Some(64 * MIB as u64),
    );
    assert!(denied["error"]["message"]
        .as_str()
        .unwrap()
        .contains("PDF_MAX_BYTES"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&input, root.join("inside-link.pdf")).unwrap();
        symlink(root, root.join("inside-dir")).unwrap();
        for path in ["inside-link.pdf", "inside-dir/scan.pdf"] {
            assert!(call(
                "render_pages",
                json!({"path":path,"pages":[2],"output_dir":"images"})
            )["error"]
                .is_object());
        }
        // Rename the path and replace it with a link after opening the input.
        let opened = fs::File::open(&input).unwrap();
        fs::rename(&input, root.join("moved.pdf")).unwrap();
        fs::write(plugin.path().join("not-a-pdf"), b"not a PDF").unwrap();
        symlink(plugin.path().join("not-a-pdf"), &input).unwrap();
        assert!(render::pages_from_file(&opened, &[1], 72).unwrap()[0]
            .1
            .starts_with(render::PNG_HEADER));
        assert!(call(
            "render_pages",
            json!({"path":"scan.pdf","pages":[1],"output_dir":"images"})
        )["error"]
            .is_object());
    }
}

fn chinese_png() -> String {
    // Bitmap glyphs for 中 and 文, with transparency and 2× pixels.
    let glyphs = [
        [0x10, 0x10, 0x7c, 0x54, 0x54, 0x7c, 0x10, 0x10],
        [0x10, 0x08, 0x7e, 0x24, 0x18, 0x18, 0x24, 0x42],
    ];
    let img = image::RgbaImage::from_fn(32, 16, |x, y| {
        let has_pixel = glyphs[x as usize / 16][y as usize / 2] & (0x80 >> (x % 16 / 2)) != 0;
        image::Rgba([203, 0, 180, if has_pixel { 255 } else { 0 }])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    STANDARD.encode(bytes.into_inner())
}

mod http {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::{Request, StatusCode},
        response::Response,
        Router,
    };
    use std::io::{BufReader, Read};
    use tower::ServiceExt;

    async fn send(app: &Router, req: Request<Body>) -> Response {
        app.clone().oneshot(req).await.unwrap()
    }
    async fn post(app: &Router, path: &str, value: Value) -> Response {
        send(
            app,
            Request::post(path)
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
        )
        .await
    }
    async fn json(response: Response) -> Value {
        let bytes = to_bytes(response.into_body(), MIB).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }
    async fn create(app: &Router) -> String {
        let reply = post(app, "/api/pdf/uploads", Value::Null).await;
        assert_eq!(reply.status(), StatusCode::CREATED);
        json(reply).await["docId"].as_str().unwrap().to_string()
    }
    async fn chunk(app: &Router, id: &str, offset: usize, body: Body) -> Response {
        send(
            app,
            Request::put(format!("/api/pdf/uploads/{id}"))
                .header("x-chunk-offset", offset)
                .body(body)
                .unwrap(),
        )
        .await
    }
    async fn upload(app: &Router, input: impl Read) -> String {
        let id = create(app).await;
        let mut input = BufReader::new(input);
        let mut offset = 0;
        loop {
            let mut block = Vec::with_capacity(8 * MIB);
            (&mut input)
                .take((8 * MIB) as u64)
                .read_to_end(&mut block)
                .unwrap();
            if block.is_empty() {
                break;
            }
            let end = offset + block.len();
            let reply = chunk(app, &id, offset, Body::from(block)).await;
            assert_eq!(reply.status(), StatusCode::OK);
            assert_eq!(json(reply).await["size"], end);
            offset = end;
        }
        id
    }
    async fn delete(app: &Router, id: &str) {
        assert_eq!(
            send(
                app,
                Request::delete(format!("/api/pdf/uploads/{id}"))
                    .body(Body::empty())
                    .unwrap()
            )
            .await
            .status(),
            StatusCode::NO_CONTENT
        );
    }

    #[tokio::test]
    async fn large_upload_draft_export_split_merge_and_cleanup() {
        let artifacts = tempfile::tempdir().unwrap();
        let input = artifacts.path().join("scan.pdf");
        scan_fixture(&input);
        let store = tempfile::tempdir().unwrap();
        let path = store.path().to_owned();
        let app = server::router_with_tempdir(store);
        let id = upload(&app, fs::File::open(&input).unwrap()).await;
        let extra = upload(&app, &sample()[..]).await;
        assert_eq!(fs::read_dir(&path).unwrap().count(), 2);
        let info = post(&app, "/api/pdf/inspect", json!({"docId":id})).await;
        assert_eq!(json(info).await["page_count"], 3);
        let raw = fs::read(&input).unwrap();
        let raw = futures_util::stream::iter(
            raw.chunks(256 * 1024)
                .map(axum::body::Bytes::copy_from_slice)
                .collect::<Vec<_>>()
                .into_iter()
                .map(Ok::<_, std::io::Error>),
        );
        let info = send(
            &app,
            Request::post("/api/pdf/inspect")
                .header("content-type", "application/pdf")
                .body(Body::from_stream(raw))
                .unwrap(),
        )
        .await;
        assert_eq!(json(info).await["page_count"], 3);
        let draft = json!({"docId":id,"pageOps":[{"page":2,"rotation":0},{"page":1,"rotation":90},{"page":3,"rotation":0}],
            "annotations":[{"page":2,"kind":"png","matrix":[64,0,0,32,150,290],"pngBase64":chinese_png()}]});
        let mut split = draft.clone();
        split["ranges"] = json!("1-2");
        let mut reference = None;
        for (action, request, page_count, min_size) in [
            ("export", draft.clone(), 3, 72 * MIB),
            ("split", split, 2, 36 * MIB),
            (
                "merge",
                json!({"primary":draft,"extraDocIds":[extra]}),
                6,
                72 * MIB,
            ),
        ] {
            let response = post(&app, &format!("/api/pdf/{action}"), request).await;
            assert_eq!(response.status(), StatusCode::OK, "{action}");
            assert_eq!(response.headers()["content-type"], "application/pdf");
            let len = response.headers()["content-length"]
                .to_str()
                .unwrap()
                .parse::<usize>()
                .unwrap();
            assert!(len > min_size);
            let mut stream = response.into_body().into_data_stream();
            use futures_util::StreamExt;
            let mut file = tempfile::tempfile().unwrap();
            let mut actual = 0;
            while let Some(bytes) = stream.next().await {
                let bytes = bytes.unwrap();
                assert!(bytes.len() <= 64 * 1024);
                actual += bytes.len();
                file.write_all(&bytes).unwrap();
            }
            assert_eq!(actual, len);
            assert_eq!(
                fs::read_dir(&path).unwrap().count(),
                2,
                "output left a temporary file"
            );
            use std::io::Seek;
            file.rewind().unwrap();
            let result = rust_pdf::load_reader(BufReader::new(&file), len as u64).unwrap();
            let meta = inspect::inspect(&result);
            assert_eq!(meta.page_count, page_count);
            assert!(text(&result, 1).contains("A Better Review"));
            assert!(text(&result, 2).contains("The Paper Trail"));
            assert_eq!(meta.pages[1].rotation, 90);
            let png = render::pages_from_file(&file, &[2], 96)
                .unwrap()
                .pop()
                .unwrap()
                .1;
            let rendered = image::load_from_memory(&png).unwrap().to_rgb8();
            assert!(
                rendered
                    .pixels()
                    .filter(|p| p[0] > 140 && p[1] < 70 && p[2] > 120)
                    .count()
                    > 200
            );
            if let Some(reference) = &reference {
                assert_eq!(reference, &rendered, "{action} changed the marked page");
            } else {
                reference = Some(rendered);
            }
        }
        delete(&app, &id).await;
        delete(&app, &extra).await;
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
        let missing = post(&app, "/api/pdf/export", json!({"docId":id})).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(json(missing).await["docId"], id);
        drop(app);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn bad_chunks_roll_back_and_abandoned_legacy_response_releases_slot() {
        let store = tempfile::tempdir().unwrap();
        let path = store.path().to_owned();
        let app = server::router_with_tempdir(store);
        let id = create(&app).await;
        assert_eq!(
            chunk(&app, &id, 1, Body::from("bad")).await.status(),
            StatusCode::CONFLICT
        );
        let aborted = [
            Ok(axum::body::Bytes::from_static(b"partial")),
            Err(std::io::Error::other("disconnect")),
        ];
        assert_eq!(
            chunk(
                &app,
                &id,
                0,
                Body::from_stream(futures_util::stream::iter(aborted))
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        let segments = std::iter::repeat_n(
            Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(vec![0; MIB])),
            17,
        );
        assert_eq!(
            chunk(
                &app,
                &id,
                0,
                Body::from_stream(futures_util::stream::iter(segments))
            )
            .await
            .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        let bytes = sample();
        let valid = chunk(&app, &id, 0, Body::from(bytes.clone())).await;
        assert_eq!(json(valid).await["size"], bytes.len());
        assert_eq!(
            json(post(&app, "/api/pdf/inspect", json!({"docId":id})).await).await["page_count"],
            3
        );
        delete(&app, &id).await;
        let data = STANDARD.encode(bytes);
        let mut held = Vec::new();
        for (action, req) in [
            ("export", json!({"pdfBase64":data})),
            ("split", json!({"pdfBase64":data,"ranges":"1"})),
            ("merge", json!({"filesBase64":[data,data]})),
            ("export", json!({"pdfBase64":data})),
        ] {
            let reply = post(&app, &format!("/api/pdf/{action}"), req).await;
            assert_eq!(reply.status(), StatusCode::OK);
            held.push(reply);
        }
        assert!(tokio::time::timeout(
            std::time::Duration::from_millis(30),
            post(&app, "/api/pdf/export", json!({"pdfBase64":data}))
        )
        .await
        .is_err());
        drop(held.pop());
        let freed = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            post(&app, "/api/pdf/export", json!({"pdfBase64":data})),
        )
        .await
        .unwrap();
        assert_eq!(freed.status(), StatusCode::OK);
        drop(held);
        drop(freed);
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
    }

    #[test]
    fn extended_pdf_tools_watermark_page_numbers_metadata_and_focus() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("doc.pdf"), sample()).unwrap();

        let call_tool = |name: &str, arguments: serde_json::Value| -> serde_json::Value {
            let mut child = Command::new(env!("CARGO_BIN_EXE_pdf-server"))
                .arg("--tool")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let req = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": name,
                    "workspace_root": root,
                    "arguments": arguments
                }
            });
            writeln!(child.stdin.take().unwrap(), "{req}").unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            assert!(val.get("error").is_none(), "{val}");
            val["result"].clone()
        };

        let wm = call_tool(
            "pdf__watermark",
            json!({
                "path": "doc.pdf",
                "output_path": "wm.pdf",
                "text": "CONFIDENTIAL",
                "opacity": 0.25,
                "color": "#DC2626"
            }),
        );
        assert_eq!(wm["stamped_pages"], 3);

        let pn = call_tool(
            "pdf__add_page_numbers",
            json!({
                "path": "wm.pdf",
                "output_path": "numbered.pdf",
                "position": "bottom_center",
                "prefix": "Page "
            }),
        );
        assert_eq!(pn["stamped_pages"], 3);

        let meta = call_tool(
            "pdf__edit_metadata",
            json!({
                "path": "numbered.pdf",
                "output_path": "final.pdf",
                "title": "安全审计报告",
                "author": "QuickAgent"
            }),
        );
        assert_eq!(meta["updated_metadata"], true);

        let info = call_tool("pdf__inspect", json!({ "path": "final.pdf" }));
        assert_eq!(info["title"], "安全审计报告");
        assert_eq!(info["author"], "QuickAgent");
        assert_eq!(info["page_count"], 3);

        let focus = call_tool(
            "pdf__focus_view",
            json!({
                "path": "final.pdf",
                "page": 2,
                "search_query": "CONFIDENTIAL",
                "continuous_view": true,
                "message": "已跳转到第 2 页"
            }),
        );
        assert_eq!(focus["ok"], true);
        assert_eq!(focus["page"], 2);
    }
}

#[test]
fn chinese_text_stamp_and_a0_auto_downsample() {
    let mut pdf = doc(&sample());
    annotate::add(
        &mut pdf,
        &[Annotation {
            page: 1,
            mark: Mark::Text {
                at: [72.0, 680.0],
                text: "工程复核通过：断面尺寸核对无误".into(),
                size: 16.0,
                color: None,
            },
        }],
    )
    .expect("Chinese text stamp should succeed");
    let annotated = rust_pdf::save(pdf).unwrap();
    let rendered = render::pages(&annotated, &[1], 72).unwrap();
    assert!(rendered[0].1.starts_with(render::PNG_HEADER));

    // Create an A0 engineering sheet (3370 x 2384 pt) and request 250 DPI -> should auto-downsample cleanly.
    let mut a0 = lopdf::Document::with_version("1.5");
    let pages_id = a0.new_object_id();
    let content_id = a0.add_object(lopdf::Stream::new(lopdf::dictionary! {}, Vec::new()));
    let page_id = a0.add_object(lopdf::dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 3370.into(), 2384.into()],
        "Contents" => content_id,
    });
    a0.objects.insert(
        pages_id,
        lopdf::Object::Dictionary(lopdf::dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        }),
    );
    let cat_id = a0.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    a0.trailer.set("Root", cat_id);
    let a0_bytes = rust_pdf::save(a0).unwrap();
    let mut tmp = tempfile::tempfile().unwrap();
    std::io::Write::write_all(&mut tmp, &a0_bytes).unwrap();
    std::io::Seek::rewind(&mut tmp).unwrap();
    let pages = render::pages_from_file_detailed(&tmp, &[1], 250).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].dpi < 250 && pages[0].dpi >= 72);
    assert_eq!(pages[0].downsampled_from, Some(250));
    assert!(pages[0].png.starts_with(render::PNG_HEADER));
}

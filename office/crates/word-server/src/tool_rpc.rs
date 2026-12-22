use crate::{
    ast::{Align, Block, BlockStyle, Cell as AstCell, Comment, Document, Margins, Media, Row, Run},
    ooxml, ops,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const INPUT: usize = 1024 * 1024 + 1;
const OUTPUT: usize = 200 * 1024;
const PAGE: usize = OUTPUT - 4096;
const MAX_FILE: u64 = 64 * 1024 * 1024;
pub const TOOLS: [&str; 16] = [
    "word__get_outline",
    "word__read_blocks",
    "word__replace_block",
    "word__insert_blocks",
    "word__delete_blocks",
    "word__update_table_cell",
    "word__search_replace",
    "word__create_docx",
    "word__format_blocks",
    "word__set_page_setup",
    "word__modify_table",
    "word__insert_image",
    "word__focus_view",
    "word__apply_preset_style",
    "word__manage_comments",
    "word__insert_toc",
];

pub fn stdio() -> Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(INPUT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let parsed = if bytes.len() > INPUT {
        None
    } else {
        serde_json::from_slice::<Value>(&bytes).ok()
    };
    let response = if let Some(r) = parsed {
        if let Some(response) = request(&r) {
            response
        } else {
            return Ok(());
        }
    } else {
        error(&Value::Null, -32700, "invalid or oversized JSON request")
    };
    let mut out = serde_json::to_vec(&response)?;
    if out.len() >= OUTPUT {
        out = serde_json::to_vec(&error(
            &response["id"],
            -32002,
            "response exceeds the 200 KiB limit",
        ))?;
    }
    if out.len() >= OUTPUT {
        out = serde_json::to_vec(&error(&Value::Null, -32600, "request id too large"))?;
    }
    out.push(b'\n');
    std::io::stdout().lock().write_all(&out)?;
    Ok(())
}
fn error(id: &Value, code: i32, msg: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg.chars().take(480).collect::<String>()}})
}
fn request(r: &Value) -> Option<Value> {
    let id = &r["id"];
    if r["jsonrpc"] != "2.0"
        || !r["method"].is_string()
        || !(id.is_null() || id.is_number() || id.as_str().is_some_and(|x| x.len() <= 512))
    {
        return Some(error(&Value::Null, -32600, "invalid JSON-RPC request"));
    }
    r.get("id")?; // A notification has no response and cannot invoke a file mutation.
    if r["method"] != "tools/call" {
        return Some(error(id, -32601, "method not found"));
    }
    let p = &r["params"];
    let (Some(name), Some(root)) = (p["name"].as_str(), p["workspace_root"].as_str()) else {
        return Some(error(id, -32602, "name and workspace_root are required"));
    };
    if !TOOLS.contains(&name) {
        return Some(error(id, -32602, "unknown command tool"));
    }
    if !p["arguments"].is_object() {
        return Some(error(id, -32602, "arguments must be an object"));
    }
    Some(match invoke(name, Path::new(root), &p["arguments"]) {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err(e) => error(id, -32602, &format!("{e:#}")),
    })
}

#[derive(Deserialize)]
struct PathArg {
    path: String,
}
#[derive(Deserialize)]
struct ReadArgs {
    #[serde(default)]
    start_index: usize,
    #[serde(default = "limit")]
    limit: usize,
    block_ids: Option<Vec<String>>,
    #[serde(default)]
    fragment_offset: usize,
}
fn limit() -> usize {
    50
}
#[derive(Deserialize)]
struct Replace {
    block_id: String,
    runs: Option<Vec<Run>>,
    text: Option<String>,
    align: Option<Align>,
    block_style: Option<BlockStyle>,
}
#[derive(Deserialize)]
struct Insert {
    after_block_id: Option<String>,
    blocks: Vec<Block>,
}
#[derive(Deserialize)]
struct Delete {
    block_ids: Vec<String>,
}
#[derive(Deserialize)]
struct Cell {
    table_id: String,
    row: usize,
    col: usize,
    runs: Option<Vec<Run>>,
    text: Option<String>,
}
#[derive(Deserialize)]
struct Search {
    query: String,
    replacement: String,
    #[serde(default)]
    case_sensitive: bool,
    #[serde(default)]
    dry_run: bool,
}
#[derive(Deserialize)]
struct Create {
    document: Option<Document>,
    title: Option<String>,
    #[serde(default)]
    blocks: Vec<Block>,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RunStylePatch {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<String>,
    highlight: Option<String>,
    font_size_pt: Option<f64>,
    font_family: Option<String>,
    vert_align: Option<String>,
    link: Option<String>,
    #[serde(default)]
    clear_color: bool,
    #[serde(default)]
    clear_highlight: bool,
    #[serde(default)]
    clear_formatting: bool,
}
#[derive(Deserialize)]
struct FormatBlocks {
    block_ids: Vec<String>,
    align: Option<Align>,
    block_kind: Option<String>,
    line_spacing: Option<f64>,
    first_line_indent_chars: Option<f64>,
    indent_level: Option<u8>,
    space_before_pt: Option<f64>,
    space_after_pt: Option<f64>,
    shading: Option<String>,
    border_left: Option<String>,
    border_box: Option<String>,
    divider: Option<bool>,
    run_style: Option<RunStylePatch>,
}
#[derive(Deserialize)]
struct SetPageSetup {
    title: Option<String>,
    preset: Option<String>,
    orientation: Option<String>,
    width_mm: Option<f64>,
    height_mm: Option<f64>,
    margin_preset: Option<String>,
    margins_mm: Option<Margins>,
    header_text: Option<String>,
    footer_text: Option<String>,
    show_page_numbers: Option<bool>,
    watermark_text: Option<String>,
    background_color: Option<String>,
}
#[derive(Deserialize)]
struct ModifyTable {
    table_id: String,
    operation: String,
    row: Option<usize>,
    col: Option<usize>,
    cells: Option<Vec<String>>,
    header: Option<String>,
    values: Option<Vec<String>>,
    shading: Option<String>,
    col_span: Option<u8>,
}
#[derive(Deserialize)]
struct ApplyPresetStyleArgs {
    preset: String,
}
#[derive(Deserialize)]
struct ManageCommentsArgs {
    action: String, // list | add | resolve | delete
    #[serde(default)]
    comment_id: Option<String>,
    #[serde(default)]
    block_id: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    resolved: Option<bool>,
}
#[derive(Deserialize)]
struct InsertImage {
    image_path: String,
    after_block_id: Option<String>,
    width_px: Option<f64>,
    alt: Option<String>,
}
#[derive(Deserialize)]
struct FocusView {
    block_id: Option<String>,
    find_query: Option<String>,
    zoom_pct: Option<u16>,
    open_inspector: Option<bool>,
    message: Option<String>,
}
fn args<T: DeserializeOwned>(v: &Value) -> Result<T> {
    Ok(serde_json::from_value(v.clone())?)
}

fn safe_workspace_file(root: &Path, requested: &str) -> Result<PathBuf> {
    ensure!(root.is_absolute(), "workspace_root must be absolute");
    let root = root.canonicalize().context("invalid workspace root")?;
    ensure!(root.is_dir(), "workspace_root is not a directory");
    let filename = Path::new(requested);
    ensure!(
        !filename
            .components()
            .any(|c| c == std::path::Component::ParentDir),
        "parent traversal is not allowed"
    );
    let p = root.join(filename);
    let meta = fs::symlink_metadata(&p).context("cannot open file path")?;
    ensure!(!meta.is_symlink(), "file path must not be a symbolic link");
    let f = p.canonicalize()?;
    ensure!(
        f.starts_with(&root) && f.is_file(),
        "path is outside workspace or is not a file"
    );
    Ok(f)
}

fn probe_image_mime_and_size(bytes: &[u8]) -> Option<(&'static str, f64, f64)> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]).max(1) as f64;
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]).max(1) as f64;
        return Some(("image/png", w, h));
    }
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]).max(1) as f64;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]).max(1) as f64;
        return Some(("image/gif", w, h));
    }
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]])
            .unsigned_abs()
            .max(1) as f64;
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]])
            .unsigned_abs()
            .max(1) as f64;
        return Some(("image/bmp", w, h));
    }
    if bytes.len() >= 4 && bytes.starts_with(b"\xff\xd8\xff") {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            i += 2;
            if marker == 0xD8
                || marker == 0xD9
                || marker == 0x01
                || (0xD0..=0xD7).contains(&marker)
            {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
                && i + 7 < bytes.len()
            {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]).max(1) as f64;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]).max(1) as f64;
                return Some(("image/jpeg", w, h));
            }
            if seg_len < 2 {
                break;
            }
            i += seg_len;
        }
        return Some(("image/jpeg", 420.0, 280.0));
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return Some(("image/tiff", 420.0, 280.0));
    }
    None
}

fn next_unique_id(doc: &Document, prefix: &str) -> String {
    let mut used = HashSet::new();
    for b in &doc.blocks {
        used.insert(b.id().to_owned());
        if let Block::Table { rows, .. } = b {
            for r in rows {
                used.insert(r.id.clone());
                for c in &r.cells {
                    used.insert(c.id.clone());
                    for cb in &c.blocks {
                        used.insert(cb.id().to_owned());
                    }
                }
            }
        }
    }
    for k in doc.media.keys() {
        used.insert(k.clone());
    }
    (1u64..)
        .map(|n| format!("{prefix}-{n}"))
        .find(|cand| !used.contains(cand))
        .unwrap()
}

fn fnv1a_128_hex(data: &[u8]) -> String {
    let mut hash: u128 = 0x6c62272e07bb0142_62b821756295c58d;
    for &b in data {
        hash ^= u128::from(b);
        hash = hash.wrapping_mul(0x0000000001000000_000000000000013b);
    }
    format!("{hash:032x}_{}", data.len())
}

fn convert_legacy_doc_bytes(bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(bytes.len() <= MAX_FILE as usize, "DOC exceeds file budget");
    let cache_dir = std::env::temp_dir().join("quickagent-office-tool-cache");
    let key = fnv1a_128_hex(bytes);
    let cached = cache_dir.join(format!("{key}.docx"));
    if let Ok(data) = std::fs::read(&cached)
        && !data.is_empty()
    {
        return Ok(data);
    }
    let staging = tempfile::tempdir()?;
    let profile = staging.path().join("lo_profile");
    let out_dir = staging.path().join("out");
    fs::create_dir_all(&profile)?;
    fs::create_dir_all(&out_dir)?;
    let in_file = staging.path().join("input.doc");
    fs::write(&in_file, bytes)?;
    let bin = std::env::var("QUICKAGENT_LIBREOFFICE_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "soffice".to_owned());
    let output = std::process::Command::new(&bin)
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--norestore", "--convert-to", "docx", "--outdir"])
        .arg(&out_dir)
        .arg(&in_file)
        .output()
        .with_context(|| format!("failed to start LibreOffice ({bin}) for .doc conversion; install libreoffice-writer"))?;
    let out_file = out_dir.join("input.docx");
    ensure!(
        output.status.success() && out_file.is_file(),
        "LibreOffice failed to convert .doc (install libreoffice-writer): {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let converted = fs::read(&out_file)?;
    ensure!(converted.len() <= MAX_FILE as usize, "DOCX exceeds file budget");
    if fs::create_dir_all(&cache_dir).is_ok() {
        let tmp = cache_dir.join(format!("{key}.docx.tmp.{}", std::process::id()));
        if fs::write(&tmp, &converted).is_ok() {
            let _ = fs::rename(&tmp, &cached);
        }
    }
    Ok(converted)
}

fn safe_path(root: &Path, requested: &str, allow_new: bool) -> Result<(PathBuf, bool)> {
    ensure!(root.is_absolute(), "workspace_root must be absolute");
    let root = root.canonicalize().context("invalid workspace root")?;
    ensure!(root.is_dir(), "workspace_root is not a directory");
    let filename = Path::new(requested);
    let ext = filename
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    let is_doc = match ext.as_deref() {
        Some("docx") => false,
        Some("doc") => true,
        _ => bail!("path must end in .docx or .doc"),
    };
    ensure!(
        !filename
            .components()
            .any(|c| c == std::path::Component::ParentDir),
        "parent traversal is not allowed"
    );
    let p = root.join(filename);
    match fs::symlink_metadata(&p) {
        Ok(meta) => {
            ensure!(!meta.is_symlink(), "DOCX path must not be a symbolic link");
            let f = p.canonicalize()?;
            ensure!(
                f.starts_with(&root) && f.is_file(),
                "path is outside workspace or is not a file"
            );
            Ok((f, is_doc))
        }
        Err(e) if allow_new && e.kind() == std::io::ErrorKind::NotFound => {
            let parent = p
                .parent()
                .context("missing parent directory")?
                .canonicalize()?;
            ensure!(
                parent.starts_with(&root) && parent.is_dir(),
                "parent is outside the workspace"
            );
            Ok((parent.join(p.file_name().context("missing file name")?), is_doc))
        }
        Err(e) => Err(e).context("cannot open DOCX path"),
    }
}
fn save(p: &Path, doc: &Document, overwrite: bool) -> Result<()> {
    let data = ooxml::export(doc)?;
    ensure!(data.len() <= MAX_FILE as usize, "DOCX exceeds file budget");
    let mut file = tempfile::NamedTempFile::new_in(p.parent().context("missing parent")?)?;
    file.write_all(&data)?;
    if let Ok(m) = fs::metadata(p) {
        file.as_file().set_permissions(m.permissions())?;
    }
    file.as_file().sync_all()?;
    if overwrite {
        file.persist(p)?;
    } else {
        file.persist_noclobber(p)?;
    }
    Ok(())
}
fn read(p: &Path, is_doc: bool) -> Result<Document> {
    let mut private = Vec::new();
    fs::File::open(p)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut private)?;
    ensure!(
        private.len() <= MAX_FILE as usize,
        "DOCX exceeds file budget"
    );
    if is_doc {
        let converted = convert_legacy_doc_bytes(&private)?;
        ooxml::parse(&converted)
    } else {
        ooxml::parse(&private)
    }
}
fn runs(old: &[Run], text: Option<String>, runs: Option<Vec<Run>>) -> Result<Vec<Run>> {
    match (text, runs) {
        (Some(text), None) => Ok(vec![Run {
            text,
            ..old.first().cloned().unwrap_or_default()
        }]),
        (None, Some(runs)) => Ok(runs),
        _ => bail!("supply exactly one of text or runs"),
    }
}
fn invoke(name: &str, root: &Path, v: &Value) -> Result<Value> {
    let PathArg { path } = args(v)?;
    let (file, is_doc) = safe_path(root, &path, name == "word__create_docx")?;
    ensure!(
        !is_doc || matches!(name, "word__get_outline" | "word__read_blocks"),
        "老版 .doc 仅支持只读读取（word__get_outline / word__read_blocks）；如需编辑请另存为 .docx"
    );
    if name == "word__create_docx" {
        let a: Create = args(v)?;
        let mut d = a.document.unwrap_or_else(|| Document {
            title: a.title.unwrap_or_else(|| Document::default().title),
            blocks: a.blocks,
            ..Document::default()
        });
        d.preserved_package_base64 = None;
        save(&file, &d, a.overwrite)?;
        return Ok(json!({"created":true,"block_count":d.blocks.len()}));
    }
    let mut d = read(&file, is_doc)?;
    match name {
        "word__get_outline" => {
            let a: ReadArgs = args(v)?;
            ensure!(
                a.block_ids.is_none(),
                "block_ids applies only to read_blocks"
            );
            let list = d.blocks.iter().filter_map(ops::heading).collect::<Vec<_>>();
            page(
                &list,
                &a,
                "outline",
                json!({"word_count":ops::word_count(&d),"block_count":d.blocks.len(),"table_count":d.blocks.iter().filter(|b|matches!(b,Block::Table{..})).count()}),
            )
        }
        "word__read_blocks" => {
            let a: ReadArgs = args(v)?;
            let list = if let Some(ids) = &a.block_ids {
                let map = d
                    .blocks
                    .iter()
                    .map(|b| (b.id(), b))
                    .collect::<std::collections::HashMap<_, _>>();
                ids.iter()
                    .map(|id| {
                        map.get(id.as_str())
                            .copied()
                            .with_context(|| format!("block not found: {id}"))
                    })
                    .collect::<Result<Vec<_>>>()?
            } else {
                d.blocks.iter().collect()
            };
            page(&list, &a, "blocks", json!({}))
        }
        "word__replace_block" => {
            let a: Replace = args(v)?;
            let block = d
                .blocks
                .iter_mut()
                .find(|b| b.id() == a.block_id)
                .context("block not found")?;
            let r = block.runs_mut().context("not a text block")?;
            *r = runs(r, a.text, a.runs)?;
            if let Some(new_align) = a.align {
                match block {
                    Block::Heading { align, .. } | Block::Paragraph { align, .. } => {
                        *align = new_align;
                    }
                    _ => {}
                }
            }
            if let Some(st) = a.block_style {
                if st.is_empty() {
                    d.block_styles.remove(&a.block_id);
                } else {
                    d.block_styles.insert(a.block_id.clone(), st);
                }
            }
            save(&file, &d, true)?;
            Ok(json!({"updated":true,"block_id":a.block_id}))
        }
        "word__insert_blocks" => {
            let a: Insert = args(v)?;
            let at = a
                .after_block_id
                .map(|id| {
                    d.blocks
                        .iter()
                        .position(|b| b.id() == id)
                        .map(|i| i + 1)
                        .context("anchor block not found")
                })
                .transpose()?
                .unwrap_or(0);
            let inserted_ids: Vec<String> = a.blocks.iter().map(|b| b.id().to_owned()).collect();
            let count = a.blocks.len();
            d.blocks.splice(at..at, a.blocks);
            save(&file, &d, true)?;
            Ok(json!({"inserted":count,"block_ids":inserted_ids}))
        }
        "word__delete_blocks" => {
            let a: Delete = args(v)?;
            let ids: HashSet<_> = a.block_ids.iter().map(String::as_str).collect();
            let count = d.blocks.iter().filter(|b| ids.contains(b.id())).count();
            ensure!(count == ids.len(), "one or more block IDs were not found");
            d.blocks.retain(|b| !ids.contains(b.id()));
            save(&file, &d, true)?;
            Ok(json!({"deleted":count}))
        }
        "word__update_table_cell" => {
            let a: Cell = args(v)?;
            let blocks = ops::table_cell(&mut d, &a.table_id, a.row, a.col)?;
            let first = blocks
                .first_mut()
                .and_then(Block::runs_mut)
                .context("no editable paragraph in cell")?;
            *first = runs(first, a.text, a.runs)?;
            save(&file, &d, true)?;
            Ok(json!({"updated":true}))
        }
        "word__search_replace" => {
            let a: Search = args(v)?;
            let count = ops::replace(
                &mut d,
                &a.query,
                &a.replacement,
                a.case_sensitive,
                a.dry_run,
            )?;
            if count > 0 && !a.dry_run {
                save(&file, &d, true)?;
            }
            Ok(json!({"matches":count,"dry_run":a.dry_run}))
        }
        "word__format_blocks" => {
            let a: FormatBlocks = args(v)?;
            ensure!(!a.block_ids.is_empty(), "block_ids must not be empty");
            let target_ids: HashSet<&str> = a.block_ids.iter().map(String::as_str).collect();
            let found = d
                .blocks
                .iter()
                .filter(|b| target_ids.contains(b.id()))
                .count();
            ensure!(found == target_ids.len(), "one or more block IDs were not found");
            for block in &mut d.blocks {
                if !target_ids.contains(block.id()) {
                    continue;
                }
                let id = block.id().to_owned();
                if let Some(kind) = a.block_kind.as_deref()
                    && let Some(runs_vec) = block.runs().map(|r| r.to_vec())
                {
                    let cur_align = match block {
                        Block::Heading { align, .. } | Block::Paragraph { align, .. } => *align,
                        _ => Align::Left,
                    };
                    *block = match kind {
                        "paragraph" => Block::Paragraph { id: id.clone(), align: cur_align, runs: runs_vec },
                        "heading1" => Block::Heading { id: id.clone(), level: 1, align: cur_align, runs: runs_vec },
                        "heading2" => Block::Heading { id: id.clone(), level: 2, align: cur_align, runs: runs_vec },
                        "heading3" => Block::Heading { id: id.clone(), level: 3, align: cur_align, runs: runs_vec },
                        "heading4" => Block::Heading { id: id.clone(), level: 4, align: cur_align, runs: runs_vec },
                        "bullet_list" => Block::ListItem { id: id.clone(), ordered: false, level: 0, runs: runs_vec },
                        "ordered_list" => Block::ListItem { id: id.clone(), ordered: true, level: 0, runs: runs_vec },
                        other => bail!("unsupported block_kind: {other}"),
                    };
                }
                if let Some(new_align) = a.align {
                    match block {
                        Block::Heading { align, .. } | Block::Paragraph { align, .. } => {
                            *align = new_align;
                        }
                        _ => {}
                    }
                }
                if let Some(lvl) = a.indent_level {
                    if let Block::ListItem { level, .. } = block {
                        *level = lvl.min(8);
                    }
                }
                if let Some(patch) = &a.run_style
                    && let Some(runs_mut) = block.runs_mut()
                {
                    for r in runs_mut.iter_mut() {
                        if patch.clear_formatting {
                            r.bold = None;
                            r.italic = None;
                            r.underline = None;
                            r.strike = None;
                            r.color = None;
                            r.highlight = None;
                            r.font_size_pt = None;
                            r.font_family = None;
                            r.vert_align = None;
                            r.link = None;
                        }
                        if let Some(v) = patch.bold { r.bold = Some(v); }
                        if let Some(v) = patch.italic { r.italic = Some(v); }
                        if let Some(v) = patch.underline { r.underline = Some(v); }
                        if let Some(v) = patch.strike { r.strike = Some(v); }
                        if patch.clear_color { r.color = None; }
                        if let Some(c) = &patch.color { r.color = Some(c.clone()); }
                        if patch.clear_highlight { r.highlight = None; }
                        if let Some(h) = &patch.highlight { r.highlight = Some(h.clone()); }
                        if let Some(sz) = patch.font_size_pt { r.font_size_pt = Some(sz); }
                        if let Some(ff) = &patch.font_family {
                            r.font_family = if ff.trim().is_empty() { None } else { Some(ff.clone()) };
                        }
                        if let Some(va) = &patch.vert_align {
                            r.vert_align = if va.trim().is_empty() || va == "baseline" {
                                None
                            } else {
                                Some(va.clone())
                            };
                        }
                        if let Some(lk) = &patch.link {
                            if lk.trim().is_empty() {
                                r.link = None;
                            } else {
                                r.link = Some(lk.clone());
                                r.color.get_or_insert_with(|| "#1D4ED8".into());
                                r.underline = Some(true);
                            }
                        }
                    }
                }
                if a.line_spacing.is_some()
                    || a.first_line_indent_chars.is_some()
                    || a.space_before_pt.is_some()
                    || a.space_after_pt.is_some()
                    || a.shading.is_some()
                    || a.border_left.is_some()
                    || a.border_box.is_some()
                    || a.divider.is_some()
                    || (a.indent_level.is_some() && !matches!(block, Block::ListItem { .. }))
                    || a.run_style.as_ref().is_some_and(|p| p.clear_formatting)
                {
                    let mut st = d.block_styles.get(&id).cloned().unwrap_or_default();
                    if a.run_style.as_ref().is_some_and(|p| p.clear_formatting) {
                        st = BlockStyle::default();
                    }
                    if let Some(ls) = a.line_spacing {
                        ensure!((0.5..=4.0).contains(&ls), "line_spacing must be 0.5..=4.0");
                        st.line_spacing = if (ls - 1.15).abs() < 0.01 { None } else { Some(ls) };
                    }
                    if let Some(fl) = a.first_line_indent_chars {
                        ensure!((0.0..=16.0).contains(&fl), "first_line_indent_chars must be 0..=16");
                        st.first_line_indent_chars = (fl > 0.0).then_some(fl);
                    }
                    if let Some(sb) = a.space_before_pt {
                        st.space_before_pt = (sb > 0.0).then_some(sb.clamp(0.0, 120.0));
                    }
                    if let Some(sa) = a.space_after_pt {
                        st.space_after_pt = (sa > 0.0).then_some(sa.clamp(0.0, 120.0));
                    }
                    if let Some(shd) = &a.shading {
                        st.shading = (!shd.trim().is_empty() && shd != "none").then(|| shd.clone());
                    }
                    if let Some(bl) = &a.border_left {
                        st.border_left = (!bl.trim().is_empty() && bl != "none").then(|| bl.clone());
                    }
                    if let Some(bb) = &a.border_box {
                        st.border_box = (!bb.trim().is_empty() && bb != "none").then(|| bb.clone());
                    }
                    if let Some(div) = a.divider {
                        st.divider = div;
                    }
                    if let Some(lvl) = a.indent_level
                        && !matches!(block, Block::ListItem { .. })
                    {
                        let clamped = lvl.min(6);
                        st.indent_level = (clamped > 0).then_some(clamped);
                    }
                    if st.is_empty() {
                        d.block_styles.remove(&id);
                    } else {
                        d.block_styles.insert(id, st);
                    }
                }
            }
            save(&file, &d, true)?;
            Ok(json!({"formatted":found,"block_ids":a.block_ids}))
        }
        "word__set_page_setup" => {
            let a: SetPageSetup = args(v)?;
            if let Some(title) = a.title {
                d.title = title;
            }
            if let Some(preset) = a.preset.as_deref() {
                let (w, h) = match preset {
                    "a4_portrait" => (210.0, 297.0),
                    "a4_landscape" => (297.0, 210.0),
                    "letter" => (215.9, 279.4),
                    "b5" => (176.0, 250.0),
                    other => bail!("unsupported page preset: {other}"),
                };
                d.page.width_mm = w;
                d.page.height_mm = h;
            }
            if let Some(w) = a.width_mm { d.page.width_mm = w; }
            if let Some(h) = a.height_mm { d.page.height_mm = h; }
            if let Some(orient) = a.orientation.as_deref() {
                let (min_d, max_d) = (
                    d.page.width_mm.min(d.page.height_mm),
                    d.page.width_mm.max(d.page.height_mm),
                );
                match orient {
                    "landscape" => {
                        d.page.width_mm = max_d;
                        d.page.height_mm = min_d;
                    }
                    "portrait" => {
                        d.page.width_mm = min_d;
                        d.page.height_mm = max_d;
                    }
                    other => bail!("unsupported orientation: {other}"),
                }
            }
            if let Some(mp) = a.margin_preset.as_deref() {
                d.page.margins_mm = match mp {
                    "standard" => Margins { top: 25.4, right: 25.4, bottom: 25.4, left: 25.4 },
                    "moderate" => Margins { top: 22.0, right: 19.0, bottom: 22.0, left: 19.0 },
                    "narrow" => Margins { top: 12.7, right: 12.7, bottom: 12.7, left: 12.7 },
                    "wide" => Margins { top: 25.4, right: 38.0, bottom: 25.4, left: 38.0 },
                    other => bail!("unsupported margin preset: {other}"),
                };
            }
            if let Some(m) = a.margins_mm { d.page.margins_mm = m; }
            if let Some(hdr) = a.header_text {
                d.page.header_text = (!hdr.trim().is_empty()).then_some(hdr);
            }
            if let Some(ftr) = a.footer_text {
                d.page.footer_text = (!ftr.trim().is_empty()).then_some(ftr);
            }
            if let Some(show) = a.show_page_numbers {
                d.page.show_page_numbers = show;
            }
            if let Some(wm) = a.watermark_text {
                d.page.watermark_text = (!wm.trim().is_empty()).then_some(wm);
            }
            if let Some(bg) = a.background_color {
                d.page.background_color = (!bg.trim().is_empty() && bg != "none").then_some(bg);
            }
            save(&file, &d, true)?;
            Ok(json!({"updated":true,"page":d.page,"title":d.title}))
        }
        "word__modify_table" => {
            let a: ModifyTable = args(v)?;
            let idx = d
                .blocks
                .iter()
                .position(|b| b.id() == a.table_id)
                .context("table not found")?;
            let (row_count, col_count) = match &d.blocks[idx] {
                Block::Table { rows, .. } => (
                    rows.len(),
                    rows.first().map(|r| r.cells.len()).unwrap_or(0),
                ),
                _ => bail!("block is not a table"),
            };
            match a.operation.as_str() {
                "add_row" => {
                    let insert_at = a.row.unwrap_or(row_count).min(row_count);
                    let row_id = next_unique_id(&d, "tr");
                    let texts = a.cells.unwrap_or_default();
                    let mut cells = Vec::with_capacity(col_count.max(1));
                    for ci in 0..col_count.max(1) {
                        let txt = texts.get(ci).cloned().unwrap_or_default();
                        cells.push(AstCell {
                            id: format!("{row_id}-c{ci}"),
                            blocks: vec![Block::Paragraph {
                                id: format!("{row_id}-p{ci}"),
                                align: Align::Left,
                                runs: vec![Run { text: txt, ..Run::default() }],
                            }],
                            shading: None,
                            col_span: None,
                        });
                    }
                    if let Block::Table { rows, .. } = &mut d.blocks[idx] {
                        rows.insert(insert_at, Row { id: row_id, cells });
                    }
                }
                "remove_row" => {
                    let target = a.row.context("row index is required for remove_row")?;
                    ensure!(row_count > 1 && target < row_count, "invalid row index or table would become empty");
                    if let Block::Table { rows, .. } = &mut d.blocks[idx] {
                        rows.remove(target);
                    }
                }
                "add_col" => {
                    let insert_c = a.col.unwrap_or(col_count).min(col_count);
                    let col_tag = next_unique_id(&d, "col");
                    let values = a.values.unwrap_or_default();
                    let header = a.header.unwrap_or_else(|| "新列".into());
                    if let Block::Table { rows, .. } = &mut d.blocks[idx] {
                        for (ri, row) in rows.iter_mut().enumerate() {
                            let txt = if ri == 0 {
                                values.first().cloned().unwrap_or_else(|| header.clone())
                            } else {
                                values.get(ri).cloned().unwrap_or_default()
                            };
                            let pos = insert_c.min(row.cells.len());
                            row.cells.insert(
                                pos,
                                AstCell {
                                    id: format!("{col_tag}-tc{ri}"),
                                    blocks: vec![Block::Paragraph {
                                        id: format!("{col_tag}-tp{ri}"),
                                        align: Align::Left,
                                        runs: vec![Run {
                                            text: txt,
                                            bold: (ri == 0).then_some(true),
                                            ..Run::default()
                                        }],
                                    }],
                                    shading: None,
                                    col_span: None,
                                },
                            );
                        }
                    }
                }
                "remove_col" => {
                    let target = a.col.context("col index is required for remove_col")?;
                    ensure!(col_count > 1 && target < col_count, "invalid col index or table would become empty");
                    if let Block::Table { rows, .. } = &mut d.blocks[idx] {
                        for row in rows.iter_mut() {
                            if target < row.cells.len() {
                                row.cells.remove(target);
                            }
                        }
                    }
                }
                "set_cell_shading" => {
                    let r = a.row.context("row index required")?;
                    let c = a.col.context("col index required")?;
                    if let Block::Table { rows, .. } = &mut d.blocks[idx] {
                        let cell = rows
                            .get_mut(r)
                            .and_then(|row| row.cells.get_mut(c))
                            .context("cell out of range")?;
                        cell.shading = a
                            .shading
                            .filter(|s| !s.trim().is_empty() && s != "none");
                    }
                }
                "set_col_span" => {
                    let r = a.row.context("row index required")?;
                    let c = a.col.context("col index required")?;
                    if let Block::Table { rows, .. } = &mut d.blocks[idx] {
                        let cell = rows
                            .get_mut(r)
                            .and_then(|row| row.cells.get_mut(c))
                            .context("cell out of range")?;
                        cell.col_span = a.col_span.filter(|&n| n > 1);
                    }
                }
                other => bail!("unsupported table operation: {other}"),
            }
            save(&file, &d, true)?;
            let (new_rows, new_cols) = match &d.blocks[idx] {
                Block::Table { rows, .. } => (rows.len(), rows.first().map(|r| r.cells.len()).unwrap_or(0)),
                _ => (0, 0),
            };
            Ok(json!({"updated":true,"table_id":a.table_id,"rows":new_rows,"cols":new_cols}))
        }
        "word__insert_image" => {
            let a: InsertImage = args(v)?;
            let img_file = safe_workspace_file(root, &a.image_path)?;
            let bytes = fs::read(&img_file).context("cannot read image file")?;
            ensure!(bytes.len() <= 20 * 1024 * 1024, "image exceeds 20 MiB limit");
            let (mime, nat_w, nat_h) = probe_image_mime_and_size(&bytes)
                .context("unsupported image format (supported: PNG, JPEG, GIF, BMP, TIFF)")?;
            let width_px = a
                .width_px
                .unwrap_or_else(|| nat_w.min(420.0))
                .clamp(48.0, 600.0);
            let height_px = ((nat_h / nat_w.max(1.0)) * width_px).clamp(32.0, 800.0);
            let media_id = next_unique_id(&d, "img");
            let block_id = next_unique_id(&d, "pic");
            let alt = a.alt.unwrap_or_else(|| {
                img_file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image")
                    .to_owned()
            });
            let at = a
                .after_block_id
                .map(|id| {
                    d.blocks
                        .iter()
                        .position(|b| b.id() == id)
                        .map(|i| i + 1)
                        .context("anchor block not found")
                })
                .transpose()?
                .unwrap_or(d.blocks.len());
            d.media.insert(
                media_id.clone(),
                Media {
                    mime: mime.to_owned(),
                    data_base64: B64.encode(&bytes),
                },
            );
            d.blocks.insert(
                at,
                Block::Image {
                    id: block_id.clone(),
                    media_id: media_id.clone(),
                    width_px,
                    height_px,
                    alt,
                },
            );
            save(&file, &d, true)?;
            Ok(json!({"inserted":true,"block_id":block_id,"media_id":media_id,"width_px":width_px,"height_px":height_px}))
        }
        "word__focus_view" => {
            let a: FocusView = args(v)?;
            if let Some(bid) = &a.block_id {
                ensure!(
                    d.blocks.iter().any(|b| b.id() == bid),
                    "block not found: {bid}"
                );
            }
            Ok(json!({
                "ok": true,
                "path": path,
                "block_id": a.block_id,
                "find_query": a.find_query,
                "zoom_pct": a.zoom_pct,
                "open_inspector": a.open_inspector,
                "message": a.message,
            }))
        }
        "word__apply_preset_style" => {
            let a: ApplyPresetStyleArgs = args(v)?;
            let preset = ops::PresetStyle::from_str_loose(&a.preset)
                .context("unknown preset (use official_doc / academic_paper / modern_tech)")?;
            let count = ops::apply_preset_style(&mut d, preset);
            save(&file, &d, true)?;
            Ok(json!({"updated":true,"preset":preset.label(),"styled_blocks":count}))
        }
        "word__manage_comments" => {
            let a: ManageCommentsArgs = args(v)?;
            match a.action.trim().to_ascii_lowercase().as_str() {
                "list" => Ok(json!({"comments":d.comments,"count":d.comments.len()})),
                "add" => {
                    let block_id = a.block_id.context("block_id is required")?;
                    let text = a.text.context("text is required")?;
                    ensure!(!text.trim().is_empty(), "comment text cannot be empty");
                    ensure!(
                        d.blocks.iter().any(|b| b.id() == block_id),
                        "block not found: {block_id}"
                    );
                    let next_num = d
                        .comments
                        .iter()
                        .filter_map(|c| c.id.parse::<u64>().ok())
                        .max()
                        .unwrap_or(0)
                        + 1;
                    let cid = next_num.to_string();
                    d.comments.push(Comment {
                        id: cid.clone(),
                        block_id: block_id.clone(),
                        author: a.author.unwrap_or_else(|| "QuickAgent AI".into()),
                        text,
                        resolved: false,
                        created_at: String::new(),
                    });
                    save(&file, &d, true)?;
                    Ok(json!({"added":true,"comment_id":cid,"block_id":block_id,"count":d.comments.len()}))
                }
                "resolve" => {
                    let cid = a.comment_id.context("comment_id is required")?;
                    let c = d
                        .comments
                        .iter_mut()
                        .find(|c| c.id == cid)
                        .context("comment not found")?;
                    c.resolved = a.resolved.unwrap_or(true);
                    let res_val = c.resolved;
                    save(&file, &d, true)?;
                    Ok(json!({"updated":true,"comment_id":cid,"resolved":res_val}))
                }
                "delete" => {
                    let cid = a.comment_id.context("comment_id is required")?;
                    let before = d.comments.len();
                    d.comments.retain(|c| c.id != cid);
                    ensure!(d.comments.len() < before, "comment not found");
                    save(&file, &d, true)?;
                    Ok(json!({"deleted":true,"comment_id":cid,"count":d.comments.len()}))
                }
                other => bail!("unknown manage_comments action: {other}"),
            }
        }
        "word__insert_toc" => {
            let count = ops::insert_or_update_toc(&mut d);
            if count > 0 {
                save(&file, &d, true)?;
            }
            Ok(json!({"inserted": count > 0, "heading_count": count}))
        }
        _ => unreachable!(),
    }
}
fn page<T: Serialize>(items: &[T], a: &ReadArgs, key: &str, mut data: Value) -> Result<Value> {
    let start = a.start_index;
    let count = items.len();
    ensure!(
        a.limit > 0 && a.limit <= 500 && start <= count,
        "invalid page range (limit 1..500)"
    );
    let mut array = Vec::new();
    let mut size = 0;
    let mut next = start;
    data["total"] = json!(count);
    data["fragment"] = Value::Null;
    for item in items.iter().skip(start).take(a.limit) {
        let serialized = serde_json::to_string(item)?;
        if array.is_empty() && (serialized.len() + 2 > PAGE || a.fragment_offset > 0) {
            let from = a.fragment_offset;
            ensure!(
                from < serialized.len() && serialized.is_char_boundary(from),
                "invalid fragment_offset"
            );
            let mut end = (from + PAGE / 3).min(serialized.len());
            while !serialized.is_char_boundary(end) {
                end -= 1;
            }
            data["fragment"] = json!({"index":start,"encoding":"json-text","offset":from,"text":&serialized[from..end]});
            if end < serialized.len() {
                data["next_fragment_offset"] = json!(end);
            } else {
                next += 1;
            }
            break;
        }
        if size + serialized.len() + 2 > PAGE {
            break;
        }
        size += serialized.len() + 2;
        array.push(serde_json::from_str(&serialized)?);
        next += 1;
    }
    ensure!(
        start < count || a.fragment_offset == 0,
        "fragment_offset has no item"
    );
    data[key] = Value::Array(array);
    data["next_index"] = if next < count {
        json!(next)
    } else {
        Value::Null
    };
    Ok(data)
}

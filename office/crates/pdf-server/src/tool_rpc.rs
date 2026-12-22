use crate::{
    annotate::{self, Annotation},
    inspect::{self, Outline},
    render,
    transform::{self, PageOp},
};
use anyhow::{bail, ensure, Context, Result};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Component, Path, PathBuf},
};

pub const OUTPUT_LIMIT: usize = 200 * 1024;
const INPUT_LIMIT: usize = 1024 * 1024;

struct Workspace {
    root: PathBuf,
    dir: Dir,
}
impl Workspace {
    fn open(claimed: &str) -> Result<Self> {
        let claimed_path = Path::new(claimed);
        ensure!(
            claimed_path.is_absolute(),
            "workspace_root must be an absolute path"
        );
        let root = claimed_path
            .canonicalize()
            .context("workspace_root does not exist")?;
        ensure!(root.is_dir(), "workspace_root must be a directory");
        let dir = Dir::open_ambient_dir(&root, ambient_authority())?;
        Ok(Self { root, dir })
    }
    fn relative(&self, input: &str, ext: Option<&str>) -> Result<PathBuf> {
        ensure!(
            !input.is_empty() && !input.contains('\0') && input.len() <= 4096,
            "invalid workspace path"
        );
        #[cfg(not(windows))]
        ensure!(!input.contains('\\'), "invalid workspace path");
        #[cfg(windows)]
        let cleaned = input
            .strip_prefix(r"\\?\")
            .or_else(|| input.strip_prefix("//?/"))
            .unwrap_or(input)
            .replace('\\', "/");
        #[cfg(not(windows))]
        let cleaned = input.to_owned();
        let path = Path::new(&cleaned);
        let rel_owned: PathBuf;
        let relative = if path.is_absolute() {
            if let Ok(rel) = path.strip_prefix(&self.root) {
                rel
            } else {
                let root_str = self.root.to_string_lossy();
                let clean_root = root_str
                    .strip_prefix(r"\\?\")
                    .or_else(|| root_str.strip_prefix("//?/"))
                    .unwrap_or(&root_str)
                    .replace('\\', "/");
                #[cfg(windows)]
                let stripped = cleaned
                    .to_ascii_lowercase()
                    .strip_prefix(&clean_root.to_ascii_lowercase())
                    .map(|_| cleaned[clean_root.len()..].trim_start_matches('/'));
                #[cfg(not(windows))]
                let stripped = cleaned
                    .strip_prefix(&clean_root)
                    .map(|rest| rest.trim_start_matches('/'));
                let rest = stripped.context("path is outside the workspace")?;
                rel_owned = PathBuf::from(rest);
                rel_owned.as_path()
            }
        } else {
            path
        };
        ensure!(
            !relative
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir)),
            "parent traversal is not allowed"
        );
        if let Some(ext) = ext {
            ensure!(
                relative
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case(ext)),
                "expected .{ext} path"
            );
        }
        Ok(if relative.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            relative.to_owned()
        })
    }
    fn dir(&self, path: &Path, create: bool) -> Result<Dir> {
        let mut dir = self.dir.try_clone()?;
        for component in path.components() {
            let Component::Normal(name) = component else {
                continue;
            };
            dir = match dir.open_dir_nofollow(name) {
                Ok(child) => child,
                Err(err) if create && err.kind() == io::ErrorKind::NotFound => {
                    match dir.create_dir(name) {
                        Ok(()) => {}
                        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(err) => return Err(err.into()),
                    }
                    dir.open_dir_nofollow(name)?
                }
                Err(err) => return Err(err.into()),
            };
        }
        Ok(dir)
    }
    fn open_pdf(&self, input: &str) -> Result<(std::fs::File, u64)> {
        let path = self.relative(input, Some("pdf"))?;
        let name = path.file_name().context("empty PDF file name")?;
        let parent = self.dir(path.parent().context("missing PDF parent")?, false)?;
        ensure!(
            parent.symlink_metadata(name)?.is_file(),
            "expected a regular PDF file, not a symlink"
        );
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = parent.open_with(name, &options)?;
        let meta = file.metadata()?;
        ensure!(meta.is_file(), "expected a regular PDF file");
        crate::check_size(meta.len())?;
        Ok((file.into_std(), meta.len()))
    }
    fn write(
        &self,
        path: &Path,
        overwrite: bool,
        save: impl FnOnce(&mut BufWriter<cap_std::fs::File>) -> Result<()>,
    ) -> Result<()> {
        let dest = path.file_name().context("empty file name")?;
        let parent = self.dir(path.parent().context("missing output parent")?, false)?;
        if let Ok(meta) = parent.symlink_metadata(dest) {
            ensure!(
                overwrite && meta.is_file(),
                "destination already exists or is not a regular file"
            );
        }
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        let (tmp, file) = loop {
            let mut random = [0u8; 16];
            getrandom::fill(&mut random).map_err(|e| anyhow::anyhow!("OS random source: {e}"))?;
            let temp = format!(".pdf-write-{:032x}", u128::from_ne_bytes(random));
            match parent.open_with(&temp, &opts) {
                Ok(file) => break (temp, file),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        let result = (|| -> Result<()> {
            let mut writer = BufWriter::new(file);
            save(&mut writer)?;
            writer.flush()?;
            writer.get_ref().sync_all()?;
            drop(writer);
            if overwrite {
                parent.rename(&tmp, &parent, dest)?;
            } else {
                parent.hard_link(&tmp, &parent, dest)?;
            }
            Ok(())
        })();
        let _ = parent.remove_file(&tmp);
        result
    }
    fn save_pdf(&self, input: &str, doc: lopdf::Document, overwrite: bool) -> Result<Value> {
        let path = self.relative(input, Some("pdf"))?;
        let page_count = doc.get_pages().len();
        self.write(&path, overwrite, |writer| {
            crate::save_to_writer(doc, writer)
        })?;
        Ok(json!({"output_path":path,"page_count":page_count}))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    name: String,
    arguments: Value,
    workspace_root: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectArgs {
    path: String,
    #[serde(default = "one")]
    start_page: u32,
    #[serde(default)]
    outline_offset: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    path: String,
    #[serde(default = "one")]
    start_page: u32,
    end_page: Option<u32>,
    #[serde(default)]
    char_offset: usize,
    #[serde(default = "chars")]
    max_chars: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    path: String,
    query: String,
    #[serde(default)]
    case_sensitive: bool,
    #[serde(default = "one")]
    start_page: u32,
    #[serde(default)]
    char_offset: usize,
    #[serde(default = "hits")]
    limit: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeArgs {
    paths: Vec<String>,
    output_path: String,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitArgs {
    path: String,
    output_path: String,
    ranges: String,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModifyArgs {
    path: String,
    output_path: String,
    page_ops: Vec<PageOp>,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationArgs {
    path: String,
    output_path: String,
    annotations: Vec<Annotation>,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderArgs {
    path: String,
    pages: Vec<u32>,
    output_dir: String,
    #[serde(default = "dpi")]
    dpi: u32,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatermarkArgs {
    path: String,
    output_path: String,
    text: String,
    ranges: Option<String>,
    #[serde(default = "default_opacity")]
    opacity: f32,
    #[serde(default = "default_angle")]
    angle: f32,
    #[serde(default = "default_wm_size")]
    size: f32,
    color: Option<String>,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageNumbersArgs {
    path: String,
    output_path: String,
    #[serde(default = "default_pos")]
    position: String,
    #[serde(default)]
    prefix: String,
    #[serde(default = "one")]
    start_number: u32,
    #[serde(default = "default_pn_size")]
    size: f32,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MetadataArgs {
    path: String,
    output_path: String,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    keywords: Option<String>,
    #[serde(default)]
    overwrite: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FocusViewArgs {
    path: String,
    page: Option<u32>,
    search_query: Option<String>,
    zoom_pct: Option<u16>,
    continuous_view: Option<bool>,
    show_text_drawer: Option<bool>,
    inspector_tab: Option<String>,
    message: Option<String>,
}
fn default_opacity() -> f32 {
    0.22
}
fn default_angle() -> f32 {
    40.0
}
fn default_wm_size() -> f32 {
    44.0
}
fn default_pos() -> String {
    "bottom_center".into()
}
fn default_pn_size() -> f32 {
    10.0
}
fn one() -> u32 {
    1
}
fn chars() -> usize {
    12_000
}
fn hits() -> usize {
    50
}
fn dpi() -> u32 {
    150
}

fn inspect_page(doc: &lopdf::Document, start: u32, offset: usize) -> Result<Value> {
    let mut info = inspect::inspect(doc);
    ensure!(start >= 1 && start <= info.page_count, "invalid start page");
    let pages: Vec<_> = info.pages.drain((start - 1) as usize..).take(500).collect();
    let next = start + pages.len() as u32;
    let title = info.title.map(|s| s.chars().take(512).collect::<String>());
    let author = info.author.map(|s| s.chars().take(512).collect::<String>());
    let mut result = json!({"page_count":info.page_count,"pages":pages,"next_page":(next<=info.page_count).then_some(next),"title":title,"author":author});
    if offset == 0 && serde_json::to_vec(&info.outline)?.len() < 100 * 1024 {
        result["outline"] = serde_json::to_value(&info.outline)?;
    } else {
        fn flatten<'a>(nodes: &'a [Outline], depth: u8, out: &mut Vec<(u8, &'a Outline)>) {
            for n in nodes {
                out.push((depth, n));
                flatten(&n.children, depth + 1, out);
            }
        }
        let mut nodes = Vec::new();
        flatten(&info.outline, 0, &mut nodes);
        let entries:Vec<_>=nodes.iter().skip(offset).take(100).map(|(depth,n)|json!({"depth":depth,"title":n.title.chars().take(128).collect::<String>(),"page":n.page})).collect();
        let next = offset.saturating_add(entries.len());
        result["outline_entries"] = json!(entries);
        result["next_outline_offset"] = json!((next < nodes.len()).then_some(next));
    }
    Ok(result)
}

fn dispatch(call: Call) -> Result<Value> {
    let ws = Workspace::open(&call.workspace_root)?;
    let input = call.arguments;
    let doc = |path: &str| {
        let (file, size) = ws.open_pdf(path)?;
        crate::load_reader(BufReader::new(file), size)
    };
    Ok(match call.name.as_str() {
        "pdf__inspect" => {
            let a: InspectArgs = serde_json::from_value(input)?;
            inspect_page(&doc(&a.path)?, a.start_page, a.outline_offset)?
        }
        "pdf__read_pages" => {
            let a: ReadArgs = serde_json::from_value(input)?;
            serde_json::to_value(inspect::read_pages(
                &doc(&a.path)?,
                a.start_page,
                a.end_page,
                a.char_offset,
                a.max_chars,
            )?)?
        }
        "pdf__search" => {
            let a: SearchArgs = serde_json::from_value(input)?;
            serde_json::to_value(inspect::search(
                &doc(&a.path)?,
                &a.query,
                a.case_sensitive,
                a.start_page,
                a.char_offset,
                a.limit,
            )?)?
        }
        "pdf__merge" => {
            let a: MergeArgs = serde_json::from_value(input)?;
            ensure!(
                (2..=20).contains(&a.paths.len()),
                "merge requires 2–20 PDFs"
            );
            let mut docs = Vec::new();
            let mut bytes = 0;
            for path in &a.paths {
                let (file, size) = ws.open_pdf(path)?;
                bytes += size;
                ensure!(
                    bytes <= 2 * crate::max_pdf_bytes(),
                    "merge inputs exceed twice PDF_MAX_BYTES"
                );
                docs.push(crate::load_reader(BufReader::new(file), size)?);
            }
            ws.save_pdf(&a.output_path, transform::merge(docs)?, a.overwrite)?
        }
        "pdf__split" => {
            let a: SplitArgs = serde_json::from_value(input)?;
            let mut pdf = doc(&a.path)?;
            transform::split(&mut pdf, &a.ranges)?;
            ws.save_pdf(&a.output_path, pdf, a.overwrite)?
        }
        "pdf__modify_pages" => {
            let a: ModifyArgs = serde_json::from_value(input)?;
            let mut pdf = doc(&a.path)?;
            transform::modify(&mut pdf, &a.page_ops)?;
            ws.save_pdf(&a.output_path, pdf, a.overwrite)?
        }
        "pdf__add_annotations" => {
            let a: AnnotationArgs = serde_json::from_value(input)?;
            let mut pdf = doc(&a.path)?;
            annotate::add(&mut pdf, &a.annotations)?;
            ws.save_pdf(&a.output_path, pdf, a.overwrite)?
        }
        "pdf__render_pages" => {
            let a: RenderArgs = serde_json::from_value(input)?;
            let dir = ws.relative(&a.output_dir, None)?;
            let (file, _) = ws.open_pdf(&a.path)?;
            ws.dir(&dir, true)?;
            let mut files = Vec::new();
            let mut warnings = Vec::new();
            let mut actual_dpis = Vec::new();
            for rendered in render::pages_from_file_detailed(&file, &a.pages, a.dpi)? {
                let path = dir.join(format!("page-{}.png", rendered.page));
                ws.write(&path, a.overwrite, |writer| {
                    Ok(writer.write_all(&rendered.png)?)
                })?;
                if let Some(orig) = rendered.downsampled_from {
                    warnings.push(format!(
                        "page {} auto-downsampled from {} DPI to {} DPI to fit pixel limit",
                        rendered.page, orig, rendered.dpi
                    ));
                }
                actual_dpis.push(rendered.dpi);
                files.push(json!({"page": rendered.page, "path": path, "dpi": rendered.dpi}));
            }
            let reported_dpi = if actual_dpis.len() == 1
                || actual_dpis.windows(2).all(|w| w[0] == w[1])
            {
                actual_dpis.first().copied().unwrap_or(a.dpi)
            } else {
                a.dpi
            };
            let mut out = json!({"files": files, "dpi": reported_dpi});
            if !warnings.is_empty() {
                out["requested_dpi"] = json!(a.dpi);
                out["warnings"] = json!(warnings);
            }
            out
        }
        "pdf__watermark" => {
            let a: WatermarkArgs = serde_json::from_value(input)?;
            let mut pdf = doc(&a.path)?;
            let filter = a
                .ranges
                .as_deref()
                .map(|r| transform::parse_ranges(r, pdf.get_pages().len() as u32))
                .transpose()?;
            let stamped = annotate::add_watermark(
                &mut pdf,
                &a.text,
                filter.as_deref(),
                a.opacity,
                a.angle,
                a.size,
                a.color.as_deref(),
            )?;
            let mut out = ws.save_pdf(&a.output_path, pdf, a.overwrite)?;
            out["stamped_pages"] = json!(stamped);
            out
        }
        "pdf__add_page_numbers" => {
            let a: PageNumbersArgs = serde_json::from_value(input)?;
            let mut pdf = doc(&a.path)?;
            let stamped = annotate::add_page_numbers(
                &mut pdf,
                &a.position,
                &a.prefix,
                a.start_number.max(1),
                a.size,
            )?;
            let mut out = ws.save_pdf(&a.output_path, pdf, a.overwrite)?;
            out["stamped_pages"] = json!(stamped);
            out
        }
        "pdf__edit_metadata" => {
            let a: MetadataArgs = serde_json::from_value(input)?;
            let mut pdf = doc(&a.path)?;
            transform::set_metadata(
                &mut pdf,
                a.title.as_deref(),
                a.author.as_deref(),
                a.subject.as_deref(),
                a.keywords.as_deref(),
            )?;
            let mut out = ws.save_pdf(&a.output_path, pdf, a.overwrite)?;
            out["updated_metadata"] = json!(true);
            out
        }
        "pdf__focus_view" => {
            let a: FocusViewArgs = serde_json::from_value(input)?;
            let pdf = doc(&a.path)?;
            let count = pdf.get_pages().len() as u32;
            if let Some(p) = a.page {
                ensure!(p >= 1 && p <= count, "page {p} out of range (1..={count})");
            }
            json!({
                "ok": true,
                "path": a.path,
                "page": a.page,
                "page_count": count,
                "search_query": a.search_query,
                "zoom_pct": a.zoom_pct,
                "continuous_view": a.continuous_view,
                "show_text_drawer": a.show_text_drawer,
                "inspector_tab": a.inspector_tab,
                "message": a.message,
            })
        }
        _ => bail!("unknown PDF tool"),
    })
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.chars().take(512).collect::<String>()}})
}

pub fn serve() -> Result<()> {
    let mut input = io::stdin().lock().take(INPUT_LIMIT as u64 + 2);
    let mut bytes = Vec::new();
    input.read_until(b'\n', &mut bytes)?;
    if bytes.len() > INPUT_LIMIT + 1 || (bytes.len() == INPUT_LIMIT + 1 && !bytes.ends_with(b"\n"))
    {
        println!("{}", error(&Value::Null, -32600, "request exceeds 1 MiB"));
        return Ok(());
    }
    let request: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => {
            println!("{}", error(&Value::Null, -32700, "invalid JSON"));
            return Ok(());
        }
    };
    let raw_id = &request["id"];
    let id = if raw_id.is_number() || raw_id.as_str().is_some_and(|v| v.len() <= 128) {
        raw_id
    } else {
        &Value::Null
    };
    let response = if request["jsonrpc"] != "2.0"
        || request.get("id").is_none()
        || (!raw_id.is_null() && id.is_null())
        || !request["method"].is_string()
    {
        error(id, -32600, "invalid JSON-RPC request")
    } else if request["method"] != "tools/call" {
        error(id, -32601, "unknown method")
    } else {
        match serde_json::from_value::<Call>(request["params"].clone())
            .map_err(anyhow::Error::from)
            .and_then(dispatch)
        {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(err) => error(id, -32602, &format!("{err:#}")),
        }
    };
    let mut encoded = serde_json::to_vec(&response)?;
    if encoded.len() >= OUTPUT_LIMIT {
        encoded = serde_json::to_vec(&error(
            id,
            -32000,
            "response exceeds 200 KiB; request a smaller page",
        ))?;
    }
    let mut stdout = io::stdout().lock();
    stdout.write_all(&encoded)?;
    stdout.write_all(b"\n")?;
    Ok(())
}

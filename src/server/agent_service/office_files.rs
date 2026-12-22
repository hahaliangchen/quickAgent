//! Local document helpers for Office Studio's WPS-style File menu:
//! - Stream allowlisted local office documents (`.md`, `.docx`, `.doc`, `.xlsx`, `.xls`, `.pptx`, `.ppt`, `.pdf`)
//! - Losslessly convert legacy binary `.doc`/`.xls`/`.ppt` into OOXML `.docx`/`.xlsx`/`.pptx` via LibreOffice
//! - Handle remote Web uploads of Office files so both local and browser users can preview & edit
//! - Reveal a file's containing folder in the OS file manager
//! - List recently modified office documents in the active workspace and `chat-assets/`

use super::AgentServiceState;
use axum::{
    Json,
    body::Bytes,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, Method, StatusCode},
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, UNIX_EPOCH},
};

const ALLOWED_OFFICE_EXTS: &[&str] = &[
    "md", "markdown", "docx", "doc", "xlsx", "xls", "pptx", "ppt", "pdf", "svg", "qdesign",
];
const MAX_UPLOAD_OFFICE_BYTES: usize = 100 * 1024 * 1024;
const SKIP_SCAN_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".codex-workspace-mcp",
    "__pycache__",
    ".venv",
    "venv",
];
const MAX_SCAN_DEPTH: usize = 3;
const MAX_RECENT_DOCS: usize = 20;

#[derive(Deserialize)]
pub struct OfficeLocalFileQuery {
    path: String,
    #[serde(default)]
    convert: Option<String>,
}

#[derive(Deserialize)]
pub struct OfficeUploadQuery {
    name: String,
}

#[derive(Deserialize)]
pub struct OfficeRevealFolderRequest {
    path: String,
}

#[derive(Deserialize)]
pub struct OfficeRecentDocsQuery {
    #[serde(default)]
    workspace: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct OfficeRecentDocItem {
    pub path: String,
    pub filename: String,
    pub dir: String,
    pub ext: String,
    pub modified_ms: u64,
    pub source: &'static str,
}

pub(crate) fn is_allowed_office_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .is_some_and(|ext| ALLOWED_OFFICE_EXTS.contains(&ext.as_str()))
}

fn decode_file_uri_or_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let path_part = if rest.starts_with('/') {
            rest
        } else {
            rest.strip_prefix("localhost")?
                .strip_prefix('/')
                .map(|_| &rest["localhost".len()..])?
        };
        let mut bytes = Vec::with_capacity(path_part.len());
        let mut iter = path_part.bytes();
        while let Some(b) = iter.next() {
            if b == b'%' {
                let hi = (iter.next()? as char).to_digit(16)?;
                let lo = (iter.next()? as char).to_digit(16)?;
                bytes.push((hi * 16 + lo) as u8);
            } else {
                bytes.push(b);
            }
        }
        let decoded = String::from_utf8(bytes).ok()?;
        #[cfg(windows)]
        let decoded = if decoded.as_bytes().get(2) == Some(&b':') {
            decoded[1..].to_owned()
        } else {
            decoded
        };
        return Some(PathBuf::from(decoded));
    }
    Some(PathBuf::from(trimmed))
}

fn validate_local_office_file(raw: &str) -> Result<PathBuf, (StatusCode, &'static str)> {
    let path = decode_file_uri_or_path(raw).ok_or((StatusCode::BAD_REQUEST, "invalid file path"))?;
    if !path.is_absolute() {
        return Err((StatusCode::BAD_REQUEST, "path must be absolute"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err((StatusCode::BAD_REQUEST, "parent traversal is not allowed"));
    }
    let canonical =
        std::fs::canonicalize(&path).map_err(|_| (StatusCode::NOT_FOUND, "file not found"))?;
    if !canonical.is_file() {
        return Err((StatusCode::NOT_FOUND, "not a regular file"));
    }
    if !is_allowed_office_extension(&canonical) {
        return Err((StatusCode::FORBIDDEN, "unsupported office document type"));
    }
    Ok(canonical)
}

/// Resolve an existing file or directory path to `(target_to_open, containing_dir)`.
pub(crate) fn resolve_reveal_target(raw: &str) -> Result<(PathBuf, PathBuf), (StatusCode, &'static str)> {
    let path = decode_file_uri_or_path(raw).ok_or((StatusCode::BAD_REQUEST, "invalid path"))?;
    if !path.is_absolute() {
        return Err((StatusCode::BAD_REQUEST, "path must be absolute"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err((StatusCode::BAD_REQUEST, "parent traversal is not allowed"));
    }
    let canonical =
        std::fs::canonicalize(&path).map_err(|_| (StatusCode::NOT_FOUND, "path not found"))?;
    if canonical.is_dir() {
        Ok((canonical.clone(), canonical))
    } else if canonical.is_file() {
        let dir = canonical
            .parent()
            .map(Path::to_path_buf)
            .ok_or((StatusCode::BAD_REQUEST, "no parent directory"))?;
        Ok((canonical, dir))
    } else {
        Err((StatusCode::NOT_FOUND, "path not found"))
    }
}

fn spawn_os_reveal(target: &Path, dir: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if target.is_file() {
            cmd.arg("-R").arg(target);
        } else {
            cmd.arg(dir);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        let clean_target = crate::tools::file_edit::strip_verbatim_prefix(target);
        let clean_dir = crate::tools::file_edit::strip_verbatim_prefix(dir);
        let mut cmd = Command::new("explorer");
        if target.is_file() {
            cmd.arg(format!("/select,{}", clean_target.display()));
        } else {
            cmd.arg(&clean_dir);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = target;
        Command::new("xdg-open")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
}

fn scan_office_docs_in_dir(
    root: &Path,
    source: &'static str,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<OfficeRecentDocItem>,
) {
    let Ok(canonical_root) = std::fs::canonicalize(root) else {
        return;
    };
    if !canonical_root.is_dir() {
        return;
    }
    let mut stack: Vec<(PathBuf, usize)> = vec![(canonical_root, 0)];
    let mut visited_entries: usize = 0;
    const MAX_VISITED_ENTRIES: usize = 1500;

    while let Some((dir, depth)) = stack.pop() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            visited_entries += 1;
            if visited_entries > MAX_VISITED_ENTRIES {
                return;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if ft.is_dir() {
                if depth < MAX_SCAN_DEPTH
                    && !SKIP_SCAN_DIRS
                        .iter()
                        .any(|skip| name_str.eq_ignore_ascii_case(skip))
                {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !ft.is_file() || !is_allowed_office_extension(&path) {
                continue;
            }
            let Ok(canonical) = std::fs::canonicalize(&path) else {
                continue;
            };
            if !seen.insert(canonical.clone()) {
                continue;
            }
            let modified_ms = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let ext = canonical
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let filename = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_owned();
            let dir_str = canonical
                .parent()
                .map(crate::tools::file_edit::display_path)
                .unwrap_or_default();
            out.push(OfficeRecentDocItem {
                path: crate::tools::file_edit::display_path(&canonical),
                filename,
                dir: dir_str,
                ext,
                modified_ms,
                source,
            });
        }
    }
}

pub(crate) fn collect_recent_office_docs(
    workspace: Option<&Path>,
    chat_assets: Option<&Path>,
) -> Vec<OfficeRecentDocItem> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    if let Some(ws) = workspace {
        scan_office_docs_in_dir(ws, "workspace", &mut seen, &mut items);
    }
    if let Some(chat) = chat_assets {
        scan_office_docs_in_dir(chat, "chat-assets", &mut seen, &mut items);
    }
    items.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.filename.cmp(&b.filename))
    });
    items.truncate(MAX_RECENT_DOCS);
    items
}

pub(crate) fn legacy_target_extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "doc" => Some("docx"),
        "xls" => Some("xlsx"),
        "ppt" => Some("pptx"),
        _ => None,
    }
}

fn ooxml_mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "pdf" => "application/pdf",
        "md" | "markdown" => "text/markdown; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn legacy_cache_dir() -> PathBuf {
    std::env::temp_dir().join("quickagent-office-legacy-cache")
}

fn conversion_lock(key: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key.to_owned())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn find_soffice_bin() -> String {
    if let Ok(bin) = std::env::var("QUICKAGENT_LIBREOFFICE_BIN")
        && !bin.trim().is_empty()
    {
        return bin;
    }
    for candidate in [
        "/usr/bin/soffice",
        "/usr/lib/libreoffice/program/soffice",
        "soffice",
        "libreoffice",
    ] {
        if Path::new(candidate).is_file() || (!candidate.contains('/')) {
            return candidate.to_owned();
        }
    }
    "soffice".to_owned()
}

fn sha256_file_hex(path: &Path) -> Result<(String, u64), (StatusCode, String)> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| (StatusCode::NOT_FOUND, format!("无法读取文件: {e}")))?;
    let meta = file
        .metadata()
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("无法获取文件大小: {e}")))?;
    let len = meta.len();
    if len > MAX_UPLOAD_OFFICE_BYTES as u64 {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("文件大小超出 100 MiB 限制（当前 {} MiB）", len / (1024 * 1024)),
        ));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("读取失败: {e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok((format!("{:x}", hasher.finalize()), len))
}

fn run_soffice_convert(
    input_path: &Path,
    src_ext: &str,
    target_ext: &str,
    dest_path: &Path,
) -> Result<(), (StatusCode, String)> {
    let staging = tempfile::tempdir()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("创建临时目录失败: {e}")))?;
    let profile_dir = staging.path().join("lo_profile");
    let out_dir = staging.path().join("out");
    std::fs::create_dir_all(&profile_dir)
        .and_then(|_| std::fs::create_dir_all(&out_dir))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("初始化转换目录失败: {e}")))?;

    let staged_input = staging.path().join(format!("input.{src_ext}"));
    std::fs::copy(input_path, &staged_input)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("复制待转换文件失败: {e}")))?;
    let expected_out = out_dir.join(format!("input.{target_ext}"));

    let bin = find_soffice_bin();
    let profile_uri = url::Url::from_directory_path(&profile_dir)
        .map_or_else(|_| format!("file://{}", profile_dir.display()), |u| u.to_string());

    let mut cmd = Command::new(&bin);
    cmd.arg(format!("-env:UserInstallation={profile_uri}"))
        .args(["--headless", "--norestore", "--convert-to", target_ext, "--outdir"])
        .arg(&out_dir)
        .arg(&staged_input)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("无法启动 LibreOffice ({bin}) 进行 .{src_ext} 无损转换，请安装 libreoffice-writer/calc/impress: {e}"),
        )
    })?;

    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() || !expected_out.is_file() {
                    let output = child.wait_with_output().ok();
                    let stderr = output
                        .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_owned())
                        .unwrap_or_default();
                    let hint = match src_ext {
                        "xls" => "请确认已安装 libreoffice-calc",
                        "ppt" => "请确认已安装 libreoffice-impress",
                        _ => "请确认已安装 libreoffice-writer",
                    };
                    return Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        format!("LibreOffice 转换 .{src_ext} -> .{target_ext} 失败（{hint}）：{stderr}"),
                    ));
                }
                break;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err((
                    StatusCode::GATEWAY_TIMEOUT,
                    format!("LibreOffice 转换 .{src_ext} 超时（>120s）"),
                ));
            }
        }
    }

    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("创建缓存目录失败: {e}")))?;
    }
    let tmp_dest = dest_path.with_extension(format!("{target_ext}.tmp.{}", std::process::id()));
    std::fs::copy(&expected_out, &tmp_dest)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("写入转换缓存失败: {e}")))?;
    std::fs::rename(&tmp_dest, dest_path)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("保存转换缓存失败: {e}")))?;
    Ok(())
}

/// Convert a legacy `.doc`/`.xls`/`.ppt` file on disk to cached `.docx`/`.xlsx`/`.pptx`.
pub(crate) fn convert_legacy_office_file(
    src_path: &Path,
) -> Result<(PathBuf, &'static str), (StatusCode, String)> {
    let target_ext = legacy_target_extension(src_path).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "仅支持 .doc / .xls / .ppt 转码".to_owned(),
        )
    })?;
    let src_ext = src_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let (sha, _) = sha256_file_hex(src_path)?;
    let cache_key = format!("{sha}_{target_ext}");
    let cache_path = legacy_cache_dir().join(format!("{sha}.{target_ext}"));
    if cache_path
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return Ok((cache_path, target_ext));
    }

    let lock = conversion_lock(&cache_key);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if cache_path
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return Ok((cache_path, target_ext));
    }
    run_soffice_convert(src_path, &src_ext, target_ext, &cache_path)?;
    Ok((cache_path, target_ext))
}

fn query_wants_convert(flag: Option<&str>) -> bool {
    matches!(
        flag.map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

/// `GET /agent/office/local-file?path=<abs_path>[&convert=1]`
pub async fn office_local_file(
    Query(query): Query<OfficeLocalFileQuery>,
    method: Method,
    headers: HeaderMap,
) -> axum::response::Response {
    use crate::server::file_stream;
    let raw = query.path;
    let convert = query_wants_convert(query.convert.as_deref());
    let opened = tokio::task::spawn_blocking(move || -> Result<(std::fs::File, String), (StatusCode, String)> {
        let canonical = validate_local_office_file(&raw)
            .map_err(|(code, msg)| (code, msg.to_owned()))?;
        let (target_path, media) = if convert && legacy_target_extension(&canonical).is_some() {
            let (converted, target_ext) = convert_legacy_office_file(&canonical)?;
            (converted, ooxml_mime_for_ext(target_ext).to_owned())
        } else {
            let m = mime_guess::from_path(&canonical).first_or_octet_stream().to_string();
            (canonical, m)
        };
        let file = std::fs::File::open(&target_path)
            .map_err(|_| (StatusCode::NOT_FOUND, "unable to open file".to_owned()))?;
        Ok((file, media))
    })
    .await;

    match opened {
        Ok(Ok((file, media))) => {
            match file_stream::respond(file, &media, false, method, &headers).await {
                Ok(resp) => resp,
                Err(_) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": "failed to stream file"})),
                )
                    .into_response(),
            }
        }
        Ok(Err((status, msg))) => (status, Json(json!({"error": msg}))).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "failed to open file"})),
        )
            .into_response(),
    }
}

/// `POST /agent/office/convert-upload?name=<filename>`
/// Upload a browser-picked Office document; legacy `.doc`/`.xls`/`.ppt` are losslessly
/// converted to `.docx`/`.xlsx`/`.pptx` and cached under `/agent/office/converted/{key}/{filename}`.
pub async fn office_convert_upload(
    Query(query): Query<OfficeUploadQuery>,
    body: Bytes,
) -> impl IntoResponse {
    if body.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "上传文件为空"}))).into_response();
    }
    if body.len() > MAX_UPLOAD_OFFICE_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error": "文件超过 100 MiB 限制"})),
        )
            .into_response();
    }
    let orig_name = Path::new(query.name.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .unwrap_or_default();
    if orig_name.is_empty() || !is_allowed_office_extension(Path::new(&orig_name)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "不支持的办公文档格式"})),
        )
            .into_response();
    }

    let result = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, (StatusCode, String)> {
        let src_ext = Path::new(&orig_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let sha = format!("{:x}", Sha256::digest(&body));
        let cache_dir = legacy_cache_dir();
        std::fs::create_dir_all(&cache_dir)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("创建缓存目录失败: {e}")))?;

        let (target_ext, converted_from) = match legacy_target_extension(Path::new(&orig_name)) {
            Some(target) => (target.to_owned(), Some(src_ext.clone())),
            None => (src_ext.clone(), None),
        };
        let cache_file = cache_dir.join(format!("{sha}.{target_ext}"));
        if !cache_file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            if let Some(target) = legacy_target_extension(Path::new(&orig_name)) {
                let lock_key = format!("{sha}_{target}");
                let lock = conversion_lock(&lock_key);
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if !cache_file
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() > 0)
                {
                    let tmp_in = cache_dir.join(format!("{sha}.in.{src_ext}"));
                    std::fs::write(&tmp_in, &body).map_err(|e| {
                        (StatusCode::INTERNAL_SERVER_ERROR, format!("写入上传缓冲失败: {e}"))
                    })?;
                    run_soffice_convert(&tmp_in, &src_ext, target, &cache_file)?;
                }
            } else {
                let tmp_out = cache_dir.join(format!("{sha}.{target_ext}.tmp.{}", std::process::id()));
                std::fs::write(&tmp_out, &body).map_err(|e| {
                    (StatusCode::INTERNAL_SERVER_ERROR, format!("写入缓冲失败: {e}"))
                })?;
                std::fs::rename(&tmp_out, &cache_file).map_err(|e| {
                    (StatusCode::INTERNAL_SERVER_ERROR, format!("保存缓冲失败: {e}"))
                })?;
            }
        }

        let stem = Path::new(&orig_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document");
        let out_name = format!("{stem}.{target_ext}");
        let encoded_name = url::form_urlencoded::byte_serialize(out_name.as_bytes()).collect::<String>();
        let file_url = format!("/agent/office/converted/{sha}.{target_ext}/{encoded_name}");
        Ok(json!({
            "fileUrl": file_url,
            "filename": out_name,
            "targetExt": target_ext,
            "convertedFrom": converted_from,
        }))
    })
    .await;

    match result {
        Ok(Ok(payload)) => (StatusCode::OK, Json(payload)).into_response(),
        Ok(Err((status, msg))) => (status, Json(json!({"error": msg}))).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "转换上传文件失败"})),
        )
            .into_response(),
    }
}

/// `GET /agent/office/converted/{cache_key}/{filename}`
pub async fn office_converted_file(
    AxumPath((cache_key, _filename)): AxumPath<(String, String)>,
    method: Method,
    headers: HeaderMap,
) -> axum::response::Response {
    use crate::server::file_stream;
    let valid = cache_key.split_once('.').and_then(|(hex, ext)| {
        (hex.len() == 64
            && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && ALLOWED_OFFICE_EXTS.contains(&ext))
        .then_some(ext.to_owned())
    });
    let Some(ext) = valid else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid cache key"}))).into_response();
    };
    let path = legacy_cache_dir().join(&cache_key);
    let media = ooxml_mime_for_ext(&ext);
    match tokio::task::spawn_blocking(move || std::fs::File::open(path)).await {
        Ok(Ok(file)) => file_stream::respond(file, media, false, method, &headers)
            .await
            .unwrap_or_else(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": "failed to stream converted file"})),
                )
                    .into_response()
            }),
        _ => (StatusCode::NOT_FOUND, Json(json!({"error": "converted file not found"}))).into_response(),
    }
}

/// `POST /agent/office/reveal-folder`
pub async fn office_reveal_folder(
    Json(req): Json<OfficeRevealFolderRequest>,
) -> impl IntoResponse {
    let raw = req.path;
    let result = tokio::task::spawn_blocking(move || -> Result<String, (StatusCode, String)> {
        let (target, dir) =
            resolve_reveal_target(&raw).map_err(|(code, msg)| (code, msg.to_owned()))?;
        spawn_os_reveal(&target, &dir).map_err(|err| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("无法打开所在文件夹: {err}"),
            )
        })?;
        Ok(crate::tools::file_edit::display_path(&dir))
    })
    .await;

    match result {
        Ok(Ok(dir)) => (StatusCode::OK, Json(json!({"ok": true, "dir": dir}))).into_response(),
        Ok(Err((status, msg))) => (status, Json(json!({"error": msg}))).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "failed to reveal folder"})),
        )
            .into_response(),
    }
}

/// `GET /agent/office/recent-docs?workspace=<dir>`
pub async fn office_recent_docs(
    State(state): State<AgentServiceState>,
    Query(query): Query<OfficeRecentDocsQuery>,
) -> impl IntoResponse {
    let store_root = state.workspace.root().to_path_buf();
    let workspace_opt = query
        .workspace
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let items = tokio::task::spawn_blocking(move || {
        let chat_dir = crate::context::session_browser::chat_assets_dir(&store_root).ok();
        collect_recent_office_docs(workspace_opt.as_deref(), chat_dir.as_deref())
    })
    .await
    .unwrap_or_default();

    Json(json!({ "items": items })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn office_extension_allowlist_accepts_docs_and_rejects_secrets() {
        assert!(is_allowed_office_extension(Path::new("notes.md")));
        assert!(is_allowed_office_extension(Path::new("SPEC.MARKDOWN")));
        assert!(is_allowed_office_extension(Path::new("report.docx")));
        assert!(is_allowed_office_extension(Path::new("legacy.doc")));
        assert!(is_allowed_office_extension(Path::new("sheet.xlsx")));
        assert!(is_allowed_office_extension(Path::new("legacy.xls")));
        assert!(is_allowed_office_extension(Path::new("deck.pptx")));
        assert!(is_allowed_office_extension(Path::new("legacy.ppt")));
        assert!(is_allowed_office_extension(Path::new("manual.PDF")));
        assert!(is_allowed_office_extension(Path::new("logo.svg")));
        assert!(is_allowed_office_extension(Path::new("hero.qdesign")));
        assert_eq!(legacy_target_extension(Path::new("a.DOC")), Some("docx"));
        assert_eq!(legacy_target_extension(Path::new("a.xls")), Some("xlsx"));
        assert_eq!(legacy_target_extension(Path::new("a.ppt")), Some("pptx"));
        assert_eq!(legacy_target_extension(Path::new("a.xlsx")), None);
        assert!(!is_allowed_office_extension(Path::new("id_rsa")));
        assert!(!is_allowed_office_extension(Path::new(".env")));
        assert!(!is_allowed_office_extension(Path::new("config.yml")));
    }

    #[test]
    fn validate_local_office_file_enforces_extension_and_existence() {
        let dir = tempdir().unwrap();
        let md = dir.path().join("guide.md");
        let secret = dir.path().join("secret.env");
        fs::write(&md, "# Hello").unwrap();
        fs::write(&secret, "API_KEY=123").unwrap();

        let ok = validate_local_office_file(md.to_str().unwrap());
        assert!(ok.is_ok());

        let denied = validate_local_office_file(secret.to_str().unwrap());
        assert_eq!(denied.unwrap_err().0, StatusCode::FORBIDDEN);

        let missing = validate_local_office_file(dir.path().join("missing.pdf").to_str().unwrap());
        assert_eq!(missing.unwrap_err().0, StatusCode::NOT_FOUND);

        let relative = validate_local_office_file("guide.md");
        assert_eq!(relative.unwrap_err().0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn resolve_reveal_target_handles_file_dir_and_missing_path() {
        let dir = tempdir().unwrap();
        let nested = dir.path().join("sub");
        fs::create_dir_all(&nested).unwrap();
        let doc = nested.join("slides.pptx");
        fs::write(&doc, b"pptx").unwrap();

        let (target, parent) = resolve_reveal_target(doc.to_str().unwrap()).unwrap();
        assert_eq!(target, fs::canonicalize(&doc).unwrap());
        assert_eq!(parent, fs::canonicalize(&nested).unwrap());

        let (dir_target, dir_parent) = resolve_reveal_target(nested.to_str().unwrap()).unwrap();
        assert_eq!(dir_target, fs::canonicalize(&nested).unwrap());
        assert_eq!(dir_parent, fs::canonicalize(&nested).unwrap());

        let missing = resolve_reveal_target(dir.path().join("nope.docx").to_str().unwrap());
        assert_eq!(missing.unwrap_err().0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn collect_recent_office_docs_skips_ignored_dirs_and_deduplicates() {
        let ws = tempdir().unwrap();
        let chat = tempdir().unwrap();
        let docs = ws.path().join("docs");
        let ignored = ws.path().join("node_modules/pkg");
        fs::create_dir_all(&docs).unwrap();
        fs::create_dir_all(&ignored).unwrap();

        fs::write(docs.join("readme.md"), "# readme").unwrap();
        fs::write(docs.join("main.rs"), "fn main() {}").unwrap();
        fs::write(ignored.join("ignored.md"), "# ignored").unwrap();
        fs::write(chat.path().join("summary.docx"), b"docx").unwrap();

        let items = collect_recent_office_docs(Some(ws.path()), Some(chat.path()));
        let names: Vec<&str> = items.iter().map(|i| i.filename.as_str()).collect();
        assert!(names.contains(&"readme.md"));
        assert!(names.contains(&"summary.docx"));
        assert!(!names.contains(&"ignored.md"));
        assert!(!names.contains(&"main.rs"));
    }
}

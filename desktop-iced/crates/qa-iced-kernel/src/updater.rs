//! Cross-platform self-updater for QuickAgent (`desktop-iced`).
//!
//! Supports two update feeds out of the box:
//! 1. **GitHub Releases API** (default: `quickagent-lab/quickagent`)
//! 2. **Custom / Intranet JSON Manifest** (`latest.json`)
//!
//! Security & reliability guarantees:
//! - Streams downloads to disk while computing SHA-256 and verifying against `digest` / `SHA256SUMS.txt` / manifest `sha256`.
//! - Extracts `.tar.gz` and `.zip` in pure Rust with strict path-traversal rejection.
//! - Verifies the staged payload contains the target platform executable before touching the live install directory.
//! - Refuses in-place overwrite inside Cargo build trees (`target/release`, `target/debug`) or read-only system dirs.
//! - Never touches user data or config directories (`~/.config/grow`, `%APPDATA%`, SQLite DBs).

use anyhow::{Context, Result, anyhow, bail, ensure};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::os_and_paths::{open_path_in_os, strip_verbatim_prefix};
use crate::storage_root::desktop_data_dir;

/// Current desktop application version (synchronized with packaging scripts).
pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default GitHub repository for official releases.
pub const DEFAULT_GITHUB_REPO: &str = "quickagent-lab/quickagent";

/// Default GitHub Releases API endpoint.
pub const DEFAULT_GITHUB_RELEASE_API: &str =
    "https://api.github.com/repos/quickagent-lab/quickagent/releases/latest";

const HTTP_USER_AGENT: &str = concat!("QuickAgent-Updater/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateArchiveKind {
    TarGz,
    Zip,
    MacOsDmg,
    WindowsInstaller,
    Unknown,
}

impl UpdateArchiveKind {
    pub fn from_name(name: &str) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Self::TarGz
        } else if lower.ends_with(".zip") {
            Self::Zip
        } else if lower.ends_with(".dmg") {
            Self::MacOsDmg
        } else if lower.ends_with(".exe") || lower.ends_with(".msi") {
            Self::WindowsInstaller
        } else {
            Self::Unknown
        }
    }

    pub fn supports_in_place_replace(self) -> bool {
        matches!(self, Self::TarGz | Self::Zip)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateReleaseInfo {
    pub version: String,
    pub current_version: String,
    pub notes: String,
    pub published_at: String,
    pub release_page_url: String,
    pub asset_name: String,
    pub download_url: String,
    pub expected_sha256: Option<String>,
    pub asset_size: Option<u64>,
    pub archive_kind: UpdateArchiveKind,
    pub source_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate {
        current_version: String,
        latest_version: String,
        source_url: String,
    },
    Available(UpdateReleaseInfo),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallTargetInfo {
    pub install_root: PathBuf,
    pub executable_path: PathBuf,
    pub can_self_replace: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateDownloadPhase {
    Downloading,
    Verifying,
    Extracting,
    Applying,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateDownloadProgress {
    pub phase: UpdateDownloadPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

impl UpdateDownloadProgress {
    pub fn initial(total_bytes: Option<u64>) -> Self {
        Self {
            phase: UpdateDownloadPhase::Downloading,
            downloaded_bytes: 0,
            total_bytes,
        }
    }

    pub fn ratio(&self) -> f32 {
        match self.phase {
            UpdateDownloadPhase::Downloading => match self.total_bytes {
                Some(total) if total > 0 => {
                    (self.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32
                }
                _ => 0.0,
            },
            UpdateDownloadPhase::Verifying
            | UpdateDownloadPhase::Extracting
            | UpdateDownloadPhase::Applying => 1.0,
        }
    }

    pub fn percent(&self) -> Option<u8> {
        match self.phase {
            UpdateDownloadPhase::Downloading => self.total_bytes.filter(|&t| t > 0).map(|t| {
                ((self.downloaded_bytes as f64 / t as f64).clamp(0.0, 1.0) * 100.0).round() as u8
            }),
            UpdateDownloadPhase::Verifying
            | UpdateDownloadPhase::Extracting
            | UpdateDownloadPhase::Applying => Some(100),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StagedUpdate {
    pub version: String,
    pub archive_kind: UpdateArchiveKind,
    pub staging_dir: PathBuf,
    pub archive_path: PathBuf,
    pub payload_dir: PathBuf,
    pub computed_sha256: String,
    pub expected_sha256: Option<String>,
}

/// Platform key used in `latest.json` manifests (e.g. `linux-x86_64`, `windows-x86_64`, `macos-aarch64`).
pub fn current_platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("macos", "aarch64") => "macos-aarch64",
        ("macos", "x86_64") => "macos-x86_64",
        _ => "unknown",
    }
}

/// Normalize a user-supplied update source into a concrete HTTP(S) JSON endpoint.
/// Accepts:
/// - blank -> default GitHub Releases API (`quickagent-lab/quickagent`)
/// - `owner/repo` -> GitHub Releases API for that repo
/// - `https://github.com/owner/repo` -> GitHub Releases API for that repo
/// - any `http(s)://...` URL (e.g. intranet `http://192.168.1.10/quickagent/latest.json`)
pub fn normalize_update_source(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_GITHUB_RELEASE_API.to_owned());
    }
    if !trimmed.contains("://") {
        let slug = trimmed.trim_matches('/');
        let parts: Vec<&str> = slug.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() == 2
            && parts.iter().all(|p| {
                p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
        {
            return Ok(format!(
                "https://api.github.com/repos/{}/{}/releases/latest",
                parts[0], parts[1]
            ));
        }
        bail!("更新源地址格式无效，请填写 http(s):// 地址或 GitHub 仓库（如 owner/repo）");
    }
    let parsed = reqwest::Url::parse(trimmed)
        .with_context(|| format!("更新源 URL 无法解析：{trimmed}"))?;
    ensure!(
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some(),
        "更新源地址必须为 http:// 或 https:// URL"
    );
    if parsed
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("github.com") || h.eq_ignore_ascii_case("www.github.com"))
    {
        let segs: Vec<&str> = parsed
            .path_segments()
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect();
        if segs.len() >= 2 {
            return Ok(format!(
                "https://api.github.com/repos/{}/{}/releases/latest",
                segs[0],
                segs[1].trim_end_matches(".git")
            ));
        }
    }
    Ok(parsed.to_string())
}

/// Compare two semantic version strings (ignoring leading `v`/`V`).
/// Stable releases outrank prereleases of the same `major.minor.patch` (e.g. `0.2.2 > 0.2.2-rc.1`).
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    fn parse(raw: &str) -> (Vec<u64>, Option<String>) {
        let s = raw.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p.split('+').next().unwrap_or(p).to_ascii_lowercase())),
            None => (s.split('+').next().unwrap_or(s), None),
        };
        let nums = core
            .split('.')
            .map(|seg| {
                seg.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect::<Vec<_>>();
        (nums, pre)
    }

    let (va, pa) = parse(a);
    let (vb, pb) = parse(b);
    let max_len = va.len().max(vb.len());
    for i in 0..max_len {
        let na = *va.get(i).unwrap_or(&0);
        let nb = *vb.get(i).unwrap_or(&0);
        if na != nb {
            return na.cmp(&nb);
        }
    }
    match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(sa), Some(sb)) => sa.cmp(&sb),
    }
}

fn clean_version_tag(raw: &str) -> String {
    raw.trim().trim_start_matches(['v', 'V']).to_owned()
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(HTTP_USER_AGENT)
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .context("初始化更新 HTTP 客户端失败")
}

/// Check the configured update source (GitHub Releases or custom `latest.json`) for a newer release.
pub fn check_for_updates(raw_source: &str) -> Result<UpdateCheckResult> {
    let endpoint = normalize_update_source(raw_source)?;
    let client = build_http_client(20)?;
    let mut req = client.get(&endpoint);
    if endpoint.contains("api.github.com") {
        req = req.header("Accept", "application/vnd.github+json");
    }
    let resp = req
        .send()
        .with_context(|| format!("连接更新源失败：{endpoint}"))?;
    let status = resp.status();
    if !status.is_success() {
        if status.as_u16() == 404 && endpoint.contains("api.github.com") {
            bail!("GitHub 仓库尚未发布任何 Release（404）");
        }
        if status.as_u16() == 403 && endpoint.contains("api.github.com") {
            bail!("GitHub API 请求频率受限（403），请稍后再试或切换内网更新源");
        }
        bail!("更新源返回异常状态码：{status}");
    }
    let body: Value = resp.json().context("更新源返回的不是合法的 JSON")?;
    let mut result = parse_update_response(
        &endpoint,
        &body,
        current_platform_key(),
        CURRENT_APP_VERSION,
    )?;

    // For GitHub Releases without inline `asset.digest`, try fetching a companion checksum file.
    if let UpdateCheckResult::Available(ref mut info) = result
        && info.expected_sha256.is_none()
        && let Some(checksum_url) = find_github_checksum_asset_url(&body, &info.asset_name)
    {
        if let Ok(sum_resp) = client.get(&checksum_url).send()
            && sum_resp.status().is_success()
            && let Ok(text) = sum_resp.text()
        {
            info.expected_sha256 = parse_sha256_from_sums(&text, &info.asset_name);
        }
    }
    Ok(result)
}

fn find_github_checksum_asset_url(body: &Value, asset_name: &str) -> Option<String> {
    let assets = body.get("assets")?.as_array()?;
    let target_sidecar = format!("{asset_name}.sha256").to_ascii_lowercase();
    for a in assets {
        let name = a["name"].as_str()?.to_ascii_lowercase();
        if name == target_sidecar || name == "sha256sums.txt" || name == "sha256sums" {
            return a["browser_download_url"].as_str().map(str::to_owned);
        }
    }
    None
}

/// Extract a 64-hex SHA-256 hash for `asset_name` from a `SHA256SUMS.txt` or `.sha256` sidecar file.
pub fn parse_sha256_from_sums(content: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim().to_ascii_lowercase();
    let lines: Vec<&str> = content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    for line in &lines {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        if !is_valid_sha256_hex(hash) {
            continue;
        }
        match parts.next() {
            Some(file_field) => {
                let fname = file_field
                    .trim_start_matches('*')
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(file_field)
                    .to_ascii_lowercase();
                if fname == target {
                    return Some(hash.to_ascii_lowercase());
                }
            }
            None if lines.len() == 1 => return Some(hash.to_ascii_lowercase()),
            _ => {}
        }
    }
    None
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn resolve_relative_url(base_url: &str, candidate: &str) -> Result<String> {
    let c = candidate.trim();
    if c.starts_with("http://") || c.starts_with("https://") {
        return Ok(c.to_owned());
    }
    let base = reqwest::Url::parse(base_url).context("无法解析更新源基准 URL")?;
    Ok(base.join(c).context("无法拼接相对资产 URL")?.to_string())
}

/// Parse either a GitHub Releases API JSON response or a custom `latest.json` manifest.
pub fn parse_update_response(
    source_url: &str,
    body: &Value,
    platform_key: &str,
    current_version: &str,
) -> Result<UpdateCheckResult> {
    if body.get("platforms").and_then(Value::as_object).is_some() {
        return parse_custom_manifest(source_url, body, platform_key, current_version);
    }
    if body.get("tag_name").and_then(Value::as_str).is_some() {
        return parse_github_release(source_url, body, platform_key, current_version);
    }
    bail!("无法识别更新源 JSON 格式（需为 GitHub Release API 或 latest.json 清单）");
}

fn parse_custom_manifest(
    source_url: &str,
    body: &Value,
    platform_key: &str,
    current_version: &str,
) -> Result<UpdateCheckResult> {
    let raw_ver = body["version"]
        .as_str()
        .context("latest.json 缺少 version 字段")?;
    let latest_version = clean_version_tag(raw_ver);
    ensure!(!latest_version.is_empty(), "latest.json 的 version 不能为空");

    if compare_semver(&latest_version, current_version) != Ordering::Greater {
        return Ok(UpdateCheckResult::UpToDate {
            current_version: clean_version_tag(current_version),
            latest_version,
            source_url: source_url.to_owned(),
        });
    }

    let platforms = body["platforms"]
        .as_object()
        .context("latest.json 缺少 platforms 映射")?;
    let entry = platforms
        .get(platform_key)
        .ok_or_else(|| anyhow!("该版本清单中未包含当前平台（{platform_key}）的安装包"))?;
    let raw_dl = entry["url"]
        .as_str()
        .context("latest.json 平台条目缺少 url 字段")?;
    let download_url = resolve_relative_url(source_url, raw_dl)?;
    let asset_name = entry["name"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            reqwest::Url::parse(&download_url)
                .ok()
                .and_then(|u| u.path_segments().and_then(|s| s.last().map(str::to_owned)))
        })
        .unwrap_or_else(|| format!("QuickAgent-{latest_version}-{platform_key}"));
    let expected_sha256 = entry["sha256"]
        .as_str()
        .map(|s| s.trim().trim_start_matches("sha256:").to_ascii_lowercase())
        .filter(|s| is_valid_sha256_hex(s));
    let release_page_url = body["release_url"]
        .as_str()
        .or_else(|| body["html_url"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| source_url.to_owned());

    Ok(UpdateCheckResult::Available(UpdateReleaseInfo {
        version: latest_version,
        current_version: clean_version_tag(current_version),
        notes: body["notes"].as_str().unwrap_or("").trim().to_owned(),
        published_at: body["published_at"].as_str().unwrap_or("").trim().to_owned(),
        release_page_url,
        archive_kind: UpdateArchiveKind::from_name(&asset_name),
        asset_name,
        download_url,
        expected_sha256,
        asset_size: entry["size"].as_u64(),
        source_url: source_url.to_owned(),
    }))
}

fn parse_github_release(
    source_url: &str,
    body: &Value,
    platform_key: &str,
    current_version: &str,
) -> Result<UpdateCheckResult> {
    let tag = body["tag_name"]
        .as_str()
        .context("GitHub Release 缺少 tag_name")?;
    let latest_version = clean_version_tag(tag);
    ensure!(!latest_version.is_empty(), "GitHub Release tag_name 为空");

    if compare_semver(&latest_version, current_version) != Ordering::Greater {
        return Ok(UpdateCheckResult::UpToDate {
            current_version: clean_version_tag(current_version),
            latest_version,
            source_url: source_url.to_owned(),
        });
    }

    let assets = body["assets"]
        .as_array()
        .context("GitHub Release 缺少 assets 列表")?;
    let chosen = pick_github_asset(assets, platform_key).ok_or_else(|| {
        anyhow!("发现新版本 v{latest_version}，但 Release 资产中未找到适用于 {platform_key} 的安装包")
    })?;

    let asset_name = chosen["name"].as_str().unwrap_or("").to_owned();
    let download_url = chosen["browser_download_url"]
        .as_str()
        .context("GitHub Release 资产缺少 browser_download_url")?
        .to_owned();
    let expected_sha256 = chosen["digest"]
        .as_str()
        .map(|s| s.trim().trim_start_matches("sha256:").to_ascii_lowercase())
        .filter(|s| is_valid_sha256_hex(s));

    Ok(UpdateCheckResult::Available(UpdateReleaseInfo {
        version: latest_version,
        current_version: clean_version_tag(current_version),
        notes: body["body"].as_str().unwrap_or("").trim().to_owned(),
        published_at: body["published_at"].as_str().unwrap_or("").trim().to_owned(),
        release_page_url: body["html_url"].as_str().unwrap_or(source_url).to_owned(),
        archive_kind: UpdateArchiveKind::from_name(&asset_name),
        asset_name,
        download_url,
        expected_sha256,
        asset_size: chosen["size"].as_u64(),
        source_url: source_url.to_owned(),
    }))
}

fn pick_github_asset<'a>(assets: &'a [Value], platform_key: &str) -> Option<&'a Value> {
    let mut best: Option<(i32, &'a Value)> = None;
    for asset in assets {
        let Some(name) = asset["name"].as_str() else { continue };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".sha256")
            || lower.ends_with(".sig")
            || lower.ends_with(".txt")
            || lower.ends_with(".json")
        {
            continue;
        }
        let score = score_asset_for_platform(&lower, platform_key);
        if score > 0 && best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, asset));
        }
    }
    best.map(|(_, a)| a)
}

fn score_asset_for_platform(lower_name: &str, platform_key: &str) -> i32 {
    match platform_key {
        "linux-x86_64" => {
            let is_linux = lower_name.contains("linux");
            let is_arch = lower_name.contains("x86_64") || lower_name.contains("amd64");
            if is_linux && is_arch && (lower_name.ends_with(".tar.gz") || lower_name.ends_with(".tgz")) {
                if lower_name.contains("portable") { 100 } else { 90 }
            } else {
                0
            }
        }
        "linux-aarch64" => {
            let is_linux = lower_name.contains("linux");
            let is_arch = lower_name.contains("aarch64") || lower_name.contains("arm64");
            if is_linux && is_arch && (lower_name.ends_with(".tar.gz") || lower_name.ends_with(".tgz")) {
                if lower_name.contains("portable") { 100 } else { 90 }
            } else {
                0
            }
        }
        "windows-x86_64" => {
            let is_win = lower_name.contains("windows") || lower_name.contains("win");
            let is_arch = lower_name.contains("x64") || lower_name.contains("x86_64") || lower_name.contains("amd64");
            if is_win && is_arch && lower_name.ends_with(".zip") {
                if lower_name.contains("portable") { 100 } else { 90 }
            } else if (is_win || lower_name.contains("setup")) && is_arch && lower_name.ends_with(".exe") {
                50
            } else {
                0
            }
        }
        "windows-aarch64" => {
            let is_win = lower_name.contains("windows") || lower_name.contains("win");
            let is_arch = lower_name.contains("arm64") || lower_name.contains("aarch64");
            if is_win && is_arch && lower_name.ends_with(".zip") {
                100
            } else if is_win && is_arch && lower_name.ends_with(".exe") {
                50
            } else {
                0
            }
        }
        "macos-aarch64" => {
            let is_mac = lower_name.contains("macos") || lower_name.contains("darwin");
            let is_arch = lower_name.contains("arm64") || lower_name.contains("aarch64");
            if is_mac && is_arch && (lower_name.ends_with(".tar.gz") || lower_name.ends_with(".tgz") || lower_name.ends_with(".zip")) {
                100
            } else if is_mac && is_arch && lower_name.ends_with(".dmg") {
                50
            } else {
                0
            }
        }
        "macos-x86_64" => {
            let is_mac = lower_name.contains("macos") || lower_name.contains("darwin");
            let is_arch = lower_name.contains("x86_64") || lower_name.contains("amd64");
            if is_mac && is_arch && (lower_name.ends_with(".tar.gz") || lower_name.ends_with(".tgz") || lower_name.ends_with(".zip")) {
                100
            } else if is_mac && is_arch && lower_name.ends_with(".dmg") {
                50
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// Inspect the current running executable to determine the install root and whether
/// in-place self-replacement is safe and permitted.
pub fn current_install_target() -> Result<InstallTargetInfo> {
    let exe = std::env::current_exe().context("无法定位当前可执行文件路径")?;
    Ok(detect_install_target(&exe))
}

pub fn detect_install_target(raw_exe: &Path) -> InstallTargetInfo {
    let cleaned = PathBuf::from(strip_verbatim_prefix(&raw_exe.to_string_lossy()));
    let normalized_slash = cleaned.to_string_lossy().replace('\\', "/");
    let lower = normalized_slash.to_ascii_lowercase();

    // Never self-overwrite inside Cargo build trees (`.../target/release/` or `.../target/debug/`).
    let in_cargo_target = lower.contains("/target/release/")
        || lower.contains("/target/debug/")
        || lower.contains("/target/x86_64-")
        || lower.contains("/target/aarch64-");

    // Detect macOS `.app` bundle layout: `.../QuickAgent.app/Contents/MacOS/quickagent-iced`.
    let macos_app_bundle = cleaned
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "MacOS"))
        .and_then(|p| p.parent())
        .filter(|p| p.file_name().is_some_and(|n| n == "Contents"))
        .and_then(|p| p.parent())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf);

    let install_root = macos_app_bundle
        .clone()
        .or_else(|| cleaned.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));

    if in_cargo_target {
        return InstallTargetInfo {
            install_root,
            executable_path: cleaned,
            can_self_replace: false,
            reason: Some(
                "当前运行于开发编译目录（target/），不支持原地覆盖；请使用发布包运行或点击「查看发布页」手动下载。".into(),
            ),
        };
    }

    let probe_dir = if macos_app_bundle.is_some() {
        install_root.parent().unwrap_or(&install_root).to_path_buf()
    } else {
        install_root.clone()
    };
    if !is_dir_writable(&probe_dir) {
        return InstallTargetInfo {
            install_root,
            executable_path: cleaned,
            can_self_replace: false,
            reason: Some(format!(
                "当前安装目录（{}）无写入权限，请使用系统安装包（.deb / Setup.exe / .dmg）或以管理员权限更新。",
                probe_dir.display()
            )),
        };
    }

    InstallTargetInfo {
        install_root,
        executable_path: cleaned,
        can_self_replace: true,
        reason: None,
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".qa-update-probe-{}", std::process::id()));
    match File::create(&probe) {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Download the release asset, verify its SHA-256 hash (when available), and extract it
/// into a clean staging directory under `desktop_data_dir()/updates/`.
pub fn download_and_stage_update(release: &UpdateReleaseInfo) -> Result<StagedUpdate> {
    download_and_stage_update_with_progress(release, |_| {})
}

/// Download and stage the release asset while reporting throttled streaming progress callbacks.
pub fn download_and_stage_update_with_progress<F>(
    release: &UpdateReleaseInfo,
    on_progress: F,
) -> Result<StagedUpdate>
where
    F: FnMut(UpdateDownloadProgress),
{
    let updates_root = desktop_data_dir().join("updates");
    download_and_stage_update_into_with_progress(release, &updates_root, on_progress)
}

pub fn download_and_stage_update_into(
    release: &UpdateReleaseInfo,
    updates_root: &Path,
) -> Result<StagedUpdate> {
    download_and_stage_update_into_with_progress(release, updates_root, |_| {})
}

pub fn download_and_stage_update_into_with_progress<F>(
    release: &UpdateReleaseInfo,
    updates_root: &Path,
    mut on_progress: F,
) -> Result<StagedUpdate>
where
    F: FnMut(UpdateDownloadProgress),
{
    fs::create_dir_all(updates_root).with_context(|| {
        format!("创建更新暂存根目录失败：{}", updates_root.display())
    })?;
    let safe_ver: String = release
        .version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let staging_dir = updates_root.join(format!("staging-{safe_ver}-{}", std::process::id()));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)?;

    let safe_asset = Path::new(&release.asset_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("update-archive");
    let archive_path = staging_dir.join(safe_asset);

    on_progress(UpdateDownloadProgress::initial(release.asset_size));

    let client = build_http_client(600)?;
    let mut resp = client
        .get(&release.download_url)
        .send()
        .with_context(|| format!("下载更新包失败：{}", release.download_url))?;
    ensure!(
        resp.status().is_success(),
        "下载更新包返回异常状态码：{}",
        resp.status()
    );

    let total_bytes = resp.content_length().or(release.asset_size);
    let mut out = File::create(&archive_path)
        .with_context(|| format!("创建临时下载文件失败：{}", archive_path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded_bytes = 0u64;
    let mut last_reported_bytes = 0u64;
    let mut last_reported_pct: Option<u8> = None;
    on_progress(UpdateDownloadProgress {
        phase: UpdateDownloadPhase::Downloading,
        downloaded_bytes: 0,
        total_bytes,
    });
    loop {
        let n = resp.read(&mut buf).context("读取更新包数据流失败")?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).context("写入临时下载文件失败")?;
        hasher.update(&buf[..n]);
        downloaded_bytes += n as u64;
        let current_pct = total_bytes.filter(|&t| t > 0).map(|t| {
            ((downloaded_bytes as f64 / t as f64).clamp(0.0, 1.0) * 100.0).round() as u8
        });
        let should_emit = downloaded_bytes.saturating_sub(last_reported_bytes) >= 128 * 1024
            || current_pct != last_reported_pct
            || total_bytes.is_some_and(|t| downloaded_bytes >= t);
        if should_emit {
            last_reported_bytes = downloaded_bytes;
            last_reported_pct = current_pct;
            on_progress(UpdateDownloadProgress {
                phase: UpdateDownloadPhase::Downloading,
                downloaded_bytes,
                total_bytes,
            });
        }
    }
    out.flush()?;
    drop(out);

    let final_total = total_bytes.or(Some(downloaded_bytes));
    on_progress(UpdateDownloadProgress {
        phase: UpdateDownloadPhase::Verifying,
        downloaded_bytes,
        total_bytes: final_total,
    });

    let computed_sha256 = hex_lower(&hasher.finalize());
    if let Some(expected) = &release.expected_sha256 {
        if !computed_sha256.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_dir_all(&staging_dir);
            bail!(
                "更新包 SHA-256 校验不匹配（期望 {expected}，实际 {computed_sha256}），已中止安装并清理临时文件"
            );
        }
    }

    let payload_dir = staging_dir.join("payload");
    if release.archive_kind.supports_in_place_replace() {
        on_progress(UpdateDownloadProgress {
            phase: UpdateDownloadPhase::Extracting,
            downloaded_bytes,
            total_bytes: final_total,
        });
        fs::create_dir_all(&payload_dir)?;
        match release.archive_kind {
            UpdateArchiveKind::TarGz => extract_tar_gz(&archive_path, &payload_dir)?,
            UpdateArchiveKind::Zip => extract_zip(&archive_path, &payload_dir)?,
            _ => unreachable!(),
        }
        let resolved_payload = unwrap_single_root_dir(&payload_dir)?;
        verify_staged_payload(&resolved_payload)?;
        on_progress(UpdateDownloadProgress {
            phase: UpdateDownloadPhase::Applying,
            downloaded_bytes,
            total_bytes: final_total,
        });
        return Ok(StagedUpdate {
            version: release.version.clone(),
            archive_kind: release.archive_kind,
            staging_dir,
            archive_path,
            payload_dir: resolved_payload,
            computed_sha256,
            expected_sha256: release.expected_sha256.clone(),
        });
    }

    on_progress(UpdateDownloadProgress {
        phase: UpdateDownloadPhase::Applying,
        downloaded_bytes,
        total_bytes: final_total,
    });
    Ok(StagedUpdate {
        version: release.version.clone(),
        archive_kind: release.archive_kind,
        staging_dir,
        archive_path,
        payload_dir,
        computed_sha256,
        expected_sha256: release.expected_sha256.clone(),
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn sanitize_archive_rel_path(raw: &str) -> Result<Option<PathBuf>> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed == "." {
        return Ok(None);
    }
    let mut out = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("更新压缩包包含非法路径穿越条目：{raw}");
            }
        }
    }
    if out.as_os_str().is_empty() {
        Ok(None)
    } else {
        Ok(Some(out))
    }
}

/// Pure-Rust POSIX/ustar/PAX/GNU-LongName `.tar.gz` extractor with path-traversal protection.
pub fn extract_tar_gz(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("打开 tar.gz 失败：{}", archive_path.display()))?;
    let mut decoder = GzDecoder::new(file);
    extract_tar_stream(&mut decoder, dest_dir)
}

fn extract_tar_stream<R: Read>(reader: &mut R, dest_dir: &Path) -> Result<()> {
    let mut header = [0u8; 512];
    let mut pending_long_name: Option<String> = None;
    let mut pending_pax_path: Option<String> = None;

    loop {
        if !read_exact_or_eof(reader, &mut header)? {
            break;
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let size = parse_tar_octal(&header[124..136])?;
        let mode = parse_tar_octal(&header[100..108]).unwrap_or(0o644) as u32;
        let typeflag = header[156];
        let pad = (512 - (size % 512)) % 512;

        if typeflag == b'L' {
            let mut name_buf = vec![0u8; size as usize];
            reader.read_exact(&mut name_buf)?;
            skip_bytes(reader, pad)?;
            let name = String::from_utf8_lossy(&name_buf)
                .trim_end_matches('\0')
                .to_owned();
            pending_long_name = Some(name);
            continue;
        }
        if typeflag == b'x' || typeflag == b'g' {
            let mut pax_buf = vec![0u8; size as usize];
            reader.read_exact(&mut pax_buf)?;
            skip_bytes(reader, pad)?;
            if typeflag == b'x' {
                pending_pax_path = parse_pax_path(&pax_buf);
            }
            continue;
        }

        let raw_name = pending_pax_path
            .take()
            .or_else(|| pending_long_name.take())
            .unwrap_or_else(|| {
                let name = tar_cstr(&header[0..100]);
                let prefix = tar_cstr(&header[345..500]);
                if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                }
            });

        let rel = sanitize_archive_rel_path(&raw_name)?;
        match typeflag {
            b'5' => {
                if let Some(rel_path) = rel {
                    fs::create_dir_all(dest_dir.join(rel_path))?;
                }
                skip_bytes(reader, size + pad)?;
            }
            0 | b'0' => {
                if let Some(rel_path) = rel {
                    let out_path = dest_dir.join(rel_path);
                    if let Some(parent) = out_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut out = File::create(&out_path)?;
                    let mut limited = reader.take(size);
                    io::copy(&mut limited, &mut out)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(
                            &out_path,
                            fs::Permissions::from_mode(mode & 0o777),
                        );
                    }
                    #[cfg(not(unix))]
                    let _ = mode;
                    skip_bytes(reader, pad)?;
                } else {
                    skip_bytes(reader, size + pad)?;
                }
            }
            _ => {
                // Skip symlinks/special entries cleanly (portable bundles use regular files/dirs).
                skip_bytes(reader, size + pad)?;
            }
        }
    }
    Ok(())
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<bool> {
    let mut offset = 0;
    while offset < buf.len() {
        let n = reader.read(&mut buf[offset..])?;
        if n == 0 {
            if offset == 0 {
                return Ok(false);
            }
            bail!("tar 压缩包数据不完整（提前遇到 EOF）");
        }
        offset += n;
    }
    Ok(true)
}

fn skip_bytes<R: Read>(reader: &mut R, count: u64) -> Result<()> {
    if count == 0 {
        return Ok(());
    }
    let mut limited = reader.take(count);
    io::copy(&mut limited, &mut io::sink())?;
    Ok(())
}

fn tar_cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn parse_tar_octal(field: &[u8]) -> Result<u64> {
    if !field.is_empty() && (field[0] & 0x80) != 0 {
        let mut val = 0u64;
        for &b in &field[1..] {
            val = (val << 8) | u64::from(b);
        }
        return Ok(val);
    }
    let text = tar_cstr(field);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(trimmed, 8).with_context(|| format!("非法 tar 八进制字段：{trimmed}"))
}

fn parse_pax_path(buf: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(buf);
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once(' ')
            && let Some(val) = rest.strip_prefix("path=")
        {
            return Some(val.to_owned());
        }
    }
    None
}

/// Extract a `.zip` archive with strict path-traversal rejection and Unix executable bit preservation.
pub fn extract_zip(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("打开 zip 失败：{}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("解析 zip 归档失败")?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel_path) = entry.enclosed_name() else {
            bail!("zip 更新包包含非法路径条目：{}", entry.name());
        };
        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode & 0o777));
            }
        }
    }
    Ok(())
}

/// If an archive wraps everything in a single top-level directory (like `QuickAgent-0.2.2-Linux-x86_64/`),
/// unwrap into that directory unless that directory itself is a macOS `.app` bundle.
fn unwrap_single_root_dir(payload_dir: &Path) -> Result<PathBuf> {
    let entries: Vec<PathBuf> = fs::read_dir(payload_dir)?
        .filter_map(|e| e.ok().map(|de| de.path()))
        .collect();
    if entries.len() == 1 && entries[0].is_dir() {
        let is_app_bundle = entries[0]
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        if !is_app_bundle {
            return Ok(entries[0].clone());
        }
    }
    Ok(payload_dir.to_path_buf())
}

fn verify_staged_payload(payload_dir: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    let expected = payload_dir.join("quickagent-iced.exe");
    #[cfg(target_os = "macos")]
    let expected = if payload_dir.join("QuickAgent.app/Contents/MacOS/quickagent-iced").is_file() {
        payload_dir.join("QuickAgent.app/Contents/MacOS/quickagent-iced")
    } else {
        payload_dir.join("quickagent-iced")
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let expected = payload_dir.join("quickagent-iced");

    ensure!(
        expected.is_file(),
        "更新包解压后未找到预期的主程序（{}），已中止覆盖安装",
        expected.display()
    );
    Ok(())
}

/// Launch the platform-specific detached updater helper (which waits for the current process
/// to exit, applies the staged payload cleanly, and relaunches QuickAgent).
///
/// For `.dmg` / Setup `.exe` installers, opens the downloaded installer directly instead.
/// Returns `Ok(true)` if the caller should immediately call `iced::exit()`, or `Ok(false)` if
/// an external installer was opened and the app may stay running.
pub fn apply_staged_update_and_relaunch(
    staged: &StagedUpdate,
    target: &InstallTargetInfo,
) -> Result<bool> {
    if !staged.archive_kind.supports_in_place_replace() {
        open_path_in_os(&staged.archive_path)
            .map_err(|e| anyhow!("打开安装包失败：{e}"))?;
        return Ok(false);
    }
    ensure!(
        target.can_self_replace,
        "{}",
        target
            .reason
            .as_deref()
            .unwrap_or("当前安装目录不支持自动替换更新")
    );

    let pid = std::process::id();
    #[cfg(windows)]
    {
        spawn_windows_updater(staged, target, pid)?;
        Ok(true)
    }
    #[cfg(target_os = "macos")]
    {
        spawn_macos_updater(staged, target, pid)?;
        Ok(true)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        spawn_linux_updater(staged, target, pid)?;
        Ok(true)
    }
}

#[cfg(unix)]
fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_linux_updater(
    staged: &StagedUpdate,
    target: &InstallTargetInfo,
    old_pid: u32,
) -> Result<()> {
    let script_path = staged.staging_dir.join("apply-update.sh");
    let install_q = sh_quote(&target.install_root);
    let payload_q = sh_quote(&staged.payload_dir);
    let staging_q = sh_quote(&staged.staging_dir);
    let relaunch_q = sh_quote(&target.install_root.join("quickagent-iced"));

    let script = format!(
        r#"#!/usr/bin/env sh
set -eu
OLD_PID={old_pid}
INSTALL_DIR={install_q}
PAYLOAD_DIR={payload_q}
STAGING_DIR={staging_q}
RELAUNCH_BIN={relaunch_q}

i=0
while kill -0 "$OLD_PID" 2>/dev/null && [ "$i" -lt 60 ]; do
  sleep 0.25
  i=$((i + 1))
done

if [ -d "$PAYLOAD_DIR/bundled_plugins" ]; then
  rm -rf "$INSTALL_DIR/bundled_plugins"
fi
if [ -d "$PAYLOAD_DIR/src/server/builtin_plugins" ]; then
  rm -rf "$INSTALL_DIR/src/server/builtin_plugins"
fi

cp -a "$PAYLOAD_DIR/." "$INSTALL_DIR/"
chmod +x "$RELAUNCH_BIN" 2>/dev/null || true
rm -rf "$STAGING_DIR" 2>/dev/null || true

unset GROW_CONFIG_DIR
export GROW_RESOURCES_DIR="$INSTALL_DIR"
nohup "$RELAUNCH_BIN" >/dev/null 2>&1 &
"#
    );
    fs::write(&script_path, script)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
    }

    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg(&script_path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::reset_restart_command(&mut cmd);
    cmd.spawn().context("启动 Linux 更新替换进程失败")?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn spawn_macos_updater(
    staged: &StagedUpdate,
    target: &InstallTargetInfo,
    old_pid: u32,
) -> Result<()> {
    let script_path = staged.staging_dir.join("apply-update.sh");
    let is_app = target
        .install_root
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    let staged_app = staged.payload_dir.join("QuickAgent.app");

    let script = if is_app && staged_app.is_dir() {
        let app_q = sh_quote(&target.install_root);
        let bak_q = sh_quote(&target.install_root.with_extension("app.bak"));
        let new_app_q = sh_quote(&staged_app);
        let staging_q = sh_quote(&staged.staging_dir);
        format!(
            r#"#!/usr/bin/env sh
set -eu
OLD_PID={old_pid}
TARGET_APP={app_q}
BACKUP_APP={bak_q}
NEW_APP={new_app_q}
STAGING_DIR={staging_q}

i=0
while kill -0 "$OLD_PID" 2>/dev/null && [ "$i" -lt 60 ]; do
  sleep 0.25
  i=$((i + 1))
done

rm -rf "$BACKUP_APP"
mv "$TARGET_APP" "$BACKUP_APP"
if mv "$NEW_APP" "$TARGET_APP"; then
  rm -rf "$BACKUP_APP" "$STAGING_DIR" 2>/dev/null || true
else
  mv "$BACKUP_APP" "$TARGET_APP" 2>/dev/null || true
  exit 1
fi
open -n "$TARGET_APP"
"#
        )
    } else {
        let install_q = sh_quote(&target.install_root);
        let payload_q = sh_quote(&staged.payload_dir);
        let staging_q = sh_quote(&staged.staging_dir);
        let relaunch_q = sh_quote(&target.install_root.join("quickagent-iced"));
        format!(
            r#"#!/usr/bin/env sh
set -eu
OLD_PID={old_pid}
INSTALL_DIR={install_q}
PAYLOAD_DIR={payload_q}
STAGING_DIR={staging_q}
RELAUNCH_BIN={relaunch_q}

i=0
while kill -0 "$OLD_PID" 2>/dev/null && [ "$i" -lt 60 ]; do
  sleep 0.25
  i=$((i + 1))
done

cp -a "$PAYLOAD_DIR/." "$INSTALL_DIR/"
chmod +x "$RELAUNCH_BIN" 2>/dev/null || true
rm -rf "$STAGING_DIR" 2>/dev/null || true
nohup "$RELAUNCH_BIN" >/dev/null 2>&1 &
"#
        )
    };

    fs::write(&script_path, script)?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
    }
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg(&script_path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::reset_restart_command(&mut cmd);
    cmd.spawn().context("启动 macOS 更新替换进程失败")?;
    Ok(())
}

#[cfg(windows)]
fn ps_quote(path: &Path) -> String {
    let s = strip_verbatim_prefix(&path.to_string_lossy());
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(windows)]
fn spawn_windows_updater(
    staged: &StagedUpdate,
    target: &InstallTargetInfo,
    old_pid: u32,
) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let script_path = staged.staging_dir.join("apply-update.ps1");
    let install_q = ps_quote(&target.install_root);
    let payload_q = ps_quote(&staged.payload_dir);
    let staging_q = ps_quote(&staged.staging_dir);
    let relaunch_q = ps_quote(&target.install_root.join("quickagent-iced.exe"));

    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$OldPid = {old_pid}
$InstallDir = {install_q}
$PayloadDir = {payload_q}
$StagingDir = {staging_q}
$RelaunchExe = {relaunch_q}

for ($i = 0; $i -lt 80; $i++) {{
  if (-not (Get-Process -Id $OldPid -ErrorAction SilentlyContinue)) {{ break }}
  Start-Sleep -Milliseconds 250
}}
Start-Sleep -Milliseconds 350

for ($attempt = 0; $attempt -lt 8; $attempt++) {{
  try {{
    if (Test-Path (Join-Path $PayloadDir 'bundled_plugins')) {{
      Remove-Item -LiteralPath (Join-Path $InstallDir 'bundled_plugins') -Recurse -Force -ErrorAction SilentlyContinue
    }}
    if (Test-Path (Join-Path $PayloadDir 'src\server\builtin_plugins')) {{
      Remove-Item -LiteralPath (Join-Path $InstallDir 'src\server\builtin_plugins') -Recurse -Force -ErrorAction SilentlyContinue
    }}
    Copy-Item -Path (Join-Path $PayloadDir '*') -Destination $InstallDir -Recurse -Force
    break
  }} catch {{
    Start-Sleep -Milliseconds 500
  }}
}}

Remove-Item Env:GROW_CONFIG_DIR -ErrorAction SilentlyContinue
Start-Process -FilePath $RelaunchExe -WorkingDirectory $InstallDir
Start-Sleep -Milliseconds 300
Remove-Item -LiteralPath $StagingDir -Recurse -Force -ErrorAction SilentlyContinue
"#
    );
    // Write UTF-8 with BOM so Windows PowerShell 5.1 reads non-ASCII paths cleanly.
    let mut bytes = Vec::with_capacity(3 + script.len());
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(script.as_bytes());
    fs::write(&script_path, bytes)?;

    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script_path)
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);
    crate::reset_restart_command(&mut cmd);
    cmd.spawn().context("启动 Windows 更新替换进程失败")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use serde_json::json;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prereleases() {
        assert_eq!(compare_semver("v0.2.2", "0.2.1"), Ordering::Greater);
        assert_eq!(compare_semver("0.2.1", "v0.2.1"), Ordering::Equal);
        assert_eq!(compare_semver("0.10.0", "0.2.9"), Ordering::Greater);
        assert_eq!(compare_semver("0.2.2", "0.2.2-rc.1"), Ordering::Greater);
        assert_eq!(compare_semver("0.2.2-rc.2", "0.2.2-rc.1"), Ordering::Greater);
        assert_eq!(compare_semver("0.2.0", "0.2.1"), Ordering::Less);
    }

    #[test]
    fn normalize_update_source_supports_github_and_intranet_urls() {
        assert_eq!(
            normalize_update_source("").unwrap(),
            DEFAULT_GITHUB_RELEASE_API
        );
        assert_eq!(
            normalize_update_source("quickagent-lab/quickagent").unwrap(),
            "https://api.github.com/repos/quickagent-lab/quickagent/releases/latest"
        );
        assert_eq!(
            normalize_update_source("https://github.com/quickagent-lab/quickagent/releases").unwrap(),
            "https://api.github.com/repos/quickagent-lab/quickagent/releases/latest"
        );
        assert_eq!(
            normalize_update_source("http://192.168.1.50:8080/quickagent/latest.json").unwrap(),
            "http://192.168.1.50:8080/quickagent/latest.json"
        );
        assert!(normalize_update_source("not a valid url").is_err());
    }

    #[test]
    fn parse_github_release_picks_platform_asset_and_sha256() {
        let hash = "a".repeat(64);
        let body = json!({
            "tag_name": "v0.2.2",
            "body": "- 新增固定官方厂商卡片\n- 支持自动更新",
            "html_url": "https://github.com/quickagent-lab/quickagent/releases/tag/v0.2.2",
            "published_at": "2026-12-22T01:00:00Z",
            "assets": [
                {
                    "name": "QuickAgent-0.2.2-Linux-x86_64-portable.tar.gz",
                    "browser_download_url": "https://github.com/quickagent-lab/quickagent/releases/download/v0.2.2/QuickAgent-0.2.2-Linux-x86_64-portable.tar.gz",
                    "size": 123456,
                    "digest": format!("sha256:{hash}")
                },
                {
                    "name": "QuickAgent-0.2.2-Windows-x64-portable.zip",
                    "browser_download_url": "https://github.com/quickagent-lab/quickagent/releases/download/v0.2.2/QuickAgent-0.2.2-Windows-x64-portable.zip",
                    "size": 234567
                },
                {
                    "name": "QuickAgent-0.2.2-macOS-arm64.dmg",
                    "browser_download_url": "https://github.com/quickagent-lab/quickagent/releases/download/v0.2.2/QuickAgent-0.2.2-macOS-arm64.dmg",
                    "size": 345678
                }
            ]
        });

        let linux = parse_update_response(DEFAULT_GITHUB_RELEASE_API, &body, "linux-x86_64", "0.2.1").unwrap();
        match linux {
            UpdateCheckResult::Available(info) => {
                assert_eq!(info.version, "0.2.2");
                assert_eq!(info.archive_kind, UpdateArchiveKind::TarGz);
                assert_eq!(info.expected_sha256.as_deref(), Some(hash.as_str()));
            }
            _ => panic!("expected Available"),
        }

        let win = parse_update_response(DEFAULT_GITHUB_RELEASE_API, &body, "windows-x86_64", "0.2.1").unwrap();
        match win {
            UpdateCheckResult::Available(info) => {
                assert_eq!(info.archive_kind, UpdateArchiveKind::Zip);
                assert!(info.asset_name.ends_with(".zip"));
            }
            _ => panic!("expected Available"),
        }

        let mac = parse_update_response(DEFAULT_GITHUB_RELEASE_API, &body, "macos-aarch64", "0.2.1").unwrap();
        match mac {
            UpdateCheckResult::Available(info) => {
                assert_eq!(info.archive_kind, UpdateArchiveKind::MacOsDmg);
            }
            _ => panic!("expected Available"),
        }

        let same = parse_update_response(DEFAULT_GITHUB_RELEASE_API, &body, "linux-x86_64", "0.2.2").unwrap();
        assert!(matches!(same, UpdateCheckResult::UpToDate { .. }));
    }

    #[test]
    fn parse_custom_manifest_resolves_relative_urls() {
        let hash = "b".repeat(64);
        let manifest = json!({
            "version": "0.2.3",
            "notes": "内网发布测试",
            "platforms": {
                "windows-x86_64": {
                    "url": "QuickAgent-0.2.3-Windows-x64-portable.zip",
                    "sha256": hash
                }
            }
        });
        let res = parse_update_response(
            "http://192.168.1.9/releases/latest.json",
            &manifest,
            "windows-x86_64",
            "0.2.1",
        )
        .unwrap();
        match res {
            UpdateCheckResult::Available(info) => {
                assert_eq!(
                    info.download_url,
                    "http://192.168.1.9/releases/QuickAgent-0.2.3-Windows-x64-portable.zip"
                );
                assert_eq!(info.expected_sha256.as_deref(), Some(hash.as_str()));
            }
            _ => panic!("expected Available"),
        }
    }

    #[test]
    fn sha256sums_parser_matches_asset_by_basename() {
        let h1 = "1".repeat(64);
        let h2 = "2".repeat(64);
        let txt = format!(
            "{h1}  dist/QuickAgent-0.2.2-Linux-x86_64-portable.tar.gz\n{h2} *QuickAgent-0.2.2-Windows-x64-portable.zip\n"
        );
        assert_eq!(
            parse_sha256_from_sums(&txt, "QuickAgent-0.2.2-Windows-x64-portable.zip").as_deref(),
            Some(h2.as_str())
        );
        assert_eq!(parse_sha256_from_sums(&h1, "anything.zip").as_deref(), Some(h1.as_str()));
    }

    #[test]
    fn detect_install_target_handles_cargo_target_windows_verbatim_and_macos_bundle() {
        let dev = detect_install_target(Path::new("/home/dev/repo/desktop-iced/target/release/quickagent-iced"));
        assert!(!dev.can_self_replace);

        let win_dev = detect_install_target(Path::new(r"\\?\C:\build\target\release\quickagent-iced.exe"));
        assert!(!win_dev.can_self_replace);
        assert_eq!(
            win_dev.executable_path,
            PathBuf::from(r"C:\build\target\release\quickagent-iced.exe")
        );

        let tmp = tempfile::tempdir().unwrap();
        let app_bin = tmp.path().join("QuickAgent.app/Contents/MacOS/quickagent-iced");
        fs::create_dir_all(app_bin.parent().unwrap()).unwrap();
        let mac = detect_install_target(&app_bin);
        assert_eq!(mac.install_root, tmp.path().join("QuickAgent.app"));
        assert!(mac.can_self_replace);
    }

    fn make_tar_header(name: &str, size: u64, typeflag: u8) -> [u8; 512] {
        let mut h = [0u8; 512];
        let nb = name.as_bytes();
        h[..nb.len()].copy_from_slice(nb);
        h[100..107].copy_from_slice(b"0000755");
        let size_oct = format!("{size:011o}");
        h[124..135].copy_from_slice(size_oct.as_bytes());
        h[148..156].fill(b' ');
        h[156] = typeflag;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        let sum_oct = format!("{sum:06o}\0 ");
        h[148..156].copy_from_slice(sum_oct.as_bytes());
        h
    }

    #[test]
    fn tar_gz_extraction_unpacks_nested_files_and_rejects_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("pkg.tar.gz");
        {
            let f = File::create(&archive).unwrap();
            let mut gz = GzEncoder::new(f, Compression::default());
            let data = b"hello-quickagent";
            gz.write_all(&make_tar_header("QuickAgent-0.2.2/quickagent-iced", data.len() as u64, b'0')).unwrap();
            gz.write_all(data).unwrap();
            let pad = 512 - (data.len() % 512);
            gz.write_all(&vec![0u8; pad]).unwrap();
            gz.write_all(&[0u8; 1024]).unwrap();
            gz.finish().unwrap();
        }
        let out = tmp.path().join("out");
        extract_tar_gz(&archive, &out).unwrap();
        let unwrapped = unwrap_single_root_dir(&out).unwrap();
        assert_eq!(fs::read(unwrapped.join("quickagent-iced")).unwrap(), b"hello-quickagent");

        // Path traversal must be rejected.
        let evil = tmp.path().join("evil.tar.gz");
        {
            let f = File::create(&evil).unwrap();
            let mut gz = GzEncoder::new(f, Compression::default());
            let data = b"bad";
            gz.write_all(&make_tar_header("../escape.txt", data.len() as u64, b'0')).unwrap();
            gz.write_all(data).unwrap();
            gz.write_all(&vec![0u8; 512 - data.len()]).unwrap();
            gz.write_all(&[0u8; 1024]).unwrap();
            gz.finish().unwrap();
        }
        assert!(extract_tar_gz(&evil, &tmp.path().join("evil_out")).is_err());
    }

    #[test]
    fn zip_extraction_unpacks_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("pkg.zip");
        {
            let f = File::create(&archive).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("quickagent-iced.exe", opts).unwrap();
            zw.write_all(b"MZ-dummy").unwrap();
            zw.finish().unwrap();
        }
        let out = tmp.path().join("out");
        extract_zip(&archive, &out).unwrap();
        assert_eq!(fs::read(out.join("quickagent-iced.exe")).unwrap(), b"MZ-dummy");
    }

    #[test]
    fn download_progress_ratio_and_percent_cover_all_phases() {
        let p0 = UpdateDownloadProgress::initial(Some(1000));
        assert_eq!(p0.ratio(), 0.0);
        assert_eq!(p0.percent(), Some(0));

        let p_mid = UpdateDownloadProgress {
            phase: UpdateDownloadPhase::Downloading,
            downloaded_bytes: 420,
            total_bytes: Some(1000),
        };
        assert!((p_mid.ratio() - 0.42).abs() < 0.001);
        assert_eq!(p_mid.percent(), Some(42));

        let p_unknown = UpdateDownloadProgress {
            phase: UpdateDownloadPhase::Downloading,
            downloaded_bytes: 512,
            total_bytes: None,
        };
        assert_eq!(p_unknown.ratio(), 0.0);
        assert_eq!(p_unknown.percent(), None);

        for phase in [
            UpdateDownloadPhase::Verifying,
            UpdateDownloadPhase::Extracting,
            UpdateDownloadPhase::Applying,
        ] {
            let done = UpdateDownloadProgress {
                phase,
                downloaded_bytes: 1000,
                total_bytes: Some(1000),
            };
            assert_eq!(done.ratio(), 1.0);
            assert_eq!(done.percent(), Some(100));
        }
    }
}

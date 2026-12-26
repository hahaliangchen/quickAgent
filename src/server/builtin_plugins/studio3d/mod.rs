//! Embedded desktop RPC. The renderer, history and live document stay on the Elm thread.
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

use crate::server::{
    builtin_plugins::ToolHandler,
    plugin_protocol::{NativeContributions, NativeTool, ToolPermission},
    skill_packages::{self, Package},
};

tokio::task_local! { pub(super) static TASK: String; }
tokio::task_local! { static DIRECT: bool; }
static ENABLED: AtomicBool = AtomicBool::new(false);
static DESKTOP: Mutex<Option<mpsc::Sender<Request>>> = Mutex::new(None);

/// Scope a loopback direct-MCP studio tool call so `studio3d__*` tools can run
/// against the live embedded desktop without requiring an active LLM chat task.
pub async fn scope_direct<F: std::future::Future>(
    workspace_root: std::path::PathBuf,
    action: F,
) -> F::Output {
    let visual = VisualContext::mcp(&workspace_root);
    let task = visual.task_id().to_owned();
    DIRECT
        .scope(
            true,
            TASK.scope(task, VISUAL.scope((workspace_root, visual), action)),
        )
        .await
}

/// Only installed by the embedded desktop, never a standalone or remote server.
pub fn enable() {
    ENABLED.store(true, Ordering::Release);
}

pub const CAPTURE: &str = "studio3d__capture_viewport";
pub const RENDER_OFFLINE: &str = "studio3d__render_offline";
pub const ASSET_LIBRARY: &str = "studio3d__asset_library";
pub const RENDER_SEQUENCE: &str = "studio3d__render_sequence";
pub const SIMULATE_PHYSICS: &str = "studio3d__simulate_physics";
pub const IMPORT_ASSET: &str = "studio3d__import_asset";
pub const SET_ENVIRONMENT: &str = "studio3d__set_environment";
pub const SET_TEXTURE_MAP: &str = "studio3d__set_texture_map";
pub const EXPORT_UV_TEMPLATE: &str = "studio3d__export_uv_template";

/// Tools that save visual artifacts and require the `VISUAL` task-local context.
pub(crate) fn needs_visual_context(name: &str) -> bool {
    matches!(name, CAPTURE | RENDER_OFFLINE | RENDER_SEQUENCE)
}
use crate::media::visual_artifacts::{self, VisualContext};

tokio::task_local! {
    pub(crate) static VISUAL: (std::path::PathBuf, VisualContext);
}

// Claim the live scene on the UI thread. Only the immutable snapshot and its render
// closure cross back; no render or image encoding may block the event loop.
pub enum Reply {
    Data(Value),
    Capture(Box<dyn FnOnce(Arc<AtomicBool>) -> Result<(Value, Vec<u8>)> + Send>),
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Data(_) => "Data",
            Self::Capture(_) => "Capture",
        })
    }
}

static CAPTURE_SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub fn listen() -> mpsc::Receiver<Request> {
    let (tx, rx) = mpsc::channel(16);
    *DESKTOP.lock().unwrap() = Some(tx);
    rx
}

#[derive(Debug)]
struct Call {
    task: String,
    direct: bool,
    name: String,
    args: Value,
    reply: oneshot::Sender<Result<Reply>>,
}

/// Iced messages can be cloned, but a call may be claimed exactly once.
#[derive(Clone, Debug)]
pub struct Request(Arc<Mutex<Option<Call>>>);

impl Request {
    pub fn is_direct(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|c| c.direct)
    }

    pub fn respond(self, handle: impl FnOnce(&str, &str, Value) -> Result<Reply>) {
        let call = self.0.lock().unwrap().take();
        if let Some(call) = call
            && !call.reply.is_closed()
        {
            let result = handle(&call.task, &call.name, call.args);
            let _ = call.reply.send(result);
        }
    }
}

pub const SAVE_PROJECT: &str = "studio3d__save_project";
pub const OPEN_PROJECT: &str = "studio3d__open_project";

// Agent files are deliberately restricted to a single filename in the invoking workspace.
// Neither a path remembered by the desktop nor a path embedded in a Q3D file grants access.
fn validate_workspace_filename(
    root: &std::path::Path,
    path: &str,
    ext: &str,
    allow_existing: bool,
    require_existing: bool,
) -> Result<std::path::PathBuf> {
    let stem = path
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    anyhow::ensure!(
        path.len() <= 240
            && path.trim() == path
            && !stem.is_empty()
            && path.to_ascii_lowercase().ends_with(ext)
            && !path.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
            && !path.chars().any(char::is_control)
            && !matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            && !["COM", "LPT"].iter().any(|p| stem
                .strip_prefix(p)
                .is_some_and(|v| { v.chars().count() == 1 && v.chars().all(|c| c.is_numeric()) })),
        "expected a plain {ext} filename in the workspace root"
    );
    let full = root.join(path);
    match full.symlink_metadata() {
        Ok(m) => {
            anyhow::ensure!(m.is_file(), "expected a regular file (no links)");
            anyhow::ensure!(
                allow_existing,
                "file exists; overwrite requires explicit consent"
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !require_existing => {}
        Err(e) => return Err(e.into()),
    }
    Ok(full)
}

fn project_args(root: &std::path::Path, name: &str, args: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Options {
        path: String,
        expected_revision: u64,
        overwrite: Option<bool>,
        discard_unsaved: Option<bool>,
    }
    let o: Options = serde_json::from_value(args)?;
    let full = validate_workspace_filename(
        root,
        &o.path,
        ".q3d",
        name == OPEN_PROJECT || o.overwrite == Some(true),
        name == OPEN_PROJECT,
    )?;
    Ok(
        serde_json::json!({"path":full.to_str().context("workspace path is not Unicode")?,
        "expected_revision":o.expected_revision,"overwrite":o.overwrite.unwrap_or(false),
        "discard_unsaved":o.discard_unsaved.unwrap_or(false)}),
    )
}

fn offline_render_args(root: &std::path::Path, mut args: Value) -> Result<Value> {
    if let Some(obj) = args.as_object_mut()
        && let Some(exr_val) = obj.get("exr_path").and_then(|v| v.as_str()).map(str::to_owned)
    {
        let overwrite = obj
            .get("overwrite")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let full = validate_workspace_filename(root, &exr_val, ".exr", overwrite, false)?;
        let full_str = full
            .to_str()
            .context("workspace path is not Unicode")?
            .to_owned();
        obj.insert("exr_path".to_owned(), serde_json::json!(full_str));
    }
    Ok(args)
}

fn sequence_args(root: &std::path::Path, mut args: Value) -> Result<Value> {
    if let Some(obj) = args.as_object_mut()
        && let Some(dir_name) = obj.get("output_dir").and_then(|v| v.as_str()).map(str::to_owned)
    {
        let upper = dir_name.trim().to_ascii_uppercase();
        anyhow::ensure!(
            !dir_name.is_empty()
                && dir_name.len() <= 80
                && dir_name.trim() == dir_name
                && !dir_name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*', '.'])
                && !dir_name.chars().any(char::is_control)
                && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL"),
            "output_dir 需为工作区根目录下的单个纯目录名"
        );
        let full = root.join(&dir_name);
        let full_str = full
            .to_str()
            .context("workspace path is not Unicode")?
            .to_owned();
        obj.insert("output_dir".to_owned(), serde_json::json!(full_str));
    }
    Ok(args)
}

fn edit_args(root: &std::path::Path, mut args: Value) -> Result<Value> {
    let Some(cmds) = args.get_mut("commands").and_then(|v| v.as_array_mut()) else {
        return Ok(args);
    };
    let canon_root = std::fs::canonicalize(root)
        .map(|p| crate::tools::file_edit::strip_verbatim_prefix(&p))
        .unwrap_or_else(|_| root.to_path_buf());
    for cmd in cmds {
        if cmd.get("op").and_then(|v| v.as_str()) != Some("set_image_texture") {
            continue;
        }
        let raw = cmd
            .get("path")
            .and_then(|v| v.as_str())
            .context("set_image_texture 缺少 path")?
            .trim();
        let norm = raw.replace('\\', "/");
        anyhow::ensure!(
            !norm.is_empty()
                && !norm.starts_with('/')
                && !norm.contains(':')
                && !norm.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..")
                && !norm.chars().any(char::is_control),
            "set_image_texture 仅允许工作区内的相对图片路径（禁止绝对路径或 ..）"
        );
        let lower = norm.to_ascii_lowercase();
        anyhow::ensure!(
            lower.ends_with(".png")
                || lower.ends_with(".jpg")
                || lower.ends_with(".jpeg")
                || lower.ends_with(".webp"),
            "贴图文件仅支持 .png / .jpg / .jpeg / .webp"
        );
        let candidate = root.join(&norm);
        let canon = std::fs::canonicalize(&candidate)
            .with_context(|| format!("找不到贴图文件：{norm}"))?;
        let clean = crate::tools::file_edit::strip_verbatim_prefix(&canon);
        anyhow::ensure!(
            clean.starts_with(&canon_root),
            "贴图路径超出当前工作区范围：{norm}"
        );
        let clean_str = clean
            .to_str()
            .context("texture path is not Unicode")?
            .to_owned();
        if let Some(obj) = cmd.as_object_mut() {
            obj.insert("path".to_owned(), serde_json::json!(clean_str));
        }
    }
    Ok(args)
}

fn resolve_workspace_rel(
    root: &std::path::Path,
    raw: &str,
    exts: &[&str],
    require_existing: bool,
) -> Result<String> {
    let trimmed = raw.trim().replace('\\', "/");
    anyhow::ensure!(
        !trimmed.is_empty() && trimmed.len() <= 260 && !trimmed.chars().any(char::is_control),
        "expected a non-empty relative path inside the workspace"
    );
    let lower = trimmed.to_ascii_lowercase();
    anyhow::ensure!(
        exts.iter().any(|e| lower.ends_with(e)),
        "expected file extension in {exts:?}"
    );
    let rel = std::path::Path::new(&trimmed);
    anyhow::ensure!(
        !rel.is_absolute()
            && rel
                .components()
                .all(|c| !matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_))),
        "path must stay within the invoking workspace"
    );
    let full = root.join(rel);
    if require_existing {
        let meta = std::fs::symlink_metadata(&full)
            .with_context(|| format!("file not found in workspace: {trimmed}"))?;
        anyhow::ensure!(meta.is_file(), "expected a regular file (no symlinks)");
    } else if let Ok(meta) = std::fs::symlink_metadata(&full) {
        anyhow::ensure!(meta.is_file(), "expected a regular file (no symlinks)");
    }
    Ok(crate::tools::file_edit::display_path(&full))
}

fn bridge_path_args(root: &std::path::Path, name: &str, mut args: Value) -> Result<Value> {
    let obj = args
        .as_object_mut()
        .context("tool arguments must be a JSON object")?;
    match name {
        IMPORT_ASSET => {
            let raw = obj
                .get("path")
                .and_then(|v| v.as_str())
                .context("import_asset requires path")?
                .to_owned();
            let full = resolve_workspace_rel(root, &raw, &[".glb", ".obj"], true)?;
            obj.insert("path".to_owned(), serde_json::json!(full));
        }
        SET_ENVIRONMENT => {
            if let Some(raw) = obj.get("path").and_then(|v| v.as_str()).map(str::to_owned) {
                let full = resolve_workspace_rel(root, &raw, &[".hdr", ".exr"], true)?;
                obj.insert("path".to_owned(), serde_json::json!(full));
            }
        }
        SET_TEXTURE_MAP => {
            if let Some(raw) = obj.get("path").and_then(|v| v.as_str()).map(str::to_owned) {
                let full = resolve_workspace_rel(
                    root,
                    &raw,
                    &[".png", ".jpg", ".jpeg", ".webp"],
                    true,
                )?;
                obj.insert("path".to_owned(), serde_json::json!(full));
            }
        }
        EXPORT_UV_TEMPLATE => {
            let raw = obj
                .get("path")
                .and_then(|v| v.as_str())
                .context("export_uv_template requires path")?
                .to_owned();
            let full = resolve_workspace_rel(root, &raw, &[".png"], false)?;
            obj.insert("path".to_owned(), serde_json::json!(full));
        }
        _ => {}
    }
    Ok(args)
}

fn asset_library_args(root: &std::path::Path, mut args: Value) -> Result<Value> {
    let lib_dir = root.join(".studio3d-assets");
    let lib_str = lib_dir
        .to_str()
        .context("workspace path is not Unicode")?
        .to_owned();
    let obj = args
        .as_object_mut()
        .context("asset_library arguments must be a JSON object")?;
    obj.insert("library_dir".to_owned(), serde_json::json!(lib_str));
    if let Some(ep) = obj
        .get("export_path")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
    {
        let overwrite = obj
            .get("overwrite")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let ext = if ep.to_ascii_lowercase().ends_with(".glb") {
            ".glb"
        } else {
            ".obj"
        };
        let full = validate_workspace_filename(root, &ep, ext, overwrite, false)?;
        if ext == ".obj" {
            let mtl_ep = format!("{}.mtl", &ep[..ep.len() - 4]);
            validate_workspace_filename(root, &mtl_ep, ".mtl", overwrite, false)?;
        }
        let full_str = full
            .to_str()
            .context("workspace path is not Unicode")?
            .to_owned();
        obj.insert("export_path".to_owned(), serde_json::json!(full_str));
    }
    Ok(args)
}

impl Request {
    /// Transfer ownership before starting background I/O. The deadline can only revoke
    /// an unclaimed request. Complete via respond() on the returned, single-use channel.
    pub fn claim_project(&self) -> Option<(String, String, Value, Self)> {
        let mut slot = self.0.lock().unwrap();
        let call = slot.as_ref()?;
        if !matches!(call.name.as_str(), SAVE_PROJECT | OPEN_PROJECT) || call.reply.is_closed() {
            return None;
        }
        let call = slot.take()?;
        Some((
            call.task.clone(),
            call.name.clone(),
            call.args.clone(),
            Self(Arc::new(Mutex::new(Some(call)))),
        ))
    }

    pub fn pending(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|c| !c.reply.is_closed())
    }
}

async fn dispatch(task: String, direct: bool, name: String, args: Value) -> Result<Reply> {
    let tx = DESKTOP
        .lock()
        .unwrap()
        .clone()
        .context("3D desktop is not connected")?;
    let (reply, mut response) = oneshot::channel();
    let request = Request(Arc::new(Mutex::new(Some(Call {
        task,
        direct,
        name,
        args,
        reply,
    }))));
    tx.try_send(request.clone())
        .map_err(|_| anyhow::anyhow!("3D desktop busy or disconnected"))?;
    let result = match tokio::time::timeout(Duration::from_secs(10), &mut response).await {
        Ok(result) => result,
        Err(_) => {
            // Revoke an unclaimed request. Once claimed, await the real result rather
            // than reporting a timeout for an edit which has already committed.
            if request.0.lock().unwrap().take().is_some() {
                bail!("3D desktop did not accept request in time");
            }
            response.await
        }
    };
    result.context("3D desktop disconnected during edit")?
}

pub(super) fn package() -> Result<Option<Package>> {
    if !ENABLED.load(Ordering::Acquire) {
        return Ok(None);
    }
    let handler: ToolHandler = Arc::new(|workspace, name, args| {
        Box::pin(async move {
            let task = TASK
                .try_with(Clone::clone)
                .context("studio3d requires an active desktop task")?;
            let direct = DIRECT.try_with(|v| *v).unwrap_or(false);
            let args = if matches!(name.as_str(), SAVE_PROJECT | OPEN_PROJECT) {
                project_args(workspace.root(), &name, args)?
            } else if name == RENDER_OFFLINE {
                offline_render_args(workspace.root(), args)?
            } else if name == ASSET_LIBRARY {
                asset_library_args(workspace.root(), args)?
            } else if name == RENDER_SEQUENCE {
                sequence_args(workspace.root(), args)?
            } else if matches!(
                name.as_str(),
                IMPORT_ASSET | SET_ENVIRONMENT | SET_TEXTURE_MAP | EXPORT_UV_TEMPLATE
            ) {
                bridge_path_args(workspace.root(), &name, args)?
            } else if name == "studio3d__edit" {
                edit_args(workspace.root(), args)?
            } else {
                args
            };
            if needs_visual_context(name.as_str()) {
                let (root, visual) = VISUAL
                    .try_with(Clone::clone)
                    .context("missing visual context")?;
                anyhow::ensure!(
                    visual.task_id() == task,
                    "3D capture belongs to another task"
                );
                let permit = CAPTURE_SLOT.try_acquire().context("3D capture busy")?;
                let source = match name.as_str() {
                    RENDER_OFFLINE => "studio3d.render_offline",
                    RENDER_SEQUENCE => "studio3d.render_sequence",
                    _ => "studio3d.capture_viewport",
                };
                let Reply::Capture(render) = dispatch(task, direct, name, args).await? else {
                    bail!("missing 3D render job");
                };
                struct CancelOnDrop(Arc<AtomicBool>);
                impl Drop for CancelOnDrop {
                    fn drop(&mut self) {
                        self.0.store(true, Ordering::Release);
                    }
                }
                let cancel = Arc::new(AtomicBool::new(false));
                let _cancel_guard = CancelOnDrop(cancel.clone());
                let worker_cancel = cancel.clone();
                return tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    let (mut out, bytes) = render(worker_cancel)?;
                    let meta = serde_json::json!({"source":source,
                        "scene_revision":out["revision"], "views":out["views"]});
                    let artifact = visual_artifacts::save(&root, &visual, meta, &bytes)?;
                    if direct
                        && let Some(rel) = artifact["workspace_relative_path"].as_str()
                    {
                        out["saved_path"] = serde_json::json!(
                            crate::tools::file_edit::display_path(&root.join(rel))
                        );
                    }
                    out["artifact_id"] = artifact["artifact_id"].clone();
                    out["visual_artifact"] = artifact;
                    Ok(out)
                })
                .await?;
            }
            let Reply::Data(value) = dispatch(task, direct, name, args).await? else {
                bail!("unexpected 3D render job");
            };
            Ok(value)
        })
    });
    let definitions: Vec<Value> = serde_json::from_str(include_str!("tools.json"))?;
    let mut native = NativeContributions::default();
    for definition in definitions {
        let name = definition["name"]
            .as_str()
            .context("missing 3D tool name")?
            .to_owned();
        let permission = match name.as_str() {
            "studio3d__get_scene"
            | CAPTURE
            | "studio3d__measure"
            | "studio3d__diagnose"
            | "studio3d__lint_scene"
            | SIMULATE_PHYSICS => ToolPermission::ReadOnly,
            "studio3d__edit"
            | SAVE_PROJECT
            | OPEN_PROJECT
            | RENDER_OFFLINE
            | ASSET_LIBRARY
            | RENDER_SEQUENCE
            | IMPORT_ASSET
            | SET_ENVIRONMENT
            | SET_TEXTURE_MAP
            | EXPORT_UV_TEMPLATE => ToolPermission::WorkspaceWrite,
            _ => bail!("unsupported 3D tool {name}"),
        };
        native.tools.insert(
            name,
            NativeTool {
                definition,
                handler: handler.clone(),
                permission,
            },
        );
    }
    let root = crate::resources::root().join("src/server/builtin_plugins/studio3d");
    Ok(Some(skill_packages::load_builtin(&root, Arc::new(native))?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::builtin_plugins::scoped_plugin;
    use serde_json::json;

    #[test]
    fn studio3d_native_tools_project_scope_and_no_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let check = |path: &str| {
            project_args(
                dir.path(),
                SAVE_PROJECT,
                json!({"path":path,"expected_revision":1}),
            )
        };
        for path in [
            "../a.q3d",
            r"..\a.q3d",
            r"C:\x.q3d",
            r"\\?\C:\x.q3d",
            "file:///x.q3d",
            "/tmp/test.q3d",
            "aux.q3d",
            "x.q3d:ads",
            "a.obj",
        ] {
            assert!(check(path).is_err(), "{path}");
        }
        assert!(check("工位.q3d").is_ok());
        std::fs::write(dir.path().join("工位.q3d"), b"saved").unwrap();
        assert!(check("工位.q3d").is_err());
        assert!(
            project_args(
                dir.path(),
                OPEN_PROJECT,
                json!({"path":"工位.q3d","expected_revision":2})
            )
            .is_ok()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn studio3d_native_tools_route_once_and_revoke_cancelled_or_expired_requests() {
        enable();
        let package = package().unwrap().unwrap();
        let tools = &package.native.as_ref().unwrap().tools;
        assert!(matches!(
            tools["studio3d__get_scene"].permission,
            ToolPermission::ReadOnly
        ));
        let writer = &tools["studio3d__edit"];
        assert!(matches!(writer.permission, ToolPermission::WorkspaceWrite));
        let tmp = tempfile::tempdir().unwrap();
        let workspace = Arc::new(crate::tools::Workspace::new(tmp.path()).unwrap());
        let args = json!({"expected_revision":1,"commands":[{"op":"duplicate"}]});
        let run = || {
            let call = (writer.handler)(workspace.clone(), "studio3d__edit".into(), args.clone());
            tokio::spawn(scoped_plugin("desktop-task".into(), false, call))
        };
        let mut rx = listen();
        let reply = run();
        let request = rx.recv().await.unwrap();
        request.clone().respond(|task, name, value| {
            assert_eq!(task, "desktop-task");
            assert_eq!(name, "studio3d__edit");
            assert_eq!(value, args);
            Ok(Reply::Data(json!({"revision":2})))
        });
        request.respond(|_, _, _| panic!("duplicate delivery"));
        assert_eq!(reply.await.unwrap().unwrap()["revision"], 2);

        for tool in [SAVE_PROJECT, OPEN_PROJECT] {
            assert!(matches!(
                tools[tool].permission,
                ToolPermission::WorkspaceWrite
            ));
            let options = json!({"path":"work.q3d","expected_revision":2});
            if tool == OPEN_PROJECT {
                std::fs::write(tmp.path().join("work.q3d"), b"test").unwrap();
            }
            let call = (tools[tool].handler)(workspace.clone(), tool.into(), options);
            let result = tokio::spawn(scoped_plugin("desktop-task".into(), false, call));
            let req = rx.recv().await.unwrap();
            let (_, op, opts, channel) = req.claim_project().unwrap();
            assert_eq!(op, tool);
            assert!(std::path::Path::new(opts["path"].as_str().unwrap()).ends_with("work.q3d"));
            assert!(req.claim_project().is_none());
            assert!(channel.pending());
            channel.respond(|_, _, _| Ok(Reply::Data(json!({"ok":true}))));
            assert_eq!(result.await.unwrap().unwrap()["ok"], true);
        }
        for tool in [CAPTURE, "studio3d__measure"] {
            assert!(matches!(tools[tool].permission, ToolPermission::ReadOnly));
        }
        let capture = (tools[CAPTURE].handler)(workspace.clone(), CAPTURE.into(), json!({}));
        let visual = VisualContext {
            identity: json!({"task_id":"desktop-task", "request_id":1}),
            ..Default::default()
        };
        let scoped = VISUAL.scope((tmp.path().to_owned(), visual), capture);
        let job = tokio::spawn(scoped_plugin("desktop-task".into(), false, scoped));
        let request = rx.recv().await.unwrap();
        request.respond(|_, name, _| {
            assert_eq!(name, CAPTURE);
            Ok(Reply::Capture(Box::new(|_cancel| {
                let mut bytes = std::io::Cursor::new(Vec::new());
                image::RgbaImage::new(8, 4).write_to(&mut bytes, image::ImageFormat::Png)?;
                Ok((
                    json!({"revision":9,"views":["current"]}),
                    bytes.into_inner(),
                ))
            })))
        });
        let output = job.await.unwrap().unwrap();
        assert!(output["artifact_id"].is_string());
        assert_eq!(output["visual_artifact"]["task_id"], "desktop-task");
        assert_eq!(output["visual_artifact"]["scene_revision"], 9);
        assert_eq!(output["visual_artifact"]["width"], 8);
        assert_eq!(output["visual_artifact"]["height"], 4);

        let cancelled = run();
        let request = rx.recv().await.unwrap();
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());
        request.respond(|_, _, _| panic!("cancelled command executed"));

        let expired = run();
        let request = rx.recv().await.unwrap();
        tokio::time::advance(Duration::from_secs(11)).await;
        assert!(
            expired
                .await
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("in time")
        );
        request.respond(|_, _, _| panic!("expired command executed"));

        // Direct MCP scope marks Request::is_direct() == true and saves capture with saved_path
        let direct_call = (tools[CAPTURE].handler)(workspace.clone(), CAPTURE.into(), json!({}));
        let direct_job = tokio::spawn(scope_direct(tmp.path().to_owned(), direct_call));
        let direct_req = rx.recv().await.unwrap();
        assert!(direct_req.is_direct());
        direct_req.respond(|_, name, _| {
            assert_eq!(name, CAPTURE);
            Ok(Reply::Capture(Box::new(|_cancel| {
                let mut bytes = std::io::Cursor::new(Vec::new());
                image::RgbaImage::new(4, 4).write_to(&mut bytes, image::ImageFormat::Png)?;
                Ok((json!({"revision":10,"views":["current"]}), bytes.into_inner()))
            })))
        });
        let direct_out = direct_job.await.unwrap().unwrap();
        assert!(direct_out["saved_path"].as_str().is_some_and(|p| p.ends_with(".png")));

        // Aborting an in-flight offline render immediately trips the cooperative cancellation flag
        let observed_cancel = Arc::new(AtomicBool::new(false));
        let observed_clone = observed_cancel.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let offline_call = (tools[RENDER_OFFLINE].handler)(workspace.clone(), RENDER_OFFLINE.into(), json!({}));
        let offline_job = tokio::spawn(scope_direct(tmp.path().to_owned(), offline_call));
        let offline_req = rx.recv().await.unwrap();
        offline_req.respond(move |_, name, _| {
            assert_eq!(name, RENDER_OFFLINE);
            Ok(Reply::Capture(Box::new(move |cancel| {
                let _ = started_tx.send(());
                for _ in 0..200 {
                    if cancel.load(Ordering::Acquire) {
                        observed_clone.store(true, Ordering::Release);
                        bail!("cancelled");
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                bail!("did not cancel in time")
            })))
        });
        started_rx.await.unwrap();
        offline_job.abort();
        let _ = offline_job.await;
        for _ in 0..50 {
            if observed_cancel.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(observed_cancel.load(Ordering::Acquire), "aborting in-flight render must trip cancel flag");
    }

    #[test]
    fn studio3d_edit_image_texture_enforces_workspace_scope_cross_platform() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("textures");
        std::fs::create_dir_all(&sub).unwrap();
        let png = sub.join("poster.png");
        image::RgbaImage::new(4, 4).save(&png).unwrap();

        for bad in [
            "../escape.png",
            r"..\escape.png",
            r"C:\poster.png",
            r"\\?\C:\poster.png",
            "/etc/passwd.png",
            "textures/poster.txt",
            "missing.png",
        ] {
            let res = edit_args(
                dir.path(),
                json!({"expected_revision": 1, "commands": [{"op": "set_image_texture", "path": bad}]}),
            );
            assert!(res.is_err(), "should reject unsafe/invalid path: {bad}");
        }

        // Accepts both forward slash and Windows backslash relative workspace paths
        for good in ["textures/poster.png", r"textures\poster.png"] {
            let out = edit_args(
                dir.path(),
                json!({"expected_revision": 1, "commands": [{"op": "set_image_texture", "path": good}]}),
            )
            .unwrap();
            let resolved = out["commands"][0]["path"].as_str().unwrap();
            assert!(resolved.ends_with("poster.png"), "{resolved}");
            assert!(!resolved.starts_with(r"\\?\"), "must strip Windows verbatim prefix: {resolved}");
        }
    }

    #[test]
    fn studio3d_visual_context_covers_capture_offline_and_sequence() {
        assert!(needs_visual_context(CAPTURE));
        assert!(needs_visual_context(RENDER_OFFLINE));
        assert!(needs_visual_context(RENDER_SEQUENCE));
        assert!(!needs_visual_context("studio3d__edit"));
        assert!(!needs_visual_context("studio3d__get_scene"));
        assert!(!needs_visual_context(ASSET_LIBRARY));
    }

    #[test]
    fn p0_12_asset_library_obj_export_protects_existing_sibling_mtl() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("desk.mtl"), "existing mtl").unwrap();
        let blocked = asset_library_args(
            dir.path(),
            json!({"action": "check_export", "export_path": "desk.obj", "overwrite": false}),
        );
        assert!(blocked.is_err(), "existing sibling desk.mtl must block overwrite=false");

        let allowed = asset_library_args(
            dir.path(),
            json!({"action": "check_export", "export_path": "desk.obj", "overwrite": true}),
        );
        assert!(allowed.is_ok(), "overwrite=true should permit replacing desk.obj & desk.mtl");
    }

    #[test]
    fn studio3d_tools_schema_exposes_select_semantic_and_lint_scene() {
        let defs: Vec<Value> = serde_json::from_str(include_str!("tools.json")).unwrap();
        let edit_def = defs
            .iter()
            .find(|d| d["name"] == "studio3d__edit")
            .expect("studio3d__edit definition");
        let ops = edit_def["inputSchema"]["properties"]["commands"]["items"]["properties"]["op"]
            ["enum"]
            .as_array()
            .unwrap();
        assert!(ops.iter().any(|v| v == "select_semantic"));
        let selectors = edit_def["inputSchema"]["properties"]["commands"]["items"]["properties"]
            ["selector"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(selectors.len(), 13);
        let lint_def = defs
            .iter()
            .find(|d| d["name"] == "studio3d__lint_scene")
            .expect("studio3d__lint_scene definition");
        assert!(lint_def["inputSchema"]["properties"]["contact_tolerance"].is_object());
        let manifest: Value = serde_json::from_str(include_str!("plugin.json")).unwrap();
        let tools = manifest["tools"].as_array().unwrap();
        assert!(tools.iter().any(|v| v == "studio3d__lint_scene"));
    }
}

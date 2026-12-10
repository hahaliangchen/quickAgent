use anyhow::{Context, Result, bail, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use std::{
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

const SQLITE: &[&str] = &["db", "sqlite", "sqlite3"];
const XLSX: &[&str] = &["xlsx"];
fn extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .is_some_and(|ext| allowed.iter().any(|x| ext.eq_ignore_ascii_case(x)))
}

#[derive(Clone, Debug, Default)]
pub struct SqliteAccessPolicy {
    /// Specific SQLite file paths allowed read-only even outside the workspace
    /// (for example, QuickAgent's own `codex_state.db`). Writes are always denied.
    pub readonly_files: Vec<PathBuf>,
    /// Additional directory roots outside the workspace explicitly approved by the user.
    pub extra_roots: Vec<PathBuf>,
    /// Full-access mode: allow opening outside-workspace SQLite files (still validated for
    /// extension, regular file, single hard link, and non-symlink sidecars).
    pub allow_outside_workspace: bool,
}

impl SqliteAccessPolicy {
    pub fn normalized(mut self) -> Self {
        self.readonly_files = self
            .readonly_files
            .into_iter()
            .map(canonical_or_clean)
            .collect();
        self.extra_roots = self
            .extra_roots
            .into_iter()
            .filter_map(|p| std::fs::canonicalize(&p).ok().or(Some(p)))
            .map(canonical_or_clean)
            .collect();
        self
    }
}

fn strip_verbatim_str(raw: &str) -> &str {
    raw.strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .unwrap_or(raw)
}

fn canonical_or_clean(path: PathBuf) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(&path) {
        return canon;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canon_parent) = std::fs::canonicalize(parent)
    {
        return canon_parent.join(name);
    }
    path
}

fn normalize_path_key(raw: &str, windows_mode: bool) -> String {
    let mut cleaned = strip_verbatim_str(raw.trim()).replace('\\', "/");
    while cleaned.len() > 1 && cleaned.ends_with('/') {
        if windows_mode && cleaned.len() == 3 && cleaned.as_bytes()[1] == b':' {
            break;
        }
        cleaned.pop();
    }
    if windows_mode {
        cleaned.to_ascii_lowercase()
    } else {
        cleaned
    }
}

fn path_matches_file(candidate: &str, allowed: &Path, windows_mode: bool) -> bool {
    let a = normalize_path_key(candidate, windows_mode);
    let b = normalize_path_key(&allowed.to_string_lossy(), windows_mode);
    !a.is_empty() && a == b
}

fn path_within_dir(candidate: &str, root: &Path, windows_mode: bool) -> bool {
    let a = normalize_path_key(candidate, windows_mode);
    let b = normalize_path_key(&root.to_string_lossy(), windows_mode);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    if b.ends_with('/') {
        a.starts_with(&b)
    } else {
        a.strip_prefix(&b)
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

pub struct Workspace {
    pub root: PathBuf,
    dir: Dir,
    policy: SqliteAccessPolicy,
}
pub struct SqliteFile {
    dir: Dir,
    pub path: PathBuf,
}
impl SqliteFile {
    pub fn validate(&self, name: &str, may_create: bool) -> Result<()> {
        for (file, optional) in [
            (name.to_owned(), may_create),
            (format!("{name}-journal"), true),
            (format!("{name}-wal"), true),
            (format!("{name}-shm"), true),
        ] {
            match self.dir.symlink_metadata(&file) {
                Ok(meta) => {
                    ensure!(
                        meta.is_file(),
                        "SQLite database and sidecars must be regular files, not symlinks"
                    );
                    single_link(&meta)?;
                }
                Err(err) if optional && err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err).context("open SQLite workspace file"),
            }
        }
        Ok(())
    }
}
#[cfg(unix)]
fn single_link(meta: &cap_std::fs::Metadata) -> Result<()> {
    use cap_std::fs::MetadataExt;
    ensure!(
        meta.nlink() == 1,
        "hard-linked workspace files are not supported"
    );
    Ok(())
}
#[cfg(not(unix))]
fn single_link(_: &cap_std::fs::Metadata) -> Result<()> {
    Ok(())
}

impl Workspace {
    pub fn open(root: &str) -> Result<Self> {
        Self::open_with_policy(root, SqliteAccessPolicy::default())
    }
    pub fn open_with_policy(root: &str, policy: SqliteAccessPolicy) -> Result<Self> {
        ensure!(
            Path::new(root).is_absolute(),
            "workspace_root must be absolute"
        );
        let root = std::fs::canonicalize(root).context("workspace_root is unavailable")?;
        let dir = Dir::open_ambient_dir(&root, ambient_authority())?;
        Ok(Self {
            root,
            dir,
            policy: policy.normalized(),
        })
    }
    fn canonical_sqlite_candidate(&self, input: &str) -> Option<PathBuf> {
        if input.is_empty() || input.contains('\0') {
            return None;
        }
        #[cfg(not(windows))]
        if input.contains(['\\', ':']) {
            return None;
        }
        let cleaned = strip_verbatim_str(input.trim());
        let raw_path = Path::new(cleaned);
        let candidate = if raw_path.is_absolute() {
            raw_path.to_path_buf()
        } else {
            self.root.join(raw_path)
        };
        Some(canonical_or_clean(candidate))
    }
    pub fn is_readonly_sqlite(&self, input: &str) -> bool {
        if self.policy.readonly_files.is_empty() {
            return false;
        }
        let Some(candidate) = self.canonical_sqlite_candidate(input) else {
            return false;
        };
        let candidate_str = candidate.to_string_lossy();
        let windows_mode = cfg!(windows);
        self.policy
            .readonly_files
            .iter()
            .any(|allowed| path_matches_file(&candidate_str, allowed, windows_mode))
    }
    fn resolve_external_sqlite(&self, input: &str, write: bool) -> Result<SqliteFile> {
        ensure!(
            !input.is_empty() && !input.contains('\0'),
            "invalid SQLite path"
        );
        #[cfg(not(windows))]
        ensure!(!input.contains(['\\', ':']), "invalid SQLite path");
        let cleaned = strip_verbatim_str(input.trim());
        #[cfg(windows)]
        let cleaned_path = PathBuf::from(cleaned.replace('/', "\\"));
        #[cfg(not(windows))]
        let cleaned_path = PathBuf::from(cleaned);
        ensure!(cleaned_path.is_absolute(), "path is outside workspace");
        ensure!(
            !cleaned_path
                .components()
                .any(|c| matches!(c, Component::ParentDir)),
            "SQLite path must not contain parent traversal"
        );
        ensure!(
            extension(&cleaned_path, SQLITE),
            "unexpected workspace file extension"
        );
        let parent = cleaned_path
            .parent()
            .context("SQLite database parent directory missing")?;
        let file_name = cleaned_path
            .file_name()
            .and_then(|n| n.to_str())
            .context("SQLite database file name must be UTF-8")?;
        let canon_parent =
            std::fs::canonicalize(parent).context("SQLite parent directory is unavailable")?;
        let dir = Dir::open_ambient_dir(&canon_parent, ambient_authority())
            .context("open SQLite parent directory")?;
        let file = SqliteFile {
            dir,
            path: canon_parent.join(file_name),
        };
        ensure!(
            std::fs::canonicalize(file.path.parent().context("no database parent")?)?
                == file.path.parent().unwrap(),
            "SQLite parent changed"
        );
        file.validate(file_name, write)?;
        Ok(file)
    }
    fn resolve(&self, input: &str, allowed: &[&str]) -> Result<(Dir, String, PathBuf)> {
        ensure!(!input.is_empty() && !input.contains('\0'), "invalid workspace path");
        #[cfg(not(windows))]
        ensure!(!input.contains(['\\', ':']), "invalid workspace path");
        #[cfg(windows)]
        let cleaned_input = input
            .strip_prefix(r"\\?\")
            .or_else(|| input.strip_prefix("//?/"))
            .unwrap_or(input)
            .replace('\\', "/");
        #[cfg(not(windows))]
        let cleaned_input = input.to_owned();
        let p = Path::new(&cleaned_input);
        let p_owned: PathBuf;
        let p = if p.is_absolute() {
            if let Ok(rel) = p.strip_prefix(&self.root) {
                rel
            } else {
                let root_str = self.root.to_string_lossy();
                let clean_root = root_str
                    .strip_prefix(r"\\?\")
                    .or_else(|| root_str.strip_prefix("//?/"))
                    .unwrap_or(&root_str)
                    .replace('\\', "/");
                #[cfg(windows)]
                let stripped = cleaned_input
                    .to_ascii_lowercase()
                    .strip_prefix(&clean_root.to_ascii_lowercase())
                    .map(|_| cleaned_input[clean_root.len()..].trim_start_matches('/'));
                #[cfg(not(windows))]
                let stripped = cleaned_input
                    .strip_prefix(&clean_root)
                    .map(|rest| rest.trim_start_matches('/'));
                let rel = stripped.context("path is outside workspace")?;
                p_owned = PathBuf::from(rel);
                p_owned.as_path()
            }
        } else {
            #[cfg(windows)]
            ensure!(!cleaned_input.contains(':'), "invalid workspace path");
            p
        };
        ensure!(extension(p, allowed), "unexpected workspace file extension");
        let mut parts = p.components().peekable();
        let mut dir = self.dir.try_clone()?;
        let mut canonical = self.root.clone();
        while let Some(part) = parts.next() {
            match part {
                Component::Normal(name) if parts.peek().is_some() => {
                    dir = dir
                        .open_dir_nofollow(name)
                        .context("workspace directory missing or symlink")?;
                    canonical.push(name);
                }
                Component::Normal(name) => {
                    canonical.push(name);
                    return Ok((
                        dir,
                        name.to_str()
                            .context("workspace path must be UTF-8")?
                            .into(),
                        canonical,
                    ));
                }
                _ => bail!("path must stay within workspace"),
            }
        }
        bail!("missing workspace file name")
    }
    pub fn sqlite(&self, path: &str, write: bool) -> Result<SqliteFile> {
        if self.is_readonly_sqlite(path) {
            ensure!(
                !write,
                "host state SQLite database is read-only"
            );
            return self.resolve_external_sqlite(path, false);
        }
        match self.resolve(path, SQLITE) {
            Ok((dir, name, path)) => {
                // SQLite opens companion files itself. Reject symlinks and hard links for all of them.
                // SQLite's Unix VFS also uses O_NOFOLLOW when opening ordinary database files.
                let file = SqliteFile { dir, path };
                ensure!(
                    std::fs::canonicalize(file.path.parent().context("no database parent")?)?
                        == file.path.parent().unwrap(),
                    "SQLite parent changed"
                );
                file.validate(&name, write)?;
                Ok(file)
            }
            Err(ws_err) => {
                let candidate = self.canonical_sqlite_candidate(path);
                let windows_mode = cfg!(windows);
                let in_extra_root = candidate.as_ref().is_some_and(|cand| {
                    let s = cand.to_string_lossy();
                    self.policy
                        .extra_roots
                        .iter()
                        .any(|root| path_within_dir(&s, root, windows_mode))
                });
                if self.policy.allow_outside_workspace || in_extra_root {
                    self.resolve_external_sqlite(path, write)
                } else {
                    Err(ws_err)
                }
            }
        }
    }
    pub fn discover(&self) -> Result<Vec<String>> {
        let mut files = Vec::new();
        for entry in self.dir.entries()?.take(10_000) {
            let entry = entry?;
            if let Some(name) = entry
                .file_name()
                .to_str()
                .filter(|name| !name.starts_with('.') && extension(Path::new(name), SQLITE))
                && entry.file_type()?.is_file()
                && self.sqlite(name, false).is_ok()
            {
                files.push(name.to_owned());
            }
        }
        files.sort_unstable();
        Ok(files)
    }
    pub fn read_xlsx(&self, path: &str) -> Result<Vec<u8>> {
        let (dir, name, _) = self.resolve(path, XLSX)?;
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        ensure!(
            dir.symlink_metadata(&name)?.is_file(),
            "expected a regular workbook file"
        );
        let file = dir.open_with(name, &options)?;
        let meta = file.metadata()?;
        ensure!(meta.is_file(), "expected a regular workbook file");
        single_link(&meta)?;
        let mut bytes = Vec::new();
        file.take(excel_editor_engine::codec::MAX_FILE as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    pub fn write_xlsx(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<()> {
        let (dir, name, _) = self.resolve(path, XLSX)?;
        if let Ok(meta) = dir.symlink_metadata(&name) {
            ensure!(
                overwrite && meta.is_file(),
                "target exists or is not a regular workbook"
            );
            single_link(&meta)?;
        }
        let tmp = format!(".db-export-{}.tmp", uuid::Uuid::new_v4());
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        let mut file = dir.open_with(&tmp, &options)?;
        let result = (|| -> Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            if overwrite {
                dir.rename(&tmp, &dir, &name)?;
            } else {
                dir.hard_link(&tmp, &dir, &name)?;
            }
            Ok(())
        })();
        let _ = dir.remove_file(&tmp);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_verbatim_and_case_path_matching() {
        let allowed = PathBuf::from(r"\\?\C:\Users\Alice\AppData\Roaming\com.grow.agent\codex_state.db");
        assert!(path_matches_file(
            r"c:/users/alice/appdata/roaming/com.grow.agent/codex_state.db",
            &allowed,
            true
        ));
        assert!(path_within_dir(
            r"\\?\D:\Data\nested\metrics.sqlite3",
            Path::new(r"d:/data/"),
            true
        ));
        assert!(!path_within_dir(
            r"D:\DataBackup\metrics.sqlite3",
            Path::new(r"D:\Data"),
            true
        ));
    }

    #[test]
    fn sqlite_policy_allows_readonly_self_db_and_full_access_outside() {
        let ws = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let self_db = outside.path().join("codex_state.db");
        let other_db = outside.path().join("other.sqlite");
        std::fs::write(&self_db, b"SQLite format 3\0").unwrap();
        std::fs::write(&other_db, b"SQLite format 3\0").unwrap();

        // Default policy blocks outside paths.
        let default_ws = Workspace::open(ws.path().to_str().unwrap()).unwrap();
        assert!(default_ws.sqlite(self_db.to_str().unwrap(), false).is_err());

        // Policy with readonly_files allows reading self_db, rejects writes, still blocks other_db.
        let self_ws = Workspace::open_with_policy(
            ws.path().to_str().unwrap(),
            SqliteAccessPolicy {
                readonly_files: vec![self_db.clone()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(self_ws.is_readonly_sqlite(self_db.to_str().unwrap()));
        assert!(self_ws.sqlite(self_db.to_str().unwrap(), false).is_ok());
        assert!(self_ws.sqlite(self_db.to_str().unwrap(), true).is_err());
        assert!(self_ws.sqlite(other_db.to_str().unwrap(), false).is_err());

        // FullAccess allows other_db while still enforcing read-only on self_db.
        let full_ws = Workspace::open_with_policy(
            ws.path().to_str().unwrap(),
            SqliteAccessPolicy {
                readonly_files: vec![self_db.clone()],
                allow_outside_workspace: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(full_ws.sqlite(other_db.to_str().unwrap(), false).is_ok());
        assert!(full_ws.sqlite(other_db.to_str().unwrap(), true).is_ok());
        assert!(full_ws.sqlite(self_db.to_str().unwrap(), false).is_ok());
        assert!(full_ws.sqlite(self_db.to_str().unwrap(), true).is_err());
    }
}

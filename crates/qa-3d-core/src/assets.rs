//! Batch 5.2: Portable local 3D asset library with metadata, license, thumbnails,
//! missing-resource checks, dependency cycle detection, and shared-vs-copy instancing.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetLink {
    pub asset_id: String,
    #[serde(default = "default_shared")]
    pub shared: bool,
    /// Stable per-node identity inside the source asset (`None` on the instance root container,
    /// `Some(src_node_id)` on instantiated asset nodes) for 1-to-1 remap across shared reloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_node_id: Option<u64>,
}

fn default_shared() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetEntry {
    pub id: String,
    pub name: String,
    #[serde(default = "default_category")]
    pub category: String,
    /// Relative `.q3d` filename inside the asset library directory.
    pub file: String,
    #[serde(default = "default_license")]
    pub license: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub node_count: usize,
    #[serde(default)]
    pub triangle_count: usize,
    #[serde(default)]
    pub created_at: String,
}

fn default_category() -> String {
    "general".into()
}
fn default_license() -> String {
    "CC0-1.0".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetLibrary {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<AssetEntry>,
}

fn default_version() -> u32 {
    1
}

impl Default for AssetLibrary {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetDiagnostics {
    pub healthy: bool,
    pub missing_files: Vec<String>,
    pub missing_thumbnails: Vec<String>,
    pub missing_dependencies: Vec<(String, String)>,
    pub cycles: Vec<Vec<String>>,
}

pub fn validate_asset_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')),
        "资产 ID 仅支持 1..=64 位 ASCII 字母、数字、下划线或连字符：{id}"
    );
    let upper = id.to_ascii_uppercase();
    ensure!(
        !matches!(
            upper.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "LPT1" | "LPT2"
        ),
        "资产 ID 不能使用保留设备名：{id}"
    );
    Ok(())
}

impl AssetLibrary {
    pub const INDEX_FILE: &'static str = "library.json";

    pub fn load(dir: &Path) -> Result<Self> {
        let index = dir.join(Self::INDEX_FILE);
        if !index.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(&index)
            .with_context(|| format!("读取资产库索引失败：{}", index.display()))?;
        let lib: Self = serde_json::from_str(&raw).context("解析资产库索引 JSON 失败")?;
        Ok(lib)
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

        std::fs::create_dir_all(dir)
            .with_context(|| format!("创建资产库目录失败：{}", dir.display()))?;
        let index = dir.join(Self::INDEX_FILE);
        let json = serde_json::to_string_pretty(self)?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{}.tmp-{}-{seq}",
            Self::INDEX_FILE,
            std::process::id()
        ));
        let write_res = (|| -> Result<()> {
            let mut file = std::fs::File::create(&tmp)
                .with_context(|| format!("创建临时资产库索引失败：{}", tmp.display()))?;
            file.write_all(json.as_bytes())
                .with_context(|| format!("写入临时资产库索引失败：{}", tmp.display()))?;
            file.sync_all()
                .with_context(|| format!("同步资产库索引落盘失败：{}", tmp.display()))?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(first_err) = std::fs::rename(&tmp, &index) {
            #[cfg(windows)]
            {
                if index.exists() {
                    let bak = dir.join(format!(
                        ".{}.bak-{}-{seq}",
                        Self::INDEX_FILE,
                        std::process::id()
                    ));
                    if std::fs::rename(&index, &bak).is_ok() {
                        match std::fs::rename(&tmp, &index) {
                            Ok(()) => {
                                let _ = std::fs::remove_file(&bak);
                                return Ok(());
                            }
                            Err(swap_err) => {
                                let _ = std::fs::rename(&bak, &index);
                                let _ = std::fs::remove_file(&tmp);
                                return Err(swap_err).with_context(|| {
                                    format!("原子替换资产库索引失败：{}", index.display())
                                });
                            }
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(&tmp);
            return Err(first_err)
                .with_context(|| format!("原子写入资产库索引失败：{}", index.display()));
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&AssetEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Insert or update an entry while rejecting self-cycles or dependency cycles across the library.
    pub fn upsert(&mut self, entry: AssetEntry) -> Result<()> {
        validate_asset_id(&entry.id)?;
        ensure!(
            !entry.name.trim().is_empty(),
            "资产名称不能为空"
        );
        for dep in &entry.dependencies {
            validate_asset_id(dep)?;
            ensure!(dep != &entry.id, "检测到资产循环引用：{} 依赖自身", entry.id);
        }
        let mut draft = self.clone();
        if let Some(slot) = draft.entries.iter_mut().find(|e| e.id == entry.id) {
            *slot = entry;
        } else {
            draft.entries.push(entry);
        }
        let cycles = draft.find_dependency_cycles();
        if !cycles.is_empty() {
            bail!("检测到资产依赖循环引用：{:?}", cycles[0]);
        }
        *self = draft;
        Ok(())
    }

    pub fn find_dependency_cycles(&self) -> Vec<Vec<String>> {
        let map: HashMap<&str, &[String]> = self
            .entries
            .iter()
            .map(|e| (e.id.as_str(), e.dependencies.as_slice()))
            .collect();
        let mut state: HashMap<&str, u8> = HashMap::new();
        let mut cycles = Vec::new();

        fn dfs<'a>(
            u: &'a str,
            map: &HashMap<&'a str, &'a [String]>,
            state: &mut HashMap<&'a str, u8>,
            stack: &mut Vec<&'a str>,
            cycles: &mut Vec<Vec<String>>,
        ) {
            state.insert(u, 1);
            stack.push(u);
            if let Some(deps) = map.get(u) {
                for dep in *deps {
                    let v = dep.as_str();
                    match state.get(v).copied().unwrap_or(0) {
                        1 => {
                            if let Some(pos) = stack.iter().position(|&x| x == v) {
                                let mut cyc: Vec<String> =
                                    stack[pos..].iter().map(|s| (*s).to_owned()).collect();
                                cyc.push(v.to_owned());
                                cycles.push(cyc);
                            }
                        }
                        0 if map.contains_key(v) => dfs(v, map, state, stack, cycles),
                        _ => {}
                    }
                }
            }
            stack.pop();
            state.insert(u, 2);
        }

        let mut stack = Vec::new();
        for e in &self.entries {
            if state.get(e.id.as_str()).copied().unwrap_or(0) == 0 {
                dfs(e.id.as_str(), &map, &mut state, &mut stack, &mut cycles);
            }
        }
        cycles
    }

    /// Audit files, thumbnails, missing dependencies, and dependency cycles.
    pub fn validate(&self, dir: &Path) -> AssetDiagnostics {
        let known: HashSet<&str> = self.entries.iter().map(|e| e.id.as_str()).collect();
        let mut missing_files = Vec::new();
        let mut missing_thumbnails = Vec::new();
        let mut missing_dependencies = Vec::new();

        for e in &self.entries {
            let file_path = dir.join(&e.file);
            if !file_path.is_file() {
                missing_files.push(format!("{}:{}", e.id, e.file));
            }
            if let Some(thumb) = e.thumbnail.as_deref() {
                if !dir.join(thumb).is_file() {
                    missing_thumbnails.push(format!("{}:{thumb}", e.id));
                }
            }
            for dep in &e.dependencies {
                if !known.contains(dep.as_str()) {
                    missing_dependencies.push((e.id.clone(), dep.clone()));
                }
            }
        }
        let cycles = self.find_dependency_cycles();
        let healthy = missing_files.is_empty()
            && missing_thumbnails.is_empty()
            && missing_dependencies.is_empty()
            && cycles.is_empty();
        AssetDiagnostics {
            healthy,
            missing_files,
            missing_thumbnails,
            missing_dependencies,
            cycles,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_library_records_metadata_detects_missing_resources_and_rejects_cycles() {
        let dir = std::env::temp_dir().join(format!("qa_3d_assets_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut lib = AssetLibrary::default();
        std::fs::write(dir.join("chair.q3d"), b"dummy").unwrap();
        std::fs::write(dir.join("chair.png"), b"png").unwrap();

        lib.upsert(AssetEntry {
            id: "ergo_chair".into(),
            name: "人体工学椅".into(),
            category: "furniture".into(),
            file: "chair.q3d".into(),
            license: "CC0-1.0".into(),
            dependencies: vec![],
            thumbnail: Some("chair.png".into()),
            node_count: 15,
            triangle_count: 4784,
            created_at: "2026-12-25".into(),
        })
        .unwrap();

        lib.upsert(AssetEntry {
            id: "workstation".into(),
            name: "原木工位".into(),
            category: "scene".into(),
            file: "workstation.q3d".into(),
            license: "MIT".into(),
            dependencies: vec!["ergo_chair".into()],
            thumbnail: Some("workstation.png".into()),
            node_count: 27,
            triangle_count: 7666,
            created_at: "2026-12-25".into(),
        })
        .unwrap();

        // Missing workstation.q3d & workstation.png must be detected
        let diag = lib.validate(&dir);
        assert!(!diag.healthy);
        assert_eq!(diag.missing_files, vec!["workstation:workstation.q3d"]);
        assert_eq!(diag.missing_thumbnails, vec!["workstation:workstation.png"]);
        assert!(diag.missing_dependencies.is_empty());
        assert!(diag.cycles.is_empty());

        // Attempting to make ergo_chair depend on workstation creates a cycle -> rejected!
        let err = lib
            .upsert(AssetEntry {
                id: "ergo_chair".into(),
                name: "人体工学椅".into(),
                category: "furniture".into(),
                file: "chair.q3d".into(),
                license: "CC0-1.0".into(),
                dependencies: vec!["workstation".into()],
                thumbnail: Some("chair.png".into()),
                node_count: 15,
                triangle_count: 4784,
                created_at: "2026-12-25".into(),
            })
            .unwrap_err();
        assert!(err.to_string().contains("循环引用"));

        // Persist & reload (initial + atomic overwrite leaves no stray tmp/bak files)
        lib.save(&dir).unwrap();
        let reloaded = AssetLibrary::load(&dir).unwrap();
        assert_eq!(reloaded, lib);

        lib.upsert(AssetEntry {
            id: "lamp".into(),
            name: "台灯".into(),
            category: "lighting".into(),
            file: "lamp.q3d".into(),
            license: "CC0-1.0".into(),
            dependencies: vec![],
            thumbnail: None,
            node_count: 3,
            triangle_count: 120,
            created_at: "2026-12-26".into(),
        })
        .unwrap();
        lib.save(&dir).unwrap();
        assert_eq!(AssetLibrary::load(&dir).unwrap(), lib);
        let stray: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(stray.is_empty(), "atomic save must not leave temp files");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

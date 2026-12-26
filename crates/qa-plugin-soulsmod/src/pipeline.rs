//! Unified FromSoftware Mod Asset & Signal Registry + One-Click ModEngine2 Build Pipeline.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    bnd4::{Bnd4Archive, Bnd4EntrySummary},
    dcx::{ExternalToolchain, clean_path_display, compress_dcx, decompress_dcx},
    hks_audit::{HksAuditReport, HksSignalRegistry, audit_and_merge_hks, extract_signal_registry},
    regulation::{
        CsvParamSummary, ParamMergeReport, ParamTableSummary, RegulationFile, merge_regulations,
        parse_param_csv,
    },
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModProjectConfig {
    pub vanilla_dir: Option<String>,
    pub mod_a_dir: Option<String>,
    pub mod_b_dir: Option<String>,
    pub output_dir: Option<String>,
    pub mod_a_label: String,
    pub mod_b_label: String,
    pub toolchain: ExternalToolchain,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetEntry {
    pub rel_path: String,
    pub category: String, // "regulation" | "hks_lua" | "behavior_bnd" | "animation_bnd" | "material_texture" | "sound_wwise" | "text_msg" | "param_csv" | "other"
    pub in_a: bool,
    pub in_b: bool,
    pub size_a: Option<u64>,
    pub size_b: Option<u64>,
    pub status: String, // "only_a" | "only_b" | "identical" | "conflict"
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContainerManifest {
    pub rel_path: String,
    pub source: String,
    pub codec: String,
    pub entry_count: usize,
    pub sample_entries: Vec<Bnd4EntrySummary>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegistryScanResult {
    pub scanned_at: String,
    pub total_assets: usize,
    pub conflict_assets: usize,
    pub assets: Vec<AssetEntry>,
    pub regulation_a_tables: Vec<ParamTableSummary>,
    pub regulation_b_tables: Vec<ParamTableSummary>,
    pub param_merge_preview: Option<ParamMergeReport>,
    pub csv_params: Vec<CsvParamSummary>,
    pub hks_a_summary: Option<HksSignalRegistry>,
    pub hks_b_summary: Option<HksSignalRegistry>,
    pub hks_audit: Option<HksAuditReport>,
    pub containers: Vec<ContainerManifest>,
    pub notes: Vec<String>,
}

fn classify_rel_path(rel: &str) -> &'static str {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with("regulation.bin") {
        "regulation"
    } else if lower.ends_with(".hks") || lower.ends_with(".lua") {
        "hks_lua"
    } else if lower.ends_with(".behbnd.dcx") || lower.ends_with(".behbnd") {
        "behavior_bnd"
    } else if lower.ends_with(".anibnd.dcx") || lower.ends_with(".anibnd") {
        "animation_bnd"
    } else if lower.ends_with(".tpf")
        || lower.ends_with(".tpf.dcx")
        || lower.ends_with(".matbin")
        || lower.ends_with(".matbinbnd.dcx")
        || lower.ends_with(".flver")
        || lower.contains("/sfx/")
        || lower.contains("/parts/")
    {
        "material_texture"
    } else if lower.ends_with(".bnk") || lower.ends_with(".wem") || lower.contains("/sd/") || lower.contains("/sound/") {
        "sound_wwise"
    } else if lower.ends_with(".msgbnd.dcx") || lower.ends_with(".fmg") || lower.contains("/msg/") {
        "text_msg"
    } else if lower.ends_with(".csv") {
        "param_csv"
    } else {
        "other"
    }
}

/// Normalize mod root: if the folder directly contains a `mod/` subfolder with ER assets, use it as base.
pub fn resolve_mod_content_root(dir: &Path) -> PathBuf {
    let sub = dir.join("mod");
    if sub.is_dir() {
        return sub;
    }
    dir.to_path_buf()
}

fn collect_files(root: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    walk_collect(root, root, &mut out);
    out
}

fn walk_collect(base: &Path, cur: &Path, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk_collect(base, &p, out);
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(base) {
                let rel_posix = rel.to_string_lossy().replace('\\', "/");
                out.insert(rel_posix, p);
            }
        }
    }
}

fn file_sha256(p: &Path) -> Option<[u8; 32]> {
    let bytes = std::fs::read(p).ok()?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Some(h.finalize().into())
}

fn find_first_by_suffix<'a>(files: &'a BTreeMap<String, PathBuf>, suffix: &str) -> Option<&'a PathBuf> {
    let s = suffix.to_ascii_lowercase();
    files
        .iter()
        .find(|(k, _)| k.to_ascii_lowercase().ends_with(&s))
        .map(|(_, v)| v)
}

/// Full asset, `regulation.bin`, HKS signal/memory-slot, and container scan across Mod A / Mod B / Vanilla.
pub fn scan_mod_registry(cfg: &ModProjectConfig) -> Result<RegistryScanResult> {
    let mut res = RegistryScanResult {
        scanned_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        ..Default::default()
    };

    let files_a = cfg
        .mod_a_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| collect_files(&resolve_mod_content_root(Path::new(s))))
        .unwrap_or_default();
    let files_b = cfg
        .mod_b_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| collect_files(&resolve_mod_content_root(Path::new(s))))
        .unwrap_or_default();
    let files_v = cfg
        .vanilla_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| collect_files(&resolve_mod_content_root(Path::new(s))))
        .unwrap_or_default();

    let mut all_keys: BTreeSet<String> = BTreeSet::new();
    all_keys.extend(files_a.keys().cloned());
    all_keys.extend(files_b.keys().cloned());

    for rel in &all_keys {
        let pa = files_a.get(rel);
        let pb = files_b.get(rel);
        let size_a = pa.and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()));
        let size_b = pb.and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()));
        let status = match (pa, pb) {
            (Some(_), None) => "only_a",
            (None, Some(_)) => "only_b",
            (Some(a), Some(b)) => {
                if size_a == size_b && file_sha256(a) == file_sha256(b) {
                    "identical"
                } else {
                    "conflict"
                }
            }
            (None, None) => continue,
        };
        if status == "conflict" {
            res.conflict_assets += 1;
        }
        res.assets.push(AssetEntry {
            rel_path: rel.clone(),
            category: classify_rel_path(rel).into(),
            in_a: pa.is_some(),
            in_b: pb.is_some(),
            size_a,
            size_b,
            status: status.into(),
        });
    }
    res.total_assets = res.assets.len();

    // Parse CSV param snapshots found in Mod A / Mod B
    for (rel, p) in files_a.iter().chain(files_b.iter()) {
        if rel.to_ascii_lowercase().ends_with(".csv") && res.csv_params.len() < 16 {
            if let Ok(csv_sum) = parse_param_csv(p) {
                res.csv_params.push(csv_sum);
            }
        }
    }

    // Parse regulation.bin natively (Vanilla, Mod A, Mod B)
    let reg_v = find_first_by_suffix(&files_v, "regulation.bin")
        .and_then(|p| RegulationFile::load(p, &cfg.toolchain).ok());
    let reg_a = match find_first_by_suffix(&files_a, "regulation.bin") {
        Some(p) => match RegulationFile::load(p, &cfg.toolchain) {
            Ok(r) => {
                res.regulation_a_tables = r.table_summaries();
                Some(r)
            }
            Err(e) => {
                res.notes.push(format!("Mod A regulation.bin parse note: {e}"));
                None
            }
        },
        None => None,
    };
    let reg_b = match find_first_by_suffix(&files_b, "regulation.bin") {
        Some(p) => match RegulationFile::load(p, &cfg.toolchain) {
            Ok(r) => {
                res.regulation_b_tables = r.table_summaries();
                Some(r)
            }
            Err(e) => {
                res.notes.push(format!("Mod B regulation.bin parse note: {e}"));
                None
            }
        },
        None => None,
    };

    let mut merged_speffect_ids: Option<BTreeSet<i64>> = None;
    if let (Some(ra), Some(rb)) = (&reg_a, &reg_b) {
        let (merged_reg, report) = merge_regulations(
            reg_v.as_ref(),
            ra,
            rb,
            "a",
            &BTreeMap::new(),
            cfg.toolchain.paramdex_path.as_deref(),
        );
        if let Some(sp) = merged_reg.tables.get("SpEffectParam") {
            merged_speffect_ids = Some(sp.rows.keys().copied().collect());
        }
        res.param_merge_preview = Some(report);
    } else if let Some(ra) = &reg_a {
        if let Some(sp) = ra.tables.get("SpEffectParam") {
            merged_speffect_ids = Some(sp.rows.keys().copied().collect());
        }
    }

    // Scan c0000.hks / Lua signal & memory-slot registries
    let hks_v_txt = find_first_by_suffix(&files_v, "c0000.hks")
        .and_then(|p| std::fs::read_to_string(p).ok());
    let hks_a_txt = find_first_by_suffix(&files_a, "c0000.hks")
        .or_else(|| find_first_by_suffix(&files_a, ".hks"))
        .and_then(|p| std::fs::read_to_string(p).ok());
    let hks_b_txt = find_first_by_suffix(&files_b, "c0000.hks")
        .or_else(|| find_first_by_suffix(&files_b, ".hks"))
        .or_else(|| find_first_by_suffix(&files_b, "DeflectionCore.lua"))
        .and_then(|p| std::fs::read_to_string(p).ok());

    if let Some(ref sa) = hks_a_txt {
        res.hks_a_summary = Some(extract_signal_registry(sa));
    }
    if let Some(ref sb) = hks_b_txt {
        res.hks_b_summary = Some(extract_signal_registry(sb));
    }
    if let (Some(sa), Some(sb)) = (&hks_a_txt, &hks_b_txt) {
        let (_, audit) = audit_and_merge_hks(
            hks_v_txt.as_deref(),
            sa,
            sb,
            "a",
            merged_speffect_ids.as_ref(),
        );
        res.hks_audit = Some(audit);
    }

    // Inspect key BND4/DCX containers (`.behbnd.dcx`, `.anibnd.dcx`) to register sub-assets & TAE/HKX signals
    for (src_label, map) in [("mod_a", &files_a), ("mod_b", &files_b)] {
        for (rel, path) in map {
            let cat = classify_rel_path(rel);
            if matches!(cat, "behavior_bnd" | "animation_bnd") && res.containers.len() < 8 {
                if let Ok(manifest) = inspect_container_file(rel, src_label, path, &cfg.toolchain) {
                    res.containers.push(manifest);
                }
            }
        }
    }

    Ok(res)
}

pub fn inspect_container_file(
    rel_path: &str,
    source: &str,
    path: &Path,
    tc: &ExternalToolchain,
) -> Result<ContainerManifest> {
    let raw = std::fs::read(path)?;
    let (decompressed, codec) = decompress_dcx(&raw, tc)?;
    let bnd = Bnd4Archive::parse(&decompressed)?;
    let all = bnd.summaries();
    let count = all.len();
    Ok(ContainerManifest {
        rel_path: rel_path.to_owned(),
        source: source.to_owned(),
        codec: format!("{codec:?}"),
        entry_count: count,
        sample_entries: all.into_iter().take(24).collect(),
    })
}

/// Unpack any BND4/DCX container into `out_dir` cleanly (writes manifest + inner files).
pub fn unpack_container_to_dir(
    container_path: &Path,
    out_dir: &Path,
    tc: &ExternalToolchain,
) -> Result<serde_json::Value> {
    let raw = std::fs::read(container_path)
        .with_context(|| format!("failed to read container {}", container_path.display()))?;
    let (decompressed, codec) = decompress_dcx(&raw, tc)?;
    let bnd = Bnd4Archive::parse(&decompressed)?;
    std::fs::create_dir_all(out_dir)?;

    let mut written = Vec::new();
    for entry in &bnd.files {
        let safe_rel = entry
            .name
            .replace('\\', "/")
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".." && !s.contains(':'))
            .collect::<Vec<_>>()
            .join("/");
        let file_name = if safe_rel.is_empty() {
            format!("entry_{}.bin", entry.id)
        } else {
            safe_rel
        };
        let target = out_dir.join(&file_name);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, &entry.data)?;
        written.push(serde_json::json!({
            "id": entry.id,
            "name": entry.name,
            "extracted_rel": file_name,
            "size": entry.data.len()
        }));
    }
    let meta = serde_json::json!({
        "source": clean_path_display(container_path),
        "codec": format!("{codec:?}"),
        "version": bnd.version,
        "entry_count": bnd.files.len(),
        "entries": written,
    });
    std::fs::write(
        out_dir.join("_soulsmod_bnd4_manifest.json"),
        serde_json::to_string_pretty(&meta)?,
    )?;
    Ok(meta)
}

/// Repack a previously unpacked BND4/DCX container from `in_dir` using its original template container.
pub fn repack_container_from_dir(
    template_container: &Path,
    in_dir: &Path,
    out_container: &Path,
    tc: &ExternalToolchain,
) -> Result<serde_json::Value> {
    let raw = std::fs::read(template_container)?;
    let (decompressed, codec) = decompress_dcx(&raw, tc)?;
    let mut bnd = Bnd4Archive::parse(&decompressed)?;
    let mut updated = 0usize;

    for entry in &mut bnd.files {
        let safe_rel = entry
            .name
            .replace('\\', "/")
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".." && !s.contains(':'))
            .collect::<Vec<_>>()
            .join("/");
        let candidate = in_dir.join(&safe_rel);
        if candidate.is_file() {
            let new_bytes = std::fs::read(&candidate)?;
            if new_bytes != entry.data {
                entry.data = new_bytes;
                updated += 1;
            }
        }
    }

    let bnd_bytes = bnd.write();
    let final_bytes = compress_dcx(&bnd_bytes, &codec, tc)?;
    if let Some(parent) = out_container.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(out_container, &final_bytes)?;
    Ok(serde_json::json!({
        "output": clean_path_display(out_container),
        "updated_entries": updated,
        "total_entries": bnd.files.len(),
        "size_bytes": final_bytes.len(),
    }))
}

/// Assemble a runnable `ModEngine2` merged mod folder (`output_dir/mod/...` + `config_eldenring.toml`).
pub fn build_modengine_pack(
    cfg: &ModProjectConfig,
    prefer: &str,
    id_remaps: &BTreeMap<String, BTreeMap<i64, i64>>,
    override_hks_content: Option<&str>,
) -> Result<serde_json::Value> {
    let out_root_str = cfg
        .output_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("output_dir is not configured"))?;
    let out_root = Path::new(out_root_str);
    let mod_out = out_root.join("mod");
    std::fs::create_dir_all(&mod_out)?;

    let files_a = cfg
        .mod_a_dir
        .as_deref()
        .map(|s| collect_files(&resolve_mod_content_root(Path::new(s))))
        .unwrap_or_default();
    let files_b = cfg
        .mod_b_dir
        .as_deref()
        .map(|s| collect_files(&resolve_mod_content_root(Path::new(s))))
        .unwrap_or_default();
    let files_v = cfg
        .vanilla_dir
        .as_deref()
        .map(|s| collect_files(&resolve_mod_content_root(Path::new(s))))
        .unwrap_or_default();

    if files_a.is_empty() && files_b.is_empty() {
        bail!("Neither mod_a_dir nor mod_b_dir contains any mod files");
    }

    // 1. Copy base assets (Mod A + Mod B, respecting `prefer` on raw file conflicts)
    let mut copied_files = 0usize;
    let first = if prefer.eq_ignore_ascii_case("b") { &files_a } else { &files_b };
    let second = if prefer.eq_ignore_ascii_case("b") { &files_b } else { &files_a };
    for map in [first, second] {
        for (rel, src) in map {
            let lower = rel.to_ascii_lowercase();
            if lower.ends_with(".csv") {
                continue; // skip workspace helper CSVs in final runtime mod folder
            }
            let dst = mod_out.join(rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(src, &dst)?;
            copied_files += 1;
        }
    }

    // 2. Native 3-way merge `regulation.bin` if both mods have one
    let mut param_report = None;
    if let (Some(pa), Some(pb)) = (
        find_first_by_suffix(&files_a, "regulation.bin"),
        find_first_by_suffix(&files_b, "regulation.bin"),
    ) {
        let ra = RegulationFile::load(pa, &cfg.toolchain)?;
        let rb = RegulationFile::load(pb, &cfg.toolchain)?;
        let rv = find_first_by_suffix(&files_v, "regulation.bin")
            .and_then(|p| RegulationFile::load(p, &cfg.toolchain).ok());
        let (merged_reg, rep) = merge_regulations(
            rv.as_ref(),
            &ra,
            &rb,
            prefer,
            id_remaps,
            cfg.toolchain.paramdex_path.as_deref(),
        );
        merged_reg.save(&mod_out.join("regulation.bin"), &cfg.toolchain)?;
        param_report = Some(rep);
    }

    // 3. Write merged `c0000.hks`
    let mut hks_report = None;
    if let Some(custom) = override_hks_content {
        let dst = mod_out.join("action").join("script").join("c0000.hks");
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dst, custom)?;
    } else if let (Some(pa), Some(pb)) = (
        find_first_by_suffix(&files_a, "c0000.hks"),
        find_first_by_suffix(&files_b, "c0000.hks"),
    ) {
        let sa = std::fs::read_to_string(pa)?;
        let sb = std::fs::read_to_string(pb)?;
        let sv = find_first_by_suffix(&files_v, "c0000.hks")
            .and_then(|p| std::fs::read_to_string(p).ok());
        let (merged_hks, rep) = audit_and_merge_hks(sv.as_deref(), &sa, &sb, prefer, None);
        let dst = mod_out.join("action").join("script").join("c0000.hks");
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dst, &merged_hks)?;
        hks_report = Some(rep);
    }

    // 4. Collect & deduplicate external_dlls by lowercase basename (prevents duplicate
    //    Scripts-Data-Exposer-FS.dll loading crashes in ModEngine2!)
    let mut dll_seen: BTreeSet<String> = BTreeSet::new();
    let mut dll_entries: Vec<String> = Vec::new();
    let mut register_dll = |raw_path: &str| {
        let norm = raw_path.trim().replace('\\', "/");
        if norm.is_empty() {
            return;
        }
        let base = Path::new(&norm)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&norm)
            .to_ascii_lowercase();
        if dll_seen.insert(base) {
            dll_entries.push(norm);
        }
    };
    for dir_opt in [&cfg.mod_a_dir, &cfg.mod_b_dir] {
        let Some(d) = dir_opt.as_deref() else { continue };
        let base_dir = Path::new(d);
        // Copy sibling `dll/` folder if present
        let dll_src = base_dir.join("dll");
        if dll_src.is_dir() {
            let dll_dst = out_root.join("dll");
            let _ = std::fs::create_dir_all(&dll_dst);
            if let Ok(rd) = std::fs::read_dir(&dll_src) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_file() {
                        let fname = entry.file_name().to_string_lossy().to_string();
                        let _ = std::fs::copy(&p, dll_dst.join(&fname));
                        if fname.to_ascii_lowercase().ends_with(".dll") {
                            register_dll(&format!("dll/{fname}"));
                        }
                    }
                }
            }
        }
        // Parse any existing `config_eldenring.toml` external_dlls
        let cfg_toml = base_dir.join("config_eldenring.toml");
        if let Ok(txt) = std::fs::read_to_string(&cfg_toml) {
            for line in txt.lines() {
                let t = line.trim();
                if t.starts_with('"') && t.to_ascii_lowercase().contains(".dll") {
                    if let Some(q1) = t.find('"') {
                        if let Some(q2) = t[q1 + 1..].find('"') {
                            register_dll(&t[q1 + 1..q1 + 1 + q2]);
                        }
                    }
                }
            }
        }
    }

    let dll_toml = if dll_entries.is_empty() {
        "external_dlls = []".to_owned()
    } else {
        let joined = dll_entries
            .iter()
            .map(|d| format!("    \"{d}\""))
            .collect::<Vec<_>>()
            .join(",\n");
        format!("external_dlls = [\n{joined}\n]")
    };

    // 5. Write clean ModEngine2 `config_eldenring.toml`
    let mod_out_toml = clean_path_display(&mod_out);
    let toml_cfg = format!(
        "[modengine]\ndebug = false\n{dll_toml}\n\n[extension.mod_loader]\nenabled = true\nloose_params = false\nmods = [\n    {{ enabled = true, name = \"QuickAgentMerged\", path = \"{mod_out_toml}\" }}\n]\n\n[extension.scylla_hide]\nenabled = false\n",
    );
    let toml_path = out_root.join("config_eldenring.toml");
    std::fs::write(&toml_path, toml_cfg)?;

    Ok(serde_json::json!({
        "ok": true,
        "output_mod_dir": mod_out_toml,
        "config_toml": clean_path_display(&toml_path),
        "deduplicated_dlls": dll_entries,
        "copied_files": copied_files,
        "param_merge_report": param_report,
        "hks_audit_report": hks_report,
    }))
}

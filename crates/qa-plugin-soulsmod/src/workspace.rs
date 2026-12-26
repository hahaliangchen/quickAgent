//! Thread-safe global SoulsMod Studio workspace singleton shared between
//! backend AI tools (`soulsmod__*`), HTTP routes, and `desktop-iced` Mod Studio UI.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    dcx::{clean_path_display, discover_toolchain},
    hks_audit::{audit_and_merge_hks, parse_hks, replace_hks_function},
    pipeline::{
        ModProjectConfig, RegistryScanResult, build_modengine_pack, repack_container_from_dir,
        scan_mod_registry, unpack_container_to_dir,
    },
    regulation::{
        RegulationFile, generate_weapon_id_list_lua, load_paramdef, merge_regulations,
    },
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SoulsModSnapshot {
    pub revision: u64,
    pub active_tab: String, // "radar" | "params" | "hks" | "pipeline"
    pub config: ModProjectConfig,
    pub scan: Option<RegistryScanResult>,
    pub last_message: String,
    pub last_pack_output: Option<String>,
    pub merged_hks_preview_lines: usize,
}

#[derive(Default)]
struct InnerState {
    revision: u64,
    active_tab: String,
    config: ModProjectConfig,
    scan: Option<RegistryScanResult>,
    last_message: String,
    last_pack_output: Option<String>,
    merged_hks_buffer: Option<String>,
}

pub struct SoulsModWorkspace {
    inner: RwLock<InnerState>,
}

static GLOBAL_WS: OnceLock<SoulsModWorkspace> = OnceLock::new();

pub fn global_workspace() -> &'static SoulsModWorkspace {
    GLOBAL_WS.get_or_init(|| {
        let tc = discover_toolchain(&[]);
        let vanilla_dir = tc.elden_ring_game_dir.clone();
        SoulsModWorkspace {
            inner: RwLock::new(InnerState {
                revision: 1,
                active_tab: "radar".into(),
                config: ModProjectConfig {
                    vanilla_dir,
                    mod_a_label: "Mod A (主包/法魂)".into(),
                    mod_b_label: "Mod B (弹刀/功能包)".into(),
                    toolchain: tc,
                    ..Default::default()
                },
                last_message: "就绪：已自动探测本机法环原版与工具链，填入 Mod A / Mod B 即可一键解析与合并。".into(),
                ..Default::default()
            }),
        }
    })
}

impl SoulsModWorkspace {
    pub fn snapshot(&self) -> SoulsModSnapshot {
        let g = self.inner.read().unwrap();
        SoulsModSnapshot {
            revision: g.revision,
            active_tab: g.active_tab.clone(),
            config: g.config.clone(),
            scan: g.scan.clone(),
            last_message: g.last_message.clone(),
            last_pack_output: g.last_pack_output.clone(),
            merged_hks_preview_lines: g
                .merged_hks_buffer
                .as_ref()
                .map(|s| s.lines().count())
                .unwrap_or(0),
        }
    }

    pub fn apply_action(&self, payload: Value) -> Result<Value> {
        let action = payload["action"].as_str().unwrap_or("get_state");
        match action {
            "get_state" => Ok(serde_json::to_value(self.snapshot())?),
            "set_tab" => {
                let tab = payload["tab"].as_str().unwrap_or("radar").to_owned();
                let mut g = self.inner.write().unwrap();
                g.active_tab = tab;
                g.revision += 1;
                Ok(serde_json::to_value(self.snapshot_locked(&g))?)
            }
            "configure" => {
                let mut g = self.inner.write().unwrap();
                if let Some(v) = payload["vanilla_dir"].as_str() {
                    g.config.vanilla_dir = (!v.trim().is_empty()).then(|| clean_path_display(Path::new(v)));
                }
                if let Some(v) = payload["mod_a_dir"].as_str() {
                    g.config.mod_a_dir = (!v.trim().is_empty()).then(|| clean_path_display(Path::new(v)));
                }
                if let Some(v) = payload["mod_b_dir"].as_str() {
                    g.config.mod_b_dir = (!v.trim().is_empty()).then(|| clean_path_display(Path::new(v)));
                }
                if let Some(v) = payload["output_dir"].as_str() {
                    g.config.output_dir = (!v.trim().is_empty()).then(|| clean_path_display(Path::new(v)));
                }
                if let Some(v) = payload["mod_a_label"].as_str() {
                    if !v.trim().is_empty() {
                        g.config.mod_a_label = v.trim().to_owned();
                    }
                }
                if let Some(v) = payload["mod_b_label"].as_str() {
                    if !v.trim().is_empty() {
                        g.config.mod_b_label = v.trim().to_owned();
                    }
                }
                // Re-discover toolchain using newly configured folders as extra hints
                let mut extra = Vec::new();
                for opt in [
                    &g.config.vanilla_dir,
                    &g.config.mod_a_dir,
                    &g.config.mod_b_dir,
                ] {
                    if let Some(s) = opt {
                        let p = PathBuf::from(s);
                        if let Some(parent) = p.parent() {
                            extra.push(parent.to_path_buf());
                        }
                        extra.push(p);
                    }
                }
                if let Some(tools_dir) = payload["tools_dir"].as_str() {
                    if !tools_dir.trim().is_empty() {
                        extra.push(PathBuf::from(tools_dir));
                    }
                }
                g.config.toolchain = discover_toolchain(&extra);
                if let Some(v) = payload["oo2core_dll"].as_str() {
                    if !v.trim().is_empty() {
                        g.config.toolchain.oo2core_dll = Some(clean_path_display(Path::new(v)));
                    }
                }
                if let Some(v) = payload["libzstd_dll"].as_str() {
                    if !v.trim().is_empty() {
                        g.config.toolchain.libzstd_dll = Some(clean_path_display(Path::new(v)));
                    }
                }
                if let Some(v) = payload["paramdex_path"].as_str() {
                    if !v.trim().is_empty() {
                        g.config.toolchain.paramdex_path = Some(clean_path_display(Path::new(v)));
                    }
                }
                g.last_message = "已更新 Mod 路径与底层工具链探测。".into();
                g.revision += 1;
                Ok(serde_json::to_value(self.snapshot_locked(&g))?)
            }
            "scan" => {
                let cfg = { self.inner.read().unwrap().config.clone() };
                let result = scan_mod_registry(&cfg)?;
                let mut g = self.inner.write().unwrap();
                let summary = format!(
                    "扫描完成：{} 个资产（{} 处冲突），regulation 表 {}/{} 个",
                    result.total_assets,
                    result.conflict_assets,
                    result.regulation_a_tables.len(),
                    result.regulation_b_tables.len()
                );
                g.scan = Some(result);
                g.last_message = summary;
                g.revision += 1;
                Ok(serde_json::to_value(self.snapshot_locked(&g))?)
            }
            "inspect_regulation" => {
                let cfg = { self.inner.read().unwrap().config.clone() };
                let path_str = payload["path"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `path` to regulation.bin"))?;
                let reg = RegulationFile::load(Path::new(path_str), &cfg.toolchain)?;
                if let Some(table_name) = payload["table"].as_str() {
                    let table = reg
                        .tables
                        .get(table_name)
                        .ok_or_else(|| anyhow!("PARAM table `{table_name}` not found"))?;
                    let layout = cfg
                        .toolchain
                        .paramdex_path
                        .as_deref()
                        .and_then(|pd| load_paramdef(pd, &table.param_type));
                    let limit = payload["limit"].as_u64().unwrap_or(20).min(100) as usize;
                    let filter_id = payload["row_id"].as_i64();
                    let filter_name = payload["name_contains"]
                        .as_str()
                        .map(|s| s.to_ascii_lowercase());
                    let mut rows_out = Vec::new();
                    for row in table.rows.values() {
                        if let Some(fid) = filter_id {
                            if row.id != fid {
                                continue;
                            }
                        }
                        if let Some(ref sub) = filter_name {
                            if !row.name.to_ascii_lowercase().contains(sub) {
                                continue;
                            }
                        }
                        let fields = layout
                            .as_ref()
                            .map(|l| Value::Object(l.decode_row(row, 48)))
                            .unwrap_or_else(|| json!({ "_raw_len": row.data.len() }));
                        rows_out.push(json!({
                            "id": row.id,
                            "name": row.name,
                            "fields": fields,
                        }));
                        if rows_out.len() >= limit {
                            break;
                        }
                    }
                    Ok(json!({
                        "path": clean_path_display(Path::new(path_str)),
                        "table": table.summary(),
                        "paramdex_loaded": layout.is_some(),
                        "rows": rows_out,
                    }))
                } else {
                    Ok(json!({
                        "path": clean_path_display(Path::new(path_str)),
                        "codec": format!("{:?}", reg.codec),
                        "table_count": reg.tables.len(),
                        "tables": reg.table_summaries(),
                    }))
                }
            }
            "param_diff_merge" => {
                let cfg = { self.inner.read().unwrap().config.clone() };
                let path_a = payload["mod_a_regulation"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `mod_a_regulation`"))?;
                let path_b = payload["mod_b_regulation"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `mod_b_regulation`"))?;
                let ra = RegulationFile::load(Path::new(path_a), &cfg.toolchain)?;
                let rb = RegulationFile::load(Path::new(path_b), &cfg.toolchain)?;
                let rv = payload["vanilla_regulation"]
                    .as_str()
                    .and_then(|p| RegulationFile::load(Path::new(p), &cfg.toolchain).ok());
                let prefer = payload["prefer"].as_str().unwrap_or("a");
                let remaps: BTreeMap<String, BTreeMap<i64, i64>> = payload
                    .get("id_remaps")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let (merged, report) = merge_regulations(
                    rv.as_ref(),
                    &ra,
                    &rb,
                    prefer,
                    &remaps,
                    cfg.toolchain.paramdex_path.as_deref(),
                );
                let mut written = None;
                if let Some(out_path) = payload["write_to"].as_str() {
                    if !out_path.trim().is_empty() {
                        merged.save(Path::new(out_path), &cfg.toolchain)?;
                        written = Some(clean_path_display(Path::new(out_path)));
                    }
                }
                Ok(json!({
                    "written_to": written,
                    "report": report,
                }))
            }
            "hks_audit" => {
                let path_a = payload["mod_a_hks"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `mod_a_hks`"))?;
                let path_b = payload["mod_b_hks"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `mod_b_hks`"))?;
                let sa = std::fs::read_to_string(path_a)
                    .with_context(|| format!("failed to read {path_a}"))?;
                let sb = std::fs::read_to_string(path_b)
                    .with_context(|| format!("failed to read {path_b}"))?;
                let sv = payload["vanilla_hks"]
                    .as_str()
                    .and_then(|p| std::fs::read_to_string(p).ok());
                let prefer = payload["prefer"].as_str().unwrap_or("a");

                let (merged_hks, report) = audit_and_merge_hks(sv.as_deref(), &sa, &sb, prefer, None);
                let mut inspected_fn = None;
                if let Some(fn_name) = payload["inspect_function"].as_str() {
                    let pa = parse_hks(&sa);
                    let pb = parse_hks(&sb);
                    inspected_fn = Some(json!({
                        "function_name": fn_name,
                        "mod_a_body": pa.functions.get(fn_name).map(|f| &f.body),
                        "mod_b_body": pb.functions.get(fn_name).map(|f| &f.body),
                    }));
                }

                let mut g = self.inner.write().unwrap();
                g.merged_hks_buffer = Some(merged_hks);
                g.active_tab = "hks".into();
                g.last_message = format!(
                    "HKS 审计完成：{} 个冲突函数，{} 处内存槽位撞值，{} 条红线预警。",
                    report.conflicting_functions.len(),
                    report.memory_slot_clashes.len(),
                    report.redline_warnings.len()
                );
                g.revision += 1;
                Ok(json!({
                    "report": report,
                    "inspected_function": inspected_fn,
                }))
            }
            "hks_merge_function" => {
                let fn_name = payload["function_name"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `function_name`"))?;
                let new_body = payload["new_body"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `new_body`"))?;
                let mut g = self.inner.write().unwrap();
                let current = if let Some(path) = payload["target_hks"].as_str() {
                    std::fs::read_to_string(path)?
                } else {
                    g.merged_hks_buffer
                        .clone()
                        .ok_or_else(|| anyhow!("No merged HKS buffer active; run `hks_audit` or pass `target_hks`"))?
                };
                let updated = replace_hks_function(&current, fn_name, new_body)?;
                if let Some(write_to) = payload["write_to"].as_str() {
                    if let Some(parent) = Path::new(write_to).parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(write_to, &updated)?;
                }
                g.merged_hks_buffer = Some(updated);
                g.last_message = format!("已通过 Lua 平衡校验并替换函数 `{fn_name}`。");
                g.revision += 1;
                Ok(json!({
                    "ok": true,
                    "function_name": fn_name,
                    "buffer_lines": g.merged_hks_buffer.as_ref().map(|s| s.lines().count()).unwrap_or(0),
                }))
            }
            "container_io" => {
                let cfg = { self.inner.read().unwrap().config.clone() };
                let op = payload["op"].as_str().unwrap_or("inspect");
                match op {
                    "unpack" => {
                        let src = payload["container_path"]
                            .as_str()
                            .ok_or_else(|| anyhow!("missing `container_path`"))?;
                        let out_dir = payload["out_dir"]
                            .as_str()
                            .ok_or_else(|| anyhow!("missing `out_dir`"))?;
                        unpack_container_to_dir(Path::new(src), Path::new(out_dir), &cfg.toolchain)
                    }
                    "repack" => {
                        let tmpl = payload["template_container"]
                            .as_str()
                            .ok_or_else(|| anyhow!("missing `template_container`"))?;
                        let in_dir = payload["in_dir"]
                            .as_str()
                            .ok_or_else(|| anyhow!("missing `in_dir`"))?;
                        let out_c = payload["out_container"]
                            .as_str()
                            .ok_or_else(|| anyhow!("missing `out_container`"))?;
                        repack_container_from_dir(
                            Path::new(tmpl),
                            Path::new(in_dir),
                            Path::new(out_c),
                            &cfg.toolchain,
                        )
                    }
                    _ => {
                        let src = payload["container_path"]
                            .as_str()
                            .ok_or_else(|| anyhow!("missing `container_path`"))?;
                        let m = crate::pipeline::inspect_container_file(
                            src,
                            "direct",
                            Path::new(src),
                            &cfg.toolchain,
                        )?;
                        Ok(serde_json::to_value(m)?)
                    }
                }
            }
            "generate_weapon_list_lua" => {
                let cfg = { self.inner.read().unwrap().config.clone() };
                let reg_path = payload["regulation_path"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `regulation_path`"))?;
                let pdx = cfg
                    .toolchain
                    .paramdex_path
                    .as_deref()
                    .ok_or_else(|| anyhow!("Paramdex path not found; configure tools_dir or paramdex_path"))?;
                let reg = RegulationFile::load(Path::new(reg_path), &cfg.toolchain)?;
                let (lua_src, count) = generate_weapon_id_list_lua(&reg, pdx)?;
                let mut written_to = None;
                if let Some(out_p) = payload["write_to"].as_str() {
                    if !out_p.trim().is_empty() {
                        let p = Path::new(out_p);
                        if let Some(parent) = p.parent() {
                            std::fs::create_dir_all(parent)?;
                        }
                        std::fs::write(p, &lua_src)?;
                        written_to = Some(clean_path_display(p));
                    }
                }
                let mut g = self.inner.write().unwrap();
                g.last_message = format!("已从 EquipParamWeapon 自动生成 {count} 条 WeaponIDList.lua 记录。");
                g.revision += 1;
                Ok(json!({
                    "ok": true,
                    "weapon_count": count,
                    "written_to": written_to,
                    "sample_lines": lua_src.lines().take(12).collect::<Vec<_>>(),
                }))
            }
            "build_pack" => {
                let (cfg, hks_buf) = {
                    let g = self.inner.read().unwrap();
                    (g.config.clone(), g.merged_hks_buffer.clone())
                };
                let prefer = payload["prefer"].as_str().unwrap_or("a");
                let remaps: BTreeMap<String, BTreeMap<i64, i64>> = payload
                    .get("id_remaps")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let res = build_modengine_pack(&cfg, prefer, &remaps, hks_buf.as_deref())?;
                let mut g = self.inner.write().unwrap();
                g.last_pack_output = res["output_mod_dir"].as_str().map(ToOwned::to_owned);
                g.active_tab = "pipeline".into();
                g.last_message = format!(
                    "ModEngine2 整合包已生成：{}",
                    g.last_pack_output.as_deref().unwrap_or("")
                );
                g.revision += 1;
                Ok(res)
            }
            other => Err(anyhow!("Unknown soulsmod action: {other}")),
        }
    }

    fn snapshot_locked(&self, g: &InnerState) -> SoulsModSnapshot {
        SoulsModSnapshot {
            revision: g.revision,
            active_tab: g.active_tab.clone(),
            config: g.config.clone(),
            scan: g.scan.clone(),
            last_message: g.last_message.clone(),
            last_pack_output: g.last_pack_output.clone(),
            merged_hks_preview_lines: g
                .merged_hks_buffer
                .as_ref()
                .map(|s| s.lines().count())
                .unwrap_or(0),
        }
    }
}

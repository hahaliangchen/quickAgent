//! Pure-Rust FromSoftware / Elden Ring Mod Studio plugin (`qa-plugin-soulsmod`).
//!
//! Unifies `regulation.bin` (AES-256-CBC + DCX + BND4 + PARAM + Paramdex),
//! HKS/Lua 3-way function merging + Havok memory-slot & `SpEffect` conflict auditing,
//! container unpack/repack, and ModEngine2 pack generation into one AI-drivable pipeline.

pub mod bnd4;
pub mod dcx;
pub mod hks_audit;
pub mod pipeline;
pub mod regulation;
pub mod routes;
pub mod workspace;

pub use workspace::{SoulsModSnapshot, SoulsModWorkspace, global_workspace};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn bnd4_and_dflt_dcx_roundtrip() {
        let tc = dcx::ExternalToolchain::default();
        let archive = bnd4::Bnd4Archive {
            version: "07D7R6".into(),
            format: 0x16,
            extended: 0,
            unicode: true,
            big_endian: false,
            bit_big_endian: true,
            files: vec![
                bnd4::Bnd4Entry {
                    id: 0,
                    flags: 0x40,
                    name: "SpEffectParam.param".into(),
                    data: vec![1, 2, 3, 4, 5, 6, 7, 8],
                },
                bnd4::Bnd4Entry {
                    id: 1,
                    flags: 0x40,
                    name: "action/script/c0000.hks".into(),
                    data: b"function Idle_onUpdate()\nend\n".to_vec(),
                },
            ],
        };
        let raw_bnd = archive.write();
        let dcx_bytes = dcx::compress_dcx(&raw_bnd, &dcx::DcxCodec::Dflt, &tc).unwrap();
        assert!(dcx::is_dcx(&dcx_bytes));
        let (decompressed, codec) = dcx::decompress_dcx(&dcx_bytes, &tc).unwrap();
        assert_eq!(codec, dcx::DcxCodec::Dflt);
        let reparsed = bnd4::Bnd4Archive::parse(&decompressed).unwrap();
        assert_eq!(reparsed.files.len(), 2);
        assert_eq!(reparsed.files[0].name, "SpEffectParam.param");
        assert_eq!(reparsed.files[1].data, b"function Idle_onUpdate()\nend\n");
    }

    #[test]
    fn regulation_aes_crypto_roundtrip() {
        let plain = b"DCX\0hello-elden-ring-regulation-payload-test-1234567890";
        let enc = regulation::encrypt_regulation_bytes(plain).unwrap();
        assert_ne!(&enc[16..20], b"DCX\0");
        let dec = regulation::decrypt_regulation_bytes(&enc).unwrap();
        assert!(dec.starts_with(plain));
    }

    #[test]
    fn hks_auditor_catches_memory_slot_clash_ride_dismount_loss_and_missing_speffect() {
        let vanilla = r#"
function RideIdle_onUpdate()
    SetVariable("RideState", 1)
    if env(100) == TRUE then
        Fire("W_RideDismount")
    end
end
"#;
        let mod_a = r#"
function RideIdle_onUpdate()
    SetVariable("RideState", 1)
    act(AddSpEffect, 8000200)
    if env(100) == TRUE then
        Fire("W_RideDismount")
    end
end
"#;
        let mod_b = r#"
function RideIdle_onUpdate()
    SetVariable("RideState", 7)
    act(AddSpEffect, 150812)
end
"#;
        let mut known_sp = BTreeSet::new();
        known_sp.insert(8000200);
        // Prefer B drops W_RideDismount and references 150812 which is missing from known_sp!
        let (merged, report) =
            hks_audit::audit_and_merge_hks(Some(vanilla), mod_a, mod_b, "b", Some(&known_sp));
        assert_eq!(report.conflicting_functions.len(), 1);
        assert!(report.conflicting_functions[0].is_critical_state);
        assert!(
            report
                .memory_slot_clashes
                .iter()
                .any(|c| c.variable == "RideState" && c.severity == "critical"),
            "expected critical RideState clash: {:?}",
            report.memory_slot_clashes
        );
        assert!(
            report
                .redline_warnings
                .iter()
                .any(|w| w.category == "ride_dismount"),
            "expected ride_dismount loss warning: {:?}",
            report.redline_warnings
        );
        assert!(
            report
                .redline_warnings
                .iter()
                .any(|w| w.category == "speffect_missing"),
            "expected speffect_missing warning: {:?}",
            report.redline_warnings
        );

        // Surgical function replacement fixes it and passes Lua balance check
        let fixed_fn = r#"function RideIdle_onUpdate()
    SetVariable("RideState", 1)
    act(AddSpEffect, 8000200)
    act(AddSpEffect, 150812)
    if env(100) == TRUE then
        Fire("W_RideDismount")
    end
end"#;
        let fixed = hks_audit::replace_hks_function(&merged, "RideIdle_onUpdate", fixed_fn).unwrap();
        assert!(fixed.contains("W_RideDismount"));
        assert!(fixed.contains("150812"));
    }

    #[test]
    fn param_table_roundtrip_and_3way_merge_with_id_remap() {
        let make_row = |id: i64, name: &str, v: u8| regulation::ParamRow {
            id,
            name: name.into(),
            data: vec![v, 0, 0, 0],
        };
        let mut rows_v = BTreeMap::new();
        rows_v.insert(100, make_row(100, "VanillaEffect", 1));
        let mut rows_a = rows_v.clone();
        rows_a.insert(100, make_row(100, "ModAEffect", 2));
        rows_a.insert(200, make_row(200, "OnlyA", 9));
        let mut rows_b = rows_v.clone();
        rows_b.insert(100, make_row(100, "ModBEffect", 7));
        rows_b.insert(300, make_row(300, "OnlyB", 5));

        let mk_table = |rows| regulation::ParamTable {
            param_name: "SpEffectParam".into(),
            param_type: "SP_EFFECT_PARAM_ST".into(),
            format2d: 0x06,
            format2e: 0x01,
            paramdef_data_version: 5,
            paramdef_format_version: 2,
            row_size: 4,
            rows,
            raw_header_tail: vec![0; 0x40],
        };

        let bytes = mk_table(rows_a.clone()).write();
        let reparsed = regulation::ParamTable::parse("SpEffectParam".into(), &bytes).unwrap();
        assert_eq!(reparsed.rows.len(), 2);
        assert_eq!(reparsed.rows[&100].name, "ModAEffect");
        assert_eq!(reparsed.rows[&200].data[0], 9);

        let mk_reg = |rows| regulation::RegulationFile {
            codec: dcx::DcxCodec::Dflt,
            bnd4: bnd4::Bnd4Archive {
                version: "07D7R6".into(),
                format: 0x16,
                extended: 0,
                unicode: true,
                big_endian: false,
                bit_big_endian: true,
                files: vec![],
            },
            tables: BTreeMap::from([("SpEffectParam".into(), mk_table(rows))]),
        };

        let mut remaps = BTreeMap::new();
        remaps.insert("SpEffectParam".into(), BTreeMap::from([(100, 990100)]));
        let (merged, report) = regulation::merge_regulations(
            Some(&mk_reg(rows_v)),
            &mk_reg(rows_a),
            &mk_reg(rows_b),
            "a",
            &remaps,
            None,
        );
        assert_eq!(report.conflict_rows, 0);
        let sp = &merged.tables["SpEffectParam"];
        assert!(sp.rows.contains_key(&100));
        assert!(sp.rows.contains_key(&200));
        assert!(sp.rows.contains_key(&300));
        assert!(sp.rows.contains_key(&990100));
    }

    #[test]
    fn clean_path_display_strips_windows_verbatim_prefix() {
        let p = std::path::Path::new(r"\\?\D:\downloads\Main-5494\regulation.bin");
        assert_eq!(
            dcx::clean_path_display(p),
            "D:/downloads/Main-5494/regulation.bin"
        );
    }

    #[test]
    fn live_real_elden_ring_mods_parse_and_audit_when_present() {
        let mod_a = std::path::Path::new(r"D:\downloads\Main-5494-0-06-1745012445");
        let reg_path = mod_a.join(r"mod\regulation.bin");
        if !reg_path.is_file() {
            return;
        }
        let tc = dcx::discover_toolchain(&[std::path::PathBuf::from(r"D:\downloads")]);
        println!("Discovered toolchain: {tc:?}");
        assert!(tc.oo2core_dll.is_some(), "oo2core_6_win64.dll should be found");
        assert!(tc.libzstd_dll.is_some(), "libzstd.dll should be found");
        assert!(tc.paramdex_path.is_some(), "Paramdex should be found");

        let reg = regulation::RegulationFile::load(&reg_path, &tc)
            .expect("parse real Elden Ring regulation.bin");
        println!("Parsed real regulation.bin: codec={:?}, tables={}", reg.codec, reg.tables.len());
        assert!(reg.tables.len() > 100, "expected >100 PARAM tables, got {}", reg.tables.len());
        let sp = reg.tables.get("SpEffectParam").expect("SpEffectParam present");
        println!("SpEffectParam: rows={}, row_size={}, type={}", sp.rows.len(), sp.row_size, sp.param_type);
        assert!(sp.rows.len() > 1000);

        if let Some(pd) = tc.paramdex_path.as_deref() {
            let layout = regulation::load_paramdef(pd, &sp.param_type)
                .expect("load Paramdex SpEffectParam.xml");
            let first_row = sp.rows.values().next().unwrap();
            let decoded = layout.decode_row(first_row, 16);
            println!("Decoded Paramdex row {} ({}): {} fields -> {:?}", first_row.id, first_row.name, decoded.len(), decoded);
            assert!(!decoded.is_empty());

            let (wl_lua, wl_count) = regulation::generate_weapon_id_list_lua(&reg, pd)
                .expect("auto-generate WeaponIDList.lua from EquipParamWeapon");
            println!("Auto-generated WeaponIDList.lua: {} weapons ({} bytes)", wl_count, wl_lua.len());
            assert!(wl_count > 3000, "expected >3000 weapons, got {wl_count}");
            assert!(wl_lua.contains("WeaponIDList = {"));
        }

        // Also test real KRAK (.behbnd.dcx) and DFLT (.anibnd.dcx) BND4 containers!
        let beh = mod_a.join(r"mod\chr\c0000.behbnd.dcx");
        if beh.is_file() {
            let m = pipeline::inspect_container_file("chr/c0000.behbnd.dcx", "mod_a", &beh, &tc)
                .expect("parse real KRAK c0000.behbnd.dcx");
            println!("c0000.behbnd.dcx: codec={}, entries={}", m.codec, m.entry_count);
            assert!(m.entry_count > 0);
        }
        let ani = mod_a.join(r"mod\chr\c0000.anibnd.dcx");
        if ani.is_file() {
            let m = pipeline::inspect_container_file("chr/c0000.anibnd.dcx", "mod_a", &ani, &tc)
                .expect("parse real DFLT c0000.anibnd.dcx");
            println!("c0000.anibnd.dcx: codec={}, entries={}", m.codec, m.entry_count);
            assert!(m.entry_count > 0);
        }

        // Also test real 53,000-line HKS signal & memory-slot auditor!
        let hks_a = std::fs::read_to_string(mod_a.join(r"mod\action\script\c0000.hks")).unwrap();
        let hks_b_path = std::path::Path::new(r"D:\downloads\merged_c0000.hks");
        if hks_b_path.is_file() {
            let hks_b = std::fs::read_to_string(hks_b_path).unwrap();
            let known_sp: BTreeSet<i64> = sp.rows.keys().copied().collect();
            let (_, rep) = hks_audit::audit_and_merge_hks(None, &hks_a, &hks_b, "a", Some(&known_sp));
            println!(
                "Real HKS audit: lines={}/{}, funcs={}, conflicts={}, mem_clashes={}, redlines={}",
                rep.mod_a_lines,
                rep.mod_b_lines,
                rep.total_functions,
                rep.conflicting_functions.len(),
                rep.memory_slot_clashes.len(),
                rep.redline_warnings.len()
            );
            assert!(rep.total_functions > 100);
        }
    }

    #[test]
    fn simulate_convergence_plus_vizzo_006_when_present() {
        let conv_dir = std::path::Path::new(r"D:\BaiduNetdiskDownload\法魂与弹刀合并");
        let vizzo_dir = std::path::Path::new(r"D:\downloads\Main-5494-0-06-1745012445");
        if !conv_dir.is_dir() || !vizzo_dir.is_dir() {
            return;
        }
        let tc = dcx::discover_toolchain(&[std::path::PathBuf::from(r"D:\downloads")]);
        let cfg = pipeline::ModProjectConfig {
            vanilla_dir: None,
            mod_a_dir: Some(dcx::clean_path_display(conv_dir)),
            mod_b_dir: Some(dcx::clean_path_display(vizzo_dir)),
            output_dir: None,
            mod_a_label: "法魂+旧弹刀".into(),
            mod_b_label: "VIZZO 弹刀 0.06".into(),
            toolchain: tc,
        };
        let scan = pipeline::scan_mod_registry(&cfg).expect("simulate scan");
        println!(
            "SIMULATION: total_assets={}, conflicts={}, regA_tables={}, regB_tables={}, containers={}",
            scan.total_assets,
            scan.conflict_assets,
            scan.regulation_a_tables.len(),
            scan.regulation_b_tables.len(),
            scan.containers.len()
        );
        for a in scan.assets.iter().filter(|a| a.status == "conflict") {
            println!("  [CONFLICT ASSET] ({}) {}", a.category, a.rel_path);
        }
        if let Some(ref pm) = scan.param_merge_preview {
            println!(
                "PARAM 2-WAY PREVIEW: total_tables={}, touched_tables={}, auto_merged_rows={}, conflict_rows={}",
                pm.total_tables, pm.touched_tables, pm.auto_merged_rows, pm.conflict_rows
            );
            for t in pm.tables.iter().take(12) {
                println!(
                    "  [PARAM] {}: +A={} +B={} conflicts={}",
                    t.param_name, t.added_in_a, t.added_in_b, t.conflicting_row_ids.len()
                );
            }
        }
        if let Some(ref ha) = scan.hks_audit {
            println!(
                "HKS AUDIT: lines={}/{}, funcs={}, conflicts={}, mem_clashes={}, redlines={}",
                ha.mod_a_lines,
                ha.mod_b_lines,
                ha.total_functions,
                ha.conflicting_functions.len(),
                ha.memory_slot_clashes.len(),
                ha.redline_warnings.len()
            );
            for c in ha.conflicting_functions.iter().take(15) {
                println!(
                    "  [HKS CONFLICT] {} (critical={}, vars={:?}, sp={:?})",
                    c.function_name, c.is_critical_state, c.touches_memory_slots, c.touches_speffects
                );
            }
            for cl in ha.memory_slot_clashes.iter().take(10) {
                println!("  [MEM CLASH] {} ({}): {}", cl.variable, cl.severity, cl.reason);
            }
            for w in ha.redline_warnings.iter().take(8) {
                println!("  [REDLINE] [{}] {}: {}", w.category, w.title, w.detail);
            }
        }
    }
}

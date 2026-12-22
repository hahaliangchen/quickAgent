use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;

use crate::console::NesConsole;
use crate::demo_rom::build_demo_nes_rom;
use crate::model::{NES_HEIGHT, NES_RGBA_LEN, NES_WIDTH, NesButton};

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "qa_plugin_nes_{label}_{}_{}",
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

/// Build a tiny valid NROM-128 battery-backed cartridge whose 6502 reset handler
/// writes `[0xA5, 0x5A, 0x42]` to `$6000..=$6002` (cartridge battery SRAM) unless
/// `$6000` already holds `0xA5`, in which case it increments `$6003` so restarts
/// can verify the SRAM persisted across power cycles.
fn build_battery_sram_test_rom() -> Vec<u8> {
    let mut rom = Vec::with_capacity(16 + 16 * 1024 + 8 * 1024);
    // iNES 1.0 header: 1x 16KB PRG, 1x 8KB CHR, flags6 = 0x02 (battery-backed SRAM, mapper 0)
    rom.extend_from_slice(b"NES\x1A");
    rom.push(1); // PRG ROM banks
    rom.push(1); // CHR ROM banks
    rom.push(0x02); // Flags 6: battery-backed RAM present
    rom.push(0x00); // Flags 7: mapper 0
    rom.extend_from_slice(&[0u8; 8]);

    let mut prg = vec![0xEAu8; 16 * 1024]; // NOP fill
    // Reset code at $C000 (offset 0x0000 in 16KB NROM-128):
    //   LDA $6000
    //   CMP #$A5
    //   BEQ already_init
    //   LDA #$A5; STA $6000
    //   LDA #$5A; STA $6001
    //   LDA #$42; STA $6002
    //   LDA #$01; STA $6003
    //   JMP loop
    // already_init:
    //   INC $6003
    // loop:
    //   JMP loop
    let code: &[u8] = &[
        0xAD, 0x00, 0x60, // LDA $6000
        0xC9, 0xA5, // CMP #$A5
        0xF0, 0x17, // BEQ +23 -> offset 30 (already_init)
        0xA9, 0xA5, 0x8D, 0x00, 0x60, // LDA #$A5; STA $6000
        0xA9, 0x5A, 0x8D, 0x01, 0x60, // LDA #$5A; STA $6001
        0xA9, 0x42, 0x8D, 0x02, 0x60, // LDA #$42; STA $6002
        0xA9, 0x01, 0x8D, 0x03, 0x60, // LDA #$01; STA $6003
        0x4C, 0x21, 0xC0, // JMP $C021 (loop)
        // offset 30 ($C01E): already_init
        0xEE, 0x03, 0x60, // INC $6003
        // offset 33 ($C021): loop
        0x4C, 0x21, 0xC0, // JMP $C021
    ];
    prg[..code.len()].copy_from_slice(code);
    // NMI / RESET / IRQ vectors at $FFFA..=$FFFF (offsets 0x3FFA..=0x3FFF)
    prg[0x3FFA] = 0x21;
    prg[0x3FFB] = 0xC0; // NMI -> loop
    prg[0x3FFC] = 0x00;
    prg[0x3FFD] = 0xC0; // RESET -> $C000
    prg[0x3FFE] = 0x21;
    prg[0x3FFF] = 0xC0; // IRQ -> loop

    rom.extend_from_slice(&prg);
    rom.extend_from_slice(&vec![0u8; 8 * 1024]);
    rom
}

#[test]
fn demo_rom_boots_renders_colorful_frame_and_responds_to_p1_p2_and_save_states() {
    let console = NesConsole::new_headless_for_test();
    let snap = console.load_demo().expect("load built-in 6502 demo ROM");
    assert!(snap.loaded);
    assert!(snap.is_demo);

    // Step 15 frames and verify frame buffer is non-blank colorful RGBA
    let _ = console.step_frames_sync(15).unwrap();
    let (_, w, h, frame_a) = console.latest_frame_rgba();
    assert_eq!((w, h), (NES_WIDTH, NES_HEIGHT));
    assert_eq!(frame_a.len(), NES_RGBA_LEN);
    let non_black = frame_a
        .chunks_exact(4)
        .filter(|px| px[0] > 15 || px[1] > 15 || px[2] > 15)
        .count();
    assert!(
        non_black > 5000,
        "demo ROM should render a visible retro arena & sprites, got only {non_black} lit pixels"
    );

    // Verify valid PNG encoding
    let png = console.render_frame_png().unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!(decoded.width(), NES_WIDTH);
    assert_eq!(decoded.height(), NES_HEIGHT);

    // Save instant state to slot 0
    let saved = console
        .apply_action(json!({ "action": "save_state", "slot": 0 }))
        .unwrap();
    assert_eq!(saved["save_slots"][0], true);

    // Move P1 Right + P2 Down for 20 frames -> framebuffer must visibly change
    let _ = console
        .press_for_frames(1, NesButton::Right.mask() | NesButton::A.mask(), 20)
        .unwrap();
    let _ = console
        .press_for_frames(2, NesButton::Down.mask() | NesButton::A.mask(), 20)
        .unwrap();
    let _ = console.step_frames_sync(25).unwrap();
    let (_, _, _, frame_moved) = console.latest_frame_rgba();
    assert_ne!(
        frame_a.as_slice(),
        frame_moved.as_slice(),
        "P1/P2 inputs and animated stars must mutate the NES screen"
    );

    // Load instant state slot 0 while paused -> restores cleanly and updates framebuffer immediately
    let _ = console
        .apply_action(json!({ "action": "pause", "paused": true }))
        .unwrap();
    let (seq_before, _, _, _) = console.latest_frame_rgba();
    let loaded = console
        .apply_action(json!({ "action": "load_state", "slot": 0 }))
        .unwrap();
    assert_eq!(loaded["loaded"], true);
    let (seq_after, _, _, _) = console.latest_frame_rgba();
    assert!(
        seq_after > seq_before,
        "load_state should immediately bump frame_seq even while paused"
    );

    // Switch true xBRZ 4x HD filter (1024x960 full crisp 4x; desktop splits into two < 2 MiB strips
    // for zero-flicker synchronous GPU upload!)
    let xbrz = console
        .apply_action(json!({ "action": "set_options", "filter": "xbrz4x" }))
        .unwrap();
    assert_eq!(xbrz["filter"], "xbrz4x");
    assert_eq!(xbrz["frame_width"], NES_WIDTH * 4);
    assert_eq!(xbrz["frame_height"], NES_HEIGHT * 4);
    let (_, xw, xh, xrgba) = console.latest_frame_rgba();
    assert_eq!((xw, xh), (NES_WIDTH * 4, NES_HEIGHT * 4));
    assert_eq!(xrgba.len(), (xw * xh * 4) as usize);
    let half_strip_bytes = (xw as usize) * ((xh / 2) as usize) * 4;
    assert!(
        half_strip_bytes < 2 * 1024 * 1024,
        "each dual-strip half ({half_strip_bytes} bytes) must stay strictly below iced_wgpu 2 MiB MAX_SYNC_SIZE"
    );

    let ntsc = console
        .apply_action(json!({ "action": "set_options", "filter": "ntsc", "speed": 1.5 }))
        .unwrap();
    assert_eq!(ntsc["filter"], "ntsc");
    assert_eq!(ntsc["speed"], 1.5);
}

#[test]
fn invalid_rom_path_returns_clear_error() {
    let console = NesConsole::new_headless_for_test();
    let err = console
        .apply_action(json!({ "action": "load_rom", "path": "/nonexistent/missing_cart.nes" }))
        .unwrap_err();
    assert!(err.to_string().contains("找不到卡带文件"));
}

#[test]
fn extensionless_zip_and_file_uri_roms_load_cleanly() {
    let tmp = unique_temp_dir("extless_zip");
    let rom_bytes = build_demo_nes_rom();

    // 1. Extensionless ROM with dots in version string (like "赤影战士 (v2.0) (简)")
    let extless = tmp.join("测试卡带 (v2.0) (简)");
    std::fs::write(&extless, &rom_bytes).unwrap();

    let console = NesConsole::new_headless_for_test();
    let snap = console.load_rom_path(&extless).unwrap();
    assert!(snap.loaded);
    assert_eq!(snap.rom_name, "测试卡带 (v2.0) (简)");

    // 2. file:/// URI path (cross-platform: file:///C:/... on Windows, file:///tmp/... on Unix)
    let norm = extless.to_string_lossy().replace('\\', "/");
    let uri = if norm.starts_with('/') {
        format!("file://{norm}")
    } else {
        format!("file:///{norm}")
    };
    let snap_uri = console.load_rom_path(Path::new(&uri)).unwrap();
    assert!(snap_uri.loaded);

    // 3. Zip containing an extensionless iNES ROM entry
    let zip_path = tmp.join("bundle.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("readme.txt", opts).unwrap();
        zw.write_all(b"not a rom").unwrap();
        zw.start_file("魂斗罗 (简)", opts).unwrap();
        zw.write_all(&rom_bytes).unwrap();
        zw.finish().unwrap();
    }
    let snap_zip = console.load_rom_path(&zip_path).unwrap();
    assert!(snap_zip.loaded);
    assert_eq!(snap_zip.rom_name, "魂斗罗 (简)");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn save_states_persist_across_restart_and_cartridge_rename() {
    let tmp = unique_temp_dir("persist_states");
    let save_root = tmp.join("saves");
    let rom_bytes = build_demo_nes_rom();
    let rom_a = tmp.join("魂斗罗 (简)");
    let rom_b = tmp.join("Contra_Renamed.nes");
    std::fs::write(&rom_a, &rom_bytes).unwrap();
    std::fs::write(&rom_b, &rom_bytes).unwrap();

    // Session 1: boot ROM, move players, save to slot 2
    {
        let console1 = NesConsole::new_headless_with_save_dir(save_root.clone());
        let snap = console1.load_rom_path(&rom_a).unwrap();
        assert_eq!(snap.save_slots, [false, false, false, false]);
        assert!(snap.save_dir.is_some());

        let _ = console1
            .press_for_frames(1, NesButton::Right.mask() | NesButton::A.mask(), 20)
            .unwrap();
        let _ = console1.step_frames_sync(20).unwrap();
        let saved = console1
            .apply_action(json!({ "action": "save_state", "slot": 2 }))
            .unwrap();
        assert_eq!(saved["save_slots"][2], true);
    }

    // Session 2: brand-new console loading the renamed copy must discover and restore slot 2
    {
        let console2 = NesConsole::new_headless_with_save_dir(save_root.clone());
        let snap = console2.load_rom_path(&rom_b).unwrap();
        assert_eq!(
            snap.save_slots,
            [false, false, true, false],
            "persisted save slot 2 must be discovered after restart & rename"
        );
        let restored = console2
            .apply_action(json!({ "action": "load_state", "slot": 2 }))
            .unwrap();
        assert_eq!(restored["loaded"], true);
        let _ = console2.step_frames_sync(5).unwrap();
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn battery_backed_sram_persists_across_unload_and_restart() {
    let tmp = unique_temp_dir("persist_sram");
    let save_root = tmp.join("saves");
    let rom_path = tmp.join("萨尔达测试 (v1.0) (简)");
    std::fs::write(&rom_path, build_battery_sram_test_rom()).unwrap();

    // Session 1: boot battery-backed cart -> 6502 initializes $6000..=$6003 to [A5, 5A, 42, 01]
    {
        let console1 = NesConsole::new_headless_with_save_dir(save_root.clone());
        let snap = console1.load_rom_path(&rom_path).unwrap();
        assert!(snap.battery_backed);
        let _ = console1.step_frames_sync(5).unwrap();
        let sram1 = console1.current_sram_for_test();
        assert_eq!(&sram1[0..4], &[0xA5, 0x5A, 0x42, 0x01]);
        let unloaded = console1.unload();
        assert!(!unloaded.loaded);
    }

    // Session 2: brand-new console loads same cart -> restores SRAM before boot, then 6502 sees
    // $6000 == 0xA5 and increments $6003 from 0x01 to 0x02!
    {
        let console2 = NesConsole::new_headless_with_save_dir(save_root.clone());
        let snap = console2.load_rom_path(&rom_path).unwrap();
        assert!(snap.battery_backed);
        let _ = console2.step_frames_sync(5).unwrap();
        let sram2 = console2.current_sram_for_test();
        assert_eq!(
            &sram2[0..4],
            &[0xA5, 0x5A, 0x42, 0x02],
            "battery SRAM must reload on next boot and survive power cycles"
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn rom_library_scans_nested_roms_dir_filters_non_roms_and_tracks_saves() {
    let tmp = unique_temp_dir("rom_library");
    let save_root = tmp.join("saves");
    let repo_root = tmp.join("nesRoms");
    let roms_dir = repo_root.join("roms");
    std::fs::create_dir_all(&roms_dir).unwrap();

    // Non-ROM files in root and roms/ must be ignored
    std::fs::write(repo_root.join("README.md"), b"# demo").unwrap();
    std::fs::write(roms_dir.join("cover.png"), b"\x89PNG\r\n\x1a\n1234567890").unwrap();
    // Extensionless regular ROM and battery-backed ROM
    let demo_path = roms_dir.join("魂斗罗 (简)");
    let zelda_path = roms_dir.join("萨尔达传说 (v1.0) (繁)");
    std::fs::write(&demo_path, build_demo_nes_rom()).unwrap();
    std::fs::write(&zelda_path, build_battery_sram_test_rom()).unwrap();

    // Point library at parent repo root -> auto-resolves to `roms/`
    let console1 = NesConsole::new_headless_with_save_dir(save_root.clone());
    let lib1 = console1.set_library_dir(&repo_root).unwrap();
    assert!(
        lib1.dir.as_deref().unwrap().ends_with("/roms"),
        "selecting parent repo dir should auto-resolve into roms/: {:?}",
        lib1.dir
    );
    assert_eq!(lib1.roms.len(), 2);
    assert!(lib1.roms.iter().any(|r| r.name == "魂斗罗 (简)" && !r.battery_backed && !r.has_save));
    assert!(lib1.roms.iter().any(|r| r.name == "萨尔达传说 (v1.0) (繁)" && r.battery_backed && !r.has_save));

    // Save a state for 魂斗罗 -> restart console -> library persists dir & flags has_save = true!
    let _ = console1.load_rom_path(&demo_path).unwrap();
    let _ = console1.apply_action(json!({ "action": "save_state", "slot": 0 })).unwrap();
    drop(console1);

    let console2 = NesConsole::new_headless_with_save_dir(save_root);
    let lib2 = console2.library_snapshot();
    assert_eq!(lib2.roms.len(), 2);
    let contra = lib2.roms.iter().find(|r| r.name == "魂斗罗 (简)").unwrap();
    assert!(contra.has_save, "saved ROM should be flagged has_save=true in library");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn joypad_a_and_b_buttons_are_not_cleared_by_inactive_turbo_flags() {
    let console = NesConsole::new_headless_for_test();
    let _ = console.load_demo().unwrap();

    // Press A (jump) + Right without TurboA/TurboB
    console.set_pad_source(1, "local", NesButton::A.mask() | NesButton::Right.mask());
    let (a, b, right, start) = console.p1_joypad_buttons_for_test();
    assert!(a, "A button (jump) must stay pressed when TurboA is false");
    assert!(!b);
    assert!(right);
    assert!(!start);

    // Press B (attack/grab) + A together
    console.set_pad_source(1, "local", NesButton::A.mask() | NesButton::B.mask());
    let (a2, b2, right2, _) = console.p1_joypad_buttons_for_test();
    assert!(a2, "A button must remain pressed alongside B");
    assert!(b2, "B button must stay pressed when TurboB is false");
    assert!(!right2);
}

fn build_synthetic_gba_header_bytes() -> Vec<u8> {
    let mut rom = vec![0u8; 256];
    let logo: [u8; 12] = [
        0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21, 0x3D, 0x84, 0x82, 0x0A,
    ];
    rom[0x04..0x10].copy_from_slice(&logo);
    rom[0xA0..0xAC].copy_from_slice(b"GOLDENSUN_US");
    rom[0xB2] = 0x96;
    rom
}

#[test]
fn gba_header_detection_dual_library_config_and_combined_scan() {
    use crate::gba::is_gba_rom_header;
    use crate::model::parse_button_list;

    let gba_rom = build_synthetic_gba_header_bytes();
    assert!(is_gba_rom_header(&gba_rom));
    assert!(!is_gba_rom_header(&build_demo_nes_rom()));
    assert!(!is_gba_rom_header(b"too short"));

    assert_eq!(
        parse_button_list(&["l".into(), "r".into()]),
        NesButton::L.mask() | NesButton::R.mask()
    );

    let tmp = unique_temp_dir("dual_fc_gba_lib");
    let save_root = tmp.join("saves");
    let fc_repo = tmp.join("fcRepo");
    let fc_roms = fc_repo.join("roms");
    let gba_repo = tmp.join("gbaRepo");
    let gba_bins = gba_repo.join("Binaries");
    std::fs::create_dir_all(&fc_roms).unwrap();
    std::fs::create_dir_all(&gba_bins).unwrap();

    std::fs::write(fc_roms.join("魂斗罗 (简)"), build_demo_nes_rom()).unwrap();
    std::fs::write(gba_bins.join("goldensun.gba"), &gba_rom).unwrap();
    // BIOS file inside Binaries/ must NOT be misclassified as a GBA ROM
    std::fs::write(gba_bins.join("gba_bios.bin"), vec![0u8; 16 * 1024]).unwrap();

    let console1 = NesConsole::new_headless_with_save_dir(save_root.clone());
    let lib_fc = console1.set_library_dir(&fc_repo).unwrap();
    assert_eq!(lib_fc.roms.len(), 1);
    assert_eq!(lib_fc.roms[0].system, "nes");

    let lib_both = console1.set_library_dir(&gba_repo).unwrap();
    assert!(
        lib_both.dir.as_deref().unwrap().ends_with("/roms"),
        "FC dir should remain preserved when adding GBA dir: {:?}",
        lib_both.dir
    );
    assert!(
        lib_both.gba_dir.as_deref().unwrap().ends_with("/Binaries"),
        "GBA parent dir should auto-resolve to Binaries/: {:?}",
        lib_both.gba_dir
    );
    assert_eq!(lib_both.roms.len(), 2);
    assert!(lib_both.roms.iter().any(|r| r.name == "魂斗罗 (简)" && r.system == "nes"));
    assert!(lib_both.roms.iter().any(|r| r.name == "goldensun" && r.system == "gba"));
    drop(console1);

    // Restarting console reloads both FC + GBA directories from library.json
    let console2 = NesConsole::new_headless_with_save_dir(save_root);
    let restored = console2.library_snapshot();
    assert_eq!(restored.roms.len(), 2);
    assert!(restored.dir.is_some());
    assert!(restored.gba_dir.is_some());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn easy_combo_macros_enqueue_exact_timings_and_track_facing_direction() {
    let console = NesConsole::new_headless_for_test();
    let _ = console.load_demo().unwrap();

    // Hurricane kick starts with A+B immediately
    let snap = console.trigger_macro("hurricane").unwrap();
    let ab = NesButton::A.mask() | NesButton::B.mask();
    assert_eq!(snap.p1_mask & ab, ab);

    // Step 4 frames -> enters airborne neutral phase, then step 12 frames -> second A+B at frame 16!
    let _ = console.step_frames_sync(4).unwrap();
    assert_eq!(console.snapshot().p1_mask & ab, 0);
    let _ = console.step_frames_sync(12).unwrap();
    assert_eq!(console.snapshot().p1_mask & ab, ab);

    // Track Left facing -> Hyper Knee must emit Left + A + B at frame 53
    console.set_pad_source(1, "local", NesButton::Left.mask());
    console.set_pad_source(1, "local", 0);
    let _ = console.trigger_macro("hyper_knee").unwrap();
    let _ = console.step_frames_sync(53).unwrap();
    let expected_left_knee = NesButton::Left.mask() | ab;
    assert_eq!(console.snapshot().p1_mask, expected_left_knee);

    // Hyper Uppercut must emit neutral A + B (no direction) at frame 53 even if user holds Right!
    console.set_pad_source(1, "local", NesButton::Right.mask());
    let _ = console.trigger_macro("hyper_uppercut").unwrap();
    let _ = console.step_frames_sync(53).unwrap();
    assert_eq!(console.snapshot().p1_mask, ab);
}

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

#[test]
fn netplay_packet_codecs_roundtrip_video_and_audio() {
    use crate::netplay::{
        decode_audio_packet, decode_video_packet, encode_audio_packet, encode_video_packet,
    };

    let console = NesConsole::new_headless_for_test();
    let _ = console.load_demo().unwrap();
    let _ = console.step_frames_sync(10).unwrap();
    let (_, w, h, rgba) = console.latest_frame_rgba();
    let pkt = encode_video_packet(42, w as u16, h as u16, &rgba).expect("encode video packet");
    // Deflate RGB24 should be dramatically smaller than raw 245 KB RGBA frame
    assert!(
        pkt.len() < 32 * 1024,
        "expected compact compressed NES frame, got {} bytes",
        pkt.len()
    );
    let (seq, dw, dh, decoded) = decode_video_packet(&pkt).expect("decode video packet");
    assert_eq!((seq, dw, dh), (42, w, h));
    assert_eq!(decoded.len(), rgba.len());
    for (orig, dec) in rgba.chunks_exact(4).zip(decoded.chunks_exact(4)) {
        assert_eq!(&orig[..3], &dec[..3]);
        assert_eq!(dec[3], 255);
    }

    let samples = vec![-1.0f32, -0.5, 0.0, 0.25, 0.99];
    let apkt = encode_audio_packet(44_100, &samples);
    let (rate, decoded_audio) = decode_audio_packet(&apkt).expect("decode audio packet");
    assert_eq!(rate, 44_100);
    assert_eq!(decoded_audio.len(), samples.len());
    for (a, b) in samples.iter().zip(decoded_audio.iter()) {
        assert!((a - b).abs() < 0.001, "audio sample mismatch {a} vs {b}");
    }
}

#[test]
fn netplay_interface_classifier_handles_windows_linux_macos_vpn_and_lan() {
    use crate::netplay::{build_guest_ws_url, classify_interface};
    use std::net::Ipv4Addr;

    // OpenVPN Linux / Windows / macOS adapters -> "vpn"
    assert_eq!(
        classify_interface("tunx", "", Ipv4Addr::new(10, 10, 10, 120)),
        Some("vpn")
    );
    assert_eq!(
        classify_interface("本地连接", "TAP-Windows Adapter V9", Ipv4Addr::new(10, 10, 10, 118)),
        Some("vpn")
    );
    assert_eq!(
        classify_interface("utun3", "", Ipv4Addr::new(100, 88, 1, 5)),
        Some("vpn")
    );
    // Physical Wi-Fi / Ethernet LAN -> "lan"
    assert_eq!(
        classify_interface("wlp194s0", "", Ipv4Addr::new(10, 234, 252, 140)),
        Some("lan")
    );
    assert_eq!(
        classify_interface("WLAN", "Intel Wi-Fi 6", Ipv4Addr::new(192, 168, 1, 88)),
        Some("lan")
    );
    // Container / Proxy TUN / WSL / Loopback -> ignored
    assert_eq!(
        classify_interface("docker0", "", Ipv4Addr::new(172, 17, 0, 1)),
        None
    );
    assert_eq!(
        classify_interface("singbox_tun", "", Ipv4Addr::new(172, 18, 0, 1)),
        None
    );
    assert_eq!(
        classify_interface("vEthernet (WSL)", "Hyper-V Virtual Ethernet", Ipv4Addr::new(172, 24, 0, 1)),
        None
    );
    assert_eq!(
        classify_interface("lo", "", Ipv4Addr::new(127, 0, 0, 1)),
        None
    );

    // Flexible URL normalization (host:port or pasted /pad?pin=... URL)
    let (target, ws_url, pin) =
        build_guest_ws_url("http://10.10.10.120:49321/pad?pin=4829", None, Some("小王"), None)
            .unwrap();
    assert_eq!(target, "10.10.10.120:49321");
    assert_eq!(pin.as_deref(), Some("4829"));
    assert!(ws_url.starts_with("ws://10.10.10.120:49321/ws?"));
    assert!(ws_url.contains("mode=desktop"));
    assert!(ws_url.contains("pin=4829"));
}

#[test]
fn netplay_isolated_listener_exposes_only_game_routes_enforces_pin_and_frees_port_on_stop() {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    let console = NesConsole::new_headless_for_test();
    let _ = console.load_demo().unwrap();
    let started = console
        .apply_action(json!({ "action": "netplay_start", "port": 0, "pin": "4829" }))
        .expect("start isolated netplay room");
    let port = started["netplay"]["port"].as_u64().unwrap() as u16;
    assert!(port > 0);
    assert_eq!(started["netplay"]["mode"], "host");
    assert_eq!(started["netplay"]["pin"], "4829");

    let http_get = |path: &str| -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect isolated port");
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        resp
    };

    // 1. `/pad` must serve the upgraded 1P-4P + spectator + keyboard browser gamepad page
    let pad_resp = http_get("/pad");
    assert!(pad_resp.starts_with("HTTP/1.1 200 OK"), "unexpected /pad response: {}", &pad_resp[..pad_resp.len().min(120)]);
    assert!(pad_resp.contains("观战") && pad_resp.contains("KEY_MAP"));

    // 2. Non-game QuickAgent routes MUST NOT exist on the isolated port (strict security isolation)
    for forbidden in ["/agent/info", "/agent/nes/state", "/agent/tasks", "/api/settings"] {
        let resp = http_get(forbidden);
        assert!(
            resp.starts_with("HTTP/1.1 404"),
            "isolated port must return 404 for {forbidden}, got: {}",
            &resp[..resp.len().min(120)]
        );
    }

    // 3. `/ws` without valid PIN must be rejected with 403 Forbidden
    let bad_ws = http_get("/ws?pin=0000");
    assert!(
        bad_ws.starts_with("HTTP/1.1 403"),
        "expected 403 for wrong PIN, got: {}",
        &bad_ws[..bad_ws.len().min(120)]
    );

    // 4. Stopping the room immediately releases the TCP port
    let stopped = console
        .apply_action(json!({ "action": "netplay_stop" }))
        .expect("stop isolated netplay room");
    assert_eq!(stopped["netplay"]["mode"], "off");
    let mut freed = false;
    for _ in 0..20 {
        if TcpStream::connect(("127.0.0.1", port)).is_err() {
            freed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(freed, "port {port} must be released after netplay_stop");
}

#[test]
fn netplay_desktop_guest_end_to_end_1p_to_4p_seats_swap_xbrz_and_input_routing() {
    use std::time::Duration;

    let host = NesConsole::new_headless_for_test();
    let _ = host.load_demo().unwrap();
    let _ = host.step_frames_sync(6).unwrap();

    let started = host
        .apply_action(json!({
            "action": "netplay_start",
            "port": 0,
            "pin": "9527",
            "max_players": 4
        }))
        .expect("start 4P netplay host");
    let port = started["netplay"]["port"].as_u64().unwrap() as u16;
    let addr = format!("127.0.0.1:{port}");

    // Connect 4 desktop guests: should auto-assign 2P, 3P, 4P, and 0 (Spectator)
    let g2 = NesConsole::new_headless_for_test();
    let g3 = NesConsole::new_headless_for_test();
    let g4 = NesConsole::new_headless_for_test();
    let g_spec = NesConsole::new_headless_for_test();

    for (g, name) in [(&g2, "二号"), (&g3, "三号"), (&g4, "四号"), (&g_spec, "观战")] {
        let _ = g
            .apply_action(json!({
                "action": "netplay_join",
                "addr": addr,
                "pin": "9527",
                "name": name
            }))
            .expect("join room");
        // Wait until this guest connects in sequence so seat assignment order is deterministic
        let mut connected = false;
        for _ in 0..80 {
            if g.snapshot().netplay.connection_state == "connected" {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(connected, "guest {name} failed to connect");
    }

    assert_eq!(g2.snapshot().netplay.my_seat, 2);
    assert_eq!(g3.snapshot().netplay.my_seat, 3);
    assert_eq!(g4.snapshot().netplay.my_seat, 4);
    assert_eq!(g_spec.snapshot().netplay.my_seat, 0);

    // Guests send local P1 key inputs -> must route to their assigned 2P / 3P / 4P masks on Host,
    // while Spectator input must be ignored!
    g2.set_pad_source(1, "local", NesButton::A.mask());
    g3.set_pad_source(1, "local", NesButton::B.mask());
    g4.set_pad_source(1, "local", NesButton::Start.mask());
    g_spec.set_pad_source(1, "local", NesButton::Up.mask());

    let mut routed = false;
    for _ in 0..60 {
        let s = host.snapshot();
        if s.p2_mask == NesButton::A.mask()
            && s.p3_mask == NesButton::B.mask()
            && s.p4_mask == NesButton::Start.mask()
        {
            routed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(routed, "expected 2P/3P/4P guest inputs to reach host: {:?}", host.snapshot());
    assert_eq!(host.snapshot().p1_mask & NesButton::Up.mask(), 0);

    // Guest A enables local xBRZ 4x independently while Host remains pixellate (256x240)
    let _ = g2
        .apply_action(json!({ "action": "set_options", "filter": "xbrz4x" }))
        .unwrap();
    let _ = host.step_frames_sync(3).unwrap();
    let mut got_xbrz = false;
    for _ in 0..60 {
        let (_, gw, gh, _) = g2.latest_frame_rgba();
        if (gw, gh) == (NES_WIDTH * 4, NES_HEIGHT * 4) {
            got_xbrz = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(got_xbrz, "guest should locally upscale host raw frame to xBRZ 4x (1024x960)");
    let (_, hw, hh, _) = host.latest_frame_rgba();
    assert_eq!((hw, hh), (NES_WIDTH, NES_HEIGHT));

    // Host swaps seats with 2P (host -> 2P, g2 -> 1P)
    let swapped = host
        .apply_action(json!({ "action": "netplay_assign_seat", "target": "host", "seat": 2 }))
        .expect("host swap seat to 2P");
    assert_eq!(swapped["netplay"]["host_seat"], 2);

    let mut g2_became_1p = false;
    for _ in 0..60 {
        if g2.snapshot().netplay.my_seat == 1 {
            g2_became_1p = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(g2_became_1p, "g2 should be swapped to 1P when host moves to 2P");

    // Clean teardown
    for g in [&g2, &g3, &g4, &g_spec] {
        let _ = g.apply_action(json!({ "action": "netplay_leave" })).unwrap();
        assert_eq!(g.snapshot().netplay.mode, "off");
    }
    let _ = host.apply_action(json!({ "action": "netplay_stop" })).unwrap();
    assert_eq!(host.snapshot().netplay.mode, "off");
}

#[test]
fn libretro_pixel_conversion_rotation_resampler_and_retropad_mapping() {
    use crate::libretro::{
        MonoAudioResampler, RETRO_PIXEL_FORMAT_0RGB1555, RETRO_PIXEL_FORMAT_RGB565,
        RETRO_PIXEL_FORMAT_XRGB8888, convert_libretro_frame_to_rgba, nes_mask_to_retropad_mask,
    };

    // 1. XRGB8888 2x2 with padded pitch (12 bytes per row instead of 8)
    let px = |r: u8, g: u8, b: u8| -> [u8; 4] {
        (((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).to_ne_bytes()
    };
    let mut buf = Vec::new();
    buf.extend_from_slice(&px(255, 0, 0));
    buf.extend_from_slice(&px(0, 255, 0));
    buf.extend_from_slice(&[0u8; 4]); // pitch padding
    buf.extend_from_slice(&px(0, 0, 255));
    buf.extend_from_slice(&px(255, 255, 0));
    buf.extend_from_slice(&[0u8; 4]); // pitch padding

    let (w, h, rgba) =
        convert_libretro_frame_to_rgba(&buf, 2, 2, 12, RETRO_PIXEL_FORMAT_XRGB8888, 0).unwrap();
    assert_eq!((w, h), (2, 2));
    assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&rgba[4..8], &[0, 255, 0, 255]);
    assert_eq!(&rgba[8..12], &[0, 0, 255, 255]);
    assert_eq!(&rgba[12..16], &[255, 255, 0, 255]);

    // 90° CCW rotation on 2x1 -> 1x2
    let (rw, rh, rot) =
        convert_libretro_frame_to_rgba(&buf[..8], 2, 1, 8, RETRO_PIXEL_FORMAT_XRGB8888, 1).unwrap();
    assert_eq!((rw, rh), (1, 2));
    assert_eq!(&rot[0..4], &[0, 255, 0, 255]);
    assert_eq!(&rot[4..8], &[255, 0, 0, 255]);

    // 2. RGB565 pure red (0xF800) + pure green (0x07E0)
    let mut buf565 = Vec::new();
    buf565.extend_from_slice(&0xF800u16.to_ne_bytes());
    buf565.extend_from_slice(&0x07E0u16.to_ne_bytes());
    let (_, _, rgba565) =
        convert_libretro_frame_to_rgba(&buf565, 2, 1, 4, RETRO_PIXEL_FORMAT_RGB565, 0).unwrap();
    assert_eq!(&rgba565[0..4], &[255, 0, 0, 255]);
    assert_eq!(&rgba565[4..8], &[0, 255, 0, 255]);

    // 3. 0RGB1555 pure blue (0x001F)
    let b1555 = 0x001Fu16.to_ne_bytes();
    let (_, _, rgba1555) =
        convert_libretro_frame_to_rgba(&b1555, 1, 1, 2, RETRO_PIXEL_FORMAT_0RGB1555, 0).unwrap();
    assert_eq!(&rgba1555[0..4], &[0, 0, 255, 255]);

    // 4. Audio resampler: 48 kHz stereo (480 frames = 10ms) -> ~441 mono samples at 44.1 kHz
    let mut resampler = MonoAudioResampler::new(48_000.0, 44_100.0);
    let stereo = vec![16384i16; 480 * 2];
    let mut out = Vec::new();
    resampler.push_stereo_i16(&stereo, &mut out);
    assert!((438..=444).contains(&out.len()), "unexpected resampled count {}", out.len());
    assert!((out[10] - 0.5).abs() < 0.02);

    // 5. RetroPad mapping: B(J)->bit0, Y(U)->bit1, Coin->Select(bit2), Start->bit3, A(K)->bit8, X(I)->bit9
    let mapped = nes_mask_to_retropad_mask(
        NesButton::B.mask()
            | NesButton::A.mask()
            | NesButton::Y.mask()
            | NesButton::X.mask()
            | NesButton::Coin.mask()
            | NesButton::Start.mask(),
    );
    assert_ne!(mapped & (1 << 0), 0); // RetroPad B (Arcade A)
    assert_ne!(mapped & (1 << 8), 0); // RetroPad A (Arcade B)
    assert_ne!(mapped & (1 << 1), 0); // RetroPad Y (Arcade C)
    assert_ne!(mapped & (1 << 9), 0); // RetroPad X (Arcade D)
    assert_ne!(mapped & (1 << 2), 0); // RetroPad Select (Coin)
    assert_ne!(mapped & (1 << 3), 0); // RetroPad Start
}

#[test]
fn libretro_core_resolution_priority_and_arcade_library_skips_bios_zips() {
    use crate::libretro::{platform_fbneo_filename, resolve_core_path_from};

    let tmp = unique_temp_dir("arcade_core_and_lib");
    let fname = platform_fbneo_filename();

    let env_dir = tmp.join("env_core");
    let exe_dir = tmp.join("exe_dir");
    let home_dir = tmp.join("home_cores");
    std::fs::create_dir_all(&env_dir).unwrap();
    std::fs::create_dir_all(exe_dir.join("cores")).unwrap();
    std::fs::create_dir_all(&home_dir).unwrap();

    let home_core = home_dir.join(fname);
    let exe_core = exe_dir.join("cores").join(fname);
    let env_core = env_dir.join(fname);
    std::fs::write(&home_core, b"dummy").unwrap();
    assert_eq!(
        resolve_core_path_from(None, Some(&exe_dir), Some(&home_dir), &[], fname),
        Some(home_core.clone())
    );
    std::fs::write(&exe_core, b"dummy").unwrap();
    assert_eq!(
        resolve_core_path_from(None, Some(&exe_dir), Some(&home_dir), &[], fname),
        Some(exe_core.clone())
    );
    std::fs::write(&env_core, b"dummy").unwrap();
    assert_eq!(
        resolve_core_path_from(Some(&env_dir), Some(&exe_dir), Some(&home_dir), &[], fname),
        Some(env_core.clone())
    );

    // Arcade directory with BIOS files (`neogeo.zip`, `pgm.zip`) + real game zips (`kof97.zip`, `kovplus.zip`, `dino.zip`)
    let arcade_dir = tmp.join("arcade");
    let save_root = tmp.join("saves");
    std::fs::create_dir_all(&arcade_dir).unwrap();
    let write_zip = |name: &str, inner_file: &str| {
        let p = arcade_dir.join(name);
        let f = std::fs::File::create(&p).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file(inner_file, zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(&[0x42; 64]).unwrap();
        zw.finish().unwrap();
    };
    write_zip("neogeo.zip", "sp-s2.sp1");
    write_zip("pgm.zip", "pgm_t01s.rom");
    write_zip("kof97.zip", "232-p1.p1");
    write_zip("kovplus.zip", "kovplus_v119.rom");
    write_zip("dino.zip", "cde_23a.8f");

    let console = NesConsole::new_headless_with_save_dir(save_root.clone());
    let lib = console.set_library_dir(&arcade_dir).unwrap();
    assert!(lib.arcade_dir.is_some());
    assert_eq!(lib.roms.len(), 3, "BIOS zips must be excluded: {:?}", lib.roms);
    assert!(lib.roms.iter().all(|r| r.system == "arcade"));
    assert!(lib.roms.iter().any(|r| r.name.contains("拳皇 97")));
    assert!(lib.roms.iter().any(|r| r.name.contains("三国战纪·风云再起")));
    assert!(lib.roms.iter().any(|r| r.name.contains("恐龙快打")));

    // Attempting to directly load a BIOS zip returns a clear explanation
    let bios_err = console.load_rom_path(&arcade_dir.join("neogeo.zip")).unwrap_err();
    assert!(bios_err.to_string().contains("BIOS"));

    // Persistence of `arcade_dir` in library.json across restart
    let console2 = NesConsole::new_headless_with_save_dir(save_root);
    let restored = console2.library_snapshot();
    assert!(restored.arcade_dir.is_some());
    assert_eq!(restored.roms.len(), 3);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn arcade_68000_ram_auto_facing_and_mirrored_special_macros() {
    use crate::arcade_macros::{build_arcade_macro_queue, detect_p1_facing_right_from_ram};

    // Simulate 64 KiB Neo Geo 68000 work RAM with P1 on left (0x0080) and P2 on right (0x0180)
    let mut ram = vec![0u8; 0x10000];
    ram[0x8118..0x811A].copy_from_slice(&0x0080u16.to_be_bytes());
    ram[0x8318..0x831A].copy_from_slice(&0x0180u16.to_be_bytes());
    assert_eq!(detect_p1_facing_right_from_ram("拳皇 97 (kof97)", &ram), Some(true));

    // Jump cross-up: P1 is now to the right of P2 -> auto-mirror facing left!
    ram[0x8118..0x811A].copy_from_slice(&0x01A0u16.to_be_bytes());
    ram[0x8318..0x831A].copy_from_slice(&0x00A0u16.to_be_bytes());
    assert_eq!(detect_p1_facing_right_from_ram("kof98", &ram), Some(false));

    // Byte-swapped 16-bit LE buffer layout also detected accurately
    ram[0x8118..0x811A].copy_from_slice(&0x0070u16.to_le_bytes());
    ram[0x8318..0x831A].copy_from_slice(&0x0140u16.to_le_bytes());
    assert_eq!(detect_p1_facing_right_from_ram("kof2002", &ram), Some(true));

    // Verify mirrored Maiden Masher (八稚女) finishes with Back + A + C
    let q_right = build_arcade_macro_queue("kof_maiden", true).unwrap();
    let q_left = build_arcade_macro_queue("kof_maiden", false).unwrap();
    let last_r = q_right.last().unwrap().0;
    let last_l = q_left.last().unwrap().0;
    assert_ne!(last_r & NesButton::Left.mask(), 0);
    assert_ne!(last_l & NesButton::Right.mask(), 0);
    assert_ne!(last_r & NesButton::B.mask(), 0); // Arcade A
    assert_ne!(last_r & NesButton::Y.mask(), 0); // Arcade C

    // Verify KOV burst (A+B) and Coin
    let burst = build_arcade_macro_queue("kov_burst", true).unwrap();
    assert_eq!(burst[0].0, NesButton::B.mask() | NesButton::A.mask());
    let coin = build_arcade_macro_queue("arcade_coin", true).unwrap();
    assert_ne!(coin[0].0 & NesButton::Coin.mask(), 0);
}

#[test]
fn live_fbneo_core_smoke_test_when_rom_provided() {
    let Ok(rom_path) = std::env::var("QUICKAGENT_LIVE_ARCADE_ROM") else {
        return;
    };
    let console = NesConsole::new_headless_for_test();
    let snap = console
        .load_rom_path(Path::new(&rom_path))
        .expect("load real arcade ROM with fbneo_libretro");
    assert!(snap.loaded);
    assert_eq!(snap.system, "arcade");

    // Step 90 frames (1.5s) to get past board POST / boot sequence
    let _ = console.step_frames_sync(90).expect("step 90 arcade frames");
    let (_, w, h, rgba) = console.latest_frame_rgba();
    assert!(w >= 160 && h >= 160, "unexpected arcade frame dims {w}x{h}");
    assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
    let non_black = rgba
        .chunks_exact(4)
        .filter(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
        .count();
    assert!(
        non_black > 500,
        "expected visible arcade pixels from FBNeo ({w}x{h}), got only {non_black}"
    );
    if let Ok(out_png) = std::env::var("QUICKAGENT_LIVE_ARCADE_OUT_PNG") {
        let png = console.render_frame_png().expect("encode arcade PNG");
        std::fs::write(&out_png, &png).expect("write arcade PNG");
    }

    // Test Coin macro (`arcade_coin`) runs cleanly through RetroPad Select
    let _ = console
        .apply_action(json!({ "action": "macro", "name": "arcade_coin" }))
        .expect("trigger arcade_coin macro");
    let _ = console.step_frames_sync(12).expect("step after coin");

    // Save state -> step 10 frames -> load state
    let saved = console
        .apply_action(json!({ "action": "save_state", "slot": 0 }))
        .expect("save arcade state");
    assert_eq!(saved["save_slots"][0], true);
    let _ = console.step_frames_sync(10).unwrap();
    let _ = console
        .apply_action(json!({ "action": "load_state", "slot": 0 }))
        .expect("load arcade state");

    // Enable xBRZ 4x and verify 4x dimensions
    let _ = console
        .apply_action(json!({ "action": "set_options", "filter": "xbrz4x" }))
        .expect("enable xbrz4x on arcade");
    let (_, xw, xh, _) = console.latest_frame_rgba();
    assert_eq!((xw, xh), (w * 4, h * 4));
    let _ = console.unload();
}

#[test]
fn streaming_rom_hash_matches_in_memory_key_and_failed_arcade_load_cleans_state() {
    use crate::libretro::path_for_c_libretro;
    use crate::saves::{RomSaveStore, rom_save_key, rom_save_key_from_path};

    let tmp = unique_temp_dir("streaming_and_zombie");

    // 1. Multi-chunk (> 64 KiB) streaming FNV-1a hash must match in-memory `rom_save_key` byte-for-byte
    let payload: Vec<u8> = (0..(150 * 1024)).map(|i| ((i * 31 + 17) & 0xFF) as u8).collect();
    let big_file = tmp.join("big_arcade.zip");
    std::fs::write(&big_file, &payload).unwrap();
    let (stream_key, stream_size) = rom_save_key_from_path(&big_file).unwrap();
    assert_eq!(stream_key, rom_save_key(false, &payload));
    assert_eq!(stream_size, payload.len() as u64);
    let store_a = RomSaveStore::new(&tmp.join("saves"), false, &payload);
    let store_b = RomSaveStore::from_path(&tmp.join("saves"), &big_file).unwrap();
    assert_eq!(store_a.dir(), store_b.dir());

    // 2. Verbatim prefix stripping & native separator normalization for C libretro paths
    let cleaned = path_for_c_libretro(Path::new(r"\\?\D:\arcade\kof97.zip"));
    assert!(!cleaned.starts_with(r"\\?\"));
    #[cfg(windows)]
    {
        let win_slash = path_for_c_libretro(Path::new("D:/arcade/dino.zip"));
        assert_eq!(win_slash, r"D:\arcade\dino.zip");
    }

    // 3. Failed arcade load after a running FC game must NEVER leave a half-zombie state
    let fake_rom = tmp.join("kof97.zip");
    std::fs::write(&fake_rom, b"not-a-valid-rom").unwrap();
    let corrupt_core = tmp.join("corrupt_fbneo.so");
    std::fs::write(&corrupt_core, b"not-a-valid-shared-library").unwrap();

    let console = NesConsole::new_headless_for_test();
    let demo = console.load_demo().unwrap();
    assert!(demo.loaded);
    assert!(
        console
            .load_arcade_rom_with_core("拳皇 97", fake_rom.to_string_lossy().into_owned(), &corrupt_core)
            .is_err()
    );
    let after = console.snapshot();
    assert!(!after.loaded, "failed arcade load must clear `loaded` flag");
    assert!(after.rom_name.is_empty(), "failed arcade load must clear stale `rom_name`");
    assert!(after.rom_path.is_none());
    assert!(!after.is_demo);

    // 4. `path_for_c_libretro_cstring` produces valid CStrings for ASCII, verbatim, and CJK paths
    use crate::libretro::path_for_c_libretro_cstring;
    let c_ascii = path_for_c_libretro_cstring(Path::new(r"\\?\D:\arcade\kof97.zip")).unwrap();
    assert!(!c_ascii.to_bytes().is_empty());
    let c_cjk = path_for_c_libretro_cstring(Path::new("D:/街机游戏/kof97.zip")).unwrap();
    assert!(!c_cjk.to_bytes().is_empty());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn netplay_save_load_preserves_host_room_and_routes_macros_and_taps_by_seat() {
    use std::time::Duration;

    let host = NesConsole::new_headless_for_test();
    let _ = host.load_demo().unwrap();
    let _ = host.step_frames_sync(4).unwrap();

    let started = host
        .apply_action(json!({ "action": "netplay_start", "port": 0, "pin": "2468" }))
        .expect("start host room");
    let port = started["netplay"]["port"].as_u64().unwrap() as u16;
    let addr = format!("127.0.0.1:{port}");

    // Connect guest -> auto-assigned 2P
    let guest = NesConsole::new_headless_for_test();
    let _ = guest
        .apply_action(json!({ "action": "netplay_join", "addr": addr, "pin": "2468", "name": "访客2P" }))
        .expect("guest join");
    let mut connected = false;
    for _ in 0..80 {
        if guest.snapshot().netplay.connection_state == "connected" {
            connected = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(connected, "guest failed to connect");
    assert_eq!(guest.snapshot().netplay.my_seat, 2);

    // 1. Host save_state / load_state / flush_sram MUST preserve netplay.mode == "host" and peers!
    let saved = host
        .apply_action(json!({ "action": "save_state", "slot": 0 }))
        .expect("host save_state");
    assert_eq!(saved["netplay"]["mode"], "host");
    assert_eq!(saved["netplay"]["port"], port);
    assert_eq!(saved["netplay"]["peers"].as_array().map(Vec::len), Some(1));

    let loaded = host
        .apply_action(json!({ "action": "load_state", "slot": 0 }))
        .expect("host load_state");
    assert_eq!(loaded["netplay"]["mode"], "host");
    assert_eq!(loaded["netplay"]["port"], port);
    assert_eq!(loaded["netplay"]["peers"].as_array().map(Vec::len), Some(1));

    let flushed = host
        .apply_action(json!({ "action": "flush_sram" }))
        .expect("host flush_sram");
    assert_eq!(flushed["netplay"]["mode"], "host");

    // 2. Guest triggers macro ("hurricane" -> starts with A|B) -> must route to Host 2P, NOT fail!
    let ab = NesButton::A.mask() | NesButton::B.mask();
    let _ = guest
        .apply_action(json!({ "action": "macro", "name": "hurricane" }))
        .expect("guest trigger_macro");
    let mut guest_macro_hit = false;
    for _ in 0..60 {
        let s = host.snapshot();
        if (s.p2_mask & ab) == ab && (s.p1_mask & ab) == 0 {
            guest_macro_hit = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(guest_macro_hit, "guest macro must route to host 2P mask: {:?}", host.snapshot());

    // Step through macro so 2P clears, then verify Guest timed tap (`press`) routes to Host 2P
    let _ = host.step_frames_sync(40).unwrap();
    let _ = guest
        .apply_action(json!({ "action": "press", "player": 1, "mask": NesButton::Start.mask(), "frames": 8 }))
        .expect("guest press");
    let mut guest_tap_hit = false;
    for _ in 0..60 {
        let s = host.snapshot();
        if (s.p2_mask & NesButton::Start.mask()) != 0 {
            guest_tap_hit = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(guest_tap_hit, "guest tap press must route to host 2P: {:?}", host.snapshot());
    let _ = host.step_frames_sync(12).unwrap();

    // 3. Host swaps to 2P (guest becomes 1P) -> Host macro must now target 2P, NOT hijack 1P!
    let _ = host
        .apply_action(json!({ "action": "netplay_assign_seat", "target": "host", "seat": 2 }))
        .expect("host swap to 2P");
    let host_snap = host
        .trigger_macro("hurricane")
        .expect("host trigger_macro after swap");
    assert_eq!(host_snap.p2_mask & ab, ab, "host on 2P should emit macro on p2_mask");
    assert_eq!(host_snap.p1_mask & ab, 0, "host on 2P must not hijack p1_mask");

    let _ = guest.apply_action(json!({ "action": "netplay_leave" })).unwrap();
    let _ = host.apply_action(json!({ "action": "netplay_stop" })).unwrap();
}

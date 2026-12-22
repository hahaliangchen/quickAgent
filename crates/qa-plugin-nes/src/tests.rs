use serde_json::json;

use crate::console::NesConsole;
use crate::model::{NES_HEIGHT, NES_RGBA_LEN, NES_WIDTH, NesButton};

#[test]
fn demo_rom_boots_renders_colorful_frame_and_responds_to_p1_p2_and_save_states() {
    let console = NesConsole::new_headless_for_test();
    let snap = console.load_demo().expect("load built-in 6502 demo ROM");
    assert!(snap.loaded);
    assert!(snap.is_demo);

    // Step 15 frames and verify frame buffer is non-blank colorful RGBA
    let _ = console.step_frames_sync(15).unwrap();
    let (_, frame_a) = console.latest_frame_rgba();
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
    let (_, frame_moved) = console.latest_frame_rgba();
    assert_ne!(
        frame_a.as_slice(),
        frame_moved.as_slice(),
        "P1/P2 inputs and animated stars must mutate the NES screen"
    );

    // Load instant state slot 0 -> restores cleanly
    let loaded = console
        .apply_action(json!({ "action": "load_state", "slot": 0 }))
        .unwrap();
    assert_eq!(loaded["loaded"], true);

    // Switch NTSC CRT filter vs Pixellate cleanly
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

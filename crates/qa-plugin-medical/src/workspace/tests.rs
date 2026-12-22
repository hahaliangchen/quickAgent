use std::path::Path;

use serde_json::json;
use tempfile::tempdir;

use super::*;

#[test]
fn phantom_dicom_roundtrip_measure_and_anonymize() {
    let tmp = tempdir().unwrap();
    let ws = MedicalWorkspace::new();
    let snap = ws.load_demo_phantom(tmp.path()).unwrap();
    assert_eq!(snap.studies.len(), 1);
    assert_eq!(snap.studies[0].series.len(), 2);
    assert_eq!(snap.layout, LayoutMode::SideBySide);
    assert_eq!(snap.viewports[0].slice_count, 24);
    assert_eq!(snap.viewports[0].slice_index, 11);
    assert_eq!(snap.viewports[0].window_preset, "lung");

    let p_nodule = ws
        .apply_action(json!({"action": "probe_hu", "viewport": 0, "x": 88, "y": 112}))
        .unwrap();
    let p_lung = ws
        .apply_action(json!({"action": "probe_hu", "viewport": 0, "x": 65, "y": 125}))
        .unwrap();
    let p_spine = ws
        .apply_action(json!({"action": "probe_hu", "viewport": 0, "x": 128, "y": 176}))
        .unwrap();
    assert!(p_nodule["hu"].as_f64().unwrap() > -50.0, "nodule HU={p_nodule}");
    assert!(p_lung["hu"].as_f64().unwrap() < -650.0, "lung HU={p_lung}");
    assert!(p_spine["hu"].as_f64().unwrap() > 200.0, "spine HU={p_spine}");

    let recist = ws
        .apply_action(json!({
            "action": "measure",
            "viewport": 0,
            "kind": "recist",
            "label": "RUL nodule",
            "points": [[83.5, 112.0], [92.5, 112.0], [88.0, 108.0], [88.0, 116.0]]
        }))
        .unwrap();
    let l1 = recist["annotation"]["length_mm"].as_f64().unwrap();
    assert!((l1 - 12.15).abs() < 0.2, "expected ~12.15mm, got {l1}");

    let roi = ws
        .apply_action(json!({
            "action": "measure",
            "viewport": 0,
            "kind": "roi_ellipse",
            "points": [[84.0, 108.0], [92.0, 116.0]]
        }))
        .unwrap();
    assert!(roi["annotation"]["roi_stats"]["pixel_count"].as_u64().unwrap() > 20);
    assert!(roi["annotation"]["roi_stats"]["area_mm2"].as_f64().unwrap() > 30.0);

    let vp_png = ws.render_viewport_png(0, 512, 512, true).unwrap();
    assert!(vp_png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let (mon_png, mw, mh, _) = ws.render_ai_capture_png("windows", Some(0), None, 256).unwrap();
    assert!(mon_png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(mw > 500 && mh > 500);

    let anon_dir = tmp.path().join("anon_out");
    let exp = ws
        .apply_action(json!({
            "action": "anonymize_export",
            "series_id": "S01",
            "output_dir": anon_dir.to_string_lossy(),
            "patient_alias": "CASE-007"
        }))
        .unwrap();
    assert_eq!(exp["count"].as_u64().unwrap(), 24);
    let first_anon = anon_dir.join("CASE-007_S01_0001.dcm");
    let tags = dicom_io::inspect_tags(&first_anon, Some("Patient"), false).unwrap();
    assert!(tags.iter().any(|t| t.keyword == "PatientName" && t.value == "CASE-007"));
    assert!(!tags.iter().any(|t| t.value.contains("CHEST_PHANTOM")));
}

#[test]
fn clean_path_strips_windows_verbatim_prefix() {
    let p = Path::new(r"\\?\C:\Medical\CT\slice01.dcm");
    assert_eq!(clean_path_display(p), "C:/Medical/CT/slice01.dcm");
    let unc = Path::new(r"\\?\UNC\pacs\share\study");
    assert_eq!(clean_path_display(unc), "//pacs/share/study");
}

#[test]
fn quad_mpr_slab_and_3d_volume_rendering_with_axial_annotations() {
    let tmp = tempdir().unwrap();
    let ws = MedicalWorkspace::new();
    ws.load_demo_phantom(tmp.path()).unwrap();

    // Add a ruler annotation on Axial slice 12 before enabling MIP + Crosshair
    ws.apply_action(json!({
        "action": "measure",
        "viewport": 0,
        "kind": "ruler",
        "points": [[80.0, 112.0], [96.0, 112.0]]
    }))
    .unwrap();

    let quad = ws
        .apply_action(json!({ "action": "set_mpr", "quad_mpr_3d": true }))
        .unwrap();
    assert_eq!(quad["layout"], "grid2x2");
    assert_eq!(quad["viewports"][0]["view_mode"], "axial");
    assert_eq!(quad["viewports"][1]["view_mode"], "coronal");
    assert_eq!(quad["viewports"][2]["view_mode"], "sagittal");
    assert_eq!(quad["viewports"][3]["view_mode"], "volume3d");

    // Verify Axial MIP+Crosshair renders WITH the ruler overlay distinct from annotations-off
    ws.apply_action(json!({
        "action": "goto_slice",
        "viewport": 0,
        "slice": 12,
        "no_sync": true
    }))
    .unwrap();
    ws.apply_action(json!({
        "action": "set_slab",
        "viewport": 0,
        "slab_mode": "mip",
        "slab_thickness_mm": 10.0
    }))
    .unwrap();
    let with_ann = ws.render_viewport_png(0, 256, 256, false).unwrap();
    ws.apply_action(json!({ "action": "set_options", "show_annotations": false }))
        .unwrap();
    let without_ann = ws.render_viewport_png(0, 256, 256, false).unwrap();
    assert_ne!(
        with_ann, without_ann,
        "Axial MIP/Crosshair view must still overlay vector annotations when enabled"
    );

    // 3D Bone vs 3D Airways + Clip
    let bone_png = ws.render_viewport_png(3, 256, 256, false).unwrap();
    ws.apply_action(json!({
        "action": "set_3d",
        "viewport": 3,
        "preset": "airways",
        "yaw_deg": 40.0,
        "pitch_deg": -15.0,
        "clip": 0.25
    }))
    .unwrap();
    let air_png = ws.render_viewport_png(3, 256, 256, false).unwrap();
    assert_ne!(bone_png, air_png);

    // Series thumbnail
    let thumb = ws.render_series_thumbnail_png("S01", 96).unwrap();
    assert!(thumb.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Invert + Black-BG lock keeps Sagittal exterior darkroom black (zero blinding white border!)
    ws.apply_action(json!({
        "action": "set_transform",
        "viewport": 2,
        "invert": true,
        "black_bg_lock": true,
        "toggle_lesion_enhance": true
    }))
    .unwrap();
    let sag_png = ws.render_viewport_png(2, 256, 256, false).unwrap();
    let sag_img = image::load_from_memory(&sag_png).unwrap().to_rgba8();
    let corner = sag_img.get_pixel(4, 128);
    assert!(
        corner[0] < 20 && corner[1] < 20 && corner[2] < 20,
        "inverted sagittal exterior must stay darkroom black, got {:?}",
        corner
    );

    // Freehand loop markup on Sagittal plane renders onto Sagittal viewport
    ws.apply_action(json!({ "action": "set_options", "show_annotations": true }))
        .unwrap();
    ws.apply_action(json!({
        "action": "annotate",
        "viewport": 2,
        "kind": "freehand_loop",
        "normalized": true,
        "color": "#f43f5e",
        "label": "Lesion",
        "points": [[0.42, 0.42], [0.58, 0.42], [0.58, 0.58], [0.42, 0.58]]
    }))
    .unwrap();
    let sag_marked = ws.render_viewport_png(2, 256, 256, false).unwrap();
    assert_ne!(
        sag_png, sag_marked,
        "Sagittal freehand_loop annotation must visibly render on Sagittal plane"
    );
}

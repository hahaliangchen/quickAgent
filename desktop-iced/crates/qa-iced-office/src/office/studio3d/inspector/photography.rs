//! Round 4 surface extensions (glass transmission/IOR, brushed anisotropy, fabric sheen, UV
//! transform/unwrap, shared materials) and photography/export controls (AgX, exposure, lens DoF, 4K).

use super::{
    Message, Palette, Studio3DMessage, Studio3DState, edit, flat_surface, mini_btn, mono_font,
    rgba, section_title, ui_font,
};
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Element, Length};
use qa_3d_core::{Edit, ExportBackground, LightingPreset, SceneNode, ToneMapping, UvProjection};

pub(super) fn surface_card<'a>(
    st: &'a Studio3DState,
    node: &'a SceneNode,
    p: Palette,
) -> Element<'a, Message> {
    let m = &node.material;
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    let step_row = |label: String, dec: Edit, inc: Edit| {
        row![
            text(label).size(10.5).font(mono_font()).color(ink2),
            space::horizontal(),
            mini_btn("−", false, p, edit(dec)),
            mini_btn("+", false, p, edit(inc)),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
    };

    let mut body = column![
        section_title("高级表面 · 玻璃 / 各向异性 / 布料 / UV", p),
        step_row(
            format!("透射 {:.2}  IOR {:.2}", m.transmission, m.ior),
            Edit::UpdateMaterial {
                uv_scale: None,
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: Some((m.transmission - 0.15).clamp(0.0, 1.0)),
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: None,
                sheen_tint: None,
                emissive: None,
            },
            Edit::UpdateMaterial {
                uv_scale: None,
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: Some((m.transmission + 0.15).clamp(0.0, 1.0)),
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: None,
                sheen_tint: None,
                emissive: None,
            },
        ),
        step_row(
            format!("各向异性 {:.2}", m.anisotropy),
            Edit::UpdateMaterial {
                uv_scale: None,
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: Some((m.anisotropy - 0.2).clamp(-1.0, 1.0)),
                anisotropy_rotation_deg: None,
                sheen: None,
                sheen_tint: None,
                emissive: None,
            },
            Edit::UpdateMaterial {
                uv_scale: None,
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: Some((m.anisotropy + 0.2).clamp(-1.0, 1.0)),
                anisotropy_rotation_deg: None,
                sheen: None,
                sheen_tint: None,
                emissive: None,
            },
        ),
        step_row(
            format!("布料绒光 {:.2}", m.sheen),
            Edit::UpdateMaterial {
                uv_scale: None,
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: Some((m.sheen - 0.15).clamp(0.0, 1.0)),
                sheen_tint: None,
                emissive: None,
            },
            Edit::UpdateMaterial {
                uv_scale: None,
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: Some((m.sheen + 0.15).clamp(0.0, 1.0)),
                sheen_tint: None,
                emissive: None,
            },
        ),
        step_row(
            format!("UV 比例 {:.2} · 旋转 {:.0}°", m.uv_scale, m.uv_rotation_deg),
            Edit::UpdateMaterial {
                uv_scale: Some((m.uv_scale * 0.8).clamp(0.05, 100.0)),
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: None,
                sheen_tint: None,
                emissive: None,
            },
            Edit::UpdateMaterial {
                uv_scale: Some((m.uv_scale * 1.25).clamp(0.05, 100.0)),
                uv_offset: None,
                uv_rotation_deg: None,
                transmission: None,
                ior: None,
                anisotropy: None,
                anisotropy_rotation_deg: None,
                sheen: None,
                sheen_tint: None,
                emissive: None,
            },
        ),
        row![
            mini_btn(
                "盒投影 UV",
                false,
                p,
                edit(Edit::UnwrapUv {
                    mode: UvProjection::Box,
                    scale: 1.0,
                }),
            ),
            mini_btn(
                "圆柱 UV",
                false,
                p,
                edit(Edit::UnwrapUv {
                    mode: UvProjection::Cylindrical,
                    scale: 1.0,
                }),
            ),
            mini_btn(
                "存为共享材质",
                node.material_slot.is_some(),
                p,
                edit(Edit::SaveSharedMaterial {
                    name: node
                        .material_slot
                        .clone()
                        .unwrap_or_else(|| node.name.clone()),
                }),
            ),
        ]
        .spacing(4),
    ]
    .spacing(6);

    if let Some(slot) = node.material_slot.as_deref() {
        body = body.push(
            row![
                text(format!("共享槽：{slot}"))
                    .size(10.2)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
                space::horizontal(),
                mini_btn(
                    "同步同槽",
                    false,
                    p,
                    edit(Edit::SyncSharedMaterial {
                        name: slot.to_owned(),
                    }),
                ),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );
    } else if !st.scene.shared_materials.is_empty() {
        let mut slots = row![].spacing(4);
        for key in st.scene.shared_materials.keys().take(4) {
            slots = slots.push(mini_btn(
                key,
                false,
                p,
                edit(Edit::AssignSharedMaterial { name: key.clone() }),
            ));
        }
        body = body.push(slots.wrap());
    }

    container(body)
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
        .into()
}

pub(super) fn camera_export_card<'a>(st: &'a Studio3DState, p: Palette) -> Element<'a, Message> {
    let scene = &st.scene;
    let cam = scene.camera;
    let ink2 = rgba(p.ink_2);
    let act = |m| Message::Studio3D(m);

    let preset_row = row![
        mini_btn(
            "日光工位",
            scene.rect_light.is_none(),
            p,
            edit(Edit::SetLightingPreset {
                preset: LightingPreset::Daylight,
            }),
        ),
        mini_btn(
            "棚拍柔光",
            scene.rect_light.is_some(),
            p,
            edit(Edit::SetLightingPreset {
                preset: LightingPreset::Studio,
            }),
        ),
    ]
    .spacing(6);

    let tm_row = row![
        mini_btn(
            "ACES",
            scene.tone_mapping == ToneMapping::Aces,
            p,
            edit(Edit::SetToneMapping {
                mode: ToneMapping::Aces,
            }),
        ),
        mini_btn(
            "AgX",
            scene.tone_mapping == ToneMapping::Agx,
            p,
            edit(Edit::SetToneMapping {
                mode: ToneMapping::Agx,
            }),
        ),
        mini_btn(
            "中性",
            scene.tone_mapping == ToneMapping::Neutral,
            p,
            edit(Edit::SetToneMapping {
                mode: ToneMapping::Neutral,
            }),
        ),
    ]
    .spacing(5);

    let res_row = row![
        mini_btn(
            "1080p",
            (st.export_width, st.export_height) == (1920, 1080),
            p,
            act(Studio3DMessage::SetExportResolution(1920, 1080)),
        ),
        mini_btn(
            "4K",
            (st.export_width, st.export_height) == (3840, 2160),
            p,
            act(Studio3DMessage::SetExportResolution(3840, 2160)),
        ),
        mini_btn(
            "1:1",
            (st.export_width, st.export_height) == (2048, 2048),
            p,
            act(Studio3DMessage::SetExportResolution(2048, 2048)),
        ),
    ]
    .spacing(5);

    let smp_row = row![
        mini_btn(
            "8 采样",
            st.export_samples == 8,
            p,
            act(Studio3DMessage::SetExportSamples(8)),
        ),
        mini_btn(
            "16 采样",
            st.export_samples == 16,
            p,
            act(Studio3DMessage::SetExportSamples(16)),
        ),
        mini_btn(
            "透明底",
            st.export_background == ExportBackground::Transparent,
            p,
            act(Studio3DMessage::SetExportBackground(
                if st.export_background == ExportBackground::Transparent {
                    ExportBackground::Sky
                } else {
                    ExportBackground::Transparent
                }
            )),
        ),
    ]
    .spacing(5);

    let dof_label = if cam.f_stop <= 0.0 {
        "景深：关".to_owned()
    } else {
        format!("f/{:.1} · 对焦 {:.2}m", cam.f_stop, cam.focus_distance)
    };

    let body = column![
        section_title("摄影 · 灯光方案 / 色调 / 镜头 / 4K 出图", p),
        preset_row,
        tm_row,
        row![
            text(format!("曝光 {:+.2} EV", scene.exposure_ev))
                .size(10.5)
                .font(mono_font())
                .color(ink2),
            space::horizontal(),
            mini_btn(
                "−",
                false,
                p,
                edit(Edit::SetExposure {
                    ev: (scene.exposure_ev - 0.25).clamp(-6.0, 6.0),
                }),
            ),
            mini_btn(
                "+",
                false,
                p,
                edit(Edit::SetExposure {
                    ev: (scene.exposure_ev + 0.25).clamp(-6.0, 6.0),
                }),
            ),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
        row![
            text(format!("焦距 {:.0} mm", cam.focal_length_mm))
                .size(10.5)
                .font(mono_font())
                .color(ink2),
            space::horizontal(),
            mini_btn(
                "35mm",
                (cam.focal_length_mm - 35.0).abs() < 2.0,
                p,
                edit(Edit::SetCameraLens {
                    focal_length_mm: Some(35.0),
                    focus_distance: None,
                    f_stop: None,
                }),
            ),
            mini_btn(
                "50mm",
                (cam.focal_length_mm - 50.0).abs() < 2.0,
                p,
                edit(Edit::SetCameraLens {
                    focal_length_mm: Some(50.0),
                    focus_distance: None,
                    f_stop: None,
                }),
            ),
            mini_btn(
                "85mm",
                (cam.focal_length_mm - 85.0).abs() < 2.0,
                p,
                edit(Edit::SetCameraLens {
                    focal_length_mm: Some(85.0),
                    focus_distance: None,
                    f_stop: None,
                }),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        row![
            text(dof_label).size(10.4).font(mono_font()).color(ink2),
            space::horizontal(),
            mini_btn(
                if cam.f_stop > 0.0 { "关景深" } else { "f/2.8" },
                cam.f_stop > 0.0,
                p,
                edit(Edit::SetCameraLens {
                    focal_length_mm: None,
                    focus_distance: Some(cam.distance),
                    f_stop: Some(if cam.f_stop > 0.0 { 0.0 } else { 2.8 }),
                }),
            ),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
        text(format!(
            "出图 {}×{} · {} 采样",
            st.export_width, st.export_height, st.export_samples
        ))
        .size(10.4)
        .font(mono_font())
        .color(ink2),
        res_row,
        smp_row,
        if st.exporting_png {
            mini_btn("取消出图", true, p, act(Studio3DMessage::CancelExportPng))
        } else {
            mini_btn("渲染并导出 PNG", false, p, act(Studio3DMessage::ExportPng))
        },
        section_title("离线路径追踪 · 降噪 / EXR", p),
        row![
            mini_btn(
                "8 spp",
                st.offline_samples == 8,
                p,
                act(Studio3DMessage::SetOfflineSamples(8)),
            ),
            mini_btn(
                "16 spp",
                st.offline_samples == 16,
                p,
                act(Studio3DMessage::SetOfflineSamples(16)),
            ),
            mini_btn(
                "32 spp",
                st.offline_samples == 32,
                p,
                act(Studio3DMessage::SetOfflineSamples(32)),
            ),
        ]
        .spacing(4),
        row![
            mini_btn(
                if st.offline_denoise { "降噪: 开" } else { "降噪: 关" },
                st.offline_denoise,
                p,
                act(Studio3DMessage::ToggleOfflineDenoise),
            ),
            mini_btn(
                if st.offline_exr { "同时存 EXR" } else { "仅 PNG" },
                st.offline_exr,
                p,
                act(Studio3DMessage::ToggleOfflineExr),
            ),
        ]
        .spacing(4),
        if st.offline_rendering {
            mini_btn("取消离线追踪", true, p, act(Studio3DMessage::CancelOfflineRender))
        } else {
            mini_btn("离线路径追踪成片", false, p, act(Studio3DMessage::RenderOffline))
        },
    ]
    .spacing(6);

    container(body)
        .padding(10)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()))
        .into()
}

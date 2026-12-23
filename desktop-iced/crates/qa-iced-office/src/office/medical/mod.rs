//! Pure-Rust Medical Workbench (医学工作台) native Iced view.
//!
//! Layout:
//! - Slim top command bar (Back | Study actions | Layout 1x1/1x2/2x1/2x2 | WL/WW presets | LUT | Sync/Mask/Tags)
//! - Left tonal inspector rail (Study/Series list, Measurements & ROI HU stats, collapsible DICOM Tag viewer, PHI anonymize export)
//! - Center dark radiological stage (Tool ribbon + 1..4 synchronized viewports + live HU probe & disclaimer status bar)
//! - Right collapsible AI companion chat dock (reused automatically via `ActiveDock::Medical`)

mod viewport;

use crate::icons::material_studio_icon;
use crate::office::studio_back_button;
use crate::state::{AppRuntime, MedicalMessage, MedicalToolMode, Message};
use crate::theme::{
    Palette, borderless_input, flat_button, flat_surface, paper_scroll, rgba,
};
use crate::views::{bold_font, leaf_primary_btn, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use qa_iced_kernel::{MedicalAnnotation, MedicalSnapshot};
use serde_json::json;

use self::viewport::{lut_cn, view_viewport_cell};

pub fn view_medical_studio<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.medical_studio;
    let top_bar = view_top_bar(app, p);
    let has_study = st.snapshot.as_ref().is_some_and(|s| !s.studies.is_empty());
    let body: Element<'a, Message> = match st.snapshot.as_ref().filter(|s| !s.studies.is_empty()) {
        Some(snap) => {
            let left = view_left_rail(app, snap, p);
            let center = view_radiology_stage(app, snap, p);
            row![left, center]
                .spacing(10)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        None => view_empty_welcome(app, p),
    };

    let mut root_col = column![top_bar].spacing(8).width(Length::Fill).height(Length::Fill);
    if has_study {
        if let Some(err) = st.error.as_deref() {
            root_col = root_col.push(view_error_banner(err, p));
        } else if st.loading {
            let note = st.status.as_deref().unwrap_or("正在解析 DICOM 影像，请稍候…");
            root_col = root_col.push(view_loading_banner(note, p));
        }
    }
    root_col = root_col.push(body);

    container(root_col)
        .padding(Padding::from([10, 14]))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
        .into()
}

fn view_error_banner<'a>(err: &'a str, p: Palette) -> Element<'a, Message> {
    let red = Color::from_rgb8(220, 38, 38);
    let bg = Color::from_rgba8(239, 68, 68, 0.10);
    let border_col = Color::from_rgba8(239, 68, 68, 0.30);
    container(
        row![
            column![
                text("打不开？原因如下：")
                    .size(12.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(red),
                text(err)
                    .size(12.0)
                    .line_height(1.45)
                    .shaping(text::Shaping::Advanced)
                    .color(rgba(p.ink_1)),
            ]
            .spacing(3)
            .width(Length::Fill),
            button(
                text("关闭")
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(red),
            )
            .padding([4, 10])
            .style(flat_button(
                Color::from_rgba8(239, 68, 68, 0.14),
                Color::from_rgba8(239, 68, 68, 0.22),
                red,
                7.0.into(),
            ))
            .on_press(Message::Medical(MedicalMessage::ClearError)),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([10, 14]))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(bg.into()),
        border: Border {
            color: border_col,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn view_loading_banner<'a>(msg: &'a str, p: Palette) -> Element<'a, Message> {
    let brand_deep = rgba(p.brand_deep);
    container(
        text(msg)
            .size(12.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(brand_deep),
    )
    .padding(Padding::from([8, 14]))
    .style(move |_| flat_surface(p.brand_soft, 9.0.into()))
    .into()
}

fn pill_btn<'a>(
    label: impl Into<String>,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);
    let bg = if active { p.brand_soft } else { Color::TRANSPARENT };
    let hover = if active { p.brand_soft } else { p.bg_tint_hover };
    let fg = if active { brand_deep } else { ink2 };
    button(
        text(label.into())
            .size(11.2)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([4, 8])
    .style(flat_button(bg, hover, ink1, 7.0.into()))
    .on_press(msg)
    .into()
}

fn view_top_bar<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.medical_studio;
    let snap = st.snapshot.as_ref();
    let ink1 = rgba(p.ink_1);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let active_layout = snap.map(|s| s.layout.as_str()).unwrap_or("single");
    let active_vp = snap.and_then(|s| s.viewports.get(s.active_viewport));
    let active_preset = active_vp.map(|v| v.window_preset.as_str()).unwrap_or("");
    let active_lut = active_vp.map(|v| v.lut.as_str()).unwrap_or("grayscale");
    let active_contrast = active_vp.map(|v| v.contrast).unwrap_or(1.0);
    let active_gamma = active_vp.map(|v| v.gamma).unwrap_or(1.0);
    let active_sharpen = active_vp.map(|v| v.sharpen).unwrap_or(0.0);
    let black_bg_on = active_vp.map(|v| v.black_bg_lock).unwrap_or(true);
    let enhance_on = active_contrast > 1.05 || active_gamma > 1.05 || active_sharpen > 0.1;
    let sync_on = snap.map(|s| s.sync_scroll).unwrap_or(true);
    let mask_on = snap.map(|s| s.mask_identity).unwrap_or(false);

    let next_lut = match active_lut {
        "grayscale" => "hot_iron",
        "hot_iron" => "pet",
        "pet" => "rainbow",
        "rainbow" => "cool_blue",
        "cool_blue" => "bone_warm",
        _ => "grayscale",
    };

    let has_study = snap.is_some_and(|s| !s.studies.is_empty());
    let row1 = row![
        studio_back_button(p, Message::Medical(MedicalMessage::Exit)),
        material_studio_icon("medical", 20.0),
        text("医学工作台")
            .size(14.5)
            .font(bold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        container(
            text("辅助阅片 · DICOM")
                .size(10.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        )
        .padding([2, 7])
        .style(move |_| flat_surface(p.brand_soft, 6.0.into())),
        space::horizontal(),
        pill_btn("载入示例 CT", false, p, Message::Medical(MedicalMessage::LoadDemo)),
        pill_btn(
            if has_study { "+ 追加目录" } else { "打开目录" },
            false,
            p,
            Message::Medical(if has_study {
                MedicalMessage::PickFolderAppend
            } else {
                MedicalMessage::PickFolder
            }),
        ),
        pill_btn(
            if has_study { "+ 追加 .dcm/.zip" } else { "打开 .dcm / .zip" },
            false,
            p,
            Message::Medical(if has_study {
                MedicalMessage::PickFileAppend
            } else {
                MedicalMessage::PickFile
            }),
        ),
        text("|").size(11.0).color(ink3),
        pill_btn("1×1", active_layout == "single", p, Message::Medical(MedicalMessage::SetLayout("1x1".into()))),
        pill_btn("1×2", active_layout == "side_by_side", p, Message::Medical(MedicalMessage::SetLayout("1x2".into()))),
        pill_btn("2×1", active_layout == "stacked", p, Message::Medical(MedicalMessage::SetLayout("2x1".into()))),
        pill_btn("2×2", active_layout == "grid2x2", p, Message::Medical(MedicalMessage::SetLayout("2x2".into()))),
        pill_btn(
            "MPR+3D 四联",
            active_layout == "grid2x2"
                && snap
                    .and_then(|s| s.viewports.get(3))
                    .map(|v| v.view_mode == "volume3d")
                    .unwrap_or(false),
            p,
            Message::Medical(MedicalMessage::QuadMpr3d),
        ),
        text("|").size(11.0).color(ink3),
        pill_btn("同步滚层", sync_on, p, Message::Medical(MedicalMessage::ToggleSyncScroll)),
        pill_btn("隐私遮罩", mask_on, p, Message::Medical(MedicalMessage::ToggleMaskIdentity)),
        pill_btn("DICOM 标签", st.show_tags_drawer, p, Message::Medical(MedicalMessage::ToggleTagsDrawer)),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let row2 = row![
        text("窗宽窗位")
            .size(11.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        pill_btn("肺窗", active_preset == "lung", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "lung".into(), apply_all: false })),
        pill_btn("纵隔窗", active_preset == "mediastinum", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "mediastinum".into(), apply_all: false })),
        pill_btn("骨窗", active_preset == "bone", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "bone".into(), apply_all: false })),
        pill_btn("脑窗", active_preset == "brain", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "brain".into(), apply_all: false })),
        pill_btn("腹窗", active_preset == "abdomen", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "abdomen".into(), apply_all: false })),
        pill_btn("血管", active_preset == "vessel", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "vessel".into(), apply_all: false })),
        pill_btn("自动窗", active_preset == "auto", p, Message::Medical(MedicalMessage::SetWindowPreset { preset: "auto".into(), apply_all: false })),
        pill_btn("W-", false, p, Message::Medical(MedicalMessage::AdjustWindow { delta_center: 0.0, delta_width: -150.0 })),
        pill_btn("W+", false, p, Message::Medical(MedicalMessage::AdjustWindow { delta_center: 0.0, delta_width: 150.0 })),
        pill_btn("L-", false, p, Message::Medical(MedicalMessage::AdjustWindow { delta_center: -50.0, delta_width: 0.0 })),
        pill_btn("L+", false, p, Message::Medical(MedicalMessage::AdjustWindow { delta_center: 50.0, delta_width: 0.0 })),
        text("|").size(11.0).color(ink3),
        pill_btn(
            format!("伪彩: {}", lut_cn(active_lut)),
            active_lut != "grayscale",
            p,
            Message::Medical(MedicalMessage::SetLut(next_lut.into())),
        ),
        pill_btn(
            "病灶增强",
            enhance_on,
            p,
            Message::Medical(MedicalMessage::TransformAction(json!({"toggle_lesion_enhance": true}))),
        ),
        pill_btn(
            "对比-",
            false,
            p,
            Message::Medical(MedicalMessage::TransformAction(json!({"delta_contrast": -0.15}))),
        ),
        pill_btn(
            format!("对比 {:.0}%", active_contrast * 100.0),
            (active_contrast - 1.0).abs() > 0.05,
            p,
            Message::Medical(MedicalMessage::TransformAction(json!({"delta_contrast": 0.15}))),
        ),
        pill_btn(
            "黑底锁定",
            black_bg_on,
            p,
            Message::Medical(MedicalMessage::TransformAction(json!({"toggle_black_bg_lock": true}))),
        ),
        space::horizontal(),
        pill_btn(
            "PS 精修标注",
            false,
            p,
            Message::Medical(MedicalMessage::SendToDesignStudio),
        ),
        pill_btn("撤销", false, p, Message::Medical(MedicalMessage::Undo)),
        pill_btn("重做", false, p, Message::Medical(MedicalMessage::Redo)),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(column![row1, row2].spacing(6).width(Length::Fill))
        .padding(Padding::from([8, 10]))
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()))
        .into()
}

fn view_empty_welcome<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.medical_studio;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    let path_bar = row![
        text_input("输入本地 .dcm / .zip 影像或病例目录路径…", &st.path_input)
            .on_input(|s| Message::Medical(MedicalMessage::PathInputChanged(s)))
            .on_submit(Message::Medical(MedicalMessage::OpenPath))
            .size(12.5)
            .padding([8, 10])
            .style(borderless_input(p)),
        leaf_primary_btn(
            if st.loading { "解析中…" } else { "打开路径" },
            p,
            Message::Medical(MedicalMessage::OpenPath),
        ),
    ]
    .spacing(8)
    .width(Length::Fixed(520.0))
    .align_y(Alignment::Center);

    let mut content = column![
        material_studio_icon("medical", 52.0),
        text("医学影像工作台 (DICOM Studio)")
            .size(20.0)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        text("纯 Rust 原生 16-bit HU 阅片台 · 支持肺/纵隔/骨/脑窗实时调窗、多视口同步对比、物理毫米测距/RECIST/ROI 统计、DICOM 标签与隐私脱敏，并由侧边 AI 实时辅助操控。")
            .size(12.5)
            .line_height(1.55)
            .shaping(text::Shaping::Advanced)
            .color(ink2)
            .width(Length::Fixed(520.0)),
        row![
            leaf_primary_btn("载入双期胸部 CT 示例", p, Message::Medical(MedicalMessage::LoadDemo)),
            pill_btn("选择 DICOM 病例目录", true, p, Message::Medical(MedicalMessage::PickFolder)),
            pill_btn("选择 .dcm / .zip 文件", false, p, Message::Medical(MedicalMessage::PickFile)),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        path_bar,
    ]
    .spacing(14)
    .align_x(Alignment::Center);

    if st.loading {
        let note = st.status.as_deref().unwrap_or("正在解析 DICOM 影像，请稍候…");
        content = content.push(
            container(view_loading_banner(note, p)).width(Length::Fixed(520.0)),
        );
    }

    if let Some(err) = st.error.as_deref() {
        content = content.push(
            container(view_error_banner(err, p)).width(Length::Fixed(540.0)),
        );
    }

    content = content.push(
        text("定位说明：本工作台仅用于辅助阅片、测量与资料整理，不替代临床医生的最终诊断。")
            .size(11.0)
            .shaping(text::Shaping::Advanced)
            .color(ink3),
    );

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn view_left_rail<'a>(
    app: &'a AppRuntime,
    snap: &'a MedicalSnapshot,
    p: Palette,
) -> Element<'a, Message> {
    let st = &app.medical_studio;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let mut rail_col = column![].spacing(10).width(Length::Fill);

    // 1. Studies & Series browser
    rail_col = rail_col.push(
        row![
            text("病例与序列")
                .size(12.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            space::horizontal(),
            container(
                text(format!("{} 份病例", snap.studies.len()))
                    .size(10.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([2, 6])
            .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    let active_sid = snap
        .viewports
        .get(snap.active_viewport)
        .and_then(|v| v.series_id.as_deref());

    for (s_idx, study) in snap.studies.iter().enumerate() {
        let uid_close = study.study_uid.clone();
        let study_header = row![
            column![
                text(if study.patient_id.is_empty() {
                    format!("#{} {}", s_idx + 1, study.patient_name)
                } else {
                    format!("#{} {} · {}", s_idx + 1, study.patient_name, study.patient_id)
                })
                .size(11.8)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
                text(format!("{} {}", study.study_description, study.study_date))
                    .size(10.2)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .spacing(2)
            .width(Length::Fill),
            button(
                text("×")
                    .size(12.5)
                    .font(bold_font())
                    .color(ink3),
            )
            .padding([2, 6])
            .style(flat_button(
                Color::TRANSPARENT,
                Color::from_rgba8(239, 68, 68, 0.14),
                Color::from_rgb8(220, 38, 38),
                6.0.into(),
            ))
            .on_press(Message::Medical(MedicalMessage::CloseStudy(uid_close))),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        rail_col = rail_col.push(study_header);

        for series in &study.series {
            let selected = active_sid == Some(series.series_id.as_str());
            let bg = if selected { p.brand_soft } else { p.bg_tint_solid };
            let thumb: Element<'a, Message> = if let Some(handle) =
                st.series_thumbs.get(&series.series_id)
            {
                container(
                    iced::widget::image(handle.clone())
                        .width(Length::Fixed(42.0))
                        .height(Length::Fixed(42.0))
                        .content_fit(iced::ContentFit::Cover),
                )
                .width(Length::Fixed(44.0))
                .height(Length::Fixed(44.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(|_| flat_surface(Color::from_rgb8(6, 9, 13), 6.0.into()))
                .into()
            } else {
                container(
                    text(series.modality.clone())
                        .size(10.5)
                        .font(bold_font())
                        .color(Color::from_rgb8(167, 243, 208)),
                )
                .width(Length::Fixed(44.0))
                .height(Length::Fixed(44.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(|_| flat_surface(Color::from_rgb8(13, 18, 26), 6.0.into()))
                .into()
            };
            let info_col = column![
                row![
                    container(
                        text(series.modality.clone())
                            .size(9.8)
                            .font(bold_font())
                            .color(brand_deep),
                    )
                    .padding([1, 5])
                    .style(move |_| flat_surface(p.brand_soft, 4.0.into())),
                    text(series.series_id.clone())
                        .size(10.8)
                        .font(mono_font())
                        .color(ink1),
                    space::horizontal(),
                    text(format!("{} 层", series.slice_count))
                        .size(10.2)
                        .font(mono_font())
                        .color(ink3),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .width(Length::Fill),
                text(series.description.clone())
                    .size(10.8)
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
                text(format!(
                    "{}×{} · {:.2}mm",
                    series.cols, series.rows, series.pixel_spacing[0],
                ))
                .size(9.8)
                .font(mono_font())
                .color(ink3),
            ]
            .spacing(2)
            .width(Length::Fill);

            let card = button(
                row![thumb, info_col]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(Padding::from([6, 7]))
            .style(flat_button(bg, p.bg_tint_hover, ink1, 8.0.into()))
            .on_press(Message::Medical(MedicalMessage::LoadSeries {
                viewport: snap.active_viewport,
                series_id: series.series_id.clone(),
            }));
            rail_col = rail_col.push(card);
        }
    }

    // 2. Measurements & Annotations
    let ann_header = row![
        text(format!("测量与标注 ({})", snap.annotations.len()))
            .size(12.0)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        space::horizontal(),
        pill_btn("清空", false, p, Message::Medical(MedicalMessage::ClearAnnotations)),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);
    rail_col = rail_col.push(ann_header);

    if snap.annotations.is_empty() {
        rail_col = rail_col.push(
            text("在图像上点击测距/ROI/探针，或让右侧 AI 自动标注重难点。")
                .size(11.0)
                .line_height(1.45)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    } else {
        for ann in snap.annotations.iter().rev().take(12) {
            rail_col = rail_col.push(view_annotation_card(ann, p));
        }
    }

    // 3. Optional DICOM Tag Inspector
    if st.show_tags_drawer {
        rail_col = rail_col.push(
            text(format!("DICOM 标签 ({})", st.tags.len()))
                .size(12.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        );
        rail_col = rail_col.push(
            text_input("筛选 Tag / Keyword (如 Spacing, Patient)…", &st.tag_filter)
                .on_input(|s| Message::Medical(MedicalMessage::TagFilterChanged(s)))
                .size(11.2)
                .padding([5, 8])
                .style(borderless_input(p)),
        );
        for t in st.tags.iter().take(40) {
            rail_col = rail_col.push(
                column![
                    row![
                        text(t.tag.clone()).size(9.8).font(mono_font()).color(brand_deep),
                        text(t.keyword.clone()).size(10.2).font(semibold_font()).color(ink1),
                    ]
                    .spacing(5),
                    text(t.value.clone())
                        .size(10.2)
                        .font(mono_font())
                        .color(ink2),
                ]
                .spacing(1),
            );
        }
    }

    // 4. PHI Anonymization Export
    rail_col = rail_col.push(
        text("隐私脱敏导出")
            .size(12.0)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
    );
    rail_col = rail_col.push(
        text_input("脱敏病例代号 (如 ANON-001)", &st.export_alias)
            .on_input(|s| Message::Medical(MedicalMessage::ExportAliasChanged(s)))
            .size(11.2)
            .padding([5, 8])
            .style(borderless_input(p)),
    );
    rail_col = rail_col.push(
        row![
            pill_btn("导出脱敏 DCM", true, p, Message::Medical(MedicalMessage::AnonymizeExport("dicom".into()))),
            pill_btn("导出脱敏 PNG", false, p, Message::Medical(MedicalMessage::AnonymizeExport("png".into()))),
        ]
        .spacing(6),
    );

    if let Some(msg) = st.status.as_deref() {
        rail_col = rail_col.push(
            text(msg)
                .size(10.8)
                .shaping(text::Shaping::Advanced)
                .color(brand_deep),
        );
    }

    container(
        paper_scroll(rail_col, p)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding(Padding::from([10, 10]))
    .width(Length::Fixed(248.0))
    .height(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()))
    .into()
}

fn view_annotation_card<'a>(ann: &'a MedicalAnnotation, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    let metric = if let Some(l1) = ann.length_mm {
        match ann.secondary_length_mm {
            Some(l2) => format!("{l1:.1} × {l2:.1} mm"),
            None => format!("{l1:.1} mm"),
        }
    } else if let Some(deg) = ann.angle_deg {
        format!("{deg:.1}°")
    } else if let Some(ref st) = ann.roi_stats {
        format!(
            "Mean {:.1} ± {:.1} HU · {:.1} mm²",
            st.mean_hu, st.std_hu, st.area_mm2
        )
    } else if let Some(hu) = ann.hu_value {
        format!("{hu:.1} HU")
    } else {
        ann.label.clone()
    };

    let title = if ann.label.is_empty() {
        format!("{} · {} S{}", ann.kind, ann.series_id, ann.slice_index + 1)
    } else {
        format!("{} ({} S{})", ann.label, ann.series_id, ann.slice_index + 1)
    };

    container(
        column![
            row![
                text(title)
                    .size(11.0)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                button(text("×").size(11.5).color(ink3))
                    .padding([0, 4])
                    .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 4.0.into()))
                    .on_press(Message::Medical(MedicalMessage::RemoveAnnotation(ann.id.clone()))),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            text(metric)
                .size(10.8)
                .font(mono_font())
                .color(ink2),
        ]
        .spacing(2),
    )
    .padding(Padding::from([6, 8]))
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_tint_solid, 7.0.into()))
    .into()
}

fn view_radiology_stage<'a>(
    app: &'a AppRuntime,
    snap: &'a MedicalSnapshot,
    p: Palette,
) -> Element<'a, Message> {
    let st = &app.medical_studio;
    let ink3 = rgba(p.ink_3);

    let active_vp = snap.viewports.get(snap.active_viewport);
    let active_mode = active_vp.map(|v| v.view_mode.as_str()).unwrap_or("axial");
    let active_slab = active_vp.map(|v| v.slab_mode.as_str()).unwrap_or("off");
    let active_slab_mm = active_vp.map(|v| v.slab_thickness_mm).unwrap_or(10.0);
    let active_vr_preset = active_vp.map(|v| v.vr_preset.as_str()).unwrap_or("bone");
    let any_crosshair = snap.viewports.iter().any(|v| v.show_crosshair);
    let avp = snap.active_viewport;

    let mode_row = row![
        text("切面/重建")
            .size(11.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        pill_btn("轴位", active_mode == "axial", p, Message::Medical(MedicalMessage::SetViewMode { viewport: avp, mode: "axial".into() })),
        pill_btn("冠位", active_mode == "coronal", p, Message::Medical(MedicalMessage::SetViewMode { viewport: avp, mode: "coronal".into() })),
        pill_btn("矢位", active_mode == "sagittal", p, Message::Medical(MedicalMessage::SetViewMode { viewport: avp, mode: "sagittal".into() })),
        pill_btn("3D 容积", active_mode == "volume3d", p, Message::Medical(MedicalMessage::SetViewMode { viewport: avp, mode: "volume3d".into() })),
        pill_btn("十字线", any_crosshair, p, Message::Medical(MedicalMessage::ToggleCrosshair)),
        text("|").size(11.0).color(ink3),
        text("厚层")
            .size(11.0)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        pill_btn("薄层", active_slab == "off", p, Message::Medical(MedicalMessage::SetSlab { mode: "off".into(), thickness_mm: None })),
        pill_btn("MIP", active_slab == "mip", p, Message::Medical(MedicalMessage::SetSlab { mode: "mip".into(), thickness_mm: Some(active_slab_mm.max(10.0)) })),
        pill_btn("MinIP", active_slab == "min_ip", p, Message::Medical(MedicalMessage::SetSlab { mode: "minip".into(), thickness_mm: Some(active_slab_mm.max(10.0)) })),
        pill_btn("AVG", active_slab == "average", p, Message::Medical(MedicalMessage::SetSlab { mode: "average".into(), thickness_mm: Some(active_slab_mm.max(10.0)) })),
        pill_btn("10mm", (active_slab_mm - 10.0).abs() < 1.0 && active_slab != "off", p, Message::Medical(MedicalMessage::SetSlab { mode: if active_slab == "off" { "mip".into() } else { active_slab.into() }, thickness_mm: Some(10.0) })),
        pill_btn("20mm", (active_slab_mm - 20.0).abs() < 1.0 && active_slab != "off", p, Message::Medical(MedicalMessage::SetSlab { mode: if active_slab == "off" { "mip".into() } else { active_slab.into() }, thickness_mm: Some(20.0) })),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let tool_row: Element<'a, Message> = if active_mode == "volume3d" {
        row![
            text("3D 预设")
                .size(11.0)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            pill_btn("骨骼", active_vr_preset == "bone", p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "preset": "bone"})))),
            pill_btn("胸肺透视", active_vr_preset == "thorax", p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "preset": "thorax"})))),
            pill_btn("血管 CTA", active_vr_preset == "vessels", p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "preset": "vessels"})))),
            pill_btn("气道树", active_vr_preset == "airways", p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "preset": "airways"})))),
            pill_btn("软组织", active_vr_preset == "soft_tissue", p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "preset": "soft_tissue"})))),
            pill_btn("体表皮肤", active_vr_preset == "skin", p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "preset": "skin"})))),
            text("|").size(11.0).color(ink3),
            pill_btn("前壁裁剪+", false, p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "delta_clip": 0.15, "clip_axis": "y"})))),
            pill_btn("裁剪-", false, p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "delta_clip": -0.15, "clip_axis": "y"})))),
            pill_btn("重置 3D", false, p, Message::Medical(MedicalMessage::Set3dAction(json!({"viewport": avp, "reset": true})))),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else {
        let tools = [
            MedicalToolMode::WindowLevel,
            MedicalToolMode::Freehand,
            MedicalToolMode::FreehandCircle,
            MedicalToolMode::Probe,
            MedicalToolMode::Crosshair,
            MedicalToolMode::Ruler,
            MedicalToolMode::Recist,
            MedicalToolMode::Angle,
            MedicalToolMode::RoiEllipse,
            MedicalToolMode::RoiRect,
            MedicalToolMode::Arrow,
        ];
        let mut r = row![].spacing(4).align_y(Alignment::Center);
        for t in tools {
            r = r.push(pill_btn(
                t.label(),
                st.active_tool == t,
                p,
                Message::Medical(MedicalMessage::SetTool(t)),
            ));
        }
        if matches!(
            st.active_tool,
            MedicalToolMode::Freehand | MedicalToolMode::FreehandCircle
        ) {
            r = r.push(text("|").size(11.0).color(ink3));
            for (hex, lbl) in [
                ("#f43f5e", "红"),
                ("#facc15", "黄"),
                ("#34d399", "绿"),
                ("#38bdf8", "青"),
            ] {
                r = r.push(pill_btn(
                    lbl,
                    st.markup_color.eq_ignore_ascii_case(hex),
                    p,
                    Message::Medical(MedicalMessage::SetMarkupColor(hex.to_string())),
                ));
            }
        }
        r.push(text("|").size(11.0).color(ink3))
            .push(pill_btn("旋转90°", false, p, Message::Medical(MedicalMessage::TransformAction(json!({"rotate_delta": 90})))))
            .push(pill_btn("镜像", false, p, Message::Medical(MedicalMessage::TransformAction(json!({"toggle_flip_h": true})))))
            .push(pill_btn("反色", false, p, Message::Medical(MedicalMessage::TransformAction(json!({"toggle_invert": true})))))
            .push(pill_btn("放大", false, p, Message::Medical(MedicalMessage::TransformAction(json!({"zoom_factor": 1.25})))))
            .push(pill_btn("缩小", false, p, Message::Medical(MedicalMessage::TransformAction(json!({"zoom_factor": 0.8})))))
            .push(pill_btn("复位", false, p, Message::Medical(MedicalMessage::TransformAction(json!({"reset": true})))))
            .push(pill_btn(
                if st.cine_playing { "暂停 Cine" } else { "Cine 播放" },
                st.cine_playing,
                p,
                Message::Medical(MedicalMessage::ToggleCine),
            ))
            .into()
    };

    let tool_strip = container(column![mode_row, tool_row].spacing(5).width(Length::Fill))
        .padding(Padding::from([6, 8]))
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_tint_panel, 8.0.into()));

    let vp = |i: usize| {
        snap.viewports
            .get(i)
            .map(|v| view_viewport_cell(app, v, snap.active_viewport == i, p))
            .unwrap_or_else(|| space().into())
    };

    let grid: Element<'a, Message> = match snap.layout.as_str() {
        "side_by_side" => row![vp(0), vp(1)]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        "stacked" => column![vp(0), vp(1)]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        "grid2x2" => column![
            row![vp(0), vp(1)]
                .spacing(8)
                .width(Length::Fill)
                .height(Length::FillPortion(1)),
            row![vp(2), vp(3)]
                .spacing(8)
                .width(Length::Fill)
                .height(Length::FillPortion(1)),
        ]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into(),
        _ => vp(0),
    };

    let probe_text = snap
        .last_probe
        .as_ref()
        .map(|pr| {
            format!(
                "探针 ({}, {}) = {:.1} {} · 坐标 ({:.1}, {:.1}, {:.1}) mm",
                pr.x, pr.y, pr.hu, pr.unit, pr.physical_mm[0], pr.physical_mm[1], pr.physical_mm[2]
            )
        })
        .unwrap_or_else(|| "滚轮切层 · 右键拖拽调窗宽窗位 · 中键平移 · 点击测量 HU/标尺/ROI".to_string());

    let status_bar = container(
        row![
            text(probe_text)
                .size(11.0)
                .font(mono_font())
                .color(rgba(p.ink_1)),
            space::horizontal(),
            text(snap.disclaimer.clone())
                .size(10.5)
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding {
        top: 5.0,
        right: 68.0,
        bottom: 5.0,
        left: 10.0,
    })
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(p.bg_tint_panel.into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 7.0.into(),
        },
        ..Default::default()
    });

    column![tool_strip, grid, status_bar]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

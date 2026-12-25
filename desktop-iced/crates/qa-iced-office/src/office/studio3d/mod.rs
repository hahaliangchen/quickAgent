//! Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`) — Blender-inspired viewport, Outliner,
//! primitive creator, PBR Material & Lighting Inspector, and `.glb` / `.obj` asset I/O.

mod asset_browser;
mod gizmo;
mod elements;
mod inspector;
mod navigation;
mod node_editor;
mod orientation_cube;
mod timeline;
mod viewport;

use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length};
use qa_3d_core::{Edit, Pivot, PrimitiveKind, ShadingMode, StandardView};

use super::studio_back_button;
use crate::icons::material_studio_icon;
use crate::state::{AppRuntime, Message, ProjectAction, Studio3DMessage};
use crate::theme::{Palette, flat_button, flat_surface, paper_scroll, rgba};
use crate::views::{semibold_font, ui_font};

fn edit(command: Edit) -> Message {
    Message::Studio3D(Studio3DMessage::Edit(command))
}

fn toolbar_pill<'a>(label: &'a str, active: bool, p: Palette, msg: Message) -> Element<'a, Message> {
    let bg = if active { p.brand_soft } else { p.bg_tint_panel };
    let hover = if active { p.brand_soft } else { p.bg_tint_hover };
    let fg = if active { rgba(p.brand_deep) } else { rgba(p.ink_1) };
    button(
        text(label)
            .size(11.2)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([5, 9])
    .style(flat_button(bg, hover, fg, 7.0.into()))
    .on_press(msg)
    .into()
}

fn view_outliner<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);

    // Quick Primitive Creator grid (Blender Shift+A)
    let add_row_1 = row![
        toolbar_pill("+ 立方体", false, p, edit(Edit::Add { kind: PrimitiveKind::Cube })),
        toolbar_pill("+ 球体", false, p, edit(Edit::Add { kind: PrimitiveKind::Sphere })),
        toolbar_pill("+ 圆柱", false, p, edit(Edit::Add { kind: PrimitiveKind::Cylinder })),
    ]
    .spacing(5);
    let add_row_2 = row![
        toolbar_pill("+ 圆锥", false, p, edit(Edit::Add { kind: PrimitiveKind::Cone })),
        toolbar_pill("+ 圆环", false, p, edit(Edit::Add { kind: PrimitiveKind::Torus })),
        toolbar_pill("+ 平面", false, p, edit(Edit::Add { kind: PrimitiveKind::Plane })),
    ]
    .spacing(5);

    let create_card = container(
        column![
            text("添加几何体 · Add Mesh")
                .size(11.2)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            add_row_1,
            add_row_2,
            toolbar_pill("+ 贝塞尔路径",false,p,edit(Edit::AddCurve{curve:Default::default()})),
        ]
        .spacing(6),
    )
    .padding(9)
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    // Scene Outliner tree
    let mut tree = column![].spacing(3).width(Length::Fill);
    let mut collapsed_depth = None;
    for branch in st.scene.tree_rows() {
        if collapsed_depth.is_some_and(|depth| branch.depth > depth) { continue; }
        let node = branch.node;
        let folded = branch.has_children && st.collapsed.contains(&node.id);
        collapsed_depth = folded.then_some(branch.depth);
        let inset = Length::Fixed(branch.depth.min(5) as f32 * 10.0);
        let toggle: Element<'a, Message> = if branch.has_children {
            button(text(if folded { "▶" } else { "▼" }).size(10).color(ink2))
                .padding([4, 3]).width(Length::Fixed(18.0))
                .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink2, 4.0.into()))
                .on_press(Message::Studio3D(Studio3DMessage::ToggleBranch(node.id))).into()
        } else {
            space::horizontal().width(Length::Fixed(18.0)).into()
        };
        let selected = st.scene.is_selected(node.id);
        let row_bg = if selected { p.brand_soft } else { Color::TRANSPARENT };
        let row_hover = if selected { p.brand_soft } else { p.bg_tint_hover };
        let fg = if selected {
            rgba(p.brand_deep)
        } else if branch.visible {
            ink1
        } else {
            ink3
        };
        let eye_label = if node.visible { "显" } else { "隐" };
        let item = row![
            space::horizontal().width(inset),
            toggle,
            button(
                row![
                    text(if st.scene.selected_id == Some(node.id) { "● " } else if selected { "◆ " } else if node.is_group { "◇ " } else { "◦ " })
                        .size(10.0)
                        .color(if selected { rgba(p.brand_deep) } else { ink3 }),
                    text(&node.name)
                        .size(11.2)
                        .font(if selected { semibold_font() } else { ui_font() })
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced)
                        .color(fg),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 7])
            .style(flat_button(row_bg, row_hover, fg, 6.0.into()))
            .on_press(edit(if st.extend_selection { Edit::ToggleSelect { id: node.id } }
                else { Edit::Select { id: node.id } })),
            button(text(if selected { "−" } else { "+" }).size(12).color(fg))
                .padding([3, 6])
                .style(flat_button(row_bg, p.bg_tint_hover, fg, 5.0.into()))
                .on_press(edit(Edit::ToggleSelect { id: node.id })),
            button(
                text(eye_label)
                    .size(10.0)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(if node.visible { ink2 } else { ink3 }),
            )
            .padding([4, 6])
            .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink2, 5.0.into()))
            .on_press(edit(Edit::SetVisible { id: node.id, visible: !node.visible })),
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        tree = tree.push(item);
    }

    let outliner_card = container(
        column![
            row![
                text(format!("场景大纲 ({})", st.scene.nodes.len()))
                    .size(11.2)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                space::horizontal(),
                text(format!("已选 {}", st.scene.selected_ids().count()))
                    .size(10.2)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .align_y(Alignment::Center),
            row![
                toolbar_pill("全选", false, p, edit(Edit::SelectAll {})),
                toolbar_pill("取消选择", false, p, edit(Edit::Deselect {})),
                text("Shift 多选").font(ui_font()).size(10.0).color(ink3),
            ].spacing(5).align_y(Alignment::Center),
            row![
                toolbar_pill("成组", false, p, edit(Edit::Group {})),
                toolbar_pill("解组", false, p, edit(Edit::Ungroup {})),
                toolbar_pill("移到根层", false, p, edit(Edit::ClearParent {})),
            ].spacing(5),
            row![
                toolbar_pill("设为父级", false, p, edit(Edit::SetParent {
                    parent_id: st.scene.selected_id.unwrap_or_default(),
                })),
                text("最后选中的是父级").size(10.0).font(ui_font())
                    .shaping(text::Shaping::Advanced).color(ink3),
            ].spacing(6).align_y(Alignment::Center),
            row![
                toolbar_pill("各自原点", st.scene.pivot == Pivot::Individual, p,
                    edit(Edit::SetPivot { pivot: Pivot::Individual })),
                toolbar_pill("公共中心", st.scene.pivot == Pivot::Common, p,
                    edit(Edit::SetPivot { pivot: Pivot::Common })),
            ].spacing(5),
            if let Some(err) = &st.error {
                text(err).font(ui_font()).size(10.5).shaping(text::Shaping::Advanced)
                    .color(Color::from_rgb8(198, 57, 52))
            } else {
                text("").size(1.0)
            },
            paper_scroll(tree, p)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(6)
        .height(Length::Fill),
    )
    .padding(9)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    let tabs = row![
        toolbar_pill(
            "场景大纲",
            st.left_tab == crate::state::LeftSidebarTab::Outliner,
            p,
            Message::Studio3D(Studio3DMessage::SetLeftTab(crate::state::LeftSidebarTab::Outliner)),
        ),
        toolbar_pill(
            "资产库",
            st.left_tab == crate::state::LeftSidebarTab::Assets,
            p,
            Message::Studio3D(Studio3DMessage::SetLeftTab(crate::state::LeftSidebarTab::Assets)),
        ),
    ]
    .spacing(5);

    let panel_body: Element<'a, Message> = match st.left_tab {
        crate::state::LeftSidebarTab::Outliner => {
            column![create_card, outliner_card].spacing(8).height(Length::Fill).into()
        }
        crate::state::LeftSidebarTab::Assets => asset_browser::view_asset_browser(app, p),
    };

    container(column![tabs, panel_body].spacing(8).height(Length::Fill))
        .width(Length::Fixed(242.0))
        .height(Length::Fill)
        .padding([8, 8])
        .style(move |_| flat_surface(p.bg_tint_panel, 10.0.into()))
        .into()
}

pub fn view_studio3d<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let shading = st.scene.shading;
    let project_action = |action| Message::Studio3D(Studio3DMessage::Project(action));
    let mut project_info = row![].spacing(6).align_y(Alignment::Center);
    if !st.project.previous.is_empty() {
        project_info = project_info.push(toolbar_pill("恢复上次草稿", true, p, project_action(ProjectAction::Recover)));
        if let Some(dir) = st.project.previous[0].parent() {
            project_info = project_info.push(toolbar_pill("草稿目录", false, p, Message::OpenDirInOs(dir.to_owned())));
        }
    }
    let status = if st.project.autosave_error.is_some() { "自动保存失败" }
        else if !st.dirty() { if st.project.path.is_some() { "已保存" } else { "" } }
        else if st.project.backed_up == Some(st.clean_stamp()) { "草稿已自动保存" } else { "有未保存的更改" };
    let filename = st.project.path.as_ref().and_then(|p|p.file_name()).map(|n| n.to_string_lossy());
    let caption = match filename {
        Some(name) => format!("{} · {status}", name.chars().take(36).collect::<String>()),
        None => status.to_owned(),
    };
    if !caption.is_empty() {
        project_info = project_info.push(text(caption).font(ui_font()).size(11).color(rgba(p.ink_2))
            .shaping(text::Shaping::Advanced));
    }

    // ── Top 48px Studio Toolbar ───────────────────────────────────────────────
    let top_bar = container(
        row![
            studio_back_button(p, Message::Studio3D(Studio3DMessage::BackToHub)),
            material_studio_icon("studio3d", 20.0),
            text("建模工厂")
                .size(13.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(rgba(p.ink_1)),
            toolbar_pill("打开工程", false, p, project_action(ProjectAction::Open)),
            toolbar_pill(if st.project.busy { "读写中…" } else if st.dirty() { "保存工程 *" } else { "保存工程" },
                st.dirty(), p, project_action(ProjectAction::Save)),
            toolbar_pill("另存为", false, p, project_action(ProjectAction::SaveAs)),
            // Scene Presets
            toolbar_pill(
                "工位实验室",
                st.active_preset == "workstation",
                p,
                Message::Studio3D(Studio3DMessage::LoadPreset("workstation".into())),
            ),
            toolbar_pill(
                "默认立方体",
                st.active_preset == "default_cube",
                p,
                Message::Studio3D(Studio3DMessage::LoadPreset("default_cube".into())),
            ),
            // Shading Modes
            toolbar_pill("线框", shading == ShadingMode::Wireframe, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Wireframe))),
            toolbar_pill("白模", shading == ShadingMode::Clay, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Clay))),
            toolbar_pill("材质", shading == ShadingMode::Material, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Material))),
            toolbar_pill("写实光影", shading == ShadingMode::Rendered, p, Message::Studio3D(Studio3DMessage::SetShading(ShadingMode::Rendered))),
            // Camera & Overlays
            toolbar_pill("等轴测", false, p, edit(Edit::SetView { view: StandardView::Iso, orthographic: Some(false) })),
            toolbar_pill("前视", false, p, edit(Edit::SetView { view: StandardView::Front, orthographic: Some(true) })),
            toolbar_pill("右视", false, p, edit(Edit::SetView { view: StandardView::Right, orthographic: Some(true) })),
            toolbar_pill("顶视", false, p, edit(Edit::SetView { view: StandardView::Top, orthographic: Some(true) })),
            toolbar_pill(
                if st.scene.camera.orthographic { "正交" } else { "透视" },
                st.scene.camera.orthographic,
                p,
                Message::Studio3D(Studio3DMessage::ToggleProjection),
            ),
            toolbar_pill("网格", st.scene.show_grid, p, Message::Studio3D(Studio3DMessage::ToggleGrid)),
            toolbar_pill("坐标轴", st.scene.show_gizmo, p, Message::Studio3D(Studio3DMessage::ToggleGizmo)),
            space::horizontal(),
            project_info,
            // History & Asset I/O
            toolbar_pill("撤销", !st.undo_stack.is_empty(), p, edit(Edit::Undo {})),
            toolbar_pill("重做", !st.redo_stack.is_empty(), p, edit(Edit::Redo {})),
            toolbar_pill("导入 .glb/.obj", false, p, Message::Studio3D(Studio3DMessage::ImportAssetPick)),
            toolbar_pill("视口快照", false, p, Message::Studio3D(Studio3DMessage::Capture {
                multi: false, selection_only: false,
            })),
            toolbar_pill("四视图", false, p, Message::Studio3D(Studio3DMessage::Capture {
                multi: true, selection_only: false,
            })),
            toolbar_pill("导出 GLB", false, p, Message::Studio3D(Studio3DMessage::ExportGlb)),
            toolbar_pill("导出 OBJ", false, p, Message::Studio3D(Studio3DMessage::ExportObj)),
            toolbar_pill(
                if st.exporting_png { "渲染中…" } else { "导出 PNG" },
                true, p, Message::Studio3D(Studio3DMessage::ExportPng),
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .wrap(),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // ── 3-Column Studio Body: Outliner | WGPU Viewport | Inspector ────────────
    let mut body_row = row![].spacing(8).width(Length::Fill).height(Length::Fill);
    if st.show_outliner {
        body_row = body_row.push(view_outliner(app, p));
    }
    let center_area: Element<'a, Message> = if st.node_editor_open {
        column![
            viewport::view_studio3d_viewport(app, p),
            node_editor::view_node_editor(app, p),
        ]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        viewport::view_studio3d_viewport(app, p)
    };
    body_row = body_row.push(center_area);
    if st.show_inspector {
        body_row = body_row.push(inspector::view_studio3d_inspector(app, p));
    }

    let mut page = column![top_bar];
    if let Some((fmt, warnings)) = &st.pending_export_bake {
        let fmt_label = match fmt {
            crate::state::ExportMeshFormat::Glb => "GLB",
            crate::state::ExportMeshFormat::Obj => "OBJ",
        };
        let detail = warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "包含程序化节点或共享实例".into());
        let bake_bar = container(
            row![
                text(format!(
                    "导出 {fmt_label} 需烘焙 {} 项程序化节点/共享实例（{detail}）",
                    warnings.len()
                ))
                .size(11.0)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(Color::from_rgb8(146, 64, 14)),
                space::horizontal(),
                toolbar_pill(
                    "确认烘焙并导出",
                    true,
                    p,
                    Message::Studio3D(Studio3DMessage::ConfirmExportBake),
                ),
                toolbar_pill(
                    "取消",
                    false,
                    p,
                    Message::Studio3D(Studio3DMessage::CancelExportBake),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .width(Length::Fill)
        .style(|_| flat_surface(Color::from_rgba8(245, 158, 11, 0.16), 0.0.into()));
        page = page.push(bake_bar);
    }
    page.push(
        container(body_row)
            .padding(8)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .push(timeline::view_timeline_bar(app, p))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

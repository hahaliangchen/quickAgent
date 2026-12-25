//! P1-3: Visual Local Asset Library Browser (thumbnails, license/dependency audit,
//! save current/selection, instantiate shared vs independent copy, reload shared).

use iced::widget::{column, container, image, row, space, text, text_input};
use iced::{Alignment, Color, Element, Length};

use super::toolbar_pill;
use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, flat_surface, paper_scroll, rgba};
use crate::views::{mono_font, semibold_font, ui_font};

pub(super) fn view_asset_browser<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let act = |m| Message::Studio3D(m);

    // License selector (never force CC0 public-domain silently)
    let license_row = row![
        text("许可")
            .size(10.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink3),
        toolbar_pill(
            "专有",
            st.asset_save_license == "Proprietary",
            p,
            act(Studio3DMessage::AssetSaveLicenseChanged("Proprietary".into())),
        ),
        toolbar_pill(
            "CC-BY",
            st.asset_save_license == "CC-BY-4.0",
            p,
            act(Studio3DMessage::AssetSaveLicenseChanged("CC-BY-4.0".into())),
        ),
        toolbar_pill(
            "CC0",
            st.asset_save_license == "CC0-1.0",
            p,
            act(Studio3DMessage::AssetSaveLicenseChanged("CC0-1.0".into())),
        ),
        toolbar_pill(
            "MIT",
            st.asset_save_license == "MIT",
            p,
            act(Studio3DMessage::AssetSaveLicenseChanged("MIT".into())),
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    // Quick save current scene / selection to local asset library
    let mut save_col = column![
        text("保存到本地资产库")
            .size(11.2)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        text_input("输入资产名称（如：原木工位）", &st.asset_save_name)
            .on_input(|v| Message::Studio3D(Studio3DMessage::AssetSaveNameChanged(v)))
            .on_submit(act(Studio3DMessage::SaveCurrentToAssetLibrary {
                selection_only: false,
            }))
            .size(11.0)
            .font(ui_font())
            .padding([5, 7])
            .width(Length::Fill),
        license_row,
        row![
            toolbar_pill(
                "存整场",
                false,
                p,
                act(Studio3DMessage::SaveCurrentToAssetLibrary {
                    selection_only: false,
                }),
            ),
            toolbar_pill(
                "存选中",
                false,
                p,
                act(Studio3DMessage::SaveCurrentToAssetLibrary {
                    selection_only: true,
                }),
            ),
            toolbar_pill("刷新", false, p, act(Studio3DMessage::RefreshAssetBrowser)),
        ]
        .spacing(5),
    ]
    .spacing(6);

    if let Some(pending) = &st.pending_asset_overwrite {
        save_col = save_col.push(
            container(
                column![
                    text(format!("「{}」({}) 已存在，是否覆盖？", pending.name, pending.id))
                        .size(10.2)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(Color::from_rgb8(146, 64, 14)),
                    row![
                        toolbar_pill(
                            "确认覆盖",
                            true,
                            p,
                            act(Studio3DMessage::ConfirmAssetOverwrite),
                        ),
                        toolbar_pill(
                            "取消",
                            false,
                            p,
                            act(Studio3DMessage::CancelAssetOverwrite),
                        ),
                    ]
                    .spacing(5),
                ]
                .spacing(5),
            )
            .padding(7)
            .width(Length::Fill)
            .style(|_| flat_surface(Color::from_rgb8(254, 243, 199), 7.0.into())),
        );
    }

    let save_card = container(save_col)
        .padding(9)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    // Diagnostics summary badge
    let diag_text = match &st.asset_diagnostics {
        Some(d) if d.healthy => format!("资产库健康 · 共 {} 项", st.asset_entries.len()),
        Some(d) => format!(
            "缺失 {} / 循环 {} · 共 {} 项",
            d.missing_files.len() + d.missing_thumbnails.len() + d.missing_dependencies.len(),
            d.cycles.len(),
            st.asset_entries.len()
        ),
        None => format!("本地资产 ({})", st.asset_entries.len()),
    };
    let diag_color = match &st.asset_diagnostics {
        Some(d) if !d.healthy => Color::from_rgb8(185, 28, 28),
        _ => ink2,
    };

    let query = st.asset_search.trim().to_ascii_lowercase();
    let filtered: Vec<_> = st
        .asset_entries
        .iter()
        .filter(|e| {
            query.is_empty()
                || e.name.to_ascii_lowercase().contains(&query)
                || e.id.to_ascii_lowercase().contains(&query)
                || e.category.to_ascii_lowercase().contains(&query)
                || e.license.to_ascii_lowercase().contains(&query)
        })
        .collect();

    let mut list = column![].spacing(8).width(Length::Fill);
    if filtered.is_empty() {
        list = list.push(
            text(if st.asset_entries.is_empty() {
                "当前工作区暂无本地资产。可在上方输入名称、选择许可并点击「存整场」或「存选中」。"
            } else {
                "没有匹配当前搜索条件的资产。"
            })
                .size(10.6)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
        );
    } else {
        for entry in filtered {
            let thumb: Element<'a, Message> = if let Some(handle) = st.asset_thumbs.get(&entry.id) {
                container(
                    image(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fixed(104.0))
                        .content_fit(iced::ContentFit::Cover),
                )
                .width(Length::Fill)
                .height(Length::Fixed(104.0))
                .clip(true)
                .style(move |_| flat_surface(p.bg_tint_panel, 7.0.into()))
                .into()
            } else {
                container(
                    text("无缩略图")
                        .size(10.5)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                )
                .width(Length::Fill)
                .height(Length::Fixed(72.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| flat_surface(p.bg_tint_panel, 7.0.into()))
                .into()
            };

            let deps = if entry.dependencies.is_empty() {
                String::new()
            } else {
                format!(" · 依赖 {}", entry.dependencies.join(","))
            };
            let meta_line = format!(
                "{} · {} 面 · {}{}",
                entry.license, entry.triangle_count, entry.category, deps
            );
            let id_shared = entry.id.clone();
            let id_copy = entry.id.clone();
            let id_reload = entry.id.clone();

            let card = container(
                column![
                    thumb,
                    text(&entry.name)
                        .size(11.4)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    text(meta_line)
                        .size(9.8)
                        .font(mono_font())
                        .color(ink3),
                    row![
                        toolbar_pill(
                            "共享实例",
                            false,
                            p,
                            act(Studio3DMessage::InstantiateLibraryAsset {
                                id: id_shared,
                                shared: true,
                            }),
                        ),
                        toolbar_pill(
                            "独立副本",
                            false,
                            p,
                            act(Studio3DMessage::InstantiateLibraryAsset {
                                id: id_copy,
                                shared: false,
                            }),
                        ),
                        toolbar_pill(
                            "重载",
                            false,
                            p,
                            act(Studio3DMessage::ReloadLibraryAsset(id_reload)),
                        ),
                    ]
                    .spacing(4),
                ]
                .spacing(5),
            )
            .padding(8)
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_panel, 8.0.into()));
            list = list.push(card);
        }
    }

    let browser_card = container(
        column![
            row![
                text(diag_text)
                    .size(10.8)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(diag_color),
                space::horizontal(),
            ]
            .align_y(Alignment::Center),
            text_input("搜索资产名 / 分类 / 许可...", &st.asset_search)
                .on_input(|v| Message::Studio3D(Studio3DMessage::AssetSearchChanged(v)))
                .size(10.5)
                .font(ui_font())
                .padding([4, 7])
                .width(Length::Fill),
            paper_scroll(list, p)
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

    column![save_card, browser_card]
        .spacing(8)
        .height(Length::Fill)
        .into()
}

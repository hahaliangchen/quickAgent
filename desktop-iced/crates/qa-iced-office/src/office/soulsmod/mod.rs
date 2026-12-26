//! Pure-Rust SoulsMod Studio (魂游 Mod AI 工坊) native Iced workbench view.
//! Integrates regulation.bin / Paramdex inspection, 50k-line HKS memory-slot & signal auditing,
//! BND4/DCX container registry, and one-click ModEngine2 pack generation.

use crate::icons::material_studio_icon;
use crate::state::{
    ActiveDock, AppRuntime, Message, SoulsModField, SoulsModMessage,
};
use crate::theme::{
    Palette, borderless_input, capsule_cut_radius, flat_button, flat_surface, paper_scroll, rgba,
};
use crate::views::typography::{self as typo, TitleLevel};
use crate::views::{bold_font, mono_font, semibold_font, ui_font};
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Alignment, Color, Element, Length, Padding};
use serde_json::Value;

pub fn view_soulsmod_studio<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.soulsmod_studio;
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);

    let snap = st.snapshot.as_ref();
    let tc = snap.and_then(|s| s.get("config")).and_then(|c| c.get("toolchain"));

    let tc_pill = |label: &'static str, ok: bool| -> Element<'a, Message> {
        let bg = if ok { p.brand_soft } else { p.bg_tint_solid };
        let fg = if ok { brand_deep } else { ink3 };
        container(
            text(if ok {
                format!("{label} ✓")
            } else {
                format!("{label} —")
            })
            .size(10.5)
            .font(mono_font())
            .color(fg),
        )
        .padding([3, 8])
        .style(move |_| flat_surface(bg, 999.0.into()))
        .into()
    };

    let has_oo2 = tc.and_then(|t| t["oo2core_dll"].as_str()).is_some();
    let has_zstd = tc.and_then(|t| t["libzstd_dll"].as_str()).is_some();
    let has_pdx = tc.and_then(|t| t["paramdex_path"].as_str()).is_some();
    let has_witchy = tc.and_then(|t| t["witchybnd_exe"].as_str()).is_some();
    let has_me2 = tc.and_then(|t| t["modengine_dir"].as_str()).is_some();

    // 1. Top Studio Header
    let header = container(
        row![
            button(
                text("← 创作台")
                    .size(11.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            )
            .padding([5, 11])
            .style(flat_button(
                p.bg_tint_solid,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(Message::SelectDock(ActiveDock::Office)),
            material_studio_icon("soulsmod", 28.0),
            column![
                typo::title("魂游 Mod 工坊", TitleLevel::H3, p),
                typo::caption(
                    "regulation.bin 原生解析 · HKS 内存槽位体检 · 容器整合 · AI 流水线",
                    p
                ),
            ]
            .spacing(1),
            space::horizontal(),
            tc_pill("Oodle", has_oo2),
            tc_pill("Zstd", has_zstd),
            tc_pill("Paramdex", has_pdx),
            tc_pill("WitchyBND", has_witchy),
            tc_pill("ModEngine2", has_me2),
            button(
                text(if st.busy { "扫描中…" } else { "扫描资产与信号" })
                    .size(11.8)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(p.brand_ink),
            )
            .padding([7, 14])
            .style(flat_button(
                brand,
                brand_deep,
                p.brand_ink,
                capsule_cut_radius(),
            ))
            .on_press(Message::SoulsMod(SoulsModMessage::ConfigureAndScan)),
            button(
                text("生成整合包")
                    .size(11.8)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
            )
            .padding([7, 13])
            .style(flat_button(
                p.brand_soft,
                p.bg_tint_hover,
                brand_deep,
                capsule_cut_radius(),
            ))
            .on_press(Message::SoulsMod(SoulsModMessage::BuildPack)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([10, 18]))
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 2. Compact Path Configuration Strip
    let path_field = |label: &'static str, placeholder: &'static str, val: &'a str, field: SoulsModField| {
        column![
            text(label)
                .size(10.5)
                .font(semibold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink3),
            container(
                text_input(placeholder, val)
                    .on_input(move |v| Message::SoulsMod(SoulsModMessage::FieldChanged(field, v)))
                    .size(11.5)
                    .padding([5, 8])
                    .style(borderless_input(p)),
            )
            .width(Length::Fill)
            .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
        ]
        .spacing(3)
        .width(Length::Fill)
    };

    let config_strip = container(
        row![
            path_field(
                "Mod A（主包 · 如法魂/Convergence）",
                "例如 D:/downloads/Main-5494-0-06-1745012445",
                &st.mod_a_dir,
                SoulsModField::ModADir,
            ),
            path_field(
                "Mod B（功能包 · 如 DMN 只狼弹刀）",
                "例如 D:/downloads/Update 2 for DMN-Vanilla-...",
                &st.mod_b_dir,
                SoulsModField::ModBDir,
            ),
            path_field(
                "原版基准目录（选填 · 3-Way）",
                "留空则做 2-Way 对比",
                &st.vanilla_dir,
                SoulsModField::VanillaDir,
            ),
            path_field(
                "输出 ModEngine2 目录",
                "例如 D:/downloads/QuickAgentMerged",
                &st.output_dir,
                SoulsModField::OutputDir,
            ),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding(Padding::from([8, 18]))
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 3. Segmented Tab Bar + Live Status Pill
    let tab_btn = |id: &'static str, label: &'static str| {
        let active = st.active_tab == id;
        button(
            text(label)
                .size(12.0)
                .font(if active { bold_font() } else { semibold_font() })
                .shaping(text::Shaping::Advanced)
                .color(if active { brand_deep } else { ink2 }),
        )
        .padding([6, 14])
        .style(flat_button(
            if active { p.brand_soft } else { Color::TRANSPARENT },
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(Message::SoulsMod(SoulsModMessage::SetTab(id.into())))
    };

    let status_line = if let Some(ref err) = st.last_error {
        text(format!("⚠ {err}"))
            .size(11.2)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(Color::from_rgb(0.84, 0.24, 0.24))
    } else {
        text(&st.status_text)
            .size(11.2)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink2)
    };

    let tab_bar = container(
        row![
            tab_btn("radar", "① 资产与冲突雷达"),
            tab_btn("params", "② regulation.bin 参数表"),
            tab_btn("hks", "③ HKS 信号与内存槽位体检"),
            tab_btn("pipeline", "④ AI 流水线与出包"),
            space::horizontal(),
            status_line,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([6, 18]))
    .style(move |_| flat_surface(p.bg_paper, 0.0.into()));

    // 4. Active Tab Body
    let scan = snap.and_then(|s| s.get("scan")).filter(|v| !v.is_null());
    let body: Element<'a, Message> = match st.active_tab.as_str() {
        "params" => view_params_tab(st, scan, p),
        "hks" => view_hks_tab(scan, p),
        "pipeline" => view_pipeline_tab(snap, scan, p),
        _ => view_radar_tab(scan, p),
    };

    column![
        header,
        config_strip,
        tab_bar,
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::from([12, 18])),
    ]
    .spacing(1)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn metric_card<'a>(title: &'static str, value: String, accent: Color, p: Palette) -> Element<'a, Message> {
    container(
        column![
            text(title)
                .size(11.0)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(rgba(p.ink_3)),
            text(value).size(20.0).font(bold_font()).color(accent),
        ]
        .spacing(3),
    )
    .width(Length::Fill)
    .padding(Padding::from([12, 14]))
    .style(move |_| flat_surface(p.bg_paper, 12.0.into()))
    .into()
}

fn view_radar_tab<'a>(scan: Option<&'a Value>, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let Some(sc) = scan else {
        return container(
            column![
                text("尚未扫描 Mod 资产与信号注册表")
                    .size(15.0)
                    .font(bold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
                text("在顶部填入 Mod A / Mod B 目录后点击「扫描资产与信号」，或直接在右侧对话让 AI 调用 `soulsmod__configure_project` + `soulsmod__scan_registry`。")
                    .size(12.2)
                    .font(ui_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink2),
            ]
            .spacing(8),
        )
        .padding(24)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 14.0.into()))
        .into();
    };

    let total_assets = sc["total_assets"].as_u64().unwrap_or(0);
    let conflict_assets = sc["conflict_assets"].as_u64().unwrap_or(0);
    let reg_tables = sc["regulation_a_tables"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0)
        .max(
            sc["regulation_b_tables"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0),
        );
    let containers_n = sc["containers"].as_array().map(|a| a.len()).unwrap_or(0);

    let metrics = row![
        metric_card("总注册资产", total_assets.to_string(), ink1, p),
        metric_card(
            "文件级冲突",
            conflict_assets.to_string(),
            if conflict_assets > 0 {
                Color::from_rgb(0.84, 0.24, 0.24)
            } else {
                brand_deep
            },
            p,
        ),
        metric_card("regulation.bin 参数表", reg_tables.to_string(), brand_deep, p),
        metric_card("已解析 BND4 容器", containers_n.to_string(), ink1, p),
    ]
    .spacing(10)
    .width(Length::Fill);

    let mut list = column![].spacing(6).width(Length::Fill);
    if let Some(assets) = sc["assets"].as_array() {
        for item in assets.iter().take(120) {
            let rel = item["rel_path"].as_str().unwrap_or("");
            let cat = item["category"].as_str().unwrap_or("other");
            let status = item["status"].as_str().unwrap_or("only_a");
            let (st_label, st_col) = match status {
                "conflict" => ("冲突", Color::from_rgb(0.84, 0.24, 0.24)),
                "identical" => ("一致", ink3),
                "only_b" => ("仅 Mod B", Color::from_rgb(0.15, 0.48, 0.85)),
                _ => ("仅 Mod A", brand_deep),
            };
            list = list.push(
                container(
                    row![
                        text(st_label)
                            .size(10.8)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(st_col)
                            .width(Length::Fixed(64.0)),
                        text(cat)
                            .size(10.5)
                            .font(mono_font())
                            .color(ink3)
                            .width(Length::Fixed(118.0)),
                        text(rel)
                            .size(11.5)
                            .font(mono_font())
                            .color(ink1)
                            .width(Length::Fill),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([6, 10]))
                .style(move |_| flat_surface(p.bg_paper, 8.0.into())),
            );
        }
    }

    column![
        metrics,
        paper_scroll(list, p)
            .height(Length::Fill)
            .width(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_params_tab<'a>(
    st: &'a crate::state::SoulsModStudioState,
    scan: Option<&'a Value>,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand_deep = rgba(p.brand_deep);

    let filter_box = container(
        text_input("筛选参数表名（如 SpEffectParam / BehaviorParam / EquipParamWeapon）…", &st.param_query)
            .on_input(|v| Message::SoulsMod(SoulsModMessage::FieldChanged(SoulsModField::ParamQuery, v)))
            .size(12.0)
            .padding([6, 10])
            .style(borderless_input(p)),
    )
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 10.0.into()));

    let q = st.param_query.to_ascii_lowercase();
    let mut left_col = column![].spacing(5).width(Length::Fill);

    let tables = scan
        .and_then(|s| s["regulation_a_tables"].as_array())
        .filter(|a| !a.is_empty())
        .or_else(|| scan.and_then(|s| s["regulation_b_tables"].as_array()));

    if let Some(arr) = tables {
        for t in arr {
            let name = t["param_name"].as_str().unwrap_or("");
            if !q.is_empty() && !name.to_ascii_lowercase().contains(&q) {
                continue;
            }
            let rows = t["row_count"].as_u64().unwrap_or(0);
            let rsz = t["row_size"].as_u64().unwrap_or(0);
            let active = st.selected_table.as_deref() == Some(name);
            let name_owned = name.to_owned();
            left_col = left_col.push(
                button(
                    row![
                        text(name)
                            .size(11.6)
                            .font(if active { bold_font() } else { mono_font() })
                            .color(if active { brand_deep } else { ink1 })
                            .width(Length::Fill),
                        text(format!("{rows} 行 · {rsz}B"))
                            .size(10.5)
                            .font(mono_font())
                            .color(ink3),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([7, 10]))
                .style(flat_button(
                    if active { p.brand_soft } else { p.bg_paper },
                    p.bg_tint_hover,
                    ink1,
                    8.0.into(),
                ))
                .on_press(Message::SoulsMod(SoulsModMessage::InspectTable(name_owned))),
            );
        }
    } else {
        left_col = left_col.push(
            text("尚未载入 regulation.bin。请先配置目录并点击「扫描资产与信号」。")
                .size(12.0)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    }

    let mut right_col = column![].spacing(8).width(Length::Fill);
    if let Some(insp) = st.inspected_table.as_ref() {
        let tname = insp["table"]["param_name"].as_str().unwrap_or("");
        let pdx_ok = insp["paramdex_loaded"].as_bool().unwrap_or(false);
        right_col = right_col.push(
            text(format!(
                "{tname} · Paramdex 字段解码: {}",
                if pdx_ok { "已就绪 ✓" } else { "原始字节" }
            ))
            .size(13.0)
            .font(bold_font())
            .shaping(text::Shaping::Advanced)
            .color(ink1),
        );
        if let Some(rows) = insp["rows"].as_array() {
            for r in rows.iter().take(24) {
                let id = r["id"].as_i64().unwrap_or(0);
                let rname = r["name"].as_str().unwrap_or("");
                let fields_str = serde_json::to_string(&r["fields"]).unwrap_or_default();
                let preview = if fields_str.len() > 220 {
                    format!("{}…", &fields_str[..220])
                } else {
                    fields_str
                };
                right_col = right_col.push(
                    container(
                        column![
                            text(format!("ID {id}  {rname}"))
                                .size(11.5)
                                .font(bold_font())
                                .color(brand_deep),
                            text(preview).size(10.5).font(mono_font()).color(ink2),
                        ]
                        .spacing(3),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([7, 10]))
                    .style(move |_| flat_surface(p.bg_paper, 8.0.into())),
                );
            }
        }
    } else if let Some(preview) = scan.and_then(|s| s.get("param_merge_preview")).filter(|v| !v.is_null()) {
        let touched = preview["touched_tables"].as_u64().unwrap_or(0);
        let auto_r = preview["auto_merged_rows"].as_u64().unwrap_or(0);
        let conf_r = preview["conflict_rows"].as_u64().unwrap_or(0);
        right_col = right_col.push(
            container(
                column![
                    text(format!("3-Way 参数对比预览：{touched} 张差异表 · 自动合并 {auto_r} 行 · 冲突 {conf_r} 行"))
                        .size(13.0)
                        .font(bold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    text("点击左侧任意参数表即可用 Paramdex 实时解码行字段。")
                        .size(11.8)
                        .font(ui_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink2),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .padding(14)
            .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
        );
    } else {
        right_col = right_col.push(
            text("点击左侧任意 PARAM 表即可用 Paramdex 实时解码具体数值字段。")
                .size(12.0)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        );
    }

    column![
        filter_box,
        row![
            paper_scroll(left_col, p)
                .width(Length::FillPortion(4))
                .height(Length::Fill),
            paper_scroll(right_col, p)
                .width(Length::FillPortion(6))
                .height(Length::Fill),
        ]
        .spacing(12)
        .height(Length::Fill)
        .width(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_hks_tab<'a>(scan: Option<&'a Value>, p: Palette) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);

    let Some(audit) = scan.and_then(|s| s.get("hks_audit")).filter(|v| !v.is_null()) else {
        return container(
            text("尚未运行 HKS 信号与内存槽位体检（需要 Mod A 与 Mod B 均含 .hks / .lua 脚本，或让 AI 调用 `soulsmod__hks_audit`）。")
                .size(12.5)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        )
        .padding(20)
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 12.0.into()))
        .into();
    };

    let funcs = audit["total_functions"].as_u64().unwrap_or(0);
    let conf_n = audit["conflicting_functions"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0);
    let mem_n = audit["memory_slot_clashes"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0);
    let red_n = audit["redline_warnings"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0);

    let metrics = row![
        metric_card("已切片 Lua 函数", funcs.to_string(), ink1, p),
        metric_card("冲突函数", conf_n.to_string(), Color::from_rgb(0.84, 0.45, 0.12), p),
        metric_card(
            "Havok 内存槽位撞值",
            mem_n.to_string(),
            if mem_n > 0 { Color::from_rgb(0.84, 0.24, 0.24) } else { brand_deep },
            p,
        ),
        metric_card(
            "骑马/SpEffect 红线",
            red_n.to_string(),
            if red_n > 0 { Color::from_rgb(0.84, 0.24, 0.24) } else { brand_deep },
            p,
        ),
    ]
    .spacing(10)
    .width(Length::Fill);

    let mut body = column![].spacing(8).width(Length::Fill);

    if let Some(reds) = audit["redline_warnings"].as_array() {
        for w in reds.iter().take(24) {
            let title = w["title"].as_str().unwrap_or("");
            let detail = w["detail"].as_str().unwrap_or("");
            body = body.push(
                container(
                    column![
                        text(format!("🔴 {title}"))
                            .size(12.2)
                            .font(bold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(Color::from_rgb(0.84, 0.24, 0.24)),
                        text(detail)
                            .size(11.3)
                            .font(ui_font())
                            .shaping(text::Shaping::Advanced)
                            .color(ink2),
                    ]
                    .spacing(3),
                )
                .width(Length::Fill)
                .padding(Padding::from([9, 12]))
                .style(move |_| flat_surface(p.bg_paper, 10.0.into())),
            );
        }
    }

    if let Some(confs) = audit["conflicting_functions"].as_array() {
        for c in confs.iter().take(40) {
            let fname = c["function_name"].as_str().unwrap_or("");
            let crit = c["is_critical_state"].as_bool().unwrap_or(false);
            body = body.push(
                container(
                    row![
                        text(if crit { "⚠ 核心状态函数" } else { "函数冲突" })
                            .size(10.8)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(if crit {
                                Color::from_rgb(0.84, 0.24, 0.24)
                            } else {
                                Color::from_rgb(0.82, 0.48, 0.12)
                            }),
                        text(fname).size(11.8).font(mono_font()).color(ink1),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([7, 12]))
                .style(move |_| flat_surface(p.bg_paper, 8.0.into())),
            );
        }
    }

    column![
        metrics,
        paper_scroll(body, p)
            .height(Length::Fill)
            .width(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_pipeline_tab<'a>(
    snap: Option<&'a Value>,
    scan: Option<&'a Value>,
    p: Palette,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let brand_deep = rgba(p.brand_deep);

    let last_out = snap
        .and_then(|s| s["last_pack_output"].as_str())
        .unwrap_or("尚未生成整合包");
    let hks_lines = snap
        .and_then(|s| s["merged_hks_preview_lines"].as_u64())
        .unwrap_or(0);
    let container_count = scan
        .and_then(|s| s["containers"].as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    container(
        column![
            text("AI 全自动 Mod 合并流水线")
                .size(15.0)
                .font(bold_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
            text(format!("最新 ModEngine2 输出目录：{last_out}"))
                .size(12.0)
                .font(mono_font())
                .color(brand_deep),
            text(format!(
                "当前合并 HKS 缓冲：{hks_lines} 行 · 已索引 BND4/DCX 容器：{container_count} 个"
            ))
            .size(12.0)
            .font(ui_font())
            .shaping(text::Shaping::Advanced)
            .color(ink2),
            text("提示：你可以直接在右侧聊天框对 AI 说——“帮我用 soulsmod 工具合并 Mod A 和 Mod B，自动解决 SpEffect ID 冲突、保留骑马下马 Fire 信号并生成 ModEngine2 整合包”，AI 将自动编排全部工具并实时更新本界面。")
                .size(12.0)
                .font(ui_font())
                .line_height(1.5)
                .shaping(text::Shaping::Advanced)
                .color(ink2),
        ]
        .spacing(10),
    )
    .padding(20)
    .width(Length::Fill)
    .style(move |_| flat_surface(p.bg_paper, 14.0.into()))
    .into()
}

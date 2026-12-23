use crate::{
    state::*,
    theme::*,
    views::{mono_font, semibold_font},
};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length};
use serde_json::Value;

fn action<'a>(title: &'a str, msg: Message, p: Palette) -> Element<'a, Message> {
    button(text(title).size(12).shaping(text::Shaping::Advanced))
        .padding([5, 10])
        .style(flat_button(
            p.bg_tint_solid,
            p.brand_soft,
            rgba(p.brand_deep),
            8.0.into(),
        ))
        .on_press(msg)
        .into()
}

pub fn launch<'a>(task: &str, p: Palette) -> Element<'a, Message> {
    action(
        "事件树",
        Message::EventTree(TreeAction::Open(task.into())),
        p,
    )
}

fn label(n: &Value) -> String {
    let name = n["label"]
        .as_str()
        .unwrap_or("—")
        .chars()
        .take(48)
        .collect::<String>();
    match n["kind"].as_str().unwrap_or("") {
        "session" => "全部轮次".into(),
        "turn" => n["label"]
            .as_u64()
            .map_or("历史轮次".into(), |v| format!("第 {v} 轮")),
        "step" => format!("步骤 {}", n["label"]),
        "frame" => format!("执行帧 · {name}"),
        "tool" => format!("工具 · {name}"),
        _ => format!(
            "#{}   {}",
            n["seq"],
            n["event_type"].as_str().unwrap_or_default()
        ),
    }
}

fn costs(usage: &Value) -> String {
    let usd = usage["cost_usd"].as_f64().unwrap_or_default();
    let cny = usage["cost_cny"].as_f64().unwrap_or_default();
    match (usd > 0., cny > 0.) {
        (true, true) => format!("${usd:.4} / ¥{cny:.4}"),
        (true, _) => format!("${usd:.4}"),
        (_, true) => format!("¥{cny:.4}"),
        _ => "—".into(),
    }
}

fn stats(n: &Value) -> String {
    let usage = &n["usage"];
    let mut parts = vec![];
    if let Some(status) = n["status"].as_str() {
        parts.push(status.to_owned());
    }
    if let Some(ms) = n["elapsed_ms"].as_i64() {
        parts.push(format!("{}分{:02}秒", ms / 60000, ms / 1000 % 60));
    }
    if let Some(count) = n["events"].as_u64() {
        parts.push(format!("{count} 事件"));
    }
    let tokens = usage["input_tokens"]
        .as_u64()
        .unwrap_or(0)
        .saturating_add(usage["output_tokens"].as_u64().unwrap_or(0));
    if tokens > 0 {
        parts.push(format!("{tokens} tokens"));
    }
    if !usage.is_null() {
        parts.push(costs(usage));
    }
    parts.join("   ·   ")
}

pub fn card(app: &AppRuntime, p: Palette) -> Element<'_, Message> {
    let tree = &app.event_tree;
    let page = &tree.page;
    let n = &page["node"];
    let ink = rgba(p.ink_1);
    let muted = rgba(p.ink_2);
    let accent = rgba(p.brand_deep);
    let mut bar = row![
        text("会话事件树").font(semibold_font()).size(19).color(ink),
        space::horizontal()
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if tree.path.len() > 1 {
        bar = bar.push(action("返回", Message::EventTree(TreeAction::Back), p));
    }
    bar = bar
        .push(action(
            "刷新根节点",
            Message::EventTree(TreeAction::Refresh),
            p,
        ))
        .push(action("关闭", Message::CloseModal, p));
    let mut body = column![].spacing(8).width(Length::Fill);
    if tree.loading {
        body = body.push(text("正在读取会话…").color(muted));
    } else if let Some(error) = &tree.error {
        body = body.push(text(format!("读取失败：{error}")).color(rgba(p.coral)));
    } else if let Some(raw) = page["detail"].as_str() {
        body = body
            .push(
                text(format!(
                    "#{}  {}",
                    page["seq"],
                    page["event_type"].as_str().unwrap_or_default()
                ))
                .color(accent),
            )
            .push(
                text(raw)
                    .size(12)
                    .font(mono_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink),
            );
    } else {
        body = body.push(
            text(format!("{}   /   {}", label(n), stats(n)))
                .size(14)
                .color(accent),
        );
        if n["kind"] == "session" && !page["retired_usage"].is_null() {
            body = body.push(
                text(format!(
                    "当前分支 {}    ·    已回退 {}    ·    子节点已计入父级",
                    costs(&n["usage"]),
                    costs(&page["retired_usage"])
                ))
                .size(12)
                .color(muted),
            );
        }
        if let Some(items) = page["entries"].as_array() {
            if items.is_empty() {
                body = body.push(text("此节点暂无事件").size(13).color(muted));
            }
            for item in items {
                let leaf = item["kind"] == "event";
                let args = if leaf {
                    &item["read_reference"]
                } else {
                    &item["expand"]
                };
                let line = row![
                    text(if leaf { "·" } else { "›" }).size(17).color(accent),
                    text(label(item))
                        .size(13)
                        .width(Length::Fill)
                        .shaping(text::Shaping::Advanced)
                        .color(ink),
                    text(stats(item)).size(12).color(muted)
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                body = body.push(
                    button(line)
                        .padding([9, 12])
                        .width(Length::Fill)
                        .style(flat_button(p.bg_tint_solid, p.brand_soft, ink, 10.0.into()))
                        .on_press(Message::EventTree(TreeAction::Go(args.clone()))),
                );
            }
        }
        if page["more"] == true {
            body = body.push(action(
                "下一页",
                Message::EventTree(TreeAction::Go(page["next_page"].clone())),
                p,
            ));
        }
    }
    let caption = format!(
        "{}    ·    {}",
        tree.task.chars().take(54).collect::<String>(),
        page["snapshot_seq"]
            .as_i64()
            .map(|v| format!("快照 #{v}"))
            .unwrap_or_else(|| "事件详情".into())
    );
    container(
        column![
            bar,
            text(caption).size(11).color(muted),
            paper_scroll(body, p).height(Length::Fill)
        ]
        .spacing(12),
    )
    .padding(22)
    .width(Length::Fixed((app.window_width - 40.).clamp(320., 840.)))
    .height(Length::Fixed((app.window_height - 60.).clamp(320., 710.)))
    .style(move |_| flat_surface(p.bg_paper, 20.0.into()))
    .into()
}

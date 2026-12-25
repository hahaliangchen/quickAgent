//! Batch 5.3 bottom Timeline & Physics preview dock bar for 3D Studio.

use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Element, Length};
use qa_3d_core::{Edit, Interpolation};

use super::{edit, toolbar_pill};
use crate::state::{AppRuntime, Message, Studio3DMessage};
use crate::theme::{Palette, flat_surface, rgba};
use crate::views::{mono_font, semibold_font, ui_font};

pub(super) fn view_timeline_bar<'a>(app: &'a AppRuntime, p: Palette) -> Element<'a, Message> {
    let st = &app.studio3d;
    let tl = &st.scene.timeline;
    let cur = tl.current_frame;
    let start = tl.frame_start;
    let end = tl.frame_end;
    let mid = (start + end) / 2;
    let prev = cur.saturating_sub(1).max(start);
    let next = (cur + 1).min(end);
    let key_count: usize = tl.node_tracks.values().map(Vec::len).sum::<usize>()
        + tl.camera_track.len()
        + tl.lighting_track.len();
    let phys_active = st.physics_preview.is_some();

    let bar = row![
        text("时间轴")
            .size(11.2)
            .font(semibold_font())
            .shaping(text::Shaping::Advanced)
            .color(rgba(p.ink_1)),
        text(format!("帧 {cur}/{end} · {}fps · {key_count} 关键帧", tl.fps))
            .size(10.8)
            .font(mono_font())
            .color(rgba(p.ink_2)),
        toolbar_pill("⏮ 首", cur == start, p, edit(Edit::SetFrame { frame: start })),
        toolbar_pill("◀", false, p, edit(Edit::SetFrame { frame: prev })),
        toolbar_pill("▶", false, p, edit(Edit::SetFrame { frame: next })),
        toolbar_pill("中帧", cur == mid, p, edit(Edit::SetFrame { frame: mid })),
        toolbar_pill("尾 ⏭", cur == end, p, edit(Edit::SetFrame { frame: end })),
        toolbar_pill(
            "+ 物体关键帧",
            false,
            p,
            edit(Edit::SetKeyframe {
                frame: cur,
                interpolation: Some(Interpolation::EaseInOut),
                target: "node".into(),
                transform: None,
                camera: None,
                lighting: None,
            }),
        ),
        toolbar_pill(
            "+ 相机关键帧",
            false,
            p,
            edit(Edit::SetKeyframe {
                frame: cur,
                interpolation: Some(Interpolation::EaseInOut),
                target: "camera".into(),
                transform: None,
                camera: None,
                lighting: None,
            }),
        ),
        toolbar_pill(
            "+ 灯光关键帧",
            false,
            p,
            edit(Edit::SetKeyframe {
                frame: cur,
                interpolation: Some(Interpolation::Linear),
                target: "lighting".into(),
                transform: None,
                camera: None,
                lighting: None,
            }),
        ),
        space::horizontal(),
        toolbar_pill(
            if phys_active { "物理预览中" } else { "刚体模拟预览" },
            phys_active,
            p,
            Message::Studio3D(Studio3DMessage::SimulatePhysicsPreview(cur.max(24))),
        ),
        toolbar_pill(
            "刚体复位",
            false,
            p,
            Message::Studio3D(Studio3DMessage::ResetPhysicsPreview),
        ),
        text(if phys_active {
            "预览不覆盖原始姿态"
        } else {
            "原始姿态"
        })
        .size(10.2)
        .font(ui_font())
        .shaping(text::Shaping::Advanced)
        .color(rgba(p.ink_3)),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(column![bar].width(Length::Fill))
        .padding([6, 12])
        .width(Length::Fill)
        .style(move |_| flat_surface(p.bg_paper, 0.0.into()))
        .into()
}

#![allow(dead_code)]
//! Shared Pure-Paper widgets, markdown renderer, syntax highlighting, typography, and common UI controls.

pub(crate) use qa_iced_core::{font_engine, icons, math_format, theme, workspace_columns};
pub(crate) use qa_iced_state::kernel;
pub(crate) use qa_iced_state::state;

pub mod code_editor;
pub mod markdown_view;
pub mod numbered_editor;
pub mod preview_syntax;
pub mod selection_toolbar;
pub mod terminal_widget;
pub mod text_cache;
pub mod typography;
pub mod ui;
pub mod widgets;

pub mod views {
    pub use crate::{leaf_primary_btn, panel_resizer, split_portions, status_color, typography, ui};
    pub use qa_iced_core::{bold_font, mono_font, semibold_font, ui_font};
}

use crate::state::{AppRuntime, Message, ResizeSide};
use crate::theme::{Palette, flat_button, flat_surface, leaf_dual_radius, rgba};
use iced::mouse;
use iced::widget::{button, container, mouse_area, space, text};
use iced::{Alignment, Color, Element, Length};
pub use qa_iced_core::{bold_font, mono_font, semibold_font, ui_font};

/// Primary symmetric rounded CTA button (0px border, flat fill).
pub fn leaf_primary_btn<'a, M: Clone + 'a>(
    label: impl Into<String>,
    p: Palette,
    msg: M,
) -> Element<'a, M> {
    button(
        text(label.into())
            .size(12.5)
            .font(bold_font())
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(p.brand_ink),
    )
    .padding([8, 18])
    .style(flat_button(
        rgba(p.brand),
        rgba(p.brand_deep),
        p.brand_ink,
        leaf_dual_radius(),
    ))
    .on_press(msg)
    .into()
}

/// Clean subtle status dot for tasks and services.
pub fn status_color(status: &str, p: Palette) -> Color {
    match status {
        "running" | "in_progress" | "queued" => rgba(p.brand),
        "error" | "failed" => rgba(p.coral),
        "interrupted" | "awaiting_approval" | "warning" => rgba(p.ochre),
        _ => rgba(p.ink_4),
    }
}

/// Convert a normalized `[0.20, 0.80]` split ratio into a balanced `(left, right)` `FillPortion` pair.
pub fn split_portions(ratio: f32) -> (u16, u16) {
    let left = (ratio.clamp(0.20, 0.80) * 1000.0).round() as u16;
    let right = 1000u16.saturating_sub(left).max(1);
    (left.max(1), right)
}

/// Pure-Paper horizontal drag splitter shared across all multi-column views.
/// Drag to resize width; double-click to reset to default width/ratio.
pub fn panel_resizer<'a>(
    app: &'a AppRuntime,
    side: ResizeSide,
    p: Palette,
) -> Element<'a, Message> {
    let active = app.resizing_side == Some(side);
    let hovered = app.hovered_resizer == Some(side);
    let pill_color = if active {
        Color::from_rgba8(p.brand[0], p.brand[1], p.brand[2], 0.85)
    } else if hovered {
        Color::from_rgba8(p.brand[0], p.brand[1], p.brand[2], 0.48)
    } else {
        Color::TRANSPARENT
    };
    let handle_pill = container(space())
        .width(Length::Fixed(if active {
            3.5
        } else if hovered {
            3.0
        } else {
            2.0
        }))
        .height(Length::Fixed(if active {
            96.0
        } else if hovered {
            64.0
        } else {
            36.0
        }))
        .style(move |_| flat_surface(pill_color, 999.0.into()));
    mouse_area(
        container(handle_pill)
            .width(Length::Fixed(workspace_columns::SPLITTER_WIDTH))
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .interaction(mouse::Interaction::ResizingHorizontally)
    .on_press(Message::StartResize(side))
    .on_double_click(Message::ResetPanelWidth(side))
    .on_enter(Message::HoverResizer(Some(side)))
    .on_exit(Message::HoverResizer(None))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_portions_clamps_extremes_and_sums_to_1000() {
        assert_eq!(split_portions(0.5), (500, 500));
        assert_eq!(split_portions(0.4), (400, 600));
        assert_eq!(split_portions(0.01), (200, 800));
        assert_eq!(split_portions(0.99), (800, 200));
        let (a, b) = split_portions(0.37);
        assert_eq!(a + b, 1000);
    }
}

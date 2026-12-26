//! Unified in-window Office Studios & 3x2 Office Hub (`views/office/`).

mod design;
mod excel;
mod hub;
mod markdown;
mod medical;
pub(super) mod menu_icons;
mod nes;
mod pdf;
mod ppt;
mod soulsmod;
mod studio3d;
mod studio_home;
mod word;

pub use design::view_design_studio;
pub use design::svg_code::format_pretty_svg;
pub use excel::view_excel_studio;
pub use hub::view_office_hub;
pub use markdown::view_markdown_studio;
pub use medical::view_medical_studio;
pub use nes::view_nes_studio;
pub use pdf::view_pdf_studio;
pub use ppt::view_ppt_studio;
pub use soulsmod::view_soulsmod_studio;
pub use studio3d::view_studio3d;
pub use word::view_word_studio;

use crate::icons::tinted_svg_icon;
use crate::state::Message;
use crate::theme::{Palette, flat_button, rgba};
use crate::views::semibold_font;
use iced::widget::{button, row, text, tooltip};
use iced::{Alignment, Color, Element};

/// Refined Apple/Figma-style ghost back button shared across all 5 Studios (Design/Word/Excel/PPT/PDF).
pub(super) fn studio_back_button<'a>(p: Palette, msg: Message) -> Element<'a, Message> {
    let fg = rgba(p.ink_2);
    let ink1 = rgba(p.ink_1);
    let btn = button(
        row![
            tinted_svg_icon(
                "studio_back_chevron",
                r#"<path d="M14.5 6.2L8.7 12L14.5 17.8" stroke-width="2.1"/>"#,
                14.0,
                fg,
            ),
            text("创作台")
                .size(11.5)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(fg),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding([5, 8])
    .style(flat_button(Color::TRANSPARENT, p.bg_tint_hover, ink1, 8.0.into()))
    .on_press(msg);

    tooltip(
        btn,
        iced::widget::container(
            text("返回创作台")
                .size(11.0)
                .shaping(text::Shaping::Advanced)
                .color(Color::WHITE),
        )
        .padding([4, 8])
        .style(move |_| crate::theme::flat_surface(Color::from_rgba8(15, 23, 42, 0.92), 6.0.into())),
        tooltip::Position::Bottom,
    )
    .gap(5)
    .into()
}

//! Soft-Ceramic 3D primitive PNG icons (path-traced by qa-3d-core) + crisp warm-slate/coral
//! dual-tone SVG tool icons and shared QuickAgent warm-paper ceramic button/surface primitives.

use std::sync::OnceLock;

use iced::widget::{button, container, image, svg, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Vector};

use crate::state::Message;
use crate::theme::{Palette, flat_button, flat_surface, rgba};
use crate::views::{semibold_font, ui_font};

/// Warm coral-orange accent matching `studio3d.png`'s glazed ceramic ring.
pub(super) const CORAL_ACCENT: Color = Color::from_rgb(0.918, 0.416, 0.278); // #EA6A47
/// Calm QuickAgent emerald jade reserved strictly for the single primary CTA.
pub(super) const EMERALD_PRIMARY: Color = Color::from_rgb(0.071, 0.592, 0.435); // #12976F
pub(super) const EMERALD_HOVER: Color = Color::from_rgb(0.055, 0.510, 0.373);

const PRIM_CUBE_PNG: &[u8] = include_bytes!("../../../../../assets/studio3d-icons/cube.png");
const PRIM_SPHERE_PNG: &[u8] = include_bytes!("../../../../../assets/studio3d-icons/sphere.png");
const PRIM_CYLINDER_PNG: &[u8] = include_bytes!("../../../../../assets/studio3d-icons/cylinder.png");
const PRIM_TORUS_PNG: &[u8] = include_bytes!("../../../../../assets/studio3d-icons/torus.png");
const PRIM_PLANE_PNG: &[u8] = include_bytes!("../../../../../assets/studio3d-icons/plane.png");
const PRIM_CURVE_PNG: &[u8] = include_bytes!("../../../../../assets/studio3d-icons/curve.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CeramicPrimitive {
    Cube,
    Sphere,
    Cylinder,
    Torus,
    Plane,
    Curve,
}

fn primitive_handle(kind: CeramicPrimitive) -> image::Handle {
    static CUBE: OnceLock<image::Handle> = OnceLock::new();
    static SPHERE: OnceLock<image::Handle> = OnceLock::new();
    static CYLINDER: OnceLock<image::Handle> = OnceLock::new();
    static TORUS: OnceLock<image::Handle> = OnceLock::new();
    static PLANE: OnceLock<image::Handle> = OnceLock::new();
    static CURVE: OnceLock<image::Handle> = OnceLock::new();
    match kind {
        CeramicPrimitive::Cube => CUBE.get_or_init(|| image::Handle::from_bytes(PRIM_CUBE_PNG)).clone(),
        CeramicPrimitive::Sphere => SPHERE.get_or_init(|| image::Handle::from_bytes(PRIM_SPHERE_PNG)).clone(),
        CeramicPrimitive::Cylinder => CYLINDER.get_or_init(|| image::Handle::from_bytes(PRIM_CYLINDER_PNG)).clone(),
        CeramicPrimitive::Torus => TORUS.get_or_init(|| image::Handle::from_bytes(PRIM_TORUS_PNG)).clone(),
        CeramicPrimitive::Plane => PLANE.get_or_init(|| image::Handle::from_bytes(PRIM_PLANE_PNG)).clone(),
        CeramicPrimitive::Curve => CURVE.get_or_init(|| image::Handle::from_bytes(PRIM_CURVE_PNG)).clone(),
    }
}

pub(super) fn ceramic_primitive_icon<'a>(kind: CeramicPrimitive, size: f32) -> Element<'a, Message> {
    image(primitive_handle(kind))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(iced::ContentFit::Contain)
        .filter_method(image::FilterMethod::Linear)
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolIcon {
    Orbit,
    Pan,
    BoxSelect,
    Move,
    Rotate,
    Scale,
    Brush,
    Undo,
    Redo,
    PanelLeft,
    PanelRight,
    Grid,
    Axis,
    QuadView,
    ResetView,
    Projection,
    TabTransform,
    TabMaterial,
    TabModifiers,
    TabLighting,
    Eye,
    EyeOff,
    Play,
    Pause,
    ChevronDown,
}

fn color_hex(c: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub(super) fn tool_svg<'a>(kind: ToolIcon, size: f32, stroke: Color) -> Element<'a, Message> {
    let c = color_hex(stroke);
    let body = match kind {
        ToolIcon::Orbit => format!(
            r##"<circle cx="12" cy="12" r="4.2" stroke="{c}" stroke-width="1.6"/>
            <ellipse cx="12" cy="12" rx="9" ry="3.8" transform="rotate(-24 12 12)" stroke="{c}" stroke-width="1.5"/>
            <path d="M12 3v2M12 19v2" stroke="{c}" stroke-width="1.5"/>"##
        ),
        ToolIcon::Pan => format!(
            r##"<path d="M18 11V6.5a1.5 1.5 0 0 0-3 0V11M15 9.5V5a1.5 1.5 0 0 0-3 0v5.5M12 9.5V6a1.5 1.5 0 0 0-3 0v6.5" stroke="{c}" stroke-width="1.55"/>
            <path d="M9 12.5L7.6 10.7a1.5 1.5 0 0 0-2.4 1.8l3.1 5A4.8 4.8 0 0 0 12.4 20h1.1a4.5 4.5 0 0 0 4.5-4.5V11a1.5 1.5 0 0 0-3 0" stroke="{c}" stroke-width="1.55"/>"##
        ),
        ToolIcon::BoxSelect => format!(
            r##"<rect x="4" y="4" width="13" height="13" rx="2" stroke="{c}" stroke-width="1.6" stroke-dasharray="3 2.5"/>
            <path d="M14.5 14.5l5 2.2-2.2.8-.8 2.2-2-5.2z" fill="{c}" stroke="{c}" stroke-width="1.1"/>"##
        ),
        ToolIcon::Move => format!(
            r##"<path d="M12 3v18M3 12h18" stroke="{c}" stroke-width="1.7"/>
            <path d="M9.5 5.5L12 3l2.5 2.5M9.5 18.5L12 21l2.5-2.5M5.5 9.5L3 12l2.5 2.5M18.5 9.5L21 12l-2.5 2.5" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::Rotate => format!(
            r##"<path d="M19.5 11.5A7.5 7.5 0 1 1 16.8 6.2" stroke="{c}" stroke-width="1.7"/>
            <path d="M16.5 3.5v3.6h3.6" stroke="{c}" stroke-width="1.7"/>"##
        ),
        ToolIcon::Scale => format!(
            r##"<rect x="4" y="12" width="8" height="8" rx="1.6" stroke="{c}" stroke-width="1.6"/>
            <path d="M14 10l6-6M15.5 4H20v4.5" stroke="{c}" stroke-width="1.7"/>
            <path d="M4 9V5.5A1.5 1.5 0 0 1 5.5 4H10M20 14v4.5a1.5 1.5 0 0 1-1.5 1.5H15" stroke="{c}" stroke-width="1.4" opacity="0.65"/>"##
        ),
        ToolIcon::Brush => format!(
            r##"<path d="M19.5 4.5l-7.8 7.8" stroke="{c}" stroke-width="1.9"/>
            <path d="M11.6 12.4c-1.8-.3-3.6.7-4.3 2.3-.5 1.1-1.3 2-2.8 2.3 1.4 1.9 4.4 2.5 6.8 1.1 1.6-1 2.2-3 1.2-4.8z" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::Undo => format!(
            r##"<path d="M7.5 8H15a4.5 4.5 0 1 1 0 9h-3" stroke="{c}" stroke-width="1.7"/>
            <path d="M10 5.5L7.2 8 10 10.5" stroke="{c}" stroke-width="1.7"/>"##
        ),
        ToolIcon::Redo => format!(
            r##"<path d="M16.5 8H9a4.5 4.5 0 1 0 0 9h3" stroke="{c}" stroke-width="1.7"/>
            <path d="M14 5.5L16.8 8 14 10.5" stroke="{c}" stroke-width="1.7"/>"##
        ),
        ToolIcon::PanelLeft => format!(
            r##"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5" stroke="{c}" stroke-width="1.6"/>
            <path d="M9 4.5v15" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::PanelRight => format!(
            r##"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5" stroke="{c}" stroke-width="1.6"/>
            <path d="M15 4.5v15" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::Grid => format!(
            r##"<path d="M4 9h16M4 15h16M9 4v16M15 4v16" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::Axis => format!(
            r##"<path d="M12 4v8M12 12l6.8 4M12 12l-6.8 4" stroke="{c}" stroke-width="1.7"/>
            <circle cx="12" cy="12" r="1.8" fill="{c}"/>"##
        ),
        ToolIcon::QuadView => format!(
            r##"<rect x="4" y="4" width="6.5" height="6.5" rx="1.4" stroke="{c}" stroke-width="1.6"/>
            <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.4" stroke="{c}" stroke-width="1.6"/>
            <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.4" stroke="{c}" stroke-width="1.6"/>
            <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.4" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::ResetView => format!(
            r##"<path d="M12 4.5a7.5 7.5 0 1 1-6.5 3.8" stroke="{c}" stroke-width="1.6"/>
            <path d="M5.5 4.2v4.1h4.1" stroke="{c}" stroke-width="1.6"/>
            <circle cx="12" cy="12" r="2" fill="{c}"/>"##
        ),
        ToolIcon::Projection => format!(
            r##"<path d="M12 3.5l7.5 4.2v8.6L12 20.5l-7.5-4.2V7.7L12 3.5z" stroke="{c}" stroke-width="1.5"/>
            <path d="M12 12l7.5-4.3M12 12v8.5M12 12L4.5 7.7" stroke="{c}" stroke-width="1.4"/>"##
        ),
        ToolIcon::TabTransform => format!(
            r##"<path d="M12 4v16M4 12h16M9.8 6.2L12 4l2.2 2.2M9.8 17.8L12 20l2.2-2.2M6.2 9.8L4 12l2.2 2.2M17.8 9.8L20 12l-2.2 2.2" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::TabMaterial => format!(
            r##"<circle cx="12" cy="12" r="7.5" stroke="{c}" stroke-width="1.6"/>
            <path d="M12 4.5a7.5 7.5 0 0 1 0 15V4.5z" fill="{c}" opacity="0.24"/>
            <circle cx="9.2" cy="9.2" r="1.4" fill="{c}"/>"##
        ),
        ToolIcon::TabModifiers => format!(
            r##"<path d="M14.7 6.3a4 4 0 0 0-5.2 5.2L5 16l3 3 4.5-4.5a4 4 0 0 0 5.2-5.2l-2.3 2.3-2.2-2.2 1.5-3.1z" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::TabLighting => format!(
            r##"<path d="M9 17.5h6M10 20h4M12 4a5.2 5.2 0 0 0-3.2 9.3c.6.5 1 1.2 1.1 2h4.2c.1-.8.5-1.5 1.1-2A5.2 5.2 0 0 0 12 4z" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::Eye => format!(
            r##"<path d="M2.8 12s3.5-5.5 9.2-5.5S21.2 12 21.2 12s-3.5 5.5-9.2 5.5S2.8 12 2.8 12z" stroke="{c}" stroke-width="1.6"/>
            <circle cx="12" cy="12" r="2.4" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::EyeOff => format!(
            r##"<path d="M3.5 3.5l17 17M10.5 6.8A8.6 8.6 0 0 1 12 6.5c5.7 0 9.2 5.5 9.2 5.5a15 15 0 0 1-3.1 3.5M6.3 8.6A14.5 14.5 0 0 0 2.8 12s3.5 5.5 9.2 5.5c1.5 0 2.8-.4 4-.9" stroke="{c}" stroke-width="1.6"/>"##
        ),
        ToolIcon::Play => format!(r##"<path d="M8 6l10 6-10 6V6z" fill="{c}"/>"##),
        ToolIcon::Pause => format!(
            r##"<rect x="6.5" y="5.5" width="3.8" height="13" rx="1.2" fill="{c}"/>
            <rect x="13.7" y="5.5" width="3.8" height="13" rx="1.2" fill="{c}"/>"##
        ),
        ToolIcon::ChevronDown => format!(
            r##"<path d="M6.5 9.5L12 15l5.5-5.5" stroke="{c}" stroke-width="1.8"/>"##
        ),
    };
    let raw = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"##
    );
    svg(svg::Handle::from_memory(raw.into_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Tactile raised warm-ceramic active surface (used inside segmented tracks and floating HUDs).
pub(super) fn raised_ceramic_surface(p: Palette, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.bg_paper)),
        border: Border {
            color: rgba(p.ink_4).scale_alpha(0.28),
            width: 1.0,
            radius: radius.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.12, 0.10, 0.08, 0.08),
            offset: Vector::new(0.0, 1.5),
            blur_radius: 5.0,
        },
        ..Default::default()
    }
}

/// Translucent frosted warm-ceramic floating island overlaid inside the 3D viewport.
pub(super) fn floating_island_surface(p: Palette, radius: f32) -> container::Style {
    let mut bg = p.bg_paper;
    bg.a = 0.92;
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: rgba(p.ink_4).scale_alpha(0.24),
            width: 1.0,
            radius: radius.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.10, 0.08, 0.06, 0.10),
            offset: Vector::new(0.0, 2.5),
            blur_radius: 10.0,
        },
        ..Default::default()
    }
}

/// Calm segmented pill button: raised warm-white ceramic when active, transparent when idle.
pub(super) fn segment_btn<'a>(
    label: &'a str,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let fg = if active { rgba(p.ink_1) } else { rgba(p.ink_2) };
    button(
        text(label)
            .size(11.4)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([5, 11])
    .style(move |_, status| {
        if active {
            button::Style {
                background: Some(Background::Color(p.bg_paper)),
                text_color: fg,
                border: Border {
                    color: rgba(p.ink_4).scale_alpha(0.26),
                    width: 1.0,
                    radius: 7.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.10, 0.08, 0.06, 0.07),
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 4.0,
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => p.bg_tint_hover,
                _ => Color::TRANSPARENT,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: fg,
                border: Border {
                    radius: 7.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }
    })
    .on_press(msg)
    .into()
}

/// Crisp icon button with warm-paper tooltip; optional coral focus ring for active 3D tools.
pub(super) fn ceramic_icon_btn<'a>(
    icon: ToolIcon,
    tip: &'static str,
    active: bool,
    coral_accent: bool,
    size: f32,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let ink1 = rgba(p.ink_1);
    let fg = if active {
        if coral_accent { CORAL_ACCENT } else { ink1 }
    } else {
        rgba(p.ink_2)
    };
    let btn = button(
        container(tool_svg(icon, 16.0, fg))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_, status| {
        if active {
            button::Style {
                background: Some(Background::Color(p.bg_paper)),
                text_color: fg,
                border: Border {
                    color: if coral_accent {
                        CORAL_ACCENT.scale_alpha(0.42)
                    } else {
                        rgba(p.ink_4).scale_alpha(0.32)
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.10, 0.08, 0.06, 0.08),
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 4.0,
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => p.bg_tint_hover,
                _ => Color::TRANSPARENT,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: fg,
                border: Border {
                    radius: 8.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }
    })
    .on_press(msg);

    tooltip(
        btn,
        container(
            text(tip)
                .size(10.8)
                .font(ui_font())
                .shaping(text::Shaping::Advanced)
                .color(ink1),
        )
        .padding([4, 8])
        .style(move |_| raised_ceramic_surface(p, 6.0)),
        tooltip::Position::Bottom,
    )
    .into()
}

/// Subtle ceramic secondary pill button (replaces old bright mint-green toolbar_pill overload).
pub(super) fn subtle_pill<'a>(
    label: &'a str,
    active: bool,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let bg = if active { p.bg_paper } else { p.bg_tint_panel };
    let hover = if active { p.bg_paper } else { p.bg_tint_hover };
    let fg = if active { rgba(p.ink_1) } else { rgba(p.ink_2) };
    button(
        text(label)
            .size(11.0)
            .font(if active { semibold_font() } else { ui_font() })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .color(fg),
    )
    .padding([4, 9])
    .style(move |t, s| {
        let mut st = flat_button(bg, hover, fg, 7.0.into())(t, s);
        if active {
            st.border = Border {
                color: CORAL_ACCENT.scale_alpha(0.45),
                width: 1.0,
                radius: 7.0.into(),
            };
        }
        st
    })
    .on_press(msg)
    .into()
}

/// The single calm QuickAgent emerald CTA button (Export / Render).
pub(super) fn primary_emerald_btn<'a>(
    label: &'a str,
    p: Palette,
    msg: Message,
) -> Element<'a, Message> {
    let _ = p;
    button(
        iced::widget::row![
            text(label)
                .size(11.6)
                .font(semibold_font())
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced)
                .color(Color::WHITE),
            tool_svg(ToolIcon::ChevronDown, 13.0, Color::WHITE),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(flat_button(
        EMERALD_PRIMARY,
        EMERALD_HOVER,
        Color::WHITE,
        8.0.into(),
    ))
    .on_press(msg)
    .into()
}

/// Simple flat warm-paper container helper.
pub(super) fn paper_card(p: Palette, radius: f32) -> container::Style {
    flat_surface(p.bg_paper, radius.into()).border(Border {
        color: rgba(p.ink_4).scale_alpha(0.18),
        width: 1.0,
        radius: radius.into(),
    })
}

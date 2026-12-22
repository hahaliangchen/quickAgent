use crate::font_engine::TextSpan;
use crate::theme::{PaperTone, rgba};
use crate::widgets::{OwnedTextSpan, selectable_rich_text, selectable_rich_text_with_links};
use cosmic_text::Weight as CosmicWeight;
use iced::font::{Style as FontStyle, Weight as FontWeight};
use iced::widget::text::{LineHeight, Shaping, Wrapping};
use iced::{Element, Font, Length, Pixels};
use std::cell::RefCell;

/// Unified display-aware text renderer backed directly by iced's native GPU `cryoglyph`
/// glyph atlas (`iced::widget::text` & `SelectableRichText` `Paragraph`).
/// Zero CPU bitmap resampling -> razor-sharp glyphs at 100%/125%/150%/200% DPI.
pub struct MacTextCache {
    tone: RefCell<PaperTone>,
}

impl MacTextCache {
    pub fn new(tone: PaperTone, _scale_factor: f32) -> Self {
        Self {
            tone: RefCell::new(tone),
        }
    }

    pub fn sync_display(&self, tone: PaperTone, _scale_factor: f32) {
        *self.tone.borrow_mut() = tone;
    }

    fn selection_color(&self) -> iced::Color {
        if self.tone.borrow().is_dark() {
            iced::Color::from_rgba8(0x29, 0xBE, 0x8F, 0.34)
        } else {
            iced::Color::from_rgba8(0x1D, 0x9E, 0x75, 0.24)
        }
    }

    /// Render crisp native GPU text (non-selectable, suitable inside interactive buttons
    /// such as sidebar session rows and hero titles).
    pub fn render_text<'a, M: 'a>(
        &self,
        content: &str,
        font_size: f32,
        line_height: f32,
        max_width: f32,
        color: [u8; 4],
        weight: CosmicWeight,
        mono: bool,
    ) -> Element<'a, M> {
        let font = resolve_iced_font(weight, false, mono);
        iced::widget::text(content.to_string())
            .size(font_size)
            .line_height(LineHeight::Absolute(Pixels(line_height)))
            .font(font)
            .shaping(Shaping::Advanced)
            .wrapping(Wrapping::WordOrGlyph)
            .color(rgba(color))
            .width(Length::Fixed(max_width.max(16.0)))
            .into()
    }

    /// Render crisp native GPU text with 1:1 mouse drag-to-select, double/triple click,
    /// cross-block selection, and `Ctrl+C` / `Cmd+C` (plus right-click) copy.
    pub fn render_selectable_text<'a, M: Clone + 'a>(
        &self,
        content: &str,
        font_size: f32,
        line_height: f32,
        max_width: f32,
        color: [u8; 4],
        weight: CosmicWeight,
        mono: bool,
    ) -> Element<'a, M> {
        let font = resolve_iced_font(weight, false, mono);
        let c = rgba(color);
        let sel = self.selection_color();
        selectable_rich_text(
            vec![OwnedTextSpan::new(content, c, font)],
            font_size,
            line_height,
            max_width,
            font,
            c,
            sel,
        )
    }

    /// Render crisp native GPU rich-styled spans (bold, italic, inline code, links) with
    /// 1:1 mouse drag-to-select & copy.
    pub fn render_selectable_spans<'a, M: Clone + 'a>(
        &self,
        spans: &[TextSpan<'_>],
        font_size: f32,
        line_height: f32,
        max_width: f32,
    ) -> Element<'a, M> {
        let base_font = crate::views::ui_font();
        let default_color = spans
            .first()
            .map(|s| rgba(s.color))
            .unwrap_or(iced::Color::BLACK);
        let owned: Vec<OwnedTextSpan> = spans
            .iter()
            .map(|s| {
                let w = if s.bold {
                    CosmicWeight::BOLD
                } else {
                    CosmicWeight::NORMAL
                };
                OwnedTextSpan::new(s.text, rgba(s.color), resolve_iced_font(w, s.italic, s.mono))
            })
            .collect();
        selectable_rich_text(
            owned,
            font_size,
            line_height,
            max_width,
            base_font,
            default_color,
            self.selection_color(),
        )
    }

    /// Render pre-tokenized owned spans with optional per-span clickable link messages
    /// while preserving full 1:1 mouse drag-to-select and copy across the paragraph.
    pub fn render_selectable_linked_spans<'a, M: Clone + 'a>(
        &self,
        spans: Vec<OwnedTextSpan>,
        span_links: Vec<(usize, M)>,
        font_size: f32,
        line_height: f32,
        max_width: f32,
    ) -> Element<'a, M> {
        let base_font = crate::views::ui_font();
        let default_color = spans
            .first()
            .map(|s| s.color)
            .unwrap_or(iced::Color::BLACK);
        selectable_rich_text_with_links(
            spans,
            span_links,
            font_size,
            line_height,
            max_width,
            base_font,
            default_color,
            self.selection_color(),
            None,
        )
    }

    /// Render pre-tokenized owned spans (e.g. syntax-highlighted code blocks) with
    /// 1:1 mouse drag-to-select & copy using the current theme's selection highlight.
    pub fn render_selectable_owned_spans<'a, M: Clone + 'a>(
        &self,
        spans: Vec<OwnedTextSpan>,
        font_size: f32,
        line_height: f32,
        max_width: f32,
        base_font: Font,
        default_color: iced::Color,
    ) -> Element<'a, M> {
        selectable_rich_text(
            spans,
            font_size,
            line_height,
            max_width,
            base_font,
            default_color,
            self.selection_color(),
        )
    }
}

pub(crate) fn resolve_iced_font(weight: CosmicWeight, italic: bool, mono: bool) -> Font {
    let mut font = if mono {
        crate::views::mono_font()
    } else if weight.0 >= 700 {
        crate::views::bold_font()
    } else if weight.0 >= 600 {
        crate::views::semibold_font()
    } else if weight.0 >= 500 {
        Font {
            weight: FontWeight::Medium,
            ..crate::views::ui_font()
        }
    } else {
        crate::views::ui_font()
    };
    if italic {
        font.style = FontStyle::Italic;
    }
    font
}

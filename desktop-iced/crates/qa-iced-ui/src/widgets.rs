use crate::font_engine::{RasterizedText, SelectableGlyph, SelectableLine, SelectableTextLayout};
use crate::theme::{flat_surface, leaf_dual_radius};
use iced::advanced::clipboard::Kind as ClipboardKind;
use iced::advanced::image as adv_image;
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::text::{self as adv_text, Paragraph as _};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Key};
use iced::widget::image::{FilterMethod, Handle as ImageHandle};
use iced::widget::{container, image, stack, text};
use iced::{
    Alignment, Border, Color, Element, Event, Font, Length, Padding, Pixels, Point, Rectangle,
    Renderer, Size, Theme, Vector, mouse,
};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Cached Mac-2x rasterized text bitmap (kept for legacy compatibility / tests).
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct CachedMacText {
    pub handle: ImageHandle,
    pub logical_width: f32,
    pub logical_height: f32,
    pub layout: Arc<SelectableTextLayout>,
}

impl From<RasterizedText> for CachedMacText {
    fn from(r: RasterizedText) -> Self {
        Self {
            handle: ImageHandle::from_rgba(r.pixel_width, r.pixel_height, r.pixels),
            logical_width: r.logical_width,
            logical_height: r.logical_height,
            layout: r.layout,
        }
    }
}

#[allow(dead_code)]
impl CachedMacText {
    pub fn view<'a, M: 'a>(&self) -> Element<'a, M> {
        image(self.handle.clone())
            .width(Length::Fixed(self.logical_width))
            .height(Length::Fixed(self.logical_height))
            .content_fit(iced::ContentFit::Contain)
            .filter_method(FilterMethod::Linear)
            .into()
    }
}

/// Owned styled text run for native GPU-crisp `SelectableRichText` (`cryoglyph` `Paragraph`).
#[derive(Debug, Clone)]
pub struct OwnedTextSpan {
    pub text: String,
    pub color: Color,
    pub font: Font,
    pub underline: bool,
    pub strikethrough: bool,
}

impl OwnedTextSpan {
    pub fn new(text: impl Into<String>, color: Color, font: Font) -> Self {
        Self { text: text.into(), color, font, underline: false, strikethrough: false }
    }
}

// =========================================================================
// NATIVE DRAG-TO-SELECT & COPY FOR MAC-2X TEXT (SINGLE & CROSS-BLOCK)
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionMode {
    None,
    Drag,
    ExactOwner {
        owner_id: u64,
        start: usize,
        end: usize,
    },
}

struct SelectionCoordinator {
    mode: SelectionMode,
    dragging: bool,
    /// Stable widget ID that initiated the drag — ONLY this widget updates `focus_pt`
    /// from its own `Scrollable`-translated `cursor.land().position()` so scroll offsets
    /// always match 1:1 with `layout.bounds()`.
    anchor_owner_id: u64,
    anchor_bounds: Rectangle,
    anchor_pt: Point,
    focus_pt: Point,
    /// Exact `content_pos - window_pos` offset captured while cursor is inside the Scrollable,
    /// so dragging past the viewport edge keeps tracking smoothly without stopping or jumping.
    scroll_offset: Option<Vector>,
    last_press_pos: Option<Point>,
    copied_at: Option<Instant>,
    slices: HashMap<u64, (f32, f32, String)>,
}

impl Default for SelectionCoordinator {
    fn default() -> Self {
        Self {
            mode: SelectionMode::None,
            dragging: false,
            anchor_owner_id: 0,
            anchor_bounds: Rectangle::default(),
            anchor_pt: Point::ORIGIN,
            focus_pt: Point::ORIGIN,
            scroll_offset: None,
            last_press_pos: None,
            copied_at: None,
            slices: HashMap::new(),
        }
    }
}

impl SelectionCoordinator {
    fn clear(&mut self) {
        self.mode = SelectionMode::None;
        self.dragging = false;
        self.anchor_owner_id = 0;
        self.scroll_offset = None;
        self.copied_at = None;
        self.slices.clear();
    }

    fn start_drag(&mut self, owner_id: u64, pos: Point, bounds: Rectangle) {
        self.mode = SelectionMode::Drag;
        self.dragging = true;
        self.anchor_owner_id = owner_id;
        self.anchor_bounds = bounds;
        self.anchor_pt = pos;
        self.focus_pt = pos;
        self.scroll_offset = None;
        self.last_press_pos = Some(pos);
        self.copied_at = None;
        self.slices.clear();
    }

    fn set_exact(
        &mut self,
        owner_id: u64,
        pos: Point,
        bounds: Rectangle,
        start: usize,
        end: usize,
        text: String,
    ) {
        self.mode = SelectionMode::ExactOwner {
            owner_id,
            start,
            end,
        };
        self.dragging = false;
        self.anchor_owner_id = owner_id;
        self.anchor_bounds = bounds;
        self.anchor_pt = pos;
        self.focus_pt = pos;
        self.last_press_pos = Some(pos);
        self.copied_at = None;
        self.slices.clear();
        if !text.is_empty() {
            self.slices.insert(owner_id, (bounds.y, bounds.x, text));
        }
    }

    fn compute_local_range(
        &self,
        widget_id: u64,
        bounds: Rectangle,
        layout: &SelectableTextLayout,
    ) -> Option<(usize, usize)> {
        match self.mode {
            SelectionMode::None => None,
            SelectionMode::ExactOwner {
                owner_id,
                start,
                end,
            } => {
                if owner_id == widget_id && start < end {
                    Some((start, end))
                } else {
                    None
                }
            }
            SelectionMode::Drag => {
                if layout.plain_text.is_empty() {
                    return None;
                }
                let anchor_y0 = self.anchor_bounds.y;
                let anchor_y1 = self.anchor_bounds.y + self.anchor_bounds.height;
                let full_len = layout.plain_text.len();

                // Case 1: Focus is still within the anchor block's vertical band ->
                // pure single-block drag with zero horizontal-wobble flipping!
                if self.focus_pt.y >= anchor_y0 && self.focus_pt.y < anchor_y1 {
                    if widget_id != self.anchor_owner_id {
                        return None;
                    }
                    let a = layout.hit_test(
                        self.anchor_pt.x - bounds.x,
                        self.anchor_pt.y - bounds.y,
                    );
                    let b = layout.hit_test(
                        self.focus_pt.x - bounds.x,
                        self.focus_pt.y - bounds.y,
                    );
                    return if a != b {
                        Some((a.min(b), a.max(b)))
                    } else {
                        None
                    };
                }

                // Multi-block drag: keep selection inside the same horizontal column
                // (prevents chat drag from spilling into an adjacent Right Panel preview).
                if bounds.x > self.anchor_bounds.x + self.anchor_bounds.width + 260.0
                    || bounds.x + bounds.width < self.anchor_bounds.x - 260.0
                {
                    return None;
                }

                let y0 = bounds.y;
                let y1 = bounds.y + bounds.height;

                if self.focus_pt.y >= anchor_y1 {
                    // Case 2: Downward multi-block drag (anchor block -> focus block below)
                    if widget_id == self.anchor_owner_id {
                        let a = layout.hit_test(
                            self.anchor_pt.x - bounds.x,
                            self.anchor_pt.y - bounds.y,
                        );
                        return if a < full_len {
                            Some((a, full_len))
                        } else {
                            None
                        };
                    }
                    if y1 <= anchor_y1 || y0 > self.focus_pt.y {
                        return None;
                    }
                    if self.focus_pt.y >= y0 && self.focus_pt.y < y1 {
                        let b = layout.hit_test(
                            self.focus_pt.x - bounds.x,
                            self.focus_pt.y - bounds.y,
                        );
                        if b > 0 { Some((0, b)) } else { None }
                    } else {
                        // Strictly between anchor block and focus block
                        Some((0, full_len))
                    }
                } else {
                    // Case 3: Upward multi-block drag (focus block above -> anchor block)
                    if widget_id == self.anchor_owner_id {
                        let a = layout.hit_test(
                            self.anchor_pt.x - bounds.x,
                            self.anchor_pt.y - bounds.y,
                        );
                        return if a > 0 { Some((0, a)) } else { None };
                    }
                    if y0 >= anchor_y0 || y1 <= self.focus_pt.y {
                        return None;
                    }
                    if self.focus_pt.y >= y0 && self.focus_pt.y < y1 {
                        let b = layout.hit_test(
                            self.focus_pt.x - bounds.x,
                            self.focus_pt.y - bounds.y,
                        );
                        if b < full_len {
                            Some((b, full_len))
                        } else {
                            None
                        }
                    } else {
                        // Strictly between focus block and anchor block
                        Some((0, full_len))
                    }
                }
            }
        }
    }

    fn combined_text(&self) -> Option<String> {
        if self.slices.is_empty() {
            return None;
        }
        let mut ordered: Vec<(f32, f32, &str)> = self
            .slices
            .values()
            .filter(|(_, _, s)| !s.is_empty())
            .map(|(y, x, s)| (*y, *x, s.as_str()))
            .collect();
        if ordered.is_empty() {
            return None;
        }
        ordered.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        let joined: Vec<&str> = ordered.into_iter().map(|(_, _, s)| s).collect();
        Some(joined.join("\n"))
    }
}

fn selection_coordinator() -> &'static Mutex<SelectionCoordinator> {
    static COORD: OnceLock<Mutex<SelectionCoordinator>> = OnceLock::new();
    COORD.get_or_init(|| Mutex::new(SelectionCoordinator::default()))
}

/// Copy the currently highlighted `SelectableRichText` text and mark the floating pill as copied.
pub(crate) fn copy_active_selection() -> Option<String> {
    let mut coord = selection_coordinator().lock().ok()?;
    let selected = coord.combined_text()?;
    coord.copied_at = Some(Instant::now());
    Some(selected)
}

fn internal_clipboard_mirror() -> &'static Mutex<Option<(String, Instant)>> {
    static MIRROR: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
    MIRROR.get_or_init(|| Mutex::new(None))
}

/// Record text copied inside QuickAgent so Wayland self-read quirks can never drop an in-app paste.
pub fn record_internal_clipboard_copy(text: &str) {
    if !text.is_empty()
        && let Ok(mut guard) = internal_clipboard_mirror().lock()
    {
        *guard = Some((text.to_string(), Instant::now()));
    }
}

/// Return the most recent in-app copied text (used strictly as fallback when OS clipboard read is empty).
pub fn recent_internal_clipboard_copy() -> Option<String> {
    internal_clipboard_mirror()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|(s, _)| s.clone()))
}

type NativeParagraph = <Renderer as adv_text::Renderer>::Paragraph;

/// Build exact logical-pixel glyph hit-test layout directly from iced's native `cryoglyph`
/// `Paragraph::buffer()`, guaranteeing 0.0px error between rendered GPU glyphs and mouse selection.
fn selectable_layout_from_paragraph(paragraph: &NativeParagraph) -> SelectableTextLayout {
    let buffer = paragraph.buffer();
    let mut plain_text = String::new();
    let mut line_base_offsets = Vec::with_capacity(buffer.lines.len());
    for (i, line) in buffer.lines.iter().enumerate() {
        if i > 0 {
            plain_text.push('\n');
        }
        line_base_offsets.push(plain_text.len());
        plain_text.push_str(line.text());
    }

    let mut sel_lines = Vec::new();
    for run in buffer.layout_runs() {
        let base = line_base_offsets.get(run.line_i).copied().unwrap_or(0);
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for g in run.glyphs {
            let b0 = (base + g.start).min(plain_text.len());
            let b1 = (base + g.end).min(plain_text.len());
            glyphs.push(SelectableGlyph {
                x0: g.x,
                x1: g.x + g.w,
                byte_start: b0,
                byte_end: b1,
            });
        }
        let line_start = glyphs.iter().map(|g| g.byte_start).min().unwrap_or(base);
        let line_end = glyphs
            .iter()
            .map(|g| g.byte_end)
            .max()
            .unwrap_or(line_start);
        sel_lines.push(SelectableLine {
            y_top: run.line_top,
            y_bottom: run.line_top + run.line_height,
            byte_start: line_start,
            byte_end: line_end,
            glyphs,
        });
    }
    SelectableTextLayout {
        plain_text,
        lines: sel_lines,
    }
}

struct SelectableTextState {
    id: u64,
    last_click_time: Option<Instant>,
    last_click_pos: Point,
    pressed_link_pos: Option<Point>,
    click_count: u8,
    paragraph: NativeParagraph,
    layout: SelectableTextLayout,
    cached_key: (u64, u32),
}

impl Default for SelectableTextState {
    fn default() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            last_click_time: None,
            last_click_pos: Point::ORIGIN,
            pressed_link_pos: None,
            click_count: 0,
            paragraph: NativeParagraph::default(),
            layout: SelectableTextLayout::default(),
            cached_key: (0, 0),
        }
    }
}

/// Native GPU-crisp (`cryoglyph` `Paragraph`) rich-text widget with 1:1 mouse drag selection,
/// double-click word/CJK selection, triple-click block selection, cross-block drag,
/// and `Ctrl+C` / `Cmd+C` (plus right-click) clipboard copy.
struct SelectableRichText<Message> {
    on_press: Option<Message>,
    spans: Vec<OwnedTextSpan>,
    span_links: Vec<(usize, Message)>,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    base_font: Font,
    default_color: Color,
    selection_color: Color,
    content_hash: u64,
}

impl<Message> SelectableRichText<Message> {
    fn span_link_at(&self, paragraph: &NativeParagraph, local: Point) -> Option<&Message> {
        for (span_idx, msg) in &self.span_links {
            for region in paragraph.span_bounds(*span_idx) {
                let hit = Rectangle {
                    x: region.x - 1.0,
                    y: region.y - 2.0,
                    width: region.width + 2.0,
                    height: region.height + 4.0,
                };
                if hit.contains(local) {
                    return Some(msg);
                }
            }
        }
        None
    }
}

pub fn selectable_rich_text<'a, M: Clone + 'a>(
    spans: Vec<OwnedTextSpan>,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    base_font: Font,
    default_color: Color,
    selection_color: Color,
) -> Element<'a, M> {
    selectable_rich_text_with_links(
        spans,
        Vec::new(),
        font_size,
        line_height,
        max_width,
        base_font,
        default_color,
        selection_color,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn selectable_rich_text_on_press<'a, M: Clone + 'a>(
    spans: Vec<OwnedTextSpan>, font_size: f32, line_height: f32, max_width: f32,
    base_font: Font, default_color: Color, selection_color: Color, on_press: Option<M>,
) -> Element<'a, M> {
    selectable_rich_text_with_links(
        spans,
        Vec::new(),
        font_size,
        line_height,
        max_width,
        base_font,
        default_color,
        selection_color,
        on_press,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn selectable_rich_text_with_links<'a, M: Clone + 'a>(
    spans: Vec<OwnedTextSpan>,
    span_links: Vec<(usize, M)>,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    base_font: Font,
    default_color: Color,
    selection_color: Color,
    on_press: Option<M>,
) -> Element<'a, M> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for s in &spans {
        s.text.hash(&mut h);
        color_to_rgba8(s.color).hash(&mut h);
        format!("{:?}", s.font).hash(&mut h);
        s.underline.hash(&mut h);
        s.strikethrough.hash(&mut h);
    }
    (font_size * 10.0).round().to_bits().hash(&mut h);
    (line_height * 10.0).round().to_bits().hash(&mut h);
    let content_hash = h.finish();

    Element::new(SelectableRichText {
        on_press,
        spans,
        span_links,
        font_size,
        line_height,
        max_width,
        base_font,
        default_color,
        selection_color,
        content_hash,
    })
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for SelectableRichText<Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SelectableTextState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SelectableTextState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        let state = tree.state.downcast_mut::<SelectableTextState>();
        let max_w = limits.max().width.min(self.max_width).max(16.0);
        let key = (self.content_hash, (max_w * 4.0).round() as u32);
        if state.cached_key != key {
            let adv_spans: Vec<adv_text::Span<'_, (), Font>> = self
                .spans
                .iter()
                .map(|s| {
                    adv_text::Span::new(s.text.as_str())
                        .color(s.color)
                        .font(s.font)
                })
                .collect();
            state.paragraph = NativeParagraph::with_spans(adv_text::Text {
                content: adv_spans.as_slice(),
                bounds: Size::new(max_w, f32::INFINITY),
                size: Pixels(self.font_size),
                line_height: adv_text::LineHeight::Absolute(Pixels(self.line_height)),
                font: self.base_font,
                align_x: adv_text::Alignment::Default,
                align_y: iced::alignment::Vertical::Top,
                shaping: adv_text::Shaping::Advanced,
                wrapping: adv_text::Wrapping::WordOrGlyph,
            });
            state.layout = selectable_layout_from_paragraph(&state.paragraph);
            state.cached_key = key;
        }
        let min = state.paragraph.min_bounds();
        Node::new(limits.resolve(
            Length::Shrink,
            Length::Shrink,
            Size::new(min.width.ceil().min(max_w), min.height.ceil().max(1.0)),
        ))
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, _renderer: &Renderer, op: &mut dyn Operation) {
        let state = tree.state.downcast_ref::<SelectableTextState>();
        op.text(None, layout.bounds(), &state.layout.plain_text);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if shell.is_event_captured() {
            return;
        }
        let state = tree.state.downcast_mut::<SelectableTextState>();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if over {
                        if let Some(message) = &self.on_press { shell.publish(message.clone()); }
                        let now = Instant::now();
                        let rapid = state.last_click_time.is_some_and(|t| {
                            now.duration_since(t).as_millis() <= 380
                                && (pos.x - state.last_click_pos.x).hypot(pos.y - state.last_click_pos.y)
                                    <= 6.0
                        });
                        state.click_count = if rapid {
                            (state.click_count % 3) + 1
                        } else {
                            1
                        };
                        state.last_click_time = Some(now);
                        state.last_click_pos = pos;
                        let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                        state.pressed_link_pos = (!self.span_links.is_empty()
                            && self.span_link_at(&state.paragraph, local).is_some())
                        .then_some(pos);

                        if let Ok(mut coord) = selection_coordinator().lock() {
                            match state.click_count {
                                2 => {
                                    let idx = state
                                        .layout
                                        .hit_test(pos.x - bounds.x, pos.y - bounds.y);
                                    let (s, e) = state.layout.word_bounds_at(idx);
                                    let txt = state.layout.slice(s, e).to_string();
                                    coord.set_exact(state.id, pos, bounds, s, e, txt);
                                }
                                3 => {
                                    let full = state.layout.plain_text.len();
                                    let txt = state.layout.plain_text.clone();
                                    coord.set_exact(state.id, pos, bounds, 0, full, txt);
                                }
                                _ => {
                                    coord.start_drag(state.id, pos, bounds);
                                }
                            }
                        }
                        shell.capture_event();
                        shell.request_redraw();
                    } else if let Ok(mut coord) = selection_coordinator().lock() {
                        state.pressed_link_pos = None;
                        // Clicking outside clears an existing selection (unless another SelectableRichText
                        // just started a new selection at this exact cursor coordinate).
                        if coord.mode != SelectionMode::None && coord.last_press_pos != Some(pos) {
                            coord.clear();
                            shell.request_redraw();
                        }
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                // CRITICAL: Always prefer `cursor.land().position()` (translated by Scrollable into
                // content space matching `layout.bounds()`), falling back to `position + scroll_offset`
                // only if the pointer temporarily leaves the Scrollable viewport mid-drag.
                if let Ok(mut coord) = selection_coordinator().lock()
                    && coord.dragging
                    && coord.anchor_owner_id == state.id
                {
                    let resolved_pos = if let Some(content_pos) = cursor.land().position() {
                        coord.scroll_offset = Some(Vector::new(
                            content_pos.x - position.x,
                            content_pos.y - position.y,
                        ));
                        Some(content_pos)
                    } else {
                        coord.scroll_offset.map(|off| {
                            Point::new(position.x + off.x, position.y + off.y)
                        })
                    };
                    if let Some(pos) = resolved_pos {
                        if coord.focus_pt != pos {
                            coord.focus_pt = pos;
                            coord.anchor_bounds = bounds;
                            // Update anchor slice immediately (never wipe slices before next draw)
                            if let Some((a, b)) =
                                coord.compute_local_range(state.id, bounds, &state.layout)
                            {
                                let slice = state.layout.slice(a, b);
                                if !slice.is_empty() {
                                    coord.slices.insert(
                                        state.id,
                                        (bounds.y, bounds.x, slice.to_string()),
                                    );
                                } else {
                                    coord.slices.remove(&state.id);
                                }
                            } else {
                                coord.slices.remove(&state.id);
                            }
                            shell.request_redraw();
                        }
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(start_pos) = state.pressed_link_pos.take()
                    && state.click_count == 1
                    && let Some(pos) = cursor.position_over(bounds)
                    && (pos.x - start_pos.x).hypot(pos.y - start_pos.y) <= 6.0
                {
                    let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                    if let Some(msg) = self.span_link_at(&state.paragraph, local) {
                        shell.publish(msg.clone());
                        if let Ok(mut coord) = selection_coordinator().lock() {
                            coord.clear();
                        }
                        shell.capture_event();
                        shell.request_redraw();
                        return;
                    }
                }
                if let Ok(mut coord) = selection_coordinator().lock()
                    && coord.dragging
                    && coord.anchor_owner_id == state.id
                {
                    if let Some(pos) = cursor.land().position() {
                        coord.focus_pt = pos;
                        coord.anchor_bounds = bounds;
                    }
                    if let Some((a, b)) =
                        coord.compute_local_range(state.id, bounds, &state.layout)
                    {
                        let slice = state.layout.slice(a, b);
                        if !slice.is_empty() {
                            coord.slices.insert(
                                state.id,
                                (bounds.y, bounds.x, slice.to_string()),
                            );
                        }
                    }
                    coord.dragging = false;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if over
                    && let Ok(mut coord) = selection_coordinator().lock()
                    && let Some(selected) = coord.combined_text()
                {
                    coord.copied_at = Some(Instant::now());
                    record_internal_clipboard_copy(&selected);
                    clipboard.write(ClipboardKind::Standard, selected);
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                if let Ok(mut coord) = selection_coordinator().lock()
                    && coord.mode != SelectionMode::None
                {
                    coord.clear();
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            }) if modifiers.command()
                && !modifiers.shift()
                && !modifiers.alt()
                && (key.to_latin(*physical_key) == Some('c')
                    || matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("c"))) =>
            {
                if let Ok(mut coord) = selection_coordinator().lock()
                    && let Some(selected) = coord.combined_text()
                {
                    coord.copied_at = Some(Instant::now());
                    record_internal_clipboard_copy(&selected);
                    clipboard.write(ClipboardKind::Standard, selected);
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let dragging = selection_coordinator()
            .lock()
            .is_ok_and(|c| c.dragging);
        if !dragging
            && !self.span_links.is_empty()
            && let Some(pos) = cursor.position_over(layout.bounds())
        {
            let local = Point::new(pos.x - layout.bounds().x, pos.y - layout.bounds().y);
            let state = tree.state.downcast_ref::<SelectableTextState>();
            if self.span_link_at(&state.paragraph, local).is_some() {
                return mouse::Interaction::Pointer;
            }
        }
        if dragging || cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<SelectableTextState>();

        let local_range = if let Ok(mut coord) = selection_coordinator().lock() {
            let range = coord.compute_local_range(state.id, bounds, &state.layout);
            if let Some((a, b)) = range {
                let slice = state.layout.slice(a, b);
                if !slice.is_empty() {
                    coord
                        .slices
                        .insert(state.id, (bounds.y, bounds.x, slice.to_string()));
                } else {
                    coord.slices.remove(&state.id);
                }
            } else {
                coord.slices.remove(&state.id);
            }
            range
        } else {
            None
        };

        if let Some((a, b)) = local_range {
            for (rx, ry, rw, rh) in state.layout.selection_rects(a, b) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle {
                            x: bounds.x + rx,
                            y: bounds.y + ry,
                            width: rw,
                            height: rh,
                        },
                        border: Border {
                            radius: 3.0.into(),
                            ..Border::default()
                        },
                        ..renderer::Quad::default()
                    },
                    self.selection_color,
                );
            }
        }

        for (index, span) in self.spans.iter().enumerate() {
            if !span.underline && !span.strikethrough {
                continue;
            }
            let baseline = (self.font_size + self.line_height) / 2.0;
            for region in state.paragraph.span_bounds(index) {
                let offsets = [
                    (span.underline, baseline - self.font_size * 0.08),
                    (span.strikethrough, baseline - self.font_size / 2.0),
                ];
                for (visible, offset) in offsets {
                    if !visible {
                        continue;
                    }
                    let line = Rectangle {
                        x: bounds.x + region.x,
                        y: bounds.y + region.y + offset,
                        width: region.width,
                        height: 1.0,
                    };
                    if let Some(bounds) = line.intersection(viewport) {
                        renderer.fill_quad(renderer::Quad { bounds, ..Default::default() }, span.color);
                    }
                }
            }
        }

        adv_text::Renderer::fill_paragraph(
            renderer,
            &state.paragraph,
            bounds.position(),
            self.default_color,
            *viewport,
        );
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        _layout: Layout<'a>,
        _renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        let state = tree.state.downcast_ref::<SelectableTextState>();
        let (focus_pt, copied) = {
            let coord = selection_coordinator().lock().ok()?;
            if coord.dragging
                || coord.mode == SelectionMode::None
                || coord.anchor_owner_id != state.id
                || coord.combined_text().is_none()
            {
                return None;
            }
            (coord.focus_pt, coord.copied_at.is_some())
        };
        let luma = self.default_color.r * 0.3
            + self.default_color.g * 0.6
            + self.default_color.b * 0.1;
        Some(overlay::Element::new(Box::new(
            crate::selection_toolbar::SelectionCopyOverlay {
                focus_pt,
                translation,
                viewport: *viewport,
                dark: luma > 0.55,
                copied,
                is_hovered: false,
            },
        )))
    }
}

/// Tiny brand dual-leaf dot (`8x8` or `9x9`) replacing generic round bullets.
pub fn leaf_dot<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    container(iced::widget::space())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| flat_surface(color, leaf_dual_radius()))
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RingCacheKey {
    size_px: u16,
    stroke_tenths: u16,
    /// Quantized sweep in 0..=200 (0.5% steps) so arcs stay visually exact with tiny cache size.
    step_200: u16,
    track_rgba: [u8; 4],
    accent_rgba: [u8; 4],
}

fn color_to_rgba8(c: Color) -> [u8; 4] {
    [
        (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Build an exact cubic-Bezier clockwise circular arc starting at `start_rad` sweeping `sweep_rad`
/// (with `<= PI/2` per segment so radial error stays < 0.0003 * radius).
fn build_clockwise_arc(
    cx: f32,
    cy: f32,
    radius: f32,
    start_rad: f32,
    sweep_rad: f32,
) -> Option<tiny_skia::Path> {
    if sweep_rad <= 0.0001 {
        return None;
    }
    if sweep_rad >= std::f32::consts::TAU - 0.01 {
        return tiny_skia::PathBuilder::from_circle(cx, cy, radius);
    }

    let segments = ((sweep_rad / std::f32::consts::FRAC_PI_2).ceil() as usize).clamp(1, 4);
    let seg_angle = sweep_rad / segments as f32;
    let k = (4.0 / 3.0) * (seg_angle * 0.25).tan() * radius;

    let mut pb = tiny_skia::PathBuilder::new();
    let mut a0 = start_rad;
    let (s0, c0) = a0.sin_cos();
    pb.move_to(cx + radius * c0, cy + radius * s0);

    for _ in 0..segments {
        let a1 = a0 + seg_angle;
        let (sa0, ca0) = a0.sin_cos();
        let (sa1, ca1) = a1.sin_cos();

        let p0x = cx + radius * ca0;
        let p0y = cy + radius * sa0;
        let p3x = cx + radius * ca1;
        let p3y = cy + radius * sa1;

        let c1x = p0x - k * sa0;
        let c1y = p0y + k * ca0;
        let c2x = p3x + k * sa1;
        let c2y = p3y - k * ca1;

        pb.cubic_to(c1x, c1y, c2x, c2y, p3x, p3y);
        a0 = a1;
    }
    pb.finish()
}

/// Rasterize an anti-aliased circular progress ring at 4x logical supersampling via `tiny-skia`,
/// box-downsample to 2x target pixels in premultiplied space, un-premultiply to straight RGBA8,
/// and bleed transparent neighbor RGB so `iced_wgpu` renders razor-sharp rings with zero dark halo.
fn rasterize_progress_ring_straight_rgba(
    size_px: u32,
    stroke_w: f32,
    ratio: f32,
    track_rgba: [u8; 4],
    accent_rgba: [u8; 4],
) -> Option<(u32, Vec<u8>)> {
    let dst_px = (size_px.saturating_mul(2)).clamp(24, 96);
    let hi_px = dst_px.saturating_mul(2); // 4x logical resolution
    let scale = hi_px as f32 / size_px.max(1) as f32;

    let mut pixmap = tiny_skia::Pixmap::new(hi_px, hi_px)?;
    let cx = hi_px as f32 * 0.5;
    let cy = hi_px as f32 * 0.5;
    let stroke_hi = (stroke_w * scale).max(1.5);
    // Leave 0.65 logical px outer safety margin so AA fringe never touches pixmap border
    let radius = ((size_px as f32 * 0.5 - stroke_w * 0.5 - 0.65) * scale).max(2.0);

    let mut track_paint = tiny_skia::Paint::default();
    track_paint.anti_alias = true;
    track_paint.set_color(tiny_skia::Color::from_rgba8(
        track_rgba[0],
        track_rgba[1],
        track_rgba[2],
        track_rgba[3],
    ));
    let track_stroke = tiny_skia::Stroke {
        width: stroke_hi,
        line_cap: tiny_skia::LineCap::Round,
        ..tiny_skia::Stroke::default()
    };
    if let Some(full) = tiny_skia::PathBuilder::from_circle(cx, cy, radius) {
        pixmap.stroke_path(
            &full,
            &track_paint,
            &track_stroke,
            tiny_skia::Transform::identity(),
            None,
        );
    }

    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.001 {
        let effective = clamped.max(0.03);
        let sweep = effective * std::f32::consts::TAU;
        if let Some(arc) = build_clockwise_arc(cx, cy, radius, -std::f32::consts::FRAC_PI_2, sweep)
        {
            let mut accent_paint = tiny_skia::Paint::default();
            accent_paint.anti_alias = true;
            accent_paint.set_color(tiny_skia::Color::from_rgba8(
                accent_rgba[0],
                accent_rgba[1],
                accent_rgba[2],
                accent_rgba[3],
            ));
            let accent_stroke = tiny_skia::Stroke {
                width: stroke_hi,
                line_cap: tiny_skia::LineCap::Round,
                ..tiny_skia::Stroke::default()
            };
            pixmap.stroke_path(
                &arc,
                &accent_paint,
                &accent_stroke,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }

    // 1. Box-filter 2x2 from 4x supersampled premultiplied RGBA -> 2x target straight RGBA
    let src = pixmap.data();
    let mut out = vec![0u8; (dst_px * dst_px * 4) as usize];
    for y in 0..dst_px {
        for x in 0..dst_px {
            let mut pr = 0u32;
            let mut pg = 0u32;
            let mut pb = 0u32;
            let mut pa = 0u32;
            for oy in 0..2u32 {
                let sy = y * 2 + oy;
                for ox in 0..2u32 {
                    let sx = x * 2 + ox;
                    let i = ((sy * hi_px + sx) * 4) as usize;
                    pr += src[i] as u32;
                    pg += src[i + 1] as u32;
                    pb += src[i + 2] as u32;
                    pa += src[i + 3] as u32;
                }
            }
            let a = (pa + 2) / 4;
            let di = ((y * dst_px + x) * 4) as usize;
            if a == 0 {
                out[di..di + 4].fill(0);
            } else {
                out[di] = ((pr * 255 + pa / 2) / pa).min(255) as u8;
                out[di + 1] = ((pg * 255 + pa / 2) / pa).min(255) as u8;
                out[di + 2] = ((pb * 255 + pa / 2) / pa).min(255) as u8;
                out[di + 3] = a.min(255) as u8;
            }
        }
    }

    // 2. Bleed neighbor RGB into transparent pixels (2 passes) to prevent dark bilinear fringes
    let w = dst_px as usize;
    let h = dst_px as usize;
    let mut has_color: Vec<bool> = (0..w * h).map(|i| out[i * 4 + 3] > 0).collect();
    for _ in 0..2 {
        let prev = out.clone();
        let prev_has = has_color.clone();
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if prev_has[idx] {
                    continue;
                }
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                let mut cnt = 0u32;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                            let ni = ny as usize * w + nx as usize;
                            if prev_has[ni] {
                                sr += prev[ni * 4] as u32;
                                sg += prev[ni * 4 + 1] as u32;
                                sb += prev[ni * 4 + 2] as u32;
                                cnt += 1;
                            }
                        }
                    }
                }
                if cnt > 0 {
                    out[idx * 4] = (sr / cnt) as u8;
                    out[idx * 4 + 1] = (sg / cnt) as u8;
                    out[idx * 4 + 2] = (sb / cnt) as u8;
                    has_color[idx] = true;
                }
            }
        }
    }

    Some((dst_px, out))
}

fn cached_ring_handle(
    size_px: u16,
    stroke_w: f32,
    ratio: f32,
    track: Color,
    accent: Color,
) -> ImageHandle {
    let clamped = ratio.clamp(0.0, 1.0);
    let step_200 = (clamped * 200.0).round().clamp(0.0, 200.0) as u16;
    let stroke_tenths = (stroke_w * 10.0).round().clamp(10.0, 80.0) as u16;
    let track_rgba = color_to_rgba8(track);
    let accent_rgba = color_to_rgba8(accent);
    let key = RingCacheKey {
        size_px,
        stroke_tenths,
        step_200,
        track_rgba,
        accent_rgba,
    };

    static CACHE: OnceLock<Mutex<HashMap<RingCacheKey, ImageHandle>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(h) = guard.get(&key)
    {
        return h.clone();
    }

    let handle = match rasterize_progress_ring_straight_rgba(
        size_px as u32,
        stroke_tenths as f32 / 10.0,
        step_200 as f32 / 200.0,
        track_rgba,
        accent_rgba,
    ) {
        Some((px, rgba)) => ImageHandle::from_rgba(px, px, rgba),
        None => ImageHandle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };

    if let Ok(mut guard) = cache.lock() {
        // Bound cache growth defensively if themes/colors cycle heavily
        if guard.len() > 512 {
            guard.clear();
        }
        guard.insert(key, handle.clone());
    }
    handle
}

fn crisp_ring_widget<'a, M: 'a>(
    size_px: u16,
    stroke_w: f32,
    ratio: f32,
    track: Color,
    accent: Color,
) -> Element<'a, M> {
    let handle = cached_ring_handle(size_px, stroke_w, ratio, track, accent);
    image(handle)
        .width(Length::Fixed(size_px as f32))
        .height(Length::Fixed(size_px as f32))
        .filter_method(FilterMethod::Linear)
        .into()
}

/// Crisp 4x-supersampled circular progress ring for the composer context-usage indicator.
pub fn context_ring<'a, M: 'a>(ratio: f32, track: Color, accent: Color) -> Element<'a, M> {
    crisp_ring_widget(18, 2.5, ratio, track, accent)
}

/// Editorial 24x24 circular progress ring for the bottom-docked Task Plan panel,
/// showing either a crisp checkmark at 100% completion or centered tabular percent.
pub fn plan_progress_ring<'a, M: 'a>(
    ratio: f32,
    all_done: bool,
    blocked: bool,
    track: Color,
    accent: Color,
    check_hex: &str,
    pct_color: Color,
) -> Element<'a, M> {
    let ring: Element<'a, M> = crisp_ring_widget(
        24,
        2.6,
        if all_done { 1.0 } else { ratio.clamp(0.0, 1.0) },
        track,
        accent,
    );

    let center: Element<'a, M> = if all_done && !blocked {
        container(crate::icons::plan_check_icon(11.0, check_hex))
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    } else {
        let pct = (ratio.clamp(0.0, 1.0) * 100.0).round() as u32;
        container(text(format!("{pct}")).size(8.5).color(pct_color))
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    };

    stack![ring, center].into()
}

/// Crisp 4x-supersampled circular download progress ring (used in left Dock & Settings updater).
pub fn download_progress_ring<'a, M: 'a>(
    size_px: u16,
    ratio: f32,
    label: String,
    track: Color,
    accent: Color,
    label_color: Color,
) -> Element<'a, M> {
    let stroke_w = if size_px >= 32 { 3.0 } else { 2.7 };
    let ring: Element<'a, M> = crisp_ring_widget(
        size_px,
        stroke_w,
        ratio.clamp(0.0, 1.0),
        track,
        accent,
    );
    let font_sz = if size_px >= 32 {
        9.5
    } else if label.len() >= 3 {
        7.5
    } else {
        8.5
    };
    let center: Element<'a, M> = container(
        text(label)
            .size(font_sz)
            .shaping(text::Shaping::Advanced)
            .color(label_color),
    )
    .width(Length::Fixed(size_px as f32))
    .height(Length::Fixed(size_px as f32))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .into();

    stack![ring, center].into()
}

// =========================================================================
// TRUE SLANTED ROUNDED-PARALLELOGRAM LEAF BUTTON (4x SUPERSAMPLED TINY-SKIA)
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct LeafParaKey {
    width_px: u16,
    height_px: u16,
    fill_rgba: [u8; 4],
}

/// Build a continuous cubic-Bézier sharp-cusp leaf silhouette (Variant C+):
/// - Steep ~82° side slope approaching a gently tilted rectangle (`dx / dy ≈ tan(8°) ≈ 0.141`)
/// - Flowing G2-like cubic Bézier shoulders (Top-Left & Bottom-Right) blending smoothly along
///   exact horizontal tangents into the straight top/bottom edges (zero circular-arc break)
/// - Razor-sharp 0px cusp tips at Bottom-Left & Top-Right where curves meet the straight edges
fn build_leaf_parallelogram_path(w: f32, h: f32, scale: f32) -> Option<tiny_skia::Path> {
    if w < 4.0 || h < 4.0 {
        return None;
    }
    let m = 0.65 * scale;
    let x0 = m;
    let y0 = m;
    let x1 = (w - m).max(x0 + 2.0);
    let y1 = (h - m).max(y0 + 2.0);
    let wi = x1 - x0;
    let hi = y1 - y0;

    // Shoulder horizontal run (`s ≈ 1.114 * h`, capped at 42% width for compact pills)
    let s = (hi * 1.114).min(wi * 0.42);
    // Steep ~82° side tangent from each sharp tip (`atan2(1.0, 0.141) ≈ 82°`)
    let dy = hi * 0.68;
    let dx = (dy * 0.141).min(s * 0.25);
    // Long horizontal tangent handle so the curve glides seamlessly into top/bottom straight lines
    let t_top = s * 0.56;

    let mut pb = tiny_skia::PathBuilder::new();
    // Start at Bottom-Left sharp cusp tip (x0, y1)
    pb.move_to(x0, y1);
    // Flowing Top-Left cubic Bézier into horizontal top straight edge at (x0 + s, y0)
    pb.cubic_to(x0 + dx, y1 - dy, x0 + s - t_top, y0, x0 + s, y0);
    // Straight top edge directly to Top-Right sharp cusp tip (x1, y0)
    pb.line_to(x1, y0);
    // Symmetric flowing Bottom-Right cubic Bézier into horizontal bottom straight edge at (x1 - s, y1)
    pb.cubic_to(x1 - dx, y0 + dy, x1 - s + t_top, y1, x1 - s, y1);
    // Straight bottom edge back to Bottom-Left sharp cusp tip
    pb.close();
    pb.finish()
}

/// Rasterize a crisp anti-aliased slanted leaf parallelogram at 4x supersampling (2x output px)
/// in straight RGBA8 with 2-pass transparent RGB bleed so diagonal edges have zero jaggies or fringe.
fn rasterize_leaf_parallelogram_straight_rgba(
    width_px: u32,
    height_px: u32,
    fill_rgba: [u8; 4],
) -> Option<(u32, u32, Vec<u8>)> {
    let w_log = width_px.clamp(12, 640);
    let h_log = height_px.clamp(12, 160);
    // 2x logical target pixels, supersampled 2x (4x logical) when compact enough
    let dst_w = (w_log * 2).min(720);
    let dst_h = (h_log * 2).min(240);
    let ss: u32 = if dst_w <= 640 && dst_h <= 160 { 2 } else { 1 };
    let hi_w = dst_w * ss;
    let hi_h = dst_h * ss;
    let scale = hi_h as f32 / h_log as f32;

    let mut pixmap = tiny_skia::Pixmap::new(hi_w, hi_h)?;
    let path = build_leaf_parallelogram_path(hi_w as f32, hi_h as f32, scale)?;

    let mut paint = tiny_skia::Paint::default();
    paint.anti_alias = true;
    paint.set_color(tiny_skia::Color::from_rgba8(
        fill_rgba[0],
        fill_rgba[1],
        fill_rgba[2],
        fill_rgba[3],
    ));
    pixmap.fill_path(
        &path,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );

    let src = pixmap.data();
    let samples = ss * ss;
    let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
    for y in 0..dst_h {
        for x in 0..dst_w {
            let mut pr = 0u32;
            let mut pg = 0u32;
            let mut pb = 0u32;
            let mut pa = 0u32;
            for oy in 0..ss {
                let sy = y * ss + oy;
                for ox in 0..ss {
                    let sx = x * ss + ox;
                    let i = ((sy * hi_w + sx) * 4) as usize;
                    pr += src[i] as u32;
                    pg += src[i + 1] as u32;
                    pb += src[i + 2] as u32;
                    pa += src[i + 3] as u32;
                }
            }
            let a = (pa + samples / 2) / samples;
            let di = ((y * dst_w + x) * 4) as usize;
            if a == 0 {
                // Pre-fill transparent pixels with fill RGB so bilinear sampling never pulls black!
                out[di] = fill_rgba[0];
                out[di + 1] = fill_rgba[1];
                out[di + 2] = fill_rgba[2];
                out[di + 3] = 0;
            } else {
                out[di] = ((pr * 255 + pa / 2) / pa).min(255) as u8;
                out[di + 1] = ((pg * 255 + pa / 2) / pa).min(255) as u8;
                out[di + 2] = ((pb * 255 + pa / 2) / pa).min(255) as u8;
                out[di + 3] = a.min(255) as u8;
            }
        }
    }

    Some((dst_w, dst_h, out))
}

fn cached_leaf_parallelogram_handle(width_px: u16, height_px: u16, fill: Color) -> ImageHandle {
    let key = LeafParaKey {
        width_px: width_px.clamp(12, 640),
        height_px: height_px.clamp(12, 160),
        fill_rgba: color_to_rgba8(fill),
    };

    static CACHE: OnceLock<Mutex<HashMap<LeafParaKey, ImageHandle>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(h) = guard.get(&key)
    {
        return h.clone();
    }

    let handle = match rasterize_leaf_parallelogram_straight_rgba(
        key.width_px as u32,
        key.height_px as u32,
        key.fill_rgba,
    ) {
        Some((w, h, rgba)) => ImageHandle::from_rgba(w, h, rgba),
        None => ImageHandle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };

    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 256 {
            guard.clear();
        }
        guard.insert(key, handle.clone());
    }
    handle
}

#[derive(Debug, Default)]
struct LeafButtonState {
    is_pressed: bool,
    is_hovered: bool,
}

/// Interactive button with a true slanted rounded-parallelogram leaf silhouette
/// (forward tilt, opposite pointed acute tips & opposite sweeping rounded leaf shoulders).
pub struct LeafParallelogramButton<'a, Message> {
    content: Element<'a, Message>,
    width: Length,
    height: Length,
    padding: Padding,
    bg: Color,
    hover_bg: Color,
    on_press: Option<Message>,
}

impl<'a, Message> LeafParallelogramButton<'a, Message> {
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        bg: Color,
        hover_bg: Color,
    ) -> Self {
        Self {
            content: content.into(),
            width: Length::Shrink,
            height: Length::Shrink,
            padding: Padding::from([6.0, 14.0]),
            bg,
            hover_bg,
            on_press: None,
        }
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn on_press(mut self, msg: Message) -> Self {
        self.on_press = Some(msg);
        self
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer>
    for LeafParallelogramButton<'a, Message>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<LeafButtonState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(LeafButtonState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        layout::padded(limits, self.width, self.height, self.padding, |limits| {
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                child_layout,
                renderer,
                operation,
            );
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if shell.is_event_captured() {
            return;
        }

        let state = tree.state.downcast_mut::<LeafButtonState>();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);

        if state.is_hovered != over {
            state.is_hovered = over;
            shell.request_redraw();
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if self.on_press.is_some() && over {
                    state.is_pressed = true;
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.is_pressed {
                    state.is_pressed = false;
                    shell.request_redraw();
                    if over
                        && let Some(msg) = &self.on_press
                    {
                        shell.publish(msg.clone());
                    }
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.on_press.is_some() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<LeafButtonState>();
        let hovered = cursor.is_over(bounds);
        let fill = if self.on_press.is_some() && (hovered || state.is_pressed) {
            self.hover_bg
        } else {
            self.bg
        };

        let w_px = bounds.width.round().clamp(12.0, 640.0) as u16;
        let h_px = bounds.height.round().clamp(12.0, 160.0) as u16;
        let handle = cached_leaf_parallelogram_handle(w_px, h_px, fill);
        adv_image::Renderer::draw_image(
            renderer,
            adv_image::Image::new(handle).filter_method(FilterMethod::Linear),
            bounds,
            *viewport,
        );

        if let Some(child_layout) = layout.children().next() {
            // Paint children in a dedicated layer above the rasterized leaf silhouette so
            // SVG/image icons inside the button (like `+` in `+ 新会话`) are never occluded by batch order.
            renderer.with_layer(bounds, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    child_layout,
                    cursor,
                    viewport,
                );
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        layout.children().next().and_then(|child_layout| {
            self.content.as_widget_mut().overlay(
                &mut tree.children[0],
                child_layout,
                renderer,
                viewport,
                translation,
            )
        })
    }
}

impl<'a, Message: Clone + 'a> From<LeafParallelogramButton<'a, Message>>
    for Element<'a, Message>
{
    fn from(btn: LeafParallelogramButton<'a, Message>) -> Self {
        Element::new(btn)
    }
}

/// Convenience constructor for a slanted rounded-parallelogram leaf button.
pub fn leaf_parallelogram_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    bg: Color,
    hover_bg: Color,
) -> LeafParallelogramButton<'a, Message> {
    LeafParallelogramButton::new(content, bg, hover_bg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_parallelogram_rasterizer_slants_forward_with_acute_tips_and_rounded_shoulders() {
        let fill = [0x1D, 0x9E, 0x75, 0xFF];
        let (w, h, rgba) = rasterize_leaf_parallelogram_straight_rgba(160, 32, fill)
            .expect("leaf parallelogram should rasterize");
        assert_eq!((w, h), (320, 64));
        assert_eq!(rgba.len(), (w * h * 4) as usize);

        let alpha = |x: u32, y: u32| rgba[((y * w + x) * 4 + 3) as usize];
        // Center must be solid opaque emerald
        let ci = (((h / 2) * w + (w / 2)) * 4) as usize;
        assert_eq!(rgba[ci + 3], 255);
        assert_eq!(rgba[ci], fill[0]);
        assert_eq!(rgba[ci + 1], fill[1]);
        assert_eq!(rgba[ci + 2], fill[2]);

        // Obtuse corners (top-left & bottom-right) are slanted inward + generously rounded -> corners transparent
        assert_eq!(alpha(2, 2), 0, "top-left corner must be slanted/rounded away");
        assert_eq!(
            alpha(w - 3, h - 3),
            0,
            "bottom-right corner must be slanted/rounded away"
        );

        // Acute tips (top-right & bottom-left) reach far closer to the bounding-box corners
        // than the obtuse shoulders do at the same inset!
        let mut top_left_first_x = w;
        for x in 0..w {
            if alpha(x, 6) > 128 {
                top_left_first_x = x;
                break;
            }
        }
        let mut top_right_last_x = 0;
        for x in (0..w).rev() {
            if alpha(x, 6) > 128 {
                top_right_last_x = x;
                break;
            }
        }
        let right_margin = w - 1 - top_right_last_x;
        assert!(
            top_left_first_x > right_margin + 12,
            "top-left rounded shoulder inset ({top_left_first_x}) should be much larger than top-right acute tip inset ({right_margin})"
        );
    }

    #[test]
    fn selection_coordinator_tracks_scrolled_single_and_multi_block_drag_accurately() {
        use crate::font_engine::{PptFontEngine, TextRenderConfig};
        use cosmic_text::Weight;

        let mut engine = PptFontEngine::new();
        let cfg = TextRenderConfig::default();
        let b1 = engine.rasterize_text(
            "第一段 Hello World",
            14.0,
            22.0,
            400.0,
            [20, 20, 20, 255],
            Weight::NORMAL,
            false,
            cfg,
        );
        let b2 = engine.rasterize_text(
            "第二段 QuickAgent",
            14.0,
            22.0,
            400.0,
            [20, 20, 20, 255],
            Weight::NORMAL,
            false,
            cfg,
        );

        // Simulate scrolled chat content coordinates (`y = 2400..2460`)
        let r1 = Rectangle::new(Point::new(320.0, 2400.0), Size::new(b1.logical_width, b1.logical_height));
        let r2 = Rectangle::new(Point::new(320.0, 2436.0), Size::new(b2.logical_width, b2.logical_height));

        let mut coord = SelectionCoordinator::default();
        // Single-block horizontal drag with slight upward hand wobble (-6px) stays locked to block 1
        coord.start_drag(1, Point::new(322.0, 2414.0), r1);
        coord.focus_pt = Point::new(320.0 + b1.logical_width, 2408.0);
        let range1 = coord
            .compute_local_range(1, r1, &b1.layout)
            .expect("single-block drag should select");
        assert_eq!(b1.layout.slice(range1.0, range1.1), "第一段 Hello World");
        assert!(coord.compute_local_range(2, r2, &b2.layout).is_none());

        // Downward multi-block drag from block 1 into block 2
        coord.focus_pt = Point::new(320.0 + b2.logical_width, 2444.0);
        let m1 = coord
            .compute_local_range(1, r1, &b1.layout)
            .expect("top block selected");
        let m2 = coord
            .compute_local_range(2, r2, &b2.layout)
            .expect("bottom block selected");
        assert_eq!(b1.layout.slice(m1.0, m1.1), "第一段 Hello World");
        assert_eq!(b2.layout.slice(m2.0, m2.1), "第二段 QuickAgent");

        // Upward multi-block drag from block 2 up into block 1
        coord.start_drag(2, Point::new(320.0 + b2.logical_width, 2444.0), r2);
        coord.focus_pt = Point::new(320.0, 2408.0);
        let u1 = coord
            .compute_local_range(1, r1, &b1.layout)
            .expect("upper block selected on upward drag");
        let u2 = coord
            .compute_local_range(2, r2, &b2.layout)
            .expect("lower anchor block selected on upward drag");
        assert_eq!(b1.layout.slice(u1.0, u1.1), "第一段 Hello World");
        assert_eq!(b2.layout.slice(u2.0, u2.1), "第二段 QuickAgent");
    }

    #[test]
    fn progress_ring_rasterizer_produces_crisp_straight_rgba_across_ratios() {
        let track = [0xCE, 0xDF, 0xD7, 0xFF];
        let accent = [0x1D, 0x9E, 0x75, 0xFF];

        for ratio in [0.0_f32, 0.25, 0.5, 0.85, 1.0] {
            let (px, rgba) =
                rasterize_progress_ring_straight_rgba(18, 2.5, ratio, track, accent)
                    .expect("ring rasterizer should succeed");
            assert_eq!(px, 36);
            assert_eq!(rgba.len(), (px * px * 4) as usize);
            // Outer corners and center hole must remain transparent
            assert_eq!(rgba[3], 0, "top-left corner must be transparent");
            let center_idx = (((px / 2) * px + (px / 2)) * 4) as usize;
            assert_eq!(rgba[center_idx + 3], 0, "ring center must be transparent");

            let accent_pixels = rgba
                .chunks_exact(4)
                .filter(|p| p[3] > 180 && p[1] > p[0] + 40 && p[1] > 120)
                .count();
            let track_pixels = rgba
                .chunks_exact(4)
                .filter(|p| p[3] > 180 && p[0] > 170 && p[1] > 180)
                .count();

            if ratio == 0.0 {
                assert_eq!(accent_pixels, 0, "0% ring should draw only track");
                assert!(track_pixels > 100, "0% ring must still render visible track");
            } else if ratio >= 1.0 {
                assert!(accent_pixels > 120, "100% ring must render full emerald ring");
            } else {
                assert!(accent_pixels > 20, "partial ring ({ratio}) must show emerald arc");
                assert!(track_pixels > 10, "partial ring ({ratio}) must show remaining track");
            }
        }
    }
}

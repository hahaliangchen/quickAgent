use iced::border::Radius;
use iced::widget::container;
use iced::widget::svg::Handle;
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow};
use std::fmt::Write as _;
use std::sync::OnceLock;

/// QuickAgent four-leaf emerald wind-swirl mark (`design/quickagent-wind/glide.svg`).
macro_rules! classic_brand_svg {
    ($vb:literal, $fill:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox=""##,
            $vb,
            r##"" fill="none"><g fill=""##,
            $fill,
            r##"">
  <path d="M47.3 48.5C28 25 43 -1 86 14C70 16 78 31.8 58 36.6Q51 38.3 50 44C50 31.2 58 21.5 70 16.3C55.6 19.6 45.1 31.4 47.3 48.5Z" />
  <path d="M47.3 48.5C28 25 43 -1 86 14C70 16 78 31.8 58 36.6Q51 38.3 50 44C50 31.2 58 21.5 70 16.3C55.6 19.6 45.1 31.4 47.3 48.5Z" transform="rotate(90 50 50)" />
  <path d="M47.3 48.5C28 25 43 -1 86 14C70 16 78 31.8 58 36.6Q51 38.3 50 44C50 31.2 58 21.5 70 16.3C55.6 19.6 45.1 31.4 47.3 48.5Z" transform="rotate(180 50 50)" />
  <path d="M47.3 48.5C28 25 43 -1 86 14C70 16 78 31.8 58 36.6Q51 38.3 50 44C50 31.2 58 21.5 70 16.3C55.6 19.6 45.1 31.4 47.3 48.5Z" transform="rotate(270 50 50)" />
</g></svg>"##
        )
        .as_bytes()
    };
}

const BRAND_MARK_SVG: &[u8] = include_bytes!("../../../../design/quickagent-q-leaf/agent-foreground.svg");

const BRAND_CLASSIC_FULL_LIGHT: &[u8] = classic_brand_svg!("6 6 88 88", "#12976f");
const BRAND_CLASSIC_TR_LIGHT: &[u8] = classic_brand_svg!("8 30 62 62", "#12976f");
const BRAND_CLASSIC_BL_LIGHT: &[u8] = classic_brand_svg!("30 8 62 62", "#12976f");

const BRAND_CLASSIC_FULL_DARK: &[u8] = classic_brand_svg!("6 6 88 88", "#45d3a2");
const BRAND_CLASSIC_TR_DARK: &[u8] = classic_brand_svg!("8 30 62 62", "#45d3a2");
const BRAND_CLASSIC_BL_DARK: &[u8] = classic_brand_svg!("30 8 62 62", "#45d3a2");

/// Exact React `CodexDock.tsx` 6 top + 2 bottom navigation icons (baked-color native AA SVGs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockIcon {
    Home,
    Editor,
    Workbench,
    Git,
    Ssh,
    Office,
    Plugins,
    Settings,
    Pin,
    Sun,
    Moon,
}

/// Settings modal left-rail navigation icons (HD colorful flat-clay transparent PNGs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsIcon {
    General,
    Models,
    SpecialModels,
    Usage,
    Plugins,
    Import,
    Diagnostics,
}

/// Crisp UI icons for React-aligned Sidebar & Header chrome (baked-color native AA SVGs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiIcon {
    Search,
    SidebarToggle,
    Plus,
    Code,
    Chat,
    Archive,
    Unarchive,
    Folder,
    MoreDots,
    Pin,
    Close,
    RightPanel,
    Doc,
    ShieldAsk,
    ShieldCheck,
    Bolt,
    ArrowUp,
    ArrowRight,
    Pencil,
    Trash,
    ArrowDown,
    StopSquare,
    Copy,
    Rewind,
    ChevronDown,
    Paperclip,
    CloudCheck,
    Check,
    Database,
    Table,
    Layers,
    Download,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrandWatermarkCrop {
    Full,
    TopRightCornerBleed,
    BottomLeftCornerBleed,
}

/// Transparent, colorful Aurora-Jade foreground mark used inside the app (welcome page & sidebar).
pub fn brand_mark<'a, M: 'a>(size: f32, _is_dark: bool) -> Element<'a, M> {
    iced::widget::svg(Handle::from_memory(BRAND_MARK_SVG))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Renders razor-sharp anti-aliased watermark SVG WITHOUT `svg::Style::color`
/// (preserving 100% smooth premultiplied anti-aliasing from `tiny_skia`).
pub fn brand_watermark<'a, M: 'a>(
    crop: BrandWatermarkCrop,
    veined: bool,
    is_dark: bool,
    size: f32,
    opacity: f32,
) -> Element<'a, M> {
    let handle = if veined {
        veined_handle(crop, is_dark)
    } else {
        let bytes = match (is_dark, crop) {
            (false, BrandWatermarkCrop::Full) => BRAND_CLASSIC_FULL_LIGHT,
            (false, BrandWatermarkCrop::TopRightCornerBleed) => BRAND_CLASSIC_TR_LIGHT,
            (false, BrandWatermarkCrop::BottomLeftCornerBleed) => BRAND_CLASSIC_BL_LIGHT,
            (true, BrandWatermarkCrop::Full) => BRAND_CLASSIC_FULL_DARK,
            (true, BrandWatermarkCrop::TopRightCornerBleed) => BRAND_CLASSIC_TR_DARK,
            (true, BrandWatermarkCrop::BottomLeftCornerBleed) => BRAND_CLASSIC_BL_DARK,
        };
        Handle::from_memory(bytes)
    };
    iced::widget::svg(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .opacity(opacity)
        .into()
}

fn color_to_hex(c: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

const DOCK_HOME_PNG: &[u8] = include_bytes!("../../../assets/dock-icons/home.png");
const DOCK_WORKBENCH_PNG: &[u8] = include_bytes!("../../../assets/dock-icons/workbench.png");
const DOCK_GIT_PNG: &[u8] = include_bytes!("../../../assets/dock-icons/git.png");
const DOCK_SSH_PNG: &[u8] = include_bytes!("../../../assets/dock-icons/ssh.png");
const DOCK_OFFICE_PNG: &[u8] = include_bytes!("../../../assets/dock-icons/office.png");
const DOCK_PLUGINS_PNG: &[u8] = include_bytes!("../../../assets/dock-icons/plugins.png");

const SETTINGS_GENERAL_PNG: &[u8] = include_bytes!("../../../assets/settings-icons/general.png");
const SETTINGS_MODELS_PNG: &[u8] = include_bytes!("../../../assets/settings-icons/models.png");
const SETTINGS_SPECIAL_MODELS_PNG: &[u8] =
    include_bytes!("../../../assets/settings-icons/special-models.png");
const SETTINGS_DIAGNOSTICS_PNG: &[u8] = include_bytes!("../../../assets/settings-icons/diagnostics.png");

static STUDIO_PPT_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/ppt.png");
static STUDIO_WORD_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/word.png");
static STUDIO_MARKDOWN_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/markdown.png");
static STUDIO_EXCEL_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/excel.png");
static STUDIO_PDF_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/pdf.png");
static STUDIO_DATABASE_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/database.png");
static STUDIO_DESIGN_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/design.png");
static STUDIO_MEDICAL_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/medical.png");
static STUDIO_NES_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/nes.png");
static STUDIO_3D_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/studio3d.png");
static STUDIO_SOULSMOD_PNG: &[u8] = include_bytes!("../../../assets/studio-icons/soulsmod.png");

/// Decode an embedded HD RGBA PNG, area-downsample in premultiplied space to `dst_px`,
/// restore straight RGBA, and bleed transparent neighbor RGB so GPU bilinear sampling has zero fringe.
fn decode_crisp_dock_png(png_bytes: &[u8], dst_px: u32) -> Option<Vec<u8>> {
    let dst_px = dst_px.clamp(24, 128);
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let src_w = info.width as usize;
    let src_h = info.height as usize;
    let raw = &buf[..info.buffer_size()];

    let src_rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(src_w * src_h * 4);
            for c in raw.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        _ => return None,
    };

    let dst = dst_px as usize;
    let mut out = vec![0u8; dst * dst * 4];
    for y in 0..dst {
        let sy0 = y * src_h / dst;
        let sy1 = (((y + 1) * src_h + dst - 1) / dst).max(sy0 + 1).min(src_h);
        for x in 0..dst {
            let sx0 = x * src_w / dst;
            let sx1 = (((x + 1) * src_w + dst - 1) / dst).max(sx0 + 1).min(src_w);
            let mut pr = 0u64;
            let mut pg = 0u64;
            let mut pb = 0u64;
            let mut pa = 0u64;
            let mut cnt = 0u64;
            for sy in sy0..sy1 {
                let row = sy * src_w;
                for sx in sx0..sx1 {
                    let i = (row + sx) * 4;
                    let a = src_rgba[i + 3] as u64;
                    pr += src_rgba[i] as u64 * a;
                    pg += src_rgba[i + 1] as u64 * a;
                    pb += src_rgba[i + 2] as u64 * a;
                    pa += a;
                    cnt += 1;
                }
            }
            let di = (y * dst + x) * 4;
            let avg_a = (pa + cnt / 2) / cnt.max(1);
            if avg_a == 0 || pa == 0 {
                out[di..di + 4].copy_from_slice(&[0, 0, 0, 0]);
            } else {
                out[di] = ((pr + pa / 2) / pa).min(255) as u8;
                out[di + 1] = ((pg + pa / 2) / pa).min(255) as u8;
                out[di + 2] = ((pb + pa / 2) / pa).min(255) as u8;
                out[di + 3] = avg_a.min(255) as u8;
            }
        }
    }

    // 2-pass neighbor RGB bleed into transparent pixels (eliminates bilinear edge halo)
    let mut has_color: Vec<bool> = (0..dst * dst).map(|i| out[i * 4 + 3] > 0).collect();
    for _ in 0..2 {
        let prev = out.clone();
        let prev_has = has_color.clone();
        for y in 0..dst {
            for x in 0..dst {
                let idx = y * dst + x;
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
                        if nx >= 0 && nx < dst as isize && ny >= 0 && ny < dst as isize {
                            let ni = ny as usize * dst + nx as usize;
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

    Some(out)
}

fn cached_dock_png_handle(png_bytes: &'static [u8], size: f32) -> iced::widget::image::Handle {
    use std::collections::HashMap;
    use std::sync::Mutex;

    let dst_px = ((size.round() as u32).saturating_mul(2)).clamp(28, 96);
    let key = (png_bytes.as_ptr() as usize, dst_px);
    static CACHE: OnceLock<Mutex<HashMap<(usize, u32), iced::widget::image::Handle>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(h) = guard.get(&key)
    {
        return h.clone();
    }
    let handle = match decode_crisp_dock_png(png_bytes, dst_px) {
        Some(rgba) => iced::widget::image::Handle::from_rgba(dst_px, dst_px, rgba),
        None => iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, handle.clone());
    }
    handle
}

/// Dock navigation icons:
/// - The 6 primary workspace tabs (`Home`, `Workbench`, `Git`, `Ssh`, `Office`, `Plugins`)
///   render HD colorful flat-clay transparent PNGs (crisp 2x area-downsampled straight RGBA).
/// - The 2 bottom utility buttons (`Settings`, `Sun`/`Moon`) stay clean monochrome SVG chrome.
pub fn dock_icon<'a, M: 'a>(kind: DockIcon, size: f32, color: Color) -> Element<'a, M> {
    let png_opt = match kind {
        DockIcon::Home => Some(DOCK_HOME_PNG),
        DockIcon::Workbench => Some(DOCK_WORKBENCH_PNG),
        DockIcon::Git => Some(DOCK_GIT_PNG),
        DockIcon::Ssh => Some(DOCK_SSH_PNG),
        DockIcon::Office => Some(DOCK_OFFICE_PNG),
        DockIcon::Plugins => Some(DOCK_PLUGINS_PNG),
        DockIcon::Editor | DockIcon::Settings | DockIcon::Pin | DockIcon::Sun | DockIcon::Moon => None,
    };
    if let Some(png_bytes) = png_opt {
        let handle = cached_dock_png_handle(png_bytes, size);
        return iced::widget::image(handle)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .filter_method(iced::widget::image::FilterMethod::Linear)
            .into();
    }
    if kind == DockIcon::Editor {
        const EDITOR_DOCK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="2.2" y="2.2" width="19.6" height="19.6" rx="5.2" fill="#2563EB"/>
  <rect x="3.2" y="3.2" width="17.6" height="17.6" rx="4.2" fill="#3B82F6" fill-opacity="0.35"/>
  <path d="M9.4 8.6L6.0 12.0L9.4 15.4" stroke="#FFFFFF" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M14.6 8.6L18.0 12.0L14.6 15.4" stroke="#FFFFFF" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M13.1 7.6L10.9 16.4" stroke="#BAE6FD" stroke-width="1.9" stroke-linecap="round"/>
</svg>"##;
        return iced::widget::svg(Handle::from_memory(EDITOR_DOCK_SVG))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into();
    }

    let hex = color_to_hex(color);
    let body = match kind {
        DockIcon::Settings => {
            r##"<path d="M10.3 3.9a1.8 1.8 0 0 1 3.4 0l.3.9a1.8 1.8 0 0 0 2.4 1l.9-.4a1.8 1.8 0 0 1 2.4 2.4l-.4.9a1.8 1.8 0 0 0 1 2.4l.9.3a1.8 1.8 0 0 1 0 3.4l-.9.3a1.8 1.8 0 0 0-1 2.4l.4.9a1.8 1.8 0 0 1-2.4 2.4l-.9-.4a1.8 1.8 0 0 0-2.4 1l-.3.9a1.8 1.8 0 0 1-3.4 0l-.3-.9a1.8 1.8 0 0 0-2.4-1l-.9.4a1.8 1.8 0 0 1-2.4-2.4l.4-.9a1.8 1.8 0 0 0-1-2.4l-.9-.3a1.8 1.8 0 0 1 0-3.4l.9-.3a1.8 1.8 0 0 0 1-2.4l-.4-.9a1.8 1.8 0 0 1 2.4-2.4l.9.4a1.8 1.8 0 0 0 2.4-1z"/><circle cx="12" cy="12" r="3"/>"##
                .to_string()
        }
        DockIcon::Pin => {
            r##"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>"##
                .to_string()
        }
        DockIcon::Sun => {
            r##"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"##
                .to_string()
        }
        DockIcon::Moon => {
            r##"<path d="M19.5 14.6A7.5 7.5 0 0 1 9.4 4.5a.4.4 0 0 0-.5-.5 8.5 8.5 0 1 0 11.1 11.1.4.4 0 0 0-.5-.5z"/>"##
                .to_string()
        }
        _ => unreachable!(),
    };
    let svg_str = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{hex}" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"##
    );
    iced::widget::svg(Handle::from_memory(svg_str.into_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Settings modal sidebar icons: HD colorful flat-clay icons.
pub fn settings_icon<'a, M: 'a>(kind: SettingsIcon, size: f32) -> Element<'a, M> {
    if matches!(kind, SettingsIcon::Usage) {
        const USAGE_ICON_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="3" y="13" width="4.4" height="8" rx="1.6" fill="#38BDF8"/>
  <rect x="9.8" y="8" width="4.4" height="13" rx="1.6" fill="#10B981"/>
  <rect x="16.6" y="3.5" width="4.4" height="17.5" rx="1.6" fill="#F59E0B"/>
</svg>"##;
        return iced::widget::svg(Handle::from_memory(USAGE_ICON_SVG))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into();
    }
    if kind == SettingsIcon::Import {
        let dst_px = ((size.round() as u32).saturating_mul(2)).clamp(24, 96);
        static IMPORT_HANDLE: OnceLock<(u32, iced::widget::image::Handle)> = OnceLock::new();
        let (_, handle) = IMPORT_HANDLE.get_or_init(|| {
            let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="2" y="2" width="20" height="20" rx="6" fill="#1D9E75"/>
  <path d="M12 6.5v7.5m0 0-3.2-3.2M12 14l3.2-3.2M7.2 16.5h9.6" stroke="#FFFFFF" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;
            let h = match rasterize_material_svg_straight_rgba(svg.as_bytes(), dst_px) {
                Some(rgba) => iced::widget::image::Handle::from_rgba(dst_px, dst_px, rgba),
                None => iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
            };
            (dst_px, h)
        });
        return iced::widget::image(handle.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .filter_method(iced::widget::image::FilterMethod::Linear)
            .into();
    }
    let png_bytes = match kind {
        SettingsIcon::General => SETTINGS_GENERAL_PNG,
        SettingsIcon::Models => SETTINGS_MODELS_PNG,
        SettingsIcon::SpecialModels => SETTINGS_SPECIAL_MODELS_PNG,
        SettingsIcon::Plugins => DOCK_PLUGINS_PNG,
        SettingsIcon::Import => unreachable!(),
        SettingsIcon::Diagnostics => SETTINGS_DIAGNOSTICS_PNG,
        SettingsIcon::Usage => unreachable!(),
    };
    let handle = cached_dock_png_handle(png_bytes, size);
    iced::widget::image(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .filter_method(iced::widget::image::FilterMethod::Linear)
        .into()
}

/// Crisp Sidebar & Header chrome icons with baked hex colors (zero `svg::Style::color` edge artifacts).
fn ui_icon_svg(kind: UiIcon, color: Color) -> String {
    let hex = color_to_hex(color);
    let (vb, sw, body) = match kind {
        UiIcon::Search => (
            "0 0 24 24",
            "1.85",
            r##"<circle cx="10.5" cy="10.5" r="7.2"/><path d="m16 16 4.8 4.8"/>"##,
        ),
        UiIcon::SidebarToggle => (
            "0 0 24 24",
            "1.8",
            r##"<rect x="3.5" y="4" width="17" height="16" rx="3.5"/><path d="M9.5 4v16"/>"##,
        ),
        UiIcon::Plus => ("0 0 24 24", "2.1", r##"<path d="M12 5v14M5 12h14"/>"##),
        UiIcon::Code => (
            "0 0 24 24",
            "1.9",
            r##"<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>"##,
        ),
        UiIcon::Chat => (
            "0 0 24 24",
            "1.85",
            r##"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"##,
        ),
        UiIcon::Archive => (
            "0 0 24 24",
            "1.85",
            r##"<rect x="3" y="4" width="18" height="4.5" rx="1.5"/><path d="M5 8.5V18a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8.5M10 13h4"/>"##,
        ),
        UiIcon::Unarchive => (
            "0 0 24 24",
            "1.85",
            r##"<rect x="3" y="4" width="18" height="4.5" rx="1.5"/><path d="M5 8.5V18a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8.5M12 16.5v-5M9.5 14l2.5-2.5 2.5 2.5"/>"##,
        ),
        // Exact single-stroke tabbed `FolderGlyph.tsx` from React
        UiIcon::Folder => (
            "0 0 16 16",
            "1.35",
            r##"<path d="M2.8 3H5.4C5.95 3 6.45 3.2 6.85 3.55L7.7 4.6H12.9C13.62 4.6 14.2 5.18 14.2 5.9V11.7C14.2 12.42 13.62 13 12.9 13H3.1C2.38 13 1.8 12.42 1.8 11.7V4C1.8 3.45 2.25 3 2.8 3Z"/>"##,
        ),
        UiIcon::MoreDots => (
            "0 0 24 24",
            "2.2",
            r##"<circle cx="6" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="18" cy="12" r="1.2"/>"##,
        ),
        UiIcon::Pin => (
            "0 0 24 24",
            "1.85",
            r##"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>"##,
        ),
        UiIcon::Close => (
            "0 0 24 24",
            "2.0",
            r##"<path d="M18 6 6 18M6 6l12 12"/>"##,
        ),
        UiIcon::RightPanel => (
            "0 0 24 24",
            "1.85",
            r##"<rect width="18" height="18" x="3" y="3" rx="2.5"/><line x1="15" x2="15" y1="3" y2="21"/>"##,
        ),
        UiIcon::Doc => (
            "0 0 24 24",
            "1.85",
            r##"<path d="M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5L14.5 2z"/><polyline points="14 2 14 8 20 8"/>"##,
        ),
        // Exact React `PermissionPicker.tsx` icons
        UiIcon::ShieldAsk => (
            "0 0 16 16",
            "1.55",
            r##"<path d="M6.6 2.15c.9-.34 1.9-.34 2.8 0L13.92 3.84v3.28c0 4.49-3.37 6.48-5.92 7.46-2.56-.98-5.92-2.97-5.92-7.46V3.84z"/><path d="M6.5 6.2a1.5 1.5 0 1 1 2.46 1.15c-.45.42-.96.6-.96.85"/><circle cx="8" cy="10.45" r="0.55"/>"##,
        ),
        UiIcon::ShieldCheck => (
            "0 0 16 16",
            "1.55",
            r##"<path d="M6.6 2.15c.9-.34 1.9-.34 2.8 0L13.92 3.84v3.28c0 4.49-3.37 6.48-5.92 7.46-2.56-.98-5.92-2.97-5.92-7.46V3.84z"/><path d="M5.55 8.2 7.32 9.97 10.45 6.15"/>"##,
        ),
        UiIcon::Bolt => (
            "0 0 16 16",
            "1.6",
            r##"<path d="M9 1.5 3.5 9H8l-1 5.5L12.5 7H8l1-5.5Z"/>"##,
        ),
        // Redrawn on the 16-unit grid used by ArrowDown/StopSquare: the old
        // 24-unit box held a 14-unit arrow, so at 13.5-14.5px it rasterized to
        // a ~10px glyph with a blunt roof and a cap clogging the tip. Here the
        // ink fills ~80% of the box, the head spans 9.4 units at 46°, and the
        // shaft stops 1.2 units short of the apex so the tip stays single-stroke.
        UiIcon::ArrowUp => (
            "0 0 16 16",
            "1.7",
            r##"<path d="M3.3 7.5 8 2.6l4.7 4.9"/><path d="M8 13.6V3.8"/>"##,
        ),
        UiIcon::ArrowRight => (
            "0 0 24 24", "2", r##"<path d="M5 12h14m-7-7 7 7-7 7"/>"##,
        ),
        UiIcon::Pencil => (
            "0 0 24 24", "2", r##"<path d="M21 7.5 16.5 3 4 15.5 3 21l5.5-1L21 7.5ZM13.5 6l4.5 4.5"/>"##,
        ),
        UiIcon::Trash => (
            "0 0 24 24", "2", r##"<path d="M3 6h18m-2 0-1 15H6L5 6m4 0V3h6v3M10 10v7m4-7v7"/>"##,
        ),
        UiIcon::ArrowDown => (
            "0 0 16 16",
            "1.75",
            r##"<path d="M8 3.4v9.2"/><path d="m4.6 9.6 3.4 3.4 3.4-3.4"/>"##,
        ),
        UiIcon::StopSquare => (
            "0 0 16 16",
            "1.8",
            r##"<rect x="4" y="4" width="8" height="8" rx="1.6"/>"##,
        ),
        UiIcon::Copy => (
            "0 0 24 24",
            "1.85",
            r##"<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"##,
        ),
        UiIcon::Rewind => (
            "0 0 24 24",
            "1.85",
            r##"<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/>"##,
        ),
        UiIcon::ChevronDown => (
            "0 0 16 16",
            "1.8",
            r##"<polyline points="4 6 8 10 12 6"/>"##,
        ),
        UiIcon::Paperclip => (
            "0 0 24 24",
            "1.85",
            r##"<path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/>"##,
        ),
        UiIcon::CloudCheck => (
            "0 0 24 24",
            "1.8",
            r##"<path d="M6 19a4 4 0 0 1-1-7.9A6 6 0 0 1 16.5 9a5 5 0 0 1 .5 10H6z"/><path d="m9 14 2 2 4-4"/>"##,
        ),
        UiIcon::Check => (
            "0 0 24 24",
            "2.4",
            r##"<polyline points="20 6 9 17 4 12"/>"##,
        ),
        UiIcon::Database => (
            "0 0 24 24",
            "1.85",
            r##"<ellipse cx="12" cy="5" rx="8" ry="3"/><path d="M4 5v14c0 1.66 3.58 3 8 3s8-1.34 8-3V5"/><path d="M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3"/>"##,
        ),
        UiIcon::Table => (
            "0 0 24 24",
            "1.85",
            r##"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 10h18"/><path d="M9 10v10"/>"##,
        ),
        UiIcon::Layers => (
            "0 0 24 24",
            "1.85",
            r##"<polygon points="12 3 3 8 12 13 21 8 12 3"/><polyline points="3 13 12 18 21 13"/><polyline points="3 18 12 22 21 18"/>"##,
        ),
        UiIcon::Download => (
            "0 0 24 24",
            "1.95",
            r##"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>"##,
        ),
    };
    let opacity_attr = if color.a < 0.999 {
        format!(r#" stroke-opacity="{:.3}""#, color.a.clamp(0.0, 1.0))
    } else {
        String::new()
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}" fill="none" stroke="{hex}"{opacity_attr} stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"##
    )
}

fn color_rgba_key(c: Color) -> u32 {
    let r = (c.r * 255.0).round().clamp(0.0, 255.0) as u32;
    let g = (c.g * 255.0).round().clamp(0.0, 255.0) as u32;
    let b = (c.b * 255.0).round().clamp(0.0, 255.0) as u32;
    let a = (c.a * 255.0).round().clamp(0.0, 255.0) as u32;
    (r << 24) | (g << 16) | (b << 8) | a
}

/// Rasterize & cache `UiIcon` SVGs into straight-alpha RGBA handles (4x supersampled + un-premultiplied
/// + 2-pass RGB bleed). Using `iced::widget::image` instead of `iced::widget::svg` avoids `iced_wgpu 0.14`'s
/// double-premultiply bug (`resvg` premultiplied Pixmap blended with `SrcAlpha/OneMinusSrcAlpha`), which
/// turned subpixel-centered white strokes like `ArrowUp`'s shaft into dark gray at 100% DPI.
fn cached_ui_icon_handle(kind: UiIcon, size: f32, color: Color) -> iced::widget::image::Handle {
    use std::collections::HashMap;
    use std::sync::Mutex;

    let dst_px = ((size.round() as u32).saturating_mul(2)).clamp(24, 96);
    let key = (kind, color_rgba_key(color), dst_px);

    static CACHE: OnceLock<Mutex<HashMap<(UiIcon, u32, u32), iced::widget::image::Handle>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(h) = guard.get(&key)
    {
        return h.clone();
    }

    let svg_str = ui_icon_svg(kind, color);
    let handle = match rasterize_material_svg_straight_rgba(svg_str.as_bytes(), dst_px) {
        Some(rgba) => iced::widget::image::Handle::from_rgba(dst_px, dst_px, rgba),
        None => iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, handle.clone());
    }
    handle
}

pub fn ui_icon<'a, M: 'a>(kind: UiIcon, size: f32, color: Color) -> Element<'a, M> {
    let handle = cached_ui_icon_handle(kind, size, color);
    iced::widget::image(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .filter_method(iced::widget::image::FilterMethod::Linear)
        .into()
}

// =========================================================================
// PROCEDURAL CALLIGRAPHIC HAIR-STRAND LEAF VEIN GENERATOR
// Every midrib, lateral vein & forked tendril is a closed variable-width
// tapered polygon (firm flared axil root -> silky body -> 0px needle tip),
// carved cleanly via SVG `<mask>` into the exact QuickAgent 4-leaf blades.
// =========================================================================

fn veined_handle(crop: BrandWatermarkCrop, is_dark: bool) -> Handle {
    static FULL_L: OnceLock<Handle> = OnceLock::new();
    static TR_L: OnceLock<Handle> = OnceLock::new();
    static BL_L: OnceLock<Handle> = OnceLock::new();
    static FULL_D: OnceLock<Handle> = OnceLock::new();
    static TR_D: OnceLock<Handle> = OnceLock::new();
    static BL_D: OnceLock<Handle> = OnceLock::new();

    match (is_dark, crop) {
        (false, BrandWatermarkCrop::Full) => FULL_L
            .get_or_init(|| Handle::from_memory(build_hair_veined_svg("6 6 52 52", "#1d9e75")))
            .clone(),
        (false, BrandWatermarkCrop::TopRightCornerBleed) => TR_L
            .get_or_init(|| Handle::from_memory(build_hair_veined_svg("6 20 38 38", "#1d9e75")))
            .clone(),
        (false, BrandWatermarkCrop::BottomLeftCornerBleed) => BL_L
            .get_or_init(|| Handle::from_memory(build_hair_veined_svg("20 6 38 38", "#1d9e75")))
            .clone(),
        (true, BrandWatermarkCrop::Full) => FULL_D
            .get_or_init(|| Handle::from_memory(build_hair_veined_svg("6 6 52 52", "#29be8f")))
            .clone(),
        (true, BrandWatermarkCrop::TopRightCornerBleed) => TR_D
            .get_or_init(|| Handle::from_memory(build_hair_veined_svg("6 20 38 38", "#29be8f")))
            .clone(),
        (true, BrandWatermarkCrop::BottomLeftCornerBleed) => BL_D
            .get_or_init(|| Handle::from_memory(build_hair_veined_svg("20 6 38 38", "#29be8f")))
            .clone(),
    }
}

#[derive(Clone, Copy)]
struct Pt(f32, f32);

fn cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt, t: f32) -> Pt {
    let mt = 1.0 - t;
    let x = mt * mt * mt * p0.0
        + 3.0 * mt * mt * t * p1.0
        + 3.0 * mt * t * t * p2.0
        + t * t * t * p3.0;
    let y = mt * mt * mt * p0.1
        + 3.0 * mt * mt * t * p1.1
        + 3.0 * mt * t * t * p2.1
        + t * t * t * p3.1;
    Pt(x, y)
}

fn cubic_deriv(p0: Pt, p1: Pt, p2: Pt, p3: Pt, t: f32) -> Pt {
    let mt = 1.0 - t;
    let dx = 3.0 * mt * mt * (p1.0 - p0.0)
        + 6.0 * mt * t * (p2.0 - p1.0)
        + 3.0 * t * t * (p3.0 - p2.0);
    let dy = 3.0 * mt * mt * (p1.1 - p0.1)
        + 6.0 * mt * t * (p2.1 - p1.1)
        + 3.0 * t * t * (p3.1 - p2.1);
    Pt(dx, dy)
}

fn rot180(p: Pt) -> Pt {
    Pt(64.0 - p.0, 64.0 - p.1)
}

fn leaf_width_envelope(u: f32) -> f32 {
    if u <= 0.0 || u >= 1.0 {
        return 0.0;
    }
    let norm = 0.47_f32.powf(0.78) * 0.53_f32.powf(0.88);
    u.powf(0.78) * (1.0 - u).powf(0.88) / norm
}

/// Appends one closed variable-width hair-strand polygon into the SVG `<mask>`.
fn push_hair_strand_svg(
    out: &mut String,
    p0: Pt,
    p1: Pt,
    p2: Pt,
    p3: Pt,
    w0: f32,
    flare: f32,
    power: f32,
    steps: usize,
) {
    let mut left = Vec::with_capacity(steps + 1);
    let mut right = Vec::with_capacity(steps);

    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let pt = cubic(p0, p1, p2, p3, t);
        let d = cubic_deriv(p0, p1, p2, p3, t);
        let mag = (d.0 * d.0 + d.1 * d.1).sqrt().max(1e-5);
        let nx = -d.1 / mag;
        let ny = d.0 / mag;
        let taper = w0 * (1.0 - t).powf(power);
        let axil = flare * (-((t / 0.09).powi(2))).exp();
        let w = taper + axil;
        if i == steps {
            left.push(pt);
        } else {
            left.push(Pt(pt.0 + nx * w, pt.1 + ny * w));
            right.push(Pt(pt.0 - nx * w, pt.1 - ny * w));
        }
    }

    let _ = write!(out, r#"<path d="M{:.2} {:.2}"#, left[0].0, left[0].1);
    for pt in left.iter().skip(1) {
        let _ = write!(out, " L{:.2} {:.2}", pt.0, pt.1);
    }
    for pt in right.iter().rev() {
        let _ = write!(out, " L{:.2} {:.2}", pt.0, pt.1);
    }
    out.push_str(r#" Z"/>"#);
}

fn append_leaf_hair_veins(
    out: &mut String,
    base: Pt,
    tip: Pt,
    max_half_w: f32,
    is_primary: bool,
    mirror: bool,
) {
    let (base, tip) = if mirror {
        (rot180(base), rot180(tip))
    } else {
        (base, tip)
    };
    let ax = tip.0 - base.0;
    let ay = tip.1 - base.1;
    let len = (ax * ax + ay * ay).sqrt();
    let ux = ax / len;
    let uy = ay / len;
    let px = -uy;
    let py = ux;

    let to_world = |u: f32, v: f32| Pt(base.0 + ux * (u * len) + px * v, base.1 + uy * (u * len) + py * v);

    // 1. Silky hair-tapered central midrib stem (graceful micro S-sway -> needle tip)
    let sway = if is_primary { 0.22 } else { -0.16 };
    push_hair_strand_svg(
        out,
        to_world(-0.02, 0.0),
        to_world(0.30, sway),
        to_world(0.66, -sway * 0.45),
        to_world(0.92, 0.0),
        if is_primary { 0.70 } else { 0.56 },
        if is_primary { 0.46 } else { 0.32 },
        1.55,
        28,
    );

    // 2. Alternating graceful forward-sweeping lateral hair veins + gossamer forked tendrils
    let left_us: &[f32] = if is_primary {
        &[0.14, 0.28, 0.43, 0.58, 0.72]
    } else {
        &[0.16, 0.34, 0.52, 0.69]
    };
    let right_us: &[f32] = if is_primary {
        &[0.20, 0.35, 0.50, 0.65, 0.77]
    } else {
        &[0.23, 0.42, 0.60, 0.75]
    };

    for (side, anchors) in [(1.0_f32, left_us), (-1.0_f32, right_us)] {
        for &u0 in anchors {
            let spine_v = sway * (std::f32::consts::PI * u0).sin() * 0.5;
            let span = if is_primary {
                0.34 - 0.19 * u0
            } else {
                0.30 - 0.16 * u0
            };
            let u_end = (u0 + span).min(0.89);
            let u_c1 = u0 + span * 0.42;
            let u_c2 = u0 + span * 0.78;

            let v_peak = leaf_width_envelope(u0 + span * 0.56) * max_half_w * 0.74;
            let v_end_env = leaf_width_envelope(u_end) * max_half_w * 0.64;

            let vp0 = to_world(u0, spine_v);
            let vp1 = to_world(u_c1, spine_v + side * (v_peak * 0.36));
            let vp2 = to_world(u_c2, side * (v_peak * 0.94));
            let vp3 = to_world(u_end, side * (v_peak * 0.88).min(v_end_env));

            let root_w = (if is_primary { 0.24 } else { 0.20 }) * (1.0 - 0.42 * u0);
            push_hair_strand_svg(out, vp0, vp1, vp2, vp3, root_w, root_w * 0.68, 1.80, 22);

            // Delicate forward-flowing hair tendril on lower & mid veins
            if u0 < 0.52 {
                let ft = 0.48;
                let fp0 = cubic(vp0, vp1, vp2, vp3, ft);
                let f_u_end = (u0 + span * 1.05).min(0.86);
                let f_v_end = side * (leaf_width_envelope(f_u_end) * max_half_w * 0.79);
                let fp3 = to_world(f_u_end, f_v_end);
                let d = cubic_deriv(vp0, vp1, vp2, vp3, ft);
                let mag = (d.0 * d.0 + d.1 * d.1).sqrt().max(1e-5);
                let tx_v = d.0 / mag;
                let ty_v = d.1 / mag;
                let dist = ((fp3.0 - fp0.0).powi(2) + (fp3.1 - fp0.1).powi(2)).sqrt();
                let fp1 = Pt(fp0.0 + tx_v * dist * 0.38, fp0.1 + ty_v * dist * 0.38);
                let fp2 = Pt(fp3.0 - ux * dist * 0.32, fp3.1 - uy * dist * 0.32);
                push_hair_strand_svg(
                    out,
                    fp0,
                    fp1,
                    fp2,
                    fp3,
                    root_w * 0.46,
                    root_w * 0.20,
                    1.85,
                    14,
                );
            }
        }
    }
}

fn build_hair_veined_svg(view_box: &str, fill: &str) -> Vec<u8> {
    let mut svg = String::with_capacity(28_000);
    let _ = write!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="{view_box}" fill="none"><defs><mask id="hair-veins"><rect x="0" y="0" width="64" height="64" fill="#ffffff"/><g fill="#000000">"##
    );

    append_leaf_hair_veins(&mut svg, Pt(33.7, 30.3), Pt(55.5, 8.5), 10.2, true, false);
    append_leaf_hair_veins(&mut svg, Pt(33.7, 30.3), Pt(55.5, 8.5), 10.2, true, true);
    append_leaf_hair_veins(&mut svg, Pt(29.1, 29.1), Pt(10.5, 10.5), 7.6, false, false);
    append_leaf_hair_veins(&mut svg, Pt(29.1, 29.1), Pt(10.5, 10.5), 7.6, false, true);

    // Full pure 4-leaf BrandMark silhouettes (without blunt triangular cut; hair-vein mask carves midrib + veins)
    let _ = write!(
        svg,
        r##"</g></mask></defs><g fill="{fill}" mask="url(#hair-veins)">
  <path d="M32.4 29.0C31.5 13.5 39.5 8.5 55.5 8.5C55.5 24.5 50.5 32.5 35.0 31.6Z" />
  <path d="M32.4 29.0C31.5 13.5 39.5 8.5 55.5 8.5C55.5 24.5 50.5 32.5 35.0 31.6Z" transform="rotate(180 32 32)" />
  <path d="M29.8 28.4C29.2 17.5 22.0 11.2 10.5 10.5C11.2 22.0 17.5 29.2 28.4 29.8Z" />
  <path d="M29.8 28.4C29.2 17.5 22.0 11.2 10.5 10.5C11.2 22.0 17.5 29.2 28.4 29.8Z" transform="rotate(180 32 32)" />
</g></svg>"##
    );
    svg.into_bytes()
}

// =========================================================================
// PURE-PAPER BOTANICAL-MINIMALIST TOOL CATEGORY ICONS (14 REACT CATEGORIES)
// =========================================================================

/// Tool call categories aligned with React UI's `toolVisuals.tsx` (`ToolTone` + domain icons),
/// rendered as crisp baked-color native-AA SVGs inside asymmetric leaf-stamp flat chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolIcon {
    Read,
    Edit,
    Run,
    Search,
    Dir,
    Task,
    Agent,
    Web,
    Media,
    Context,
    Git,
    Ssh,
    Danger,
    Neutral,
}

impl ToolIcon {
    /// Harmonious Pure-Paper badge fill + SVG stroke hex pair for light & dark themes.
    pub fn palette_colors(self, dark: bool) -> (Color, &'static str) {
        if dark {
            match self {
                ToolIcon::Read => (Color::from_rgb8(0x18, 0x2F, 0x29), "#3ED1A2"),
                ToolIcon::Edit => (Color::from_rgb8(0x2E, 0x26, 0x16), "#EBC663"),
                ToolIcon::Run => (Color::from_rgb8(0x1C, 0x29, 0x26), "#7FE3C2"),
                ToolIcon::Search => (Color::from_rgb8(0x17, 0x2D, 0x26), "#4CD4A8"),
                ToolIcon::Dir => (Color::from_rgb8(0x1B, 0x2A, 0x25), "#6FD1AF"),
                ToolIcon::Task => (Color::from_rgb8(0x17, 0x34, 0x2A), "#29BE8F"),
                ToolIcon::Agent => (Color::from_rgb8(0x26, 0x21, 0x35), "#B59CEB"),
                ToolIcon::Web => (Color::from_rgb8(0x18, 0x29, 0x36), "#6CB8EB"),
                ToolIcon::Media => (Color::from_rgb8(0x31, 0x1F, 0x1B), "#F08265"),
                ToolIcon::Context => (Color::from_rgb8(0x28, 0x26, 0x1D), "#CFC398"),
                ToolIcon::Git => (Color::from_rgb8(0x1A, 0x2D, 0x28), "#52D6AA"),
                ToolIcon::Ssh => (Color::from_rgb8(0x1B, 0x27, 0x30), "#73B8D6"),
                ToolIcon::Danger => (Color::from_rgb8(0x36, 0x1E, 0x1A), "#F27B63"),
                ToolIcon::Neutral => (Color::from_rgb8(0x1E, 0x27, 0x25), "#A5B4AF"),
            }
        } else {
            match self {
                ToolIcon::Read => (Color::from_rgb8(0xE6, 0xF4, 0xEF), "#148763"),
                ToolIcon::Edit => (Color::from_rgb8(0xFB, 0xF3, 0xDC), "#B07514"),
                ToolIcon::Run => (Color::from_rgb8(0xEA, 0xF1, 0xEE), "#1E4D3F"),
                ToolIcon::Search => (Color::from_rgb8(0xE4, 0xF4, 0xEE), "#0F6E50"),
                ToolIcon::Dir => (Color::from_rgb8(0xEC, 0xF4, 0xF1), "#26735B"),
                ToolIcon::Task => (Color::from_rgb8(0xDF, 0xF3, 0xEB), "#1D9E75"),
                ToolIcon::Agent => (Color::from_rgb8(0xF0, 0xEC, 0xFA), "#6B4FA8"),
                ToolIcon::Web => (Color::from_rgb8(0xE6, 0xF2, 0xFA), "#226FA1"),
                ToolIcon::Media => (Color::from_rgb8(0xFD, 0xEB, 0xE5), "#CC5436"),
                ToolIcon::Context => (Color::from_rgb8(0xF3, 0xF0, 0xE6), "#7A704D"),
                ToolIcon::Git => (Color::from_rgb8(0xE6, 0xF3, 0xEE), "#157C5B"),
                ToolIcon::Ssh => (Color::from_rgb8(0xEA, 0xF1, 0xF6), "#2A6480"),
                ToolIcon::Danger => (Color::from_rgb8(0xFD, 0xE9, 0xE4), "#D14C32"),
                ToolIcon::Neutral => (Color::from_rgb8(0xF1, 0xF5, 0xF3), "#4B5855"),
            }
        }
    }

    fn svg_body(self) -> &'static str {
        match self {
            // Document with gentle organic leaf corner fold & clean reading lines
            ToolIcon::Read => {
                r##"<path d="M13.5 3.5H7.2a2.2 2.2 0 0 0-2.2 2.2v12.6a2.2 2.2 0 0 0 2.2 2.2h9.6a2.2 2.2 0 0 0 2.2-2.2V9L13.5 3.5Z"/><path d="M13.5 3.5V7.5a1.5 1.5 0 0 0 1.5 1.5H19"/><path d="M8.5 13h7M8.5 16.5h4.8"/>"##
            }
            // Botanical calligraphic nib pen + ink line
            ToolIcon::Edit => {
                r##"<path d="M15.8 4.4a2.3 2.3 0 0 1 3.3 3.3L9.4 17.4 5 18.8l1.4-4.4 9.4-10Z"/><path d="M13.6 6.6l3.3 3.3"/><path d="M13.5 19.2H19.5"/>"##
            }
            // Rounded leaf-corner terminal with prompt >_
            ToolIcon::Run => {
                r##"<path d="M5.5 4.5h11a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3h-11a2 2 0 0 1-2-2v-10a3 3 0 0 1 2-3Z"/><path d="m7.8 9.2 3.1 2.8-3.1 2.8M12.5 15h4"/>"##
            }
            // Precision magnifying lens with subtle inner leaf glint
            ToolIcon::Search => {
                r##"<circle cx="10.8" cy="10.8" r="6.3"/><path d="m15.6 15.6 4.2 4.2"/><path d="M8.5 8.8a3.2 3.2 0 0 1 3.5-.7"/>"##
            }
            // Minimalist open folder
            ToolIcon::Dir => {
                r##"<path d="M3.5 7.5a2 2 0 0 1 2-2h4.2l1.8 2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V7.5Z"/><path d="M3.5 10.5h17"/>"##
            }
            // Organic leaf-check milestone
            ToolIcon::Task => {
                r##"<path d="M11 4.2h6.8a1.2 1.2 0 0 1 1.2 1.2v6.8a7 7 0 0 1-7 7H6.2a1.2 1.2 0 0 1-1.2-1.2v-5.8a8 8 0 0 1 6-8Z"/><path d="m8.8 12.4 2.2 2.2 4.6-4.8"/>"##
            }
            // Connected sprouting subagent duo
            ToolIcon::Agent => {
                r##"<circle cx="8" cy="7.5" r="2.7"/><circle cx="16.5" cy="16" r="2.5"/><path d="M10.4 9.1c2.4 1.3 3.9 2.9 4.8 4.6"/><path d="M4.2 17.8c.5-2.6 2-4.1 3.8-4.1 1.2 0 2.2.5 2.9 1.4"/>"##
            }
            // Minimalist globe meridian & latitude
            ToolIcon::Web => {
                r##"<circle cx="12" cy="12" r="8"/><path d="M4.2 12h15.6"/><path d="M12 4c2.5 2.4 3.5 5.1 3.5 8s-1 5.6-3.5 8c-2.5-2.4-3.5-5.1-3.5-8s1-5.6 3.5-8Z"/>"##
            }
            // Framed botanical horizon / image
            ToolIcon::Media => {
                r##"<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><circle cx="8.8" cy="9.5" r="1.4"/><path d="m4.5 17 4.4-4.2 3.1 2.9 2.6-2.4 4.9 4.2"/>"##
            }
            // Stacked paper archive / memory layers
            ToolIcon::Context => {
                r##"<path d="m12 4.2 8 4.1-8 4.1-8-4.1 8-4.1Z"/><path d="m4 12.2 8 4.1 8-4.1"/><path d="m4 16 8 4.1 8-4.1"/>"##
            }
            // Crisp git branch fork
            ToolIcon::Git => {
                r##"<circle cx="7" cy="6.2" r="2.2"/><circle cx="7" cy="17.8" r="2.2"/><circle cx="17.2" cy="10.8" r="2.2"/><path d="M7 8.4v7.2M9.2 6.8c3.6 0 6.5 1.1 7.6 2.1"/>"##
            }
            // Remote SSH server node + signal arc
            ToolIcon::Ssh => {
                r##"<rect x="4" y="12.5" width="16" height="6.5" rx="2.2"/><circle cx="8" cy="15.8" r="1"/><path d="M12 15.8h4.5"/><path d="M8.2 9.4a5.5 5.5 0 0 1 7.6 0M10.4 6.6a8.6 8.6 0 0 1 3.2 0"/>"##
            }
            // Rounded warning triangle
            ToolIcon::Danger => {
                r##"<path d="M10.4 4.8a1.8 1.8 0 0 1 3.2 0l6.4 11.8a1.8 1.8 0 0 1-1.6 2.7H5.6a1.8 1.8 0 0 1-1.6-2.7L10.4 4.8Z"/><path d="M12 9.6v4.1"/><circle cx="12" cy="16.4" r="0.8"/>"##
            }
            // Four-petal botanical spark echoing QuickAgent BrandMark
            ToolIcon::Neutral => {
                r##"<path d="M12 3.8c.7 4.1 2.1 5.5 6.2 6.2-4.1.7-5.5 2.1-6.2 6.2-.7-4.1-2.1-5.5-6.2-6.2 4.1-.7 5.5-2.1 6.2-6.2Z"/><circle cx="18" cy="18" r="1.5"/>"##
            }
        }
    }
}

fn tool_icon_handle(kind: ToolIcon, dark: bool) -> Handle {
    let (_, stroke_hex) = kind.palette_colors(dark);
    let body = kind.svg_body();
    let svg_str = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{stroke_hex}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"##
    );
    Handle::from_memory(svg_str.into_bytes())
}

/// Asymmetric flat leaf-stamp badge (`24x24`) holding a crisp Pure-Paper tool category vector icon.
pub fn tool_icon_badge<'a, M: 'a>(kind: ToolIcon, dark: bool, is_error: bool) -> Element<'a, M> {
    let effective = if is_error { ToolIcon::Danger } else { kind };
    let (bg, _) = effective.palette_colors(dark);
    let glyph = iced::widget::svg(tool_icon_handle(effective, dark))
        .width(Length::Fixed(14.0))
        .height(Length::Fixed(14.0));
    let radius = Radius {
        top_left: 9.0,
        top_right: 3.0,
        bottom_right: 9.0,
        bottom_left: 9.0,
    };
    container(glyph)
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(24.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius,
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        })
        .into()
}

/// Minimalist rounded-cap disclosure chevron SVG (no text label).
pub fn chevron_icon<'a, M: 'a>(expanded: bool, dark: bool) -> Element<'a, M> {
    let stroke = if dark { "#6c7d78" } else { "#9aa6a2" };
    let path = if expanded {
        "M7 14.5 12 9.5l5 5"
    } else {
        "M7 9.5 12 14.5l5-5"
    };
    let svg_str = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{stroke}" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"##
    );
    iced::widget::svg(Handle::from_memory(svg_str.into_bytes()))
        .width(Length::Fixed(13.0))
        .height(Length::Fixed(13.0))
        .into()
}

/// Crisp checkmark SVG used inside completed Task Plan nodes & 100% ring.
pub fn plan_check_icon<'a, M: 'a>(size: f32, stroke_hex: &str) -> Element<'a, M> {
    let svg_str = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="{stroke_hex}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.4 8.3 6.5 11.4 12.6 4.8"/></svg>"##
    );
    iced::widget::svg(Handle::from_memory(svg_str.into_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Embedded QuickAgent balanced Breeze application icon (`512x512` RGBA PNG).
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/icon.png");

/// Decode the embedded QuickAgent logo PNG into RGBA8 and box-downsample to `target_size`
/// so window managers (Windows / macOS / X11 / Wayland) receive a crisp, lightweight icon.
pub fn decode_app_icon_rgba(target_size: u32) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(APP_ICON_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let src_w = info.width;
    let src_h = info.height;
    let bytes = &buf[..info.buffer_size()];

    // Ensure 4-byte RGBA layout regardless of source PNG color type
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((src_w * src_h * 4) as usize);
            for chunk in bytes.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        _ => return None,
    };

    if target_size == 0 || (src_w <= target_size && src_h <= target_size) {
        return Some((rgba, src_w, src_h));
    }

    // Box-filter downsample for crisp anti-aliased edges on titlebars & docks
    let dst_w = target_size;
    let dst_h = target_size;
    let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
    for dy in 0..dst_h {
        let y0 = (dy as u64 * src_h as u64 / dst_h as u64) as u32;
        let y1 = (((dy + 1) as u64 * src_h as u64 + dst_h as u64 - 1) / dst_h as u64)
            .min(src_h as u64) as u32;
        for dx in 0..dst_w {
            let x0 = (dx as u64 * src_w as u64 / dst_w as u64) as u32;
            let x1 = (((dx + 1) as u64 * src_w as u64 + dst_w as u64 - 1) / dst_w as u64)
                .min(src_w as u64) as u32;
            let mut r_sum = 0u64;
            let mut g_sum = 0u64;
            let mut b_sum = 0u64;
            let mut a_sum = 0u64;
            let mut count = 0u64;
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    let idx = ((sy * src_w + sx) * 4) as usize;
                    let a = rgba[idx + 3] as u64;
                    // Premultiplied accumulation avoids dark fringing around transparent leaves
                    r_sum += rgba[idx] as u64 * a;
                    g_sum += rgba[idx + 1] as u64 * a;
                    b_sum += rgba[idx + 2] as u64 * a;
                    a_sum += a;
                    count += 1;
                }
            }
            let oidx = ((dy * dst_w + dx) * 4) as usize;
            let a_avg = (a_sum / count.max(1)).min(255);
            if a_sum > 0 {
                out[oidx] = (r_sum / a_sum).min(255) as u8;
                out[oidx + 1] = (g_sum / a_sum).min(255) as u8;
                out[oidx + 2] = (b_sum / a_sum).min(255) as u8;
                out[oidx + 3] = a_avg as u8;
            }
        }
    }
    Some((out, dst_w, dst_h))
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
const APP_ICON_ICO: &[u8] = include_bytes!("../../../assets/icons/icon.ico");

/// Select the best-matching frame slice from an in-memory `.ico` container for `target_px`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn select_ico_frame(ico: &[u8], target_px: u32) -> Option<&[u8]> {
    if ico.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let icon_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || icon_type != 1 || count == 0 || ico.len() < 6 + count * 16 {
        return None;
    }
    let mut best: Option<(u32, bool, &[u8])> = None;
    for i in 0..count {
        let base = 6 + i * 16;
        let w = if ico[base] == 0 { 256 } else { ico[base] as u32 };
        let h = if ico[base + 1] == 0 { 256 } else { ico[base + 1] as u32 };
        let size = u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]]) as usize;
        let offset = u32::from_le_bytes([ico[base + 12], ico[base + 13], ico[base + 14], ico[base + 15]]) as usize;
        let Some(end) = offset.checked_add(size) else {
            continue;
        };
        if end > ico.len() || size == 0 {
            continue;
        }
        let dim = w.max(h);
        let diff = dim.abs_diff(target_px);
        let ge = dim >= target_px;
        let slice = &ico[offset..end];
        let replace = match best {
            None => true,
            Some((best_diff, best_ge, _)) => {
                diff < best_diff || (diff == best_diff && ge && !best_ge)
            }
        };
        if replace {
            best = Some((diff, ge, slice));
        }
    }
    best.map(|(_, _, slice)| slice)
}

/// Set an explicit Windows AppUserModelID before creating windows so Windows 10/11
/// taskbar groups and pins QuickAgent cleanly under its own identity.
#[cfg(windows)]
pub fn set_windows_app_user_model_id() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let wide: Vec<u16> = "com.grow.quickagent\0".encode_utf16().collect();
    // SAFETY: `wide` is NUL-terminated UTF-16 valid for the duration of the call.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}

/// Apply `ICON_BIG` (taskbar + Alt-Tab) and `ICON_SMALL` (titlebar + hover thumbnail)
/// directly to the Win32 window. `iced_winit` only calls `winit`'s `with_window_icon`
/// (`ICON_SMALL`) and omits `with_taskbar_icon` (`ICON_BIG`), causing Windows 11's
/// taskbar button to fall back to the generic executable icon.
#[cfg(windows)]
pub fn apply_windows_taskbar_icon(raw_hwnd: u64) {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, GCLP_HICON, GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL,
        LR_DEFAULTCOLOR, SendMessageW, SetClassLongPtrW, WM_SETICON,
    };

    if raw_hwnd == 0 {
        return;
    }

    // Create & leak process-lifetime HICON handles once so Windows never references a freed handle.
    static WIN_HICONS: OnceLock<(usize, usize)> = OnceLock::new();
    let &(big_ptr, small_ptr) = WIN_HICONS.get_or_init(|| {
        let make = |target_px: u32| -> usize {
            let Some(frame) = select_ico_frame(APP_ICON_ICO, target_px) else {
                return 0;
            };
            // SAFETY: `frame` is a valid in-memory ICO image entry slice.
            let hicon: HICON = unsafe {
                CreateIconFromResourceEx(
                    frame.as_ptr(),
                    frame.len() as u32,
                    1,
                    0x0003_0000,
                    0,
                    0,
                    LR_DEFAULTCOLOR,
                )
            };
            hicon as usize
        };
        let big = make(64);
        let small = make(32);
        (big, small)
    });

    let hwnd: HWND = raw_hwnd as usize as HWND;
    // SAFETY: `hwnd` is the live main window HWND returned by `iced::window::raw_id`.
    unsafe {
        if big_ptr != 0 {
            let big = big_ptr as isize;
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big);
            SetClassLongPtrW(hwnd, GCLP_HICON, big);
        }
        if small_ptr != 0 {
            let small = small_ptr as isize;
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small);
            SetClassLongPtrW(hwnd, GCLP_HICONSM, small);
        }
    }
}

/// Build the cross-platform `iced::window::Icon` from QuickAgent's balanced Breeze logo.
pub fn app_window_icon() -> Option<iced::window::Icon> {
    let (rgba, w, h) = decode_app_icon_rgba(128)?;
    iced::window::icon::from_rgba(rgba, w, h).ok()
}

/// On Linux Wayland (KDE/GNOME), compositors resolve the window titlebar & taskbar icon
/// via `application_id` matching `~/.local/share/applications/<app_id>.desktop`.
/// Ensure the icon file and `.desktop` entry exist (non-destructively) so users never see
/// the fallback yellow Wayland "W" icon.
#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_icon() {
    let Ok(home) = std::env::var("HOME") else {
        return;
    };
    let home = std::path::PathBuf::from(home);
    let icon_dir = home.join(".local/share/icons/hicolor/512x512/apps");
    let icon_path = icon_dir.join("quickagent.png");
    if !icon_path.exists() {
        if std::fs::create_dir_all(&icon_dir).is_ok() {
            let _ = std::fs::write(&icon_path, APP_ICON_PNG);
        }
    }
    let apps_dir = home.join(".local/share/applications");
    let desktop_path = apps_dir.join("com.grow.agent.desktop");
    if !desktop_path.exists() {
        if std::fs::create_dir_all(&apps_dir).is_ok() {
            let exe = std::env::current_exe()
                .ok()
                .and_then(|p| p.to_str().map(str::to_string))
                .unwrap_or_else(|| "quickagent-iced".to_string());
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName=QuickAgent\nExec={exe}\nIcon={}\nTerminal=false\nNoDisplay=true\nStartupWMClass=com.grow.agent\n",
                icon_path.display()
            );
            let _ = std::fs::write(&desktop_path, entry);
        }
    }
}

// =========================================================================
// CLASSIC MATERIAL ICON THEME FILE & FOLDER SVGs (Aligned to React `RichFileIcon.tsx`)
// =========================================================================

const MAT_AUDIO: &[u8] = include_bytes!("../../../assets/material-icons/audio.svg");
const MAT_C: &[u8] = include_bytes!("../../../assets/material-icons/c.svg");
const MAT_CONSOLE: &[u8] = include_bytes!("../../../assets/material-icons/console.svg");
const MAT_CPP: &[u8] = include_bytes!("../../../assets/material-icons/cpp.svg");
const MAT_CSS: &[u8] = include_bytes!("../../../assets/material-icons/css.svg");
const MAT_DATABASE: &[u8] = include_bytes!("../../../assets/material-icons/database.svg");
const MAT_DOCKER: &[u8] = include_bytes!("../../../assets/material-icons/docker.svg");
const MAT_DOCUMENT: &[u8] = include_bytes!("../../../assets/material-icons/document.svg");
const MAT_FILE: &[u8] = include_bytes!("../../../assets/material-icons/file.svg");
const MAT_FOLDER: &[u8] = include_bytes!("../../../assets/material-icons/folder.svg");
const MAT_FOLDER_OPEN: &[u8] = include_bytes!("../../../assets/material-icons/folder-open.svg");
const MAT_GIT: &[u8] = include_bytes!("../../../assets/material-icons/git.svg");
const MAT_GO: &[u8] = include_bytes!("../../../assets/material-icons/go.svg");
const MAT_HTML: &[u8] = include_bytes!("../../../assets/material-icons/html.svg");
const MAT_IMAGE: &[u8] = include_bytes!("../../../assets/material-icons/image.svg");
const MAT_JAVA: &[u8] = include_bytes!("../../../assets/material-icons/java.svg");
const MAT_JAVASCRIPT: &[u8] = include_bytes!("../../../assets/material-icons/javascript.svg");
const MAT_JSON: &[u8] = include_bytes!("../../../assets/material-icons/json.svg");
const MAT_KOTLIN: &[u8] = include_bytes!("../../../assets/material-icons/kotlin.svg");
const MAT_LOCK: &[u8] = include_bytes!("../../../assets/material-icons/lock.svg");
const MAT_MARKDOWN: &[u8] = include_bytes!("../../../assets/material-icons/markdown.svg");
const MAT_PDF: &[u8] = include_bytes!("../../../assets/material-icons/pdf.svg");
const MAT_POWERPOINT: &[u8] = include_bytes!("../../../assets/material-icons/powerpoint.svg");
const MAT_PYTHON: &[u8] = include_bytes!("../../../assets/material-icons/python.svg");
const MAT_QDESIGN: &[u8] = include_bytes!("../../../assets/material-icons/qdesign.svg");
const MAT_REACT: &[u8] = include_bytes!("../../../assets/material-icons/react.svg");
const MAT_REACT_TS: &[u8] = include_bytes!("../../../assets/material-icons/react_ts.svg");
const MAT_RUST: &[u8] = include_bytes!("../../../assets/material-icons/rust.svg");
const MAT_SETTINGS: &[u8] = include_bytes!("../../../assets/material-icons/settings.svg");
const MAT_SWIFT: &[u8] = include_bytes!("../../../assets/material-icons/swift.svg");
const MAT_TABLE: &[u8] = include_bytes!("../../../assets/material-icons/table.svg");
const MAT_TOML: &[u8] = include_bytes!("../../../assets/material-icons/toml.svg");
const MAT_TYPESCRIPT: &[u8] = include_bytes!("../../../assets/material-icons/typescript.svg");
const MAT_VIDEO: &[u8] = include_bytes!("../../../assets/material-icons/video.svg");
const MAT_VUE: &[u8] = include_bytes!("../../../assets/material-icons/vue.svg");
const MAT_WORD: &[u8] = include_bytes!("../../../assets/material-icons/word.svg");
const MAT_XML: &[u8] = include_bytes!("../../../assets/material-icons/xml.svg");
const MAT_YAML: &[u8] = include_bytes!("../../../assets/material-icons/yaml.svg");
const MAT_ZIP: &[u8] = include_bytes!("../../../assets/material-icons/zip.svg");

/// Resolve the classic Material Icon Theme SVG bytes for any POSIX or Windows file path.
pub fn material_file_icon_bytes(path_or_name: &str) -> &'static [u8] {
    let trimmed = path_or_name.trim().trim_matches('"');
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed);
    let lower = base.to_ascii_lowercase();

    // Special filenames (matching VS Code Material Icon Theme)
    if lower == "dockerfile" || lower.starts_with("dockerfile.") || lower == ".dockerignore" {
        return MAT_DOCKER;
    }
    if lower == ".gitignore"
        || lower == ".gitattributes"
        || lower == ".gitmodules"
        || lower == ".gitkeep"
    {
        return MAT_GIT;
    }
    if lower.ends_with(".lock")
        || lower == "package-lock.json"
        || lower == "pnpm-lock.yaml"
        || lower == "yarn.lock"
    {
        return MAT_LOCK;
    }
    if lower == ".env"
        || lower.starts_with(".env.")
        || lower == ".editorconfig"
        || lower == ".npmrc"
        || lower == ".prettierrc"
        || lower == ".eslintrc"
    {
        return MAT_SETTINGS;
    }

    let ext = match lower.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < lower.len() => &lower[dot + 1..],
        _ => "",
    };

    match ext {
        // Office, Design & Documents
        "qdesign" => MAT_QDESIGN,
        "pdf" => MAT_PDF,
        "doc" | "docx" | "rtf" => MAT_WORD,
        "xls" | "xlsx" | "csv" | "tsv" => MAT_TABLE,
        "ppt" | "pptx" => MAT_POWERPOINT,
        "md" | "markdown" | "mdx" => MAT_MARKDOWN,
        "sql" | "db" | "sqlite" | "sqlite3" => MAT_DATABASE,
        // Media & Archives
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" => MAT_IMAGE,
        "zip" | "tar" | "gz" | "tgz" | "rar" | "7z" | "xz" | "bz2" => MAT_ZIP,
        "mp3" | "wav" | "ogg" | "m4a" | "flac" => MAT_AUDIO,
        "mp4" | "mov" | "webm" | "mkv" | "avi" => MAT_VIDEO,
        // Code & Config
        "rs" => MAT_RUST,
        "ts" | "mts" | "cts" => MAT_TYPESCRIPT,
        "tsx" => MAT_REACT_TS,
        "js" | "mjs" | "cjs" => MAT_JAVASCRIPT,
        "jsx" => MAT_REACT,
        "py" | "pyw" | "pyi" => MAT_PYTHON,
        "go" => MAT_GO,
        "java" => MAT_JAVA,
        "kt" | "kts" => MAT_KOTLIN,
        "swift" => MAT_SWIFT,
        "c" | "h" => MAT_C,
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => MAT_CPP,
        "vue" => MAT_VUE,
        "html" | "htm" | "xhtml" => MAT_HTML,
        "css" | "scss" | "sass" | "less" => MAT_CSS,
        "json" | "jsonc" | "jsonl" | "ndjson" => MAT_JSON,
        "yaml" | "yml" => MAT_YAML,
        "toml" => MAT_TOML,
        "xml" | "xsd" | "xsl" | "plist" => MAT_XML,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => MAT_CONSOLE,
        "ini" | "cfg" | "conf" | "properties" | "env" => MAT_SETTINGS,
        "txt" | "log" => MAT_DOCUMENT,
        "" => MAT_DOCUMENT,
        _ => MAT_FILE,
    }
}

/// Rasterize a Material SVG via `resvg` with 4x supersampling, premultiplied box downsample,
/// straight-alpha un-premultiplication (fixing `iced_wgpu 0.14`'s double-premultiply dark fringe),
/// and 2-pass transparent RGB bleed so GPU bilinear filtering never halos black.
fn rasterize_material_svg_straight_rgba(svg_bytes: &[u8], dst_px: u32) -> Option<Vec<u8>> {
    let dst_px = dst_px.clamp(16, 128);
    let ss: u32 = 4;
    let src_px = dst_px * ss;

    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opts).ok()?;
    let tree_size = tree.size();
    if tree_size.width() <= 0.0 || tree_size.height() <= 0.0 {
        return None;
    }

    let mut pixmap = tiny_skia::Pixmap::new(src_px, src_px)?;
    let scale = (src_px as f32 / tree_size.width()).min(src_px as f32 / tree_size.height());
    let offset_x = (src_px as f32 - tree_size.width() * scale) * 0.5;
    let offset_y = (src_px as f32 - tree_size.height() * scale) * 0.5;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(offset_x, offset_y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // 1. Box-filter downsample 4x4 in premultiplied RGBA space (exact area coverage)
    let src = pixmap.data();
    let mut out = vec![0u8; (dst_px * dst_px * 4) as usize];
    let samples = (ss * ss) as u32;
    for y in 0..dst_px {
        for x in 0..dst_px {
            let mut pr = 0u32;
            let mut pg = 0u32;
            let mut pb = 0u32;
            let mut pa = 0u32;
            for sy in 0..ss {
                let row_off = ((y * ss + sy) * src_px + x * ss) as usize * 4;
                for sx in 0..ss {
                    let i = row_off + (sx as usize) * 4;
                    pr += src[i] as u32;
                    pg += src[i + 1] as u32;
                    pb += src[i + 2] as u32;
                    pa += src[i + 3] as u32;
                }
            }
            let a = (pa + samples / 2) / samples;
            let di = ((y * dst_px + x) * 4) as usize;
            if a == 0 {
                out[di] = 0;
                out[di + 1] = 0;
                out[di + 2] = 0;
                out[di + 3] = 0;
            } else {
                // 2. Un-premultiply to straight RGBA for iced_wgpu's SrcAlpha/OneMinusSrcAlpha pipeline
                let r = ((pr * 255 + pa / 2) / pa).min(255) as u8;
                let g = ((pg * 255 + pa / 2) / pa).min(255) as u8;
                let b = ((pb * 255 + pa / 2) / pa).min(255) as u8;
                out[di] = r;
                out[di + 1] = g;
                out[di + 2] = b;
                out[di + 3] = a.min(255) as u8;
            }
        }
    }

    // 3. Bleed neighbor RGB into fully transparent pixels (2 passes) so bilinear sampling never pulls black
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

    Some(out)
}

fn cached_material_handle(svg_bytes: &'static [u8], size: f32) -> iced::widget::image::Handle {
    use std::collections::HashMap;
    use std::sync::Mutex;

    // 2x target pixels stays in the [1.0x, 2.0x] GPU bilinear sweet spot across 100%/125%/150%/200% DPI.
    let dst_px = ((size.round() as u32).saturating_mul(2)).clamp(24, 96);
    let key = (svg_bytes.as_ptr() as usize, dst_px);

    static CACHE: OnceLock<Mutex<HashMap<(usize, u32), iced::widget::image::Handle>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(h) = guard.get(&key)
    {
        return h.clone();
    }

    let handle = match rasterize_material_svg_straight_rgba(svg_bytes, dst_px) {
        Some(rgba) => iced::widget::image::Handle::from_rgba(dst_px, dst_px, rgba),
        None => iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, handle.clone());
    }
    handle
}

fn material_icon_widget<'a, M: 'a>(svg_bytes: &'static [u8], size: f32) -> Element<'a, M> {
    let handle = cached_material_handle(svg_bytes, size);
    iced::widget::image(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .filter_method(iced::widget::image::FilterMethod::Linear)
        .into()
}

/// Renders a crisp `viewBox="0 0 24 24"` SVG icon tinted with `color`, rasterized
/// to straight-RGBA at 2x resolution and cached by `(id, px, rgba)` to avoid GPU fringe.
pub fn tinted_svg_icon<'a, M: 'a>(
    id: &'static str,
    inner_xml: &str,
    size: f32,
    color: Color,
) -> Element<'a, M> {
    use std::collections::HashMap;
    use std::sync::Mutex;

    let dst_px = ((size.round() as u32).saturating_mul(2)).clamp(24, 96);
    let r = (color.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (color.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (color.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (color.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    let key = (id.as_ptr() as usize, dst_px, r, g, b, a);

    static CACHE: OnceLock<Mutex<HashMap<(usize, u32, u8, u8, u8, u8), iced::widget::image::Handle>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let handle = if let Ok(guard) = cache.lock()
        && let Some(h) = guard.get(&key)
    {
        h.clone()
    } else {
        let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
        let opacity = format!("{:.3}", a as f32 / 255.0);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="{hex}" stroke-opacity="{opacity}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" color="{hex}">{inner_xml}</svg>"##
        );
        let h = match rasterize_material_svg_straight_rgba(svg.as_bytes(), dst_px) {
            Some(rgba) => iced::widget::image::Handle::from_rgba(dst_px, dst_px, rgba),
            None => iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
        };
        if let Ok(mut guard) = cache.lock() {
            guard.insert(key, h.clone());
        }
        h
    };
    iced::widget::image(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .filter_method(iced::widget::image::FilterMethod::Linear)
        .into()
}

/// Renders the classic full-color Material Icon Theme icon (crisp straight-alpha supersampled).
pub fn material_file_icon<'a, M: 'a>(path_or_name: &str, size: f32) -> Element<'a, M> {
    material_icon_widget(material_file_icon_bytes(path_or_name), size)
}

fn studio_png_bytes(slot_id: &str) -> Option<&'static [u8]> {
    let lower = slot_id.trim().to_ascii_lowercase();
    if lower == "ppt" || lower.starts_with("ppt-") || lower == "pptx" {
        Some(STUDIO_PPT_PNG)
    } else if lower == "word" || lower.starts_with("word-") || lower.starts_with("docx") {
        Some(STUDIO_WORD_PNG)
    } else if lower == "markdown" || lower == "md" || lower.starts_with("markdown-") || lower.starts_with("md-") {
        Some(STUDIO_MARKDOWN_PNG)
    } else if lower == "excel" || lower.starts_with("excel-") || lower == "xlsx" || lower == "sheet" || lower == "sheets" {
        Some(STUDIO_EXCEL_PNG)
    } else if lower == "pdf" || lower.starts_with("pdf-") {
        Some(STUDIO_PDF_PNG)
    } else if lower == "database"
        || lower == "db"
        || lower.starts_with("db-")
        || lower.contains("database")
        || lower.contains("sql")
    {
        Some(STUDIO_DATABASE_PNG)
    } else if lower == "design" || lower == "svg" || lower == "vector" {
        Some(STUDIO_DESIGN_PNG)
    } else if lower == "medical" || lower == "dicom" || lower == "dcm" {
        Some(STUDIO_MEDICAL_PNG)
    } else if lower == "nes" || lower == "fc" || lower == "famicom" || lower == "retro" {
        Some(STUDIO_NES_PNG)
    } else if lower == "studio3d" || lower == "3d" || lower == "blender" || lower == "glb" || lower == "obj" {
        Some(STUDIO_3D_PNG)
    } else if lower == "soulsmod" || lower == "elden" || lower == "souls" || lower == "modstudio" {
        Some(STUDIO_SOULSMOD_PNG)
    } else {
        None
    }
}

const STUDIO_DESIGN_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48">
  <rect x="4" y="4" width="40" height="40" rx="12" fill="#0F766E"/>
  <path d="M12 33 C14 21, 24 14, 35 13" fill="none" stroke="#99F6E4" stroke-width="2.6" stroke-linecap="round"/>
  <circle cx="12" cy="33" r="3" fill="#FDE68A" stroke="#0F766E" stroke-width="1.2"/>
  <circle cx="35" cy="13" r="3" fill="#FDE68A" stroke="#0F766E" stroke-width="1.2"/>
  <path d="M22 25 L34 15 L36 17 L26 29 L20 31 Z" fill="#FFFFFF"/>
  <circle cx="26.5" cy="24.5" r="1.7" fill="#0F766E"/>
  <circle cx="16" cy="16" r="2.6" fill="#F97316"/>
  <circle cx="32" cy="32" r="3.1" fill="#38BDF8"/>
</svg>"##;

const STUDIO_MEDICAL_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48">
  <rect x="4" y="4" width="40" height="40" rx="12" fill="#0E7490"/>
  <circle cx="24" cy="24" r="14" fill="none" stroke="#67E8F9" stroke-width="1.8" stroke-dasharray="4 3"/>
  <rect x="20.5" y="13" width="7" height="22" rx="2" fill="#FFFFFF"/>
  <rect x="13" y="20.5" width="22" height="7" rx="2" fill="#FFFFFF"/>
  <circle cx="24" cy="24" r="2.2" fill="#0E7490"/>
</svg>"##;

const STUDIO_3D_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48">
  <rect x="4" y="4" width="40" height="40" rx="12" fill="#1E293B"/>
  <polygon points="24,10 37,17.5 24,25 11,17.5" fill="#F59E0B"/>
  <polygon points="11,17.5 24,25 24,38.5 11,31" fill="#0EA5E9"/>
  <polygon points="37,17.5 24,25 24,38.5 37,31" fill="#0284C7"/>
  <polyline points="24,10 24,25 37,17.5" fill="none" stroke="#FFFFFF" stroke-opacity="0.65" stroke-width="1.4" stroke-linejoin="round"/>
  <circle cx="24" cy="25" r="2.2" fill="#FFFFFF"/>
</svg>"##;

/// Renders the HD flat-clay transparent PNG icon for an Office Studio slot
/// (`ppt`, `word`, `markdown`, `excel`, `pdf`, `db`/`database`, `design`), with Material SVG fallback for custom slots.
pub fn material_studio_icon<'a, M: 'a>(slot_id: &str, size: f32) -> Element<'a, M> {
    if let Some(png_bytes) = studio_png_bytes(slot_id) {
        let handle = cached_dock_png_handle(png_bytes, size);
        return iced::widget::image(handle)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .filter_method(iced::widget::image::FilterMethod::Linear)
            .into();
    }
    let lower = slot_id.trim().to_ascii_lowercase();
    if lower == "design" || lower == "svg" || lower == "vector" {
        return material_icon_widget(STUDIO_DESIGN_SVG, size);
    }
    if lower == "medical" || lower == "dicom" || lower == "dcm" {
        return material_icon_widget(STUDIO_MEDICAL_SVG, size);
    }
    if lower == "studio3d" || lower == "3d" || lower == "blender" || lower == "glb" || lower == "obj" {
        return material_icon_widget(STUDIO_3D_SVG, size);
    }
    material_icon_widget(MAT_DOCUMENT, size)
}

/// Renders the classic Material Icon Theme folder icon (closed or open).
pub fn material_folder_icon<'a, M: 'a>(open: bool, size: f32) -> Element<'a, M> {
    let bytes = if open { MAT_FOLDER_OPEN } else { MAT_FOLDER };
    material_icon_widget(bytes, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_up_raster_contains_head_and_shaft() {
        let svg = ui_icon_svg(UiIcon::ArrowUp, Color::WHITE);
        let pixels = rasterize_material_svg_straight_rgba(svg.as_bytes(), 30)
            .expect("arrow SVG should rasterize");
        let px = |x: usize, y: usize| {
            let i = (y * 30 + x) * 4;
            (pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3])
        };
        // Shaft pixels must be visible AND preserve pure straight white RGB (255,255,255)
        // even on semi-transparent anti-aliased edges (no double-premultiply graying).
        let (sr, sg, sb, sa) = px(15, 19);
        assert!(sa > 100, "arrow shaft must be visible below the head (alpha={sa})");
        assert_eq!((sr, sg, sb), (255, 255, 255), "shaft RGB must remain pure white in straight RGBA");
        let (_, _, _, la) = px(8, 12);
        let (_, _, _, ra) = px(22, 12);
        assert!(la > 50, "left side of arrow head must be visible");
        assert!(ra > 50, "right side of arrow head must be visible");
        // Verify semi-transparent anti-aliased pixels also keep pure white RGB.
        let mut saw_antialiased = false;
        for chunk in pixels.chunks_exact(4) {
            if chunk[3] > 0 && chunk[3] < 255 {
                saw_antialiased = true;
                assert_eq!((chunk[0], chunk[1], chunk[2]), (255, 255, 255));
            }
        }
        assert!(saw_antialiased, "expected anti-aliased edge pixels");
    }

    #[test]
    fn material_file_icon_resolves_code_images_office_and_windows_paths() {
        assert_eq!(material_file_icon_bytes("desktop-iced/src/main.rs"), MAT_RUST);
        assert_eq!(material_file_icon_bytes("mobile_flow.qdesign"), MAT_QDESIGN);
        assert_eq!(material_file_icon_bytes(r"C:\repo\frontend\App.tsx"), MAT_REACT_TS);
        assert_eq!(material_file_icon_bytes("docs/spec.PDF"), MAT_PDF);
        assert_eq!(material_file_icon_bytes("report.docx"), MAT_WORD);
        assert_eq!(material_file_icon_bytes("metrics.xlsx"), MAT_TABLE);
        assert_eq!(material_file_icon_bytes("deck.pptx"), MAT_POWERPOINT);
        assert_eq!(material_file_icon_bytes("shots/preview.png"), MAT_IMAGE);
        assert_eq!(material_file_icon_bytes("Cargo.lock"), MAT_LOCK);
        assert_eq!(material_file_icon_bytes("Dockerfile"), MAT_DOCKER);
        assert_eq!(material_file_icon_bytes(".gitignore"), MAT_GIT);

        // Straight-alpha rasterizer must preserve vivid yellow RGB on semi-transparent JS edges (no dark fringe).
        let rgba = rasterize_material_svg_straight_rgba(MAT_JAVASCRIPT, 32)
            .expect("javascript svg should rasterize");
        assert_eq!(rgba.len(), 32 * 32 * 4);
        let semi_transparent_vivid = rgba
            .chunks_exact(4)
            .filter(|px| px[3] > 20 && px[3] < 230 && px[0] > 220 && px[1] > 180)
            .count();
        assert!(
            semi_transparent_vivid > 0,
            "expected vivid un-premultiplied yellow edge pixels without dark fringe"
        );
    }

    #[test]
    fn hd_studio_png_icons_decode_with_transparent_corners_and_db_alias() {
        for (slot, expected) in [
            ("ppt", STUDIO_PPT_PNG),
            ("word", STUDIO_WORD_PNG),
            ("markdown", STUDIO_MARKDOWN_PNG),
            ("excel", STUDIO_EXCEL_PNG),
            ("pdf", STUDIO_PDF_PNG),
            ("database", STUDIO_DATABASE_PNG),
            ("db", STUDIO_DATABASE_PNG),
            ("sqlite-explorer", STUDIO_DATABASE_PNG),
        ] {
            let resolved = studio_png_bytes(slot).expect("studio slot should resolve to HD PNG");
            assert_eq!(resolved, expected, "slot {slot} mismatch");
            let rgba = decode_crisp_dock_png(resolved, 52).expect("studio png should decode");
            assert_eq!(rgba.len(), 52 * 52 * 4);
            assert_eq!(rgba[3], 0, "top-left corner should have alpha == 0 for {slot}");
            let opaque = rgba.chunks_exact(4).filter(|px| px[3] > 200).count();
            assert!(opaque > 500, "expected substantial opaque icon area for {slot}, got {opaque}");
        }
    }

    #[test]
    fn hd_dock_png_icons_decode_with_transparent_corners_and_vivid_color() {
        for bytes in [
            DOCK_HOME_PNG,
            DOCK_WORKBENCH_PNG,
            DOCK_GIT_PNG,
            DOCK_SSH_PNG,
            DOCK_OFFICE_PNG,
            DOCK_PLUGINS_PNG,
        ] {
            let rgba = decode_crisp_dock_png(bytes, 48).expect("dock png should decode");
            assert_eq!(rgba.len(), 48 * 48 * 4);
            // Top-left corner must be transparent
            assert_eq!(rgba[3], 0, "top-left corner should have alpha == 0");
            let opaque = rgba.chunks_exact(4).filter(|px| px[3] > 200).count();
            assert!(opaque > 400, "expected substantial opaque icon area, got {opaque}");
        }
    }

    #[test]
    fn hd_settings_png_icons_decode_with_transparent_corners_and_opaque_body() {
        for bytes in [
            SETTINGS_GENERAL_PNG,
            SETTINGS_MODELS_PNG,
            SETTINGS_SPECIAL_MODELS_PNG,
            DOCK_PLUGINS_PNG,
            SETTINGS_DIAGNOSTICS_PNG,
        ] {
            let rgba = decode_crisp_dock_png(bytes, 48).expect("settings png should decode");
            assert_eq!(rgba.len(), 48 * 48 * 4);
            assert_eq!(rgba[3], 0, "top-left corner should have alpha == 0");
            let opaque = rgba.chunks_exact(4).filter(|px| px[3] > 200).count();
            assert!(opaque > 350, "expected substantial opaque icon area, got {opaque}");
        }
        // General gear icon center hole must also remain transparent on dark themes.
        let general = decode_crisp_dock_png(SETTINGS_GENERAL_PNG, 48).unwrap();
        let center_idx = (24 * 48 + 24) * 4;
        assert_eq!(general[center_idx + 3], 0, "gear center hole should be transparent");
    }

    #[test]
    fn hair_veined_svg_generates_valid_mask_with_tapered_veins() {
        let bytes = build_hair_veined_svg("6 6 52 52", "#1d9e75");
        let text = String::from_utf8(bytes).expect("valid utf8 svg");
        assert!(text.contains(r#"mask="url(#hair-veins)""#));
        // 4 leaves * (1 midrib + ~9 lateral veins + ~6 forked tendrils) > 50 tapered hair paths
        assert!(text.matches("<path d=\"M").count() > 50);
    }

    #[test]
    fn app_window_icon_decodes_cleanly_to_128x128_rgba() {
        let (rgba, w, h) = decode_app_icon_rgba(128).expect("embedded icon.png should decode");
        assert_eq!((w, h), (128, 128));
        assert_eq!(rgba.len(), 128 * 128 * 4);
        // Verify non-transparent emerald pixels exist in the icon
        let opaque_greenish = rgba
            .chunks_exact(4)
            .filter(|px| px[3] > 200 && px[1] > px[0] && px[1] > 80)
            .count();
        assert!(
            opaque_greenish > 500,
            "expected emerald Q-leaf pixels, found {opaque_greenish}"
        );
        assert!(app_window_icon().is_some());
    }

    #[test]
    fn ico_frame_selector_picks_expected_sizes() {
        let big = select_ico_frame(APP_ICON_ICO, 64).expect("64px ICO frame");
        let small = select_ico_frame(APP_ICON_ICO, 32).expect("32px ICO frame");
        let hi = select_ico_frame(APP_ICON_ICO, 256).expect("256px ICO frame");
        assert!(!big.is_empty() && !small.is_empty() && !hi.is_empty());
        assert_ne!(big.as_ptr(), small.as_ptr());
        assert!(select_ico_frame(b"bad", 64).is_none());
    }
}

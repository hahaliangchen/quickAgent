use crate::inspect::{inherited, resolve};
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use fontdb::{Database, Family, Query, Source};
use image::{ImageFormat, ImageReader, Limits};
use lopdf::{
    content::{Content, Operation},
    dictionary, Dictionary, Document, Object, ObjectId, Stream,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Cursor, sync::OnceLock};

#[derive(Debug, Deserialize, Serialize)]
pub struct Annotation {
    pub page: u32,
    #[serde(flatten)]
    pub mark: Mark,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mark {
    Highlight {
        rect: [f32; 4],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    Box {
        rect: [f32; 4],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    Arrow {
        from: [f32; 2],
        to: [f32; 2],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    Pen {
        points: Vec<[f32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    Png {
        #[serde(rename = "pngBase64")]
        png_base64: String,
        matrix: [f32; 6],
    },
    Text {
        at: [f32; 2],
        text: String,
        #[serde(default = "text_size")]
        size: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
}
fn parse_hex_rgb(hex: Option<&str>, default: [f32; 3]) -> Result<[f32; 3]> {
    let Some(raw) = hex else {
        return Ok(default);
    };
    let clean = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    ensure!(
        clean.len() == 6 && clean.bytes().all(|b| b.is_ascii_hexdigit()),
        "color must be #RRGGBB"
    );
    let r = u8::from_str_radix(&clean[0..2], 16)? as f32 / 255.0;
    let g = u8::from_str_radix(&clean[2..4], 16)? as f32 / 255.0;
    let b = u8::from_str_radix(&clean[4..6], 16)? as f32 / 255.0;
    Ok([r, g, b])
}
fn text_size() -> f32 {
    16.0
}
fn valid(coords: &[f32]) -> bool {
    coords
        .iter()
        .all(|n| n.is_finite() && n.abs() <= 1_000_000.0)
}
fn command(name: &str, values: &[f32]) -> Operation {
    Operation::new(name, values.iter().copied().map(Object::from).collect())
}
fn named(name: &str, value: Vec<u8>) -> Operation {
    Operation::new(name, vec![Object::Name(value)])
}

fn resource(doc: &Document, resources: &mut Dictionary, group: &str, id: ObjectId) -> Vec<u8> {
    let mut entries = resources
        .get_deref(group.as_bytes(), doc)
        .ok()
        .and_then(|v| v.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut i = entries.len();
    let key = loop {
        let key = format!("PdfStudio{i}").into_bytes();
        if !entries.has(&key) {
            break key;
        }
        i += 1;
    };
    entries.set(key.clone(), id);
    resources.set(group, entries);
    key
}

fn embed_rgba(
    doc: &mut Document,
    width: u32,
    height: u32,
    rgb: Vec<u8>,
    alpha: Vec<u8>,
) -> Result<ObjectId> {
    let mut mask = Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>width,"Height"=>height,"ColorSpace"=>"DeviceGray","BitsPerComponent"=>8},
        alpha,
    );
    mask.compress()?;
    let mask = doc.add_object(mask);
    let mut stream = Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>width,"Height"=>height,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,"SMask"=>mask},
        rgb,
    );
    stream.compress()?;
    Ok(doc.add_object(stream))
}

fn embed_png(doc: &mut Document, encoded: &str) -> Result<ObjectId> {
    ensure!(
        encoded.len() <= 16 * 1024 * 1024,
        "PNG appearance too large"
    );
    let bytes = STANDARD.decode(encoded)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let rgba = reader.decode()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    let mut alpha = Vec::with_capacity(width as usize * height as usize);
    for pixel in rgba.pixels() {
        rgb.extend_from_slice(&pixel.0[..3]);
        alpha.push(pixel.0[3]);
    }
    embed_rgba(doc, width, height, rgb, alpha)
}

fn load_unicode_font() -> Result<&'static FontVec> {
    static FONT: OnceLock<Option<FontVec>> = OnceLock::new();
    let font = FONT.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        let preferred = [
            "Noto Sans CJK SC",
            "Noto Serif CJK SC",
            "WenQuanYi Micro Hei",
            "WenQuanYi Zen Hei",
            "Source Han Sans SC",
            "Source Han Sans CN",
            "Microsoft YaHei",
            "SimHei",
            "SimSun",
            "PingFang SC",
            "Droid Sans Fallback",
            "AR PL UMing CN",
            "DejaVu Sans",
        ];
        let mut candidates = Vec::new();
        for name in preferred {
            let q = Query {
                families: &[Family::Name(name)],
                ..Default::default()
            };
            if let Some(id) = db.query(&q) {
                candidates.push(id);
            }
        }
        for face in db.faces() {
            if !candidates.contains(&face.id) {
                candidates.push(face.id);
            }
        }
        let mut fallback_any = None;
        for id in candidates {
            let face = match db.face(id) {
                Some(f) => f,
                None => continue,
            };
            let bytes = match &face.source {
                Source::File(path) | Source::SharedFile(path, _) => match std::fs::read(path) {
                    Ok(b) => b,
                    Err(_) => continue,
                },
                Source::Binary(b) => b.as_ref().as_ref().to_vec(),
            };
            let parsed = match FontVec::try_from_vec_and_index(bytes, face.index) {
                Ok(f) => f,
                Err(_) => continue,
            };
            if parsed.glyph_id('中').0 != 0 {
                return Some(parsed);
            }
            if fallback_any.is_none() {
                fallback_any = Some(parsed);
            }
        }
        fallback_any
    });
    match font {
        Some(f) => Ok(f),
        None => bail!("no system Unicode/CJK font found for non-ASCII PDF text stamp"),
    }
}

/// Rasterize Unicode/CJK text at 3x supersampling into an RGBA XObject with transparent background.
/// Returns (ObjectId, width_pt, height_pt, descent_pt).
fn rasterize_unicode_text(
    doc: &mut Document,
    text: &str,
    size_pt: f32,
) -> Result<(ObjectId, f32, f32, f32)> {
    let font = load_unicode_font()?;
    let supersample = 3.0f32;
    let px_size = (size_pt * supersample).clamp(12.0, 288.0);
    let scale = PxScale::from(px_size);
    let scaled = font.as_scaled(scale);
    let ascent = scaled.ascent();
    let descent = -scaled.descent();
    let line_height = (ascent + descent + scaled.line_gap()).max(px_size * 1.15);
    let pad = (px_size * 0.15).ceil();

    let lines: Vec<&str> = text.split('\n').collect();
    let mut line_widths = Vec::with_capacity(lines.len());
    let mut max_w = 0.0f32;
    for line in &lines {
        let mut pen_x = 0.0f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in line.chars() {
            let ch = if ch == '\t' { ' ' } else { ch };
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                pen_x += scaled.kern(p, gid);
            }
            pen_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
        line_widths.push(pen_x);
        if pen_x > max_w {
            max_w = pen_x;
        }
    }

    let raw_w = (max_w + pad * 2.0).ceil().max(1.0);
    let raw_h = (line_height * lines.len() as f32 + pad * 2.0)
        .ceil()
        .max(1.0);
    let downscale = if raw_w > 4096.0 || raw_h > 4096.0 {
        (4096.0 / raw_w).min(4096.0 / raw_h)
    } else {
        1.0
    };
    let eff_scale = PxScale::from((px_size * downscale).max(8.0));
    let eff_scaled = font.as_scaled(eff_scale);
    let eff_ascent = eff_scaled.ascent();
    let eff_descent = -eff_scaled.descent();
    let eff_line_h = (eff_ascent + eff_descent + eff_scaled.line_gap()).max(eff_scale.y * 1.15);
    let eff_pad = (eff_scale.y * 0.15).ceil();
    let width = ((raw_w * downscale).ceil() as u32).clamp(1, 4096);
    let height = ((raw_h * downscale).ceil() as u32).clamp(1, 4096);
    let px_count = width as usize * height as usize;
    let mut alpha = vec![0u8; px_count];

    for (li, line) in lines.iter().enumerate() {
        let mut pen_x = eff_pad;
        let baseline_y = eff_pad + eff_ascent + li as f32 * eff_line_h;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in line.chars() {
            let ch = if ch == '\t' { ' ' } else { ch };
            let gid = eff_scaled.glyph_id(ch);
            if let Some(p) = prev {
                pen_x += eff_scaled.kern(p, gid);
            }
            let glyph = gid.with_scale_and_position(eff_scale, ab_glyph::point(pen_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let x = bounds.min.x.floor() as i32 + gx as i32;
                    let y = bounds.min.y.floor() as i32 + gy as i32;
                    if x >= 0 && x < width as i32 && y >= 0 && y < height as i32 {
                        let idx = y as usize * width as usize + x as usize;
                        let v = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                        if v > alpha[idx] {
                            alpha[idx] = v;
                        }
                    }
                });
            }
            pen_x += eff_scaled.h_advance(gid);
            prev = Some(gid);
        }
    }

    // Match the dark teal color of ASCII stamps: rg [0.06, 0.31, 0.26] -> RGB(15, 79, 66)
    let mut rgb = Vec::with_capacity(px_count * 3);
    for _ in 0..px_count {
        rgb.push(15u8);
        rgb.push(79u8);
        rgb.push(66u8);
    }
    let img_id = embed_rgba(doc, width, height, rgb, alpha)?;
    let pt_per_px = size_pt / eff_scale.y;
    let w_pt = width as f32 * pt_per_px;
    let h_pt = height as f32 * pt_per_px;
    let descent_pt = (eff_pad + eff_descent) * pt_per_px;
    Ok((img_id, w_pt, h_pt, descent_pt))
}

pub fn add(doc: &mut Document, annotations: &[Annotation]) -> Result<()> {
    ensure!(annotations.len() <= 1000, "too many annotations");
    let pages = doc.get_pages();
    let mut grouped = BTreeMap::<ObjectId, Vec<&Mark>>::new();
    for a in annotations {
        grouped
            .entry(*pages.get(&a.page).context("invalid annotation page")?)
            .or_default()
            .push(&a.mark);
    }
    if !grouped.is_empty() && doc.version.as_str() < "1.4" {
        doc.version = "1.4".into();
    }
    for (id, marks) in grouped {
        let mut resources = inherited(doc, id, b"Resources")
            .and_then(|v| resolve(doc, &v)?.as_dict().ok().cloned())
            .unwrap_or_default();
        let mut ops = vec![command("Q", &[])];
        let (mut gs, mut font) = (None, None);
        for mark in marks {
            ops.push(command("q", &[]));
            ops.extend([
                command("RG", &[0.06, 0.42, 0.33]),
                command("w", &[2.4]),
                command("J", &[1.0]),
                command("j", &[1.0]),
            ]);
            match mark {
                Mark::Highlight { rect, color } | Mark::Box { rect, color } => {
                    ensure!(
                        valid(rect) && rect[2] > 0.0 && rect[3] > 0.0,
                        "invalid annotation rectangle"
                    );
                    if matches!(mark, Mark::Highlight { .. }) {
                        let rgb = parse_hex_rgb(color.as_deref(), [1.0, 0.79, 0.15])?;
                        let key = gs.get_or_insert_with(|| {
                            let g = doc.add_object(
                                dictionary! {"Type"=>"ExtGState","ca"=>0.36f32,"BM"=>"Multiply"},
                            );
                            resource(doc, &mut resources, "ExtGState", g)
                        });
                        ops.push(named("gs", key.clone()));
                        ops.push(command("rg", &rgb));
                    } else if color.is_some() {
                        let rgb = parse_hex_rgb(color.as_deref(), [0.06, 0.42, 0.33])?;
                        ops.push(command("RG", &rgb));
                    }
                    ops.push(command("re", rect));
                    ops.push(command(
                        if matches!(mark, Mark::Highlight { .. }) {
                            "f"
                        } else {
                            "S"
                        },
                        &[],
                    ));
                }
                Mark::Arrow { from, to, color } => {
                    ensure!(valid(from) && valid(to), "invalid arrow coordinates");
                    if color.is_some() {
                        let rgb = parse_hex_rgb(color.as_deref(), [0.06, 0.42, 0.33])?;
                        ops.push(command("RG", &rgb));
                    }
                    let d = (to[1] - from[1]).atan2(to[0] - from[0]);
                    ops.extend([command("m", from), command("l", to)]);
                    for angle in [d - 0.5, d + 0.5] {
                        ops.push(command("m", to));
                        ops.push(command(
                            "l",
                            &[to[0] - 11.0 * angle.cos(), to[1] - 11.0 * angle.sin()],
                        ));
                    }
                    ops.push(command("S", &[]));
                }
                Mark::Pen { points, color } => {
                    ensure!(
                        (2..=20_000).contains(&points.len()) && points.iter().all(|p| valid(p)),
                        "invalid pen path"
                    );
                    if color.is_some() {
                        let rgb = parse_hex_rgb(color.as_deref(), [0.06, 0.42, 0.33])?;
                        ops.push(command("RG", &rgb));
                    }
                    for (i, p) in points.iter().enumerate() {
                        ops.push(command(if i == 0 { "m" } else { "l" }, p));
                    }
                    ops.push(command("S", &[]));
                }
                Mark::Png { png_base64, matrix } => {
                    ensure!(
                        valid(matrix)
                            && (matrix[0] * matrix[3] - matrix[1] * matrix[2]).abs() > 0.00001,
                        "invalid PNG matrix"
                    );
                    let image = embed_png(doc, png_base64)?;
                    let key = resource(doc, &mut resources, "XObject", image);
                    ops.push(command("cm", matrix));
                    ops.push(named("Do", key));
                }
                Mark::Text {
                    at,
                    text,
                    size,
                    color,
                } => {
                    ensure!(
                        valid(at)
                            && (4.0..=144.0).contains(size)
                            && !text.is_empty()
                            && text.len() <= 2048
                            && !text
                                .chars()
                                .any(|c| c.is_control() && c != '\n' && c != '\t'),
                        "invalid text stamp"
                    );
                    let rgb = parse_hex_rgb(color.as_deref(), [0.06, 0.31, 0.26])?;
                    if text.bytes().all(|c| (32..=126).contains(&c)) {
                        let key = font.get_or_insert_with(|| {
                            let font = doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
                            resource(doc, &mut resources, "Font", font)
                        });
                        ops.extend([
                            command("rg", &rgb),
                            command("BT", &[]),
                            Operation::new("Tf", vec![Object::Name(key.clone()), (*size).into()]),
                            command("Td", at),
                            Operation::new("Tj", vec![Object::string_literal(text.as_str())]),
                            command("ET", &[]),
                        ]);
                    } else {
                        let (img_id, w_pt, h_pt, descent_pt) =
                            rasterize_unicode_text(doc, text, *size)?;
                        let key = resource(doc, &mut resources, "XObject", img_id);
                        let matrix = [w_pt, 0.0, 0.0, h_pt, at[0], at[1] - descent_pt];
                        ops.push(command("cm", &matrix));
                        ops.push(named("Do", key));
                    }
                }
            }
            ops.push(command("Q", &[]));
        }
        // Save the graphics state around the original streams without modifying their bytes.
        let existing = doc
            .get_dictionary(id)?
            .get(b"Contents")
            .ok()
            .map(|v| match resolve(doc, v) {
                Some(Object::Array(items)) => items.clone(),
                _ => vec![v.clone()],
            })
            .unwrap_or_default();
        let prefix = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
        let suffix = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: ops }.encode()?,
        ));
        let mut contents = vec![Object::Reference(prefix)];
        contents.extend(existing);
        contents.push(Object::Reference(suffix));
        let page = doc.get_dictionary_mut(id)?;
        page.set("Contents", contents);
        page.set("Resources", resources);
    }
    Ok(())
}

/// Stamp a diagonal translucent ASCII text watermark onto selected (or all) pages.
pub fn add_watermark(
    doc: &mut Document,
    text: &str,
    pages_filter: Option<&[u32]>,
    opacity: f32,
    angle_deg: f32,
    size: f32,
    color: Option<&str>,
) -> Result<usize> {
    let trimmed = text.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.len() <= 128
            && trimmed.bytes().all(|c| (32..=126).contains(&c)),
        "watermark text must be 1..=128 printable ASCII characters"
    );
    let alpha = opacity.clamp(0.05, 0.85);
    let font_size = size.clamp(12.0, 120.0);
    let rgb = parse_hex_rgb(color, [0.45, 0.48, 0.52])?;
    let info = crate::inspect::inspect(doc);
    let pages = doc.get_pages();
    if doc.version.as_str() < "1.4" {
        doc.version = "1.4".into();
    }
    let rad = angle_deg.to_radians();
    let (cos_a, sin_a) = (rad.cos(), rad.sin());
    let mut stamped = 0usize;
    for pg in &info.pages {
        if pages_filter.is_some_and(|filter| !filter.contains(&pg.page)) {
            continue;
        }
        let Some(&id) = pages.get(&pg.page) else {
            continue;
        };
        let mut resources = inherited(doc, id, b"Resources")
            .and_then(|v| resolve(doc, &v)?.as_dict().ok().cloned())
            .unwrap_or_default();
        let g = doc.add_object(dictionary! {"Type"=>"ExtGState","ca"=>alpha,"CA"=>alpha});
        let gs_key = resource(doc, &mut resources, "ExtGState", g);
        let f_obj = doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold","Encoding"=>"WinAnsiEncoding"});
        let f_key = resource(doc, &mut resources, "Font", f_obj);

        let est_w = trimmed.len() as f32 * font_size * 0.56;
        let cx = pg.width * 0.5;
        let cy = pg.height * 0.5;
        let tx = cx - (est_w * 0.5) * cos_a + (font_size * 0.35) * sin_a;
        let ty = cy - (est_w * 0.5) * sin_a - (font_size * 0.35) * cos_a;

        let ops = vec![
            command("Q", &[]),
            command("q", &[]),
            named("gs", gs_key),
            command("rg", &rgb),
            command("BT", &[]),
            Operation::new("Tf", vec![Object::Name(f_key), font_size.into()]),
            command("Tm", &[cos_a, sin_a, -sin_a, cos_a, tx, ty]),
            Operation::new("Tj", vec![Object::string_literal(trimmed)]),
            command("ET", &[]),
            command("Q", &[]),
        ];
        let existing = doc
            .get_dictionary(id)?
            .get(b"Contents")
            .ok()
            .map(|v| match resolve(doc, v) {
                Some(Object::Array(items)) => items.clone(),
                _ => vec![v.clone()],
            })
            .unwrap_or_default();
        let prefix = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
        let suffix = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: ops }.encode()?,
        ));
        let mut contents = vec![Object::Reference(prefix)];
        contents.extend(existing);
        contents.push(Object::Reference(suffix));
        let page = doc.get_dictionary_mut(id)?;
        page.set("Contents", contents);
        page.set("Resources", resources);
        stamped += 1;
    }
    Ok(stamped)
}

/// Stamp page numbers (`1 / N`) onto every page in the PDF.
pub fn add_page_numbers(
    doc: &mut Document,
    position: &str,
    prefix: &str,
    start_num: u32,
    size: f32,
) -> Result<usize> {
    ensure!(
        prefix.len() <= 32 && prefix.bytes().all(|c| (32..=126).contains(&c)),
        "page number prefix must be printable ASCII"
    );
    let info = crate::inspect::inspect(doc);
    let total = info.page_count;
    let font_size = size.clamp(7.0, 28.0);
    let mut annots = Vec::with_capacity(info.pages.len());
    for (idx, pg) in info.pages.iter().enumerate() {
        let num = start_num.saturating_add(idx as u32);
        let label = if prefix.is_empty() {
            format!("{num} / {total}")
        } else {
            format!("{prefix}{num} / {total}")
        };
        let est_w = label.len() as f32 * font_size * 0.54;
        let (x, y) = match position {
            "bottom_right" => ((pg.width - est_w - 36.0).max(24.0), 24.0),
            "top_right" => ((pg.width - est_w - 36.0).max(24.0), (pg.height - 32.0).max(24.0)),
            _ => (((pg.width - est_w) * 0.5).max(24.0), 24.0),
        };
        annots.push(Annotation {
            page: pg.page,
            mark: Mark::Text {
                at: [x, y],
                text: label,
                size: font_size,
                color: Some("#4B5563".into()),
            },
        });
    }
    let count = annots.len();
    add(doc, &annots)?;
    Ok(count)
}

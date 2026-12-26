//! Pure-Rust Elden Ring `regulation.bin` AES-256-CBC crypto, FromSoftware `PARAM` binary
//! table parser/writer, `Paramdex` XML layout decoder, CSV interop, and 3-way Param merger.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

use aes::{
    Aes256,
    cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit},
};
use anyhow::{Context, Result, anyhow, bail};
use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    bnd4::Bnd4Archive,
    dcx::{DcxCodec, ExternalToolchain, compress_dcx, decompress_dcx},
};

/// Standard publicly documented Elden Ring `regulation.bin` AES-256-CBC key.
const ER_REGULATION_KEY: [u8; 32] = [
    0x99, 0xBF, 0xFC, 0x36, 0x6A, 0x6B, 0xC8, 0xC6,
    0xF5, 0x82, 0x7D, 0x09, 0x36, 0x02, 0xD6, 0x76,
    0xC4, 0x28, 0x92, 0xA0, 0x1C, 0x20, 0x7F, 0xB0,
    0x24, 0xD3, 0xAF, 0x4E, 0x49, 0x3F, 0xEF, 0x99,
];

/// Decrypt Elden Ring `regulation.bin` (16-byte IV prefix + AES-256-CBC ciphertext).
pub fn decrypt_regulation_bytes(raw: &[u8]) -> Result<Vec<u8>> {
    // Allow already-decrypted DCX/BND4 files seamlessly
    if raw.starts_with(b"DCX\0") || raw.starts_with(b"BND4") {
        return Ok(raw.to_vec());
    }
    if raw.len() < 32 || (raw.len() - 16) % 16 != 0 {
        bail!(
            "Invalid regulation.bin length {} (expected 16-byte IV + 16-byte blocks)",
            raw.len()
        );
    }
    let cipher = Aes256::new_from_slice(&ER_REGULATION_KEY)?;
    let mut prev = [0u8; 16];
    prev.copy_from_slice(&raw[..16]);
    let ct = &raw[16..];
    let mut pt = Vec::with_capacity(ct.len());
    for chunk in ct.chunks_exact(16) {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        cipher.decrypt_block((&mut block).into());
        for i in 0..16 {
            block[i] ^= prev[i];
        }
        prev.copy_from_slice(chunk);
        pt.extend_from_slice(&block);
    }
    // Trim trailing zero-padding if DCX header tells us exact payload end, or keep valid DCX prefix.
    if !pt.starts_with(b"DCX\0") && !pt.starts_with(b"BND4") {
        bail!("regulation.bin AES decrypt succeeded structurally, but header is neither DCX nor BND4");
    }
    Ok(pt)
}

/// Encrypt a DCX/BND4 buffer back into an Elden Ring `regulation.bin` (16-byte IV + AES-256-CBC).
pub fn encrypt_regulation_bytes(plain: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes256::new_from_slice(&ER_REGULATION_KEY)?;
    // Deterministic non-zero IV derived from content length + fixed salt (reproducible builds)
    let mut iv = [0x45u8; 16];
    let lb = (plain.len() as u64).to_le_bytes();
    iv[..8].copy_from_slice(&lb);

    let pad_len = (16 - (plain.len() % 16)) % 16;
    let mut padded = Vec::with_capacity(plain.len() + pad_len);
    padded.extend_from_slice(plain);
    padded.resize(plain.len() + pad_len, 0);

    let mut out = Vec::with_capacity(16 + padded.len());
    out.extend_from_slice(&iv);
    let mut prev = iv;
    for chunk in padded.chunks_exact(16) {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = chunk[i] ^ prev[i];
        }
        cipher.encrypt_block((&mut block).into());
        out.extend_from_slice(&block);
        prev = block;
    }
    Ok(out)
}

// =========================================================================
// FromSoftware PARAM binary table parser & writer (ER format2D/2E modern v5/v6)
// =========================================================================

#[derive(Clone, Debug)]
pub struct ParamTable {
    pub param_name: String,
    pub param_type: String,
    pub format2d: u8,
    pub format2e: u8,
    pub paramdef_data_version: u16,
    pub paramdef_format_version: u8,
    pub row_size: usize,
    pub rows: BTreeMap<i64, ParamRow>,
    pub raw_header_tail: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamRow {
    pub id: i64,
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParamTableSummary {
    pub param_name: String,
    pub param_type: String,
    pub row_count: usize,
    pub row_size: usize,
    pub min_id: Option<i64>,
    pub max_id: Option<i64>,
}

fn read_le_u16(b: &[u8], off: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(off..off + 2).ok_or_else(|| anyhow!("PARAM truncated @ {off}"))?.try_into()?))
}
fn read_le_u32(b: &[u8], off: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(off..off + 4).ok_or_else(|| anyhow!("PARAM truncated @ {off}"))?.try_into()?))
}
fn read_le_i64(b: &[u8], off: usize) -> Result<i64> {
    Ok(i64::from_le_bytes(b.get(off..off + 8).ok_or_else(|| anyhow!("PARAM truncated @ {off}"))?.try_into()?))
}

fn read_cstr(b: &[u8], off: usize) -> String {
    if off >= b.len() {
        return String::new();
    }
    let end = b[off..].iter().position(|&c| c == 0).map(|i| off + i).unwrap_or(b.len());
    String::from_utf8_lossy(&b[off..end]).into_owned()
}

fn read_utf16le_z(b: &[u8], off: usize) -> String {
    if off >= b.len() {
        return String::new();
    }
    let mut units = Vec::new();
    let mut pos = off;
    while pos + 1 < b.len() {
        let u = u16::from_le_bytes([b[pos], b[pos + 1]]);
        if u == 0 {
            break;
        }
        units.push(u);
        pos += 2;
    }
    String::from_utf16_lossy(&units)
}

impl ParamTable {
    pub fn parse(param_name: String, b: &[u8]) -> Result<Self> {
        if b.len() < 0x40 {
            bail!("PARAM '{param_name}' too short ({} bytes)", b.len());
        }
        let row_count = read_le_u16(b, 0x0A)? as usize;
        let format2d = b[0x2D];
        let format2e = b[0x2E];
        let paramdef_format_version = b[0x2F];
        let paramdef_data_version = read_le_u16(b, 0x08)?;
        let unicode_strings = (format2e & 0x01) != 0;
        let long_offset = (format2d & 0x04) != 0;
        let long_param_type = (format2d & 0x80) != 0;

        let param_type = if long_param_type {
            let off = read_le_i64(b, 0x10)? as usize;
            read_cstr(b, off)
        } else {
            String::from_utf8_lossy(&b[0x0C..0x2C])
                .trim_end_matches('\0')
                .to_owned()
        };

        let header_size: usize = if (format2d & 0x04) != 0 {
            0x40
        } else if (format2d & 0x02) != 0 {
            0x30
        } else {
            0x30
        };
        let row_header_size: usize = if long_offset { 24 } else { 12 };
        let data_offset = if (format2d & 0x04) != 0 {
            read_le_i64(b, 0x30)? as usize
        } else if (format2d & 0x02) != 0 {
            read_le_u32(b, 0x30).unwrap_or(0) as usize
        } else {
            read_le_u16(b, 0x04)? as usize
        };

        let mut headers = Vec::with_capacity(row_count);
        for i in 0..row_count {
            let h = header_size + i * row_header_size;
            if h + row_header_size > b.len() {
                bail!("PARAM '{param_name}' row header {i} out of bounds");
            }
            let (id, d_off, n_off) = if long_offset {
                (
                    read_le_i64(b, h)?,
                    read_le_i64(b, h + 8)? as usize,
                    read_le_i64(b, h + 16)? as usize,
                )
            } else {
                (
                    read_le_u32(b, h)? as i32 as i64,
                    read_le_u32(b, h + 4)? as usize,
                    read_le_u32(b, h + 8)? as usize,
                )
            };
            headers.push((id, d_off, n_off));
        }

        // Infer fixed row_size cleanly from sorted consecutive row data offsets or string table start
        let strings_offset = read_le_u32(b, 0x00)? as usize;
        let mut unique_offsets: Vec<usize> = headers.iter().map(|&(_, d, _)| d).collect();
        unique_offsets.sort_unstable();
        unique_offsets.dedup();
        let row_size = if unique_offsets.len() >= 2 {
            unique_offsets
                .windows(2)
                .map(|w| w[1].saturating_sub(w[0]))
                .filter(|&d| d > 0)
                .min()
                .unwrap_or(0)
        } else if unique_offsets.len() == 1 {
            strings_offset.saturating_sub(unique_offsets[0]).max(
                b.len().saturating_sub(data_offset),
            )
        } else {
            0
        };

        let mut rows = BTreeMap::new();
        for (id, d_off, n_off) in headers {
            let name = if n_off > 0 && n_off < b.len() {
                if unicode_strings {
                    read_utf16le_z(b, n_off)
                } else {
                    read_cstr(b, n_off)
                }
            } else {
                String::new()
            };
            let end = d_off.saturating_add(row_size).min(b.len());
            let data = if d_off <= end && end <= b.len() {
                b[d_off..end].to_vec()
            } else {
                vec![0u8; row_size]
            };
            rows.insert(id, ParamRow { id, name, data });
        }

        Ok(Self {
            param_name,
            param_type,
            format2d,
            format2e,
            paramdef_data_version,
            paramdef_format_version,
            row_size,
            rows,
            raw_header_tail: b[..header_size.min(b.len())].to_vec(),
        })
    }

    /// Serialize this PARAM table back into valid Elden Ring modern 64-bit-offset PARAM bytes.
    pub fn write(&self) -> Vec<u8> {
        let row_count = self.rows.len();
        let header_size: usize = 0x40;
        let row_header_size: usize = 24;
        let data_offset = header_size + row_count * row_header_size;
        let strings_offset = data_offset + row_count * self.row_size;

        let mut str_blob = Vec::new();
        let long_param_type = (self.format2d & 0x80) != 0 || self.param_type.len() >= 32;
        let param_type_off = if long_param_type {
            let off = strings_offset + str_blob.len();
            str_blob.extend_from_slice(self.param_type.as_bytes());
            str_blob.push(0);
            Some(off)
        } else {
            None
        };

        let unicode_strings = (self.format2e & 0x01) != 0;
        let mut name_offsets = Vec::with_capacity(row_count);
        for row in self.rows.values() {
            if row.name.is_empty() {
                name_offsets.push(0i64);
            } else {
                // Align UTF-16 strings to 2 bytes
                if unicode_strings && str_blob.len() % 2 != 0 {
                    str_blob.push(0);
                }
                name_offsets.push((strings_offset + str_blob.len()) as i64);
                if unicode_strings {
                    for u in row.name.encode_utf16() {
                        str_blob.extend_from_slice(&u.to_le_bytes());
                    }
                    str_blob.extend_from_slice(&[0, 0]);
                } else {
                    str_blob.extend_from_slice(row.name.as_bytes());
                    str_blob.push(0);
                }
            }
        }

        let mut out = vec![0u8; header_size];
        let copy_n = self.raw_header_tail.len().min(header_size);
        out[..copy_n].copy_from_slice(&self.raw_header_tail[..copy_n]);
        out[0x00..0x04].copy_from_slice(&(strings_offset as u32).to_le_bytes());
        out[0x04..0x06].copy_from_slice(&0u16.to_le_bytes());
        out[0x08..0x0A].copy_from_slice(&self.paramdef_data_version.to_le_bytes());
        out[0x0A..0x0C].copy_from_slice(&(row_count as u16).to_le_bytes());
        if let Some(pt_off) = param_type_off {
            out[0x0C..0x10].copy_from_slice(&[0; 4]);
            out[0x10..0x18].copy_from_slice(&(pt_off as i64).to_le_bytes());
            out[0x2D] = self.format2d | 0x80 | 0x06;
        } else {
            let mut tb = [0u8; 32];
            let pb = self.param_type.as_bytes();
            let n = pb.len().min(32);
            tb[..n].copy_from_slice(&pb[..n]);
            out[0x0C..0x2C].copy_from_slice(&tb);
            out[0x2D] = (self.format2d & !0x80) | 0x06;
        }
        out[0x2E] = self.format2e;
        out[0x2F] = self.paramdef_format_version;
        out[0x30..0x38].copy_from_slice(&(data_offset as i64).to_le_bytes());

        // Row headers
        for (idx, row) in self.rows.values().enumerate() {
            let d_off = (data_offset + idx * self.row_size) as i64;
            out.extend_from_slice(&row.id.to_le_bytes());
            out.extend_from_slice(&d_off.to_le_bytes());
            out.extend_from_slice(&name_offsets[idx].to_le_bytes());
        }
        // Row data
        for row in self.rows.values() {
            if row.data.len() == self.row_size {
                out.extend_from_slice(&row.data);
            } else {
                let mut padded = vec![0u8; self.row_size];
                let n = row.data.len().min(self.row_size);
                padded[..n].copy_from_slice(&row.data[..n]);
                out.extend_from_slice(&padded);
            }
        }
        out.extend_from_slice(&str_blob);
        out
    }

    pub fn summary(&self) -> ParamTableSummary {
        ParamTableSummary {
            param_name: self.param_name.clone(),
            param_type: self.param_type.clone(),
            row_count: self.rows.len(),
            row_size: self.row_size,
            min_id: self.rows.keys().next().copied(),
            max_id: self.rows.keys().next_back().copied(),
        }
    }
}

// =========================================================================
// Paramdex XML Field Definitions (reads Paramdex.zip or Defs directory)
// =========================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParamFieldDef {
    pub name: String,
    pub field_type: String,
    pub byte_offset: usize,
    pub bit_offset: Option<u8>,
    pub bit_width: Option<u8>,
    pub array_len: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct ParamDefLayout {
    pub param_type: String,
    pub fields: Vec<ParamFieldDef>,
}

fn scalar_size(ty: &str) -> usize {
    match ty {
        "u8" | "s8" | "dummy8" | "fixstr" => 1,
        "u16" | "s16" | "fixstrW" => 2,
        "u32" | "s32" | "f32" | "b32" => 4,
        "f64" | "u64" | "s64" => 8,
        _ => 1,
    }
}

pub fn load_paramdef(paramdex_path: &str, param_type: &str) -> Option<ParamDefLayout> {
    let p = Path::new(paramdex_path);
    let xml = if p.is_file() && paramdex_path.to_ascii_lowercase().ends_with(".zip") {
        read_paramdef_from_zip(p, param_type)?
    } else if p.is_dir() {
        read_paramdef_from_dir(p, param_type)?
    } else {
        return None;
    };
    parse_paramdef_xml(&xml).ok()
}

fn normalize_param_key(s: &str) -> String {
    let mut k = s.to_ascii_lowercase().replace('_', "");
    if let Some(stripped) = k.strip_suffix("st") {
        k = stripped.to_owned();
    }
    if let Some(stripped) = k.strip_suffix("param") {
        k = stripped.to_owned();
    }
    k
}

fn read_paramdef_from_zip(zip_path: &Path, param_type: &str) -> Option<String> {
    let f = std::fs::File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(f).ok()?;
    let norm_target = normalize_param_key(param_type);
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).ok()?;
        let name = entry.name().replace('\\', "/");
        let lower = name.to_ascii_lowercase();
        if !lower.contains("/er/defs/") && !lower.starts_with("er/defs/") {
            continue;
        }
        if !lower.ends_with(".xml") {
            continue;
        }
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if normalize_param_key(stem) == norm_target {
            let mut s = String::new();
            entry.read_to_string(&mut s).ok()?;
            return Some(s);
        }
    }
    None
}

fn read_paramdef_from_dir(dir: &Path, param_type: &str) -> Option<String> {
    let norm_target = normalize_param_key(param_type);
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("xml")) != Some(true) {
            continue;
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if normalize_param_key(stem) == norm_target {
            return std::fs::read_to_string(p).ok();
        }
    }
    None
}

pub fn parse_paramdef_xml(xml: &str) -> Result<ParamDefLayout> {
    let mut reader = Reader::from_str(xml);
    let mut param_type = String::new();
    let mut fields = Vec::new();
    let mut in_param_type = false;

    let mut byte_off = 0usize;
    let mut bit_cursor: Option<(String, usize, u8)> = None; // (type, start_byte, bits_used)

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref() == b"ParamType" => {
                in_param_type = true;
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"ParamType" => {
                in_param_type = false;
            }
            Ok(Event::Text(t)) if in_param_type => {
                param_type = t.decode()?.trim().to_owned();
            }
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.name().as_ref() == b"Field" => {
                let mut def_attr = String::new();
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"Def" {
                        def_attr = String::from_utf8_lossy(&attr.value).into_owned();
                    }
                }
                if def_attr.is_empty() {
                    continue;
                }
                let mut parts = def_attr.split_whitespace();
                let ty = parts.next().unwrap_or("u8").to_owned();
                let rest = parts.next().unwrap_or("field");
                // Strip default value `= 0`
                let core = rest.split('=').next().unwrap_or(rest).trim();
                let sz = scalar_size(&ty);

                if let Some((name, bits_s)) = core.split_once(':') {
                    let bits: u8 = bits_s.parse().unwrap_or(1);
                    let max_bits = (sz * 8) as u8;
                    let (start_byte, used) = match &bit_cursor {
                        Some((bt, sb, u)) if bt == &ty && u + bits <= max_bits => (*sb, *u),
                        _ => {
                            let sb = byte_off;
                            byte_off += sz;
                            (sb, 0)
                        }
                    };
                    fields.push(ParamFieldDef {
                        name: name.to_owned(),
                        field_type: ty.clone(),
                        byte_offset: start_byte,
                        bit_offset: Some(used),
                        bit_width: Some(bits),
                        array_len: None,
                    });
                    bit_cursor = Some((ty, start_byte, used + bits));
                } else {
                    bit_cursor = None;
                    if let Some((name, arr_rest)) = core.split_once('[') {
                        let count: usize = arr_rest.trim_end_matches(']').parse().unwrap_or(1);
                        fields.push(ParamFieldDef {
                            name: name.to_owned(),
                            field_type: ty,
                            byte_offset: byte_off,
                            bit_offset: None,
                            bit_width: None,
                            array_len: Some(count),
                        });
                        byte_off += sz * count;
                    } else {
                        fields.push(ParamFieldDef {
                            name: core.to_owned(),
                            field_type: ty,
                            byte_offset: byte_off,
                            bit_offset: None,
                            bit_width: None,
                            array_len: None,
                        });
                        byte_off += sz;
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => bail!("Paramdex XML parse error: {e}"),
            _ => {}
        }
    }

    Ok(ParamDefLayout { param_type, fields })
}

impl ParamDefLayout {
    pub fn decode_row(&self, row: &ParamRow, max_fields: usize) -> Map<String, Value> {
        let mut out = Map::new();
        for f in &self.fields {
            if f.field_type == "dummy8" || out.len() >= max_fields {
                continue;
            }
            if let Some(val) = decode_field(&row.data, f) {
                out.insert(f.name.clone(), val);
            }
        }
        out
    }

    pub fn diff_rows(&self, a: &ParamRow, b: &ParamRow) -> Vec<FieldDiff> {
        let mut diffs = Vec::new();
        for f in &self.fields {
            if f.field_type == "dummy8" {
                continue;
            }
            let va = decode_field(&a.data, f);
            let vb = decode_field(&b.data, f);
            if va != vb {
                diffs.push(FieldDiff {
                    field: f.name.clone(),
                    val_a: va.unwrap_or(Value::Null),
                    val_b: vb.unwrap_or(Value::Null),
                });
            }
        }
        diffs
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FieldDiff {
    pub field: String,
    pub val_a: Value,
    pub val_b: Value,
}

fn decode_field(data: &[u8], f: &ParamFieldDef) -> Option<Value> {
    if f.array_len.is_some() {
        return None;
    }
    let o = f.byte_offset;
    if let (Some(bo), Some(bw)) = (f.bit_offset, f.bit_width) {
        let raw_u32 = match f.field_type.as_str() {
            "u8" | "s8" => *data.get(o)? as u32,
            "u16" | "s16" => u16::from_le_bytes(data.get(o..o + 2)?.try_into().ok()?) as u32,
            _ => u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?),
        };
        let mask = if bw >= 32 { u32::MAX } else { (1u32 << bw) - 1 };
        return Some(json!((raw_u32 >> bo) & mask));
    }
    match f.field_type.as_str() {
        "u8" => Some(json!(*data.get(o)?)),
        "s8" => Some(json!(*data.get(o)? as i8)),
        "u16" => Some(json!(u16::from_le_bytes(data.get(o..o + 2)?.try_into().ok()?))),
        "s16" => Some(json!(i16::from_le_bytes(data.get(o..o + 2)?.try_into().ok()?))),
        "u32" | "b32" => Some(json!(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?))),
        "s32" => Some(json!(i32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?))),
        "f32" => {
            let v = f32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?);
            Some(if v.is_finite() { json!((v * 10000.0).round() / 10000.0) } else { json!(0.0) })
        }
        _ => None,
    }
}

// =========================================================================
// High-Level Regulation Archive (load, inspect, 3-way diff & merge, write)
// =========================================================================

#[derive(Clone, Debug)]
pub struct RegulationFile {
    pub codec: DcxCodec,
    pub bnd4: Bnd4Archive,
    pub tables: BTreeMap<String, ParamTable>,
}

impl RegulationFile {
    pub fn load(path: &Path, tc: &ExternalToolchain) -> Result<Self> {
        let raw = std::fs::read(path)
            .with_context(|| format!("failed to read regulation.bin: {}", path.display()))?;
        let decrypted = decrypt_regulation_bytes(&raw)?;
        let (decompressed, codec) = decompress_dcx(&decrypted, tc)?;
        let bnd4 = Bnd4Archive::parse(&decompressed)?;
        let mut tables = BTreeMap::new();
        for entry in &bnd4.files {
            if !entry.name.to_ascii_lowercase().ends_with(".param") {
                continue;
            }
            let stem = Path::new(&entry.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&entry.name)
                .to_owned();
            if let Ok(table) = ParamTable::parse(stem.clone(), &entry.data) {
                tables.insert(stem, table);
            }
        }
        Ok(Self { codec, bnd4, tables })
    }

    pub fn save(&self, path: &Path, tc: &ExternalToolchain) -> Result<()> {
        let mut out_bnd = self.bnd4.clone();
        for entry in &mut out_bnd.files {
            let stem = Path::new(&entry.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&entry.name);
            if let Some(table) = self.tables.get(stem) {
                entry.data = table.write();
            }
        }
        let bnd_bytes = out_bnd.write();
        let dcx_bytes = compress_dcx(&bnd_bytes, &self.codec, tc)?;
        let enc_bytes = encrypt_regulation_bytes(&dcx_bytes)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, enc_bytes)?;
        Ok(())
    }

    pub fn table_summaries(&self) -> Vec<ParamTableSummary> {
        self.tables.values().map(ParamTable::summary).collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParamTableConflict {
    pub param_name: String,
    pub param_type: String,
    pub added_in_a: usize,
    pub added_in_b: usize,
    pub modified_in_a_only: usize,
    pub modified_in_b_only: usize,
    pub conflicting_row_ids: Vec<i64>,
    pub sample_field_diffs: Vec<RowFieldDiffSample>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RowFieldDiffSample {
    pub row_id: i64,
    pub row_name: String,
    pub field_diffs: Vec<FieldDiff>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParamMergeReport {
    pub total_tables: usize,
    pub touched_tables: usize,
    pub auto_merged_rows: usize,
    pub conflict_rows: usize,
    pub tables: Vec<ParamTableConflict>,
}

/// 3-way (or 2-way if `vanilla` is None) diff & merge of `regulation.bin`.
/// `prefer`: `"a"` | `"b"` controls tie-breaking for conflicting rows, while `id_remaps`
/// (`param_name -> { old_b_id -> new_id }`) lets AI relocate colliding Mod B IDs cleanly!
pub fn merge_regulations(
    vanilla: Option<&RegulationFile>,
    mod_a: &RegulationFile,
    mod_b: &RegulationFile,
    prefer: &str,
    id_remaps: &BTreeMap<String, BTreeMap<i64, i64>>,
    paramdex_path: Option<&str>,
) -> (RegulationFile, ParamMergeReport) {
    let mut merged = mod_a.clone();
    let mut table_names: BTreeSet<String> = BTreeSet::new();
    table_names.extend(mod_a.tables.keys().cloned());
    table_names.extend(mod_b.tables.keys().cloned());

    let mut report_tables = Vec::new();
    let mut auto_merged_rows = 0usize;
    let mut conflict_rows = 0usize;

    for tname in &table_names {
        let Some(ta) = mod_a.tables.get(tname) else {
            if let Some(tb) = mod_b.tables.get(tname) {
                merged.tables.insert(tname.clone(), tb.clone());
            }
            continue;
        };
        let Some(tb) = mod_b.tables.get(tname) else {
            continue;
        };
        let tv = vanilla.and_then(|v| v.tables.get(tname));
        let layout = paramdex_path.and_then(|pd| load_paramdef(pd, &ta.param_type));
        let remaps = id_remaps.get(tname);

        let mut all_ids: BTreeSet<i64> = BTreeSet::new();
        all_ids.extend(ta.rows.keys().copied());
        all_ids.extend(tb.rows.keys().copied());

        let mut out_table = ta.clone();
        let mut added_a = 0usize;
        let mut added_b = 0usize;
        let mut mod_a_only = 0usize;
        let mut mod_b_only = 0usize;
        let mut conflicts = Vec::new();
        let mut samples = Vec::new();

        for id in all_ids {
            let ra = ta.rows.get(&id);
            let rb = tb.rows.get(&id);
            let rv = tv.and_then(|v| v.rows.get(&id));

            match (rv, ra, rb) {
                (None, Some(_), None) => added_a += 1,
                (None, None, Some(b_row)) => {
                    let target_id = remaps.and_then(|m| m.get(&id).copied()).unwrap_or(id);
                    let mut nr = b_row.clone();
                    nr.id = target_id;
                    out_table.rows.insert(target_id, nr);
                    added_b += 1;
                    auto_merged_rows += 1;
                }
                (Some(v_row), Some(a_row), Some(b_row)) => {
                    let a_changed = a_row.data != v_row.data;
                    let b_changed = b_row.data != v_row.data;
                    if a_changed && !b_changed {
                        mod_a_only += 1;
                    } else if !a_changed && b_changed {
                        out_table.rows.insert(id, b_row.clone());
                        mod_b_only += 1;
                        auto_merged_rows += 1;
                    } else if a_changed && b_changed && a_row.data != b_row.data {
                        if let Some(&new_id) = remaps.and_then(|m| m.get(&id)) {
                            let mut nr = b_row.clone();
                            nr.id = new_id;
                            out_table.rows.insert(new_id, nr);
                            auto_merged_rows += 1;
                        } else {
                            conflicts.push(id);
                            if samples.len() < 8 {
                                let field_diffs = layout
                                    .as_ref()
                                    .map(|l| l.diff_rows(a_row, b_row))
                                    .unwrap_or_default();
                                samples.push(RowFieldDiffSample {
                                    row_id: id,
                                    row_name: if !a_row.name.is_empty() {
                                        a_row.name.clone()
                                    } else {
                                        b_row.name.clone()
                                    },
                                    field_diffs,
                                });
                            }
                            if prefer.eq_ignore_ascii_case("b") {
                                out_table.rows.insert(id, b_row.clone());
                            }
                        }
                    }
                }
                (None, Some(a_row), Some(b_row)) => {
                    if a_row.data != b_row.data {
                        if let Some(&new_id) = remaps.and_then(|m| m.get(&id)) {
                            let mut nr = b_row.clone();
                            nr.id = new_id;
                            out_table.rows.insert(new_id, nr);
                            auto_merged_rows += 1;
                        } else {
                            conflicts.push(id);
                            if samples.len() < 8 {
                                let field_diffs = layout
                                    .as_ref()
                                    .map(|l| l.diff_rows(a_row, b_row))
                                    .unwrap_or_default();
                                samples.push(RowFieldDiffSample {
                                    row_id: id,
                                    row_name: if !a_row.name.is_empty() {
                                        a_row.name.clone()
                                    } else {
                                        b_row.name.clone()
                                    },
                                    field_diffs,
                                });
                            }
                            if prefer.eq_ignore_ascii_case("b") {
                                out_table.rows.insert(id, b_row.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        conflict_rows += conflicts.len();
        if added_a + added_b + mod_a_only + mod_b_only + conflicts.len() > 0 {
            report_tables.push(ParamTableConflict {
                param_name: tname.clone(),
                param_type: ta.param_type.clone(),
                added_in_a: added_a,
                added_in_b: added_b,
                modified_in_a_only: mod_a_only,
                modified_in_b_only: mod_b_only,
                conflicting_row_ids: conflicts,
                sample_field_diffs: samples,
            });
        }
        merged.tables.insert(tname.clone(), out_table);
    }

    let report = ParamMergeReport {
        total_tables: table_names.len(),
        touched_tables: report_tables.len(),
        auto_merged_rows,
        conflict_rows,
        tables: report_tables,
    };
    (merged, report)
}

/// Simple Smithbox/DSMapStudio CSV param table parser (semicolon or comma separated).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CsvParamSummary {
    pub path: String,
    pub headers: Vec<String>,
    pub row_count: usize,
    pub sample_ids: Vec<String>,
}

pub fn parse_param_csv(path: &Path) -> Result<CsvParamSummary> {
    let txt = std::fs::read_to_string(path)?;
    let mut lines = txt.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next().unwrap_or("");
    let sep = if first.matches(';').count() >= first.matches(',').count() { ';' } else { ',' };
    let headers: Vec<String> = first.split(sep).map(|s| s.trim().to_owned()).collect();
    let mut row_count = 0usize;
    let mut sample_ids = Vec::new();
    for line in lines {
        row_count += 1;
        if sample_ids.len() < 12 {
            if let Some(id) = line.split(sep).next() {
                sample_ids.push(id.trim().to_owned());
            }
        }
    }
    Ok(CsvParamSummary {
        path: crate::dcx::clean_path_display(path),
        headers,
        row_count,
        sample_ids,
    })
}

/// Auto-generate a VIZZO Deflection `WeaponIDList.lua` table directly from a `regulation.bin`'s
/// `EquipParamWeapon` table using `Paramdex` field definitions (eliminates manual Smithbox CSV
/// export and hand-patching Lua weapon lists when upgrading Convergence / 法魂 versions).
pub fn generate_weapon_id_list_lua(
    reg: &RegulationFile,
    paramdex_path: &str,
) -> Result<(String, usize)> {
    let table = reg
        .tables
        .get("EquipParamWeapon")
        .ok_or_else(|| anyhow!("EquipParamWeapon table not found in regulation.bin"))?;
    let layout = load_paramdef(paramdex_path, &table.param_type)
        .ok_or_else(|| anyhow!("EquipParamWeapon.xml not found in Paramdex `{paramdex_path}`"))?;

    let field_map: BTreeMap<String, &ParamFieldDef> = layout
        .fields
        .iter()
        .map(|f| (f.name.clone(), f))
        .collect();

    let get_i64 = |row: &ParamRow, name: &str| -> i64 {
        field_map
            .get(name)
            .and_then(|f| decode_field(&row.data, f))
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_u64().map(|u| u as i64))
                    .or_else(|| v.as_f64().map(|x| x.round() as i64))
            })
            .unwrap_or(0)
    };

    let mut out = String::with_capacity(table.rows.len() * 140 + 128);
    out.push_str("-- Auto-generated by QuickAgent SoulsMod Studio from EquipParamWeapon\n");
    out.push_str("WeaponIDList = {\n");
    let mut count = 0usize;
    for (&id, row) in &table.rows {
        if id <= 0 {
            continue;
        }
        let m1 = get_i64(row, "wepmotionOneHandId");
        let m2 = get_i64(row, "wepmotionBothHandId");
        let pg = get_i64(row, "physGuardCutRate");
        let sg = get_i64(row, "staminaGuardDef");
        let sp = get_i64(row, "spAtkcategory");
        let str_req = get_i64(row, "properStrength");
        let dex_req = get_i64(row, "properAgility");
        let int_req = get_i64(row, "properMagic");
        let fth_req = get_i64(row, "properFaith");
        let arc_req = get_i64(row, "properLuck");
        let aow = get_i64(row, "swordArtsParamId").max(0);
        out.push_str(&format!(
            "    [{id}] = {{ Motion1H = {m1}, Motion2H = {m2}, PhysGuard = {pg}, StaminaGuard = {sg}, SPMotion = {sp}, STR = {str_req}, DEX = {dex_req}, INT = {int_req}, FTH = {fth_req}, ARC = {arc_req}, AOW = {aow} }},\n"
        ));
        count += 1;
    }
    out.push_str("}\n");
    Ok((out, count))
}

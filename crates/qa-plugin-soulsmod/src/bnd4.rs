//! Pure-Rust FromSoftware `BND4` archive parser & writer.
//!
//! Handles Elden Ring / Sekiro / DS3 BND4 containers including:
//! `regulation.bin`, `*.behbnd.dcx`, `*.anibnd.dcx`, `*.msgbnd.dcx`, `*.matbinbnd.dcx`, etc.

use std::io::Read;

use anyhow::{Result, anyhow, bail};
use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct Bnd4Archive {
    pub version: String,
    pub format: u8,
    pub extended: u8,
    pub unicode: bool,
    pub big_endian: bool,
    pub bit_big_endian: bool,
    pub files: Vec<Bnd4Entry>,
}

#[derive(Clone, Debug)]
pub struct Bnd4Entry {
    pub id: i32,
    pub flags: u8,
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bnd4EntrySummary {
    pub id: i32,
    pub name: String,
    pub size: usize,
    pub kind: String,
}

fn reverse_bits(b: u8) -> u8 {
    b.reverse_bits()
}

fn decode_format(raw: u8, bit_big_endian: bool) -> u8 {
    if bit_big_endian {
        reverse_bits(raw)
    } else {
        raw
    }
}

fn read_u32(data: &[u8], off: usize, be: bool) -> Result<u32> {
    let b: [u8; 4] = data
        .get(off..off + 4)
        .ok_or_else(|| anyhow!("BND4 truncated at 0x{off:x}"))?
        .try_into()?;
    Ok(if be { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
}

fn read_i32(data: &[u8], off: usize, be: bool) -> Result<i32> {
    Ok(read_u32(data, off, be)? as i32)
}

fn read_u64(data: &[u8], off: usize, be: bool) -> Result<u64> {
    let b: [u8; 8] = data
        .get(off..off + 8)
        .ok_or_else(|| anyhow!("BND4 truncated at 0x{off:x}"))?
        .try_into()?;
    Ok(if be { u64::from_be_bytes(b) } else { u64::from_le_bytes(b) })
}

fn read_utf16_z(data: &[u8], off: usize, be: bool) -> String {
    let mut units = Vec::new();
    let mut pos = off;
    while pos + 1 < data.len() {
        let u = if be {
            u16::from_be_bytes([data[pos], data[pos + 1]])
        } else {
            u16::from_le_bytes([data[pos], data[pos + 1]])
        };
        if u == 0 {
            break;
        }
        units.push(u);
        pos += 2;
    }
    String::from_utf16_lossy(&units)
}

fn read_ascii_z(data: &[u8], off: usize) -> String {
    let end = data[off..]
        .iter()
        .position(|&b| b == 0)
        .map(|i| off + i)
        .unwrap_or(data.len());
    String::from_utf8_lossy(&data[off..end]).into_owned()
}

pub fn is_bnd4(data: &[u8]) -> bool {
    data.len() >= 64 && &data[0..4] == b"BND4"
}

impl Bnd4Archive {
    pub fn parse(data: &[u8]) -> Result<Self> {
        if !is_bnd4(data) {
            bail!("Not a BND4 archive (magic={:?})", data.get(0..4));
        }
        let big_endian = data[9] != 0;
        let bit_big_endian = data[10] != 0;
        let file_count = read_u32(data, 12, big_endian)? as usize;
        let header_size = read_u64(data, 16, big_endian)? as usize;
        if header_size != 64 {
            bail!("Unexpected BND4 header size {header_size}");
        }
        let version = String::from_utf8_lossy(&data[24..32])
            .trim_end_matches('\0')
            .to_owned();
        let entry_header_size = read_u64(data, 32, big_endian)? as usize;
        let unicode = data[48] != 0;
        let raw_format = data[49];
        let format = decode_format(raw_format, bit_big_endian);
        let extended = data[50];

        // SoulsFormats BND4 format bit flags (in canonical big-endian bit order):
        // bit 1 (0x02): HasIDs
        // bit 2 (0x04): HasNames1
        // bit 3 (0x08): HasNames2
        // bit 4 (0x10): LongOffsets (u64 data_offset vs u32)
        // bit 5 (0x20): HasCompression (uncompressed_size present)
        let has_ids = (format & 0x02) != 0;
        let has_names = (format & 0x0C) != 0;
        let long_offsets = (format & 0x10) != 0;
        let has_compression = (format & 0x20) != 0;

        let mut files = Vec::with_capacity(file_count);
        let mut cursor = 64usize;
        for idx in 0..file_count {
            let entry_start = cursor;
            if entry_start + entry_header_size > data.len() {
                bail!("BND4 entry {idx} header out of bounds");
            }
            let raw_flags = data[cursor];
            let flags = decode_format(raw_flags, bit_big_endian);
            cursor += 8; // flags(1) + pad(3) + minus_one(4)

            let compressed_size = read_u64(data, cursor, big_endian)? as usize;
            cursor += 8;

            let uncompressed_size = if has_compression {
                let sz = read_u64(data, cursor, big_endian)? as usize;
                cursor += 8;
                sz
            } else {
                compressed_size
            };

            let data_offset = if long_offsets {
                let off = read_u64(data, cursor, big_endian)? as usize;
                cursor += 8;
                off
            } else {
                let off = read_u32(data, cursor, big_endian)? as usize;
                cursor += 4;
                off
            };

            let id = if has_ids {
                let v = read_i32(data, cursor, big_endian)?;
                cursor += 4;
                v
            } else {
                idx as i32
            };

            let name = if has_names {
                let name_off = read_u32(data, cursor, big_endian)? as usize;
                if name_off > 0 && name_off < data.len() {
                    if unicode {
                        read_utf16_z(data, name_off, big_endian)
                    } else {
                        read_ascii_z(data, name_off)
                    }
                } else {
                    format!("entry_{id}")
                }
            } else {
                format!("entry_{id}")
            };

            cursor = entry_start + entry_header_size;

            let slice = data
                .get(data_offset..data_offset.saturating_add(compressed_size))
                .ok_or_else(|| anyhow!("BND4 entry '{name}' data out of bounds"))?;
            let is_compressed = (flags & 0x01) != 0;
            let bytes = if is_compressed {
                let mut dec = ZlibDecoder::new(slice);
                let mut out = Vec::with_capacity(uncompressed_size);
                dec.read_to_end(&mut out)?;
                out
            } else {
                slice.to_vec()
            };

            files.push(Bnd4Entry {
                id,
                flags: flags & !0x01, // store uncompressed cleanly
                name,
                data: bytes,
            });
        }

        Ok(Self {
            version,
            format,
            extended,
            unicode,
            big_endian,
            bit_big_endian,
            files,
        })
    }

    /// Serialize this BND4 archive back into standard uncompressed-entry BND4 bytes
    /// (compatible with Elden Ring `regulation.bin` and all `.bnd4` / `.dcx` containers).
    pub fn write(&self) -> Vec<u8> {
        let be = self.big_endian;
        // Canonical clean format: IDs + Names1 + LongOffsets (0x02 | 0x04 | 0x10 = 0x16)
        // No per-entry compression (outer DCX compresses the whole BND4 much better).
        let format: u8 = 0x16;
        let has_ids = true;
        let has_names = true;
        let long_offsets = true;
        let entry_header_size: usize = 8 + 8 + 8 + 4 + 4; // 32 bytes

        let names_start = 64 + self.files.len() * entry_header_size;
        let mut name_blob = Vec::new();
        let mut name_offsets = Vec::with_capacity(self.files.len());
        for f in &self.files {
            name_offsets.push((names_start + name_blob.len()) as u32);
            if self.unicode {
                for u in f.name.encode_utf16() {
                    if be {
                        name_blob.extend_from_slice(&u.to_be_bytes());
                    } else {
                        name_blob.extend_from_slice(&u.to_le_bytes());
                    }
                }
                name_blob.extend_from_slice(&[0u8, 0u8]);
            } else {
                name_blob.extend_from_slice(f.name.as_bytes());
                name_blob.push(0);
            }
        }
        // Pad data section start to 16-byte alignment
        let data_start = align16(names_start + name_blob.len());
        let mut data_offsets = Vec::with_capacity(self.files.len());
        let mut data_blob = Vec::new();
        for f in &self.files {
            let aligned = align16(data_blob.len());
            data_blob.resize(aligned, 0);
            data_offsets.push((data_start + data_blob.len()) as u64);
            data_blob.extend_from_slice(&f.data);
        }

        let mut out = Vec::with_capacity(data_start + data_blob.len());
        // 64-byte header
        out.extend_from_slice(b"BND4");
        out.extend_from_slice(&[0, 0, 0, 0, 0]);
        out.push(if be { 1 } else { 0 });
        out.push(if self.bit_big_endian { 1 } else { 0 });
        out.push(0);
        push_u32(&mut out, self.files.len() as u32, be);
        push_u64(&mut out, 64, be);
        let mut ver = [0u8; 8];
        let vb = self.version.as_bytes();
        let vlen = vb.len().min(8);
        ver[..vlen].copy_from_slice(&vb[..vlen]);
        out.extend_from_slice(&ver);
        push_u64(&mut out, entry_header_size as u64, be);
        push_u64(&mut out, data_start as u64, be);
        out.push(if self.unicode { 1 } else { 0 });
        out.push(if self.bit_big_endian { reverse_bits(format) } else { format });
        out.push(0); // extended = 0 (no hash table needed for ER regulation/BND4)
        out.push(0);
        push_u32(&mut out, 0, be);
        push_u64(&mut out, 0, be); // hash table offset = 0

        // Entry headers
        for (i, f) in self.files.iter().enumerate() {
            let raw_flags = if self.bit_big_endian {
                reverse_bits(0x40)
            } else {
                0x40
            };
            out.push(raw_flags);
            out.extend_from_slice(&[0, 0, 0]);
            push_i32(&mut out, -1, be);
            push_u64(&mut out, f.data.len() as u64, be);
            if long_offsets {
                push_u64(&mut out, data_offsets[i], be);
            }
            if has_ids {
                push_i32(&mut out, f.id, be);
            }
            if has_names {
                push_u32(&mut out, name_offsets[i], be);
            }
        }

        out.extend_from_slice(&name_blob);
        out.resize(data_start, 0);
        out.extend_from_slice(&data_blob);
        out
    }

    pub fn summaries(&self) -> Vec<Bnd4EntrySummary> {
        self.files
            .iter()
            .map(|f| {
                let lower = f.name.to_ascii_lowercase();
                let kind = if lower.ends_with(".param") {
                    "param"
                } else if lower.ends_with(".hks") || lower.ends_with(".lua") {
                    "hks_lua"
                } else if lower.ends_with(".tae") {
                    "tae_anim_event"
                } else if lower.ends_with(".hkx") {
                    "havok_hkx"
                } else if lower.ends_with(".fmg") {
                    "text_fmg"
                } else if lower.ends_with(".tpf") || lower.ends_with(".matbin") {
                    "material_texture"
                } else if lower.ends_with(".flver") {
                    "mesh_flver"
                } else {
                    "binary"
                };
                Bnd4EntrySummary {
                    id: f.id,
                    name: f.name.clone(),
                    size: f.data.len(),
                    kind: kind.into(),
                }
            })
            .collect()
    }
}

fn align16(n: usize) -> usize {
    (n + 15) & !15
}

fn push_u32(out: &mut Vec<u8>, v: u32, be: bool) {
    if be {
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn push_i32(out: &mut Vec<u8>, v: i32, be: bool) {
    push_u32(out, v as u32, be);
}

fn push_u64(out: &mut Vec<u8>, v: u64, be: bool) {
    if be {
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, bail};
use dicom_core::{DataElement, DataDictionary, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::{StandardDataDictionary, tags};
use dicom_object::{DefaultDicomObject, open_file};
use dicom_pixeldata::{ConvertOptions, PixelDecoder, VoiLutOption};
use rayon::prelude::*;

use crate::model::{DicomTagEntry, SeriesSummary, StudySummary};

/// Cross-platform path hygiene: strips Windows `\\?\` verbatim prefix.
pub fn clean_path_display(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    stripped.replace('\\', "/")
}

#[derive(Debug, Clone)]
pub struct DecodedSlice {
    pub sop_instance_uid: String,
    pub study_uid: String,
    pub series_uid: String,
    pub modality: String,
    pub patient_name: String,
    pub patient_id: String,
    pub patient_sex: String,
    pub patient_birth_date: String,
    pub study_date: String,
    pub study_description: String,
    pub series_description: String,
    pub institution: String,
    pub series_number: i32,
    pub instance_number: i32,
    pub slice_location: Option<f64>,
    pub image_position: Option<[f64; 3]>,
    pub pixel_spacing: [f64; 2],
    pub slice_thickness: Option<f64>,
    pub rows: u32,
    pub cols: u32,
    pub samples_per_pixel: u16,
    pub photometric: String,
    pub rescale_slope: f64,
    pub rescale_intercept: f64,
    pub default_wc: f64,
    pub default_ww: f64,
    pub file_path: PathBuf,
    pub frame_index: u32,
    /// Calibrated modality values (e.g. HU for CT) for grayscale images (`rows * cols`).
    pub modality_pixels: Vec<f32>,
    /// Optional 3-channel RGB pixels (`rows * cols * 3`) for color modalities (US/SC/Endoscopy).
    pub rgb_pixels: Option<Vec<u8>>,
}

impl DecodedSlice {
    pub fn modality_value_at(&self, x: u32, y: u32) -> Option<f32> {
        if x >= self.cols || y >= self.rows {
            return None;
        }
        let idx = (y as usize) * (self.cols as usize) + (x as usize);
        self.modality_pixels.get(idx).copied()
    }

    pub fn is_monochrome1(&self) -> bool {
        self.photometric.eq_ignore_ascii_case("MONOCHROME1")
    }

    pub fn z_position(&self) -> Option<f64> {
        self.image_position.map(|p| p[2]).or(self.slice_location)
    }
}

#[derive(Debug, Clone)]
pub struct LoadedSeries {
    pub series_id: String,
    pub series_uid: String,
    pub study_uid: String,
    pub modality: String,
    pub series_number: i32,
    pub description: String,
    pub slices: Vec<DecodedSlice>,
    pub volume_cache: Arc<OnceLock<Option<Arc<crate::volume3d::Volume3d>>>>,
}

impl LoadedSeries {
    pub fn volume(&self) -> Option<Arc<crate::volume3d::Volume3d>> {
        self.volume_cache
            .get_or_init(|| crate::volume3d::Volume3d::from_slices(&self.slices).map(Arc::new))
            .clone()
    }

    pub fn summary(&self) -> SeriesSummary {
        let first = self.slices.first();
        SeriesSummary {
            series_id: self.series_id.clone(),
            series_uid: self.series_uid.clone(),
            study_uid: self.study_uid.clone(),
            modality: self.modality.clone(),
            series_number: self.series_number,
            description: self.description.clone(),
            slice_count: self.slices.len(),
            rows: first.map(|s| s.rows).unwrap_or(0),
            cols: first.map(|s| s.cols).unwrap_or(0),
            pixel_spacing: first.map(|s| s.pixel_spacing).unwrap_or([1.0, 1.0]),
            slice_thickness: first.and_then(|s| s.slice_thickness),
            default_wc: first.map(|s| s.default_wc).unwrap_or(40.0),
            default_ww: first.map(|s| s.default_ww).unwrap_or(400.0),
        }
    }
}

pub struct LoadedCollection {
    pub studies: Vec<StudySummary>,
    pub series_map: HashMap<String, LoadedSeries>,
    pub series_order: Vec<String>,
}

fn read_str(obj: &DefaultDicomObject, tag: Tag) -> String {
    obj.element(tag)
        .ok()
        .and_then(|e| e.to_str().ok())
        .map(|s| s.trim().trim_end_matches('\0').to_string())
        .unwrap_or_default()
}

fn read_f64_list(obj: &DefaultDicomObject, tag: Tag) -> Vec<f64> {
    if let Ok(elem) = obj.element(tag) {
        if let Ok(vals) = elem.to_multi_float64() {
            return vals;
        }
        if let Ok(s) = elem.to_str() {
            return s
                .split('\\')
                .filter_map(|part| part.trim().parse::<f64>().ok())
                .collect();
        }
    }
    Vec::new()
}

fn read_f64(obj: &DefaultDicomObject, tag: Tag) -> Option<f64> {
    read_f64_list(obj, tag).into_iter().next()
}

fn read_i32(obj: &DefaultDicomObject, tag: Tag) -> Option<i32> {
    obj.element(tag)
        .ok()
        .and_then(|e| e.to_int::<i32>().ok().or_else(|| e.to_str().ok()?.trim().parse().ok()))
}

/// Quick check whether a file is likely DICOM (has `DICM` magic at offset 128 or `.dcm`/`.dicom` extension).
fn is_candidate_dicom(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if matches!(lower.as_str(), "dcm" | "dicom" | "ima") {
            return true;
        }
        if matches!(
            lower.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "txt" | "md" | "json" | "xml" | "html" | "pdf" | "rs" | "toml" | "zip"
        ) {
            return false;
        }
    }
    if let Ok(mut f) = fs::File::open(path) {
        if f.seek(SeekFrom::Start(128)).is_ok() {
            let mut magic = [0u8; 4];
            if f.read_exact(&mut magic).is_ok() && &magic == b"DICM" {
                return true;
            }
        }
    }
    false
}

fn collect_dicom_files(root: &Path, out: &mut Vec<PathBuf>, depth: usize) -> Result<()> {
    if depth > 8 || out.len() >= 2000 {
        return Ok(());
    }
    if root.is_file() {
        out.push(root.to_path_buf());
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(root)
        .with_context(|| format!("failed to read directory {}", clean_path_display(root)))?
        .filter_map(|e| e.ok().map(|de| de.path()))
        .collect();
    entries.sort();
    for entry in entries {
        if out.len() >= 2000 {
            break;
        }
        let name = entry.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if entry.is_dir() {
            collect_dicom_files(&entry, out, depth + 1)?;
        } else if is_candidate_dicom(&entry) {
            out.push(entry);
        }
    }
    Ok(())
}

/// Decode one DICOM file (supporting single-frame and multi-frame instances) into calibrated slices.
pub fn decode_dicom_file(path: &Path) -> Result<Vec<DecodedSlice>> {
    let obj = open_file(path)
        .with_context(|| format!("failed to parse DICOM file {}", clean_path_display(path)))?;

    // Skip DICOMDIR directory records (no PixelData)
    if obj.element(tags::PIXEL_DATA).is_err() {
        bail!("DICOM object has no PixelData");
    }

    let decoded = obj
        .decode_pixel_data()
        .with_context(|| format!("failed to decode pixel data in {}", clean_path_display(path)))?;

    let rows = decoded.rows();
    let cols = decoded.columns();
    let samples = decoded.samples_per_pixel();
    let num_frames = decoded.number_of_frames().max(1);
    let photometric = format!("{:?}", decoded.photometric_interpretation());

    let sop_uid = read_str(&obj, tags::SOP_INSTANCE_UID);
    let study_uid = {
        let s = read_str(&obj, tags::STUDY_INSTANCE_UID);
        if s.is_empty() { "STUDY-UNKNOWN".to_string() } else { s }
    };
    let series_uid = {
        let s = read_str(&obj, tags::SERIES_INSTANCE_UID);
        if s.is_empty() { "SERIES-UNKNOWN".to_string() } else { s }
    };
    let modality = {
        let s = read_str(&obj, tags::MODALITY);
        if s.is_empty() { "OT".to_string() } else { s }
    };
    let patient_name = {
        let s = read_str(&obj, tags::PATIENT_NAME);
        if s.is_empty() { "Anonymous".to_string() } else { s.replace('^', " ").trim().to_string() }
    };
    let patient_id = read_str(&obj, tags::PATIENT_ID);
    let patient_sex = read_str(&obj, tags::PATIENT_SEX);
    let patient_birth_date = read_str(&obj, tags::PATIENT_BIRTH_DATE);
    let study_date = read_str(&obj, tags::STUDY_DATE);
    let study_description = {
        let s = read_str(&obj, tags::STUDY_DESCRIPTION);
        if s.is_empty() { format!("{modality} Study") } else { s }
    };
    let series_description = {
        let s = read_str(&obj, tags::SERIES_DESCRIPTION);
        if s.is_empty() { format!("{modality} Series") } else { s }
    };
    let institution = read_str(&obj, tags::INSTITUTION_NAME);
    let series_number = read_i32(&obj, tags::SERIES_NUMBER).unwrap_or(1);
    let base_instance_number = read_i32(&obj, tags::INSTANCE_NUMBER).unwrap_or(1);
    let slice_location = read_f64(&obj, tags::SLICE_LOCATION);
    let slice_thickness = read_f64(&obj, tags::SLICE_THICKNESS);
    let image_position = {
        let list = read_f64_list(&obj, tags::IMAGE_POSITION_PATIENT);
        if list.len() >= 3 {
            Some([list[0], list[1], list[2]])
        } else {
            None
        }
    };
    let pixel_spacing = {
        let list = read_f64_list(&obj, tags::PIXEL_SPACING);
        if list.len() >= 2 && list[0] > 0.0 && list[1] > 0.0 {
            [list[0], list[1]]
        } else {
            let imp = read_f64_list(&obj, tags::IMAGER_PIXEL_SPACING);
            if imp.len() >= 2 && imp[0] > 0.0 && imp[1] > 0.0 {
                [imp[0], imp[1]]
            } else {
                [1.0, 1.0]
            }
        }
    };

    let rescale_slope = read_f64(&obj, tags::RESCALE_SLOPE).unwrap_or(1.0);
    let rescale_intercept = read_f64(&obj, tags::RESCALE_INTERCEPT).unwrap_or(0.0);
    let header_wc = read_f64(&obj, tags::WINDOW_CENTER);
    let header_ww = read_f64(&obj, tags::WINDOW_WIDTH);

    let mut slices = Vec::with_capacity(num_frames as usize);
    for frame in 0..num_frames {
        let (modality_pixels, rgb_pixels, default_wc, default_ww) = if samples >= 3 {
            let opts = ConvertOptions::new().with_voi_lut(VoiLutOption::Identity);
            let raw_rgb: Vec<u8> = decoded
                .to_vec_frame_with_options(frame, &opts)
                .context("failed to decode color DICOM frame")?;
            let luma: Vec<f32> = raw_rgb
                .chunks_exact(3)
                .map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32)
                .collect();
            (luma, Some(raw_rgb), header_wc.unwrap_or(128.0), header_ww.unwrap_or(256.0))
        } else {
            // Decode raw un-windowed modality values (applies RescaleSlope & RescaleIntercept cleanly!)
            let opts = ConvertOptions::new().with_voi_lut(VoiLutOption::Identity);
            let frame_vals: Vec<f32> = decoded
                .to_vec_frame_with_options(frame, &opts)
                .context("failed to decode 16-bit grayscale DICOM frame")?;
            let (wc, ww) = match (header_wc, header_ww) {
                (Some(c), Some(w)) if w > 0.0 => (c, w),
                _ => {
                    let mut min_v = f32::INFINITY;
                    let mut max_v = f32::NEG_INFINITY;
                    for &v in &frame_vals {
                        if v.is_finite() {
                            if v < min_v {
                                min_v = v;
                            }
                            if v > max_v {
                                max_v = v;
                            }
                        }
                    }
                    if min_v.is_finite() && max_v.is_finite() && max_v > min_v {
                        (((min_v + max_v) * 0.5) as f64, (max_v - min_v) as f64)
                    } else {
                        (40.0, 400.0)
                    }
                }
            };
            (frame_vals, None, wc, ww)
        };

        let frame_z = image_position.map(|mut p| {
            if num_frames > 1 {
                p[2] += (frame as f64) * slice_thickness.unwrap_or(1.0);
            }
            p
        });

        slices.push(DecodedSlice {
            sop_instance_uid: if num_frames > 1 {
                format!("{sop_uid}#f{frame}")
            } else {
                sop_uid.clone()
            },
            study_uid: study_uid.clone(),
            series_uid: series_uid.clone(),
            modality: modality.clone(),
            patient_name: patient_name.clone(),
            patient_id: patient_id.clone(),
            patient_sex: patient_sex.clone(),
            patient_birth_date: patient_birth_date.clone(),
            study_date: study_date.clone(),
            study_description: study_description.clone(),
            series_description: series_description.clone(),
            institution: institution.clone(),
            series_number,
            instance_number: base_instance_number + frame as i32,
            slice_location: slice_location.map(|z| {
                if num_frames > 1 {
                    z + (frame as f64) * slice_thickness.unwrap_or(1.0)
                } else {
                    z
                }
            }),
            image_position: frame_z,
            pixel_spacing,
            slice_thickness,
            rows,
            cols,
            samples_per_pixel: samples,
            photometric: photometric.clone(),
            rescale_slope,
            rescale_intercept,
            default_wc,
            default_ww,
            file_path: path.to_path_buf(),
            frame_index: frame,
            modality_pixels,
            rgb_pixels,
        });
    }

    Ok(slices)
}

/// If `path` is a `.zip` archive, safely extract its contents into a deterministic cache directory
/// (rejecting path traversal via `enclosed_name()`) and return the extracted folder path.
fn maybe_extract_zip(path: &Path) -> Result<PathBuf> {
    let is_zip = path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);
    if !is_zip {
        return Ok(path.to_path_buf());
    }
    let meta = fs::metadata(path)
        .with_context(|| format!("failed to stat zip archive {}", clean_path_display(path)))?;
    let mut hasher = Sha256::new();
    hasher.update(clean_path_display(path).as_bytes());
    hasher.update(meta.len().to_le_bytes());
    if let Ok(modified) = meta.modified()
        && let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH)
    {
        hasher.update(dur.as_secs().to_le_bytes());
    }
    let digest = format!("{:x}", hasher.finalize());
    let cache_dir = std::env::temp_dir()
        .join("quickagent_medical_zip")
        .join(&digest[..16]);
    let done_marker = cache_dir.join(".extracted_ok");
    if done_marker.exists() {
        return Ok(cache_dir);
    }

    fs::create_dir_all(&cache_dir)?;
    let file = fs::File::open(path)
        .with_context(|| format!("无法打开 ZIP 压缩包 {}", clean_path_display(path)))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("无法解析 ZIP 压缩包 {}（文件可能损坏或不是标准 ZIP 格式）", clean_path_display(path)))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name().map(PathBuf::from) else {
            continue;
        };
        let dst = cache_dir.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&dst)?;
            continue;
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&dst)?;
        std::io::copy(&mut entry, &mut out)?;
    }
    let _ = fs::write(&done_marker, b"ok");
    Ok(cache_dir)
}

/// Sanitize user-supplied paths defensively across Windows / macOS / Linux:
/// strips hidden Unicode bidi/BOM marks (e.g. `\u{202a}`), outer quotes, `file:///` URIs, and `\\?\`.
pub fn sanitize_input_path(raw: &Path) -> PathBuf {
    let text = raw.to_string_lossy();
    let filtered: String = text
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{feff}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
            )
        })
        .collect();
    let mut s = filtered.trim().to_string();
    loop {
        if s.len() >= 2
            && ((s.starts_with('"') && s.ends_with('"'))
                || (s.starts_with('\'') && s.ends_with('\'')))
        {
            s = s[1..s.len() - 1].trim().to_string();
        } else {
            break;
        }
    }
    if let Some(rest) = s
        .strip_prefix("file:///")
        .or_else(|| s.strip_prefix("FILE:///"))
    {
        let decoded = rest.replace("%20", " ");
        let bytes = decoded.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            s = decoded;
        } else {
            s = format!("/{decoded}");
        }
    }
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    PathBuf::from(s.trim())
}

/// Summarize what non-DICOM files exist under a directory so users immediately understand why open failed.
fn inspect_directory_diagnostics(root: &Path, depth: usize, total: &mut usize, zips: &mut Vec<String>, samples: &mut Vec<String>) {
    if depth > 4 || *total >= 500 {
        return;
    }
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|de| de.path())).collect();
    entries.sort();
    for entry in entries {
        let name = entry.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if entry.is_dir() {
            inspect_directory_diagnostics(&entry, depth + 1, total, zips, samples);
        } else {
            *total += 1;
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".zip") && zips.len() < 3 {
                zips.push(name.to_string());
            }
            if samples.len() < 4 {
                samples.push(name.to_string());
            }
        }
    }
}

/// Load a single `.dcm` file, `.zip` DICOM archive, or directory tree into grouped, spatially sorted studies and series.
pub fn load_path(raw_root: &Path) -> Result<LoadedCollection> {
    let root_buf = sanitize_input_path(raw_root);
    let root = root_buf.as_path();
    let display = clean_path_display(root);
    if display.trim().is_empty() {
        bail!("路径为空，请输入有效的 DICOM 文件、.zip 影像压缩包或病例目录路径");
    }
    if !root.exists() {
        bail!("路径不存在：{display}（请检查路径是否拼写正确、是否多了多余字符，或文件是否已被移动/删除）");
    }
    let scan_root = maybe_extract_zip(root)?;
    let mut files = Vec::new();
    collect_dicom_files(&scan_root, &mut files, 0)
        .with_context(|| format!("无法读取路径 {display}（可能是权限不足或路径不可访问）"))?;
    if files.is_empty() {
        if root.is_dir() {
            let mut total = 0usize;
            let mut zips = Vec::new();
            let mut samples = Vec::new();
            inspect_directory_diagnostics(root, 0, &mut total, &mut zips, &mut samples);
            if !zips.is_empty() {
                bail!(
                    "目录 {display} 中未直接找到 DICOM 影像，但发现了压缩包（{}）；请点击「选择 .dcm / .zip 文件」直接打开压缩包，或先解压后再打开目录",
                    zips.join("、")
                );
            }
            if total == 0 {
                bail!("目录 {display} 是空文件夹，未找到任何 DICOM 影像文件");
            }
            bail!(
                "目录 {display} 中未找到 DICOM 影像文件（共扫描 {total} 个文件，如 {}；当前支持 .dcm / .dicom / .ima、标准 DICM 无后缀影像及 .zip 压缩包）",
                samples.join("、")
            );
        }
        bail!(
            "文件 {display} 中未找到有效的 DICOM 影像（当前支持 .dcm / .dicom / .ima、标准 DICM 无后缀影像及 .zip 压缩包）"
        );
    }

    let decoded_results: Vec<(PathBuf, Result<Vec<DecodedSlice>>)> = files
        .into_par_iter()
        .map(|file| {
            let res = decode_dicom_file(&file);
            (file, res)
        })
        .collect();

    let total_candidates = decoded_results.len();
    let mut by_series: BTreeMap<(String, i32, String), Vec<DecodedSlice>> = BTreeMap::new();
    let mut decode_errors = Vec::new();
    for (file, res) in decoded_results {
        match res {
            Ok(slices) => {
                for slice in slices {
                    let key = (
                        slice.study_uid.clone(),
                        slice.series_number,
                        slice.series_uid.clone(),
                    );
                    by_series.entry(key).or_default().push(slice);
                }
            }
            Err(err) => {
                if decode_errors.len() < 3 {
                    let fname = file
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown");
                    decode_errors.push(format!("{fname}: {err}"));
                }
            }
        }
    }

    if by_series.is_empty() {
        bail!(
            "在 {display} 中发现 {total_candidates} 个候选文件，但均无法解码为医学影像：{}（常见原因：非 DICOM 文件、仅包含 DICOMDIR 索引不含像素，或暂不支持的压缩编码）",
            decode_errors.join("；")
        );
    }

    let mut studies_map: BTreeMap<String, StudySummary> = BTreeMap::new();
    let mut series_map = HashMap::new();
    let mut series_order = Vec::new();

    for (idx, ((_study_uid, _snum, _suid), mut slices)) in by_series.into_iter().enumerate() {
        // Sort slices by physical Z coordinate (ascending), falling back to InstanceNumber.
        slices.sort_by(|a, b| {
            match (a.z_position(), b.z_position()) {
                (Some(za), Some(zb)) => za.total_cmp(&zb),
                _ => a.instance_number.cmp(&b.instance_number),
            }
        });
        let first = &slices[0];
        let series_id = format!("S{:02}", idx + 1);
        let loaded = LoadedSeries {
            series_id: series_id.clone(),
            series_uid: first.series_uid.clone(),
            study_uid: first.study_uid.clone(),
            modality: first.modality.clone(),
            series_number: first.series_number,
            description: first.series_description.clone(),
            slices,
            volume_cache: Arc::new(OnceLock::new()),
        };
        let summary = loaded.summary();
        let study_entry = studies_map
            .entry(loaded.study_uid.clone())
            .or_insert_with(|| {
                let f = &loaded.slices[0];
                StudySummary {
                    study_uid: f.study_uid.clone(),
                    patient_name: f.patient_name.clone(),
                    patient_id: f.patient_id.clone(),
                    patient_sex: f.patient_sex.clone(),
                    patient_birth_date: f.patient_birth_date.clone(),
                    study_date: f.study_date.clone(),
                    study_description: f.study_description.clone(),
                    institution: f.institution.clone(),
                    series: Vec::new(),
                }
            });
        study_entry.series.push(summary);
        series_order.push(series_id.clone());
        series_map.insert(series_id, loaded);
    }

    Ok(LoadedCollection {
        studies: studies_map.into_values().collect(),
        series_map,
        series_order,
    })
}

/// Inspect DICOM metadata tags from a file (omitting raw pixel bytes).
pub fn inspect_tags(path: &Path, filter: Option<&str>, mask_identity: bool) -> Result<Vec<DicomTagEntry>> {
    let obj = open_file(path)
        .with_context(|| format!("failed to open DICOM file {}", clean_path_display(path)))?;
    let query = filter.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
    let phi_tags = phi_tag_set();

    let mut out = Vec::new();
    for elem in obj.iter() {
        let tag = elem.header().tag;
        if tag == tags::PIXEL_DATA {
            continue;
        }
        let vr = elem.vr().to_string().to_owned();
        let tag_str = format!("({:04X},{:04X})", tag.0, tag.1);
        let keyword = StandardDataDictionary
            .by_tag(tag)
            .map(|e| e.alias.to_string())
            .unwrap_or_else(|| "Unknown".to_string());
        let mut value = if mask_identity && phi_tags.contains(&tag) {
            "[ANONYMIZED]".to_string()
        } else {
            elem.to_str()
                .map(|s| s.trim().trim_end_matches('\0').to_string())
                .unwrap_or_else(|_| format!("<{vr} binary>"))
        };
        if value.len() > 160 {
            value.truncate(160);
            value.push('…');
        }
        if let Some(ref q) = query {
            let matched = tag_str.to_ascii_lowercase().contains(q)
                || keyword.to_ascii_lowercase().contains(q)
                || value.to_ascii_lowercase().contains(q);
            if !matched {
                continue;
            }
        }
        out.push(DicomTagEntry {
            tag: tag_str,
            keyword,
            vr,
            value,
        });
    }
    Ok(out)
}

fn phi_tag_set() -> Vec<Tag> {
    vec![
        tags::PATIENT_NAME,
        tags::PATIENT_ID,
        tags::PATIENT_BIRTH_DATE,
        tags::PATIENT_ADDRESS,
        tags::INSTITUTION_NAME,
        tags::INSTITUTION_ADDRESS,
        tags::REFERRING_PHYSICIAN_NAME,
        tags::PERFORMING_PHYSICIAN_NAME,
        tags::OPERATORS_NAME,
        tags::ACCESSION_NUMBER,
        Tag(0x0010, 0x1000), // OtherPatientIDs (retired legacy PHI tag)
    ]
}

/// De-identify a DICOM file by replacing PHI tags and writing a clean DICOM Part 10 output.
pub fn anonymize_dicom_file(src: &Path, dst: &Path, patient_alias: &str) -> Result<()> {
    let mut obj = open_file(src)
        .with_context(|| format!("failed to open DICOM file {}", clean_path_display(src)))?;

    obj.put(DataElement::new(
        tags::PATIENT_NAME,
        VR::PN,
        PrimitiveValue::from(patient_alias),
    ));
    obj.put(DataElement::new(
        tags::PATIENT_ID,
        VR::LO,
        PrimitiveValue::from(patient_alias),
    ));
    for tag in [
        tags::PATIENT_BIRTH_DATE,
        tags::PATIENT_ADDRESS,
        tags::INSTITUTION_NAME,
        tags::INSTITUTION_ADDRESS,
        tags::REFERRING_PHYSICIAN_NAME,
        tags::PERFORMING_PHYSICIAN_NAME,
        tags::OPERATORS_NAME,
        tags::ACCESSION_NUMBER,
    ] {
        obj.remove_element(tag);
    }
    obj.put(DataElement::new(
        tags::PATIENT_IDENTITY_REMOVED,
        VR::CS,
        PrimitiveValue::from("YES"),
    ));
    obj.put(DataElement::new(
        tags::DEIDENTIFICATION_METHOD,
        VR::LO,
        PrimitiveValue::from("QuickAgent Medical Studio Basic PHI Profile"),
    ));

    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    obj.write_to_file(dst)
        .with_context(|| format!("failed to write anonymized DICOM {}", clean_path_display(dst)))?;
    Ok(())
}

#[cfg(test)]
mod path_diagnostic_tests {
    use super::*;

    #[test]
    fn sanitize_input_path_strips_quotes_bidi_and_verbatim() {
        assert_eq!(
            sanitize_input_path(Path::new("\u{202a}\"C:\\Users\\anql\\Desktop\\case\"\u{202c}")),
            PathBuf::from(r"C:\Users\anql\Desktop\case")
        );
        assert_eq!(
            sanitize_input_path(Path::new(r"\\?\C:\DICOM\study")),
            PathBuf::from(r"C:\DICOM\study")
        );
    }

    #[test]
    fn load_path_explains_missing_and_empty_and_zip_dir() {
        let missing = load_path(Path::new("/tmp/definitely_missing_dicom_xyz_987654"));
        let err = missing.err().expect("expected error").to_string();
        assert!(err.contains("路径不存在"), "unexpected error: {err}");

        let tmp = std::env::temp_dir().join("qa_medical_diag_test_dir");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let empty_err = load_path(&tmp).err().expect("empty dir").to_string();
        assert!(empty_err.contains("空文件夹"), "unexpected: {empty_err}");

        fs::write(tmp.join("case.zip"), b"not a zip").unwrap();
        let zip_hint = load_path(&tmp).err().expect("dir with zip").to_string();
        assert!(zip_hint.contains("压缩包"), "unexpected: {zip_hint}");

        let bad_zip = load_path(&tmp.join("case.zip")).err().expect("bad zip").to_string();
        assert!(bad_zip.contains("无法解析 ZIP 压缩包"), "unexpected: {bad_zip}");

        let _ = fs::remove_dir_all(&tmp);
    }
}

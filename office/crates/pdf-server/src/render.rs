use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Seek, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub const PNG_HEADER: &[u8] = b"\x89PNG\r\n\x1a\n";

fn run(mut cmd: Command, program: &str, deadline: Instant) -> Result<()> {
    cmd.env("LC_ALL", "C").stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("cannot start {program}; install poppler-utils"))?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                ensure!(
                    status.success(),
                    "{program} could not read or render the PDF ({status})"
                );
                return Ok(());
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            status => {
                let _ = child.kill();
                let _ = child.wait();
                status?;
                bail!("{program} rendering timed out");
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn input(cmd: &mut Command, file: &File, _: &Path) -> Result<()> {
    // fd 0 is the opened regular file, not a pipe. Poppler reopens that inode
    // through procfs with its own seek position; it never sees a workspace path.
    cmd.arg("/proc/self/fd/0")
        .stdin(Stdio::from(file.try_clone()?));
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn input(cmd: &mut Command, _: &File, private_copy: &Path) -> Result<()> {
    cmd.arg(private_copy).stdin(Stdio::null());
    Ok(())
}

pub fn pages(pdf: &[u8], selected: &[u32], dpi: u32) -> Result<Vec<(u32, Vec<u8>)>> {
    crate::check_size(pdf.len() as u64)?;
    let mut file = tempfile::tempfile()?;
    file.write_all(pdf)?;
    file.rewind()?;
    pages_from_file(&file, selected, dpi)
}

pub struct RenderedPage {
    pub page: u32,
    pub png: Vec<u8>,
    pub dpi: u32,
    pub downsampled_from: Option<u32>,
}

pub fn pages_from_file(file: &File, selected: &[u32], dpi: u32) -> Result<Vec<(u32, Vec<u8>)>> {
    Ok(pages_from_file_detailed(file, selected, dpi)?
        .into_iter()
        .map(|p| (p.page, p.png))
        .collect())
}

pub fn pages_from_file_detailed(
    file: &File,
    selected: &[u32],
    dpi: u32,
) -> Result<Vec<RenderedPage>> {
    ensure!(
        (1..=6).contains(&selected.len()),
        "render requires 1–6 pages"
    );
    ensure!((36..=300).contains(&dpi), "dpi must be 36–300");
    let meta = file.metadata()?;
    ensure!(meta.is_file(), "expected a regular PDF file");
    crate::check_size(meta.len())?;
    let mut seen = HashSet::new();
    for &n in selected {
        ensure!(n > 0 && n <= i32::MAX as u32, "invalid render page");
        ensure!(seen.insert(n), "duplicate render page");
    }
    let private = tempfile::tempdir()?;
    let copy = private.path().join("input.pdf");
    #[cfg(not(target_os = "linux"))]
    {
        let mut file = file.try_clone()?;
        file.rewind()?;
        std::io::copy(&mut file, &mut File::create(&copy)?)?;
    }
    let info = private.path().join("info.txt");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut result = Vec::new();
    let mut total_pixels = 0.0;
    const MAX_DIM: f64 = 12_000.0;
    const MAX_PAGE_PIXELS: f64 = 30_000_000.0;
    const MAX_TOTAL_PIXELS: f64 = 60_000_000.0;

    for &n in selected {
        let page = n.to_string();
        let bounds = ["-f", &page, "-l", &page];
        let mut cmd = Command::new("pdfinfo");
        cmd.args(bounds).arg("-box").stdout(File::create(&info)?);
        input(&mut cmd, file, &copy)?;
        run(cmd, "pdfinfo", deadline)?;
        ensure!(
            fs::metadata(&info)?.len() <= 1024 * 1024,
            "pdfinfo output too large"
        );
        let data = String::from_utf8_lossy(&fs::read(&info)?).into_owned();
        let count = data
            .lines()
            .find_map(|line| line.strip_prefix("Pages:")?.trim().parse::<u32>().ok())
            .context("cannot determine PDF page count")?;
        ensure!(n <= count, "invalid render page");
        let target = |line: &str| -> Option<()> {
            let mut fields = line.split_whitespace();
            (fields.next()? == "Page" && fields.next()? == page).then_some(())
        };
        let parse_box = |label: &str| {
            data.lines().find_map(|line| {
                target(line)?;
                let (_, coords) = line.split_once(label)?;
                let mut v = coords.split_whitespace().map(str::parse::<f64>);
                Some((
                    v.next()?.ok()?,
                    v.next()?.ok()?,
                    v.next()?.ok()?,
                    v.next()?.ok()?,
                ))
            })
        };
        let crop = parse_box("CropBox:")
            .or_else(|| parse_box("MediaBox:"))
            .context("cannot determine PDF page bounds")?;
        let w_pt = (crop.2 - crop.0).abs();
        let h_pt = (crop.3 - crop.1).abs();
        ensure!(w_pt > 0.0 && h_pt > 0.0, "invalid PDF page bounds");

        let remaining_budget = (MAX_TOTAL_PIXELS - total_pixels).max(0.0);
        let page_pixel_budget = MAX_PAGE_PIXELS.min(remaining_budget);
        ensure!(
            page_pixel_budget >= 10_000.0,
            "rendered pages exceed total pixel budget"
        );

        let scale_req = f64::from(dpi) / 72.0;
        let w_req = (w_pt * scale_req).ceil();
        let h_req = (h_pt * scale_req).ceil();
        let (effective_dpi, downsampled_from) = if w_req <= MAX_DIM
            && h_req <= MAX_DIM
            && w_req * h_req <= page_pixel_budget
        {
            (dpi, None)
        } else {
            let dpi_by_w = (MAX_DIM - 4.0) * 72.0 / w_pt;
            let dpi_by_h = (MAX_DIM - 4.0) * 72.0 / h_pt;
            let dpi_by_area = ((page_pixel_budget * 0.96) / (w_pt * h_pt)).sqrt() * 72.0;
            let safe_dpi = f64::from(dpi)
                .min(dpi_by_w)
                .min(dpi_by_h)
                .min(dpi_by_area)
                .floor() as u32;
            ensure!(
                safe_dpi >= 18,
                "page is too large to render even after downsampling"
            );
            (safe_dpi, Some(dpi))
        };

        let scale = f64::from(effective_dpi) / 72.0;
        let w = (w_pt * scale).ceil();
        let h = (h_pt * scale).ceil();
        total_pixels += w * h;
        ensure!(
            w > 0.0
                && h > 0.0
                && w <= MAX_DIM
                && h <= MAX_DIM
                && w * h <= MAX_PAGE_PIXELS
                && total_pixels <= MAX_TOTAL_PIXELS,
            "page is too large to render at this dpi"
        );
        let prefix = private.path().join("page");
        let mut cmd = Command::new("pdftoppm");
        cmd.args(["-png", "-cropbox", "-singlefile"])
            .args(bounds)
            .args(["-r", &effective_dpi.to_string()])
            .stdout(Stdio::null());
        input(&mut cmd, file, &copy)?;
        cmd.arg(&prefix);
        run(cmd, "pdftoppm", deadline)?;
        let path = prefix.with_extension("png");
        ensure!(
            fs::metadata(&path)?.len() <= 32 * 1024 * 1024,
            "rendered PNG exceeds 32 MiB"
        );
        let png = fs::read(&path)?;
        fs::remove_file(path)?;
        ensure!(
            png.starts_with(PNG_HEADER),
            "pdftoppm did not produce a PNG"
        );
        result.push(RenderedPage {
            page: n,
            png,
            dpi: effective_dpi,
            downsampled_from,
        });
    }
    Ok(result)
}

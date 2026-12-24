use image::{ImageFormat, Rgb, RgbImage};
use imagetools_lib::scanner;
use imagetools_lib::thumb_cache::{ThumbCache, DEFAULT_MAX_CACHE_BYTES};
use rayon::prelude::*;
use serde::Serialize;
use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// PackBits RLE encoder (standard Photoshop PSD compression = 1)
fn packbits_encode(row: &[u8], out: &mut Vec<u8>) {
    let n = row.len();
    let mut i = 0;
    while i < n {
        // Check for run of identical bytes (min length 3)
        let mut run = 1;
        while i + run < n && run < 128 && row[i + run] == row[i] {
            run += 1;
        }
        if run >= 3 {
            out.push((257 - run) as u8);
            out.push(row[i]);
            i += run;
        } else {
            let start = i;
            let mut lit = 0;
            while i < n && lit < 128 {
                if i + 2 < n && row[i] == row[i + 1] && row[i] == row[i + 2] {
                    break;
                }
                i += 1;
                lit += 1;
            }
            out.push((lit - 1) as u8);
            out.extend_from_slice(&row[start..start + lit]);
        }
    }
}

/// Build a valid 1036 (Photoshop 5.0+ JPEG thumbnail) Image Resources section
fn build_1036_resource_section(seed: usize) -> Vec<u8> {
    let tw = 240u32;
    let th = 180u32;
    let mut img = RgbImage::new(tw, th);
    let hue = ((seed * 37) % 256) as u8;
    for y in 0..th {
        for x in 0..tw {
            let r = (((x * 255) / tw) as u8).wrapping_add(hue);
            let g = (((y * 255) / th) as u8).wrapping_add(hue / 2);
            let b = (((x + y) * 128 / (tw + th)) as u8).wrapping_add(90);
            img.put_pixel(x, y, Rgb([r, g, b]));
        }
    }
    let mut jpeg = Vec::new();
    img.write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
        .expect("encode 1036 thumb");

    // 28-byte Adobe thumbnail header + JPEG payload
    let mut payload = Vec::with_capacity(28 + jpeg.len());
    payload.extend_from_slice(&1u32.to_be_bytes()); // format = 1 (kJpegRGB)
    payload.extend_from_slice(&tw.to_be_bytes());
    payload.extend_from_slice(&th.to_be_bytes());
    let width_bytes = ((tw * 24 + 31) / 32) * 4;
    payload.extend_from_slice(&width_bytes.to_be_bytes());
    payload.extend_from_slice(&(width_bytes * th).to_be_bytes());
    payload.extend_from_slice(&(jpeg.len() as u32).to_be_bytes());
    payload.extend_from_slice(&24u16.to_be_bytes()); // bits per pixel
    payload.extend_from_slice(&1u16.to_be_bytes()); // planes
    payload.extend_from_slice(&jpeg);

    let mut block = Vec::with_capacity(12 + payload.len() + 1);
    block.extend_from_slice(b"8BIM");
    block.extend_from_slice(&1036u16.to_be_bytes());
    block.extend_from_slice(&0u16.to_be_bytes()); // empty Pascal string padded to 2 bytes
    block.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    block.extend_from_slice(&payload);
    if payload.len() % 2 == 1 {
        block.push(0);
    }
    block
}

fn generate_single_psd(
    path: &Path,
    idx: usize,
    width: u32,
    height: u32,
    with_thumb: bool,
    layer_pad_bytes: usize,
) -> Result<u64, String> {
    let f = File::create(path).map_err(|e| e.to_string())?;
    let mut w = BufWriter::with_capacity(256 * 1024, f);

    // 1. PSD Header (26 bytes)
    w.write_all(b"8BPS").map_err(|e| e.to_string())?;
    w.write_all(&1u16.to_be_bytes()).map_err(|e| e.to_string())?; // PSD v1
    w.write_all(&[0u8; 6]).map_err(|e| e.to_string())?;
    w.write_all(&3u16.to_be_bytes()).map_err(|e| e.to_string())?; // 3 channels (RGB)
    w.write_all(&height.to_be_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&width.to_be_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&8u16.to_be_bytes()).map_err(|e| e.to_string())?; // 8-bit
    w.write_all(&3u16.to_be_bytes()).map_err(|e| e.to_string())?; // RGB mode

    // 2. Color Mode Data (empty)
    w.write_all(&0u32.to_be_bytes()).map_err(|e| e.to_string())?;

    // 3. Image Resources
    if with_thumb {
        let res = build_1036_resource_section(idx);
        w.write_all(&(res.len() as u32).to_be_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&res).map_err(|e| e.to_string())?;
    } else {
        w.write_all(&0u32.to_be_bytes()).map_err(|e| e.to_string())?;
    }

    // 4. Layer and Mask Information (realistic multi-MB layer payload)
    w.write_all(&(layer_pad_bytes as u32).to_be_bytes())
        .map_err(|e| e.to_string())?;
    if layer_pad_bytes > 0 {
        let chunk = vec![0u8; 64 * 1024];
        let mut remaining = layer_pad_bytes;
        while remaining > 0 {
            let take = remaining.min(chunk.len());
            w.write_all(&chunk[..take]).map_err(|e| e.to_string())?;
            remaining -= take;
        }
    }

    // 5. Image Data Section (PackBits RLE composite)
    let w_usize = width as usize;
    let h_usize = height as usize;
    let total_rows = h_usize * 3;
    let mut row_buf = vec![0u8; w_usize];
    let mut counts: Vec<u16> = Vec::with_capacity(total_rows);
    let mut encoded_all: Vec<u8> = Vec::with_capacity(w_usize * h_usize);

    let seed_r = ((idx * 37) % 251) as u8;
    let seed_g = ((idx * 73) % 251) as u8;
    let seed_b = ((idx * 113) % 251) as u8;

    // Generate 16 distinct scanline templates per channel to keep generation ultra-fast
    // while still producing realistic PackBits RLE sizes (~8-14 MB per 4000x3000 PSD)
    for ch in 0..3usize {
        let seed = match ch {
            0 => seed_r,
            1 => seed_g,
            _ => seed_b,
        };
        let mut templates: Vec<Vec<u8>> = Vec::with_capacity(32);
        for t in 0..32usize {
            for (x, px) in row_buf.iter_mut().enumerate() {
                // Smooth gradient + fine texture so PackBits produces realistic compressed bytes
                let grad = ((x * 255) / w_usize) as u8;
                let band = (((x / 16) ^ t) & 0x1F) as u8;
                *px = grad.wrapping_add(seed).wrapping_add(band.wrapping_mul(3));
            }
            let mut enc = Vec::with_capacity(w_usize / 2);
            packbits_encode(&row_buf, &mut enc);
            templates.push(enc);
        }
        for y in 0..h_usize {
            let tmpl = &templates[(y / 8) % 32];
            counts.push(tmpl.len() as u16);
            encoded_all.extend_from_slice(tmpl);
        }
    }

    w.write_all(&1u16.to_be_bytes()).map_err(|e| e.to_string())?; // PackBits RLE
    for c in &counts {
        w.write_all(&c.to_be_bytes()).map_err(|e| e.to_string())?;
    }
    w.write_all(&encoded_all).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())?;

    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    Ok(meta.len())
}

#[derive(Serialize)]
struct GenSummary {
    dir: String,
    count: usize,
    width: u32,
    height: u32,
    with_thumb_count: usize,
    without_thumb_count: usize,
    total_bytes: u64,
    avg_mb: f64,
    elapsed_ms: u64,
}

#[derive(Serialize)]
struct NewBenchSummary {
    file_count: usize,
    total_bytes: u64,
    scan_meta_ms: u64,
    cold_thumb_360_ms: u64,
    cold_thumb_360_ok: usize,
    cold_thumb_360_err: usize,
    cold_preview_1920_ms: u64,
    cold_preview_1920_ok: usize,
    cold_preview_1920_err: usize,
    warm_thumb_360_ms: u64,
    warm_thumb_360_ok: usize,
}

fn cmd_generate(args: &[String]) {
    let dir = PathBuf::from(args.get(2).expect("missing output dir"));
    let count: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(100);
    let width: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(4000);
    let height: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(3000);
    let layer_pad_mb: usize = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(4);
    let layer_pad_bytes = layer_pad_mb * 1024 * 1024;

    fs::create_dir_all(&dir).expect("create output dir");
    let started = Instant::now();
    let done = AtomicUsize::new(0);

    let sizes: Vec<u64> = (0..count)
        .into_par_iter()
        .map(|i| {
            let with_thumb = i % 2 == 0;
            let tag = if with_thumb { "thumb" } else { "nothumb" };
            let file_path = dir.join(format!("large_{:03}_{}x{}_{}.psd", i + 1, width, height, tag));
            let sz = generate_single_psd(&file_path, i, width, height, with_thumb, layer_pad_bytes)
                .expect("generate psd");
            let cur = done.fetch_add(1, Ordering::Relaxed) + 1;
            if cur % 20 == 0 || cur == count {
                eprintln!("[gen] 已生成 {cur}/{count} 张大图 PSD...");
            }
            sz
        })
        .collect();

    let total_bytes: u64 = sizes.iter().sum();
    let with_thumb_count = (0..count).filter(|i| i % 2 == 0).count();
    let summary = GenSummary {
        dir: dir.to_string_lossy().into_owned(),
        count,
        width,
        height,
        with_thumb_count,
        without_thumb_count: count - with_thumb_count,
        total_bytes,
        avg_mb: (total_bytes as f64) / (count.max(1) as f64) / (1024.0 * 1024.0),
        elapsed_ms: started.elapsed().as_millis() as u64,
    };
    println!("{}", serde_json::to_string(&summary).unwrap());
}

fn cmd_bench_new(args: &[String]) {
    let dir = PathBuf::from(args.get(2).expect("missing psd dir"));
    let cache_root = args
        .get(3)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("imagetools_bench_cache"));

    let _ = fs::remove_dir_all(&cache_root);
    fs::create_dir_all(&cache_root).expect("create bench cache dir");

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read psd dir")
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("psd"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();

    let total_bytes: u64 = files
        .iter()
        .filter_map(|p| fs::metadata(p).ok().map(|m| m.len()))
        .sum();

    // 1. Parallel directory stat + header-only dimension reading
    let t_scan = Instant::now();
    let _metas: Vec<_> = files
        .par_iter()
        .map(|p| scanner::read_image_metadata(p))
        .collect();
    let scan_meta_ms = t_scan.elapsed().as_millis() as u64;

    let cache = ThumbCache {
        root: cache_root.clone(),
        max_bytes: DEFAULT_MAX_CACHE_BYTES,
    };

    // 2. Cold 360px thumbnails (parallel Rayon)
    let t_thumb = Instant::now();
    let thumb_ok = AtomicUsize::new(0);
    let thumb_err = AtomicUsize::new(0);
    files.par_iter().for_each(|p| {
        match cache.get_or_generate_thumbnail(p, 360) {
            Ok(_) => {
                thumb_ok.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                eprintln!("[bench-new] thumb err {}: {e}", p.display());
                thumb_err.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    let cold_thumb_360_ms = t_thumb.elapsed().as_millis() as u64;

    // 3. Cold 1920px full previews (parallel Rayon)
    let t_prev = Instant::now();
    let prev_ok = AtomicUsize::new(0);
    let prev_err = AtomicUsize::new(0);
    files.par_iter().for_each(|p| {
        match cache.get_or_generate_psd_preview(p, 1920, 1920) {
            Ok(_) => {
                prev_ok.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                eprintln!("[bench-new] preview err {}: {e}", p.display());
                prev_err.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    let cold_preview_1920_ms = t_prev.elapsed().as_millis() as u64;

    // 4. Warm 360px thumbnails (disk cache hit)
    let t_warm = Instant::now();
    let warm_ok = AtomicUsize::new(0);
    files.par_iter().for_each(|p| {
        if cache.get_or_generate_thumbnail(p, 360).is_ok() {
            warm_ok.fetch_add(1, Ordering::Relaxed);
        }
    });
    let warm_thumb_360_ms = t_warm.elapsed().as_millis() as u64;

    let _ = fs::remove_dir_all(&cache_root);

    let summary = NewBenchSummary {
        file_count: files.len(),
        total_bytes,
        scan_meta_ms,
        cold_thumb_360_ms,
        cold_thumb_360_ok: thumb_ok.load(Ordering::Relaxed),
        cold_thumb_360_err: thumb_err.load(Ordering::Relaxed),
        cold_preview_1920_ms,
        cold_preview_1920_ok: prev_ok.load(Ordering::Relaxed),
        cold_preview_1920_err: prev_err.load(Ordering::Relaxed),
        warm_thumb_360_ms,
        warm_thumb_360_ok: warm_ok.load(Ordering::Relaxed),
    };
    println!("{}", serde_json::to_string(&summary).unwrap());
}

fn cmd_to_png(args: &[String]) {
    let src = args.get(2).expect("missing input image path");
    let dst = args.get(3).expect("missing output png path");
    let img = image::ImageReader::open(src)
        .expect("open input image")
        .with_guessed_format()
        .expect("detect image format")
        .decode()
        .expect("decode input image");
    img.to_rgba8()
        .save_with_format(dst, ImageFormat::Png)
        .expect("save png");
    eprintln!("已转换为标准 RGBA PNG: {dst} ({}x{})", img.width(), img.height());
}

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("generate") => cmd_generate(&args),
        Some("bench-new") => cmd_bench_new(&args),
        Some("to-png") => cmd_to_png(&args),
        _ => {
            eprintln!("Usage:");
            eprintln!("  bench_psd generate <dir> [count=100] [width=4000] [height=3000] [layer_pad_mb=4]");
            eprintln!("  bench_psd bench-new <dir> [cache_dir]");
            eprintln!("  bench_psd to-png <input_image> <output_png>");
            std::process::exit(1);
        }
    }
}

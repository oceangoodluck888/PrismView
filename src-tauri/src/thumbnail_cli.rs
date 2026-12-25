use crate::psd;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageEncoder, ImageReader};
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::Path;

/// Maximum non-PSD file size loaded into memory for desktop thumbnail generation (128 MB).
/// PSD/PSB files use streaming O(1) seek and work even for multi-GB files.
const MAX_STANDARD_IMAGE_BYTES: u64 = 128 * 1024 * 1024;

/// Normalizes a CLI file path or `file://` URI into a local filesystem path string.
/// Preserves the leading `/` on Unix (`file:///home/a.psd` -> `/home/a.psd`) and strips the
/// extra slash before drive letters on Windows (`file:///C:/a.psd` -> `C:/a.psd`).
pub fn normalize_file_arg(raw: &str) -> String {
    let cleaned = raw.trim().trim_matches('"');
    if let Some(rest) = cleaned.strip_prefix("file://") {
        let after_host = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = urlencoding::decode(after_host)
            .map(|s| s.into_owned())
            .unwrap_or_else(|_| after_host.to_string());
        #[cfg(windows)]
        {
            if decoded.len() >= 3
                && decoded.starts_with('/')
                && decoded.as_bytes()[2] == b':'
            {
                return decoded[1..].to_string();
            }
        }
        return decoded;
    }
    cleaned.to_string()
}

fn is_psd_magic_or_ext(path: &Path) -> bool {
    if let Ok(mut f) = File::open(path) {
        let mut magic = [0u8; 4];
        if f.read_exact(&mut magic).is_ok() {
            return &magic == b"8BPS";
        }
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("psd") || e.eq_ignore_ascii_case("psb"))
        .unwrap_or(false)
}

fn decode_thumbnail_image(path: &Path, max_dim: u32) -> Result<DynamicImage, String> {
    let target = max_dim.clamp(32, 1024);

    if is_psd_magic_or_ext(path) {
        return psd::render_psd_thumbnail_image(path, target);
    }

    let meta = fs::metadata(path).map_err(|e| format!("无法访问文件: {e}"))?;
    if meta.len() > MAX_STANDARD_IMAGE_BYTES {
        return Err("图片过大，跳过缩略图生成".into());
    }

    let bytes = fs::read(path).map_err(|e| format!("读取图片失败: {e}"))?;
    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| format!("识别图片格式失败: {e}"))?;
    let img = reader
        .decode()
        .or_else(|_| image::open(path))
        .map_err(|e| format!("解码图片失败: {e}"))?;

    if img.width() > target || img.height() > target {
        Ok(img.resize(target, target, FilterType::Triangle))
    } else {
        Ok(img)
    }
}

fn encode_thumbnail_png(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let encoder = PngEncoder::new_with_quality(
        &mut out,
        CompressionType::Fast,
        PngFilterType::Adaptive,
    );
    if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        encoder
            .write_image(rgba.as_raw(), rgba.width(), rgba.height(), ColorType::Rgba8.into())
            .map_err(|e| format!("编码 PNG 缩略图失败: {e}"))?;
    } else {
        let rgb = img.to_rgb8();
        encoder
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8.into())
            .map_err(|e| format!("编码 PNG 缩略图失败: {e}"))?;
    }
    Ok(out)
}

/// Generates a Freedesktop-compliant PNG thumbnail of `input` into `output`,
/// fitting proportionally within `max_dim x max_dim`.
pub fn generate_thumbnail_png(input: &Path, output: &Path, max_dim: u32) -> Result<(), String> {
    let img = decode_thumbnail_image(input, max_dim)?;
    let png = encode_thumbnail_png(&img)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    // Write directly rather than temp+rename so GNOME's bwrap single-file bind mounts work reliably.
    fs::write(output, &png).map_err(|e| format!("写入缩略图失败: {e}"))
}

struct ParsedThumbArgs {
    size: u32,
    input: String,
    output: String,
}

fn parse_thumbnail_args(args: &[String]) -> Option<Result<ParsedThumbArgs, String>> {
    // Supported forms:
    //   prismview --thumbnail <size> <input> <output>
    //   prismview --thumbnail -s <size> <input> <output>
    //   prismview --thumbnail --size <size> <input> <output>
    let flag_pos = args.iter().position(|a| a == "--thumbnail")?;
    let tail = &args[flag_pos + 1..];

    let (size_str, input_str, output_str) = match tail {
        [flag, s, i, o, ..] if flag == "-s" || flag == "--size" => (s, i, o),
        [s, i, o, ..] => (s, i, o),
        _ => {
            return Some(Err(
                "用法: prismview --thumbnail <size> <input> <output>".into(),
            ));
        }
    };

    let size = match size_str.parse::<u32>() {
        Ok(n) if n > 0 => n.clamp(32, 1024),
        _ => return Some(Err(format!("无效缩略图尺寸: {size_str}"))),
    };

    let input = normalize_file_arg(input_str);
    let output = normalize_file_arg(output_str);
    if input.is_empty() || output.is_empty() {
        return Some(Err("输入或输出路径为空".into()));
    }

    Some(Ok(ParsedThumbArgs {
        size,
        input,
        output,
    }))
}

pub fn try_run_from_args(args: &[String]) -> Option<i32> {
    let parsed = parse_thumbnail_args(args)?;
    match parsed {
        Ok(cmd) => match generate_thumbnail_png(
            Path::new(&cmd.input),
            Path::new(&cmd.output),
            cmd.size,
        ) {
            Ok(()) => Some(0),
            Err(err) => {
                eprintln!("[prismview-thumbnailer] {err}");
                Some(1)
            }
        },
        Err(err) => {
            eprintln!("[prismview-thumbnailer] {err}");
            Some(2)
        }
    }
}

/// Entry point invoked at the start of `main()` before GUI/Tauri initialization.
/// Returns `Some(exit_code)` when `--thumbnail` was requested, or `None` for normal GUI launch.
pub fn try_run_cli_thumbnailer() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    try_run_from_args(&args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};

    #[test]
    fn test_normalize_file_arg_uri_and_plain() {
        let plain = normalize_file_arg("  \"/home/user/pic.psd\" ");
        assert_eq!(plain, "/home/user/pic.psd");

        #[cfg(not(windows))]
        {
            assert_eq!(
                normalize_file_arg("file:///home/user/my%20art.psd"),
                "/home/user/my art.psd"
            );
            assert_eq!(
                normalize_file_arg("file://localhost/tmp/test.png"),
                "/tmp/test.png"
            );
        }

        #[cfg(windows)]
        {
            assert_eq!(
                normalize_file_arg("file:///C:/Users/demo/my%20art.psd"),
                "C:/Users/demo/my art.psd"
            );
            assert_eq!(
                normalize_file_arg("file://localhost/D:/pics/a.png"),
                "D:/pics/a.png"
            );
        }
    }

    #[test]
    fn test_cli_thumbnailer_generates_valid_png_and_handles_misnamed_file() {
        let tmp = std::env::temp_dir().join(format!(
            "prismview_thumb_cli_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&tmp);

        // Save a JPEG stream with a misleading `.png` extension to verify magic-byte detection
        let src_path = tmp.join("misnamed.png");
        let out_path = tmp.join("out_thumb.png");

        let mut img = RgbaImage::new(600, 300);
        for y in 0..300 {
            for x in 0..600 {
                img.put_pixel(x, y, Rgba([(x % 256) as u8, (y % 256) as u8, 180, 255]));
            }
        }
        DynamicImage::ImageRgba8(img)
            .to_rgb8()
            .save_with_format(&src_path, ImageFormat::Jpeg)
            .expect("save misnamed jpg");

        let args = vec![
            "prismview".into(),
            "--thumbnail".into(),
            "256".into(),
            src_path.to_string_lossy().into_owned(),
            out_path.to_string_lossy().into_owned(),
        ];
        assert_eq!(try_run_from_args(&args), Some(0));

        let out_bytes = fs::read(&out_path).expect("read output png");
        assert!(out_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = image::load_from_memory_with_format(&out_bytes, ImageFormat::Png)
            .expect("decode output png");
        assert_eq!(decoded.width(), 256);
        assert_eq!(decoded.height(), 128);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cli_thumbnailer_ignores_normal_launch() {
        let args = vec!["prismview".into(), "/tmp/photo.psd".into()];
        assert_eq!(try_run_from_args(&args), None);
    }
}

#![cfg(windows)]

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOINTERFACE,
    E_POINTER, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{
    IClassFactory, IClassFactory_Impl, IStream, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithStream, IInitializeWithStream_Impl,
};
use windows::Win32::UI::Shell::{
    IThumbnailProvider, IThumbnailProvider_Impl, WTSAT_ARGB, WTSAT_RGB, WTS_ALPHATYPE,
};
use windows_core::{implement, IUnknown, Interface, Ref, Result, GUID, HRESULT};

/// Unique COM CLSID for PrismView PSD Thumbnail Provider:
/// {B7E84A21-6C4E-4D9F-9B3A-51E2C8A7F104}
pub const CLSID_PRISMVIEW_PSD_THUMB: GUID = GUID::from_u128(0xB7E84A21_6C4E_4D9F_9B3A_51E2C8A7F104);

static ACTIVE_OBJECTS: AtomicUsize = AtomicUsize::new(0);

// ============================================================================
// IStream -> Read + Seek adapter (never loads entire PSD into RAM!)
// ============================================================================
struct ComStreamReader {
    stream: IStream,
    size: u64,
    pos: u64,
}

impl ComStreamReader {
    fn new(stream: IStream) -> std::result::Result<Self, String> {
        let mut end_pos = 0u64;
        unsafe {
            stream
                .Seek(0, STREAM_SEEK_END, Some(&mut end_pos))
                .map_err(|e| e.to_string())?;
            stream
                .Seek(0, STREAM_SEEK_SET, None)
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            stream,
            size: end_pos,
            pos: 0,
        })
    }
}

impl Read for ComStreamReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut bytes_read = 0u32;
        let to_read = buf.len().min(u32::MAX as usize) as u32;
        let hr = unsafe {
            self.stream
                .Read(buf.as_mut_ptr() as *mut c_void, to_read, Some(&mut bytes_read))
        };
        if hr.is_err() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("IStream::Read failed: {hr:?}"),
            ));
        }
        self.pos = self.pos.saturating_add(bytes_read as u64);
        Ok(bytes_read as usize)
    }
}

impl Seek for ComStreamReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let (origin, offset) = match pos {
            SeekFrom::Start(n) => (STREAM_SEEK_SET, n as i64),
            SeekFrom::Current(n) => (STREAM_SEEK_CUR, n),
            SeekFrom::End(n) => (STREAM_SEEK_END, n),
        };
        let mut new_pos = 0u64;
        unsafe {
            self.stream
                .Seek(offset, origin, Some(&mut new_pos))
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        }
        self.pos = new_pos;
        Ok(new_pos)
    }
}

// ============================================================================
// Lightweight streaming PSD thumbnail decoder (1036/1033 JPEG + fast RLE/RAW)
// ============================================================================
fn read_u16_be<R: Read>(r: &mut R) -> std::result::Result<u16, String> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u16::from_be_bytes(b))
}

fn read_u32_be<R: Read>(r: &mut R) -> std::result::Result<u32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u32::from_be_bytes(b))
}

fn read_u64_be<R: Read>(r: &mut R) -> std::result::Result<u64, String> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u64::from_be_bytes(b))
}

fn decode_packbits_row(src: &[u8], dst: &mut [u8]) {
    let mut s = 0usize;
    let mut d = 0usize;
    let slen = src.len();
    let dlen = dst.len();
    while s < slen && d < dlen {
        let ctrl = src[s] as i8;
        s += 1;
        if ctrl >= 0 {
            let count = (ctrl as usize) + 1;
            let copy_len = count.min(slen - s).min(dlen - d);
            dst[d..d + copy_len].copy_from_slice(&src[s..s + copy_len]);
            s += copy_len;
            d += copy_len;
        } else if ctrl != -128 {
            if s >= slen {
                break;
            }
            let count = (1 - ctrl as i32) as usize;
            let fill_len = count.min(dlen - d);
            dst[d..d + fill_len].fill(src[s]);
            s += 1;
            d += fill_len;
        }
    }
    if d < dlen {
        dst[d..dlen].fill(0);
    }
}

#[inline(always)]
fn sample8(row: &[u8], x: usize, is_16: bool) -> u8 {
    if is_16 {
        row[x * 2]
    } else {
        row[x]
    }
}

#[inline(always)]
fn unmatte_white(c: u8, a: u8) -> u8 {
    if a == 255 {
        c
    } else if a == 0 {
        0
    } else {
        let a32 = a as i32;
        let num = (c as i32) * 255 - (255 - a32) * 255 + (a32 >> 1);
        (num / a32).clamp(0, 255) as u8
    }
}

fn find_embedded_thumb(buf: &[u8]) -> Option<(u16, usize, usize)> {
    let mut pos = 0usize;
    let mut best: Option<(u16, usize, usize)> = None;
    while pos + 12 <= buf.len() {
        if &buf[pos..pos + 4] != b"8BIM" {
            break;
        }
        let id = u16::from_be_bytes([buf[pos + 4], buf[pos + 5]]);
        let name_len = buf[pos + 6] as usize;
        let mut name_size = 1 + name_len;
        if name_size & 1 != 0 {
            name_size += 1;
        }
        let size_off = pos + 6 + name_size;
        if size_off + 4 > buf.len() {
            break;
        }
        let data_size = u32::from_be_bytes([
            buf[size_off],
            buf[size_off + 1],
            buf[size_off + 2],
            buf[size_off + 3],
        ]) as usize;
        let data_off = size_off + 4;
        let padded = data_size + (data_size & 1);
        let next = data_off + padded;
        if next > buf.len() {
            break;
        }
        if (id == 1033 || id == 1036) && data_size >= 28 {
            let format = u32::from_be_bytes([
                buf[data_off],
                buf[data_off + 1],
                buf[data_off + 2],
                buf[data_off + 3],
            ]);
            let jpeg_size = u32::from_be_bytes([
                buf[data_off + 20],
                buf[data_off + 21],
                buf[data_off + 22],
                buf[data_off + 23],
            ]) as usize;
            let jpeg_off = data_off + 28;
            if format == 1
                && jpeg_size >= 2
                && jpeg_size <= data_size - 28
                && buf[jpeg_off] == 0xFF
                && buf[jpeg_off + 1] == 0xD8
            {
                if best.is_none() || id == 1036 {
                    best = Some((id, jpeg_off, jpeg_size));
                }
            }
        }
        pos = next;
    }
    best
}

/// Maximum file size (128 MB) read into memory for non-PSD formats (PNG/JPG/WebP/GIF/BMP/TIFF).
/// PSD/PSB files use streaming O(1) seek and work even for multi-GB files.
const MAX_STANDARD_IMAGE_BYTES: u64 = 128 * 1024 * 1024;

fn decode_thumbnail_from_stream(
    reader: &mut ComStreamReader,
    max_dim: u32,
) -> std::result::Result<DynamicImage, String> {
    let target = max_dim.clamp(32, 1024);
    let file_size = reader.size;
    if file_size < 4 {
        return Err("empty stream".into());
    }

    reader.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 4];
    reader.read_exact(&mut magic).map_err(|e| e.to_string())?;

    if &magic == b"8BPS" {
        return decode_psd_thumbnail_from_stream(reader, target);
    }

    if file_size > MAX_STANDARD_IMAGE_BYTES {
        return Err("image too large for thumbnail".into());
    }

    reader.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(file_size as usize);
    reader.read_to_end(&mut buf).map_err(|e| e.to_string())?;

    // Guess format from actual file magic bytes so even misnamed files (e.g. WebP saved as .png) render cleanly!
    let img = image::load_from_memory(&buf).map_err(|e| e.to_string())?;
    if img.width() > target || img.height() > target {
        Ok(img.resize(target, target, FilterType::Triangle))
    } else {
        Ok(img)
    }
}

fn decode_psd_thumbnail_from_stream(
    reader: &mut ComStreamReader,
    max_dim: u32,
) -> std::result::Result<DynamicImage, String> {
    let target = max_dim.clamp(32, 1024);
    let file_size = reader.size;
    if file_size < 26 {
        return Err("truncated psd".into());
    }

    reader.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut header = [0u8; 26];
    reader.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header[0..4] != b"8BPS" {
        return Err("not a psd".into());
    }
    let version = u16::from_be_bytes([header[4], header[5]]);
    if version != 1 && version != 2 {
        return Err("unsupported version".into());
    }

    let channels = u16::from_be_bytes([header[12], header[13]]);
    let height = u32::from_be_bytes([header[14], header[15], header[16], header[17]]);
    let width = u32::from_be_bytes([header[18], header[19], header[20], header[21]]);
    let depth = u16::from_be_bytes([header[22], header[23]]);
    let color_mode = u16::from_be_bytes([header[24], header[25]]);

    if width == 0 || height == 0 || channels == 0 || channels > 56 {
        return Err("invalid psd dimensions".into());
    }

    // 1. Color mode data
    let color_len = read_u32_be(reader)? as u64;
    let indexed_palette = if color_mode == 2 && color_len == 768 {
        let mut pal = vec![0u8; 768];
        reader.read_exact(&mut pal).map_err(|e| e.to_string())?;
        Some(pal)
    } else {
        reader
            .seek(SeekFrom::Current(color_len as i64))
            .map_err(|e| e.to_string())?;
        None
    };

    // 2. Image Resources — try 1036/1033 embedded JPEG first (< 2ms!)
    let res_len = read_u32_be(reader)? as u64;
    let res_start = reader.pos;
    if res_len > 0 && res_len <= 16 * 1024 * 1024 && res_start + res_len <= file_size {
        let mut res_buf = vec![0u8; res_len as usize];
        if reader.read_exact(&mut res_buf).is_ok() {
            if let Some((res_id, off, len)) = find_embedded_thumb(&res_buf) {
                if let Ok(img) =
                    image::load_from_memory_with_format(&res_buf[off..off + len], ImageFormat::Jpeg)
                {
                    let img = if res_id == 1033 {
                        let mut rgb = img.to_rgb8();
                        for px in rgb.pixels_mut() {
                            px.0.swap(0, 2);
                        }
                        DynamicImage::ImageRgb8(rgb)
                    } else {
                        img
                    };
                    // Use embedded thumb directly if it's reasonably sharp for the requested size
                    let longest = img.width().max(img.height());
                    if longest >= target.min(160) {
                        return Ok(if img.width() > target || img.height() > target {
                            img.resize(target, target, FilterType::Triangle)
                        } else {
                            img
                        });
                    }
                }
            }
        }
    }
    reader
        .seek(SeekFrom::Start(res_start + res_len))
        .map_err(|e| e.to_string())?;

    // 3. Layer & Mask section — peek negative layer count, then O(1) seek past all layers
    let layer_len = if version == 2 {
        read_u64_be(reader)?
    } else {
        read_u32_be(reader)? as u64
    };
    let layer_start = reader.pos;
    let after_layers = layer_start.saturating_add(layer_len);
    let mut has_alpha = false;
    let info_len_bytes = if version == 2 { 8u64 } else { 4u64 };
    if layer_len >= info_len_bytes + 2 && layer_start + info_len_bytes + 2 <= file_size {
        let layer_info_len = if version == 2 {
            read_u64_be(reader).unwrap_or(0)
        } else {
            read_u32_be(reader).unwrap_or(0) as u64
        };
        if layer_info_len >= 2 {
            if let Ok(raw_count) = read_u16_be(reader) {
                if (raw_count as i16) < 0 {
                    has_alpha = true;
                }
            }
        }
    }

    if after_layers + 2 > file_size {
        return Err("no composite image data".into());
    }
    reader
        .seek(SeekFrom::Start(after_layers))
        .map_err(|e| e.to_string())?;
    let compression = read_u16_be(reader)?;
    let image_data_offset = after_layers + 2;

    if (compression != 0 && compression != 1) || (depth != 8 && depth != 16) {
        return Err("unsupported compression or depth".into());
    }

    let used_channels: usize = match color_mode {
        1 => {
            if has_alpha && channels >= 2 {
                2
            } else {
                1
            }
        }
        2 => {
            if depth == 8 && indexed_palette.is_some() {
                1
            } else {
                return Err("unsupported indexed".into());
            }
        }
        3 => {
            if channels < 3 {
                return Err("rgb channels < 3".into());
            }
            if has_alpha && channels >= 4 {
                4
            } else {
                3
            }
        }
        4 => {
            if channels < 4 {
                return Err("cmyk channels < 4".into());
            }
            if has_alpha && channels >= 5 {
                5
            } else {
                4
            }
        }
        _ => return Err("unsupported color mode".into()),
    };

    let outputs_alpha = match color_mode {
        1 => used_channels >= 2,
        3 => used_channels >= 4,
        4 => used_channels >= 5,
        _ => false,
    };

    let h = height as usize;
    let w = width as usize;
    let bps = (depth / 8) as usize;
    let row_bytes = w * bps;
    let is_16 = depth == 16;

    // Build RLE row offset table for needed channels if compression == 1
    let mut rows: Vec<(u64, u32)> = Vec::new();
    if compression == 1 {
        let total_rows = (channels as usize).checked_mul(h).ok_or("overflow")?;
        let entry_bytes = if version == 2 { 4usize } else { 2usize };
        let table_bytes = total_rows.checked_mul(entry_bytes).ok_or("overflow")?;
        if image_data_offset + table_bytes as u64 > file_size {
            return Err("rle table truncated".into());
        }
        let mut table = vec![0u8; table_bytes];
        reader.read_exact(&mut table).map_err(|e| e.to_string())?;
        rows.resize(used_channels * h, (0, 0));
        let mut off = image_data_offset + table_bytes as u64;
        for i in 0..total_rows {
            let len = if entry_bytes == 4 {
                u32::from_be_bytes([
                    table[i * 4],
                    table[i * 4 + 1],
                    table[i * 4 + 2],
                    table[i * 4 + 3],
                ])
            } else {
                u16::from_be_bytes([table[i * 2], table[i * 2 + 1]]) as u32
            };
            let next = off + len as u64;
            if next > file_size {
                return Err("rle data out of range".into());
            }
            let ch = i / h;
            let y = i % h;
            if ch < used_channels {
                rows[ch * h + y] = (off, len);
            }
            off = next;
        }
    }

    let scale = (target as f64 / width as f64)
        .min(target as f64 / height as f64)
        .min(1.0);
    let out_w = ((width as f64 * scale).round() as u32).max(1);
    let out_h = ((height as f64 * scale).round() as u32).max(1);

    let x_indices: Vec<usize> = (0..out_w)
        .map(|x| ((((x as f64 + 0.5) * width as f64) / out_w as f64) as usize).min(w - 1))
        .collect();

    let mut ch_rows = vec![vec![0u8; row_bytes]; used_channels];
    let mut scratch = Vec::with_capacity(row_bytes * 2);

    let read_line = |reader: &mut ComStreamReader,
                     sy: usize,
                     ch_rows: &mut [Vec<u8>],
                     scratch: &mut Vec<u8>|
     -> std::result::Result<(), String> {
        for ch in 0..used_channels {
            if compression == 0 {
                let off = image_data_offset
                    + ((ch as u64 * h as u64 + sy as u64) * row_bytes as u64);
                reader.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
                reader
                    .read_exact(&mut ch_rows[ch])
                    .map_err(|e| e.to_string())?;
            } else {
                let (off, len) = rows[ch * h + sy];
                scratch.resize(len as usize, 0);
                reader.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
                reader.read_exact(scratch).map_err(|e| e.to_string())?;
                decode_packbits_row(scratch, &mut ch_rows[ch]);
            }
        }
        Ok(())
    };

    if outputs_alpha {
        let mut out = RgbaImage::new(out_w, out_h);
        let raw = out.as_mut();
        for y in 0..out_h {
            let sy = ((((y as f64 + 0.5) * height as f64) / out_h as f64) as usize).min(h - 1);
            read_line(reader, sy, &mut ch_rows, &mut scratch)?;
            let row_off = (y as usize) * (out_w as usize) * 4;
            for (dx, &sx) in x_indices.iter().enumerate() {
                let (r, g, b, a) = match color_mode {
                    3 => {
                        let a = sample8(&ch_rows[3], sx, is_16);
                        (
                            unmatte_white(sample8(&ch_rows[0], sx, is_16), a),
                            unmatte_white(sample8(&ch_rows[1], sx, is_16), a),
                            unmatte_white(sample8(&ch_rows[2], sx, is_16), a),
                            a,
                        )
                    }
                    4 => {
                        let c = sample8(&ch_rows[0], sx, is_16) as u32;
                        let m = sample8(&ch_rows[1], sx, is_16) as u32;
                        let yv = sample8(&ch_rows[2], sx, is_16) as u32;
                        let k = sample8(&ch_rows[3], sx, is_16) as u32;
                        let a = sample8(&ch_rows[4], sx, is_16);
                        (
                            unmatte_white(((c * k + 127) / 255) as u8, a),
                            unmatte_white(((m * k + 127) / 255) as u8, a),
                            unmatte_white(((yv * k + 127) / 255) as u8, a),
                            a,
                        )
                    }
                    1 => {
                        let a = sample8(&ch_rows[1], sx, is_16);
                        let g = unmatte_white(sample8(&ch_rows[0], sx, is_16), a);
                        (g, g, g, a)
                    }
                    _ => (0, 0, 0, 255),
                };
                let p = row_off + dx * 4;
                raw[p] = r;
                raw[p + 1] = g;
                raw[p + 2] = b;
                raw[p + 3] = a;
            }
        }
        Ok(DynamicImage::ImageRgba8(out))
    } else {
        let mut out = RgbImage::new(out_w, out_h);
        let raw = out.as_mut();
        for y in 0..out_h {
            let sy = ((((y as f64 + 0.5) * height as f64) / out_h as f64) as usize).min(h - 1);
            read_line(reader, sy, &mut ch_rows, &mut scratch)?;
            let row_off = (y as usize) * (out_w as usize) * 3;
            for (dx, &sx) in x_indices.iter().enumerate() {
                let (r, g, b) = match color_mode {
                    3 => (
                        sample8(&ch_rows[0], sx, is_16),
                        sample8(&ch_rows[1], sx, is_16),
                        sample8(&ch_rows[2], sx, is_16),
                    ),
                    4 => {
                        let c = sample8(&ch_rows[0], sx, is_16) as u32;
                        let m = sample8(&ch_rows[1], sx, is_16) as u32;
                        let yv = sample8(&ch_rows[2], sx, is_16) as u32;
                        let k = sample8(&ch_rows[3], sx, is_16) as u32;
                        (
                            ((c * k + 127) / 255) as u8,
                            ((m * k + 127) / 255) as u8,
                            ((yv * k + 127) / 255) as u8,
                        )
                    }
                    1 => {
                        let g = sample8(&ch_rows[0], sx, is_16);
                        (g, g, g)
                    }
                    2 => {
                        let pal = indexed_palette.as_deref().unwrap();
                        let ci = ch_rows[0][sx] as usize;
                        (pal[ci], pal[256 + ci], pal[512 + ci])
                    }
                    _ => (0, 0, 0),
                };
                let p = row_off + dx * 3;
                raw[p] = r;
                raw[p + 1] = g;
                raw[p + 2] = b;
            }
        }
        Ok(DynamicImage::ImageRgb8(out))
    }
}

fn image_to_hbitmap(img: &DynamicImage) -> std::result::Result<(HBITMAP, WTS_ALPHATYPE), String> {
    let w = img.width();
    let h = img.height();
    let has_alpha = img.color().has_alpha();

    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: -(h as i32), // top-down DIB
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let hbmp = unsafe {
        CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            .map_err(|e| format!("CreateDIBSection failed: {e}"))?
    };
    if bits_ptr.is_null() {
        return Err("CreateDIBSection returned null buffer".into());
    }

    let pixel_count = (w as usize) * (h as usize);
    let dst = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u8, pixel_count * 4) };

    if has_alpha {
        let rgba = img.to_rgba8();
        let src = rgba.as_raw();
        for i in 0..pixel_count {
            let s = i * 4;
            let a = src[s + 3] as u32;
            // Windows Explorer expects premultiplied BGRA for WTSAT_ARGB
            dst[s] = ((src[s + 2] as u32 * a + 127) / 255) as u8; // B
            dst[s + 1] = ((src[s + 1] as u32 * a + 127) / 255) as u8; // G
            dst[s + 2] = ((src[s] as u32 * a + 127) / 255) as u8; // R
            dst[s + 3] = a as u8;
        }
        Ok((hbmp, WTSAT_ARGB))
    } else {
        let rgb = img.to_rgb8();
        let src = rgb.as_raw();
        for i in 0..pixel_count {
            let s = i * 3;
            let d = i * 4;
            dst[d] = src[s + 2]; // B
            dst[d + 1] = src[s + 1]; // G
            dst[d + 2] = src[s]; // R
            dst[d + 3] = 255;
        }
        Ok((hbmp, WTSAT_RGB))
    }
}

// ============================================================================
// COM Objects: PsdThumbnailProvider + ClassFactory
// ============================================================================
#[implement(IInitializeWithStream, IThumbnailProvider)]
struct PsdThumbnailProvider {
    stream: Mutex<Option<IStream>>,
}

impl PsdThumbnailProvider {
    fn new() -> Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        Self {
            stream: Mutex::new(None),
        }
    }
}

impl Drop for PsdThumbnailProvider {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl IInitializeWithStream_Impl for PsdThumbnailProvider_Impl {
    fn Initialize(&self, pstream: Ref<'_, IStream>, _grfmode: u32) -> Result<()> {
        let stream = pstream.ok()?.clone();
        let mut guard = self.stream.lock().map_err(|_| E_FAIL)?;
        *guard = Some(stream);
        Ok(())
    }
}

impl IThumbnailProvider_Impl for PsdThumbnailProvider_Impl {
    fn GetThumbnail(
        &self,
        cx: u32,
        phbmp: *mut HBITMAP,
        pdwalpha: *mut WTS_ALPHATYPE,
    ) -> Result<()> {
        if phbmp.is_null() || pdwalpha.is_null() {
            return Err(E_POINTER.into());
        }
        let stream = {
            let guard = self.stream.lock().map_err(|_| E_FAIL)?;
            guard.clone().ok_or(E_FAIL)?
        };

        let mut reader = ComStreamReader::new(stream).map_err(|_| E_FAIL)?;
        let img = decode_thumbnail_from_stream(&mut reader, cx).map_err(|_| E_FAIL)?;
        let (hbmp, alpha) = image_to_hbitmap(&img).map_err(|_| E_FAIL)?;

        unsafe {
            *phbmp = hbmp;
            *pdwalpha = alpha;
        }
        Ok(())
    }
}

#[implement(IClassFactory)]
struct PsdThumbClassFactory;

impl PsdThumbClassFactory {
    fn new() -> Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for PsdThumbClassFactory {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl IClassFactory_Impl for PsdThumbClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<'_, IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        if ppvobject.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *ppvobject = std::ptr::null_mut();
        }
        if punkouter.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let provider: IThumbnailProvider = PsdThumbnailProvider::new().into();
        let hr = unsafe { provider.query(riid, ppvobject) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(hr.into())
        }
    }

    fn LockServer(&self, flock: windows_core::BOOL) -> Result<()> {
        if flock.as_bool() {
            ACTIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        } else {
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

// ============================================================================
// Standard In-Process COM DLL Exports
// ============================================================================
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if rclsid.is_null() || riid.is_null() {
        return E_INVALIDARG;
    }
    if *rclsid != CLSID_PRISMVIEW_PSD_THUMB {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = PsdThumbClassFactory::new().into();
    let hr = factory.query(riid, ppv);
    if hr.is_ok() {
        S_OK
    } else {
        E_NOINTERFACE
    }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

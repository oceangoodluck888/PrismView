use crate::models::PsdInfo;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageEncoder, ImageFormat, RgbImage, RgbaImage};
use parking_lot::Mutex;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

/// PSDs up to 80 MP (e.g. 10000x8000) are decoded in parallel into RAM LRU for instant 1:1 tiling.
/// Larger PSDs (> 80 MP) stream rows on demand using a cached RLE index.
const MAX_FULL_DECODE_PIXELS: u64 = 80_000_000;
const MAX_COMPOSITE_CACHE_BYTES: usize = 384 * 1024 * 1024; // 384 MB
const MAX_COMPOSITE_CACHE_ENTRIES: usize = 4;
const MAX_INDEX_CACHE_ENTRIES: usize = 8;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct EmbeddedThumbnail {
    pub resource_id: u16,
    pub width: u32,
    pub height: u32,
    pub jpeg_offset: u64,
    pub jpeg_size: u32,
}

#[derive(Debug, Clone, Copy)]
struct RowSpan {
    offset: u64,
    length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PsdFileKey {
    path_lower: String,
    size: u64,
    mtime_ms: u128,
}

impl PsdFileKey {
    fn from_path(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("无法访问 PSD 文件: {e}"))?;
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        Ok(Self {
            path_lower: path.to_string_lossy().to_lowercase(),
            size: meta.len(),
            mtime_ms,
        })
    }
}

/// Cached decoded full-resolution composite image in RAM.
#[derive(Clone)]
pub enum DecodedComposite {
    Rgb(RgbImage),
    Rgba(RgbaImage),
}

impl DecodedComposite {
    pub fn width(&self) -> u32 {
        match self {
            Self::Rgb(i) => i.width(),
            Self::Rgba(i) => i.width(),
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            Self::Rgb(i) => i.height(),
            Self::Rgba(i) => i.height(),
        }
    }

    pub fn has_alpha(&self) -> bool {
        matches!(self, Self::Rgba(_))
    }

    fn approx_bytes(&self) -> usize {
        match self {
            Self::Rgb(i) => i.as_raw().len(),
            Self::Rgba(i) => i.as_raw().len(),
        }
    }

    fn crop_region(&self, x: u32, y: u32, w: u32, h: u32) -> DynamicImage {
        let cw = w.min(self.width().saturating_sub(x)).max(1);
        let ch = h.min(self.height().saturating_sub(y)).max(1);
        match self {
            Self::Rgb(src) => {
                let src_w = src.width() as usize;
                let src_raw = src.as_raw();
                let mut out = RgbImage::new(cw, ch);
                let out_raw = out.as_mut();
                let row_bytes = (cw as usize) * 3;
                let x_off = (x as usize) * 3;
                for dy in 0..ch as usize {
                    let s = ((y as usize + dy) * src_w) * 3 + x_off;
                    let d = dy * row_bytes;
                    out_raw[d..d + row_bytes].copy_from_slice(&src_raw[s..s + row_bytes]);
                }
                DynamicImage::ImageRgb8(out)
            }
            Self::Rgba(src) => {
                let src_w = src.width() as usize;
                let src_raw = src.as_raw();
                let mut out = RgbaImage::new(cw, ch);
                let out_raw = out.as_mut();
                let row_bytes = (cw as usize) * 4;
                let x_off = (x as usize) * 4;
                for dy in 0..ch as usize {
                    let s = ((y as usize + dy) * src_w) * 4 + x_off;
                    let d = dy * row_bytes;
                    out_raw[d..d + row_bytes].copy_from_slice(&src_raw[s..s + row_bytes]);
                }
                DynamicImage::ImageRgba8(out)
            }
        }
    }

    fn to_resized(&self, out_w: u32, out_h: u32) -> DynamicImage {
        match self {
            Self::Rgb(img) => {
                if img.width() == out_w && img.height() == out_h {
                    DynamicImage::ImageRgb8(img.clone())
                } else {
                    DynamicImage::ImageRgb8(parallel_area_resize_rgb(img, out_w, out_h))
                }
            }
            Self::Rgba(img) => {
                if img.width() == out_w && img.height() == out_h {
                    DynamicImage::ImageRgba8(img.clone())
                } else {
                    DynamicImage::ImageRgba8(parallel_area_resize_rgba(img, out_w, out_h))
                }
            }
        }
    }
}

struct CacheEntry {
    key: PsdFileKey,
    image: Arc<DecodedComposite>,
    bytes: usize,
    tick: u64,
}

struct CompositeLruCache {
    entries: Vec<CacheEntry>,
    total_bytes: usize,
    tick: u64,
}

impl CompositeLruCache {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            total_bytes: 0,
            tick: 0,
        }
    }

    fn get(&mut self, key: &PsdFileKey) -> Option<Arc<DecodedComposite>> {
        self.tick += 1;
        let tick = self.tick;
        for entry in &mut self.entries {
            if &entry.key == key {
                entry.tick = tick;
                return Some(Arc::clone(&entry.image));
            }
        }
        None
    }

    fn insert(&mut self, key: PsdFileKey, image: Arc<DecodedComposite>) {
        let bytes = image.approx_bytes();
        if bytes > MAX_COMPOSITE_CACHE_BYTES {
            return;
        }
        self.tick += 1;
        let tick = self.tick;

        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            self.total_bytes = self.total_bytes.saturating_sub(self.entries[pos].bytes);
            self.entries.remove(pos);
        }

        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_COMPOSITE_CACHE_ENTRIES
                || self.total_bytes + bytes > MAX_COMPOSITE_CACHE_BYTES)
        {
            if let Some((min_idx, _)) = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.tick)
            {
                let removed = self.entries.remove(min_idx);
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            } else {
                break;
            }
        }

        self.total_bytes += bytes;
        self.entries.push(CacheEntry {
            key,
            image,
            bytes,
            tick,
        });
    }
}

/// Shared parsed PSD header + RLE index (for > 80 MP mega-PSDs that shouldn't live uncompressed in RAM)
#[derive(Clone)]
struct PsdIndex {
    file_size: u64,
    width: u32,
    height: u32,
    depth: u16,
    color_mode: u16,
    compression: u16,
    image_data_offset: u64,
    indexed_palette: Option<Vec<u8>>,
    /// Row spans for `used_channels * height` when compression == 1
    rows: Vec<RowSpan>,
    used_channels: usize,
}

struct IndexLruCache {
    entries: Vec<(PsdFileKey, Arc<PsdIndex>, u64)>,
    tick: u64,
}

impl IndexLruCache {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            tick: 0,
        }
    }

    fn get(&mut self, key: &PsdFileKey) -> Option<Arc<PsdIndex>> {
        self.tick += 1;
        let tick = self.tick;
        for (k, idx, t) in &mut self.entries {
            if k == key {
                *t = tick;
                return Some(Arc::clone(idx));
            }
        }
        None
    }

    fn insert(&mut self, key: PsdFileKey, idx: Arc<PsdIndex>) {
        self.tick += 1;
        let tick = self.tick;
        if let Some(pos) = self.entries.iter().position(|(k, _, _)| k == &key) {
            self.entries.remove(pos);
        }
        if self.entries.len() >= MAX_INDEX_CACHE_ENTRIES {
            if let Some((min_idx, _)) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.2) {
                self.entries.remove(min_idx);
            }
        }
        self.entries.push((key, idx, tick));
    }
}

fn composite_cache() -> &'static Mutex<CompositeLruCache> {
    static CACHE: OnceLock<Mutex<CompositeLruCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(CompositeLruCache::new()))
}

fn index_cache() -> &'static Mutex<IndexLruCache> {
    static CACHE: OnceLock<Mutex<IndexLruCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(IndexLruCache::new()))
}

/// Per-file single-flight locks so concurrent tile requests decode a PSD only once.
fn inflight_lock(key: &PsdFileKey) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PsdFileKey, Arc<Mutex<()>>>>> = OnceLock::new();
    let map_mutex = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = map_mutex.lock();
    if map.len() > 64 {
        map.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        map.entry(key.clone())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

pub struct StreamingPsd {
    file: File,
    pub version: u16,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub channels: u16,
    pub depth: u16,
    pub color_mode: u16,
    pub compression: u16,
    pub image_data_offset: u64,
    pub has_composite_alpha: bool,
    pub thumbnail: Option<EmbeddedThumbnail>,
    indexed_palette: Option<Vec<u8>>,
    rows: Vec<RowSpan>,
    used_channels: usize,
}

impl StreamingPsd {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_internal(path, true)
    }

    /// Open header & thumbnail only (skips RLE index build if caller only needs info or embedded thumb)
    pub fn open_header_only(path: &Path) -> Result<Self, String> {
        Self::open_internal(path, false)
    }

    fn open_internal(path: &Path, load_rle_index: bool) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| format!("无法打开 PSD 文件: {e}"))?;
        let file_size = file
            .metadata()
            .map_err(|e| format!("无法读取 PSD 元数据: {e}"))?
            .len();
        if file_size < 26 {
            return Err("PSD 文件头不完整".into());
        }

        let mut header = [0u8; 26];
        file.read_exact(&mut header)
            .map_err(|e| format!("读取 PSD 文件头失败: {e}"))?;
        if &header[0..4] != b"8BPS" {
            return Err("无效的 PSD 签名".into());
        }
        let version = u16::from_be_bytes([header[4], header[5]]);
        if version != 1 && version != 2 {
            return Err(format!("不支持的 PSD 版本: {version}"));
        }

        let channels = u16::from_be_bytes([header[12], header[13]]);
        let height = u32::from_be_bytes([header[14], header[15], header[16], header[17]]);
        let width = u32::from_be_bytes([header[18], header[19], header[20], header[21]]);
        let depth = u16::from_be_bytes([header[22], header[23]]);
        let color_mode = u16::from_be_bytes([header[24], header[25]]);

        if width == 0 || height == 0 || channels == 0 || channels > 56 {
            return Err("PSD 尺寸或通道数无效".into());
        }

        // 1. Color Mode Data (keep 768-byte palette for Indexed Color mode == 2)
        let color_len = read_u32_be(&mut file)? as u64;
        let indexed_palette = if color_mode == 2 && color_len == 768 {
            let mut pal = vec![0u8; 768];
            file.read_exact(&mut pal)
                .map_err(|e| format!("读取索引调色板失败: {e}"))?;
            Some(pal)
        } else {
            file.seek(SeekFrom::Current(color_len as i64))
                .map_err(|e| format!("跳过色彩模式段失败: {e}"))?;
            None
        };

        // 2. Parse Image Resources (extract 1033/1036 embedded JPEG thumbnail)
        let res_len = read_u32_be(&mut file)? as u64;
        let res_start = file
            .stream_position()
            .map_err(|e| format!("获取资源段偏移失败: {e}"))?;
        let thumbnail = if res_len > 0 && res_start + res_len <= file_size {
            parse_thumbnail_resource(&mut file, res_start, res_len)
                .ok()
                .flatten()
        } else {
            None
        };
        file.seek(SeekFrom::Start(res_start + res_len))
            .map_err(|e| format!("跳过资源段失败: {e}"))?;

        // 3. Peek layer_count sign (negative => first alpha channel is merged transparency)
        //    then O(1) seek past entire Layer & Mask Information section!
        let layer_len = if version == 2 {
            read_u64_be(&mut file)?
        } else {
            read_u32_be(&mut file)? as u64
        };
        let layer_start = file
            .stream_position()
            .map_err(|e| format!("获取图层段偏移失败: {e}"))?;
        let after_layers = layer_start.saturating_add(layer_len);

        let mut has_composite_alpha = false;
        let info_len_bytes = if version == 2 { 8u64 } else { 4u64 };
        if layer_len >= info_len_bytes + 2 && layer_start + info_len_bytes + 2 <= file_size {
            let layer_info_len = if version == 2 {
                read_u64_be(&mut file).unwrap_or(0)
            } else {
                read_u32_be(&mut file).unwrap_or(0) as u64
            };
            if layer_info_len >= 2 {
                if let Ok(raw_count) = read_u16_be(&mut file) {
                    let signed_count = raw_count as i16;
                    if signed_count < 0 {
                        has_composite_alpha = true;
                    }
                }
            }
        }

        let mut compression = u16::MAX;
        let mut image_data_offset = file_size;
        if after_layers + 2 <= file_size {
            file.seek(SeekFrom::Start(after_layers))
                .map_err(|e| format!("跳过图层段失败: {e}"))?;
            compression = read_u16_be(&mut file)?;
            image_data_offset = after_layers + 2;
        }

        let mut doc = Self {
            file,
            version,
            file_size,
            width,
            height,
            channels,
            depth,
            color_mode,
            compression,
            image_data_offset,
            has_composite_alpha,
            thumbnail,
            indexed_palette,
            rows: Vec::new(),
            used_channels: 0,
        };

        doc.used_channels = doc.compute_used_channels();

        if load_rle_index && doc.is_fast_path() && doc.compression == 1 {
            doc.build_rle_index()?;
        }

        Ok(doc)
    }

    fn compute_used_channels(&self) -> usize {
        match self.color_mode {
            // Grayscale: 1 (+1 alpha)
            1 => {
                if self.has_composite_alpha && self.channels >= 2 {
                    2
                } else {
                    1
                }
            }
            // Indexed: 1
            2 => 1,
            // RGB: 3 (+1 alpha)
            3 => {
                if self.has_composite_alpha && self.channels >= 4 {
                    4
                } else {
                    3
                }
            }
            // CMYK: 4 (+1 alpha)
            4 => {
                if self.has_composite_alpha && self.channels >= 5 {
                    5
                } else {
                    4
                }
            }
            _ => 0,
        }
    }

    pub fn outputs_alpha(&self) -> bool {
        match self.color_mode {
            1 => self.used_channels >= 2,
            3 => self.used_channels >= 4,
            4 => self.used_channels >= 5,
            _ => false,
        }
    }

    /// Supports RGB (3+ ch), RGBA, CMYK (4+ ch), Grayscale (1+ ch), Indexed (8-bit),
    /// both 8-bit and 16-bit per channel, both PSD and PSB, RAW & RLE PackBits.
    pub fn is_fast_path(&self) -> bool {
        if self.image_data_offset >= self.file_size {
            return false;
        }
        if self.compression != 0 && self.compression != 1 {
            return false;
        }
        match self.color_mode {
            1 => self.channels >= 1 && (self.depth == 8 || self.depth == 16),
            2 => self.channels >= 1 && self.depth == 8 && self.indexed_palette.is_some(),
            3 => self.channels >= 3 && (self.depth == 8 || self.depth == 16),
            4 => self.channels >= 4 && (self.depth == 8 || self.depth == 16),
            _ => false,
        }
    }

    pub fn compression_name(&self) -> &'static str {
        match self.compression {
            0 => "raw",
            1 => "rle",
            2 => "zip",
            3 => "zip-pred",
            _ => "unsupported",
        }
    }

    pub fn info(&self, path: &Path) -> PsdInfo {
        PsdInfo {
            path: path.to_string_lossy().into_owned(),
            width: self.width,
            height: self.height,
            channels: self.channels,
            depth: self.depth,
            color_mode: self.color_mode,
            compression: self.compression_name().into(),
            fast_path: self.is_fast_path(),
            has_thumbnail: self.thumbnail.is_some(),
        }
    }

    fn build_rle_index(&mut self) -> Result<(), String> {
        let h = self.height as usize;
        let total_rows = (self.channels as usize)
            .checked_mul(h)
            .ok_or_else(|| "PSD 行数溢出".to_string())?;
        let entry_bytes: usize = if self.version == 2 { 4 } else { 2 };
        let table_bytes = total_rows
            .checked_mul(entry_bytes)
            .ok_or_else(|| "PSD RLE 表大小溢出".to_string())?;

        if self.image_data_offset + table_bytes as u64 > self.file_size {
            return Err("PSD RLE 行索引表截断".into());
        }

        self.file
            .seek(SeekFrom::Start(self.image_data_offset))
            .map_err(|e| e.to_string())?;
        let mut table = vec![0u8; table_bytes];
        self.file.read_exact(&mut table).map_err(|e| e.to_string())?;

        let keep_ch = self.used_channels.min(self.channels as usize);
        self.rows = vec![
            RowSpan {
                offset: 0,
                length: 0
            };
            keep_ch * h
        ];

        let mut row_offset = self.image_data_offset + table_bytes as u64;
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
            let next = row_offset + len as u64;
            if next > self.file_size {
                return Err("PSD RLE 行数据越界".into());
            }
            let ch = i / h;
            let y = i % h;
            if ch < keep_ch {
                self.rows[ch * h + y] = RowSpan {
                    offset: row_offset,
                    length: len,
                };
            }
            row_offset = next;
        }
        Ok(())
    }

    fn to_index(&self) -> PsdIndex {
        PsdIndex {
            file_size: self.file_size,
            width: self.width,
            height: self.height,
            depth: self.depth,
            color_mode: self.color_mode,
            compression: self.compression,
            image_data_offset: self.image_data_offset,
            indexed_palette: self.indexed_palette.clone(),
            rows: self.rows.clone(),
            used_channels: self.used_channels,
        }
    }

    /// Extract embedded JPEG thumbnail in < 1ms without decoding full PSD pixels
    pub fn read_embedded_thumbnail_jpeg(&mut self) -> Result<Option<Vec<u8>>, String> {
        let Some(thumb) = self.thumbnail.clone() else {
            return Ok(None);
        };
        self.file
            .seek(SeekFrom::Start(thumb.jpeg_offset))
            .map_err(|e| e.to_string())?;
        let mut jpeg = vec![0u8; thumb.jpeg_size as usize];
        self.file.read_exact(&mut jpeg).map_err(|e| e.to_string())?;

        if thumb.resource_id == 1036 {
            return Ok(Some(jpeg));
        }

        // Resource 1033 stores BGR channels inside JPEG; swap R and B once
        let img = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg)
            .map_err(|e| format!("解析 1033 缩略图失败: {e}"))?;
        let mut rgb = img.to_rgb8();
        for px in rgb.pixels_mut() {
            px.0.swap(0, 2);
        }
        let mut out = Vec::new();
        encode_jpeg_rgb(&rgb, 88, &mut out)?;
        Ok(Some(out))
    }

    /// Blazing-fast single-read + Rayon parallel full composite decode into RGB8 or RGBA8.
    pub fn decode_full_composite(&mut self) -> Result<DecodedComposite, String> {
        if !self.is_fast_path() {
            return Err("非流式快路径 PSD".into());
        }
        let idx = self.to_index();
        decode_full_from_index(&mut self.file, &idx)
    }

    /// Streaming row-sampled preview for gallery thumbnails when no embedded JPEG exists
    /// (avoids reading full file for giant > 80 MP PSDs).
    pub fn decode_fast_preview(&mut self, max_w: u32, max_h: u32) -> Result<DynamicImage, String> {
        let pixels = (self.width as u64) * (self.height as u64);
        if pixels <= MAX_FULL_DECODE_PIXELS {
            let full = self.decode_full_composite()?;
            let scale = (max_w as f64 / self.width as f64)
                .min(max_h as f64 / self.height as f64)
                .min(1.0);
            let out_w = ((self.width as f64 * scale).round() as u32).max(1);
            let out_h = ((self.height as f64 * scale).round() as u32).max(1);
            return Ok(full.to_resized(out_w, out_h));
        }

        // Mega-PSD (> 80 MP): row-sampled streaming read
        let idx = self.to_index();
        decode_sampled_preview_from_index(&mut self.file, &idx, max_w, max_h)
    }
}

/// Unpack PackBits RLE bytes into `dst` (which has length `width * bytes_per_sample`).
#[inline]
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

/// Sample byte for pixel `x` from a decoded channel row (handles both 8-bit and 16-bit big-endian).
#[inline(always)]
fn sample8(row: &[u8], x: usize, is_16bit: bool) -> u8 {
    if is_16bit {
        row[x * 2]
    } else {
        row[x]
    }
}

/// Un-matte a white-matted Photoshop composite channel value back to straight RGB given alpha `a`.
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

/// Convert planar channel rows for a single scanline into interleaved RGB8 or RGBA8 pixels
/// for columns `[x_start .. x_start + span_w]`.
fn convert_scanline(
    idx: &PsdIndex,
    ch_rows: &[Vec<u8>],
    x_start: usize,
    span_w: usize,
    out_row: &mut [u8],
) {
    let is_16 = idx.depth == 16;
    match idx.color_mode {
        // RGB / RGBA
        3 => {
            if idx.used_channels >= 4 {
                let (r_row, g_row, b_row, a_row) =
                    (&ch_rows[0], &ch_rows[1], &ch_rows[2], &ch_rows[3]);
                for dx in 0..span_w {
                    let sx = x_start + dx;
                    let a = sample8(a_row, sx, is_16);
                    let r = unmatte_white(sample8(r_row, sx, is_16), a);
                    let g = unmatte_white(sample8(g_row, sx, is_16), a);
                    let b = unmatte_white(sample8(b_row, sx, is_16), a);
                    let p = dx * 4;
                    out_row[p] = r;
                    out_row[p + 1] = g;
                    out_row[p + 2] = b;
                    out_row[p + 3] = a;
                }
            } else {
                let (r_row, g_row, b_row) = (&ch_rows[0], &ch_rows[1], &ch_rows[2]);
                if !is_16 {
                    for dx in 0..span_w {
                        let sx = x_start + dx;
                        let p = dx * 3;
                        out_row[p] = r_row[sx];
                        out_row[p + 1] = g_row[sx];
                        out_row[p + 2] = b_row[sx];
                    }
                } else {
                    for dx in 0..span_w {
                        let sx = (x_start + dx) * 2;
                        let p = dx * 3;
                        out_row[p] = r_row[sx];
                        out_row[p + 1] = g_row[sx];
                        out_row[p + 2] = b_row[sx];
                    }
                }
            }
        }
        // CMYK (+ optional alpha). In PSD, CMYK values are inverted (255 = 0% ink, 0 = 100% ink).
        4 => {
            let (c_row, m_row, y_row, k_row) = (&ch_rows[0], &ch_rows[1], &ch_rows[2], &ch_rows[3]);
            if idx.used_channels >= 5 {
                let a_row = &ch_rows[4];
                for dx in 0..span_w {
                    let sx = x_start + dx;
                    let c = sample8(c_row, sx, is_16) as u32;
                    let m = sample8(m_row, sx, is_16) as u32;
                    let yv = sample8(y_row, sx, is_16) as u32;
                    let k = sample8(k_row, sx, is_16) as u32;
                    let a = sample8(a_row, sx, is_16);
                    let r = unmatte_white(((c * k + 127) / 255) as u8, a);
                    let g = unmatte_white(((m * k + 127) / 255) as u8, a);
                    let b = unmatte_white(((yv * k + 127) / 255) as u8, a);
                    let p = dx * 4;
                    out_row[p] = r;
                    out_row[p + 1] = g;
                    out_row[p + 2] = b;
                    out_row[p + 3] = a;
                }
            } else {
                for dx in 0..span_w {
                    let sx = x_start + dx;
                    let c = sample8(c_row, sx, is_16) as u32;
                    let m = sample8(m_row, sx, is_16) as u32;
                    let yv = sample8(y_row, sx, is_16) as u32;
                    let k = sample8(k_row, sx, is_16) as u32;
                    let p = dx * 3;
                    out_row[p] = ((c * k + 127) / 255) as u8;
                    out_row[p + 1] = ((m * k + 127) / 255) as u8;
                    out_row[p + 2] = ((yv * k + 127) / 255) as u8;
                }
            }
        }
        // Grayscale (+ optional alpha)
        1 => {
            let g_row = &ch_rows[0];
            if idx.used_channels >= 2 {
                let a_row = &ch_rows[1];
                for dx in 0..span_w {
                    let sx = x_start + dx;
                    let a = sample8(a_row, sx, is_16);
                    let g = unmatte_white(sample8(g_row, sx, is_16), a);
                    let p = dx * 4;
                    out_row[p] = g;
                    out_row[p + 1] = g;
                    out_row[p + 2] = g;
                    out_row[p + 3] = a;
                }
            } else {
                for dx in 0..span_w {
                    let sx = x_start + dx;
                    let g = sample8(g_row, sx, is_16);
                    let p = dx * 3;
                    out_row[p] = g;
                    out_row[p + 1] = g;
                    out_row[p + 2] = g;
                }
            }
        }
        // Indexed color (8-bit palette: 256 R, 256 G, 256 B)
        2 => {
            let i_row = &ch_rows[0];
            let pal = idx.indexed_palette.as_deref().unwrap_or(&[]);
            if pal.len() == 768 {
                for dx in 0..span_w {
                    let ci = i_row[x_start + dx] as usize;
                    let p = dx * 3;
                    out_row[p] = pal[ci];
                    out_row[p + 1] = pal[256 + ci];
                    out_row[p + 2] = pal[512 + ci];
                }
            }
        }
        _ => {}
    }
}

/// Reads the contiguous composite image payload in ONE syscall, then decodes all rows in parallel via Rayon.
fn decode_full_from_index(file: &mut File, idx: &PsdIndex) -> Result<DecodedComposite, String> {
    let w = idx.width as usize;
    let h = idx.height as usize;
    let ch_count = idx.used_channels;
    let bps = (idx.depth / 8) as usize;
    let row_bytes = w * bps;
    let has_alpha = match idx.color_mode {
        1 => ch_count >= 2,
        3 => ch_count >= 4,
        4 => ch_count >= 5,
        _ => false,
    };

    if idx.compression == 0 {
        let total_bytes = (ch_count as u64) * (h as u64) * (row_bytes as u64);
        if idx.image_data_offset + total_bytes > idx.file_size {
            return Err("PSD RAW 图像数据截断".into());
        }
        file.seek(SeekFrom::Start(idx.image_data_offset))
            .map_err(|e| e.to_string())?;
        let mut blob = vec![0u8; total_bytes as usize];
        file.read_exact(&mut blob)
            .map_err(|e| format!("读取 PSD RAW 数据失败: {e}"))?;

        let plane_bytes = h * row_bytes;
        if has_alpha {
            let mut out = RgbaImage::new(idx.width, idx.height);
            out.as_mut()
                .par_chunks_mut(w * 4)
                .enumerate()
                .for_each(|(y, out_row)| {
                    let mut ch_rows: Vec<Vec<u8>> = Vec::with_capacity(ch_count);
                    for ch in 0..ch_count {
                        let start = ch * plane_bytes + y * row_bytes;
                        ch_rows.push(blob[start..start + row_bytes].to_vec());
                    }
                    convert_scanline(idx, &ch_rows, 0, w, out_row);
                });
            Ok(DecodedComposite::Rgba(out))
        } else {
            let mut out = RgbImage::new(idx.width, idx.height);
            out.as_mut()
                .par_chunks_mut(w * 3)
                .enumerate()
                .for_each(|(y, out_row)| {
                    let mut ch_rows: Vec<Vec<u8>> = Vec::with_capacity(ch_count);
                    for ch in 0..ch_count {
                        let start = ch * plane_bytes + y * row_bytes;
                        ch_rows.push(blob[start..start + row_bytes].to_vec());
                    }
                    convert_scanline(idx, &ch_rows, 0, w, out_row);
                });
            Ok(DecodedComposite::Rgb(out))
        }
    } else {
        // RLE: read the entire contiguous byte span covering channels 0..ch_count in ONE read!
        let first_span = idx.rows[0];
        let last_span = idx.rows[ch_count * h - 1];
        let blob_start = first_span.offset;
        let blob_end = last_span.offset + last_span.length as u64;
        if blob_end < blob_start || blob_end > idx.file_size {
            return Err("PSD RLE 数据范围无效".into());
        }
        let blob_len = (blob_end - blob_start) as usize;
        file.seek(SeekFrom::Start(blob_start))
            .map_err(|e| e.to_string())?;
        let mut blob = vec![0u8; blob_len];
        file.read_exact(&mut blob)
            .map_err(|e| format!("读取 PSD RLE 数据失败: {e}"))?;

        if has_alpha {
            let mut out = RgbaImage::new(idx.width, idx.height);
            out.as_mut()
                .par_chunks_mut(w * 4)
                .enumerate()
                .for_each_init(
                    || vec![vec![0u8; row_bytes]; ch_count],
                    |ch_rows, (y, out_row)| {
                        for ch in 0..ch_count {
                            let span = idx.rows[ch * h + y];
                            let rel = (span.offset - blob_start) as usize;
                            let src = &blob[rel..rel + span.length as usize];
                            decode_packbits_row(src, &mut ch_rows[ch]);
                        }
                        convert_scanline(idx, ch_rows, 0, w, out_row);
                    },
                );
            Ok(DecodedComposite::Rgba(out))
        } else {
            let mut out = RgbImage::new(idx.width, idx.height);
            out.as_mut()
                .par_chunks_mut(w * 3)
                .enumerate()
                .for_each_init(
                    || vec![vec![0u8; row_bytes]; ch_count],
                    |ch_rows, (y, out_row)| {
                        for ch in 0..ch_count {
                            let span = idx.rows[ch * h + y];
                            let rel = (span.offset - blob_start) as usize;
                            let src = &blob[rel..rel + span.length as usize];
                            decode_packbits_row(src, &mut ch_rows[ch]);
                        }
                        convert_scanline(idx, ch_rows, 0, w, out_row);
                    },
                );
            Ok(DecodedComposite::Rgb(out))
        }
    }
}

/// Batched strip decode for giant (> 80 MP) PSDs: reads only rows `[tile_y .. tile_y + h]`
/// with 1 read per channel (instead of 1 read per row), then decodes in parallel.
fn decode_tile_from_index(
    file: &mut File,
    idx: &PsdIndex,
    tile_x: u32,
    tile_y: u32,
    tile_w: u32,
    tile_h: u32,
) -> Result<DynamicImage, String> {
    if tile_x >= idx.width || tile_y >= idx.height {
        return Err("瓦片坐标超出 PSD 范围".into());
    }
    let cw = tile_w.min(idx.width - tile_x);
    let ch_h = tile_h.min(idx.height - tile_y);
    let full_w = idx.width as usize;
    let full_h = idx.height as usize;
    let ch_count = idx.used_channels;
    let bps = (idx.depth / 8) as usize;
    let row_bytes = full_w * bps;
    let has_alpha = match idx.color_mode {
        1 => ch_count >= 2,
        3 => ch_count >= 4,
        4 => ch_count >= 5,
        _ => false,
    };

    // Read one contiguous strip per channel (only `ch_count` seeks total!)
    let mut ch_blobs: Vec<(u64, Vec<u8>)> = Vec::with_capacity(ch_count);
    for ch in 0..ch_count {
        if idx.compression == 0 {
            let start = idx.image_data_offset
                + ((ch as u64 * full_h as u64 + tile_y as u64) * row_bytes as u64);
            let len = (ch_h as usize) * row_bytes;
            file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; len];
            file.read_exact(&mut buf).map_err(|e| e.to_string())?;
            ch_blobs.push((start, buf));
        } else {
            let first = idx.rows[ch * full_h + tile_y as usize];
            let last = idx.rows[ch * full_h + (tile_y + ch_h - 1) as usize];
            let start = first.offset;
            let len = (last.offset + last.length as u64 - start) as usize;
            file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; len];
            file.read_exact(&mut buf).map_err(|e| e.to_string())?;
            ch_blobs.push((start, buf));
        }
    }

    let x_start = tile_x as usize;
    let span_w = cw as usize;
    if has_alpha {
        let mut out = RgbaImage::new(cw, ch_h);
        out.as_mut()
            .par_chunks_mut(span_w * 4)
            .enumerate()
            .for_each_init(
                || vec![vec![0u8; row_bytes]; ch_count],
                |ch_rows, (dy, out_row)| {
                    let sy = tile_y as usize + dy;
                    for ch in 0..ch_count {
                        let (base_off, ref blob) = ch_blobs[ch];
                        if idx.compression == 0 {
                            let rel = dy * row_bytes;
                            ch_rows[ch].copy_from_slice(&blob[rel..rel + row_bytes]);
                        } else {
                            let span = idx.rows[ch * full_h + sy];
                            let rel = (span.offset - base_off) as usize;
                            decode_packbits_row(&blob[rel..rel + span.length as usize], &mut ch_rows[ch]);
                        }
                    }
                    convert_scanline(idx, ch_rows, x_start, span_w, out_row);
                },
            );
        Ok(DynamicImage::ImageRgba8(out))
    } else {
        let mut out = RgbImage::new(cw, ch_h);
        out.as_mut()
            .par_chunks_mut(span_w * 3)
            .enumerate()
            .for_each_init(
                || vec![vec![0u8; row_bytes]; ch_count],
                |ch_rows, (dy, out_row)| {
                    let sy = tile_y as usize + dy;
                    for ch in 0..ch_count {
                        let (base_off, ref blob) = ch_blobs[ch];
                        if idx.compression == 0 {
                            let rel = dy * row_bytes;
                            ch_rows[ch].copy_from_slice(&blob[rel..rel + row_bytes]);
                        } else {
                            let span = idx.rows[ch * full_h + sy];
                            let rel = (span.offset - base_off) as usize;
                            decode_packbits_row(&blob[rel..rel + span.length as usize], &mut ch_rows[ch]);
                        }
                    }
                    convert_scanline(idx, ch_rows, x_start, span_w, out_row);
                },
            );
        Ok(DynamicImage::ImageRgb8(out))
    }
}

/// Row-sampled streaming preview used only for > 80 MP mega-PSDs.
fn decode_sampled_preview_from_index(
    file: &mut File,
    idx: &PsdIndex,
    max_w: u32,
    max_h: u32,
) -> Result<DynamicImage, String> {
    let scale = (max_w as f64 / idx.width as f64)
        .min(max_h as f64 / idx.height as f64)
        .min(1.0);
    let out_w = ((idx.width as f64 * scale).round() as u32).max(1);
    let out_h = ((idx.height as f64 * scale).round() as u32).max(1);

    let full_w = idx.width as usize;
    let full_h = idx.height as usize;
    let ch_count = idx.used_channels;
    let bps = (idx.depth / 8) as usize;
    let row_bytes = full_w * bps;
    let has_alpha = match idx.color_mode {
        1 => ch_count >= 2,
        3 => ch_count >= 4,
        4 => ch_count >= 5,
        _ => false,
    };

    let mut ch_rows = vec![vec![0u8; row_bytes]; ch_count];
    let mut scratch = Vec::with_capacity(row_bytes * 2);
    let mut line_px = vec![0u8; full_w * if has_alpha { 4 } else { 3 }];

    let x_indices: Vec<usize> = (0..out_w)
        .map(|x| {
            ((((x as f64 + 0.5) * idx.width as f64) / out_w as f64) as usize).min(full_w - 1)
        })
        .collect();

    if has_alpha {
        let mut out = RgbaImage::new(out_w, out_h);
        let out_raw = out.as_mut();
        for y in 0..out_h {
            let sy = ((((y as f64 + 0.5) * idx.height as f64) / out_h as f64) as usize)
                .min(full_h - 1);
            read_single_scanline(file, idx, sy, &mut ch_rows, &mut scratch)?;
            convert_scanline(idx, &ch_rows, 0, full_w, &mut line_px);
            let dst_off = (y as usize) * (out_w as usize) * 4;
            for (dx, &sx) in x_indices.iter().enumerate() {
                out_raw[dst_off + dx * 4..dst_off + dx * 4 + 4]
                    .copy_from_slice(&line_px[sx * 4..sx * 4 + 4]);
            }
        }
        Ok(DynamicImage::ImageRgba8(out))
    } else {
        let mut out = RgbImage::new(out_w, out_h);
        let out_raw = out.as_mut();
        for y in 0..out_h {
            let sy = ((((y as f64 + 0.5) * idx.height as f64) / out_h as f64) as usize)
                .min(full_h - 1);
            read_single_scanline(file, idx, sy, &mut ch_rows, &mut scratch)?;
            convert_scanline(idx, &ch_rows, 0, full_w, &mut line_px);
            let dst_off = (y as usize) * (out_w as usize) * 3;
            for (dx, &sx) in x_indices.iter().enumerate() {
                out_raw[dst_off + dx * 3..dst_off + dx * 3 + 3]
                    .copy_from_slice(&line_px[sx * 3..sx * 3 + 3]);
            }
        }
        Ok(DynamicImage::ImageRgb8(out))
    }
}

fn read_single_scanline(
    file: &mut File,
    idx: &PsdIndex,
    sy: usize,
    ch_rows: &mut [Vec<u8>],
    scratch: &mut Vec<u8>,
) -> Result<(), String> {
    let full_h = idx.height as usize;
    let row_bytes = (idx.width as usize) * (idx.depth / 8) as usize;
    for ch in 0..idx.used_channels {
        if idx.compression == 0 {
            let offset =
                idx.image_data_offset + ((ch as u64 * full_h as u64 + sy as u64) * row_bytes as u64);
            file.seek(SeekFrom::Start(offset))
                .map_err(|e| e.to_string())?;
            file.read_exact(&mut ch_rows[ch])
                .map_err(|e| format!("读取 PSD RAW 行失败: {e}"))?;
        } else {
            let span = idx.rows[ch * full_h + sy];
            scratch.resize(span.length as usize, 0);
            file.seek(SeekFrom::Start(span.offset))
                .map_err(|e| e.to_string())?;
            file.read_exact(scratch)
                .map_err(|e| format!("读取 PSD RLE 行失败: {e}"))?;
            decode_packbits_row(scratch, &mut ch_rows[ch]);
        }
    }
    Ok(())
}

/// Fallback composite decode for complex PSDs (ZIP compression / Lab / missing composite)
pub fn decode_complex_psd(path: &Path) -> Result<DynamicImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取复杂 PSD 失败: {e}"))?;
    let psd = psd::Psd::from_bytes(&bytes).map_err(|e| format!("解析复杂 PSD 失败: {e:?}"))?;
    let rgba = psd.rgba();
    image::RgbaImage::from_raw(psd.width(), psd.height(), rgba)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| "构造 PSD RGBA 图像失败".into())
}

/// Returns cached full composite in RAM (decoded once per file via single-flight lock),
/// or `None` if the PSD exceeds `MAX_FULL_DECODE_PIXELS` (> 80 MP) and should stream instead.
fn get_or_decode_composite(path: &Path) -> Result<Option<Arc<DecodedComposite>>, String> {
    let key = PsdFileKey::from_path(path)?;

    if let Some(hit) = composite_cache().lock().get(&key) {
        return Ok(Some(hit));
    }

    let lock = inflight_lock(&key);
    let _guard = lock.lock();

    if let Some(hit) = composite_cache().lock().get(&key) {
        return Ok(Some(hit));
    }

    let mut doc = StreamingPsd::open(path)?;
    let pixels = (doc.width as u64) * (doc.height as u64);

    if doc.is_fast_path() {
        if pixels > MAX_FULL_DECODE_PIXELS {
            index_cache().lock().insert(key, Arc::new(doc.to_index()));
            return Ok(None);
        }
        let decoded = Arc::new(doc.decode_full_composite()?);
        composite_cache().lock().insert(key, Arc::clone(&decoded));
        return Ok(Some(decoded));
    }

    let dyn_img = decode_complex_psd(path)?;
    let decoded = Arc::new(match dyn_img {
        DynamicImage::ImageRgb8(rgb) => DecodedComposite::Rgb(rgb),
        other => DecodedComposite::Rgba(other.to_rgba8()),
    });
    composite_cache().lock().insert(key, Arc::clone(&decoded));
    Ok(Some(decoded))
}

fn get_or_open_index(path: &Path) -> Result<Arc<PsdIndex>, String> {
    let key = PsdFileKey::from_path(path)?;
    if let Some(hit) = index_cache().lock().get(&key) {
        return Ok(hit);
    }
    let doc = StreamingPsd::open(path)?;
    let idx = Arc::new(doc.to_index());
    index_cache().lock().insert(key, Arc::clone(&idx));
    Ok(idx)
}

fn encode_fast_png(img: &DynamicImage) -> Result<(Vec<u8>, &'static str), String> {
    let mut out = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, PngFilterType::Sub);
    match img {
        DynamicImage::ImageRgb8(rgb) => {
            encoder
                .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8.into())
                .map_err(|e| format!("PNG 编码失败: {e}"))?;
        }
        DynamicImage::ImageRgba8(rgba) => {
            encoder
                .write_image(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    ColorType::Rgba8.into(),
                )
                .map_err(|e| format!("PNG 编码失败: {e}"))?;
        }
        other => {
            let rgba = other.to_rgba8();
            encoder
                .write_image(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    ColorType::Rgba8.into(),
                )
                .map_err(|e| format!("PNG 编码失败: {e}"))?;
        }
    }
    Ok((out, "image/png"))
}

fn encode_jpeg_rgb(rgb: &RgbImage, quality: u8, out: &mut Vec<u8>) -> Result<(), String> {
    let mut enc = JpegEncoder::new_with_quality(out, quality);
    enc.encode(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8.into())
        .map_err(|e| format!("JPEG 编码失败: {e}"))
}

/// Multi-threaded fixed-point bilinear / box-area downscaler for RGB8 (~10x faster than single-threaded resize).
fn parallel_area_resize_rgb(src: &RgbImage, out_w: u32, out_h: u32) -> RgbImage {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let dw = out_w as usize;
    let dh = out_h as usize;
    let src_raw = src.as_raw();
    let mut out = RgbImage::new(out_w, out_h);

    let x_scale = sw as f64 / dw as f64;
    let y_scale = sh as f64 / dh as f64;

    if x_scale >= 2.0 && y_scale >= 2.0 {
        // Area box averaging for sharp, alias-free heavy downscaling
        let x_ranges: Vec<(usize, usize)> = (0..dw)
            .map(|x| {
                let x0 = ((x as f64) * x_scale).floor() as usize;
                let x1 = (((x + 1) as f64) * x_scale).ceil() as usize;
                (x0.min(sw - 1), x1.max(x0 + 1).min(sw))
            })
            .collect();

        out.as_mut()
            .par_chunks_mut(dw * 3)
            .enumerate()
            .for_each(|(y, out_row)| {
                let y0 = ((y as f64) * y_scale).floor() as usize;
                let y1 = (((y + 1) as f64) * y_scale).ceil() as usize;
                let y0 = y0.min(sh - 1);
                let y1 = y1.max(y0 + 1).min(sh);
                for (dx, &(x0, x1)) in x_ranges.iter().enumerate() {
                    let mut sr = 0u32;
                    let mut sg = 0u32;
                    let mut sb = 0u32;
                    let count = ((y1 - y0) * (x1 - x0)) as u32;
                    for sy in y0..y1 {
                        let row_off = sy * sw * 3;
                        for sx in x0..x1 {
                            let p = row_off + sx * 3;
                            sr += src_raw[p] as u32;
                            sg += src_raw[p + 1] as u32;
                            sb += src_raw[p + 2] as u32;
                        }
                    }
                    let half = count >> 1;
                    let o = dx * 3;
                    out_row[o] = ((sr + half) / count) as u8;
                    out_row[o + 1] = ((sg + half) / count) as u8;
                    out_row[o + 2] = ((sb + half) / count) as u8;
                }
            });
    } else {
        // Fast fixed-point bilinear interpolation for 1x..2x downscaling
        let x_map: Vec<(usize, usize, u32)> = (0..dw)
            .map(|x| {
                let s = (((x as f64 + 0.5) * x_scale) - 0.5).clamp(0.0, (sw - 1) as f64);
                let l = s as usize;
                let r = (l + 1).min(sw - 1);
                let w = ((s - l as f64) * 256.0).round() as u32;
                (l * 3, r * 3, w)
            })
            .collect();

        out.as_mut()
            .par_chunks_mut(dw * 3)
            .enumerate()
            .for_each(|(y, out_row)| {
                let s = (((y as f64 + 0.5) * y_scale) - 0.5).clamp(0.0, (sh - 1) as f64);
                let t = s as usize;
                let b = (t + 1).min(sh - 1);
                let yw = ((s - t as f64) * 256.0).round() as u32;
                let iyw = 256 - yw;
                let top_off = t * sw * 3;
                let bot_off = b * sw * 3;

                for (dx, &(lo, ro, xw)) in x_map.iter().enumerate() {
                    let ixw = 256 - xw;
                    let o = dx * 3;
                    for c in 0..3 {
                        let tv = src_raw[top_off + lo + c] as u32 * ixw
                            + src_raw[top_off + ro + c] as u32 * xw;
                        let bv = src_raw[bot_off + lo + c] as u32 * ixw
                            + src_raw[bot_off + ro + c] as u32 * xw;
                        out_row[o + c] = ((tv * iyw + bv * yw + 32768) >> 16) as u8;
                    }
                }
            });
    }

    out
}

/// Multi-threaded fixed-point bilinear / box-area downscaler for RGBA8.
fn parallel_area_resize_rgba(src: &RgbaImage, out_w: u32, out_h: u32) -> RgbaImage {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let dw = out_w as usize;
    let dh = out_h as usize;
    let src_raw = src.as_raw();
    let mut out = RgbaImage::new(out_w, out_h);

    let x_scale = sw as f64 / dw as f64;
    let y_scale = sh as f64 / dh as f64;

    if x_scale >= 2.0 && y_scale >= 2.0 {
        let x_ranges: Vec<(usize, usize)> = (0..dw)
            .map(|x| {
                let x0 = ((x as f64) * x_scale).floor() as usize;
                let x1 = (((x + 1) as f64) * x_scale).ceil() as usize;
                (x0.min(sw - 1), x1.max(x0 + 1).min(sw))
            })
            .collect();

        out.as_mut()
            .par_chunks_mut(dw * 4)
            .enumerate()
            .for_each(|(y, out_row)| {
                let y0 = ((y as f64) * y_scale).floor() as usize;
                let y1 = (((y + 1) as f64) * y_scale).ceil() as usize;
                let y0 = y0.min(sh - 1);
                let y1 = y1.max(y0 + 1).min(sh);
                for (dx, &(x0, x1)) in x_ranges.iter().enumerate() {
                    let mut sr = 0u32;
                    let mut sg = 0u32;
                    let mut sb = 0u32;
                    let mut sa = 0u32;
                    let count = ((y1 - y0) * (x1 - x0)) as u32;
                    for sy in y0..y1 {
                        let row_off = sy * sw * 4;
                        for sx in x0..x1 {
                            let p = row_off + sx * 4;
                            sr += src_raw[p] as u32;
                            sg += src_raw[p + 1] as u32;
                            sb += src_raw[p + 2] as u32;
                            sa += src_raw[p + 3] as u32;
                        }
                    }
                    let half = count >> 1;
                    let o = dx * 4;
                    out_row[o] = ((sr + half) / count) as u8;
                    out_row[o + 1] = ((sg + half) / count) as u8;
                    out_row[o + 2] = ((sb + half) / count) as u8;
                    out_row[o + 3] = ((sa + half) / count) as u8;
                }
            });
    } else {
        let x_map: Vec<(usize, usize, u32)> = (0..dw)
            .map(|x| {
                let s = (((x as f64 + 0.5) * x_scale) - 0.5).clamp(0.0, (sw - 1) as f64);
                let l = s as usize;
                let r = (l + 1).min(sw - 1);
                let w = ((s - l as f64) * 256.0).round() as u32;
                (l * 4, r * 4, w)
            })
            .collect();

        out.as_mut()
            .par_chunks_mut(dw * 4)
            .enumerate()
            .for_each(|(y, out_row)| {
                let s = (((y as f64 + 0.5) * y_scale) - 0.5).clamp(0.0, (sh - 1) as f64);
                let t = s as usize;
                let b = (t + 1).min(sh - 1);
                let yw = ((s - t as f64) * 256.0).round() as u32;
                let iyw = 256 - yw;
                let top_off = t * sw * 4;
                let bot_off = b * sw * 4;

                for (dx, &(lo, ro, xw)) in x_map.iter().enumerate() {
                    let ixw = 256 - xw;
                    let o = dx * 4;
                    for c in 0..4 {
                        let tv = src_raw[top_off + lo + c] as u32 * ixw
                            + src_raw[top_off + ro + c] as u32 * xw;
                        let bv = src_raw[bot_off + lo + c] as u32 * ixw
                            + src_raw[bot_off + ro + c] as u32 * xw;
                        out_row[o + c] = ((tv * iyw + bv * yw + 32768) >> 16) as u8;
                    }
                }
            });
    }

    out
}

/// Fast PSD/PSB thumbnail decoder returning a `DynamicImage` fitted within `max_dim x max_dim`.
/// Prefers the embedded 1036/1033 JPEG thumbnail (< 1 ms, safe for multi-GB files) and falls back
/// to streaming fast-path / complex decode when no embedded thumbnail is present.
pub fn render_psd_thumbnail_image(path: &Path, max_dim: u32) -> Result<DynamicImage, String> {
    let target = max_dim.clamp(32, 1024);
    let mut doc = StreamingPsd::open_header_only(path)?;
    if let Some(jpeg) = doc.read_embedded_thumbnail_jpeg()? {
        if let Ok(img) = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg) {
            return Ok(if img.width() > target || img.height() > target {
                img.resize(target, target, FilterType::Triangle)
            } else {
                img
            });
        }
    }

    let mut full_doc = StreamingPsd::open(path)?;
    let img = if full_doc.is_fast_path() {
        full_doc.decode_fast_preview(target, target)?
    } else {
        let complex = decode_complex_psd(path)?;
        if complex.width() > target || complex.height() > target {
            complex.resize(target, target, FilterType::Triangle)
        } else {
            complex
        }
    };
    Ok(img)
}

pub fn render_psd_preview_bytes(
    path: &Path,
    max_w: u32,
    max_h: u32,
    prefer_embedded_thumb: bool,
) -> Result<(Vec<u8>, &'static str), String> {
    if prefer_embedded_thumb {
        let mut doc = StreamingPsd::open_header_only(path)?;
        if let Some(jpeg) = doc.read_embedded_thumbnail_jpeg()? {
            return Ok((jpeg, "image/jpeg"));
        }
        // No embedded JPEG: generate thumbnail quickly
        let mut full_doc = StreamingPsd::open(path)?;
        let img = if full_doc.is_fast_path() {
            full_doc.decode_fast_preview(max_w, max_h)?
        } else {
            let complex = decode_complex_psd(path)?;
            if complex.width() > max_w || complex.height() > max_h {
                complex.resize(max_w, max_h, FilterType::Triangle)
            } else {
                complex
            }
        };
        return if img.color().has_alpha() {
            encode_fast_png(&img)
        } else {
            let rgb = img.to_rgb8();
            let mut out = Vec::new();
            encode_jpeg_rgb(&rgb, 86, &mut out)?;
            Ok((out, "image/jpeg"))
        };
    }

    // Lightbox high-definition preview: warm the in-memory composite cache so subsequent zoom/tiling is instant!
    if let Some(comp) = get_or_decode_composite(path)? {
        let src_w = comp.width();
        let src_h = comp.height();
        let is_native = src_w <= max_w && src_h <= max_h;
        let scale = (max_w as f64 / src_w as f64)
            .min(max_h as f64 / src_h as f64)
            .min(1.0);
        let out_w = ((src_w as f64 * scale).round() as u32).max(1);
        let out_h = ((src_h as f64 * scale).round() as u32).max(1);
        let rendered = comp.to_resized(out_w, out_h);

        // If native full resolution (no tiles needed) OR has transparency, return 100% lossless Fast PNG.
        // For downscaled large opaque previews (which seamlessly upgrade to lossless 1:1 tiles when zoomed),
        // high-quality JPEG Q94 is razor-sharp and super fast to transfer & decode in WebView2.
        if is_native || comp.has_alpha() {
            return encode_fast_png(&rendered);
        }
        let rgb = rendered.to_rgb8();
        let mut out = Vec::new();
        encode_jpeg_rgb(&rgb, 94, &mut out)?;
        return Ok((out, "image/jpeg"));
    }

    // Mega-PSD (> 80 MP) streaming preview
    let idx = get_or_open_index(path)?;
    let mut file = File::open(path).map_err(|e| format!("无法打开 PSD 文件: {e}"))?;
    let img = decode_sampled_preview_from_index(&mut file, &idx, max_w, max_h)?;
    if img.color().has_alpha() {
        encode_fast_png(&img)
    } else {
        let rgb = img.to_rgb8();
        let mut out = Vec::new();
        encode_jpeg_rgb(&rgb, 94, &mut out)?;
        Ok((out, "image/jpeg"))
    }
}

/// Renders an exact lossless HD tile for PSD region `(x, y, w, h)` in original PSD coordinates,
/// optionally downsampled cleanly to `(dst_w, dst_h)` for multi-level deep-zoom pyramids.
pub fn render_psd_tile_bytes(
    path: &Path,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    dst_w: Option<u32>,
    dst_h: Option<u32>,
) -> Result<(Vec<u8>, &'static str), String> {
    let cropped = if let Some(comp) = get_or_decode_composite(path)? {
        if x >= comp.width() || y >= comp.height() {
            return Err("瓦片坐标超出 PSD 范围".into());
        }
        comp.crop_region(x, y, w, h)
    } else {
        let idx = get_or_open_index(path)?;
        let mut file = File::open(path).map_err(|e| format!("无法打开 PSD 文件: {e}"))?;
        decode_tile_from_index(&mut file, &idx, x, y, w, h)?
    };

    let cw = cropped.width();
    let ch = cropped.height();
    let target_w = dst_w.unwrap_or(cw).clamp(1, cw);
    let target_h = dst_h.unwrap_or(ch).clamp(1, ch);

    let final_img = if target_w < cw || target_h < ch {
        cropped.resize_exact(target_w, target_h, FilterType::Triangle)
    } else {
        cropped
    };

    encode_fast_png(&final_img)
}

fn read_u16_be(file: &mut File) -> Result<u16, String> {
    let mut b = [0u8; 2];
    file.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u16::from_be_bytes(b))
}

fn read_u32_be(file: &mut File) -> Result<u32, String> {
    let mut b = [0u8; 4];
    file.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u32::from_be_bytes(b))
}

fn read_u64_be(file: &mut File) -> Result<u64, String> {
    let mut b = [0u8; 8];
    file.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u64::from_be_bytes(b))
}

fn parse_thumbnail_resource(
    file: &mut File,
    res_start: u64,
    res_len: u64,
) -> Result<Option<EmbeddedThumbnail>, String> {
    let mut buf = vec![0u8; res_len as usize];
    file.read_exact(&mut buf).map_err(|e| e.to_string())?;
    let mut pos = 0usize;
    let mut best: Option<EmbeddedThumbnail> = None;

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
            let width = u32::from_be_bytes([
                buf[data_off + 4],
                buf[data_off + 5],
                buf[data_off + 6],
                buf[data_off + 7],
            ]);
            let height = u32::from_be_bytes([
                buf[data_off + 8],
                buf[data_off + 9],
                buf[data_off + 10],
                buf[data_off + 11],
            ]);
            let jpeg_size = u32::from_be_bytes([
                buf[data_off + 20],
                buf[data_off + 21],
                buf[data_off + 22],
                buf[data_off + 23],
            ]);
            let jpeg_local = data_off + 28;
            if format == 1
                && width > 0
                && height > 0
                && jpeg_size >= 2
                && (jpeg_size as usize) <= data_size - 28
                && buf[jpeg_local] == 0xff
                && buf[jpeg_local + 1] == 0xd8
            {
                if best.is_none() || id == 1036 {
                    best = Some(EmbeddedThumbnail {
                        resource_id: id,
                        width,
                        height,
                        jpeg_offset: res_start + jpeg_local as u64,
                        jpeg_size,
                    });
                }
            }
        }
        pos = next;
    }

    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Instant;

    fn build_synthetic_psd(
        width: u32,
        height: u32,
        channels: u16,
        depth: u16,
        color_mode: u16,
        negative_layer_count: bool,
        planes: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"8BPS");
        buf.extend_from_slice(&1u16.to_be_bytes());
        buf.extend_from_slice(&[0u8; 6]);
        buf.extend_from_slice(&channels.to_be_bytes());
        buf.extend_from_slice(&height.to_be_bytes());
        buf.extend_from_slice(&width.to_be_bytes());
        buf.extend_from_slice(&depth.to_be_bytes());
        buf.extend_from_slice(&color_mode.to_be_bytes());
        // Color mode data (empty)
        buf.extend_from_slice(&0u32.to_be_bytes());
        // Image resources (empty)
        buf.extend_from_slice(&0u32.to_be_bytes());
        // Layer & mask section
        if negative_layer_count {
            // layer_len = 6: layer_info_len(4) = 2, layer_count(2) = -1
            buf.extend_from_slice(&6u32.to_be_bytes());
            buf.extend_from_slice(&2u32.to_be_bytes());
            buf.extend_from_slice(&(-1i16).to_be_bytes());
        } else {
            buf.extend_from_slice(&0u32.to_be_bytes());
        }
        // Image data: RAW compression (0)
        buf.extend_from_slice(&0u16.to_be_bytes());
        for plane in planes {
            buf.extend_from_slice(plane);
        }
        buf
    }

    #[test]
    fn test_rgba_unmatte_fast_path() {
        // Straight pixel (R=100, G=50, B=0, A=128) matted on white:
        // R_file = round(100*128/255 + 255*127/255) = 50 + 127 = 177
        // G_file = round(50*128/255 + 255*127/255) = 25 + 127 = 152
        // B_file = round(0 + 127) = 127
        let data = build_synthetic_psd(
            2,
            1,
            4,
            8,
            3,
            true,
            &[
                vec![177, 255],
                vec![152, 255],
                vec![127, 255],
                vec![128, 0],
            ],
        );
        let tmp = std::env::temp_dir().join("prismview_test_rgba.psd");
        let mut f = File::create(&tmp).unwrap();
        f.write_all(&data).unwrap();
        drop(f);

        let mut doc = StreamingPsd::open(&tmp).unwrap();
        assert!(doc.is_fast_path());
        assert!(doc.outputs_alpha());
        let decoded = doc.decode_full_composite().unwrap();
        match decoded {
            DecodedComposite::Rgba(img) => {
                let p0 = img.get_pixel(0, 0).0;
                assert!((p0[0] as i32 - 100).abs() <= 2, "R={}", p0[0]);
                assert!((p0[1] as i32 - 50).abs() <= 2, "G={}", p0[1]);
                assert!((p0[2] as i32 - 0).abs() <= 2, "B={}", p0[2]);
                assert_eq!(p0[3], 128);
                assert_eq!(img.get_pixel(1, 0).0, [0, 0, 0, 0]);
            }
            _ => panic!("Expected RGBA"),
        }
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_cmyk_and_16bit_fast_path() {
        // CMYK inverted: pure cyan = (0, 255, 255, 255) -> RGB (0, 255, 255); black = (255,255,255,0) -> (0,0,0)
        let data = build_synthetic_psd(
            2,
            1,
            4,
            8,
            4,
            false,
            &[vec![0, 255], vec![255, 255], vec![255, 255], vec![255, 0]],
        );
        let tmp = std::env::temp_dir().join("prismview_test_cmyk.psd");
        std::fs::write(&tmp, &data).unwrap();
        let mut doc = StreamingPsd::open(&tmp).unwrap();
        assert!(doc.is_fast_path());
        match doc.decode_full_composite().unwrap() {
            DecodedComposite::Rgb(img) => {
                assert_eq!(img.get_pixel(0, 0).0, [0, 255, 255]);
                assert_eq!(img.get_pixel(1, 0).0, [0, 0, 0]);
            }
            _ => panic!("Expected RGB"),
        }
        let _ = std::fs::remove_file(&tmp);

        // 16-bit RGB
        let data16 = build_synthetic_psd(
            1,
            1,
            3,
            16,
            3,
            false,
            &[vec![0x12, 0x34], vec![0x56, 0x78], vec![0x9A, 0xBC]],
        );
        let tmp16 = std::env::temp_dir().join("prismview_test_rgb16.psd");
        std::fs::write(&tmp16, &data16).unwrap();
        let mut doc16 = StreamingPsd::open(&tmp16).unwrap();
        assert!(doc16.is_fast_path());
        match doc16.decode_full_composite().unwrap() {
            DecodedComposite::Rgb(img) => {
                assert_eq!(img.get_pixel(0, 0).0, [0x12, 0x56, 0x9A]);
            }
            _ => panic!("Expected RGB"),
        }
        let _ = std::fs::remove_file(&tmp16);
    }

    #[test]
    fn test_real_4000x3000_psd_speed_and_lossless_tiles() {
        let Some(sample_path) = std::env::var_os("PRISMVIEW_BENCH_PSD") else {
            return;
        };
        let sample = Path::new(&sample_path);
        if !sample.exists() {
            return;
        }
        let t0 = Instant::now();
        let header = StreamingPsd::open_header_only(sample).unwrap();
        let header_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(header.width > 0 && header.height > 0);
        assert!(header.is_fast_path());

        let t1 = Instant::now();
        let (preview_bytes, preview_mime) = render_psd_preview_bytes(sample, 2560, 2560, false).unwrap();
        let preview_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert!(!preview_bytes.is_empty());

        // 9 parallel 512x512 1:1 lossless tiles (simulating a full 1080p viewport zoomed to 100%)
        let t2 = Instant::now();
        let tiles: Vec<_> = (0..9u32)
            .into_par_iter()
            .map(|i| {
                let cx = (i % 3) * 512;
                let cy = (i / 3) * 512;
                render_psd_tile_bytes(sample, cx, cy, 512, 512, Some(512), Some(512)).unwrap()
            })
            .collect();
        let tiles_ms = t2.elapsed().as_secs_f64() * 1000.0;

        for (bytes, mime) in &tiles {
            assert_eq!(*mime, "image/png");
            let img = image::load_from_memory(bytes).unwrap();
            assert_eq!((img.width(), img.height()), (512, 512));
        }

        // Also test 1:2 pyramid tile (1024x1024 -> 512x512)
        let (pyr_bytes, pyr_mime) =
            render_psd_tile_bytes(sample, 0, 0, 1024, 1024, Some(512), Some(512)).unwrap();
        assert_eq!(pyr_mime, "image/png");
        let pyr_img = image::load_from_memory(&pyr_bytes).unwrap();
        assert_eq!((pyr_img.width(), pyr_img.height()), (512, 512));

        println!(
            "BENCH 4000x3000 PSD: header={header_ms:.2}ms | cold preview(2560,{preview_mime})={preview_ms:.1}ms ({}KB) | 9x 512x512 lossless PNG tiles={tiles_ms:.1}ms",
            preview_bytes.len() / 1024
        );
    }
}

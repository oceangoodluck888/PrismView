use crate::models::PsdInfo;
use image::{DynamicImage, ImageFormat, RgbImage};
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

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

pub struct StreamingPsd {
    file: File,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub channels: u16,
    pub depth: u16,
    pub color_mode: u16,
    pub compression: u16,
    pub image_data_offset: u64,
    pub thumbnail: Option<EmbeddedThumbnail>,
    rows: Vec<RowSpan>,
}

impl StreamingPsd {
    pub fn open(path: &Path) -> Result<Self, String> {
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
        if version != 1 {
            return Err("暂不支持 PSB 格式".into());
        }

        let channels = u16::from_be_bytes([header[12], header[13]]);
        let height = u32::from_be_bytes([header[14], header[15], header[16], header[17]]);
        let width = u32::from_be_bytes([header[18], header[19], header[20], header[21]]);
        let depth = u16::from_be_bytes([header[22], header[23]]);
        let color_mode = u16::from_be_bytes([header[24], header[25]]);

        if width == 0 || height == 0 || channels == 0 || channels > 56 {
            return Err("PSD 尺寸或通道数无效".into());
        }

        // 1. Skip Color Mode Data
        let color_len = read_u32_be(&mut file)? as u64;
        file.seek(SeekFrom::Current(color_len as i64))
            .map_err(|e| format!("跳过色彩模式段失败: {e}"))?;

        // 2. Parse Image Resources (extract 1033/1036 embedded JPEG thumbnail)
        let res_len = read_u32_be(&mut file)? as u64;
        let res_start = file
            .stream_position()
            .map_err(|e| format!("获取资源段偏移失败: {e}"))?;
        let thumbnail = if res_len > 0 && res_start + res_len <= file_size {
            parse_thumbnail_resource(&mut file, res_start, res_len).ok().flatten()
        } else {
            None
        };
        file.seek(SeekFrom::Start(res_start + res_len))
            .map_err(|e| format!("跳过资源段失败: {e}"))?;

        // 3. Skip Layer & Mask Information completely (O(1) seek, never loaded into RAM!)
        let layer_len = read_u32_be(&mut file)? as u64;
        let after_layers = file
            .stream_position()
            .map_err(|e| format!("获取图层段偏移失败: {e}"))?
            .saturating_add(layer_len);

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
            file_size,
            width,
            height,
            channels,
            depth,
            color_mode,
            compression,
            image_data_offset,
            thumbnail,
            rows: Vec::new(),
        };

        if doc.is_fast_path() && doc.compression == 1 {
            doc.build_rle_index()?;
        }

        Ok(doc)
    }

    pub fn is_fast_path(&self) -> bool {
        self.channels == 3
            && self.depth == 8
            && self.color_mode == 3
            && (self.compression == 0 || self.compression == 1)
            && self.image_data_offset < self.file_size
    }

    pub fn compression_name(&self) -> &'static str {
        match self.compression {
            0 => "raw",
            1 => "rle",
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
        let row_count = (self.channels as usize) * (self.height as usize);
        let table_bytes = row_count * 2;
        if self.image_data_offset + table_bytes as u64 > self.file_size {
            return Err("PSD RLE 行索引表截断".into());
        }

        self.file
            .seek(SeekFrom::Start(self.image_data_offset))
            .map_err(|e| e.to_string())?;
        let mut table = vec![0u8; table_bytes];
        self.file.read_exact(&mut table).map_err(|e| e.to_string())?;

        self.rows = vec![
            RowSpan {
                offset: 0,
                length: 0
            };
            3 * self.height as usize
        ];

        let mut row_offset = self.image_data_offset + table_bytes as u64;
        for i in 0..row_count {
            let len = u16::from_be_bytes([table[i * 2], table[i * 2 + 1]]) as u32;
            let next = row_offset + len as u64;
            if next > self.file_size {
                return Err("PSD RLE 行数据越界".into());
            }
            let ch = i / (self.height as usize);
            let y = i % (self.height as usize);
            if ch < 3 {
                self.rows[ch * (self.height as usize) + y] = RowSpan {
                    offset: row_offset,
                    length: len,
                };
            }
            row_offset = next;
        }
        Ok(())
    }

    fn read_row(&mut self, channel: usize, y: u32, out: &mut [u8], scratch: &mut Vec<u8>) -> Result<(), String> {
        let w = self.width as usize;
        if self.compression == 0 {
            let offset = self.image_data_offset
                + ((channel as u64 * self.height as u64 + y as u64) * self.width as u64);
            self.file
                .seek(SeekFrom::Start(offset))
                .map_err(|e| e.to_string())?;
            self.file
                .read_exact(&mut out[..w])
                .map_err(|e| format!("读取 PSD RAW 行失败: {e}"))?;
            return Ok(());
        }

        let span = self.rows[channel * (self.height as usize) + y as usize];
        scratch.resize(span.length as usize, 0);
        self.file
            .seek(SeekFrom::Start(span.offset))
            .map_err(|e| e.to_string())?;
        self.file
            .read_exact(scratch)
            .map_err(|e| format!("读取 PSD RLE 行失败: {e}"))?;

        let mut src = 0usize;
        let mut dst = 0usize;
        let len = scratch.len();
        while src < len && dst < w {
            let control = scratch[src] as i8;
            src += 1;
            if control >= 0 {
                let count = (control as usize) + 1;
                let copy_len = count.min(len - src).min(w - dst);
                out[dst..dst + copy_len].copy_from_slice(&scratch[src..src + copy_len]);
                src += count;
                dst += copy_len;
            } else if control != -128 {
                if src >= len {
                    break;
                }
                let count = (1 - control as i32) as usize;
                let fill_len = count.min(w - dst);
                out[dst..dst + fill_len].fill(scratch[src]);
                src += 1;
                dst += fill_len;
            }
        }
        Ok(())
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
        DynamicImage::ImageRgb8(rgb)
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
            .map_err(|e| e.to_string())?;
        Ok(Some(out))
    }

    /// Streaming row-sampled bilinear preview (only decodes sampled rows, tiny RAM)
    pub fn decode_fast_preview(&mut self, max_w: u32, max_h: u32) -> Result<DynamicImage, String> {
        let scale = (max_w as f64 / self.width as f64)
            .min(max_h as f64 / self.height as f64)
            .min(1.0);
        let out_w = ((self.width as f64 * scale).round() as u32).max(1);
        let out_h = ((self.height as f64 * scale).round() as u32).max(1);

        let mut x_map = Vec::with_capacity(out_w as usize);
        for x in 0..out_w {
            let s = (((x as f64 + 0.5) * self.width as f64) / out_w as f64 - 0.5)
                .clamp(0.0, (self.width - 1) as f64);
            let l = s as u32;
            let r = (l + 1).min(self.width - 1);
            x_map.push((l as usize, r as usize, (s - l as f64) as f32));
        }

        let w = self.width as usize;
        let mut top_rows = [vec![0u8; w], vec![0u8; w], vec![0u8; w]];
        let mut bot_rows = [vec![0u8; w], vec![0u8; w], vec![0u8; w]];
        let mut cached_top: Option<u32> = None;
        let mut scratch = Vec::with_capacity(w * 2);
        let mut out = RgbImage::new(out_w, out_h);
        let out_buf = out.as_mut();

        for y in 0..out_h {
            let s = (((y as f64 + 0.5) * self.height as f64) / out_h as f64 - 0.5)
                .clamp(0.0, (self.height - 1) as f64);
            let top = s as u32;
            let bot = (top + 1).min(self.height - 1);
            let yw = (s - top as f64) as f32;
            let iyw = 1.0 - yw;

            if cached_top != Some(top) {
                for ch in 0..3 {
                    self.read_row(ch, top, &mut top_rows[ch], &mut scratch)?;
                }
                cached_top = Some(top);
            }
            if bot != top {
                for ch in 0..3 {
                    self.read_row(ch, bot, &mut bot_rows[ch], &mut scratch)?;
                }
            }

            let dst_row = (y as usize) * (out_w as usize) * 3;
            for (x, &(l, r, xw)) in x_map.iter().enumerate() {
                let ixw = 1.0 - xw;
                let px = dst_row + x * 3;
                for ch in 0..3 {
                    let tv = top_rows[ch][l] as f32 * ixw + top_rows[ch][r] as f32 * xw;
                    let bv = if bot == top {
                        tv
                    } else {
                        bot_rows[ch][l] as f32 * ixw + bot_rows[ch][r] as f32 * xw
                    };
                    out_buf[px + ch] = (tv * iyw + bv * yw).round().clamp(0.0, 255.0) as u8;
                }
            }
        }

        Ok(DynamicImage::ImageRgb8(out))
    }

    /// Decode only a single 512x512 (or clipped) viewport tile on demand
    pub fn decode_fast_tile(
        &mut self,
        tile_x: u32,
        tile_y: u32,
        tile_w: u32,
        tile_h: u32,
    ) -> Result<DynamicImage, String> {
        if tile_x >= self.width || tile_y >= self.height {
            return Err("瓦片坐标超出 PSD 范围".into());
        }
        let w = tile_w.min(self.width - tile_x);
        let h = tile_h.min(self.height - tile_y);
        let full_w = self.width as usize;
        let mut r_row = vec![0u8; full_w];
        let mut g_row = vec![0u8; full_w];
        let mut b_row = vec![0u8; full_w];
        let mut scratch = Vec::with_capacity(full_w * 2);
        let mut out = RgbImage::new(w, h);
        let out_buf = out.as_mut();

        for dy in 0..h {
            let sy = tile_y + dy;
            self.read_row(0, sy, &mut r_row, &mut scratch)?;
            self.read_row(1, sy, &mut g_row, &mut scratch)?;
            self.read_row(2, sy, &mut b_row, &mut scratch)?;
            let row_off = (dy as usize) * (w as usize) * 3;
            for dx in 0..w {
                let sx = (tile_x + dx) as usize;
                let p = row_off + (dx as usize) * 3;
                out_buf[p] = r_row[sx];
                out_buf[p + 1] = g_row[sx];
                out_buf[p + 2] = b_row[sx];
            }
        }
        Ok(DynamicImage::ImageRgb8(out))
    }
}

/// Fallback composite decode for complex PSDs (RGBA / CMYK / no saved composite)
pub fn decode_complex_psd(path: &Path) -> Result<DynamicImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取复杂 PSD 失败: {e}"))?;
    let psd = psd::Psd::from_bytes(&bytes).map_err(|e| format!("解析复杂 PSD 失败: {e:?}"))?;
    let rgba = psd.rgba();
    image::RgbaImage::from_raw(psd.width(), psd.height(), rgba)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| "构造 PSD RGBA 图像失败".into())
}

pub fn render_psd_preview_bytes(
    path: &Path,
    max_w: u32,
    max_h: u32,
    prefer_embedded_thumb: bool,
) -> Result<(Vec<u8>, &'static str), String> {
    let mut doc = StreamingPsd::open(path)?;

    if prefer_embedded_thumb {
        if let Some(jpeg) = doc.read_embedded_thumbnail_jpeg()? {
            return Ok((jpeg, "image/jpeg"));
        }
    }

    if doc.is_fast_path() {
        let img = doc.decode_fast_preview(max_w, max_h)?;
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
            .map_err(|e| e.to_string())?;
        return Ok((out, "image/jpeg"));
    }

    let img = decode_complex_psd(path)?;
    let resized = if img.width() > max_w || img.height() > max_h {
        img.thumbnail(max_w, max_h)
    } else {
        img
    };
    let mut out = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok((out, "image/png"))
}

pub fn render_psd_tile_bytes(
    path: &Path,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Result<(Vec<u8>, &'static str), String> {
    let mut doc = StreamingPsd::open(path)?;
    if doc.is_fast_path() {
        let img = doc.decode_fast_tile(x, y, w, h)?;
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
            .map_err(|e| e.to_string())?;
        return Ok((out, "image/jpeg"));
    }

    let img = decode_complex_psd(path)?;
    let cw = w.min(img.width().saturating_sub(x));
    let ch = h.min(img.height().saturating_sub(y));
    let cropped = img.crop_imm(x, y, cw, ch);
    let mut out = Vec::new();
    cropped
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok((out, "image/png"))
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

use crate::models::CacheStats;
use crate::psd;
use image::ImageFormat;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const DEFAULT_MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GB

pub struct ThumbCache {
    pub root: PathBuf,
    pub max_bytes: u64,
}

impl ThumbCache {
    pub fn new() -> Self {
        let base = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("ImageTools")
            .join("thumbs-v1");
        let _ = fs::create_dir_all(&base);
        Self {
            root: base,
            max_bytes: DEFAULT_MAX_CACHE_BYTES,
        }
    }

    fn cache_key(path: &Path, size: u64, mtime_ms: u128, tag: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(path.to_string_lossy().to_lowercase().as_bytes());
        hasher.update(b"|");
        hasher.update(size.to_le_bytes());
        hasher.update(mtime_ms.to_le_bytes());
        hasher.update(tag.as_bytes());
        let digest = hasher.finalize();
        format!("{:x}", digest)
    }

    fn file_sig(path: &Path) -> Result<(u64, u128), String> {
        let meta = fs::metadata(path).map_err(|e| format!("无法访问文件: {e}"))?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        Ok((meta.len(), mtime))
    }

    pub fn get_or_generate_thumbnail(
        &self,
        path: &Path,
        max_dim: u32,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let clamped = max_dim.clamp(64, 1024);
        let (size, mtime) = Self::file_sig(path)?;
        let is_psd = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("psd"))
            .unwrap_or(false);

        let key = Self::cache_key(path, size, mtime, &format!("thumb-{clamped}"));
        let shard = self.root.join(&key[0..2]);
        let jpg_path = shard.join(format!("{key}.jpg"));
        let png_path = shard.join(format!("{key}.png"));

        if let Ok(bytes) = fs::read(&jpg_path) {
            if !bytes.is_empty() {
                return Ok((bytes, "image/jpeg"));
            }
        }
        if let Ok(bytes) = fs::read(&png_path) {
            if !bytes.is_empty() {
                return Ok((bytes, "image/png"));
            }
        }

        let (bytes, mime) = if is_psd {
            psd::render_psd_preview_bytes(path, clamped, clamped, true)?
        } else {
            let img = image::open(path).map_err(|e| format!("解码图片失败: {e}"))?;
            let thumb = img.thumbnail(clamped, clamped);
            let mut out = Vec::new();
            let has_alpha = thumb.color().has_alpha();
            if has_alpha {
                thumb
                    .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                (out, "image/png")
            } else {
                thumb
                    .to_rgb8()
                    .write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
                    .map_err(|e| e.to_string())?;
                (out, "image/jpeg")
            }
        };

        let _ = fs::create_dir_all(&shard);
        let target = if mime == "image/png" { &png_path } else { &jpg_path };
        let _ = fs::write(target, &bytes);
        Ok((bytes, mime))
    }

    pub fn get_or_generate_psd_preview(
        &self,
        path: &Path,
        max_w: u32,
        max_h: u32,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let (size, mtime) = Self::file_sig(path)?;
        let key = Self::cache_key(path, size, mtime, &format!("psd-prev-{max_w}x{max_h}"));
        let shard = self.root.join(&key[0..2]);
        let jpg_path = shard.join(format!("{key}.jpg"));
        let png_path = shard.join(format!("{key}.png"));

        if let Ok(bytes) = fs::read(&jpg_path) {
            if !bytes.is_empty() {
                return Ok((bytes, "image/jpeg"));
            }
        }
        if let Ok(bytes) = fs::read(&png_path) {
            if !bytes.is_empty() {
                return Ok((bytes, "image/png"));
            }
        }

        let (bytes, mime) = psd::render_psd_preview_bytes(path, max_w, max_h, false)?;
        let _ = fs::create_dir_all(&shard);
        let target = if mime == "image/png" { &png_path } else { &jpg_path };
        let _ = fs::write(target, &bytes);
        Ok((bytes, mime))
    }

    pub fn get_or_generate_psd_tile(
        &self,
        path: &Path,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let (size, mtime) = Self::file_sig(path)?;
        let key = Self::cache_key(path, size, mtime, &format!("psd-tile-{x}-{y}-{w}x{h}"));
        let shard = self.root.join(&key[0..2]);
        let jpg_path = shard.join(format!("{key}.jpg"));
        let png_path = shard.join(format!("{key}.png"));

        if let Ok(bytes) = fs::read(&jpg_path) {
            if !bytes.is_empty() {
                return Ok((bytes, "image/jpeg"));
            }
        }
        if let Ok(bytes) = fs::read(&png_path) {
            if !bytes.is_empty() {
                return Ok((bytes, "image/png"));
            }
        }

        let (bytes, mime) = psd::render_psd_tile_bytes(path, x, y, w, h)?;
        let _ = fs::create_dir_all(&shard);
        let target = if mime == "image/png" { &png_path } else { &jpg_path };
        let _ = fs::write(target, &bytes);
        Ok((bytes, mime))
    }

    pub fn stats(&self) -> CacheStats {
        let mut count = 0usize;
        let mut total = 0u64;
        for entry in walkdir::WalkDir::new(&self.root).into_iter().flatten() {
            if entry.file_type().is_file() {
                count += 1;
                total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
        CacheStats {
            cache_dir: self.root.to_string_lossy().into_owned(),
            file_count: count,
            size_bytes: total,
            max_size_bytes: self.max_bytes,
        }
    }

    pub fn clear(&self) -> CacheStats {
        let _ = fs::remove_dir_all(&self.root);
        let _ = fs::create_dir_all(&self.root);
        self.stats()
    }
}

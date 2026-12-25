use crate::models::{ImageItem, ImageMetadata, ScanBatchEvent, ScanDoneEvent, ScanIssue};
use chrono::{DateTime, Utc};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use walkdir::WalkDir;

pub fn is_supported_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "psd"
    )
}

pub fn build_image_item(file_path: &Path, root_path: &Path) -> Result<ImageItem, String> {
    let meta = fs::metadata(file_path).map_err(|e| format!("读取文件信息失败: {e}"))?;
    if !meta.is_file() {
        return Err("不是普通文件".into());
    }

    let name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path_str = file_path.to_string_lossy().into_owned();
    let relative_path = file_path
        .strip_prefix(root_path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| name.clone());
    let directory = file_path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = file_path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();
    let is_psd = extension == "PSD";

    let modified_sys = meta.modified().unwrap_or(UNIX_EPOCH);
    let modified_ms = modified_sys
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let modified_at: String = DateTime::<Utc>::from(modified_sys).to_rfc3339();

    Ok(ImageItem {
        id: path_str.clone(),
        name,
        path: path_str,
        relative_path,
        directory,
        extension,
        size_bytes: meta.len(),
        modified_at,
        modified_ms,
        width: None,
        height: None,
        is_psd,
    })
}

/// Reads image dimensions from file header only (only reads first few bytes, instant even for 1GB+ files)
pub fn read_image_metadata(file_path: &Path) -> ImageMetadata {
    let path_str = file_path.to_string_lossy().into_owned();
    match imagesize::size(file_path) {
        Ok(dim) if dim.width > 0 && dim.height > 0 => ImageMetadata {
            path: path_str,
            width: Some(dim.width as u32),
            height: Some(dim.height as u32),
            can_preview: true,
        },
        _ => ImageMetadata {
            path: path_str,
            width: None,
            height: None,
            can_preview: false,
        },
    }
}

/// Ultra-fast streaming directory scan:
/// - Runs on a dedicated OS thread completely isolated from the global Rayon pool
///   (so heavy PSD/thumbnail decoding can NEVER stall or starve directory scanning!)
/// - Flushes batches both by count (first 80 immediately, then 800) AND by elapsed time (120ms),
///   so directories containing many non-image files still paint found images right away.
/// - Always emits `scan:done` on completion or error if still active.
pub fn spawn_directory_scan(
    app: AppHandle,
    active_scan_id: Arc<AtomicU64>,
    scan_id: u64,
    root_path: PathBuf,
    recursive: bool,
) {
    std::thread::spawn(move || {
        let started = Instant::now();
        let root_str = root_path.to_string_lossy().into_owned();
        let mut issues: Vec<ScanIssue> = Vec::new();
        let mut total_count = 0usize;

        let run_result = catch_unwind(AssertUnwindSafe(|| {
            let mut first_flushed = false;
            let mut last_flush = Instant::now();
            let mut pending_paths: Vec<PathBuf> = Vec::with_capacity(800);

            let walker = if recursive {
                WalkDir::new(&root_path)
            } else {
                WalkDir::new(&root_path).max_depth(1)
            };

            let flush_batch = |paths: &mut Vec<PathBuf>,
                               total: &mut usize,
                               issues_out: &mut Vec<ScanIssue>|
             -> bool {
                if active_scan_id.load(Ordering::Relaxed) != scan_id {
                    return false;
                }
                if paths.is_empty() {
                    return true;
                }

                let mut batch_items = Vec::with_capacity(paths.len());
                for p in paths.drain(..) {
                    if active_scan_id.load(Ordering::Relaxed) != scan_id {
                        return false;
                    }
                    match build_image_item(&p, &root_path) {
                        Ok(item) => batch_items.push(item),
                        Err(reason) => issues_out.push(ScanIssue {
                            path: p.to_string_lossy().into_owned(),
                            reason,
                        }),
                    }
                }

                if !batch_items.is_empty() {
                    *total += batch_items.len();
                    let _ = app.emit(
                        "scan:batch",
                        ScanBatchEvent {
                            scan_id,
                            root_path: root_str.clone(),
                            images: batch_items,
                        },
                    );
                }
                true
            };

            for entry in walker {
                if active_scan_id.load(Ordering::Relaxed) != scan_id {
                    return false;
                }
                match entry {
                    Ok(e) => {
                        if e.file_type().is_file() && is_supported_image(e.path()) {
                            pending_paths.push(e.into_path());
                        }
                    }
                    Err(err) => {
                        issues.push(ScanIssue {
                            path: err
                                .path()
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or_else(|| root_str.clone()),
                            reason: err.to_string(),
                        });
                    }
                }

                if !pending_paths.is_empty() {
                    let threshold = if first_flushed { 800 } else { 80 };
                    let time_due = last_flush.elapsed() >= Duration::from_millis(120);
                    if pending_paths.len() >= threshold || time_due {
                        first_flushed = true;
                        last_flush = Instant::now();
                        if !flush_batch(&mut pending_paths, &mut total_count, &mut issues) {
                            return false;
                        }
                    }
                }
            }

            flush_batch(&mut pending_paths, &mut total_count, &mut issues)
        }));

        if run_result.is_err() {
            issues.push(ScanIssue {
                path: root_str.clone(),
                reason: "目录扫描线程发生异常中断".into(),
            });
        }

        if active_scan_id.load(Ordering::Relaxed) == scan_id {
            let _ = app.emit(
                "scan:done",
                ScanDoneEvent {
                    scan_id,
                    root_path: root_str,
                    total_count,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    issues,
                },
            );
        }
    });
}

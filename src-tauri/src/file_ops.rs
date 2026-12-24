use crate::models::{
    BatchRenameOptions, BatchRenamePreviewItem, BatchRenamePreviewResult, FavoriteInvalidItem,
    FavoritesResolveResult, FileOpFailure, FileOpResult, FileOpSuccess, ImageItem, RenameResult,
};
use crate::scanner::{build_image_item, is_supported_image, read_image_metadata};
use rayon::prelude::*;
use regex::RegexBuilder;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn validate_file_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("文件名不能为空".into());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("文件名不能为 . 或 ..".into());
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err("文件名不能以空格或点号结尾".into());
    }
    for ch in name.chars() {
        if (ch as u32) < 32 || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            return Err(format!("文件名包含非法字符: {ch}"));
        }
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem.as_str()) {
        return Err(format!("文件名使用了系统保留名称: {stem}"));
    }
    Ok(())
}

fn normalize_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn unique_target_path(target_dir: &Path, file_name: &str) -> PathBuf {
    let candidate = target_dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(file_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    for idx in 1..=9999 {
        let next_name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let next_path = target_dir.join(next_name);
        if !next_path.exists() {
            return next_path;
        }
    }
    target_dir.join(format!("{stem}_copy.{ext}"))
}

pub fn rename_image(
    source_path: &str,
    new_name: &str,
    root_path: Option<&str>,
) -> Result<RenameResult, String> {
    validate_file_name(new_name)?;
    let src = PathBuf::from(source_path);
    if !src.exists() {
        return Err("源文件不存在".into());
    }
    let parent = src.parent().ok_or_else(|| "无法获取父目录".to_string())?;
    let target = parent.join(new_name.trim());

    if target == src {
        let root = root_path.map(Path::new).unwrap_or(parent);
        let item = build_image_item(&src, root)?;
        return Ok(RenameResult {
            old_path: source_path.to_string(),
            item,
        });
    }

    let same_case_insensitive = normalize_key(&src) == normalize_key(&target);
    if target.exists() && !same_case_insensitive {
        return Err("目标目录已存在同名文件".into());
    }

    if same_case_insensitive {
        // Two-step rename on case-insensitive filesystems (Windows/macOS)
        let tmp = parent.join(format!(
            ".__imagetools_tmp_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::rename(&src, &tmp).map_err(|e| format!("重命名失败: {e}"))?;
        if let Err(e) = fs::rename(&tmp, &target) {
            let _ = fs::rename(&tmp, &src);
            return Err(format!("重命名失败: {e}"));
        }
    } else {
        fs::rename(&src, &target).map_err(|e| format!("重命名失败: {e}"))?;
    }

    let root = root_path.map(Path::new).unwrap_or(parent);
    let mut item = build_image_item(&target, root)?;
    let meta = read_image_metadata(&target);
    item.width = meta.width;
    item.height = meta.height;

    Ok(RenameResult {
        old_path: source_path.to_string(),
        item,
    })
}

pub fn preview_batch_rename(
    source_paths: &[String],
    options: &BatchRenameOptions,
) -> BatchRenamePreviewResult {
    let regex_res = if options.pattern.is_empty() {
        Ok(None)
    } else {
        RegexBuilder::new(&options.pattern)
            .case_insensitive(!options.case_sensitive)
            .build()
            .map(Some)
            .map_err(|e| format!("正则表达式无效: {e}"))
    };

    let source_keys: HashSet<String> = source_paths
        .iter()
        .map(|p| normalize_key(Path::new(p)))
        .collect();

    let has_explicit_ext = options.prefix.contains("{ext}")
        || options.suffix.contains("{ext}")
        || options.replacement.contains("{ext}");

    let mut items = Vec::with_capacity(source_paths.len());
    let mut target_counts: HashMap<String, usize> = HashMap::new();

    for (idx, src_str) in source_paths.iter().enumerate() {
        let src = Path::new(src_str);
        let original_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| src_str.clone());
        let parent = src.parent().unwrap_or_else(|| Path::new(""));
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| original_name.clone());
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();

        if let Err(ref err_msg) = regex_res {
            items.push(BatchRenamePreviewItem {
                source_path: src_str.clone(),
                original_name: original_name.clone(),
                target_name: original_name,
                target_path: src_str.clone(),
                status: "invalid".into(),
                reason: Some(err_msg.clone()),
            });
            continue;
        }

        let replaced = match &regex_res {
            Ok(Some(re)) => re
                .replace_all(&stem, options.replacement.as_str())
                .into_owned(),
            _ => stem.clone(),
        };

        let num = options.start_index + idx as i64;
        let index_str = if options.padding > 0 {
            format!("{:0width$}", num, width = options.padding)
        } else {
            num.to_string()
        };

        let mut composed = format!("{}{}{}", options.prefix, replaced, options.suffix)
            .replace("{name}", &stem)
            .replace("{index}", &index_str)
            .replace("{ext}", &ext);

        if !has_explicit_ext && !ext.is_empty() {
            composed.push('.');
            composed.push_str(&ext);
        }

        let target_path = parent.join(&composed);
        let target_path_str = target_path.to_string_lossy().into_owned();
        let target_key = normalize_key(&target_path);

        let (status, reason) = if let Err(err) = validate_file_name(&composed) {
            ("invalid".to_string(), Some(err))
        } else if target_path_str == *src_str {
            ("unchanged".to_string(), None)
        } else if target_path.exists() && !source_keys.contains(&target_key) {
            ("exists".to_string(), Some("目标文件已存在".into()))
        } else {
            ("ready".to_string(), None)
        };

        if status != "invalid" {
            *target_counts.entry(target_key).or_insert(0) += 1;
        }

        items.push(BatchRenamePreviewItem {
            source_path: src_str.clone(),
            original_name,
            target_name: composed,
            target_path: target_path_str,
            status,
            reason,
        });
    }

    let mut has_blocking_errors = false;
    for item in &mut items {
        if item.status == "ready" || item.status == "unchanged" {
            let key = normalize_key(Path::new(&item.target_path));
            if target_counts.get(&key).copied().unwrap_or(0) > 1 {
                item.status = "duplicate".into();
                item.reason = Some("批量结果中存在重复文件名".into());
            }
        }
        if matches!(item.status.as_str(), "invalid" | "exists" | "duplicate") {
            has_blocking_errors = true;
        }
    }

    BatchRenamePreviewResult {
        items,
        has_blocking_errors,
    }
}

pub fn execute_batch_rename(
    items: &[BatchRenamePreviewItem],
    root_path: Option<&str>,
) -> FileOpResult {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    // Two-phase rename to avoid chain collisions (e.g. 1->2, 2->3)
    let mut staged: Vec<(&BatchRenamePreviewItem, PathBuf)> = Vec::new();
    let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);

    for (idx, item) in items.iter().enumerate() {
        if item.status == "unchanged" {
            continue;
        }
        if item.status != "ready" {
            failed.push(FileOpFailure {
                source_path: item.source_path.clone(),
                reason: item
                    .reason
                    .clone()
                    .unwrap_or_else(|| "当前项不可重命名".into()),
            });
            continue;
        }

        let src = Path::new(&item.source_path);
        let Some(parent) = src.parent() else {
            failed.push(FileOpFailure {
                source_path: item.source_path.clone(),
                reason: "无法获取父目录".into(),
            });
            continue;
        };
        let tmp = parent.join(format!(".__imagetools_batch_{}_{}_{}", std::process::id(), stamp, idx));
        match fs::rename(src, &tmp) {
            Ok(_) => staged.push((item, tmp)),
            Err(e) => failed.push(FileOpFailure {
                source_path: item.source_path.clone(),
                reason: format!("重命名失败: {e}"),
            }),
        }
    }

    for (item, tmp) in staged {
        let target = Path::new(&item.target_path);
        match fs::rename(&tmp, target) {
            Ok(_) => {
                let root = root_path
                    .map(Path::new)
                    .or_else(|| target.parent())
                    .unwrap_or_else(|| Path::new(""));
                let built = build_image_item(target, root).ok().map(|mut img| {
                    let meta = read_image_metadata(target);
                    img.width = meta.width;
                    img.height = meta.height;
                    img
                });
                succeeded.push(FileOpSuccess {
                    source_path: item.source_path.clone(),
                    target_path: item.target_path.clone(),
                    item: built,
                });
            }
            Err(e) => {
                let _ = fs::rename(&tmp, Path::new(&item.source_path));
                failed.push(FileOpFailure {
                    source_path: item.source_path.clone(),
                    reason: format!("写入目标名称失败: {e}"),
                });
            }
        }
    }

    FileOpResult {
        kind: "batch-rename".into(),
        target_directory: None,
        succeeded,
        failed,
    }
}

pub fn copy_files(
    source_paths: &[String],
    target_dir: &str,
    root_path: Option<&str>,
) -> FileOpResult {
    let dest_root = Path::new(target_dir);
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    if let Err(e) = fs::create_dir_all(dest_root) {
        for src in source_paths {
            failed.push(FileOpFailure {
                source_path: src.clone(),
                reason: format!("无法创建目标目录: {e}"),
            });
        }
        return FileOpResult {
            kind: "copy".into(),
            target_directory: Some(target_dir.to_string()),
            succeeded,
            failed,
        };
    }

    for src_str in source_paths {
        let src = Path::new(src_str);
        let Some(file_name) = src.file_name().and_then(|n| n.to_str()) else {
            failed.push(FileOpFailure {
                source_path: src_str.clone(),
                reason: "无效的文件路径".into(),
            });
            continue;
        };
        let target = unique_target_path(dest_root, file_name);
        match fs::copy(src, &target) {
            Ok(_) => {
                let root = root_path.map(Path::new).unwrap_or(dest_root);
                let built = build_image_item(&target, root).ok();
                succeeded.push(FileOpSuccess {
                    source_path: src_str.clone(),
                    target_path: target.to_string_lossy().into_owned(),
                    item: built,
                });
            }
            Err(e) => failed.push(FileOpFailure {
                source_path: src_str.clone(),
                reason: format!("复制失败: {e}"),
            }),
        }
    }

    FileOpResult {
        kind: "copy".into(),
        target_directory: Some(target_dir.to_string()),
        succeeded,
        failed,
    }
}

pub fn move_files(
    source_paths: &[String],
    target_dir: &str,
    root_path: Option<&str>,
) -> FileOpResult {
    let dest_root = Path::new(target_dir);
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    if let Err(e) = fs::create_dir_all(dest_root) {
        for src in source_paths {
            failed.push(FileOpFailure {
                source_path: src.clone(),
                reason: format!("无法创建目标目录: {e}"),
            });
        }
        return FileOpResult {
            kind: "move".into(),
            target_directory: Some(target_dir.to_string()),
            succeeded,
            failed,
        };
    }

    for src_str in source_paths {
        let src = Path::new(src_str);
        let Some(file_name) = src.file_name().and_then(|n| n.to_str()) else {
            failed.push(FileOpFailure {
                source_path: src_str.clone(),
                reason: "无效的文件路径".into(),
            });
            continue;
        };
        let target = unique_target_path(dest_root, file_name);
        let res = match fs::rename(src, &target) {
            Ok(_) => Ok(()),
            Err(_) => fs::copy(src, &target)
                .and_then(|_| fs::remove_file(src)),
        };

        match res {
            Ok(_) => {
                let root = root_path.map(Path::new).unwrap_or(dest_root);
                let built = build_image_item(&target, root).ok();
                succeeded.push(FileOpSuccess {
                    source_path: src_str.clone(),
                    target_path: target.to_string_lossy().into_owned(),
                    item: built,
                });
            }
            Err(e) => failed.push(FileOpFailure {
                source_path: src_str.clone(),
                reason: format!("移动失败: {e}"),
            }),
        }
    }

    FileOpResult {
        kind: "move".into(),
        target_directory: Some(target_dir.to_string()),
        succeeded,
        failed,
    }
}

pub fn delete_files(source_paths: &[String], permanent: bool) -> FileOpResult {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    for src_str in source_paths {
        let src = Path::new(src_str);
        let res = if permanent {
            fs::remove_file(src).map_err(|e| e.to_string())
        } else {
            trash::delete(src).map_err(|e| e.to_string())
        };

        match res {
            Ok(_) => succeeded.push(FileOpSuccess {
                source_path: src_str.clone(),
                target_path: String::new(),
                item: None,
            }),
            Err(reason) => failed.push(FileOpFailure {
                source_path: src_str.clone(),
                reason,
            }),
        }
    }

    FileOpResult {
        kind: if permanent { "permanent-delete" } else { "trash" }.into(),
        target_directory: None,
        succeeded,
        failed,
    }
}

pub fn resolve_favorites(paths: &[String]) -> FavoritesResolveResult {
    let results: Vec<Result<ImageItem, FavoriteInvalidItem>> = paths
        .par_iter()
        .map(|p| {
            let path = Path::new(p);
            if !path.exists() {
                return Err(FavoriteInvalidItem {
                    path: p.clone(),
                    reason: "文件不存在或已被移动".into(),
                });
            }
            if !is_supported_image(path) {
                return Err(FavoriteInvalidItem {
                    path: p.clone(),
                    reason: "不是受支持的图片格式".into(),
                });
            }
            let parent = path.parent().unwrap_or_else(|| Path::new(""));
            match build_image_item(path, parent) {
                Ok(mut item) => {
                    let meta = read_image_metadata(path);
                    item.width = meta.width;
                    item.height = meta.height;
                    Ok(item)
                }
                Err(reason) => Err(FavoriteInvalidItem {
                    path: p.clone(),
                    reason,
                }),
            }
        })
        .collect();

    let mut items = Vec::new();
    let mut invalid = Vec::new();
    for res in results {
        match res {
            Ok(item) => items.push(item),
            Err(inv) => invalid.push(inv),
        }
    }

    FavoritesResolveResult { items, invalid }
}

pub fn reveal_in_explorer(path: &str) -> Result<(), String> {
    let target = Path::new(path);
    if !target.exists() {
        return Err("文件或目录不存在".into());
    }

    #[cfg(target_os = "windows")]
    {
        if target.is_file() {
            Command::new("explorer")
                .arg(format!("/select,{}", target.display()))
                .spawn()
                .map_err(|e| format!("无法打开资源管理器: {e}"))?;
        } else {
            Command::new("explorer")
                .arg(target)
                .spawn()
                .map_err(|e| format!("无法打开资源管理器: {e}"))?;
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if target.is_file() {
            cmd.arg("-R").arg(target);
        } else {
            cmd.arg(target);
        }
        cmd.spawn().map_err(|e| format!("无法打开 Finder: {e}"))?;
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = if target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("无法打开文件管理器: {e}"))?;
    }

    Ok(())
}

mod duplicates;
mod file_assoc;
mod file_ops;
pub mod models;
pub mod psd;
pub mod scanner;
pub mod thumb_cache;
pub mod thumbnail_cli;
mod updater;
mod visual_index;

use models::{
    ApplyAssociationResult, BatchRenameOptions, BatchRenamePreviewItem, BatchRenamePreviewResult,
    CacheStats, DuplicateScanResult, FavoritesResolveResult, FileAssociationState, FileOpResult,
    ImageItem, ImageMetadata, PsdInfo, RenameResult, ScanStarted, UpdateInfo, VisualIndexState,
    VisualSearchResult,
};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, State};
use thumb_cache::ThumbCache;
use visual_index::VisualIndexManager;

struct AppState {
    thumb_cache: Arc<ThumbCache>,
    visual_index: Arc<VisualIndexManager>,
    active_scan_id: Arc<AtomicU64>,
    update_cancel_flag: Arc<AtomicBool>,
    initial_file: Option<String>,
}

fn parse_query_params(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let dk = urlencoding::decode(k)
                .map(|s| s.into_owned())
                .unwrap_or_else(|_| k.to_string());
            let dv = urlencoding::decode(v)
                .map(|s| s.into_owned())
                .unwrap_or_else(|_| v.to_string());
            map.insert(dk, dv);
        }
    }
    map
}

fn serve_raw_image(cache: &ThumbCache, path: &Path) -> Result<(Vec<u8>, &'static str), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "jpg" | "jpeg" => Ok((fs::read(path).map_err(|e| e.to_string())?, "image/jpeg")),
        "png" => Ok((fs::read(path).map_err(|e| e.to_string())?, "image/png")),
        "gif" => Ok((fs::read(path).map_err(|e| e.to_string())?, "image/gif")),
        "webp" => Ok((fs::read(path).map_err(|e| e.to_string())?, "image/webp")),
        "bmp" => Ok((fs::read(path).map_err(|e| e.to_string())?, "image/bmp")),
        "tif" | "tiff" => {
            // Browsers/WebView2 cannot render TIFF directly in <img>; convert to PNG
            let img = image::open(path).map_err(|e| format!("TIFF 解码失败: {e}"))?;
            let mut out = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            Ok((out, "image/png"))
        }
        "psd" => cache.get_or_generate_psd_preview(path, 2560, 2560),
        _ => Err("不支持的图片格式".into()),
    }
}

#[tauri::command]
fn get_initial_open_path(state: State<'_, AppState>) -> Option<String> {
    state.initial_file.clone()
}

#[tauri::command]
async fn pick_folder() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择图片目录")
            .pick_folder()
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
async fn pick_folders() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择一个或多个目录")
            .pick_folders()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn pick_image_file() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择图片文件")
            .add_filter(
                "图片文件",
                &["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "psd"],
            )
            .pick_file()
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
fn start_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    target_path: String,
    recursive: Option<bool>,
    scan_id: Option<u64>,
) -> Result<ScanStarted, String> {
    let input = PathBuf::from(&target_path);
    if !input.exists() {
        return Err("路径不存在".into());
    }

    let (root_path, target_image_path) = if input.is_file() {
        let parent = input
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "无法获取文件所在目录".to_string())?;
        (parent, Some(target_path))
    } else {
        (input, None)
    };

    let scan_id = match scan_id {
        Some(id) => {
            state.active_scan_id.store(id, Ordering::SeqCst);
            id
        }
        None => state.active_scan_id.fetch_add(1, Ordering::SeqCst) + 1,
    };
    scanner::spawn_directory_scan(
        app,
        Arc::clone(&state.active_scan_id),
        scan_id,
        root_path.clone(),
        recursive.unwrap_or(true),
    );

    Ok(ScanStarted {
        scan_id,
        root_path: root_path.to_string_lossy().into_owned(),
        target_image_path,
    })
}

#[tauri::command]
fn cancel_scan(state: State<'_, AppState>) {
    // 0 = cancelled; stops any in-flight scan without colliding with future frontend scan IDs
    state.active_scan_id.store(0, Ordering::SeqCst);
}

#[tauri::command]
async fn read_metadata_batch(paths: Vec<String>) -> Vec<ImageMetadata> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .par_iter()
            .map(|p| scanner::read_image_metadata(Path::new(p)))
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn get_psd_info(path: String) -> Result<PsdInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&path);
        let doc = psd::StreamingPsd::open_header_only(p)?;
        Ok(doc.info(p))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_cache_stats(state: State<'_, AppState>) -> Result<CacheStats, String> {
    let cache = Arc::clone(&state.thumb_cache);
    tauri::async_runtime::spawn_blocking(move || cache.stats())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn clear_cache(state: State<'_, AppState>) -> Result<CacheStats, String> {
    let cache = Arc::clone(&state.thumb_cache);
    tauri::async_runtime::spawn_blocking(move || cache.clear())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn resolve_favorites(paths: Vec<String>) -> Result<FavoritesResolveResult, String> {
    tauri::async_runtime::spawn_blocking(move || file_ops::resolve_favorites(&paths))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rename_image(
    source_path: String,
    new_name: String,
    root_path: Option<String>,
) -> Result<RenameResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        file_ops::rename_image(&source_path, &new_name, root_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_batch_rename(
    source_paths: Vec<String>,
    options: BatchRenameOptions,
) -> Result<BatchRenamePreviewResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        file_ops::preview_batch_rename(&source_paths, &options)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn execute_batch_rename(
    items: Vec<BatchRenamePreviewItem>,
    root_path: Option<String>,
) -> Result<FileOpResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        file_ops::execute_batch_rename(&items, root_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn copy_files(
    source_paths: Vec<String>,
    target_dir: String,
    root_path: Option<String>,
) -> Result<FileOpResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        file_ops::copy_files(&source_paths, &target_dir, root_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn move_files(
    source_paths: Vec<String>,
    target_dir: String,
    root_path: Option<String>,
) -> Result<FileOpResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        file_ops::move_files(&source_paths, &target_dir, root_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_files(source_paths: Vec<String>, permanent: bool) -> Result<FileOpResult, String> {
    tauri::async_runtime::spawn_blocking(move || file_ops::delete_files(&source_paths, permanent))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    file_ops::reveal_in_explorer(&path)
}

#[tauri::command]
async fn scan_duplicates(
    root_paths: Vec<String>,
    include_similar: bool,
    max_hamming: Option<u32>,
) -> Result<DuplicateScanResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        duplicates::scan_duplicates(&root_paths, include_similar, max_hamming.unwrap_or(6))
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn visual_get_state(state: State<'_, AppState>) -> VisualIndexState {
    state.visual_index.get_state()
}

#[tauri::command]
fn visual_add_scopes(state: State<'_, AppState>, paths: Vec<String>) -> VisualIndexState {
    state.visual_index.add_scopes(paths)
}

#[tauri::command]
fn visual_toggle_scope(
    state: State<'_, AppState>,
    scope_id: String,
    enabled: bool,
) -> VisualIndexState {
    state.visual_index.toggle_scope(&scope_id, enabled)
}

#[tauri::command]
fn visual_remove_scope(state: State<'_, AppState>, scope_id: String) -> VisualIndexState {
    state.visual_index.remove_scope(&scope_id)
}

#[tauri::command]
fn visual_clear_index(state: State<'_, AppState>) -> VisualIndexState {
    state.visual_index.clear_index()
}

#[tauri::command]
fn visual_cancel_index(state: State<'_, AppState>) {
    state.visual_index.cancel_indexing();
}

#[tauri::command]
fn visual_refresh_index(app: AppHandle, state: State<'_, AppState>) -> VisualIndexState {
    state.visual_index.start_refresh(app);
    state.visual_index.get_state()
}

#[tauri::command]
async fn visual_search_by_image(
    state: State<'_, AppState>,
    query_path: String,
    limit: Option<usize>,
) -> Result<VisualSearchResult, String> {
    let mgr = Arc::clone(&state.visual_index);
    tauri::async_runtime::spawn_blocking(move || {
        mgr.search_by_image(&query_path, limit.unwrap_or(60))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn visual_search_by_text(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<VisualSearchResult, String> {
    let mgr = Arc::clone(&state.visual_index);
    tauri::async_runtime::spawn_blocking(move || mgr.search_by_text(&query, limit.unwrap_or(60)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_single_image_item(path: String) -> Result<ImageItem, String> {
    let p = Path::new(&path);
    let parent = p.parent().unwrap_or_else(|| Path::new(""));
    let mut item = scanner::build_image_item(p, parent)?;
    let meta = scanner::read_image_metadata(p);
    item.width = meta.width;
    item.height = meta.height;
    Ok(item)
}

#[tauri::command]
async fn get_file_associations() -> Result<FileAssociationState, String> {
    tauri::async_runtime::spawn_blocking(file_assoc::get_file_associations)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn apply_file_associations(extensions: Vec<String>) -> Result<ApplyAssociationResult, String> {
    tauri::async_runtime::spawn_blocking(move || file_assoc::apply_file_associations(extensions))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_system_default_apps() -> Result<(), String> {
    file_assoc::open_system_default_apps()
}

#[tauri::command]
fn get_app_version() -> String {
    updater::current_version().to_string()
}

#[tauri::command]
async fn check_for_updates() -> Result<UpdateInfo, String> {
    tauri::async_runtime::spawn_blocking(updater::check_for_updates)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_and_install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_url: String,
    asset_name: String,
    expected_size: Option<u64>,
) -> Result<String, String> {
    let cancel = Arc::clone(&state.update_cancel_flag);
    tauri::async_runtime::spawn_blocking(move || {
        updater::download_and_install_update(&app, cancel, asset_url, asset_name, expected_size)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_update_download(state: State<'_, AppState>) {
    state.update_cancel_flag.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn open_release_url(url: String) -> Result<(), String> {
    updater::open_release_url(&url)
}

pub fn run() {
    let thumb_cache = Arc::new(ThumbCache::new());
    let visual_index = Arc::new(VisualIndexManager::new());
    let protocol_cache = Arc::clone(&thumb_cache);

    let initial_file = std::env::args().skip(1).find_map(|arg| {
        if arg.starts_with('-') {
            return None;
        }
        let normalized = thumbnail_cli::normalize_file_arg(&arg);
        if !normalized.is_empty() && Path::new(&normalized).exists() {
            Some(normalized)
        } else {
            None
        }
    });

    let state = AppState {
        thumb_cache,
        visual_index,
        active_scan_id: Arc::new(AtomicU64::new(0)),
        update_cancel_flag: Arc::new(AtomicBool::new(false)),
        initial_file,
    };

    let protocol_pool = Arc::new(
        rayon::ThreadPoolBuilder::new()
            .num_threads(
                std::thread::available_parallelism()
                    .map(|n| n.get().clamp(2, 6))
                    .unwrap_or(4),
            )
            .thread_name(|i| format!("imgtool-proto-{i}"))
            .build()
            .expect("failed to build protocol thread pool"),
    );

    tauri::Builder::default()
        .manage(state)
        .register_asynchronous_uri_scheme_protocol("imgtool", move |_ctx, request, responder| {
            let cache = Arc::clone(&protocol_cache);
            let pool = Arc::clone(&protocol_pool);
            let uri_path = request.uri().path().to_string();
            let query_str = request.uri().query().unwrap_or("").to_string();

            pool.spawn(move || {
                let params = parse_query_params(&query_str);
                let Some(file_path) = params.get("path") else {
                    let resp = tauri::http::Response::builder()
                        .status(400)
                        .header("Access-Control-Allow-Origin", "*")
                        .body(b"Missing path parameter".to_vec())
                        .unwrap();
                    responder.respond(resp);
                    return;
                };

                let p = Path::new(file_path);
                let result = match uri_path.as_str() {
                    "/thumb" => {
                        let max_dim = params
                            .get("max")
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(360);
                        cache.get_or_generate_thumbnail(p, max_dim)
                    }
                    "/raw" => serve_raw_image(&cache, p),
                    "/psd-preview" => {
                        let max_w = params
                            .get("w")
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(2560);
                        let max_h = params
                            .get("h")
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(2560);
                        cache.get_or_generate_psd_preview(p, max_w, max_h)
                    }
                    "/psd-tile" => {
                        let x = params.get("x").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                        let y = params.get("y").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                        let w = params.get("w").and_then(|v| v.parse::<u32>().ok()).unwrap_or(512);
                        let h = params.get("h").and_then(|v| v.parse::<u32>().ok()).unwrap_or(512);
                        let dw = params.get("dw").and_then(|v| v.parse::<u32>().ok());
                        let dh = params.get("dh").and_then(|v| v.parse::<u32>().ok());
                        cache.get_or_generate_psd_tile(p, x, y, w, h, dw, dh)
                    }
                    _ => Err("Unknown imgtool route".into()),
                };

                match result {
                    Ok((bytes, mime)) => {
                        let resp = tauri::http::Response::builder()
                            .status(200)
                            .header("Content-Type", mime)
                            .header("Cache-Control", "public, max-age=86400")
                            .header("Access-Control-Allow-Origin", "*")
                            .body(bytes)
                            .unwrap();
                        responder.respond(resp);
                    }
                    Err(err) => {
                        let resp = tauri::http::Response::builder()
                            .status(404)
                            .header("Content-Type", "text/plain; charset=utf-8")
                            .header("Access-Control-Allow-Origin", "*")
                            .body(err.into_bytes())
                            .unwrap();
                        responder.respond(resp);
                    }
                }
            });
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_open_path,
            pick_folder,
            pick_folders,
            pick_image_file,
            start_scan,
            cancel_scan,
            read_metadata_batch,
            get_psd_info,
            get_cache_stats,
            clear_cache,
            resolve_favorites,
            rename_image,
            preview_batch_rename,
            execute_batch_rename,
            copy_files,
            move_files,
            delete_files,
            reveal_in_explorer,
            scan_duplicates,
            visual_get_state,
            visual_add_scopes,
            visual_toggle_scope,
            visual_remove_scope,
            visual_clear_index,
            visual_cancel_index,
            visual_refresh_index,
            visual_search_by_image,
            visual_search_by_text,
            get_single_image_item,
            get_file_associations,
            apply_file_associations,
            open_system_default_apps,
            get_app_version,
            check_for_updates,
            download_and_install_update,
            cancel_update_download,
            open_release_url,
        ])
        .build(tauri::generate_context!())
        .expect("error while building ImageTools")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = event {
                use tauri::Emitter;
                if let Some(path) = urls
                    .into_iter()
                    .find_map(|u| u.to_file_path().ok())
                    .map(|p| p.to_string_lossy().into_owned())
                {
                    let _ = app_handle.emit("app:open-file", path);
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app_handle, event);
        });
}

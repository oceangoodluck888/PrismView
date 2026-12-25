use crate::models::{UpdateInfo, UpdateProgressEvent};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const REPO_OWNER: &str = "oceangoodluck888";
const REPO_NAME: &str = "PrismView";
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/oceangoodluck888/PrismView/releases/latest";
const RELEASES_PAGE_URL: &str = "https://github.com/oceangoodluck888/PrismView/releases";

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Parses a version string such as `"v1.0.2"` or `"1.2.10-beta.1"` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

fn is_allowed_download_url(url: &str) -> bool {
    url.starts_with(&format!("https://github.com/{REPO_OWNER}/{REPO_NAME}/"))
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn is_allowed_external_url(url: &str) -> bool {
    url.starts_with(&format!("https://github.com/{REPO_OWNER}/{REPO_NAME}"))
}

fn sanitize_asset_filename(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
    {
        return Err("无效的安装包文件名".into());
    }
    Ok(trimmed.to_string())
}

fn pick_best_asset_for_platform(assets: &[GhAsset], os: &str, is_appimage: bool) -> Option<GhAsset> {
    let find = |pred: &dyn Fn(&str) -> bool| -> Option<GhAsset> {
        assets
            .iter()
            .find(|a| pred(&a.name.to_ascii_lowercase()))
            .cloned()
    };

    match os {
        "windows" => {
            // Prefer NSIS setup.exe (supports /P /R passive auto-upgrade & relaunch), fallback to MSI
            find(&|n| n.ends_with("-setup.exe") && (n.contains("x64") || n.contains("amd64")))
                .or_else(|| find(&|n| n.ends_with("-setup.exe")))
                .or_else(|| find(&|n| n.ends_with(".exe")))
                .or_else(|| find(&|n| n.ends_with(".msi")))
        }
        "macos" => {
            find(&|n| n.ends_with("_universal.dmg") || (n.ends_with(".dmg") && n.contains("universal")))
                .or_else(|| find(&|n| n.ends_with(".dmg")))
                .or_else(|| find(&|n| n.ends_with(".app.tar.gz")))
        }
        "linux" => {
            if is_appimage {
                find(&|n| n.ends_with(".appimage"))
                    .or_else(|| find(&|n| n.ends_with(".deb")))
                    .or_else(|| find(&|n| n.ends_with(".rpm")))
            } else {
                find(&|n| n.ends_with(".deb"))
                    .or_else(|| find(&|n| n.ends_with(".rpm")))
                    .or_else(|| find(&|n| n.ends_with(".appimage")))
            }
        }
        _ => None,
    }
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("PrismView/{}", current_version()))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("初始化网络客户端失败: {e}"))
}

pub fn check_for_updates() -> Result<UpdateInfo, String> {
    let client = build_http_client(15)?;
    let resp = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("连接更新服务器失败: {e}"))?;

    let status = resp.status();
    if status.as_u16() == 404 {
        let cur = current_version().to_string();
        return Ok(UpdateInfo {
            has_update: false,
            current_version: cur.clone(),
            latest_version: cur,
            release_name: "暂无已发布版本".into(),
            release_notes: String::new(),
            release_url: RELEASES_PAGE_URL.into(),
            published_at: None,
            asset_name: None,
            asset_url: None,
            asset_size: None,
            can_auto_install: false,
        });
    }
    if !status.is_success() {
        return Err(format!("检查更新失败 (HTTP {})", status.as_u16()));
    }

    let rel: GhRelease = resp
        .json()
        .map_err(|e| format!("解析版本信息失败: {e}"))?;

    let cur = current_version().to_string();
    let latest_clean = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    let has_update = is_newer_version(&cur, &rel.tag_name);

    let os = std::env::consts::OS;
    let is_appimage = std::env::var_os("APPIMAGE").is_some();
    let best_asset = pick_best_asset_for_platform(&rel.assets, os, is_appimage);

    let can_auto_install = best_asset
        .as_ref()
        .map(|a| is_allowed_download_url(&a.browser_download_url))
        .unwrap_or(false);

    Ok(UpdateInfo {
        has_update,
        current_version: cur,
        latest_version: latest_clean,
        release_name: rel.name.unwrap_or_else(|| rel.tag_name.clone()),
        release_notes: rel.body.unwrap_or_default(),
        release_url: rel.html_url.unwrap_or_else(|| RELEASES_PAGE_URL.into()),
        published_at: rel.published_at,
        asset_name: best_asset.as_ref().map(|a| a.name.clone()),
        asset_url: best_asset.as_ref().map(|a| a.browser_download_url.clone()),
        asset_size: best_asset.as_ref().map(|a| a.size),
        can_auto_install,
    })
}

fn emit_progress(
    app: &AppHandle,
    stage: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    speed_bps: u64,
    message: impl Into<String>,
) {
    let percent = match total_bytes {
        Some(total) if total > 0 => ((downloaded_bytes as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32,
        _ => 0.0,
    };
    let _ = app.emit(
        "update:progress",
        UpdateProgressEvent {
            stage: stage.to_string(),
            downloaded_bytes,
            total_bytes,
            percent,
            speed_bps,
            message: message.into(),
        },
    );
}

pub fn download_and_install_update(
    app: &AppHandle,
    cancel_flag: Arc<AtomicBool>,
    asset_url: String,
    asset_name: String,
    expected_size: Option<u64>,
) -> Result<String, String> {
    if !is_allowed_download_url(&asset_url) {
        return Err("拒绝下载非官方仓库来源的安装包".into());
    }
    let safe_name = sanitize_asset_filename(&asset_name)?;
    cancel_flag.store(false, Ordering::SeqCst);

    let update_dir = std::env::temp_dir().join("PrismView-Update");
    fs::create_dir_all(&update_dir).map_err(|e| format!("创建临时更新目录失败: {e}"))?;
    let final_path = update_dir.join(&safe_name);
    let part_path = update_dir.join(format!("{safe_name}.part"));

    emit_progress(app, "downloading", 0, expected_size, 0, "正在连接下载服务器...");

    let client = build_http_client(600)?;
    let mut resp = client
        .get(&asset_url)
        .send()
        .map_err(|e| format!("下载安装包失败: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("下载安装包失败 (HTTP {})", resp.status().as_u16()));
    }

    let total_bytes = resp.content_length().or(expected_size);
    let mut out_file =
        File::create(&part_path).map_err(|e| format!("创建临时安装包文件失败: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let started = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(out_file);
            let _ = fs::remove_file(&part_path);
            emit_progress(app, "cancelled", downloaded, total_bytes, 0, "已取消下载");
            return Err("用户已取消更新下载".into());
        }

        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("读取下载数据流失败: {e}"))?;
        if n == 0 {
            break;
        }
        out_file
            .write_all(&buf[..n])
            .map_err(|e| format!("写入安装包失败: {e}"))?;
        downloaded += n as u64;

        if last_emit.elapsed() >= Duration::from_millis(80) {
            let secs = started.elapsed().as_secs_f64().max(0.05);
            let speed = (downloaded as f64 / secs) as u64;
            emit_progress(
                app,
                "downloading",
                downloaded,
                total_bytes,
                speed,
                "正在下载更新安装包...",
            );
            last_emit = Instant::now();
        }
    }

    out_file.flush().map_err(|e| format!("保存安装包失败: {e}"))?;
    drop(out_file);

    emit_progress(
        app,
        "verifying",
        downloaded,
        total_bytes.or(Some(downloaded)),
        0,
        "正在校验安装包完整性...",
    );

    if downloaded == 0 {
        let _ = fs::remove_file(&part_path);
        return Err("下载的安装包为空".into());
    }
    if let Some(exp) = expected_size {
        if exp > 0 && downloaded != exp {
            let _ = fs::remove_file(&part_path);
            return Err(format!(
                "安装包大小校验不匹配（预期 {exp} 字节，实际 {downloaded} 字节）"
            ));
        }
    }

    // Basic binary signature check for Windows executables
    #[cfg(target_os = "windows")]
    if safe_name.to_ascii_lowercase().ends_with(".exe") {
        let mut head = [0u8; 2];
        let mut f = File::open(&part_path).map_err(|e| e.to_string())?;
        f.read_exact(&mut head).map_err(|e| e.to_string())?;
        if &head != b"MZ" {
            let _ = fs::remove_file(&part_path);
            return Err("下载的文件不是有效的 Windows 安装程序".into());
        }
    }

    let _ = fs::remove_file(&final_path);
    fs::rename(&part_path, &final_path).map_err(|e| format!("保存安装包失败: {e}"))?;

    emit_progress(
        app,
        "installing",
        downloaded,
        total_bytes.or(Some(downloaded)),
        0,
        "下载完成，正在启动自动安装程序...",
    );

    let should_exit = launch_installer(&final_path)?;

    emit_progress(
        app,
        "done",
        downloaded,
        total_bytes.or(Some(downloaded)),
        0,
        if should_exit {
            "安装程序已启动，PrismView 即将自动关闭并完成升级..."
        } else {
            "安装包已打开，请按系统提示完成更新。"
        },
    );

    if should_exit {
        let app_handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(350));
            app_handle.exit(0);
        });
    }

    Ok(final_path.to_string_lossy().into_owned())
}

/// Launches the downloaded installer and returns `true` if the current app process should exit
/// so the installer can replace files cleanly and auto-relaunch.
#[cfg(target_os = "windows")]
fn launch_installer(path: &Path) -> Result<bool, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let path_str = path.to_string_lossy().into_owned();
    let op = wide("open");

    let rc = if ext == "exe" {
        // Tauri NSIS installer flags: /P = passive progress bar (no clicks), /R = auto-relaunch PrismView after upgrade!
        let file_w = wide(&path_str);
        let params_w = wide("/P /R");
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file_w.as_ptr(),
                params_w.as_ptr(),
                std::ptr::null(),
                1,
            )
        }
    } else if ext == "msi" {
        let file_w = wide("msiexec.exe");
        let params_w = wide(&format!("/i \"{path_str}\" /qb"));
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file_w.as_ptr(),
                params_w.as_ptr(),
                std::ptr::null(),
                1,
            )
        }
    } else {
        let file_w = wide(&path_str);
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        }
    };

    if rc <= 32 {
        return Err(format!("启动安装程序失败 (ShellExecute code={rc})"));
    }
    Ok(ext == "exe" || ext == "msi")
}

#[cfg(target_os = "macos")]
fn launch_installer(path: &Path) -> Result<bool, String> {
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map_err(|e| format!("打开 macOS 安装镜像失败: {e}"))?;
    Ok(false)
}

#[cfg(target_os = "linux")]
fn launch_installer(path: &Path) -> Result<bool, String> {
    use std::os::unix::fs::PermissionsExt;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "appimage" {
        let mut perms = fs::metadata(path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        let _ = fs::set_permissions(path, perms);

        if let Some(current_appimage) = std::env::var_os("APPIMAGE") {
            let target = std::path::PathBuf::from(current_appimage);
            if fs::copy(path, &target).is_ok() {
                let _ = std::process::Command::new(&target).spawn();
                return Ok(true);
            }
        }
        std::process::Command::new(path)
            .spawn()
            .map_err(|e| format!("启动新版本 AppImage 失败: {e}"))?;
        return Ok(true);
    }

    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map_err(|e| format!("打开安装包失败: {e}"))?;
    Ok(false)
}

pub fn open_release_url(url: &str) -> Result<(), String> {
    if !is_allowed_external_url(url) {
        return Err("不允许打开非项目仓库链接".into());
    }

    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = OsStr::new(url).encode_wide().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if rc <= 32 {
            return Err("无法打开浏览器".into());
        }
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert_eq!(parse_semver("v1.0.2"), Some((1, 0, 2)));
        assert_eq!(parse_semver("1.2.10-rc1"), Some((1, 2, 10)));
        assert!(is_newer_version("1.0.2", "v1.0.3"));
        assert!(is_newer_version("1.0.9", "v1.0.10"));
        assert!(is_newer_version("1.0.2", "v1.1.0"));
        assert!(is_newer_version("1.9.9", "v2.0.0"));
        assert!(!is_newer_version("1.0.2", "v1.0.2"));
        assert!(!is_newer_version("1.0.3", "v1.0.2"));
    }

    #[test]
    fn test_pick_best_asset() {
        let assets = vec![
            GhAsset {
                name: "PrismView_1.0.3_x64_en-US.msi".into(),
                browser_download_url: "https://github.com/oceangoodluck888/PrismView/releases/download/v1.0.3/a.msi".into(),
                size: 5_000_000,
            },
            GhAsset {
                name: "PrismView_1.0.3_x64-setup.exe".into(),
                browser_download_url: "https://github.com/oceangoodluck888/PrismView/releases/download/v1.0.3/a.exe".into(),
                size: 3_500_000,
            },
            GhAsset {
                name: "PrismView_1.0.3_universal.dmg".into(),
                browser_download_url: "https://github.com/oceangoodluck888/PrismView/releases/download/v1.0.3/a.dmg".into(),
                size: 10_000_000,
            },
            GhAsset {
                name: "PrismView_1.0.3_amd64.deb".into(),
                browser_download_url: "https://github.com/oceangoodluck888/PrismView/releases/download/v1.0.3/a.deb".into(),
                size: 6_000_000,
            },
            GhAsset {
                name: "PrismView_1.0.3_amd64.AppImage".into(),
                browser_download_url: "https://github.com/oceangoodluck888/PrismView/releases/download/v1.0.3/a.AppImage".into(),
                size: 80_000_000,
            },
        ];

        assert_eq!(
            pick_best_asset_for_platform(&assets, "windows", false).unwrap().name,
            "PrismView_1.0.3_x64-setup.exe"
        );
        assert_eq!(
            pick_best_asset_for_platform(&assets, "macos", false).unwrap().name,
            "PrismView_1.0.3_universal.dmg"
        );
        assert_eq!(
            pick_best_asset_for_platform(&assets, "linux", false).unwrap().name,
            "PrismView_1.0.3_amd64.deb"
        );
        assert_eq!(
            pick_best_asset_for_platform(&assets, "linux", true).unwrap().name,
            "PrismView_1.0.3_amd64.AppImage"
        );
    }

    #[test]
    fn test_url_and_filename_validation() {
        assert!(is_allowed_download_url(
            "https://github.com/oceangoodluck888/PrismView/releases/download/v1.0.2/PrismView_1.0.2_x64-setup.exe"
        ));
        assert!(!is_allowed_download_url("https://evil.example.com/setup.exe"));
        assert!(sanitize_asset_filename("PrismView_1.0.2_x64-setup.exe").is_ok());
        assert!(sanitize_asset_filename("../evil.exe").is_err());
    }
}

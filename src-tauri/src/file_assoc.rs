use crate::models::{ApplyAssociationResult, ExtensionAssociation, FileAssociationState};
use std::collections::HashSet;

pub const SUPPORTED_EXTENSIONS: &[(&str, &str, &str)] = &[
    ("psd", "Photoshop 文档 (PSD)", "image/vnd.adobe.photoshop"),
    ("jpg", "JPEG 图片 (.jpg)", "image/jpeg"),
    ("jpeg", "JPEG 图片 (.jpeg)", "image/jpeg"),
    ("png", "PNG 图片 (.png)", "image/png"),
    ("webp", "WebP 图片 (.webp)", "image/webp"),
    ("gif", "GIF 动图 (.gif)", "image/gif"),
    ("bmp", "BMP 位图 (.bmp)", "image/bmp"),
    ("tif", "TIFF 图像 (.tif)", "image/tiff"),
    ("tiff", "TIFF 图像 (.tiff)", "image/tiff"),
];

fn normalize_selected(extensions: &[String]) -> HashSet<String> {
    let valid: HashSet<&str> = SUPPORTED_EXTENSIONS.iter().map(|(e, _, _)| *e).collect();
    extensions
        .iter()
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| valid.contains(s.as_str()))
        .collect()
}

fn current_exe_path_string() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let trimmed = appimage.trim();
        if !trimmed.is_empty() && std::path::Path::new(trimmed).exists() {
            return trimmed.to_string();
        }
    }

    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(any(target_os = "linux", test))]
const LINUX_PSD_MIME_ALIASES: &[&str] = &[
    "image/vnd.adobe.photoshop",
    "application/x-photoshop",
    "application/photoshop",
    "image/x-psd",
    "image/psd",
];

#[cfg(any(target_os = "linux", test))]
fn format_linux_exec_token(exe_path: &str) -> String {
    let safe = !exe_path.is_empty()
        && exe_path.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | ':')
        });
    if safe {
        exe_path.to_string()
    } else {
        let escaped = exe_path.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    }
}

#[cfg(any(target_os = "linux", test))]
fn collect_linux_thumbnailer_mimes(selected: &HashSet<String>) -> Vec<&'static str> {
    let mut mimes: Vec<&'static str> = Vec::new();
    let mut seen: HashSet<&'static str> = HashSet::new();
    for &(ext, _, mime) in SUPPORTED_EXTENSIONS {
        if !selected.contains(ext) {
            continue;
        }
        if ext == "psd" {
            for &psd_mime in LINUX_PSD_MIME_ALIASES {
                if seen.insert(psd_mime) {
                    mimes.push(psd_mime);
                }
            }
        } else if seen.insert(mime) {
            mimes.push(mime);
        }
    }
    mimes
}

#[cfg(any(target_os = "linux", test))]
fn build_linux_thumbnailer_content(exe_path: &str, selected: &HashSet<String>) -> Option<String> {
    let mimes = collect_linux_thumbnailer_mimes(selected);
    if mimes.is_empty() || exe_path.is_empty() {
        return None;
    }
    let exec_cmd = format_linux_exec_token(exe_path);
    let mime_line = mimes.join(";");
    Some(format!(
        "[Thumbnailer Entry]\nTryExec={exe_path}\nExec={exec_cmd} --thumbnail %s %i %o\nMimeType={mime_line};\n"
    ))
}

/// Removes `mime=prismview.desktop` defaults from `[Default Applications]` in `mimeapps.list`
/// for the specified MIME types without disturbing any other apps or sections.
#[cfg(any(target_os = "linux", test))]
fn remove_prismview_from_mimeapps_list(
    content: &str,
    mimes_to_remove: &HashSet<&str>,
    desktop_id: &str,
) -> (String, bool) {
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_default_section = false;
    let mut changed = false;
    let desktop_lower = desktop_id.to_ascii_lowercase();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_default_section = trimmed == "[Default Applications]";
            out_lines.push(line.to_string());
            continue;
        }

        if in_default_section {
            if let Some((mime_raw, handlers_raw)) = line.split_once('=') {
                let mime = mime_raw.trim();
                if mimes_to_remove.contains(mime) {
                    let kept: Vec<&str> = handlers_raw
                        .split(';')
                        .map(|h| h.trim())
                        .filter(|h| !h.is_empty())
                        .filter(|h| h.to_ascii_lowercase() != desktop_lower)
                        .collect();
                    if kept.len()
                        != handlers_raw
                            .split(';')
                            .map(|h| h.trim())
                            .filter(|h| !h.is_empty())
                            .count()
                    {
                        changed = true;
                        if !kept.is_empty() {
                            out_lines.push(format!("{mime}={};", kept.join(";")));
                        }
                        continue;
                    }
                }
            }
        }
        out_lines.push(line.to_string());
    }

    let mut result = out_lines.join("\n");
    if content.ends_with('\n') && !result.is_empty() {
        result.push('\n');
    }
    (result, changed)
}

// ============================================================================
// Windows implementation (per-user HKCU, zero admin elevation required)
// ============================================================================
#[cfg(target_os = "windows")]
mod platform_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    const APP_REG_NAME: &str = "PrismView";
    const CAPABILITIES_PATH: &str = r"Software\PrismView\Capabilities";
    const CAPABILITIES_ASSOC_PATH: &str = r"Software\PrismView\Capabilities\FileAssociations";
    const THUMB_PROVIDER_IID: &str = "{E357FCCD-A995-4576-B01F-234630154E96}";
    const PRISMVIEW_PSD_THUMB_CLSID: &str = "{B7E84A21-6C4E-4D9F-9B3A-51E2C8A7F104}";
    const THUMB_DLL_NAME: &str = "prismview_psd_thumb.dll";

    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            w_event_id: i32,
            u_flags: u32,
            dw_item1: *const std::ffi::c_void,
            dw_item2: *const std::ffi::c_void,
        );
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn shell_open_uri(uri: &str) -> bool {
        let op = to_wide_null("open");
        let target = to_wide_null(uri);
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1, // SW_SHOWNORMAL
            )
        };
        rc > 32
    }

    fn is_windows_11_or_newer() -> bool {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        hklm.open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", KEY_READ)
            .ok()
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
            .and_then(|s| s.parse::<u32>().ok())
            .map(|b| b >= 22000)
            .unwrap_or(false)
    }

    fn notify_shell_assoc_changed() {
        // SHCNE_ASSOCCHANGED = 0x08000000, SHCNF_IDLIST = 0x0000
        unsafe {
            SHChangeNotify(0x0800_0000, 0x0000, std::ptr::null(), std::ptr::null());
        }
    }

    fn prog_id(ext: &str) -> String {
        format!("PrismView.{}", ext.to_ascii_lowercase())
    }

    fn is_prismview_prog_id(val: &str) -> bool {
        let lower = val.to_ascii_lowercase();
        lower.starts_with("prismview.") || lower.contains("prismview")
    }

    fn locate_bundled_thumb_dll() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let exe_dir = exe.parent()?;
        let mut candidates = vec![
            exe_dir.join(THUMB_DLL_NAME),
            exe_dir.join("resources").join(THUMB_DLL_NAME),
        ];
        // Dev mode fallbacks (target/debug/imagetools.exe -> src-tauri/resources/...)
        if let Some(target_dir) = exe_dir.parent() {
            if let Some(tauri_dir) = target_dir.parent() {
                candidates.push(tauri_dir.join("resources").join(THUMB_DLL_NAME));
                candidates.push(
                    tauri_dir
                        .join("psd-thumb-ext")
                        .join("target")
                        .join("release")
                        .join(THUMB_DLL_NAME),
                );
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    /// Installs `prismview_psd_thumb.dll` into `%LOCALAPPDATA%\ImageTools\shell\`
    /// so Windows Explorer never locks the app install/dev directory.
    fn install_thumb_dll() -> Option<PathBuf> {
        let src = locate_bundled_thumb_dll()?;
        let dst_dir = dirs::cache_dir()
            .or_else(dirs::data_local_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("ImageTools")
            .join("shell");
        let _ = fs::create_dir_all(&dst_dir);

        let src_meta = fs::metadata(&src).ok()?;
        let dst = dst_dir.join(THUMB_DLL_NAME);

        // Reuse existing copy if identical length & mtime
        if let Ok(dst_meta) = fs::metadata(&dst) {
            if dst_meta.len() == src_meta.len()
                && dst_meta.modified().ok() == src_meta.modified().ok()
            {
                return Some(dst);
            }
        }

        if fs::copy(&src, &dst).is_ok() {
            return Some(dst);
        }

        // If Explorer's dllhost.exe currently holds a lock on the old DLL, write a fresh versioned filename
        let stamp = src_meta.len();
        let alt = dst_dir.join(format!("prismview_psd_thumb_{stamp}.dll"));
        if alt.is_file() || fs::copy(&src, &alt).is_ok() {
            return Some(alt);
        }
        Some(src)
    }

    /// Registers our universal in-process `IThumbnailProvider` COM DLL under HKCU (no Admin needed!)
    /// so Windows Explorer renders live thumbnails for all associated formats (PSD/PNG/JPG/WebP/GIF/BMP/TIFF).
    fn ensure_thumb_com_server(hkcu: &RegKey) -> bool {
        let Some(dll_path) = install_thumb_dll() else {
            return false;
        };
        let dll_str = dll_path.to_string_lossy().into_owned();

        let clsid_path = format!(r"Software\Classes\CLSID\{PRISMVIEW_PSD_THUMB_CLSID}");
        let Ok((clsid_key, _)) = hkcu.create_subkey(&clsid_path) else {
            return false;
        };
        let _ = clsid_key.set_value("", &"PrismView Image & PSD Thumbnail Provider");
        // Keep standard Explorer out-of-process isolation (dllhost.exe) for stability
        let _ = clsid_key.set_value("DisableProcessIsolation", &0u32);

        let Ok((inproc_key, _)) = clsid_key.create_subkey("InprocServer32") else {
            return false;
        };
        let _ = inproc_key.set_value("", &dll_str);
        let _ = inproc_key.set_value("ThreadingModel", &"Apartment");
        true
    }

    fn attach_thumb_handler_for_ext(hkcu: &RegKey, dot_ext: &str, pid: &str) {
        for target in [
            format!(r"Software\Classes\{dot_ext}\ShellEx\{THUMB_PROVIDER_IID}"),
            format!(r"Software\Classes\{pid}\ShellEx\{THUMB_PROVIDER_IID}"),
        ] {
            if let Ok((k, _)) = hkcu.create_subkey(&target) {
                let _ = k.set_value("", &PRISMVIEW_PSD_THUMB_CLSID);
            }
        }
    }

    fn detach_thumb_handler_for_ext(hkcu: &RegKey, dot_ext: &str) {
        let ext_shellex = format!(r"Software\Classes\{dot_ext}\ShellEx\{THUMB_PROVIDER_IID}");
        if let Ok(k) = hkcu.open_subkey_with_flags(&ext_shellex, KEY_READ) {
            if let Ok(val) = k.get_value::<String, _>("") {
                if val.eq_ignore_ascii_case(PRISMVIEW_PSD_THUMB_CLSID) {
                    let _ = hkcu.delete_subkey_all(&ext_shellex);
                }
            }
        }
    }

    fn unregister_thumb_com_server(hkcu: &RegKey) {
        let clsid_path = format!(r"Software\Classes\CLSID\{PRISMVIEW_PSD_THUMB_CLSID}");
        let _ = hkcu.delete_subkey_all(&clsid_path);
    }

    fn read_user_choice_prog_id(hkcu: &RegKey, dot_ext: &str) -> Option<String> {
        // Windows 11 24H2+ uses UserChoiceLatest\ProgId before legacy UserChoice
        let latest_path = format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{dot_ext}\UserChoiceLatest\ProgId"
        );
        if let Ok(key) = hkcu.open_subkey_with_flags(&latest_path, KEY_READ) {
            if let Ok(val) = key.get_value::<String, _>("ProgId") {
                if !val.trim().is_empty() {
                    return Some(val);
                }
            }
        }

        let legacy_path = format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{dot_ext}\UserChoice"
        );
        if let Ok(key) = hkcu.open_subkey_with_flags(&legacy_path, KEY_READ) {
            if let Ok(val) = key.get_value::<String, _>("ProgId") {
                if !val.trim().is_empty() {
                    return Some(val);
                }
            }
        }

        None
    }

    fn read_hkcu_class_default(hkcu: &RegKey, dot_ext: &str) -> Option<String> {
        let path = format!(r"Software\Classes\{dot_ext}");
        hkcu.open_subkey_with_flags(&path, KEY_READ)
            .ok()
            .and_then(|k| k.get_value::<String, _>("").ok())
            .filter(|v| !v.trim().is_empty())
    }

    fn is_registered_in_capabilities(hkcu: &RegKey, dot_ext: &str, expected_pid: &str) -> bool {
        if let Ok(key) = hkcu.open_subkey_with_flags(CAPABILITIES_ASSOC_PATH, KEY_READ) {
            if let Ok(val) = key.get_value::<String, _>(dot_ext) {
                if val.eq_ignore_ascii_case(expected_pid) {
                    return true;
                }
            }
        }
        let owp = format!(r"Software\Classes\{dot_ext}\OpenWithProgids");
        if let Ok(key) = hkcu.open_subkey_with_flags(&owp, KEY_READ) {
            if key.get_raw_value(expected_pid).is_ok() {
                return true;
            }
        }
        false
    }

    fn ensure_base_registration(hkcu: &RegKey, exe_path: &str) -> Result<(RegKey, RegKey), String> {
        let exe_name = Path::new(exe_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("PrismView.exe");

        let app_key_path = format!(r"Software\Classes\Applications\{exe_name}");
        let (app_key, _) = hkcu
            .create_subkey(&app_key_path)
            .map_err(|e| format!("写入 Applications 注册表失败: {e}"))?;
        let _ = app_key.set_value("FriendlyAppName", &APP_REG_NAME);
        if let Ok((icon_key, _)) = app_key.create_subkey("DefaultIcon") {
            let _ = icon_key.set_value("", &format!("\"{exe_path}\",0"));
        }
        if let Ok((cmd_key, _)) = app_key.create_subkey(r"shell\open\command") {
            let _ = cmd_key.set_value("", &format!("\"{exe_path}\" \"%1\""));
        }
        let (supported_types_key, _) = app_key
            .create_subkey("SupportedTypes")
            .map_err(|e| format!("写入 SupportedTypes 失败: {e}"))?;

        let (cap_key, _) = hkcu
            .create_subkey(CAPABILITIES_PATH)
            .map_err(|e| format!("写入 Capabilities 注册表失败: {e}"))?;
        let _ = cap_key.set_value("ApplicationName", &APP_REG_NAME);
        let _ = cap_key.set_value("ApplicationIcon", &format!("\"{exe_path}\",0"));
        let _ = cap_key.set_value(
            "ApplicationDescription",
            &"PrismView（棱镜看图）— 高性能跨平台桌面看图与超大 PSD 浏览器",
        );
        let (cap_assoc_key, _) = hkcu
            .create_subkey(CAPABILITIES_ASSOC_PATH)
            .map_err(|e| format!("写入 FileAssociations 注册表失败: {e}"))?;
        if let Ok((reg_apps, _)) = hkcu.create_subkey(r"Software\RegisteredApplications") {
            let _ = reg_apps.set_value(APP_REG_NAME, &CAPABILITIES_PATH);
        }

        Ok((supported_types_key, cap_assoc_key))
    }

    pub fn get_state() -> Result<FileAssociationState, String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exe_path = current_exe_path_string();
        let mut items = Vec::with_capacity(SUPPORTED_EXTENSIONS.len());

        for &(ext, label, _) in SUPPORTED_EXTENSIONS {
            let dot_ext = format!(".{ext}");
            let expected_pid = prog_id(ext);
            let user_choice = read_user_choice_prog_id(&hkcu, &dot_ext);
            let hkcu_default = read_hkcu_class_default(&hkcu, &dot_ext);
            let is_registered = is_registered_in_capabilities(&hkcu, &dot_ext, &expected_pid);

            let (is_default, current_handler, needs_system_confirm) = match user_choice {
                Some(ref uc) => {
                    let ours = is_prismview_prog_id(uc);
                    (ours, Some(uc.clone()), is_registered && !ours)
                }
                None => {
                    let ours = hkcu_default
                        .as_deref()
                        .map(is_prismview_prog_id)
                        .unwrap_or(false);
                    (ours, hkcu_default, false)
                }
            };

            items.push(ExtensionAssociation {
                extension: ext.to_string(),
                label: label.to_string(),
                is_default,
                is_registered,
                current_handler,
                needs_system_confirm,
            });
        }

        Ok(FileAssociationState {
            platform: "windows".into(),
            supported: true,
            can_open_system_settings: true,
            executable_path: exe_path,
            items,
            message: None,
        })
    }

    pub fn apply_associations(extensions: &[String]) -> Result<ApplyAssociationResult, String> {
        let selected = normalize_selected(extensions);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exe_path = current_exe_path_string();
        if exe_path.is_empty() {
            return Err("无法获取当前程序路径".into());
        }

        let before = get_state()?;
        let prev_registered: HashSet<String> = before
            .items
            .iter()
            .filter(|i| i.is_registered || i.is_default)
            .map(|i| i.extension.clone())
            .collect();

        let (supported_types_key, cap_assoc_key) = ensure_base_registration(&hkcu, &exe_path)?;

        let mut applied_extensions = Vec::new();
        let mut removed_extensions = Vec::new();
        let thumb_server_ready = !selected.is_empty() && ensure_thumb_com_server(&hkcu);

        for &(ext, label, mime) in SUPPORTED_EXTENSIONS {
            let dot_ext = format!(".{ext}");
            let pid = prog_id(ext);
            let prog_path = format!(r"Software\Classes\{pid}");
            let ext_class_path = format!(r"Software\Classes\{dot_ext}");
            let owp_path = format!(r"Software\Classes\{dot_ext}\OpenWithProgids");

            if selected.contains(ext) {
                let (pid_key, _) = hkcu
                    .create_subkey(&prog_path)
                    .map_err(|e| format!("写入 {pid} 失败: {e}"))?;
                let _ = pid_key.set_value("", &format!("PrismView {label}"));
                let _ = pid_key.set_value("PerceivedType", &"image");
                let _ = pid_key.set_value("ImageOptionFlags", &1u32);
                let _ = pid_key.set_value("Treatment", &2u32);
                if let Ok((icon_key, _)) = pid_key.create_subkey("DefaultIcon") {
                    let _ = icon_key.set_value("", &format!("\"{exe_path}\",0"));
                }
                if let Ok((cmd_key, _)) = pid_key.create_subkey(r"shell\open\command") {
                    let _ = cmd_key.set_value("", &format!("\"{exe_path}\" \"%1\""));
                }

                if let Ok((owp_key, _)) = hkcu.create_subkey(&owp_path) {
                    let _ = owp_key.set_value(&pid, &"");
                }
                let _ = supported_types_key.set_value(&dot_ext, &"");
                let _ = cap_assoc_key.set_value(&dot_ext, &pid);

                // Preserve Windows Explorer image thumbnails via PerceivedType + Content Type + ShellEx
                if let Ok((ext_key, _)) = hkcu.create_subkey(&ext_class_path) {
                    let _ = ext_key.set_value("", &pid);
                    let _ = ext_key.set_value("PerceivedType", &"image");
                    let _ = ext_key.set_value("Content Type", &mime);
                }

                if thumb_server_ready {
                    attach_thumb_handler_for_ext(&hkcu, &dot_ext, &pid);
                }

                applied_extensions.push(ext.to_string());
            } else {
                let _ = cap_assoc_key.delete_value(&dot_ext);
                let _ = supported_types_key.delete_value(&dot_ext);
                if let Ok(owp_key) = hkcu.open_subkey_with_flags(&owp_path, KEY_WRITE) {
                    let _ = owp_key.delete_value(&pid);
                }
                if let Ok(ext_key) =
                    hkcu.open_subkey_with_flags(&ext_class_path, KEY_READ | KEY_WRITE)
                {
                    if let Ok(curr) = ext_key.get_value::<String, _>("") {
                        if curr.eq_ignore_ascii_case(&pid) {
                            let _ = ext_key.delete_value("");
                        }
                    }
                }
                detach_thumb_handler_for_ext(&hkcu, &dot_ext);
                let _ = hkcu.delete_subkey_all(&prog_path);

                if prev_registered.contains(ext) {
                    removed_extensions.push(ext.to_string());
                }
            }
        }

        if selected.is_empty() {
            unregister_thumb_com_server(&hkcu);
        }

        notify_shell_assoc_changed();

        let state = get_state()?;
        let needs_system_confirm_extensions: Vec<String> = state
            .items
            .iter()
            .filter(|i| selected.contains(&i.extension) && i.needs_system_confirm)
            .map(|i| i.extension.clone())
            .collect();

        let thumb_note = if thumb_server_ready {
            " 已为所选全部格式启用 Windows 资源管理器缩略图预览（刷新文件夹即可显示画面）。"
        } else {
            ""
        };

        let message = if applied_extensions.is_empty() && !removed_extensions.is_empty() {
            format!(
                "已取消 {} 个格式的 PrismView 默认关联。",
                removed_extensions.len()
            )
        } else if needs_system_confirm_extensions.is_empty() {
            if applied_extensions.is_empty() {
                "已更新文件关联设置。".into()
            } else {
                format!(
                    "已生效：{} 个格式已设为默认使用 PrismView 打开。{thumb_note}",
                    applied_extensions.len()
                )
            }
        } else {
            let locked_list = needs_system_confirm_extensions
                .iter()
                .map(|e| format!(".{e}"))
                .collect::<Vec<_>>()
                .join("、");
            format!(
                "已注册至 Windows 默认应用列表。{thumb_note}因系统保护机制，{} 当前由其他程序锁定，请点击「打开系统默认应用」一键切换。",
                locked_list
            )
        };

        Ok(ApplyAssociationResult {
            state,
            applied_extensions,
            removed_extensions,
            needs_system_confirm_extensions,
            message,
        })
    }

    pub fn open_system_default_apps() -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exe_path = current_exe_path_string();
        if !exe_path.is_empty() {
            let _ = ensure_base_registration(&hkcu, &exe_path);
        }

        if is_windows_11_or_newer() {
            let deep_uri = format!("ms-settings:defaultapps?registeredAppUser={APP_REG_NAME}");
            if shell_open_uri(&deep_uri) {
                return Ok(());
            }
        }

        if shell_open_uri("ms-settings:defaultapps") {
            return Ok(());
        }
        Err("无法打开 Windows 默认应用设置".into())
    }
}

// ============================================================================
// Linux implementation (xdg-mime per-user desktop file + Freedesktop thumbnailer)
// ============================================================================
#[cfg(target_os = "linux")]
mod platform_impl {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    const DESKTOP_ID: &str = "prismview.desktop";
    const THUMBNAILER_ID: &str = "prismview.thumbnailer";

    fn xdg_query_default(mime: &str) -> Option<String> {
        let out = Command::new("xdg-mime")
            .args(["query", "default", mime])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn ensure_desktop_entry(exe_path: &str) -> Result<(), String> {
        let base = dirs::data_local_dir()
            .ok_or_else(|| "无法定位 ~/.local/share 目录".to_string())?
            .join("applications");
        fs::create_dir_all(&base).map_err(|e| format!("创建 applications 目录失败: {e}"))?;
        let desktop_path = base.join(DESKTOP_ID);

        let mut all_mimes: Vec<&str> = Vec::new();
        let mut seen = HashSet::new();
        for &(ext, _, mime) in SUPPORTED_EXTENSIONS {
            if ext == "psd" {
                for &m in LINUX_PSD_MIME_ALIASES {
                    if seen.insert(m) {
                        all_mimes.push(m);
                    }
                }
            } else if seen.insert(mime) {
                all_mimes.push(mime);
            }
        }
        let mimes = all_mimes.join(";");
        let exec_cmd = format_linux_exec_token(exe_path);
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=PrismView\nComment=High-performance image and PSD browser\nExec={exec_cmd} %u\nTerminal=false\nCategories=Graphics;Viewer;\nMimeType={mimes};\n"
        );
        fs::write(&desktop_path, content).map_err(|e| format!("写入 desktop 文件失败: {e}"))?;
        let _ = Command::new("update-desktop-database").arg(&base).status();
        Ok(())
    }

    fn user_thumbnailer_path() -> Result<PathBuf, String> {
        let base = dirs::data_local_dir()
            .ok_or_else(|| "无法定位 ~/.local/share 目录".to_string())?
            .join("thumbnailers");
        Ok(base.join(THUMBNAILER_ID))
    }

    fn sync_user_thumbnailer(exe_path: &str, selected: &HashSet<String>) -> Result<bool, String> {
        let path = user_thumbnailer_path()?;
        if let Some(content) = build_linux_thumbnailer_content(exe_path, selected) {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("创建 thumbnailers 目录失败: {e}"))?;
            }
            fs::write(&path, content)
                .map_err(|e| format!("写入 prismview.thumbnailer 失败: {e}"))?;
            clear_failed_thumbnail_cache();
            Ok(true)
        } else {
            let _ = fs::remove_file(&path);
            Ok(false)
        }
    }

    /// Clears Freedesktop failed-thumbnail cache (`~/.cache/thumbnails/fail/`) so file managers
    /// immediately retry rendering `.psd` and other image thumbnails on next refresh.
    fn clear_failed_thumbnail_cache() {
        let Some(cache_dir) = dirs::cache_dir() else {
            return;
        };
        let fail_dir = cache_dir.join("thumbnails").join("fail");
        if fail_dir.exists() {
            let _ = fs::remove_dir_all(&fail_dir);
        }
    }

    fn unregister_unselected_mimes(selected: &HashSet<String>) -> Vec<String> {
        let mut removed_extensions = Vec::new();
        let mut mimes_to_remove: HashSet<&'static str> = HashSet::new();

        for &(ext, _, mime) in SUPPORTED_EXTENSIONS {
            if selected.contains(ext) {
                continue;
            }
            let current = xdg_query_default(mime);
            let is_ours = current
                .as_deref()
                .map(|v| v.to_ascii_lowercase().contains("prismview"))
                .unwrap_or(false);
            if is_ours {
                removed_extensions.push(ext.to_string());
                if ext == "psd" {
                    for &m in LINUX_PSD_MIME_ALIASES {
                        mimes_to_remove.insert(m);
                    }
                } else {
                    mimes_to_remove.insert(mime);
                }
            }
        }

        if mimes_to_remove.is_empty() {
            return removed_extensions;
        }

        if let Some(config_dir) = dirs::config_dir() {
            let mimeapps = config_dir.join("mimeapps.list");
            if let Ok(content) = fs::read_to_string(&mimeapps) {
                let (updated, changed) =
                    remove_prismview_from_mimeapps_list(&content, &mimes_to_remove, DESKTOP_ID);
                if changed {
                    let _ = fs::write(&mimeapps, updated);
                }
            }
        }

        removed_extensions
    }

    fn find_linux_settings_launcher() -> Option<(&'static str, &'static [&'static str])> {
        const CANDIDATES: &[(&str, &[&str])] = &[
            ("gnome-control-center", &["default-apps"]),
            ("systemsettings", &["kcm_componentchooser"]),
            ("systemsettings5", &["kcm_componentchooser"]),
            ("xfce4-mime-settings", &[]),
            ("cinnamon-settings", &["default"]),
            ("mate-default-applications-properties", &[]),
        ];
        let path_var = std::env::var_os("PATH")?;
        for &(bin, args) in CANDIDATES {
            for dir in std::env::split_paths(&path_var) {
                let full = dir.join(bin);
                if full.is_file() {
                    return Some((bin, args));
                }
            }
        }
        None
    }

    pub fn get_state() -> Result<FileAssociationState, String> {
        let exe_path = current_exe_path_string();
        let mut items = Vec::with_capacity(SUPPORTED_EXTENSIONS.len());
        for &(ext, label, mime) in SUPPORTED_EXTENSIONS {
            let current = xdg_query_default(mime);
            let is_default = current
                .as_deref()
                .map(|v| v.to_ascii_lowercase().contains("prismview"))
                .unwrap_or(false);
            items.push(ExtensionAssociation {
                extension: ext.to_string(),
                label: label.to_string(),
                is_default,
                is_registered: is_default,
                current_handler: current,
                needs_system_confirm: false,
            });
        }
        let has_thumb = user_thumbnailer_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let msg = if has_thumb {
            Some(
                "已启用 Linux 桌面缩略图器（~/.local/share/thumbnailers/prismview.thumbnailer），文件管理器刷新文件夹即可显示缩略图。"
                    .into(),
            )
        } else {
            None
        };
        Ok(FileAssociationState {
            platform: "linux".into(),
            supported: true,
            can_open_system_settings: find_linux_settings_launcher().is_some(),
            executable_path: exe_path,
            items,
            message: msg,
        })
    }

    pub fn apply_associations(extensions: &[String]) -> Result<ApplyAssociationResult, String> {
        let selected = normalize_selected(extensions);
        let exe_path = current_exe_path_string();
        if !selected.is_empty() {
            ensure_desktop_entry(&exe_path)?;
        }

        let mut applied_mimes = HashSet::new();
        let mut applied_extensions = Vec::new();
        for &(ext, _, mime) in SUPPORTED_EXTENSIONS {
            if selected.contains(ext) {
                let target_mimes: &[&str] = if ext == "psd" {
                    LINUX_PSD_MIME_ALIASES
                } else {
                    std::slice::from_ref(&mime)
                };
                for &m in target_mimes {
                    if applied_mimes.insert(m) {
                        let status = Command::new("xdg-mime")
                            .args(["default", DESKTOP_ID, m])
                            .status()
                            .map_err(|e| format!("执行 xdg-mime 失败: {e}"))?;
                        if !status.success() {
                            return Err(format!("xdg-mime 设置 {m} 失败"));
                        }
                    }
                }
                applied_extensions.push(ext.to_string());
            }
        }

        let removed_extensions = unregister_unselected_mimes(&selected);
        let thumb_ready = sync_user_thumbnailer(&exe_path, &selected)?;

        let state = get_state()?;
        let thumb_note = if thumb_ready {
            " 已同步启用 Linux 桌面缩略图器并清理失效缩略图缓存（刷新文件夹即可显示画面）。"
        } else {
            ""
        };
        let message = if applied_extensions.is_empty() && !removed_extensions.is_empty() {
            format!(
                "已取消 {} 个格式的 PrismView 默认关联，并移除桌面缩略图配置。",
                removed_extensions.len()
            )
        } else if applied_extensions.is_empty() {
            "已更新文件关联与桌面缩略图设置。".into()
        } else {
            format!(
                "已通过 xdg-mime 将 {} 个格式设为默认使用 PrismView 打开。{thumb_note}",
                applied_extensions.len()
            )
        };
        Ok(ApplyAssociationResult {
            state,
            applied_extensions,
            removed_extensions,
            needs_system_confirm_extensions: Vec::new(),
            message,
        })
    }

    pub fn open_system_default_apps() -> Result<(), String> {
        if let Some((bin, args)) = find_linux_settings_launcher() {
            Command::new(bin)
                .args(args)
                .spawn()
                .map_err(|e| format!("启动 {bin} 失败: {e}"))?;
            return Ok(());
        }
        Err("未检测到可用的桌面默认应用设置程序，请在系统设置中手动管理".into())
    }
}

// ============================================================================
// macOS implementation (Info.plist declares handlers; Finder confirms defaults)
// ============================================================================
#[cfg(target_os = "macos")]
mod platform_impl {
    use super::*;
    use std::process::Command;

    pub fn get_state() -> Result<FileAssociationState, String> {
        let items = SUPPORTED_EXTENSIONS
            .iter()
            .map(|&(ext, label, _)| ExtensionAssociation {
                extension: ext.to_string(),
                label: label.to_string(),
                is_default: false,
                is_registered: true,
                current_handler: None,
                needs_system_confirm: true,
            })
            .collect();

        Ok(FileAssociationState {
            platform: "macos".into(),
            supported: false,
            can_open_system_settings: false,
            executable_path: current_exe_path_string(),
            items,
            message: Some(
                "macOS 需在访达 (Finder) 中右键目标图片 →「显示简介」→「打开方式」选择 PrismView → 点击「全部更改」以设为系统默认。"
                    .into(),
            ),
        })
    }

    pub fn apply_associations(_extensions: &[String]) -> Result<ApplyAssociationResult, String> {
        let state = get_state()?;
        Ok(ApplyAssociationResult {
            state,
            applied_extensions: Vec::new(),
            removed_extensions: Vec::new(),
            needs_system_confirm_extensions: Vec::new(),
            message: "PrismView 已向 macOS 注册全部图片格式。请在访达中右键图片 →「显示简介」→ 选择 PrismView 并点击「全部更改」。"
                .into(),
        })
    }

    pub fn open_system_default_apps() -> Result<(), String> {
        let _ = Command::new("open").arg("/Applications").spawn();
        Ok(())
    }
}

pub fn get_file_associations() -> Result<FileAssociationState, String> {
    platform_impl::get_state()
}

pub fn apply_file_associations(extensions: Vec<String>) -> Result<ApplyAssociationResult, String> {
    platform_impl::apply_associations(&extensions)
}

pub fn open_system_default_apps() -> Result<(), String> {
    platform_impl::open_system_default_apps()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_selected_filters_invalid() {
        let out = normalize_selected(&[
            ".PSD".into(),
            "jpg".into(),
            "  .Png ".into(),
            "exe".into(),
            "".into(),
        ]);
        assert!(out.contains("psd"));
        assert!(out.contains("jpg"));
        assert!(out.contains("png"));
        assert!(!out.contains("exe"));
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn test_get_file_associations_smoke() {
        let state = get_file_associations().expect("get_file_associations should succeed");
        assert_eq!(state.items.len(), SUPPORTED_EXTENSIONS.len());
        assert!(state.items.iter().any(|i| i.extension == "psd"));
    }

    #[test]
    fn test_linux_thumbnailer_content_and_quoting() {
        let selected = normalize_selected(&["psd".into(), "png".into()]);
        let content = build_linux_thumbnailer_content("/usr/bin/imagetools", &selected)
            .expect("thumbnailer content");
        assert!(content.contains("TryExec=/usr/bin/imagetools\n"));
        assert!(content.contains("Exec=/usr/bin/imagetools --thumbnail %s %i %o\n"));
        assert!(content.contains("image/vnd.adobe.photoshop"));
        assert!(content.contains("image/x-psd"));
        assert!(content.contains("image/png"));

        // Path with spaces: TryExec stays unquoted (glib literal path), Exec quotes executable
        let spaced = build_linux_thumbnailer_content("/home/u/My Apps/PrismView.AppImage", &selected)
            .expect("spaced thumbnailer content");
        assert!(spaced.contains("TryExec=/home/u/My Apps/PrismView.AppImage\n"));
        assert!(spaced.contains("Exec=\"/home/u/My Apps/PrismView.AppImage\" --thumbnail %s %i %o\n"));

        // Empty selection returns None (removes thumbnailer file)
        assert!(build_linux_thumbnailer_content("/usr/bin/imagetools", &HashSet::new()).is_none());
    }

    #[test]
    fn test_remove_prismview_from_mimeapps_list() {
        let sample = "[Default Applications]\nimage/vnd.adobe.photoshop=prismview.desktop;\nimage/png=prismview.desktop;eog.desktop;\nimage/jpeg=eog.desktop;\n\n[Added Associations]\nimage/png=prismview.desktop;\n";
        let mut to_remove = HashSet::new();
        to_remove.insert("image/vnd.adobe.photoshop");
        to_remove.insert("image/png");
        let (updated, changed) =
            remove_prismview_from_mimeapps_list(sample, &to_remove, "prismview.desktop");
        assert!(changed);
        assert!(!updated.contains("image/vnd.adobe.photoshop=prismview.desktop"));
        assert!(updated.contains("image/png=eog.desktop;\n"));
        assert!(updated.contains("image/jpeg=eog.desktop;\n"));
        // Unrelated section preserved
        assert!(updated.contains("[Added Associations]\nimage/png=prismview.desktop;\n"));
    }
}

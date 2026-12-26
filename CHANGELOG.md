# Changelog

本项目的所有重要版本变更都会记录在此文件中。版本号遵循 [Semantic Versioning](https://semver.org/) 规范。

## [v1.0.4] - 2026-12-26

### 体验优化
- **全屏看图首尾循环切换**：
  - 查看第一张图片时点击「上一张」或按 `←` / 滚轮上翻自动跳转至最后一张，查看最后一张时点击「下一张」或按 `→` / 滚轮下翻自动回到第一张。
  - 首尾相邻图片同步加入预加载队列，循环切图同样零等待。

## [v1.0.3] - 2026-12-26

### 新增功能
- **自动检测更新与一键下载安装**：
  - 新增纯 Rust GitHub Releases 更新引擎（`reqwest + rustls-tls`，跨平台零 OpenSSL 依赖），支持标准 SemVer 版本比对与三端最优安装包自动匹配。
  - 启动 2.5 秒后静默后台检测新版本，发现新版本时自动弹出更新确认对话框（展示版本号对比、发布日期、安装包体积与完整更新说明），支持「立即下载并安装」「稍后提醒」「跳过此版本」与「GitHub 下载页」。
  - 下载过程实时显示进度条、已下载/总大小与下载速度，支持随时取消并自动清理临时文件；严格限制官方仓库与 GitHub CDN 来源，并校验文件大小与 Windows 可执行文件头。
  - **自动安装体验**：Windows 自动以 `/P /R` 被动模式覆盖升级并自动重启新版本；macOS 自动打开通用 `.dmg` 安装镜像；Linux AppImage 模式下自动替换并重启新版本，`.deb`/`.rpm` 自动调用系统安装器。
  - 在「应用设置」中新增「软件版本与自动更新」卡片，支持开关启动自动检测与随时点击「立即检查更新」。

## [v1.0.2] - 2026-12-25

### 新增功能
- **默认打开方式（文件后缀关联）设置**：
  - 在「应用设置」中新增「默认打开方式（文件后缀关联）」面板，支持按后缀自由勾选 `.PSD / .JPG / .JPEG / .PNG / .WEBP / .GIF / .BMP / .TIF / .TIFF`，提供「全选 / 常用图片 / 仅 PSD / 全不选」快捷按钮，实时展示各后缀的 `已默认` / `待确认` / `未关联` 状态，并在切回窗口时自动刷新。
  - **Windows（无需管理员权限）**：通过当前用户 `HKCU` 注册 `Capabilities`、`RegisteredApplications`、`OpenWithProgids` 与各后缀 `ProgID`，并支持通过 `ShellExecuteW` 一键直达 Windows 11/10 系统「默认应用」中的 PrismView 专属设置页（兼容 Windows 11 24H2+ `UserChoiceLatest` 检测）。
  - **Linux**：自动生成 `~/.local/share/applications/prismview.desktop` 并通过 `xdg-mime` 应用或精准取消 `mimeapps.list` 中的默认关联。
  - **macOS**：在 `tauri.conf.json` 中声明全格式 `fileAssociations`（写入 `Info.plist`），并在后端监听 `RunEvent::Opened` 支持访达双击直接打开图片。
- **系统文件管理器原生缩略图预览**：
  - **Windows 资源管理器全格式缩略图扩展（`prismview_psd_thumb.dll`）**：纯 Rust 实现标准 `IInitializeWithStream` + `IThumbnailProvider` COM 扩展（运行在系统 `dllhost.exe` 隔离进程中，无需管理员权限），按文件真实魔数自动解码 **PSD / PSB / PNG / JPG / JPEG / WebP / GIF / BMP / TIFF**，完整保留透明通道（32-bit 预乘 `WTSAT_ARGB`），4000×3000 内嵌缩略图 PSD 耗时 ~0ms。
  - **Linux 桌面缩略图器**：新增 `--thumbnail` 无界面快速缩略图子命令与 Freedesktop `prismview.thumbnailer`（同时随 `.deb`/`.rpm` 安装包自动安装到 `/usr/share/thumbnailers/`，并在用户级自动同步 `~/.local/share/thumbnailers/`）。

### 体验优化与 Bug 修复
- **双击图片毫秒级直达大图灯箱**：双击系统中的任意图片文件启动 PrismView 时，先在 `<10ms` 内直接弹出全屏灯箱展示目标图片，同时在后台仅扫描同级目录补齐左右切图列表；修复了 React 19 StrictMode 下首次启动参数偶发被丢弃的竞态问题，并兼容带引号与 `file:///` URI 路径。
- **彻底修复偶发「扫描不出 / 一直停在扫描中 (0)」问题**：
  - 将目录扫描移出全局 Rayon 线程池，改为独立线程顺序 `stat`；同时为 `imgtool://` 协议建立有界专用线程池，彻底避免超大 GB 级 PSD 解码占满线程饿死目录扫描。
  - 新增 **120ms 定时刷新首批**、首批阈值降至 80 张与 `catch_unwind` 异常兜底，保证任何目录都能迅速出图且必定结束扫描态。
  - 前端新增 `listenersReady` 注册门闩，确保事件监听完全就绪后再启动扫描；修复「停止扫描」与前端 `scanId` 失步问题。

## [v1.0.1] - 2026-12-25

### 新增与优化
- **PSD 放大无损高清引擎重构**：
  - 扩展 `O(1)` 跳图层流式快路径，完整支持 **RGB / RGBA（自动识别负图层数透明通道并反白底去黑边）/ CMYK / 灰度 / 索引色 / 8-bit & 16-bit / PSD & PSB**（RAW & PackBits RLE）。
  - 80MP 以内 PSD 采用**单次顺序读取 + Rayon 全核并行解码**并常驻内存 LRU 缓存（最多 4 张 / 384MB，附单飞锁防并发重复解码）；超大图（>80MP）使用 RLE 索引缓存 + 条带批量读取。
  - 内置多线程整数区域缩图器，4000×3000 PSD 冷解码 + 2560px 预览耗时降至 **~85ms**；整屏 9 块 512×512 1:1 无损 PNG 瓦片仅 **~2.6ms**。
- **全屏看图灯箱升级**：
  - 移除导致 WebView2 合成层发糊的 `transform: scale()`，改为真实像素布局尺寸，放大至 `1:1`（快捷键 `1`）及最高 `1600%` 均保持像素级清晰。
  - 新增以鼠标为中心缩放、自适应 HiDPI（`devicePixelRatio`）触发阈值、视口裁剪多级金字塔瓦片（解除旧版 64 块瓦片上限，兼容任意超大尺寸与 90° 旋转）。
  - 瓦片坐标像素取整消除接缝；全部可见瓦片加载完成后自动隐藏底层预览，杜绝透明 PSD 双重叠影。
  - 修复相邻 PSD 预加载尺寸不一致导致的缓存未命中问题。
- **应用图标美化**：去除图标外圈深色方形背景，基于 1024×1024 高清母版重新生成全平台透明圆角图标。
- **扫描竞态修复**：优化目录切换时的 `scanId` 分配时机，避免旧扫描批次串入新目录。

### 构建与 CI 修复
- 修复 `src-tauri/tauri.conf.json` 缺少 `bundle.icon` 配置导致 Windows MSI/NSIS 打包报错 `Couldn't find a .ico icon` 的问题。
- 将 GitHub Actions macOS 构建切换至 `macos-15-intel` 并打包 **`universal-apple-darwin` 通用包**（同时原生支持 Apple Silicon 与 Intel Mac），避开 ARM64 构建机长期排队超时问题。
- 为 `workflow_dispatch` 新增 `platform` 参数，支持按需单平台触发构建。

## [v1.0.0] - 2026-12-25

### 初始发布
- 基于 **Rust + Tauri 2 + React 19 + TypeScript** 发布 PrismView 首个完整版本。
- 支持多格式虚拟化画廊浏览、流式目录扫描、高阶筛选与排序、全屏灯箱、收藏夹、BLAKE3 + dHash 重复与相似图查重、批量安全重命名、纯本地离线以图/风格搜图、深浅主题与自定义背景。
- 新增 GitHub Actions 跨平台自动发布工作流与自动注入 Cargo PATH 的启动脚本。

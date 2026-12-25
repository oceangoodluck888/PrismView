<div align="center">

<img src="src-tauri/icons/128x128@2x.png" alt="PrismView Logo" width="96" height="96" />

# PrismView（棱镜看图）

**专为数万张大图目录与超大 PSD 文件打造的高性能跨平台桌面看图与图像资产管理工具**

基于 **Rust + Tauri 2 + React 19 + TypeScript** 构建 · 安装包仅 **3.4 MB** 起 · 离线零上传

[![Release](https://img.shields.io/github/v/release/oceangoodluck888/PrismView?include_prereleases&style=flat-square&color=6366f1)](https://github.com/oceangoodluck888/PrismView/releases)
[![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20(Universal)%20%7C%20Linux-0ea5e9?style=flat-square)](https://github.com/oceangoodluck888/PrismView/releases)
[![Tech](https://img.shields.io/badge/stack-Rust%20%2B%20Tauri%202%20%2B%20React%2019-f97316?style=flat-square)](#核心架构优势)
[![License](https://img.shields.io/badge/license-MIT-10b981?style=flat-square)](./LICENSE)

[下载安装](#下载安装) · [核心特性](#主要功能) · [快捷键](#快捷键一览) · [性能表现](#psd-解码与缩放实测) · [本地开发](#开发与构建) · [更新日志](./CHANGELOG.md)

</div>

---

## 下载安装

前往 [GitHub Releases](https://github.com/oceangoodluck888/PrismView/releases) 下载对应系统的安装包，开箱即用，**无需安装 Rust 或 Node.js**：

| 操作系统 | 推荐安装包 | 适用说明 |
| :--- | :--- | :--- |
| **Windows (x64)** | `PrismView_*_x64-setup.exe`（推荐）<br>`PrismView_*_x64_en-US.msi` | Windows 10 / 11（依赖系统内置 WebView2 Runtime） |
| **macOS (Apple Silicon & Intel)** | `PrismView_*_universal.dmg` | 原生通用版，同时支持 M1/M2/M3/M4 与 Intel Mac |
| **Linux (x64)** | `PrismView_*_amd64.deb`<br>`PrismView-*-1.x86_64.rpm`<br>`PrismView_*_amd64.AppImage` | Debian / Ubuntu、Fedora / RHEL 及通用发行版 |

> **首次安装安全提示（因暂未购买商业代码签名证书）**
> - **Windows**：若 Microsoft Defender SmartScreen 弹出拦截，点击「**更多信息**」→「**仍要运行**」即可。
> - **macOS**：将 `PrismView.app` 拖入「应用程序」后，若系统提示「已损坏」或「无法验证开发者」，在终端执行以下命令即可正常打开：
>   ```bash
>   xattr -cr /Applications/PrismView.app
>   ```

---

## 核心架构优势

1. **进程内纯 Rust 高速 PSD 引擎 (`src-tauri/src/psd.rs`)**
   - 零外部子进程，`O(1)` 直接跳过整个 Layer & Mask 图层段，避免把数百 MB 图层读入内存。
   - 原生流式快路径全面支持 **RGB / RGBA（自动识别复合透明通道并反白底去黑边）/ CMYK / 灰度 / 索引色 / 8-bit & 16-bit / PSD & PSB**（Raw & PackBits RLE）。
   - 80MP 以内 PSD 采用**单次顺序读取 + Rayon 全核并行解码**并常驻内存 LRU 缓存（带单飞锁防并发重复解码）；超大图（>80MP）自动切换 RLE 索引缓存 + 条带批量读取。
   - **视口裁剪多级金字塔无损瓦片**：放大时仅按可见视口动态加载屏幕内 4–16 块 **100% 无损 Fast PNG** 瓦片，彻底摆脱 CSS 缩放模糊，像素级清晰。
2. **自定义异步协议 (`imgtool://`) + 分片磁盘缩略图缓存**
   - Rust `rayon` 线程池异步响应缩略图与原图请求，按 `路径 + 文件大小 + 修改时间` 的 SHA-256 哈希 256 分片缓存到系统缓存目录，二次打开毫秒级渲染。
3. **隔离线程流式目录扫描 + 文件头尺寸读取**
   - 独立扫描线程配合 `WalkDir` 遍历与 120ms 定时首批推送，与 `imgtool://` 专用解码线程池完全隔离，即使目录内存在 GB 级超大 PSD 也绝不阻塞出图；宽高尺寸通过 `imagesize` 仅读取文件头按需补齐。
4. **系统默认打开方式 + 桌面文件管理器缩略图扩展**
   - 应用内可按后缀自由勾选默认使用 PrismView 打开（无需管理员权限），双击图片毫秒级直接弹出全屏灯箱。
   - **Windows** 内置纯 Rust `IThumbnailProvider` COM 扩展，直接为资源管理器提供 **PSD / PSB 及全部常见图片**（含透明通道与改后缀文件）的原生缩略图预览；**Linux** 内置 Freedesktop 缩略图器与 `--thumbnail` 快速生成模式。
5. **轻量原生体验**
   - 复用系统原生 WebView（Windows WebView2 / macOS WKWebView / Linux WebKitGTK），Windows 安装包仅 ~3.4 MB，内存占用极低。

### PSD 解码与缩放实测

在普通桌面 CPU 上对 4000×3000（13.2 MB）真实 RLE PSD 的 Release 模式基准测试：

| 操作 | 耗时 |
| :--- | :--- |
| PSD 文件头解析 | `0.07 ms` |
| 首次冷解码全图 + 生成 2560px 高清预览 | `84.7 ms` |
| 放大至 100% 整屏 9 块 512×512 无损 PNG 瓦片 | `2.6 ms`（单块 `0.29 ms`） |

---

## 主要功能

- **多格式图库浏览与高级筛选**：支持 `JPG / JPEG / PNG / GIF / WEBP / BMP / TIF / TIFF / PSD`；支持递归扫描、右键/命令行单图直开、关键字/格式/体积/分辨率/修改日期/横竖构图/收藏组合筛选与 6 种排序。
- **高性能虚拟化画廊**：基于 `@tanstack/react-virtual` 的网格与列表双视图，三种显示密度，支持 `Ctrl` / `Shift` 多选与侧边栏信息检视。
- **高清全屏看图灯箱**：
  - 真实像素级缩放（`5%` – `1600%`）、以鼠标指针为中心无漂移缩放、`1:1` 原始像素直达、拖拽平移、90° 旋转。
  - 支持滚轮与 `Ctrl + 滚轮` 缩放/切图互斥模式、底部胶片缩略图条、相邻图片自动预加载。
  - 超大 PSD 放大自动无缝升级至 **1:1 无损原图瓦片**，无接缝、无透明重影。
- **全页面联动底部信息栏**：常驻显示当前选中/悬停文件的完整绝对路径、一键复制路径、一键定位文件管理器、分辨率、体积、修改时间及多选汇总。
- **收藏夹**：全局星标收藏、独立收藏视图、自动校验失效路径并支持一键清理。
- **重复与相似图片查重**：三级加速（体积分组 → 4KB 首尾快哈希 → `BLAKE3` 精准哈希）+ `dHash` 视觉相似聚类，一键保留每组首图并批量清理。
- **批量文件管理**：行内重命名、批量重命名（正则替换 + `{name}/{index}/{ext}` 模板 + 实时冲突校验 + 两阶段安全重命名）、复制、移动、移入回收站与永久删除。
- **纯本地离线视觉搜图**：64 维空间色彩 + Sobel 边缘方向特征索引，支持以图搜相似、文件名与中文风格/色调词检索，全程离线不上传任何图片。
- **默认打开方式与系统缩略图**：在设置中按后缀一键关联默认看图程序（支持直达系统默认应用页），同步启用 Windows 资源管理器与 Linux 桌面文件管理器原生 PSD/全格式图片缩略图预览；双击系统图片毫秒级直达大图灯箱。
- **自动检测更新与一键升级**：启动静默检查 GitHub Releases 新版本并弹窗确认，支持实时进度条下载、完整性校验与自动安装重启（可在设置中随时手动检查或开关）。
- **个性化与缓存管理**：深/浅双主题、自定义背景图（透明度与高斯模糊）、缓存占用统计与一键清理。

---

## 快捷键一览

| 场景 | 快捷键 | 功能 |
| :--- | :--- | :--- |
| 全屏灯箱 | `←` / `→` | 上一张 / 下一张 |
| 全屏灯箱 | `滚轮` / `+` / `-` | 以鼠标为中心放大 / 缩小（可在设置中切换为切图） |
| 全屏灯箱 | `1` | 100% 原始像素比例（`1:1`） |
| 全屏灯箱 | `0` | 重置为适应窗口 |
| 全屏灯箱 | `双击画面` | 在适应窗口与 `1:1`（或 200%）之间切换 |
| 全屏灯箱 | `R` | 顺时针旋转 90° |
| 全屏灯箱 | `Esc` | 关闭灯箱 |
| 图库多选 | `Ctrl + 点击` / `Shift + 点击` | 多选 / 连续区段选择 |

---

## 数据隔离与隐私

PrismView 100% 离线运行，不收集任何数据，且代码仓库与运行期用户数据完全隔离：

| 数据类型 | 存储位置 |
| :--- | :--- |
| 缩略图与 PSD 预览缓存 | 系统缓存目录 `ImageTools/thumbs-v1`（Windows 为 `%LOCALAPPDATA%\ImageTools\thumbs-v1`） |
| 离线视觉搜图特征索引 | 系统缓存目录 `ImageTools/visual-index-v1.json` |
| 界面偏好、收藏夹、最近目录 | WebView `localStorage` |

更详细的架构设计与数据流说明见 [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)。

---

## 开发与构建

### 环境要求

- **Node.js** 20+
- **Rust** stable 工具链（`rustup` / `cargo`）
- **Linux** 需额外安装：`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf`

### 常用命令

```bash
# 安装前端依赖
npm install

# 启动开发模式（依赖库已开启 opt-level=3，开发期看图依然流畅）
npm run tauri:dev

# 以 Release 优化模式启动开发（推荐用于超大 PSD 压测）
npm run tauri:dev:release

# 前端类型检查与打包
npm run build

# 运行 Rust 单元测试（含 RGBA/CMYK/16-bit PSD 解码与视觉搜图测试）
cargo test --manifest-path src-tauri/Cargo.toml --release -- --nocapture

# 构建本地桌面安装包
npm run tauri:build
```

---

## 项目结构

```text
PrismView/
├── .github/workflows/     # GitHub Actions 跨平台自动构建与发布工作流
├── docs/                  # 架构与数据隔离文档
├── scripts/               # 跨平台启动脚本与 Windows 缩略图扩展构建脚本
├── src/                   # React 19 + TypeScript 前端界面
│   ├── components/        # 虚拟画廊、高清灯箱、底栏、查重、搜图、设置等组件
│   ├── utils/             # 筛选排序与格式化工具
│   ├── api.ts             # Tauri IPC 与 imgtool:// 协议封装
│   └── App.tsx            # 主界面与全局状态管理
└── src-tauri/             # Rust + Tauri 2 后端核心
    ├── capabilities/      # Tauri v2 权限声明
    ├── icons/             # 全平台透明圆角应用图标
    ├── linux/             # Linux Freedesktop 缩略图器配置
    ├── psd-thumb-ext/     # Windows Explorer IThumbnailProvider COM 扩展 (Rust cdylib)
    └── src/
        ├── psd.rs         # 并行流式 PSD/PSB 解析、内存 LRU 与无损金字塔瓦片引擎
        ├── file_assoc.rs  # 跨平台默认打开方式注册与桌面缩略图挂载
        ├── updater.rs     # GitHub Releases 自动检测更新、流式下载与安装启动
        ├── thumbnail_cli.rs # 命令行无界面缩略图生成器 (--thumbnail)
        ├── thumb_cache.rs # SHA-256 分片磁盘缩略图缓存
        ├── scanner.rs     # 独立线程流式目录扫描与文件头尺寸读取
        ├── duplicates.rs  # BLAKE3 + dHash 查重引擎
        ├── visual_index.rs# 本地 64 维视觉特征索引与搜图引擎
        └── file_ops.rs    # 重命名、批量重命名、复制/移动/回收站
```

---

## 开源协议

基于 [MIT License](./LICENSE) 开源。

# PrismView（棱镜看图）

基于 **Rust + Tauri 2 + React 19 + TypeScript** 构建的跨平台高性能桌面看图与图像资产管理工具（支持 Windows / macOS / Linux），专为**数万张大图目录**与**超大 PSD 文件**优化。

## 核心架构优势

1. **自定义异步协议 (`imgtool://`) + 持久化磁盘缩略图缓存**
   - 画廊视图不直接加载数十 MB 原图，而是由 Rust `rayon` 线程池异步生成缩略图，按 `路径 + 文件大小 + 修改时间` 的 SHA-256 哈希分片缓存到系统缓存目录，二次打开毫秒级渲染。
2. **进程内纯 Rust 流式 PSD 解码器 (`src-tauri/src/psd.rs`)**
   - 零外部子进程开销，打开大 PSD 时 `O(1)` 跳过整个 Layer & Mask 图层段，不将数百 MB 图层读入内存。
   - 优先提取 1033/1036 内嵌缩略图；无内嵌缩略图时流式降采样解码合成图；全屏灯箱支持**渐进式三段加载**（缩略图 → 高清预览 → 放大时按需解码 512×512 视口瓦片）。
3. **流式并发目录扫描 + 文件头尺寸读取**
   - `WalkDir` + `Rayon` 并行扫描，前 200 张立即推送首屏渲染，后续每 1500 张分批流式推送；尺寸信息通过 `imagesize` 仅读取文件头字节按需补齐。
4. **原生轻量化运行**
   - 复用系统原生 WebView（Windows WebView2 / macOS WKWebView / Linux WebKitGTK），打包体积小、内存占用低。

## 主要功能

- **图库浏览与筛选**：支持 `JPG / JPEG / PNG / GIF / WEBP / BMP / TIF / TIFF / PSD`；支持递归扫描、命令行单图打开、关键字/多格式/体积/宽高/修改日期/横竖构图/收藏筛选与 6 种排序。
- **高性能虚拟化画廊**：基于 `@tanstack/react-virtual` 的网格与列表视图，支持紧凑/标准/大图三种密度、框选与 `Ctrl`/`Shift` 多选。
- **全页面联动底部信息栏**：常驻底部状态栏，实时显示当前选中或悬停文件的完整绝对路径、一键复制路径、一键在系统文件管理器中定位、分辨率、体积、修改时间及多选汇总。
- **全屏看图灯箱**：20%–800% 缩放、拖拽平移、90° 旋转、滚轮与 `Ctrl + 滚轮` 缩放/切图互斥联动、底部胶片缩略图条、邻图预加载、大 PSD 瓦片高清。
- **收藏夹**：全局星标收藏、独立收藏视图、自动校验失效路径并支持一键清理。
- **重复与相似图片查重**：三级加速（体积分组 → 4KB 首尾快哈希 → `BLAKE3` 精准哈希）+ `dHash` 视觉相似聚类，支持一键保留每组首图并批量清理。
- **文件批处理**：行内重命名、批量重命名（正则替换 + `{name}/{index}/{ext}` 模板 + 冲突实时预览 + 两阶段安全重命名）、复制、移动、回收站删除、永久删除。
- **离线视觉与风格搜图**：纯本地 64 维色彩空间 + Sobel 边缘方向特征索引，支持自动建索引、以图搜相似、文件名与中文风格/色调词检索。
- **外观与缓存管理**：深/浅主题、自定义背景图（透明度与高斯模糊）、缓存占用统计与一键清理。

## 数据隔离说明

本项目严格遵循**代码仓库与用户运行数据完全隔离**的原则，运行过程中不会向项目目录写入任何缓存、索引或个人配置：

| 数据类型 | 存储位置 | 是否进入 Git |
| :--- | :--- | :--- |
| 缩略图与 PSD 预览缓存 | 系统缓存目录 `ImageTools/thumbs-v1`（Windows 为 `%LOCALAPPDATA%\ImageTools\thumbs-v1`） | 否（仓库外） |
| 视觉搜图特征索引 | 系统缓存目录 `ImageTools/visual-index-v1.json` | 否（仓库外） |
| 界面偏好、收藏夹、最近目录 | WebView `localStorage` | 否（仓库外） |
| 本地压测素材与构建产物 | `.local-bench/`、`src-tauri/target/`、`dist/`、`node_modules/` | 否（已由 `.gitignore` 忽略） |

更详细的模块划分与数据流设计见 [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)。

## 项目结构

```text
ImageTools/
├── docs/                  # 架构与数据隔离文档
├── scripts/               # 图标生成与 PSD 效率对比压测脚本
├── src/                   # React 19 + TypeScript 前端界面
│   ├── components/        # 虚拟画廊、灯箱、底栏、查重、搜图、设置等组件
│   ├── utils/             # 筛选排序与格式化工具
│   ├── api.ts             # Tauri IPC 与 imgtool:// 协议封装
│   └── App.tsx            # 主界面与全局状态管理
└── src-tauri/             # Rust + Tauri 2 后端核心
    ├── capabilities/      # Tauri 权限声明
    ├── icons/             # 应用图标资源
    └── src/
        ├── bin/bench_psd.rs # 100 张大图 PSD 生成与性能基准测试工具
        ├── psd.rs         # 流式 PSD 解析、缩略图与瓦片解码器
        ├── thumb_cache.rs # SHA-256 分片磁盘缩略图缓存
        ├── scanner.rs     # 多线程流式目录扫描与文件头尺寸读取
        ├── duplicates.rs  # BLAKE3 + dHash 查重引擎
        ├── visual_index.rs# 本地 64 维视觉特征索引与搜图引擎
        └── file_ops.rs    # 重命名、批量重命名、复制/移动/回收站
```

## 快速开始

### 环境要求
- Node.js 20+
- Rust 工具链 (`rustup` / `cargo`)
- Windows 需系统内置 WebView2 Runtime（Windows 10/11 默认已安装）

### 安装依赖与启动开发模式

```powershell
npm install
npm run tauri:dev
```

如需以 Release 优化性能运行开发模式（推荐测试大图目录与超大 PSD 时使用）：

```powershell
npx tauri dev --release
```

### 运行单元测试与性能压测

```powershell
# 运行 Rust 单元测试（含视觉特征提取与搜图校验）
cargo test --manifest-path src-tauri/Cargo.toml

# 生成 100 张 4000x3000 大图 PSD 到 .local-bench/ 并执行解码基准测试
npm run bench:psd
```

### 构建桌面安装包

```powershell
npm run tauri:build
```

## 开源协议

基于 [MIT License](./LICENSE) 开源。

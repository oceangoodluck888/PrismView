# Changelog

本项目的所有重要版本变更都会记录在此文件中。版本号遵循 [Semantic Versioning](https://semver.org/) 规范。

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

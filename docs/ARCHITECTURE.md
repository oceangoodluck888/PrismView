# PrismView 架构与数据隔离说明

## 1. 整体架构

PrismView 采用 **Tauri 2 (Rust 后端) + React 19 (TypeScript 前端)** 分层架构：

- **前端渲染层 (`src/`)**：只负责 UI 布局、虚拟滚动视口管理与状态联动，不直接接触原始大文件字节流。
- **异步自定义协议层 (`imgtool://`)**：前端 `<img>` 标签直接请求 `imgtool://` 路由（Windows WebView2 下映射为 `imgtool.localhost`），后端在 `rayon` 线程池并发响应：
  - `/thumb?path=...&max=...`：返回命中磁盘缓存或实时生成的缩略图。
  - `/raw?path=...`：直接流式返回原图（TIFF 自动转 PNG，PSD 自动走 2048px 预览）。
  - `/psd-preview?path=...&w=...&h=...`：流式降采样解码大 PSD 预览图。
  - `/psd-tile?path=...&x=...&y=...&w=...&h=...`：灯箱高倍放大时按需解码 512×512 局部瓦片。
- **Rust 原生核心层 (`src-tauri/src/`)**：
  - `scanner.rs`：`WalkDir` 遍历 + `Rayon` 并行 `stat`，首批 200 张立即推送 `scan:batch`，后续每 1500 张分批推送；`imagesize` 仅读文件头获取宽高。
  - `psd.rs`：自研流式 PSD 解析器，跳过 Layer & Mask 段直接定位 1033/1036 资源块与 Image Data 合成段，支持 PackBits RLE 与 Raw 行级解码。
  - `thumb_cache.rs`：基于 `SHA-256(path | size | mtime | tag)` 的 256 分片磁盘缓存，默认上限 2 GB。
  - `duplicates.rs`：体积分组 → 4KB 首尾快哈希 → `BLAKE3` 全量哈希 + 64-bit `dHash` 汉明距离聚类。
  - `visual_index.rs`：64 维本地视觉特征（3×3 空间亮度/色度矩 + 12-bin 色相直方图 + 8-bin Sobel 边缘方向直方图 + 8 维全局明暗/饱和度/色温统计）+ 增量索引持久化。

## 2. 数据隔离与隐私边界

1. **零仓库污染**：
   - 运行期所有磁盘缓存与视觉索引统一写入操作系统标准用户缓存目录（`dirs::cache_dir()/ImageTools/`），与代码目录完全解耦。
   - 用户偏好（主题、密度、滚轮行为、背景图设置）、收藏夹与最近目录保存在本地 WebView `localStorage`，不生成仓库内配置文件。
2. **零外部网络上传**：
   - 所有目录扫描、PSD 解码、重复图查重与视觉搜图均在本地离线完成，不向外部服务器上传图片或文件路径。
3. **测试与压测隔离**：
   - `npm run bench:psd` 生成的 100 张大图 PSD 统一放置在 `.local-bench/` 目录（已被 `.gitignore` 忽略），不会误提交到 Git 仓库。
   - Rust 单元测试均在系统临时目录 (`std::env::temp_dir()`) 创建与清理测试样本。

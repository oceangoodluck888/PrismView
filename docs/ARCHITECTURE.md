# PrismView 架构与数据隔离说明

## 1. 整体架构

PrismView 采用 **Tauri 2 (Rust 后端) + React 19 (TypeScript 前端)** 分层架构：

- **前端渲染层 (`src/`)**：负责 UI 布局、虚拟滚动视口管理、真实像素级灯箱交互与视口裁剪瓦片调度，不直接接触原始大文件字节流。
- **异步自定义协议层 (`imgtool://`)**：前端 `<img>` 直接请求 `imgtool://` 路由（Windows WebView2 下映射为 `imgtool.localhost`），后端在 `rayon` 线程池并发响应：
  - `/thumb?path=...&max=...`：返回命中磁盘缓存或实时生成的缩略图（PSD 优先提取 1033/1036 内嵌缩略图）。
  - `/raw?path=...`：直接流式返回原图（TIFF 自动转 PNG，PSD 自动走 2560px 高清预览）。
  - `/psd-preview?path=...&w=...&h=...`：返回高清基础预览（原生尺寸或含透明通道输出 Fast 无损 PNG，超大图不透明预览输出 JPEG Q94），缓存键带版本号 `psd-prev-v2`。
  - `/psd-tile?path=...&x=...&y=...&w=...&h=...&dw=...&dh=...`：直接从内存合成图 LRU 缓存裁剪并返回 **100% 无损 Fast PNG** 金字塔瓦片（支持 1:1 / 1:2 / 1:4 / 1:8 级缩放），不写磁盘缓存。
- **Rust 原生核心层 (`src-tauri/src/`)**：
  - `scanner.rs`：`WalkDir` 遍历 + `Rayon` 并行 `stat`，首批 200 张立即推送 `scan:batch`，后续每 1500 张分批推送；`imagesize` 仅读文件头获取宽高。
  - `psd.rs`：自研高速 PSD/PSB 解析器，`O(1)` 跳过 Layer & Mask 段（仅探测图层数正负以识别复合透明通道）直达 Image Data 合成段；支持 RGB/RGBA（白底反预乘）/CMYK/灰度/索引色、8-bit/16-bit、RAW/PackBits RLE；80MP 以内单次顺序读入 + Rayon 全核并行解码并写入内存 LRU（最多 4 张 / 384MB，含单飞锁）；>80MP 超大图自动走 RLE 索引缓存与条带批量解码；内置多线程固定点数区域缩图器。
  - `thumb_cache.rs`：基于 `SHA-256(path | size | mtime | tag)` 的 256 分片磁盘缓存，默认上限 2 GB。
  - `duplicates.rs`：体积分组 → 4KB 首尾快哈希 → `BLAKE3` 全量哈希 + 64-bit `dHash` 汉明距离聚类。
  - `visual_index.rs`：64 维本地视觉特征（3×3 空间亮度/色度矩 + 12-bin 色相直方图 + 8-bin Sobel 边缘方向直方图 + 8 维全局明暗/饱和度/色温统计）+ 增量索引持久化。

## 2. 数据隔离与隐私边界

1. **零仓库污染**：
   - 运行期所有磁盘缓存与视觉索引统一写入操作系统标准用户缓存目录（`dirs::cache_dir()/ImageTools/`），与代码目录完全解耦。
   - 用户偏好（主题、密度、滚轮行为、背景图设置）、收藏夹与最近目录保存在本地 WebView `localStorage`，不生成仓库内配置文件。
2. **零外部网络上传**：
   - 所有目录扫描、PSD 解码、重复图查重与视觉搜图均在本地离线完成，不向外部服务器上传图片或文件路径。
3. **测试隔离**：
   - Rust 单元测试均在系统临时目录 (`std::env::temp_dir()`) 创建与清理测试样本，不污染项目仓库。

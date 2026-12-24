use crate::models::{
    VisualIndexProgress, VisualIndexState, VisualScope, VisualSearchMatch, VisualSearchResult,
};
use crate::psd;
use crate::scanner::{build_image_item, is_supported_image, read_image_metadata};
use image::imageops::FilterType;
use parking_lot::RwLock;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use walkdir::WalkDir;

const FEATURE_DIM: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredEntry {
    path: String,
    scope_id: String,
    size_bytes: u64,
    modified_ms: i64,
    name_lower: String,
    rel_lower: String,
    vector: Vec<f32>,
    meta: VisualStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VisualStats {
    brightness: f32,
    contrast: f32,
    saturation: f32,
    warmth: f32,
    dark_ratio: f32,
    bright_ratio: f32,
    edge_density: f32,
    aspect: f32,
    hue_bins: [f32; 12],
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedIndex {
    scopes: Vec<VisualScope>,
    entries: HashMap<String, StoredEntry>,
}

pub struct VisualIndexManager {
    store_path: PathBuf,
    data: Arc<RwLock<PersistedIndex>>,
    progress: Arc<RwLock<VisualIndexProgress>>,
    cancel_flag: Arc<AtomicBool>,
}

impl VisualIndexManager {
    pub fn new() -> Self {
        let base = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("ImageTools");
        let _ = fs::create_dir_all(&base);
        let store_path = base.join("visual-index-v1.json");
        let loaded: PersistedIndex = fs::read_to_string(&store_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        Self {
            store_path,
            data: Arc::new(RwLock::new(loaded)),
            progress: Arc::new(RwLock::new(VisualIndexProgress {
                state: "idle".into(),
                processed: 0,
                total: 0,
                message: "就绪".into(),
            })),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    fn persist(&self) {
        let snapshot = self.data.read().clone();
        if let Ok(json) = serde_json::to_string(&snapshot) {
            let _ = fs::write(&self.store_path, json);
        }
    }

    pub fn get_state(&self) -> VisualIndexState {
        let data = self.data.read();
        let progress = self.progress.read().clone();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for entry in data.entries.values() {
            *counts.entry(entry.scope_id.as_str()).or_insert(0) += 1;
        }
        let scopes = data
            .scopes
            .iter()
            .map(|s| VisualScope {
                id: s.id.clone(),
                path: s.path.clone(),
                enabled: s.enabled,
                indexed_count: counts.get(s.id.as_str()).copied().unwrap_or(0),
            })
            .collect();
        VisualIndexState {
            scopes,
            total_indexed: data.entries.len(),
            progress,
        }
    }

    pub fn add_scopes(&self, paths: Vec<String>) -> VisualIndexState {
        {
            let mut data = self.data.write();
            let existing: HashSet<String> = data
                .scopes
                .iter()
                .map(|s| s.path.to_lowercase())
                .collect();
            for p in paths {
                let norm = p.trim().to_string();
                if norm.is_empty() || existing.contains(&norm.to_lowercase()) {
                    continue;
                }
                let id = format!(
                    "scope-{:x}",
                    blake3::hash(norm.to_lowercase().as_bytes()).as_bytes()[0..6]
                        .iter()
                        .fold(0u64, |acc, &b| (acc << 8) | b as u64)
                );
                data.scopes.push(VisualScope {
                    id,
                    path: norm,
                    enabled: true,
                    indexed_count: 0,
                });
            }
        }
        self.persist();
        self.get_state()
    }

    pub fn toggle_scope(&self, scope_id: &str, enabled: bool) -> VisualIndexState {
        {
            let mut data = self.data.write();
            if let Some(s) = data.scopes.iter_mut().find(|s| s.id == scope_id) {
                s.enabled = enabled;
            }
        }
        self.persist();
        self.get_state()
    }

    pub fn remove_scope(&self, scope_id: &str) -> VisualIndexState {
        {
            let mut data = self.data.write();
            data.scopes.retain(|s| s.id != scope_id);
            data.entries.retain(|_, e| e.scope_id != scope_id);
        }
        self.persist();
        self.get_state()
    }

    pub fn clear_index(&self) -> VisualIndexState {
        self.cancel_flag.store(true, Ordering::Relaxed);
        {
            let mut data = self.data.write();
            data.entries.clear();
        }
        {
            let mut prog = self.progress.write();
            *prog = VisualIndexProgress {
                state: "idle".into(),
                processed: 0,
                total: 0,
                message: "索引已清空".into(),
            };
        }
        self.persist();
        self.get_state()
    }

    pub fn cancel_indexing(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn start_refresh(self: &Arc<Self>, app: AppHandle) {
        self.cancel_flag.store(false, Ordering::Relaxed);
        let mgr = Arc::clone(self);

        std::thread::spawn(move || {
            let scopes: Vec<VisualScope> = mgr
                .data
                .read()
                .scopes
                .iter()
                .filter(|s| s.enabled)
                .cloned()
                .collect();

            let emit_prog = |state: &str, processed: usize, total: usize, msg: &str| {
                let p = VisualIndexProgress {
                    state: state.into(),
                    processed,
                    total,
                    message: msg.into(),
                };
                *mgr.progress.write() = p.clone();
                let _ = app.emit("visual:progress", p);
            };

            if scopes.is_empty() {
                emit_prog("ready", 0, 0, "请先添加并启用检索目录");
                return;
            }

            emit_prog("indexing", 0, 0, "正在扫描目录中的图片...");
            let mut tasks: Vec<(String, PathBuf, PathBuf)> = Vec::new();
            let mut active_keys: HashSet<String> = HashSet::new();

            for scope in &scopes {
                let root = PathBuf::from(&scope.path);
                if !root.exists() {
                    continue;
                }
                for entry in WalkDir::new(&root).into_iter().flatten() {
                    if mgr.cancel_flag.load(Ordering::Relaxed) {
                        emit_prog("idle", 0, 0, "已取消索引");
                        return;
                    }
                    if entry.file_type().is_file() && is_supported_image(entry.path()) {
                        let key = entry.path().to_string_lossy().to_lowercase();
                        active_keys.insert(key);
                        tasks.push((scope.id.clone(), entry.into_path(), root.clone()));
                    }
                }
            }

            // Filter unchanged already-indexed entries
            let existing_map: HashMap<String, (u64, i64)> = {
                let data = mgr.data.read();
                data.entries
                    .iter()
                    .map(|(k, v)| (k.clone(), (v.size_bytes, v.modified_ms)))
                    .collect()
            };

            let to_process: Vec<(String, PathBuf, PathBuf)> = tasks
                .into_iter()
                .filter(|(_, p, _)| {
                    let key = p.to_string_lossy().to_lowercase();
                    let Ok(meta) = fs::metadata(p) else {
                        return false;
                    };
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    match existing_map.get(&key) {
                        Some(&(sz, mt)) if sz == meta.len() && mt == mtime => false,
                        _ => true,
                    }
                })
                .collect();

            let total = to_process.len();
            if total == 0 {
                // Prune deleted files
                {
                    let mut data = mgr.data.write();
                    let enabled_ids: HashSet<&str> =
                        scopes.iter().map(|s| s.id.as_str()).collect();
                    data.entries.retain(|k, e| {
                        !enabled_ids.contains(e.scope_id.as_str()) || active_keys.contains(k)
                    });
                }
                mgr.persist();
                emit_prog("ready", 0, 0, "索引已是最新状态");
                return;
            }

            let mut processed = 0usize;
            for chunk in to_process.chunks(64) {
                if mgr.cancel_flag.load(Ordering::Relaxed) {
                    mgr.persist();
                    emit_prog("idle", processed, total, "已取消索引");
                    return;
                }

                let batch: Vec<(String, StoredEntry)> = chunk
                    .par_iter()
                    .filter_map(|(scope_id, path, root)| {
                        let item = build_image_item(path, root).ok()?;
                        let (vector, stats) = extract_visual_features(path, item.is_psd)?;
                        let key = path.to_string_lossy().to_lowercase();
                        Some((
                            key,
                            StoredEntry {
                                path: item.path,
                                scope_id: scope_id.clone(),
                                size_bytes: item.size_bytes,
                                modified_ms: item.modified_ms,
                                name_lower: item.name.to_lowercase(),
                                rel_lower: item.relative_path.to_lowercase(),
                                vector,
                                meta: stats,
                            },
                        ))
                    })
                    .collect();

                {
                    let mut data = mgr.data.write();
                    for (k, entry) in batch {
                        data.entries.insert(k, entry);
                    }
                }

                processed += chunk.len();
                emit_prog(
                    "indexing",
                    processed,
                    total,
                    &format!("正在提取视觉特征 ({processed}/{total})"),
                );
            }

            // Prune stale entries from enabled scopes
            {
                let mut data = mgr.data.write();
                let enabled_ids: HashSet<&str> = scopes.iter().map(|s| s.id.as_str()).collect();
                data.entries.retain(|k, e| {
                    !enabled_ids.contains(e.scope_id.as_str()) || active_keys.contains(k)
                });
            }
            mgr.persist();
            emit_prog("ready", total, total, &format!("已完成 {total} 张图片的特征索引"));
        });
    }

    pub fn search_by_image(
        &self,
        query_path: &str,
        limit: usize,
    ) -> Result<VisualSearchResult, String> {
        let started = Instant::now();
        let qpath = Path::new(query_path);
        let is_psd = qpath
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("psd"))
            .unwrap_or(false);
        let (qvec, _) = extract_visual_features(qpath, is_psd)
            .ok_or_else(|| "无法解析参考图片的视觉特征".to_string())?;

        let data = self.data.read();
        let enabled_scopes: HashMap<&str, &str> = data
            .scopes
            .iter()
            .filter(|s| s.enabled)
            .map(|s| (s.id.as_str(), s.path.as_str()))
            .collect();

        let entries: Vec<&StoredEntry> = data
            .entries
            .values()
            .filter(|e| enabled_scopes.contains_key(e.scope_id.as_str()))
            .collect();

        let mut scored: Vec<(&StoredEntry, f32)> = entries
            .par_iter()
            .map(|e| (*e, cosine_sim(&qvec, &e.vector)))
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(limit.clamp(1, 200));

        let matches = scored
            .into_iter()
            .filter_map(|(entry, score)| {
                let root = enabled_scopes
                    .get(entry.scope_id.as_str())
                    .map(Path::new)
                    .unwrap_or_else(|| Path::new(""));
                let p = Path::new(&entry.path);
                let mut item = build_image_item(p, root).ok()?;
                let meta = read_image_metadata(p);
                item.width = meta.width;
                item.height = meta.height;
                Some(VisualSearchMatch {
                    item,
                    score: (score * 100.0).clamp(0.0, 100.0),
                })
            })
            .collect();

        Ok(VisualSearchResult {
            mode: "image".into(),
            query: query_path.to_string(),
            elapsed_ms: started.elapsed().as_millis() as u64,
            matches,
        })
    }

    pub fn search_by_text(&self, query: &str, limit: usize) -> VisualSearchResult {
        let started = Instant::now();
        let q = query.trim().to_lowercase();
        let data = self.data.read();
        let enabled_scopes: HashMap<&str, &str> = data
            .scopes
            .iter()
            .filter(|s| s.enabled)
            .map(|s| (s.id.as_str(), s.path.as_str()))
            .collect();

        let entries: Vec<&StoredEntry> = data
            .entries
            .values()
            .filter(|e| enabled_scopes.contains_key(e.scope_id.as_str()))
            .collect();

        let tokens: Vec<&str> = q
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、' | ';' | '；'))
            .filter(|t| !t.is_empty())
            .collect();

        let mut scored: Vec<(&StoredEntry, f32)> = entries
            .par_iter()
            .map(|e| (*e, score_text_query(e, &q, &tokens)))
            .filter(|&(_, s)| s > 0.05)
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(limit.clamp(1, 200));

        let matches = scored
            .into_iter()
            .filter_map(|(entry, score)| {
                let root = enabled_scopes
                    .get(entry.scope_id.as_str())
                    .map(Path::new)
                    .unwrap_or_else(|| Path::new(""));
                let p = Path::new(&entry.path);
                let mut item = build_image_item(p, root).ok()?;
                let meta = read_image_metadata(p);
                item.width = meta.width;
                item.height = meta.height;
                Some(VisualSearchMatch {
                    item,
                    score: (score * 100.0).clamp(0.0, 100.0),
                })
            })
            .collect();

        VisualSearchResult {
            mode: "text".into(),
            query: query.to_string(),
            elapsed_ms: started.elapsed().as_millis() as u64,
            matches,
        }
    }
}

fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max > 1e-5 { d / max } else { 0.0 };
    let h = if d < 1e-5 {
        0.0
    } else if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-5 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    (h, s, max)
}

fn extract_visual_features(path: &Path, is_psd: bool) -> Option<(Vec<f32>, VisualStats)> {
    let img = if is_psd {
        let (bytes, _) = psd::render_psd_preview_bytes(path, 192, 192, true).ok()?;
        image::load_from_memory(&bytes).ok()?
    } else {
        image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?
    };

    let aspect = (img.width() as f32 / img.height().max(1) as f32).clamp(0.2, 5.0);
    let rgb = img.resize_exact(48, 48, FilterType::Triangle).to_rgb8();
    let mut vec = Vec::with_capacity(FEATURE_DIM);

    // 1. 3x3 spatial color & luminance moments (36 dims)
    for gy in 0..3 {
        for gx in 0..3 {
            let mut sum_l = 0.0f32;
            let mut sum_a = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_l2 = 0.0f32;
            let count = 256.0f32; // 16x16
            for y in (gy * 16)..((gy + 1) * 16) {
                for x in (gx * 16)..((gx + 1) * 16) {
                    let p = rgb.get_pixel(x, y);
                    let r = p[0] as f32 / 255.0;
                    let g = p[1] as f32 / 255.0;
                    let b = p[2] as f32 / 255.0;
                    let l = 0.299 * r + 0.587 * g + 0.114 * b;
                    let a = r - g;
                    let bb = 0.5 * (r + g) - b;
                    sum_l += l;
                    sum_a += a;
                    sum_b += bb;
                    sum_l2 += l * l;
                }
            }
            let mean_l = sum_l / count;
            let std_l = (sum_l2 / count - mean_l * mean_l).max(0.0).sqrt();
            vec.push(mean_l);
            vec.push(sum_a / count);
            vec.push(sum_b / count);
            vec.push(std_l);
        }
    }

    // 2. 12-bin weighted Hue histogram + global mood stats
    let mut hue_bins = [0.0f32; 12];
    let mut total_l = 0.0f32;
    let mut total_l2 = 0.0f32;
    let mut total_s = 0.0f32;
    let mut total_warm = 0.0f32;
    let mut dark_cnt = 0.0f32;
    let mut bright_cnt = 0.0f32;
    let total_px = (48 * 48) as f32;

    let mut luma = [[0.0f32; 48]; 48];
    for y in 0..48 {
        for x in 0..48 {
            let p = rgb.get_pixel(x as u32, y as u32);
            let r = p[0] as f32 / 255.0;
            let g = p[1] as f32 / 255.0;
            let b = p[2] as f32 / 255.0;
            let l = 0.299 * r + 0.587 * g + 0.114 * b;
            luma[y][x] = l;
            total_l += l;
            total_l2 += l * l;
            if l < 0.22 {
                dark_cnt += 1.0;
            } else if l > 0.80 {
                bright_cnt += 1.0;
            }
            let (h, s, _) = rgb_to_hsv(r, g, b);
            total_s += s;
            total_warm += (r - b) * (0.3 + 0.7 * s);
            if s > 0.12 {
                let bin = ((h / 30.0) as usize).min(11);
                hue_bins[bin] += s;
            }
        }
    }
    let hue_sum: f32 = hue_bins.iter().sum::<f32>().max(1e-5);
    for b in &mut hue_bins {
        *b /= hue_sum;
        vec.push(*b * 1.4);
    }

    // 3. 8-bin Sobel edge orientation histogram
    let mut edge_bins = [0.0f32; 8];
    let mut edge_mag_sum = 0.0f32;
    for y in 1..47 {
        for x in 1..47 {
            let gx = -luma[y - 1][x - 1] + luma[y - 1][x + 1] - 2.0 * luma[y][x - 1]
                + 2.0 * luma[y][x + 1]
                - luma[y + 1][x - 1]
                + luma[y + 1][x + 1];
            let gy = -luma[y - 1][x - 1] - 2.0 * luma[y - 1][x] - luma[y - 1][x + 1]
                + luma[y + 1][x - 1]
                + 2.0 * luma[y + 1][x]
                + luma[y + 1][x + 1];
            let mag = (gx * gx + gy * gy).sqrt();
            edge_mag_sum += mag;
            if mag > 0.08 {
                let angle = gy.atan2(gx).rem_euclid(std::f32::consts::PI);
                let bin = ((angle / std::f32::consts::PI * 8.0) as usize).min(7);
                edge_bins[bin] += mag;
            }
        }
    }
    let edge_sum: f32 = edge_bins.iter().sum::<f32>().max(1e-5);
    for b in edge_bins {
        vec.push((b / edge_sum) * 0.9);
    }

    // 4. 8 global mood descriptors
    let brightness = total_l / total_px;
    let contrast = (total_l2 / total_px - brightness * brightness)
        .max(0.0)
        .sqrt();
    let saturation = total_s / total_px;
    let warmth = ((total_warm / total_px) + 1.0) * 0.5;
    let dark_ratio = dark_cnt / total_px;
    let bright_ratio = bright_cnt / total_px;
    let edge_density = (edge_mag_sum / ((46 * 46) as f32)).min(1.5) / 1.5;
    let aspect_norm = (aspect / (1.0 + aspect)).clamp(0.0, 1.0);

    vec.extend_from_slice(&[
        brightness,
        contrast,
        saturation,
        warmth,
        dark_ratio,
        bright_ratio,
        edge_density,
        aspect_norm,
    ]);

    // L2 normalize
    let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    for v in &mut vec {
        *v /= norm;
    }

    Some((
        vec,
        VisualStats {
            brightness,
            contrast,
            saturation,
            warmth,
            dark_ratio,
            bright_ratio,
            edge_density,
            aspect,
            hue_bins,
        },
    ))
}

fn score_text_query(entry: &StoredEntry, full_q: &str, tokens: &[&str]) -> f32 {
    let m = &entry.meta;
    let mut style_score = 0.0f32;
    let mut style_hits = 0.0f32;

    let mut add = |val: f32| {
        style_score += val.clamp(0.0, 1.0);
        style_hits += 1.0;
    };

    // Brightness / Mood
    if full_q.contains("暗") || full_q.contains("黑") || full_q.contains("夜") || full_q.contains("dark") || full_q.contains("night") {
        add(m.dark_ratio * 0.7 + (1.0 - m.brightness) * 0.6);
    }
    if full_q.contains("亮") || full_q.contains("白") || full_q.contains("清新") || full_q.contains("日系") || full_q.contains("bright") || full_q.contains("light") {
        add(m.bright_ratio * 0.6 + m.brightness * 0.7);
    }
    // Saturation & style
    if full_q.contains("黑白") || full_q.contains("单色") || full_q.contains("素描") || full_q.contains("线稿") || full_q.contains("mono") {
        add((1.0 - m.saturation * 2.5).max(0.0));
    }
    if full_q.contains("赛博") || full_q.contains("霓虹") || full_q.contains("cyber") || full_q.contains("neon") {
        let neon_hue = m.hue_bins[8] + m.hue_bins[9] + m.hue_bins[10] + m.hue_bins[6] + m.hue_bins[7];
        add(m.dark_ratio * 0.4 + m.saturation * 0.4 + neon_hue * 0.6);
    }
    if full_q.contains("高饱和") || full_q.contains("鲜艳") || full_q.contains("绚丽") || full_q.contains("vivid") {
        add((m.saturation * 1.6).min(1.0));
    }
    if full_q.contains("低饱和") || full_q.contains("莫兰迪") || full_q.contains("复古") || full_q.contains("胶片") || full_q.contains("vintage") {
        add((1.0 - (m.saturation - 0.25).abs() * 2.5).max(0.0));
    }
    if full_q.contains("极简") || full_q.contains("留白") || full_q.contains("简约") || full_q.contains("minimal") {
        add((1.0 - m.edge_density * 1.4).max(0.0) * 0.7 + (1.0 - m.contrast).max(0.0) * 0.3);
    }
    if full_q.contains("细节") || full_q.contains("复杂") || full_q.contains("建筑") || full_q.contains("场景") || full_q.contains("机械") {
        add((m.edge_density * 1.5).min(1.0));
    }
    if full_q.contains("暖") || full_q.contains("夕阳") || full_q.contains("日落") || full_q.contains("秋") || full_q.contains("warm") {
        add(((m.warmth - 0.45) * 2.2).clamp(0.0, 1.0));
    }
    if full_q.contains("冷") || full_q.contains("冰") || full_q.contains("雪") || full_q.contains("科技") || full_q.contains("cool") {
        add(((0.55 - m.warmth) * 2.2).clamp(0.0, 1.0));
    }
    // Colors (12 hue bins: 0=red, 1=orange, 2=yellow, 3-4=green, 5-6=cyan, 7-8=blue, 9-10=purple/magenta, 11=pink/red)
    if full_q.contains("红") || full_q.contains("red") {
        add((m.hue_bins[0] + m.hue_bins[11]) * 2.2);
    }
    if full_q.contains("橙") || full_q.contains("橘") || full_q.contains("orange") {
        add(m.hue_bins[1] * 2.8);
    }
    if full_q.contains("黄") || full_q.contains("金") || full_q.contains("yellow") || full_q.contains("gold") {
        add((m.hue_bins[1] * 0.5 + m.hue_bins[2]) * 2.5);
    }
    if full_q.contains("绿") || full_q.contains("森") || full_q.contains("草") || full_q.contains("green") || full_q.contains("forest") {
        add((m.hue_bins[3] + m.hue_bins[4]) * 2.2);
    }
    if full_q.contains("青") || full_q.contains("cyan") || full_q.contains("teal") {
        add((m.hue_bins[5] + m.hue_bins[6]) * 2.4);
    }
    if full_q.contains("蓝") || full_q.contains("海") || full_q.contains("天") || full_q.contains("blue") || full_q.contains("sky") {
        add((m.hue_bins[6] + m.hue_bins[7] + m.hue_bins[8]) * 2.0);
    }
    if full_q.contains("紫") || full_q.contains("purple") || full_q.contains("violet") {
        add((m.hue_bins[9] + m.hue_bins[10]) * 2.5);
    }
    if full_q.contains("粉") || full_q.contains("樱") || full_q.contains("pink") {
        add((m.hue_bins[10] + m.hue_bins[11]) * 1.8 + m.brightness * 0.3);
    }
    // Orientation
    if full_q.contains("横屏") || full_q.contains("横图") || full_q.contains("壁纸") || full_q.contains("landscape") {
        add(if m.aspect > 1.2 { 1.0 } else { 0.1 });
    }
    if full_q.contains("竖屏") || full_q.contains("竖图") || full_q.contains("海报") || full_q.contains("portrait") {
        add(if m.aspect < 0.85 { 1.0 } else { 0.1 });
    }

    // Filename / relative path text match boost
    let mut name_score = 0.0f32;
    if !tokens.is_empty() {
        let mut matched = 0usize;
        for tok in tokens {
            if entry.name_lower.contains(tok) || entry.rel_lower.contains(tok) {
                matched += 1;
            }
        }
        name_score = matched as f32 / tokens.len() as f32;
    }

    if style_hits > 0.0 {
        let avg_style = style_score / style_hits;
        if name_score > 0.0 {
            (avg_style * 0.65 + name_score * 0.35).min(1.0)
        } else {
            avg_style * 0.92
        }
    } else {
        name_score
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, RgbImage};

    #[test]
    fn test_visual_feature_extraction_and_ranking() {
        let tmp = std::env::temp_dir().join("imagetools_visual_unit_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let red_path = tmp.join("sunset_warm.png");
        let blue_path = tmp.join("ocean_cool.png");
        let dark_path = tmp.join("night_dark.jpg");

        let mut red = RgbImage::new(64, 64);
        for p in red.pixels_mut() {
            *p = Rgb([235, 85, 40]);
        }
        red.save_with_format(&red_path, ImageFormat::Png).unwrap();

        let mut blue = RgbImage::new(64, 64);
        for p in blue.pixels_mut() {
            *p = Rgb([35, 110, 230]);
        }
        blue.save_with_format(&blue_path, ImageFormat::Png).unwrap();

        // Intentionally save PNG bytes with .jpg extension to verify guessed-format decoding
        let mut dark = RgbImage::new(64, 64);
        for p in dark.pixels_mut() {
            *p = Rgb([15, 18, 25]);
        }
        dark.save_with_format(&dark_path, ImageFormat::Png).unwrap();

        let (v_red, s_red) = extract_visual_features(&red_path, false).expect("red features");
        let (v_blue, s_blue) = extract_visual_features(&blue_path, false).expect("blue features");
        let (v_dark, s_dark) = extract_visual_features(&dark_path, false).expect("dark features");

        assert_eq!(v_red.len(), FEATURE_DIM);
        // Self-similarity should be ~1.0 and strictly higher than cross-color similarity
        let sim_self = cosine_sim(&v_red, &v_red);
        let sim_cross = cosine_sim(&v_red, &v_blue);
        assert!(sim_self > 0.99, "self sim={sim_self}");
        assert!(sim_self > sim_cross, "self={sim_self} vs cross={sim_cross}");

        // Text style scoring checks
        let e_red = StoredEntry {
            path: red_path.to_string_lossy().into_owned(),
            scope_id: "s1".into(),
            size_bytes: 100,
            modified_ms: 1,
            name_lower: "sunset_warm.png".into(),
            rel_lower: "sunset_warm.png".into(),
            vector: v_red,
            meta: s_red,
        };
        let e_blue = StoredEntry {
            path: blue_path.to_string_lossy().into_owned(),
            scope_id: "s1".into(),
            size_bytes: 100,
            modified_ms: 1,
            name_lower: "ocean_cool.png".into(),
            rel_lower: "ocean_cool.png".into(),
            vector: v_blue,
            meta: s_blue,
        };
        let e_dark = StoredEntry {
            path: dark_path.to_string_lossy().into_owned(),
            scope_id: "s1".into(),
            size_bytes: 100,
            modified_ms: 1,
            name_lower: "night_dark.jpg".into(),
            rel_lower: "night_dark.jpg".into(),
            vector: v_dark,
            meta: s_dark,
        };

        assert!(score_text_query(&e_red, "暖色调夕阳", &["暖色调夕阳"]) > score_text_query(&e_blue, "暖色调夕阳", &["暖色调夕阳"]));
        assert!(score_text_query(&e_blue, "蓝色海洋天空", &["蓝色海洋天空"]) > score_text_query(&e_red, "蓝色海洋天空", &["蓝色海洋天空"]));
        assert!(score_text_query(&e_dark, "暗黑夜景", &["暗黑夜景"]) > score_text_query(&e_red, "暗黑夜景", &["暗黑夜景"]));

        let _ = fs::remove_dir_all(&tmp);
    }
}

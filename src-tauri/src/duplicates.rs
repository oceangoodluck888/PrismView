use crate::models::{DuplicateGroup, DuplicateScanResult, ImageItem, ScanIssue};
use crate::psd;
use crate::scanner::{build_image_item, is_supported_image, read_image_metadata};
use image::imageops::FilterType;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;
use walkdir::WalkDir;

fn partial_hash(path: &Path, size: u64) -> Result<[u8; 32], String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 4096];
    let n = file.read(&mut buf).map_err(|e| e.to_string())?;
    hasher.update(&buf[..n]);
    if size > 8192 {
        file.seek(SeekFrom::End(-4096)).map_err(|e| e.to_string())?;
        let n2 = file.read(&mut buf).map_err(|e| e.to_string())?;
        hasher.update(&buf[..n2]);
    }
    Ok(*hasher.finalize().as_bytes())
}

fn full_blake3(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn compute_dhash(path: &Path, is_psd: bool) -> Option<u64> {
    let dyn_img = if is_psd {
        let (bytes, _) = psd::render_psd_preview_bytes(path, 128, 128, true).ok()?;
        image::load_from_memory(&bytes).ok()?
    } else {
        image::open(path).ok()?
    };
    let gray = dyn_img
        .resize_exact(9, 8, FilterType::Triangle)
        .to_luma8();
    let mut hash: u64 = 0;
    let mut bit = 0u32;
    for y in 0..8 {
        for x in 0..8 {
            let left = gray.get_pixel(x, y)[0];
            let right = gray.get_pixel(x + 1, y)[0];
            if left > right {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    Some(hash)
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

pub fn scan_duplicates(
    root_paths: &[String],
    include_similar: bool,
    max_hamming: u32,
) -> DuplicateScanResult {
    let started = Instant::now();
    let mut issues: Vec<ScanIssue> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut candidate_files: Vec<(PathBuf, PathBuf)> = Vec::new();

    for root_str in root_paths {
        let root = PathBuf::from(root_str);
        if !root.exists() {
            issues.push(ScanIssue {
                path: root_str.clone(),
                reason: "目录不存在".into(),
            });
            continue;
        }
        for entry in WalkDir::new(&root) {
            match entry {
                Ok(e) => {
                    if e.file_type().is_file() && is_supported_image(e.path()) {
                        let key = e.path().to_string_lossy().to_lowercase();
                        if seen_keys.insert(key) {
                            candidate_files.push((e.into_path(), root.clone()));
                        }
                    }
                }
                Err(err) => issues.push(ScanIssue {
                    path: err
                        .path()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| root_str.clone()),
                    reason: err.to_string(),
                }),
            }
        }
    }

    let items: Vec<ImageItem> = candidate_files
        .par_iter()
        .filter_map(|(path, root)| build_image_item(path, root).ok())
        .collect();
    let scanned_count = items.len();

    // Step 1: Size bucketing
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (idx, item) in items.iter().enumerate() {
        by_size.entry(item.size_bytes).or_default().push(idx);
    }

    let size_candidates: Vec<usize> = by_size
        .into_values()
        .filter(|v| v.len() >= 2)
        .flatten()
        .collect();

    // Step 2: 4KB head+tail partial BLAKE3 hash
    let partial_results: Vec<(usize, Option<[u8; 32]>)> = size_candidates
        .par_iter()
        .map(|&idx| {
            let item = &items[idx];
            (idx, partial_hash(Path::new(&item.path), item.size_bytes).ok())
        })
        .collect();

    let mut by_partial: HashMap<(u64, [u8; 32]), Vec<usize>> = HashMap::new();
    for (idx, hash_opt) in partial_results {
        if let Some(h) = hash_opt {
            by_partial
                .entry((items[idx].size_bytes, h))
                .or_default()
                .push(idx);
        }
    }

    let full_candidates: Vec<usize> = by_partial
        .into_values()
        .filter(|v| v.len() >= 2)
        .flatten()
        .collect();

    // Step 3: Full-file BLAKE3 hash
    let full_results: Vec<(usize, Option<String>)> = full_candidates
        .par_iter()
        .map(|&idx| (idx, full_blake3(Path::new(&items[idx].path)).ok()))
        .collect();

    let mut by_full: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, hash_opt) in full_results {
        if let Some(h) = hash_opt {
            by_full.entry(h).or_default().push(idx);
        }
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    let mut exact_grouped_indices: HashSet<usize> = HashSet::new();

    for (hash, indices) in by_full {
        if indices.len() >= 2 {
            let mut group_items: Vec<ImageItem> = indices
                .iter()
                .map(|&i| {
                    exact_grouped_indices.insert(i);
                    let mut it = items[i].clone();
                    let meta = read_image_metadata(Path::new(&it.path));
                    it.width = meta.width;
                    it.height = meta.height;
                    it
                })
                .collect();
            group_items.sort_by(|a, b| a.modified_ms.cmp(&b.modified_ms));
            groups.push(DuplicateGroup {
                id: format!("exact-{}", &hash[..12]),
                kind: "exact".into(),
                distance: 0,
                items: group_items,
            });
        }
    }

    let exact_group_count = groups.len();
    let mut similar_group_count = 0usize;

    // Step 4: Perceptual dHash clustering for visually similar images
    if include_similar && !items.is_empty() {
        let threshold = max_hamming.min(16);
        let sim_candidates: Vec<usize> = (0..items.len())
            .filter(|i| !exact_grouped_indices.contains(i))
            .collect();

        let hashed: Vec<(usize, u64)> = sim_candidates
            .par_iter()
            .filter_map(|&idx| {
                let it = &items[idx];
                compute_dhash(Path::new(&it.path), it.is_psd).map(|h| (idx, h))
            })
            .collect();

        let n = hashed.len();
        if n >= 2 {
            let mut uf = UnionFind::new(n);
            let mut max_dist_by_pair: HashMap<(usize, usize), u32> = HashMap::new();

            if n <= 4000 {
                for i in 0..n {
                    let hi = hashed[i].1;
                    for j in (i + 1)..n {
                        let d = (hi ^ hashed[j].1).count_ones();
                        if d <= threshold {
                            uf.union(i, j);
                            max_dist_by_pair.insert((i, j), d);
                        }
                    }
                }
            } else {
                // 4-band 16-bit Multi-Index Hashing for large libraries
                let mut bands: [HashMap<u16, Vec<usize>>; 4] = [
                    HashMap::new(),
                    HashMap::new(),
                    HashMap::new(),
                    HashMap::new(),
                ];
                for (pos, &(_, h)) in hashed.iter().enumerate() {
                    for b in 0..4 {
                        let key = ((h >> (b * 16)) & 0xFFFF) as u16;
                        bands[b].entry(key).or_default().push(pos);
                    }
                }
                for (i, &(_, hi)) in hashed.iter().enumerate() {
                    let mut checked: HashSet<usize> = HashSet::new();
                    for b in 0..4 {
                        let key = ((hi >> (b * 16)) & 0xFFFF) as u16;
                        if let Some(bucket) = bands[b].get(&key) {
                            for &j in bucket {
                                if j > i && checked.insert(j) {
                                    let d = (hi ^ hashed[j].1).count_ones();
                                    if d <= threshold {
                                        uf.union(i, j);
                                        max_dist_by_pair.insert((i, j), d);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let mut clusters: HashMap<usize, Vec<usize>> = HashMap::new();
            for i in 0..n {
                let root = uf.find(i);
                clusters.entry(root).or_default().push(i);
            }

            let mut sim_idx = 0usize;
            for (_, members) in clusters {
                if members.len() >= 2 {
                    sim_idx += 1;
                    let mut worst_dist = 0u32;
                    for a in 0..members.len() {
                        for b in (a + 1)..members.len() {
                            let d = (hashed[members[a]].1 ^ hashed[members[b]].1).count_ones();
                            if d > worst_dist {
                                worst_dist = d;
                            }
                        }
                    }
                    let mut group_items: Vec<ImageItem> = members
                        .iter()
                        .map(|&m| {
                            let orig_idx = hashed[m].0;
                            let mut it = items[orig_idx].clone();
                            let meta = read_image_metadata(Path::new(&it.path));
                            it.width = meta.width;
                            it.height = meta.height;
                            it
                        })
                        .collect();
                    group_items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                    groups.push(DuplicateGroup {
                        id: format!("similar-{sim_idx}"),
                        kind: "similar".into(),
                        distance: worst_dist,
                        items: group_items,
                    });
                    similar_group_count += 1;
                }
            }
        }
    }

    groups.sort_by(|a, b| {
        let ord_kind = (a.kind != "exact").cmp(&(b.kind != "exact"));
        ord_kind.then_with(|| b.items.len().cmp(&a.items.len()))
    });

    DuplicateScanResult {
        root_paths: root_paths.to_vec(),
        scanned_count,
        exact_group_count,
        similar_group_count,
        elapsed_ms: started.elapsed().as_millis() as u64,
        groups,
        issues,
    }
}

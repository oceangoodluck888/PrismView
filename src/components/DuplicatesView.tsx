import React, { useState } from "react";
import { FolderPlus, Search, Trash2, Check, X, Copy } from "lucide-react";
import { DuplicateScanResult, ImageItem } from "../types";
import { api, thumbUrl } from "../api";
import { formatBytes, formatDimensions } from "../utils/format";

interface DuplicatesViewProps {
  currentRoot: string | null;
  cacheVersion: number;
  onFocusItem?: (item: ImageItem) => void;
  onOpenLightbox: (items: ImageItem[], index: number) => void;
  onDeleted: (paths: string[]) => void;
  onNotify: (msg: string) => void;
}

export const DuplicatesView: React.FC<DuplicatesViewProps> = ({
  currentRoot,
  cacheVersion,
  onFocusItem,
  onOpenLightbox,
  onDeleted,
  onNotify,
}) => {
  const [folders, setFolders] = useState<string[]>(() => (currentRoot ? [currentRoot] : []));
  const [includeSimilar, setIncludeSimilar] = useState(true);
  const [maxHamming, setMaxHamming] = useState(6);
  const [scanning, setScanning] = useState(false);
  const [result, setResult] = useState<DuplicateScanResult | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const addFolders = async () => {
    const picked = await api.pickFolders();
    if (picked.length === 0) return;
    setFolders((prev) => Array.from(new Set([...prev, ...picked])));
  };

  const addCurrentRoot = () => {
    if (!currentRoot) return;
    setFolders((prev) => Array.from(new Set([...prev, currentRoot])));
  };

  const runScan = async () => {
    if (folders.length === 0) {
      onNotify("请先添加至少一个待查重目录");
      return;
    }
    setScanning(true);
    setSelected(new Set());
    try {
      const res = await api.scanDuplicates(folders, includeSimilar, maxHamming);
      setResult(res);
      onNotify(
        `查重完成：扫描 ${res.scannedCount} 张，发现 ${res.exactGroupCount} 组完全重复，${res.similarGroupCount} 组视觉相似（耗时 ${res.elapsedMs}ms）`
      );
    } catch (e) {
      onNotify(`查重失败: ${String(e)}`);
    } finally {
      setScanning(false);
    }
  };

  const selectAllDuplicatesKeepFirst = () => {
    if (!result) return;
    const next = new Set<string>();
    for (const g of result.groups) {
      g.items.slice(1).forEach((it) => next.add(it.path));
    }
    setSelected(next);
  };

  const toggleSelect = (path: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const handleTrashSelected = async () => {
    const paths = Array.from(selected);
    if (paths.length === 0) return;
    const res = await api.deleteFiles(paths, false);
    const removed = new Set(res.succeeded.map((s) => s.sourcePath));
    onDeleted(Array.from(removed));
    setSelected(new Set());
    if (result) {
      setResult({
        ...result,
        groups: result.groups
          .map((g) => ({ ...g, items: g.items.filter((i) => !removed.has(i.path)) }))
          .filter((g) => g.items.length >= 2),
      });
    }
    onNotify(`已将 ${removed.size} 张重复图片移入回收站`);
  };

  return (
    <div className="page-scroll">
      <div className="panel-card">
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}>
          <div>
            <h2 style={{ fontSize: 17, fontWeight: 700 }}>重复与相似图片查重</h2>
            <p style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 2 }}>
              Rust 多线程三级加速：体积分组 → 4KB 首尾快哈希 → BLAKE3 精准比对 + dHash 视觉相似聚类
            </p>
          </div>
          <div style={{ display: "flex", gap: 8 }}>
            {currentRoot && !folders.includes(currentRoot) && (
              <button className="btn" onClick={addCurrentRoot}>
                加入当前目录
              </button>
            )}
            <button className="btn" onClick={addFolders}>
              <FolderPlus size={14} />
              添加查重目录
            </button>
            <button className="btn btn-primary" onClick={runScan} disabled={scanning}>
              <Search size={14} />
              {scanning ? "正在多线程查重..." : "开始扫描"}
            </button>
          </div>
        </div>

        <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
          {folders.length === 0 ? (
            <span style={{ fontSize: 12, color: "var(--text-muted)" }}>尚未选择查重目录</span>
          ) : (
            folders.map((dir) => (
              <span
                key={dir}
                className="chip active"
                style={{ display: "inline-flex", alignItems: "center", gap: 6 }}
              >
                {dir}
                <X
                  size={12}
                  style={{ cursor: "pointer" }}
                  onClick={() => setFolders((prev) => prev.filter((d) => d !== dir))}
                />
              </span>
            ))
          )}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 16, fontSize: 12.5 }}>
          <label style={{ display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
            <input
              type="checkbox"
              checked={includeSimilar}
              onChange={(e) => setIncludeSimilar(e.target.checked)}
            />
            同时检测视觉相似图片 (dHash)
          </label>
          {includeSimilar && (
            <label style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
              相似度阈值 (汉明距离 ≤ {maxHamming})
              <input
                type="range"
                min={2}
                max={12}
                value={maxHamming}
                onChange={(e) => setMaxHamming(Number(e.target.value))}
              />
            </label>
          )}
        </div>
      </div>

      {result && (
        <>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <div style={{ fontSize: 13, color: "var(--text-secondary)" }}>
              已扫描 <b>{result.scannedCount}</b> 张图片 · 完全重复{" "}
              <b>{result.exactGroupCount}</b> 组 · 视觉相似{" "}
              <b>{result.similarGroupCount}</b> 组 · 耗时 {result.elapsedMs}ms
            </div>
            <div style={{ display: "flex", gap: 8 }}>
              <button className="btn" onClick={selectAllDuplicatesKeepFirst}>
                智能勾选冗余项（每组保留第 1 张）
              </button>
              <button
                className="btn btn-danger"
                disabled={selected.size === 0}
                onClick={handleTrashSelected}
              >
                <Trash2 size={14} />
                移入回收站 ({selected.size})
              </button>
            </div>
          </div>

          {result.groups.length === 0 ? (
            <div className="empty-state">
              <Copy size={34} color="var(--text-muted)" />
              <div>未发现重复或相似图片</div>
            </div>
          ) : (
            result.groups.map((group) => (
              <div key={group.id} className="panel-card">
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <span
                      className="badge"
                      style={{
                        background:
                          group.kind === "exact"
                            ? "rgba(239, 68, 68, 0.2)"
                            : "rgba(99, 102, 241, 0.22)",
                        color: group.kind === "exact" ? "#fca5a5" : "#c7d2fe",
                      }}
                    >
                      {group.kind === "exact" ? "完全重复 (BLAKE3)" : `视觉相似 (距离 ${group.distance})`}
                    </span>
                    <span style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
                      共 {group.items.length} 张
                    </span>
                  </div>
                </div>
                <div
                  className="grid-row"
                  style={{ gridTemplateColumns: "repeat(auto-fill, minmax(195px, 1fr))" }}
                >
                  {group.items.map((item, idx) => {
                    const isSel = selected.has(item.path);
                    return (
                      <div
                        key={item.path}
                        className={`img-card ${isSel ? "selected" : ""}`}
                        onMouseEnter={() => onFocusItem?.(item)}
                        onClick={() => {
                          onFocusItem?.(item);
                          toggleSelect(item.path);
                        }}
                        onDoubleClick={() => {
                          onFocusItem?.(item);
                          onOpenLightbox(group.items, idx);
                        }}
                      >
                        <div className="thumb-wrap">
                          <img src={thumbUrl(item.path, 320, cacheVersion)} alt={item.name} loading="lazy" />
                          <span className={`ext-badge ${item.isPsd ? "psd" : ""}`}>{item.extension}</span>
                          <div className="check-dot" style={{ opacity: 1 }}>
                            {isSel && <Check size={13} />}
                          </div>
                        </div>
                        <div className="card-meta">
                          <div className="card-name" title={item.path}>
                            {item.name}
                          </div>
                          <div className="card-sub">
                            <span>{formatDimensions(item.width, item.height)}</span>
                            <span>{formatBytes(item.sizeBytes)}</span>
                          </div>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            ))
          )}
        </>
      )}
    </div>
  );
};
